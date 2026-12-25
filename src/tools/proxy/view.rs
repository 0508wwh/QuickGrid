//! Gemini / Antigravity 代理工具界面：复用主窗口主题，后台线程异步执行网络与内核操作。

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::thread;

use eframe::egui::{
    self, Align, Color32, ComboBox, CornerRadius, Frame, Margin, RichText, ScrollArea, Stroke, Vec2,
};

use crate::app::theme;
use crate::app::widgets::{
    colored_button, footer_bar, primary_button, secondary_button, status_dot,
};

use super::engine::{self, ProxyEngine, ProxySettings};

/// 后台任务回传给界面的消息。
enum ProxyEvent {
    /// 写入一行日志。
    Log(String),
    /// 更新运行状态。
    Running(bool),
    /// 更新美国节点列表及选中项。
    Nodes { us_nodes: Vec<String>, selected: String },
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
    /// 当前是否已检测到 TUN 控制器运行中。
    running: bool,
    /// 当前是否有后台任务执行中。
    busy: bool,
    /// 首次进入页面时自动检查运行状态。
    checked_once: bool,
    /// 可选美国节点列表。
    us_nodes: Vec<String>,
    /// 当前选中的美国节点。
    selected: String,
    /// 订阅地址编辑草稿。
    subscription_draft: String,
    /// 是否展开订阅地址配置区。
    show_subscription: bool,
    /// 流量信息文案。
    traffic: String,
    /// 当前延迟显示。
    delay_text: String,
    /// 界面日志缓冲区。
    logs: Vec<String>,
    /// 已读取的内核日志字节偏移。
    log_offset: u64,
}

