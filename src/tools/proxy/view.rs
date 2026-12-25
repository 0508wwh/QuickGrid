//! Gemini / Antigravity 代理工具界面：复用主窗口主题，后台线程异步执行网络与内核操作。

use std::collections::VecDeque;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Color32, ComboBox, CornerRadius, Frame, Margin, RichText, ScrollArea, Stroke, Vec2,
};

use crate::app::theme;
use crate::app::widgets::{
    category_chip, colored_button, footer_bar, primary_button, secondary_button, status_dot,
};

use super::engine::{self, ProxyEngine, ProxySettings};

/// 并发测速的最大工作线程数。
const MAX_CONCURRENT_TESTS: usize = 6;

/// 后台任务回传给界面的消息。
enum ProxyEvent {
    /// 写入一行日志。
    Log(String),
    /// 更新运行状态。
    Running(bool),
    /// 更新全部节点列表、当前筛选结果及选中项。
    Nodes { all_nodes: Vec<String>, selected: String },
    /// 更新流量显示。
    Traffic(String),
    /// 更新当前节点延迟。
    Delay(Option<u32>),
    /// 同步当前选中节点（例如优选完成）。
    Selected(String),
    /// 后台任务结束。
    Done,
}

/// 代理工具页面状态。
pub struct ProxyPanel {
    /// 用于后台线程主动唤醒 UI 重绘。
    ctx: egui::Context,
    /// 共享代理引擎句柄（仅后台线程加锁，UI 线程永不阻塞等待）。
    engine: Arc<Mutex<ProxyEngine>>,
    /// 缓存的数据目录路径，避免 UI 线程加锁读取。
    data_dir: PathBuf,
    /// 缓存的内核目录路径，避免 UI 线程加锁读取。
    core_dir: PathBuf,
    /// 缓存的内核日志路径，避免 UI 线程加锁读取。
    log_path: PathBuf,
    /// 后台消息接收端。
    rx: Receiver<ProxyEvent>,
    /// 后台消息发送端（供启动新线程克隆）。
    tx: mpsc::Sender<ProxyEvent>,
    /// 当前生效的代理配置快照。
    settings: ProxySettings,
    /// 当前是否已检测到 TUN 控制器运行中。
    running: bool,
    /// 当前是否有后台任务执行中。
    busy: bool,
    /// 首次进入页面时自动检查运行状态。
    checked_once: bool,
    /// 订阅中全部节点列表。
    all_nodes: Vec<String>,
    /// 当前过滤后展示的节点列表。
    visible_nodes: Vec<String>,
    /// 当前选中的节点。
    selected: String,
    /// 订阅地址编辑草稿。
    subscription_draft: String,
    /// 混合端口草稿。
    mixed_port_draft: String,
    /// 控制端口草稿。
    controller_port_draft: String,
    /// 自定义追加代理进程草稿（逗号分隔）。
    extra_processes_draft: String,
    /// 是否展开订阅与高级设置区。
    show_subscription: bool,
    /// 流量信息文案。
    traffic: String,
    /// 当前延迟显示。
    delay_text: String,
    /// 界面日志缓冲区。
    logs: Vec<String>,
    /// 已读取的内核日志字节偏移。
    log_offset: u64,
    /// 上次读取内核日志的时间，避免每帧重复读盘。
    last_log_read: Instant,
}

impl ProxyPanel {
    /// 初始化代理面板并读取本地缓存节点与配置。
    pub fn new(ctx: egui::Context) -> Self {
        let engine = ProxyEngine::new();
        let settings = engine.load_settings();
        let traffic = engine.load_traffic_text();
        let mut all_nodes = Vec::new();
        let mut logs = Vec::new();
        if engine.has_cache() {
            match engine.load_nodes(false, &settings.subscription) {
                Ok(names) => {
                    all_nodes = names;
                    let visible_count = filter_nodes(&all_nodes, settings.us_only).len();
                    let label = if settings.us_only { "美国节点" } else { "全部节点" };
                    logs.push(timestamped(&format!(
                        "已载入本地缓存：{label} {visible_count} 个（总计 {} 个）。",
                        all_nodes.len()
                    )));
                }
                Err(err) => logs.push(timestamped(&format!("读取订阅缓存失败：{err}"))),
            }
        } else {
            logs.push(timestamped("还没有订阅缓存，请先填写订阅地址并点“刷新订阅”。"));
        }

        let visible_nodes = filter_nodes(&all_nodes, settings.us_only);
        let selected = pick_default_node(&visible_nodes, &settings.node);
        let data_dir = engine.data_dir().to_path_buf();
        let core_dir = engine.core_dir().to_path_buf();
        let log_path = engine.log_path().to_path_buf();
        let log_offset = std::fs::metadata(&log_path)
            .map(|m| m.len())
            .unwrap_or(0);
        let (tx, rx) = mpsc::channel();
        let subscription_draft = settings.subscription.clone();
        let mixed_port_draft = settings.mixed_port.to_string();
        let controller_port_draft = settings.controller_port.to_string();
        let extra_processes_draft = settings.extra_processes.join(", ");
        Self {
            ctx,
            engine: Arc::new(Mutex::new(engine)),
            data_dir,
            core_dir,
            log_path,
            rx,
            tx,
            settings,
            running: false,
            busy: false,
            checked_once: false,
            all_nodes,
            visible_nodes,
            selected,
            subscription_draft,
            mixed_port_draft,
            controller_port_draft,
            extra_processes_draft,
            show_subscription: false,
            traffic: if traffic.is_empty() {
                "流量暂无记录".to_string()
            } else {
                traffic
            },
            delay_text: "-".to_string(),
            logs,
            log_offset,
            last_log_read: Instant::now(),
        }
    }

    /// 供顶部导航显示运行状态点。
    pub fn is_running(&self) -> bool {
        self.running
    }

    /// 切换到本页时触发一次运行状态探测。
    pub fn on_show(&mut self) {
        if !self.checked_once && !self.busy {
            self.checked_once = true;
            self.spawn_status_probe();
        }
    }

    /// 消费后台事件；仅在页面可见或代理运行时按节流间隔增量读取内核日志。
    pub fn poll(&mut self, active: bool) {
        while let Ok(event) = self.rx.try_recv() {
            match event {
                ProxyEvent::Log(line) => self.push_log(line),
                ProxyEvent::Running(running) => self.running = running,
                ProxyEvent::Nodes { all_nodes, selected } => {
                    self.all_nodes = all_nodes;
                    self.visible_nodes = filter_nodes(&self.all_nodes, self.settings.us_only);
                    self.selected = pick_default_node(&self.visible_nodes, &selected);
                }
                ProxyEvent::Traffic(text) => self.traffic = text,
                ProxyEvent::Delay(ms) => {
                    self.delay_text = match ms {
                        Some(v) => format!("{v} ms"),
                        None => "超时".to_string(),
                    };
                }
                ProxyEvent::Selected(name) => self.selected = name,
                ProxyEvent::Done => self.busy = false,
            }
        }
        if (active || self.running) && self.last_log_read.elapsed() >= Duration::from_millis(250) {
            self.last_log_read = Instant::now();
            self.append_core_log();
        }
    }

    /// 退出主程序时停止本目录拉起的 mihomo 内核。
    pub fn shutdown(&mut self) {
        if let Ok(mut engine) = self.engine.lock() {
            if self.running {
                let _ = engine.stop_core(&self.settings);
            }
        }
        self.running = false;
    }