impl ProxyPanel {
    /// 初始化代理面板并读取本地缓存节点与配置。
    pub fn new() -> Self {
        let engine = ProxyEngine::new();
        let settings = engine.load_settings();
        let traffic = engine.load_traffic_text();
        let mut us_nodes = Vec::new();
        let mut logs = Vec::new();
        if engine.has_cache() {
            match engine.load_nodes(false, &settings.subscription) {
                Ok(names) => {
                    us_nodes = names
                        .into_iter()
                        .filter(|n| engine::is_united_states(n))
                        .collect();
                    logs.push(timestamped(&format!(
                        "已载入本地缓存美国节点 {} 个。",
                        us_nodes.len()
                    )));
                }
                Err(err) => logs.push(timestamped(&format!("读取订阅缓存失败：{err}"))),
            }
        } else {
            logs.push(timestamped("还没有订阅缓存，请先填写订阅地址并点“刷新订阅”。"));
        }

        let selected = pick_default_node(&us_nodes, &settings.node);
        let data_dir = engine.data_dir().to_path_buf();
        let core_dir = engine.core_dir().to_path_buf();
        let log_path = engine.log_path().to_path_buf();
        let log_offset = std::fs::metadata(&log_path)
            .map(|m| m.len())
            .unwrap_or(0);
        let (tx, rx) = mpsc::channel();
        Self {
            engine: Arc::new(Mutex::new(engine)),
            data_dir,
            core_dir,
            log_path,
            rx,
            tx,
            running: false,
            busy: false,
            checked_once: false,
            us_nodes,
            selected,
            subscription_draft: settings.subscription,
            show_subscription: false,
            traffic: if traffic.is_empty() {
                "流量暂无记录".to_string()
            } else {
                traffic
            },
            delay_text: "-".to_string(),
            logs,
            log_offset,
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

    /// 每帧消费后台事件并增量读取内核日志。
    pub fn poll(&mut self) {
        while let Ok(event) = self.rx.try_recv() {
            match event {
                ProxyEvent::Log(line) => self.push_log(line),
                ProxyEvent::Running(running) => self.running = running,
                ProxyEvent::Nodes { us_nodes, selected } => {
                    self.us_nodes = us_nodes;
                    self.selected = selected;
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
        self.append_core_log();
    }

    /// 退出主程序时停止本目录拉起的 mihomo 内核。
    pub fn shutdown(&mut self) {
        if let Ok(mut engine) = self.engine.lock() {
            if self.running {
                let _ = engine.stop_core();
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
                    "收起订阅设置"
                } else {
                    "订阅设置"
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

                // 节点选择与测速/优选/刷新操作行
                ui.horizontal(|ui| {
                    ui.label(RichText::new("美国节点").size(12.5).color(p.muted));
                    let prev = self.selected.clone();
                    let display = if self.selected.is_empty() {
                        "暂无可用美国节点"
                    } else {
                        self.selected.as_str()
                    };
                    ComboBox::from_id_salt("proxy_us_node_combo")
                        .width(230.0)
                        .selected_text(display)
                        .show_ui(ui, |ui| {
                            for name in &self.us_nodes {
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

        // 可选展开：订阅地址设置
        if self.show_subscription {
            ui.add_space(8.0);
            Frame::new()
                .fill(p.surface)
                .stroke(Stroke::new(1.0, p.card_border))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::symmetric(14, 10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.allocate_ui_with_layout(
                        Vec2::new(ui.available_width(), 30.0),
                        egui::Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.label(RichText::new("订阅地址").size(12.5).color(p.text));
                            let input_width = (ui.available_width() - 72.0).max(160.0);
                            ui.add(
                                egui::TextEdit::singleline(&mut self.subscription_draft)
                                    .password(true)
                                    .desired_width(input_width)
                                    .min_size(Vec2::new(0.0, 30.0))
                                    .align(egui::Align2::LEFT_CENTER)
                                    .margin(Margin::symmetric(10, 6))
                                    .hint_text("https://..."),
                            );
                            if secondary_button(ui, "保存").clicked() {
                                self.save_subscription();
                            }
                        },
                    );
                });
        }

        ui.add_space(10.0);

        // 实时日志面板（预留 Frame 内边距与底部状态栏空间，防止底栏被裁切）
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

        let data_hint = format!("数据目录 {}", self.data_dir.display());
        footer_bar(
            ui,
            "仅代理 Antigravity / Herdr，其余直连",
            &data_hint,
            self.running,
        );
    }

    /// 保存订阅地址到本地设置文件。
    fn save_subscription(&mut self) {
        let sub = self.subscription_draft.trim().to_string();
        let node = self.selected.clone();
        let result = self.engine.lock().ok().map(|engine| {
            let mut settings = engine.load_settings();
            settings.subscription = sub;
            settings.node = node;
            engine.save_settings(&settings)
        });
        match result {
            Some(Ok(())) => self.push_log(timestamped("订阅地址已保存到 settings.json")),
            Some(Err(err)) => self.push_log(timestamped(&format!("保存订阅地址失败：{err}"))),
            None => self.push_log(timestamped("保存订阅地址失败：引擎锁不可用")),
        }
    }

    /// 用户手动切换下拉框节点时立即通知内核。
    fn on_node_changed(&mut self, name: String) {
        if let Ok(engine) = self.engine.lock() {
            let mut settings = engine.load_settings();
            settings.node = name.clone();
            let _ = engine.save_settings(&settings);
        }
        if !self.running {
            return;
        }
        let engine = Arc::clone(&self.engine);
        let tx = self.tx.clone();
        thread::spawn(move || {
            let result = engine.lock().ok().map(|e| e.select_node(&name));
            match result {
                Some(Ok(())) => {
                    let _ = tx.send(ProxyEvent::Log(timestamped(&format!("已切换到 {name}"))));
                }
                Some(Err(err)) => {
                    let _ = tx.send(ProxyEvent::Log(timestamped(&format!("切换节点失败：{err}"))));
                }
                None => {}
            }
        });
    }

    /// 首次进入页面时探测控制器是否已经在运行。
    fn spawn_status_probe(&mut self) {
        let engine = Arc::clone(&self.engine);
        let tx = self.tx.clone();
        thread::spawn(move || {
            let alive = engine
                .lock()
                .map(|e| e.controller_alive())
                .unwrap_or(false);
            let _ = tx.send(ProxyEvent::Running(alive));
            if alive {
                if let Ok(e) = engine.lock() {
                    if let Ok(now) = e.current_node() {
                        if !now.is_empty() {
                            let _ = tx.send(ProxyEvent::Selected(now.clone()));
                            let _ = tx.send(ProxyEvent::Log(timestamped(&format!(
                                "检测到 TUN 已在运行，当前节点：{now}"
                            ))));
                        }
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
        let selected = self.selected.clone();
        let sub = self.subscription_draft.clone();
        thread::spawn(move || {
            let _done = DoneGuard(tx.clone());
            if let Err(err) = start_core_flow(&engine, &tx, &selected, &sub) {
                let _ = tx.send(ProxyEvent::Log(timestamped(&format!("启动失败：{err}"))));
                let _ = tx.send(ProxyEvent::Running(false));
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
        thread::spawn(move || {
            let _done = DoneGuard(tx.clone());
            let res = engine.lock().ok().map(|mut e| e.stop_core());
            match res {
                Some(Ok(())) => {
                    let _ = tx.send(ProxyEvent::Running(false));
                    let _ = tx.send(ProxyEvent::Log(timestamped("TUN 已停止")));
                }
                Some(Err(err)) => {
                    let _ = tx.send(ProxyEvent::Log(timestamped(&format!("停止失败：{err}"))));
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
        let selected = self.selected.clone();
        let sub = self.subscription_draft.trim().to_string();
        let running = self.running;
        thread::spawn(move || {
            let _done = DoneGuard(tx.clone());
            let outcome = (|| -> Result<(), String> {
                let (names, chosen, traffic) = {
                    let e = engine.lock().map_err(|_| "引擎锁不可用".to_string())?;
                    let names = e.load_nodes(true, &sub)?;
                    let us: Vec<String> = names
                        .iter()
                        .filter(|n| engine::is_united_states(n))
                        .cloned()
                        .collect();
                    let chosen = pick_default_node(&us, &selected);
                    if running {
                        e.write_config(&chosen)?;
                        e.reload_config()?;
                        e.select_node(&chosen)?;
                    }
                    let mut settings = e.load_settings();
                    settings.subscription = sub.clone();
                    settings.node = chosen.clone();
                    let _ = e.save_settings(&settings);
                    let traffic = e.load_traffic_text();
                    (us, chosen, traffic)
                };
                let count = names.len();
                let _ = tx.send(ProxyEvent::Nodes {
                    us_nodes: names,
                    selected: chosen,
                });
                let _ = tx.send(ProxyEvent::Traffic(if traffic.is_empty() {
                    "订阅已更新，无流量头".to_string()
                } else {
                    traffic
                }));
                let _ = tx.send(ProxyEvent::Log(timestamped(&format!(
                    "订阅已更新，美国节点 {count} 个"
                ))));
                Ok(())
            })();
            if let Err(err) = outcome {
                let _ = tx.send(ProxyEvent::Log(timestamped(&format!("刷新订阅失败：{err}"))));
            }
        });
    }

    /// 后台测速当前选中节点。
    fn spawn_test_current(&mut self) {
        if self.selected.is_empty() {
            self.push_log(timestamped("还没有美国节点"));
            return;
        }
        if !self.running {
            self.push_log(timestamped("请先启动 TUN，再测速"));
            return;
        }
        if !self.try_begin() {
            return;
        }
        let engine = Arc::clone(&self.engine);
        let tx = self.tx.clone();
        let name = self.selected.clone();
        thread::spawn(move || {
            let _done = DoneGuard(tx.clone());
            let delay = engine.lock().ok().and_then(|e| e.delay(&name));
            let _ = tx.send(ProxyEvent::Delay(delay));
            let text = match delay {
                Some(ms) => format!("{name}  {ms} ms"),
                None => format!("{name}  超时"),
            };
            let _ = tx.send(ProxyEvent::Log(timestamped(&text)));
        });
    }

    /// 后台优选最快稳定美国节点（未启动时自动先启动 TUN）。
    fn spawn_pick_fastest(&mut self) {
        if !self.try_begin() {
            return;
        }
        let engine = Arc::clone(&self.engine);
        let tx = self.tx.clone();
        let mut nodes = self.us_nodes.clone();
        let selected = self.selected.clone();
        let sub = self.subscription_draft.clone();
        let running = self.running;
        thread::spawn(move || {
            let _done = DoneGuard(tx.clone());
            let outcome = (|| -> Result<(), String> {
                if !running {
                    let (_, loaded) = start_core_flow(&engine, &tx, &selected, &sub)?;
                    nodes = loaded;
                }
                if nodes.is_empty() {
                    return Err("订阅里没有美国节点".to_string());
                }
                let mut best: Option<(String, u32)> = None;
                for name in &nodes {
                    let delay = engine.lock().ok().and_then(|e| e.delay(name));
                    match delay {
                        None => {
                            let _ = tx.send(ProxyEvent::Log(timestamped(&format!("{name}  超时"))));
                        }
                        Some(ms) if !engine::is_stable(Some(ms)) => {
                            let _ = tx.send(ProxyEvent::Log(timestamped(&format!(
                                "{name}  {ms} ms（过低，跳过）"
                            ))));
                        }
                        Some(ms) => {
                            let _ = tx.send(ProxyEvent::Log(timestamped(&format!("{name}  {ms} ms"))));
                            if best.as_ref().is_none_or(|(_, best_ms)| ms < *best_ms) {
                                best = Some((name.clone(), ms));
                            }
                        }
                    }
                }
                let Some((best_name, best_ms)) = best else {
                    return Err(format!(
                        "没有稳定的美国节点（超时或低于 {} ms）",
                        engine::MIN_STABLE_MS
                    ));
                };
                let e = engine.lock().map_err(|_| "引擎锁不可用".to_string())?;
                e.select_node(&best_name)?;
                let mut settings = e.load_settings();
                settings.node = best_name.clone();
                let _ = e.save_settings(&settings);
                let _ = tx.send(ProxyEvent::Selected(best_name.clone()));
                let _ = tx.send(ProxyEvent::Delay(Some(best_ms)));
                let _ = tx.send(ProxyEvent::Log(timestamped(&format!(
                    "稳定最快是 {best_name}（{best_ms} ms）"
                ))));
                Ok(())
            })();
            if let Err(err) = outcome {
                let _ = tx.send(ProxyEvent::Log(timestamped(&format!("优选失败：{err}"))));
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

/// 后台任务结束守卫：确保线程正常返回或异常退出时都会解除 UI 的“执行中”状态，并在 panic 时输出提示。
struct DoneGuard(mpsc::Sender<ProxyEvent>);

impl Drop for DoneGuard {
    fn drop(&mut self) {
        if std::thread::panicking() {
            let _ = self.0.send(ProxyEvent::Log(timestamped(
                "后台任务发生内部异常而中断，请检查网络或反馈排查",
            )));
        }
        let _ = self.0.send(ProxyEvent::Done);
    }
}

/// 启动内核的公共流程：确保内核就绪、写入配置、拉起进程、等待控制器并选中节点。
fn start_core_flow(
    engine: &Arc<Mutex<ProxyEngine>>,
    tx: &mpsc::Sender<ProxyEvent>,
    preferred: &str,
    subscription: &str,
) -> Result<(String, Vec<String>), String> {
    let (chosen, us_nodes, core_dir, log_path) = {
        let mut e = engine.lock().map_err(|_| "引擎锁不可用".to_string())?;
        let _ = tx.send(ProxyEvent::Log(timestamped("正在检查/解压代理内核...")));
        e.ensure_core()?;
        if !e.has_cache() {
            let _ = tx.send(ProxyEvent::Log(timestamped("正在下载订阅节点...")));
            let _ = e.load_nodes(true, subscription)?;
        }
        let names = e.load_nodes(false, subscription)?;
        let us_nodes: Vec<String> = names
            .iter()
            .filter(|n| engine::is_united_states(n))
            .cloned()
            .collect();
        let wanted = pick_default_node(&us_nodes, preferred);
        let chosen = e.write_config(&wanted)?;
        let traffic = e.load_traffic_text();
        if !traffic.is_empty() {
            let _ = tx.send(ProxyEvent::Traffic(traffic));
        }
        let _ = tx.send(ProxyEvent::Nodes {
            us_nodes: us_nodes.clone(),
            selected: chosen.clone(),
        });
        if crate::core::launch::is_elevated() {
            let _ = tx.send(ProxyEvent::Log(timestamped("正在启动 mihomo 内核...")));
        } else {
            let _ = tx.send(ProxyEvent::Log(timestamped(
                "正在请求管理员权限启动 mihomo 内核（请在 UAC 弹窗点“是”，若未弹出请看任务栏）...",
            )));
        }
        e.start_core()?;
        (
            chosen,
            us_nodes,
            e.core_dir().to_path_buf(),
            e.log_path().to_path_buf(),
        )
    };

    let _ = tx.send(ProxyEvent::Log(timestamped("正在等待控制器就绪（最长 12 秒）...")));
    let ready = engine.lock().map(|e| e.wait_ready(12)).unwrap_or(false);
    if !ready {
        return Err(format!(
            "控制器没有在 12 秒内就绪，请检查内核目录（{}）与日志（{}）",
            core_dir.display(),
            log_path.display()
        ));
    }
    if let Ok(e) = engine.lock() {
        e.select_node(&chosen)?;
        let mut settings: ProxySettings = e.load_settings();
        settings.node = chosen.clone();
        if !subscription.trim().is_empty() {
            settings.subscription = subscription.trim().to_string();
        }
        let _ = e.save_settings(&settings);
    }
    let _ = tx.send(ProxyEvent::Running(true));
    let _ = tx.send(ProxyEvent::Log(timestamped(&format!(
        "TUN 已启动，当前节点：{chosen}"
    ))));
    let _ = tx.send(ProxyEvent::Log(timestamped(
        "仅代理 Antigravity / Herdr 相关进程，其余 MATCH,DIRECT",
    )));
    Ok((chosen, us_nodes))
}

/// 优先选中当前/历史保存的美国节点，否则取第一个。
fn pick_default_node(us_nodes: &[String], preferred: &str) -> String {
    if !preferred.is_empty() && us_nodes.iter().any(|n| n == preferred) {
        return preferred.to_string();
    }
    us_nodes.first().cloned().unwrap_or_default()
}

/// 给日志加上本地时分秒前缀（无额外时间库依赖）。
fn timestamped(msg: &str) -> String {
    use windows::Win32::System::SystemInformation::GetLocalTime;
    let st = unsafe { GetLocalTime() };
    format!("[{:02}:{:02}:{:02}] {msg}", st.wHour, st.wMinute, st.wSecond)
}