    /// 绘制 Gemini / Antigravity 代理工具页面。
    pub fn show(&mut self, ui: &mut egui::Ui) {
        let p = theme::of(ui);
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Gemini 代理")
                    .strong()
                    .size(18.0)
                    .color(p.text),
            );
            ui.label(
                RichText::new("Antigravity / Herdr 进程分流 TUN")
                    .size(12.0)
                    .color(p.muted),
            );
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                let sub_label = if self.show_subscription {
                    "收起设置"
                } else {
                    "订阅与高级设置"
                };
                if secondary_button(ui, sub_label).clicked() {
                    self.show_subscription = !self.show_subscription;
                }
                if secondary_button(ui, "内核目录").clicked() {
                    let _ = std::fs::create_dir_all(&self.core_dir);
                    if let Err(err) = crate::core::launch::open_path(&self.core_dir) {
                        self.push_log(timestamped(&format!("打开内核目录失败：{err}")));
                    }
                }
            });
        });
        ui.add_space(10.0);

        // 状态与主控卡片
        Frame::new()
            .fill(p.surface)
            .stroke(Stroke::new(1.0, p.card_border))
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::symmetric(14, 12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let dot_color = if self.running { p.ok_dot } else { p.muted };
                    status_dot(ui, dot_color);
                    let status_text = if self.running {
                        "虚拟网卡模式 (TUN) · 运行中"
                    } else {
                        "虚拟网卡未启动"
                    };
                    ui.label(RichText::new(status_text).strong().size(13.5).color(p.text));
                    ui.add_space(8.0);
                    ui.label(RichText::new(&self.traffic).size(11.5).color(p.muted));

                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        let (btn_label, btn_fill) = if self.running {
                            ("停止 TUN", p.danger_fg)
                        } else {
                            ("启动 TUN", p.ok_strong)
                        };
                        let toggle = ui
                            .add_enabled_ui(!self.busy, |ui| {
                                colored_button(ui, btn_label, btn_fill, Color32::WHITE, 30.0)
                            })
                            .inner;
                        if toggle.clicked() {
                            if self.running {
                                self.spawn_stop();
                            } else {
                                self.spawn_start();
                            }
                        }
                    });
                });

                ui.add_space(10.0);
                ui.separator();
                ui.add_space(10.0);

                // 节点选择与筛选模式行
                ui.horizontal_wrapped(|ui| {
                    let node_label = if self.settings.us_only {
                        "美国节点"
                    } else {
                        "代理节点"
                    };
                    ui.label(RichText::new(node_label).size(12.5).color(p.muted));
                    let prev = self.selected.clone();
                    let display = if self.selected.is_empty() {
                        if self.settings.us_only {
                            "暂无匹配美国节点"
                        } else {
                            "暂无可用节点"
                        }
                    } else {
                        self.selected.as_str()
                    };
                    ComboBox::from_id_salt("proxy_us_node_combo")
                        .width(230.0)
                        .selected_text(display)
                        .show_ui(ui, |ui| {
                            for name in &self.visible_nodes {
                                ui.selectable_value(&mut self.selected, name.clone(), name);
                            }
                        });
                    if self.selected != prev && !self.selected.is_empty() {
                        self.on_node_changed(self.selected.clone());
                    }

                    ui.label(
                        RichText::new(format!("延迟 {}", self.delay_text))
                            .size(12.0)
                            .color(p.muted),
                    );
                    ui.add_space(8.0);
                    if category_chip(ui, "仅美国", self.settings.us_only).clicked()
                        && !self.settings.us_only
                    {
                        self.set_us_only(true);
                    }
                    if category_chip(ui, "全部节点", !self.settings.us_only).clicked()
                        && self.settings.us_only
                    {
                        self.set_us_only(false);
                    }
                });

                ui.add_space(10.0);
                ui.horizontal(|ui| {
                    ui.add_enabled_ui(!self.busy, |ui| {
                        if primary_button(ui, "优选最快").clicked() {
                            self.spawn_pick_fastest();
                        }
                        if secondary_button(ui, "测速当前节点").clicked() {
                            self.spawn_test_current();
                        }
                        if secondary_button(ui, "刷新订阅").clicked() {
                            self.spawn_refresh();
                        }
                    });
                    if self.busy {
                        ui.add_space(4.0);
                        ui.spinner();
                        ui.label(RichText::new("执行中...").size(12.0).color(p.muted));
                    }
                });
            });

        // 可选展开：订阅与高级设置（端口、额外代理进程）
        if self.show_subscription {
            ui.add_space(8.0);
            Frame::new()
                .fill(p.surface)
                .stroke(Stroke::new(1.0, p.card_border))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("订阅地址").size(12.5).color(p.text));
                        let input_width = (ui.available_width() - 80.0).max(160.0);
                        ui.add(
                            egui::TextEdit::singleline(&mut self.subscription_draft)
                                .password(true)
                                .desired_width(input_width)
                                .min_size(Vec2::new(0.0, 28.0))
                                .margin(Margin::symmetric(10, 5))
                                .hint_text("https://..."),
                        );
                        if primary_button(ui, "保存").clicked() {
                            self.save_advanced_settings();
                        }
                    });
                    ui.add_space(8.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("混合端口").size(12.0).color(p.muted));
                        ui.add(
                            egui::TextEdit::singleline(&mut self.mixed_port_draft)
                                .desired_width(68.0)
                                .margin(Margin::symmetric(8, 4)),
                        );
                        ui.add_space(8.0);
                        ui.label(RichText::new("控制端口").size(12.0).color(p.muted));
                        ui.add(
                            egui::TextEdit::singleline(&mut self.controller_port_draft)
                                .desired_width(68.0)
                                .margin(Margin::symmetric(8, 4)),
                        );
                        ui.add_space(8.0);
                        ui.label(RichText::new("追加进程").size(12.0).color(p.muted));
                        ui.add(
                            egui::TextEdit::singleline(&mut self.extra_processes_draft)
                                .hint_text("逗号分隔，如 codex.exe")
                                .desired_width(210.0)
                                .margin(Margin::symmetric(8, 4)),
                        );
                    });
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("本地控制器已启用随机鉴权密钥保护；修改端口或追加进程后重启 TUN 生效。")
                            .size(11.0)
                            .color(p.muted),
                    );
                });
        }

        ui.add_space(10.0);

        // 实时日志面板
        let log_area_height = (ui.available_height() - 56.0).max(80.0);
        Frame::new()
            .fill(p.log_bg)
            .corner_radius(CornerRadius::same(10))
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.set_height(log_area_height);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("运行日志").size(11.5).color(p.log_muted));
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    RichText::new("清空").size(11.0).color(p.log_muted),
                                )
                                .fill(Color32::TRANSPARENT)
                                .stroke(Stroke::NONE),
                            )
                            .clicked()
                        {
                            self.logs.clear();
                        }
                    });
                });
                ui.add_space(4.0);
                ScrollArea::vertical()
                    .stick_to_bottom(true)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        for line in &self.logs {
                            ui.label(
                                RichText::new(line)
                                    .size(11.0)
                                    .monospace()
                                    .color(p.log_text),
                            );
                        }
                    });
            });

        let data_hint = format!(
            "控制端口 127.0.0.1:{} · 数据目录 {}",
            self.settings.controller_port,
            self.data_dir.display()
        );
        footer_bar(
            ui,
            "仅代理 Antigravity / Herdr 与自定义进程，其余直连",
            &data_hint,
            self.running,
        );
    }

    /// 切换仅美国/全部节点筛选并持久化。
    fn set_us_only(&mut self, us_only: bool) {
        self.settings.us_only = us_only;
        self.visible_nodes = filter_nodes(&self.all_nodes, us_only);
        self.selected = pick_default_node(&self.visible_nodes, &self.selected);
        self.settings.node = self.selected.clone();
        if let Ok(engine) = self.engine.lock() {
            let _ = engine.save_settings(&self.settings);
        }
        let mode_label = if us_only { "仅美国节点" } else { "全部节点" };
        self.push_log(timestamped(&format!(
            "已切换为{mode_label}，当前可选 {} 个",
            self.visible_nodes.len()
        )));
    }

    /// 保存订阅地址、端口与自定义代理进程到本地设置文件。
    fn save_advanced_settings(&mut self) {
        let Ok(mixed_port) = self.mixed_port_draft.trim().parse::<u16>() else {
            self.push_log(timestamped("混合端口格式无效，请输入 1~65535 的整数"));
            return;
        };
        let Ok(controller_port) = self.controller_port_draft.trim().parse::<u16>() else {
            self.push_log(timestamped("控制端口格式无效，请输入 1~65535 的整数"));
            return;
        };
        if mixed_port == 0 || controller_port == 0 || mixed_port == controller_port {
            self.push_log(timestamped("混合端口与控制端口必须大于 0 且互不相同"));
            return;
        }
        self.settings.subscription = self.subscription_draft.trim().to_string();
        self.settings.mixed_port = mixed_port;
        self.settings.controller_port = controller_port;
        self.settings.node = self.selected.clone();
        self.settings.extra_processes = self
            .extra_processes_draft
            .split([',', '，', ';', '；'])
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
        let result = self
            .engine
            .lock()
            .ok()
            .map(|engine| engine.save_settings(&self.settings));
        match result {
            Some(Ok(())) => self.push_log(timestamped("代理设置已保存到 settings.json")),
            Some(Err(err)) => self.push_log(timestamped(&format!("保存代理设置失败：{err}"))),
            None => self.push_log(timestamped("保存代理设置失败：引擎锁不可用")),
        }
    }

    /// 用户手动切换下拉框节点时立即通知内核。
    fn on_node_changed(&mut self, name: String) {
        self.settings.node = name.clone();
        if let Ok(engine) = self.engine.lock() {
            let _ = engine.save_settings(&self.settings);
        }
        if !self.running {
            return;
        }
        let client = self.settings.controller_client();
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        thread::spawn(move || {
            match client.select_node(&name) {
                Ok(()) => send_event(&tx, &ctx, ProxyEvent::Log(timestamped(&format!("已切换到 {name}")))),
                Err(err) => send_event(
                    &tx,
                    &ctx,
                    ProxyEvent::Log(timestamped(&format!("切换节点失败：{err}"))),
                ),
            }
        });
    }

    /// 首次进入页面时探测控制器是否已经在运行。
    fn spawn_status_probe(&mut self) {
        let client = self.settings.controller_client();
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        thread::spawn(move || {
            let alive = client.alive();
            send_event(&tx, &ctx, ProxyEvent::Running(alive));
            if alive {
                if let Ok(now) = client.current_node() {
                    if !now.is_empty() {
                        send_event(&tx, &ctx, ProxyEvent::Selected(now.clone()));
                        send_event(
                            &tx,
                            &ctx,
                            ProxyEvent::Log(timestamped(&format!(
                                "检测到 TUN 已在运行，当前节点：{now}"
                            ))),
                        );
                    }
                }
            }
        });
    }

    /// 后台启动 TUN。
    fn spawn_start(&mut self) {
        if !self.try_begin() {
            return;
        }
        let engine = Arc::clone(&self.engine);
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        let selected = self.selected.clone();
        let mut settings = self.settings.clone();
        settings.subscription = self.subscription_draft.trim().to_string();
        thread::spawn(move || {
            let _done = DoneGuard::new(tx.clone(), ctx.clone());
            if let Err(err) = start_core_flow(&engine, &tx, &ctx, &selected, &settings) {
                send_event(
                    &tx,
                    &ctx,
                    ProxyEvent::Log(timestamped(&format!("启动失败：{err}"))),
                );
                send_event(&tx, &ctx, ProxyEvent::Running(false));
            }
        });
    }

    /// 后台停止 TUN。
    fn spawn_stop(&mut self) {
        if !self.try_begin() {
            return;
        }
        let engine = Arc::clone(&self.engine);
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        let settings = self.settings.clone();
        thread::spawn(move || {
            let _done = DoneGuard::new(tx.clone(), ctx.clone());
            let res = engine.lock().ok().map(|mut e| e.stop_core(&settings));
            match res {
                Some(Ok(())) => {
                    send_event(&tx, &ctx, ProxyEvent::Running(false));
                    send_event(&tx, &ctx, ProxyEvent::Log(timestamped("TUN 已停止")));
                }
                Some(Err(err)) => {
                    send_event(
                        &tx,
                        &ctx,
                        ProxyEvent::Log(timestamped(&format!("停止失败：{err}"))),
                    );
                }
                None => {}
            }
        });
    }

    /// 后台刷新订阅。运行中时同步重载配置。
    fn spawn_refresh(&mut self) {
        if !self.try_begin() {
            return;
        }
        let engine = Arc::clone(&self.engine);
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        let selected = self.selected.clone();
        let mut settings = self.settings.clone();
        settings.subscription = self.subscription_draft.trim().to_string();
        let running = self.running;
        thread::spawn(move || {
            let _done = DoneGuard::new(tx.clone(), ctx.clone());
            let outcome = (|| -> Result<(), String> {
                let (all_nodes, chosen, traffic) = {
                    let e = engine.lock().map_err(|_| "引擎锁不可用".to_string())?;
                    let names = e.load_nodes(true, &settings.subscription)?;
                    let filtered = filter_nodes(&names, settings.us_only);
                    let chosen = pick_default_node(&filtered, &selected);
                    if running {
                        e.write_config(&chosen, &settings)?;
                        let client = settings.controller_client();
                        client.reload_config(e.config_path())?;
                        client.select_node(&chosen)?;
                    }
                    settings.node = chosen.clone();
                    let _ = e.save_settings(&settings);
                    let traffic = e.load_traffic_text();
                    (names, chosen, traffic)
                };
                let visible_count = filter_nodes(&all_nodes, settings.us_only).len();
                let total_count = all_nodes.len();
                send_event(
                    &tx,
                    &ctx,
                    ProxyEvent::Nodes {
                        all_nodes,
                        selected: chosen,
                    },
                );
                send_event(
                    &tx,
                    &ctx,
                    ProxyEvent::Traffic(if traffic.is_empty() {
                        "订阅已更新，无流量头".to_string()
                    } else {
                        traffic
                    }),
                );
                send_event(
                    &tx,
                    &ctx,
                    ProxyEvent::Log(timestamped(&format!(
                        "订阅已更新，当前筛选可选 {visible_count} 个（总计 {total_count} 个）"
                    ))),
                );
                Ok(())
            })();
            if let Err(err) = outcome {
                send_event(
                    &tx,
                    &ctx,
                    ProxyEvent::Log(timestamped(&format!("刷新订阅失败：{err}"))),
                );
            }
        });
    }

    /// 后台测速当前选中节点。
    fn spawn_test_current(&mut self) {
        if self.selected.is_empty() {
            self.push_log(timestamped("还没有可用节点"));
            return;
        }
        if !self.running {
            self.push_log(timestamped("请先启动 TUN，再测速"));
            return;
        }
        if !self.try_begin() {
            return;
        }
        let client = self.settings.controller_client();
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        let name = self.selected.clone();
        thread::spawn(move || {
            let _done = DoneGuard::new(tx.clone(), ctx.clone());
            let delay = client.delay(&name);
            send_event(&tx, &ctx, ProxyEvent::Delay(delay));
            let text = match delay {
                Some(ms) => format!("{name}  {ms} ms"),
                None => format!("{name}  超时"),
            };
            send_event(&tx, &ctx, ProxyEvent::Log(timestamped(&text)));
        });
    }

    /// 后台有限并发优选最快稳定节点（未启动时自动先启动 TUN）。
    fn spawn_pick_fastest(&mut self) {
        if !self.try_begin() {
            return;
        }
        let engine = Arc::clone(&self.engine);
        let tx = self.tx.clone();
        let ctx = self.ctx.clone();
        let mut nodes = self.visible_nodes.clone();
        let selected = self.selected.clone();
        let mut settings = self.settings.clone();
        settings.subscription = self.subscription_draft.trim().to_string();
        let running = self.running;
        thread::spawn(move || {
            let _done = DoneGuard::new(tx.clone(), ctx.clone());
            let outcome = (|| -> Result<(), String> {
                if !running {
                    let (_, loaded) =
                        start_core_flow(&engine, &tx, &ctx, &selected, &settings)?;
                    nodes = filter_nodes(&loaded, settings.us_only);
                }
                if nodes.is_empty() {
                    return Err("当前筛选下没有可测速节点".to_string());
                }
                let worker_count = nodes.len().min(MAX_CONCURRENT_TESTS);
                send_event(
                    &tx,
                    &ctx,
                    ProxyEvent::Log(timestamped(&format!(
                        "开始并发测速 {} 个节点（并发度 {worker_count}）...",
                        nodes.len()
                    ))),
                );

                let queue = Arc::new(Mutex::new(VecDeque::from(nodes)));
                let best: Arc<Mutex<Option<(String, u32)>>> = Arc::new(Mutex::new(None));
                let client = settings.controller_client();
                let mut handles = Vec::with_capacity(worker_count);
                for _ in 0..worker_count {
                    let queue = Arc::clone(&queue);
                    let best = Arc::clone(&best);
                    let client = client.clone();
                    let tx = tx.clone();
                    let ctx = ctx.clone();
                    handles.push(thread::spawn(move || {
                        loop {
                            let next = queue.lock().ok().and_then(|mut q| q.pop_front());
                            let Some(name) = next else {
                                break;
                            };
                            match client.delay(&name) {
                                None => send_event(
                                    &tx,
                                    &ctx,
                                    ProxyEvent::Log(timestamped(&format!("{name}  超时"))),
                                ),
                                Some(ms) if !engine::is_stable(Some(ms)) => send_event(
                                    &tx,
                                    &ctx,
                                    ProxyEvent::Log(timestamped(&format!(
                                        "{name}  {ms} ms（过低，跳过）"
                                    ))),
                                ),
                                Some(ms) => {
                                    send_event(
                                        &tx,
                                        &ctx,
                                        ProxyEvent::Log(timestamped(&format!("{name}  {ms} ms"))),
                                    );
                                    if let Ok(mut guard) = best.lock() {
                                        if guard.as_ref().is_none_or(|(_, best_ms)| ms < *best_ms) {
                                            *guard = Some((name, ms));
                                        }
                                    }
                                }
                            }
                        }
                    }));
                }
                for handle in handles {
                    let _ = handle.join();
                }

                let winner = best.lock().ok().and_then(|g| g.clone());
                let Some((best_name, best_ms)) = winner else {
                    return Err(format!(
                        "没有稳定可用节点（超时或低于 {} ms）",
                        engine::MIN_STABLE_MS
                    ));
                };
                client.select_node(&best_name)?;
                if let Ok(e) = engine.lock() {
                    settings.node = best_name.clone();
                    let _ = e.save_settings(&settings);
                }
                send_event(&tx, &ctx, ProxyEvent::Selected(best_name.clone()));
                send_event(&tx, &ctx, ProxyEvent::Delay(Some(best_ms)));
                send_event(
                    &tx,
                    &ctx,
                    ProxyEvent::Log(timestamped(&format!(
                        "稳定最快是 {best_name}（{best_ms} ms）"
                    ))),
                );
                Ok(())
            })();
            if let Err(err) = outcome {
                send_event(
                    &tx,
                    &ctx,
                    ProxyEvent::Log(timestamped(&format!("优选失败：{err}"))),
                );
            }
        });
    }

    /// 标记进入忙碌状态，防止并发触发多个任务。
    fn try_begin(&mut self) -> bool {
        if self.busy {
            self.push_log(timestamped("上一项操作还在进行中"));
            return false;
        }
        self.busy = true;
        true
    }

    /// 追加界面日志并控制最大行数。
    fn push_log(&mut self, line: String) {
        self.logs.push(line);
        const MAX_LINES: usize = 300;
        if self.logs.len() > MAX_LINES {
            let drop_count = self.logs.len() - MAX_LINES;
            self.logs.drain(0..drop_count);
        }
    }

    /// 增量读取 mihomo.log 新追加的内容（不加引擎锁，避免卡住 UI 线程）。
    fn append_core_log(&mut self) {
        let Ok(mut file) = File::open(&self.log_path) else {
            return;
        };
        let Ok(meta) = file.metadata() else {
            return;
        };
        if meta.len() < self.log_offset {
            self.log_offset = 0;
        }
        if meta.len() == self.log_offset {
            return;
        }
        if file.seek(SeekFrom::Start(self.log_offset)).is_err() {
            return;
        }
        let mut bytes = Vec::new();
        if file.read_to_end(&mut bytes).is_ok() && !bytes.is_empty() {
            self.log_offset += bytes.len() as u64;
            let chunk = String::from_utf8_lossy(&bytes);
            for line in chunk.lines() {
                if !line.trim().is_empty() {
                    self.push_log(line.to_string());
                }
            }
        }
    }
}

/// 发送后台事件并主动唤醒 UI 重绘。
fn send_event(tx: &mpsc::Sender<ProxyEvent>, ctx: &egui::Context, event: ProxyEvent) {
    let _ = tx.send(event);
    ctx.request_repaint();
}

/// 后台任务结束守卫：确保线程正常返回或异常退出时都会解除 UI 的“执行中”状态，并在 panic 时输出提示。
struct DoneGuard {
    tx: mpsc::Sender<ProxyEvent>,
    ctx: egui::Context,
}

impl DoneGuard {
    fn new(tx: mpsc::Sender<ProxyEvent>, ctx: egui::Context) -> Self {
        Self { tx, ctx }
    }
}

impl Drop for DoneGuard {
    fn drop(&mut self) {
        if std::thread::panicking() {
            send_event(
                &self.tx,
                &self.ctx,
                ProxyEvent::Log(timestamped(
                    "后台任务发生内部异常而中断，请检查网络或反馈排查",
                )),
            );
        }
        send_event(&self.tx, &self.ctx, ProxyEvent::Done);
    }
}

/// 启动内核的公共流程：确保内核就绪、写入配置、拉起进程、等待控制器并选中节点。
fn start_core_flow(
    engine: &Arc<Mutex<ProxyEngine>>,
    tx: &mpsc::Sender<ProxyEvent>,
    ctx: &egui::Context,
    preferred: &str,
    settings: &ProxySettings,
) -> Result<(String, Vec<String>), String> {
    let (chosen, all_nodes, core_dir, log_path) = {
        let mut e = engine.lock().map_err(|_| "引擎锁不可用".to_string())?;
        send_event(tx, ctx, ProxyEvent::Log(timestamped("正在检查/更新代理内核...")));
        e.ensure_core()?;
        if !e.has_cache() {
            send_event(tx, ctx, ProxyEvent::Log(timestamped("正在下载订阅节点...")));
            let _ = e.load_nodes(true, &settings.subscription)?;
        }
        let all_nodes = e.load_nodes(false, &settings.subscription)?;
        let filtered = filter_nodes(&all_nodes, settings.us_only);
        let wanted = pick_default_node(&filtered, preferred);
        let chosen = e.write_config(&wanted, settings)?;
        let traffic = e.load_traffic_text();
        if !traffic.is_empty() {
            send_event(tx, ctx, ProxyEvent::Traffic(traffic));
        }
        send_event(
            tx,
            ctx,
            ProxyEvent::Nodes {
                all_nodes: all_nodes.clone(),
                selected: chosen.clone(),
            },
        );
        if crate::core::launch::is_elevated() {
            send_event(tx, ctx, ProxyEvent::Log(timestamped("正在启动 mihomo 内核...")));
        } else {
            send_event(
                tx,
                ctx,
                ProxyEvent::Log(timestamped(
                    "正在请求管理员权限启动 mihomo 内核（请在 UAC 弹窗点“是”，若未弹出请看任务栏）...",
                )),
            );
        }
        e.start_core(settings)?;
        (
            chosen,
            all_nodes,
            e.core_dir().to_path_buf(),
            e.log_path().to_path_buf(),
        )
    };

    send_event(
        tx,
        ctx,
        ProxyEvent::Log(timestamped("正在等待控制器就绪（最长 12 秒）...")),
    );
    let client = settings.controller_client();
    let ready = client.wait_ready(12);
    if !ready {
        return Err(format!(
            "控制器没有在 12 秒内就绪，请检查内核目录（{}）与日志（{}）",
            core_dir.display(),
            log_path.display()
        ));
    }
    client.select_node(&chosen)?;
    if let Ok(e) = engine.lock() {
        let mut updated = settings.clone();
        updated.node = chosen.clone();
        let _ = e.save_settings(&updated);
    }
    send_event(tx, ctx, ProxyEvent::Running(true));
    send_event(
        tx,
        ctx,
        ProxyEvent::Log(timestamped(&format!("TUN 已启动，当前节点：{chosen}"))),
    );
    send_event(
        tx,
        ctx,
        ProxyEvent::Log(timestamped(
            "仅代理 Antigravity / Herdr 与自定义进程，其余 MATCH,DIRECT",
        )),
    );
    Ok((chosen, all_nodes))
}

/// 根据筛选开关过滤节点列表。
fn filter_nodes(all_nodes: &[String], us_only: bool) -> Vec<String> {
    if us_only {
        all_nodes
            .iter()
            .filter(|n| engine::is_united_states(n))
            .cloned()
            .collect()
    } else {
        all_nodes.to_vec()
    }
}

/// 优先选中当前/历史保存的节点，否则取第一个。
fn pick_default_node(nodes: &[String], preferred: &str) -> String {
    if !preferred.is_empty() && nodes.iter().any(|n| n == preferred) {
        return preferred.to_string();
    }
    nodes.first().cloned().unwrap_or_default()
}

/// 给日志行加上本地时分秒前缀。
fn timestamped(message: &str) -> String {
    use windows::Win32::System::SystemInformation::GetLocalTime;

    let st = unsafe { GetLocalTime() };
    format!(
        "[{:02}:{:02}:{:02}] {message}",
        st.wHour, st.wMinute, st.wSecond
    )
}
