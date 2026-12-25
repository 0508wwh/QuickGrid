//! QuickGrid 主窗口：窗口生命周期、顶部分类导航与子页面路由。

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::egui::{self, Align, FontData, FontDefinitions, FontFamily, Frame, Key, Margin};

pub mod grid;
pub mod nav;
pub mod settings;
pub mod theme;
pub mod widgets;

use crate::core::autostart::{self, AutostartState};
use crate::core::config::{
    self, ColorScheme, Config, Shortcut, ShortcutKind, ThemeMode, TriggerMode,
};
use crate::core::hotkey::HotkeyRegistration;
use crate::core::icon::{IconCache, WindowIcons};
use crate::core::launch;
use crate::core::single_instance::{self, ActivationWatcher};
use crate::core::taskbar_trigger::TaskbarDoubleClickWatcher;
use crate::core::tray::Tray;
use crate::tools::proxy::ProxyPanel;
use nav::{drag_bar, nav_item, NavGlyph};

/// 顶部导航当前页。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Page {
    /// 自定义程序。
    Apps,
    /// 自定义文件夹。
    Folders,
    /// 自定义文件。
    Files,
    /// 最近打开。
    Recent,
    /// 内置工具：Gemini / Antigravity 代理。
    GeminiProxy,
    /// 热键与全局设置。
    Settings,
}

impl Page {
    /// 当前页对应的可添加类型。工具、最近和设置没有添加动作。
    pub(super) fn kind(self) -> Option<ShortcutKind> {
        match self {
            Self::Apps => Some(ShortcutKind::App),
            Self::Folders => Some(ShortcutKind::Folder),
            Self::Files => Some(ShortcutKind::File),
            Self::Recent | Self::GeminiProxy | Self::Settings => None,
        }
    }

    /// 根据快捷项类型反查对应页面。
    pub(super) fn from_kind(kind: ShortcutKind) -> Self {
        match kind {
            ShortcutKind::App => Self::Apps,
            ShortcutKind::Folder => Self::Folders,
            ShortcutKind::File => Self::Files,
        }
    }
}

/// 当前类型下的类别子标签筛选。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) enum CategoryFilter {
    /// 显示当前类型全部项目。
    #[default]
    All,
    /// 仅显示未设置类别的项目。
    Uncategorized,
    /// 仅显示指定类别的项目。
    Named(String),
}

/// 类别栏内联编辑状态（新建或重命名）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum CategoryEditor {
    /// 在指定类型下新建分类。
    Create {
        kind: ShortcutKind,
        draft: String,
        request_focus: bool,
    },
    /// 重命名指定类型下的已有分类。
    Rename {
        kind: ShortcutKind,
        old_name: String,
        draft: String,
        request_focus: bool,
    },
}

/// 快捷项卡片内联重命名状态。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct TileRename {
    /// 目标快捷项路径。
    pub path: PathBuf,
    /// 当前名称草稿。
    pub draft: String,
    /// 首帧请求输入焦点。
    pub request_focus: bool,
}

/// 主窗口状态。
pub struct LauncherApp {
    /// 用户配置。
    pub(super) config: Config,
    /// 已注册热键。
    hotkey: Option<HotkeyRegistration>,
    /// 任务栏左键双击监听。
    taskbar_watcher: TaskbarDoubleClickWatcher,
    /// 跨实例唤醒监听。
    activation_watcher: ActivationWatcher,
    /// 托盘。字段保持存活，避免图标被释放。
    _tray: Option<Tray>,
    /// 已设置的窗口大/小图标句柄（退出时自动释放 GDI 资源）。
    window_icons: Option<WindowIcons>,
    /// 顶部导航当前页。
    pub(super) page: Page,
    /// 设置页中的热键草稿。
    pub(super) hotkey_draft: String,
    /// 最近一次操作反馈。
    pub(super) status: String,
    /// 最近一次状态是否正常。
    pub(super) status_ok: bool,
    /// 内置 Gemini / Antigravity 代理工具面板。
    proxy: ProxyPanel,
    /// 异步图标纹理与存在性缓存。
    pub(super) icons: IconCache,
    /// 是否允许真正退出。
    allow_exit: bool,
    /// 窗口当前是否显示。隐藏后仍要自己记住，不能靠视口矩形判断。
    window_visible: bool,
    /// 当前窗口逻辑尺寸（用于居中弹出与尺寸记忆）。
    last_window_size: [f32; 2],
    /// 上次持久化窗口尺寸的时间，避免拖动缩放时频繁写盘。
    last_size_save: Instant,
    /// 当前分类的临时搜索词，不写入配置。
    pub(super) search: String,
    /// 下帧请求聚焦搜索框。
    pub(super) focus_search_next: bool,
    /// 键盘方向键当前高亮的卡片下标。
    pub(super) selected_tile_idx: Option<usize>,
    /// 程序、文件夹、文件各自当前选中的类别子标签。
    pub(super) selected_categories: [CategoryFilter; 3],
    /// 卡片菜单里输入新类别的临时草稿。
    pub(super) category_draft: String,
    /// 类别栏内联新建/重命名状态。
    pub(super) category_editor: Option<CategoryEditor>,
    /// 快捷项卡片内联重命名状态。
    pub(super) tile_rename: Option<TileRename>,
    /// 当前已解析并生效的主题快照。
    pub(super) active_theme: theme::ResolvedTheme,
    /// 上次检查 Windows 系统深浅色的时间。
    last_theme_check: Instant,
    /// 当前开机自启动状态（含路径漂移检测）。
    pub(super) autostart_state: AutostartState,
}

impl LauncherApp {
    /// 创建应用并按用户配置应用动态主题（默认跟随 Windows 浅色/深色模式）。
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        mut config: Config,
        start_visible: bool,
    ) -> Self {
        install_cjk_font(&cc.egui_ctx);
        let active_theme = theme::resolve(&cc.egui_ctx, config.theme_mode, config.color_scheme);
        theme::apply(&cc.egui_ctx, active_theme);
        let taskbar_watcher = TaskbarDoubleClickWatcher::start(
            cc.egui_ctx.clone(),
            config.trigger_mode.uses_taskbar_double_click(),
        );
        let activation_watcher = ActivationWatcher::start(cc.egui_ctx.clone());
        let (hotkey, mut status, mut status_ok) = if config.trigger_mode.uses_keyboard_hotkey() {
            match register_hotkey(&config.hotkey) {
                Ok(reg) => {
                    let msg = match config.trigger_mode {
                        TriggerMode::Both => {
                            format!("任务栏双击左键与热键 {} 已就绪", reg.label())
                        }
                        _ => format!("热键 {} 已就绪", reg.label()),
                    };
                    (Some(reg), msg, true)
                }
                Err(error) => (None, error, false),
            }
        } else {
            (None, "任务栏双击左键已就绪".to_owned(), true)
        };
        if let Some(warning) = config.load_warning.take() {
            status = warning;
            status_ok = false;
        }
        let tray = Tray::new().map_err(|error| tracing::warn!("{error}")).ok();
        let initial_size = config.window_size.unwrap_or([1040.0, 680.0]);
        Self {
            hotkey_draft: config.hotkey.clone(),
            config,
            hotkey,
            taskbar_watcher,
            activation_watcher,
            _tray: tray,
            window_icons: None,
            page: Page::Apps,
            status,
            status_ok,
            proxy: ProxyPanel::new(cc.egui_ctx.clone()),
            icons: IconCache::new(cc.egui_ctx.clone()),
            allow_exit: false,
            window_visible: start_visible,
            last_window_size: initial_size,
            last_size_save: Instant::now(),
            search: String::new(),
            focus_search_next: start_visible,
            selected_tile_idx: None,
            selected_categories: [
                CategoryFilter::All,
                CategoryFilter::All,
                CategoryFilter::All,
            ],
            category_draft: String::new(),
            category_editor: None,
            tile_rename: None,
            active_theme,
            last_theme_check: Instant::now(),
            autostart_state: autostart::status(),
        }
    }

    /// 原子保存配置；失败时写入日志并在底栏提示用户。
    pub(super) fn save_config(&mut self) {
        if let Err(err) = self.config.save(&config::config_path()) {
            tracing::error!(%err, "保存配置失败");
            self.status = format!("保存配置失败：{err}");
            self.status_ok = false;
        }
    }

    /// 同步当前主题快照到 egui Context；仅在变化或强制刷新时重写视觉样式。
    fn sync_theme(&mut self, ctx: &egui::Context, force: bool) {
        self.last_theme_check = Instant::now();
        let resolved = theme::resolve(ctx, self.config.theme_mode, self.config.color_scheme);
        if force || resolved != self.active_theme {
            theme::apply(ctx, resolved);
            self.active_theme = resolved;
            ctx.request_repaint();
        }
    }

    /// 切换外观模式（跟随 Windows / 浅色 / 深色）并持久化。
    pub(super) fn apply_theme_mode(&mut self, ctx: &egui::Context, mode: ThemeMode) {
        if self.config.theme_mode == mode {
            return;
        }
        self.config.theme_mode = mode;
        self.save_config();
        self.sync_theme(ctx, true);
        self.status = format!(
            "外观模式已改为：{}（当前 {}）",
            mode.label(),
            self.active_theme.badge_label()
        );
        self.status_ok = true;
    }

    /// 切换配色方案并持久化。
    pub(super) fn apply_color_scheme(&mut self, ctx: &egui::Context, scheme: ColorScheme) {
        if self.config.color_scheme == scheme {
            return;
        }
        self.config.color_scheme = scheme;
        self.save_config();
        self.sync_theme(ctx, true);
        self.status = format!("配色方案已改为：{}", scheme.label());
        self.status_ok = true;
    }

    /// 开启、关闭或修复当前用户的 Windows 开机自启动。
    pub(super) fn apply_autostart(&mut self, enabled: bool, force_repair: bool) {
        if !force_repair && self.autostart_state.is_enabled() == enabled {
            return;
        }
        match autostart::set_enabled(enabled) {
            Ok(()) => {
                self.autostart_state = autostart::status();
                self.status = if force_repair {
                    "已将开机自启动路径更新为当前程序位置".to_owned()
                } else if self.autostart_state.is_enabled() {
                    "已开启开机自启动（登录后静默驻留托盘）".to_owned()
                } else {
                    "已关闭开机自启动".to_owned()
                };
                self.status_ok = true;
            }
            Err(error) => {
                self.autostart_state = autostart::status();
                self.status = error;
                self.status_ok = false;
            }
        }
    }

    /// 打开路径。成功后记入最近使用并隐藏窗口。
    pub(super) fn open_path(&mut self, path: &Path, ctx: &egui::Context) {
        match launch::open_path(path) {
            Ok(()) => {
                self.config.remember(path);
                self.save_config();
                self.hide(ctx);
            }
            Err(error) => {
                self.status = error;
                self.status_ok = false;
            }
        }
    }

    /// 保存设置页中的热键。失败时保留旧热键。
    pub(super) fn apply_hotkey(&mut self) {
        let draft = self.hotkey_draft.trim().to_string();
        if !self.config.trigger_mode.uses_keyboard_hotkey() {
            self.config.hotkey = draft.clone();
            self.save_config();
            self.status = format!("已保存热键配置：{draft}");
            self.status_ok = true;
            return;
        }
        match register_hotkey(&draft) {
            Ok(registration) => {
                self.config.hotkey = draft;
                self.status = format!("热键已改为 {}", registration.label());
                self.status_ok = true;
                self.hotkey = Some(registration);
                self.save_config();
            }
            Err(error) => {
                self.status = error;
                self.status_ok = false;
            }
        }
    }

    /// 切换呼出触发方式并立即持久化。
    pub(super) fn apply_trigger_mode(&mut self, mode: TriggerMode) {
        if self.config.trigger_mode == mode {
            return;
        }
        self.config.trigger_mode = mode;
        self.taskbar_watcher.update(mode.uses_taskbar_double_click());
        if mode.uses_keyboard_hotkey() {
            if self.hotkey.is_none() {
                match register_hotkey(self.config.hotkey.trim()) {
                    Ok(registration) => {
                        self.hotkey = Some(registration);
                        self.status_ok = true;
                    }
                    Err(error) => {
                        self.status = error;
                        self.status_ok = false;
                        self.save_config();
                        return;
                    }
                }
            }
            let label = self
                .hotkey
                .as_ref()
                .map(|h| h.label())
                .unwrap_or_else(|| self.config.hotkey.clone());
            self.status = match mode {
                TriggerMode::Both => format!("已启用任务栏双击左键与热键 {label}"),
                _ => format!("呼出方式已改为热键 {label}"),
            };
            self.status_ok = true;
        } else {
            self.hotkey = None;
            self.status = "呼出方式已改为任务栏双击左键".to_owned();
            self.status_ok = true;
        }
        self.save_config();
    }

    /// 底部栏右侧显示的呼出与隐藏提示。
    pub(super) fn wakeup_hint(&self) -> String {
        let hotkey = self.hotkey.as_ref().map(|h| h.label()).unwrap_or_default();
        match self.config.trigger_mode {
            TriggerMode::TaskbarDoubleClick => "任务栏双击左键 呼出　 Esc 隐藏".to_owned(),
            TriggerMode::KeyboardHotkey => {
                if hotkey.is_empty() {
                    "Esc 隐藏".to_string()
                } else {
                    format!("{hotkey} 呼出　 Esc 隐藏")
                }
            }
            TriggerMode::Both => {
                if hotkey.is_empty() {
                    "任务栏双击左键 呼出　 Esc 隐藏".to_owned()
                } else {
                    format!("任务栏双击 / {hotkey} 呼出　 Esc 隐藏")
                }
            }
        }
    }

    /// 切换页面并重置页内临时编辑态。
    fn switch_page(&mut self, page: Page) {
        if self.page != page {
            self.search.clear();
            self.category_editor = None;
            self.tile_rename = None;
            self.selected_tile_idx = None;
            self.page = page;
            if page.kind().is_some() || page == Page::Recent {
                self.focus_search_next = true;
            }
        }
        if page == Page::GeminiProxy {
            self.proxy.on_show();
        } else if page == Page::Settings {
            self.autostart_state = autostart::status();
        }
    }

    /// 左侧为快捷分类，右侧为内置工具和设置，窄窗口也保留全部入口。
    fn navigation(&mut self, ui: &mut egui::Ui) {
        let mut clicked_page = None;
        let current = self.page;
        let proxy_running = self.proxy.is_running();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (page, label, glyph) in [
                (Page::Apps, "程序", NavGlyph::App),
                (Page::Folders, "文件夹", NavGlyph::Folder),
                (Page::Files, "文件", NavGlyph::File),
                (Page::Recent, "最近", NavGlyph::Recent),
            ] {
                if nav_item(ui, label, glyph, current == page, false).clicked() {
                    clicked_page = Some(page);
                }
            }
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if nav_item(ui, "设置", NavGlyph::Settings, current == Page::Settings, false)
                    .clicked()
                {
                    clicked_page = Some(Page::Settings);
                }
                if nav_item(
                    ui,
                    "Gemini 代理",
                    NavGlyph::Proxy,
                    current == Page::GeminiProxy,
                    proxy_running,
                )
                .clicked()
                {
                    clicked_page = Some(Page::GeminiProxy);
                }
            });
        });
        if let Some(page) = clicked_page {
            self.switch_page(page);
        }
    }

    /// 最近记录沿用打开顺序；找不到已配置的快捷项时按路径恢复显示信息。
    pub(super) fn recent_items(&self) -> Vec<Shortcut> {
        self.config
            .recents
            .iter()
            .map(|key| {
                let path = PathBuf::from(key);
                if let Some(item) = self
                    .config
                    .items
                    .iter()
                    .find(|item| config::paths_equal(&item.path, &path))
                {
                    return item.clone();
                }
                Shortcut {
                    name: path
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or(key)
                        .to_owned(),
                    kind: grid::infer_kind(&path),
                    path,
                    category: String::new(),
                    pinned: false,
                }
            })
            .collect()
    }

    /// 精准查找属于本进程的窗口 HWND 并设置品牌图标（不会误改前台其他窗口）。
    fn ensure_taskbar_icon(&mut self) {
        if self.window_icons.is_some() || !self.window_visible {
            return;
        }
        let Some(hwnd) = find_own_window_hwnd() else {
            return;
        };
        self.window_icons = WindowIcons::apply_to_hwnd(hwnd);
    }

    /// 记录窗口缩放后的尺寸，节流持久化到配置。
    fn track_window_size(&mut self, ctx: &egui::Context) {
        if !self.window_visible {
            return;
        }
        let Some(rect) = ctx.input(|i| i.viewport().inner_rect) else {
            return;
        };
        let size = [rect.width().round(), rect.height().round()];
        if size[0] < 700.0 || size[1] < 450.0 {
            return;
        }
        let delta = (size[0] - self.last_window_size[0]).abs()
            + (size[1] - self.last_window_size[1]).abs();
        if delta >= 4.0 && self.last_size_save.elapsed() >= Duration::from_secs(1) {
            self.last_window_size = size;
            self.config.window_size = Some(size);
            self.last_size_save = Instant::now();
            self.save_config();
        }
    }

    /// 托盘和热键共用：可见则隐藏，隐藏则显示。
    fn toggle(&mut self, ctx: &egui::Context) {
        if self.window_visible {
            self.hide(ctx);
        } else {
            self.show(ctx);
        }
    }

    /// 显示并聚焦窗口，位置在光标所在显示器居中。
    fn show(&mut self, ctx: &egui::Context) {
        if self.config.theme_mode == ThemeMode::System {
            self.sync_theme(ctx, false);
        }
        self.window_visible = true;
        if self.page.kind().is_some() || self.page == Page::Recent {
            self.focus_search_next = true;
        }
        show_window(ctx, self.last_window_size);
    }

    /// 隐藏窗口，程序继续驻留托盘。
    pub(super) fn hide(&mut self, ctx: &egui::Context) {
        self.window_visible = false;
        hide_window(ctx);
    }
}

impl eframe::App for LauncherApp {
    /// 隐藏期间降频轮询以降低 CPU 唤醒，同时响应热键、托盘、跨实例唤醒与代理后台消息。
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let repaint_interval = if self.window_visible {
            Duration::from_millis(120)
        } else {
            Duration::from_millis(450)
        };
        ctx.request_repaint_after(repaint_interval);

        self.ensure_taskbar_icon();
        self.icons.poll(ctx);
        self.proxy
            .poll(self.window_visible && self.page == Page::GeminiProxy);

        if self.window_visible
            && self.config.theme_mode == ThemeMode::System
            && self.last_theme_check.elapsed() >= Duration::from_secs(1)
        {
            self.sync_theme(ctx, false);
        }
        self.track_window_size(ctx);

        if Tray::quit_requested() {
            self.proxy.shutdown();
            self.allow_exit = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if self.activation_watcher.take_activated() {
            self.show(ctx);
        } else if hotkey_pressed(self.hotkey.as_ref())
            || self.taskbar_watcher.take_triggered()
            || Tray::toggle_requested()
        {
            self.toggle(ctx);
        }

        if ctx.input(|input| input.viewport().close_requested()) && !self.allow_exit {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.hide(ctx);
        }

        // 处理窗口拖拽文件
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .collect()
        });
        if !dropped.is_empty() {
            self.handle_dropped_files(dropped);
        }

        // 全局页内快捷键（Ctrl+1~6 切页、Ctrl+F 聚焦搜索、Esc 关闭编辑或隐藏）
        if self.window_visible {
            let (ctrl_page, ctrl_f, esc) = ctx.input(|i| {
                let ctrl = i.modifiers.ctrl && !i.modifiers.alt;
                let page = if ctrl {
                    if i.key_pressed(Key::Num1) {
                        Some(Page::Apps)
                    } else if i.key_pressed(Key::Num2) {
                        Some(Page::Folders)
                    } else if i.key_pressed(Key::Num3) {
                        Some(Page::Files)
                    } else if i.key_pressed(Key::Num4) {
                        Some(Page::Recent)
                    } else if i.key_pressed(Key::Num5) {
                        Some(Page::GeminiProxy)
                    } else if i.key_pressed(Key::Num6) {
                        Some(Page::Settings)
                    } else {
                        None
                    }
                } else {
                    None
                };
                (page, ctrl && i.key_pressed(Key::F), i.key_pressed(Key::Escape))
            });
            if let Some(target) = ctrl_page {
                self.switch_page(target);
            }
            if ctrl_f && (self.page.kind().is_some() || self.page == Page::Recent) {
                self.focus_search_next = true;
            }
            if esc {
                if self.category_editor.is_some() || self.tile_rename.is_some() {
                    self.category_editor = None;
                    self.tile_rename = None;
                } else {
                    self.hide(ctx);
                }
            }
        }
    }

    /// 绘制标题栏、顶部导航和当前页面。
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let p = self.active_theme.palette;
        let mut quit = false;
        let mut hide = false;
        let top_frame = Frame::new()
            .fill(p.surface)
            .inner_margin(Margin::symmetric(14, 0));
        egui::Panel::top("drag")
            .exact_size(40.0)
            .frame(top_frame)
            .show(ui, |ui| {
                let (bar_hide, bar_quit) = drag_bar(ui);
                hide = bar_hide;
                quit = bar_quit;
            });
        if hide {
            self.hide(ui.ctx());
        }
        if quit {
            self.proxy.shutdown();
            self.allow_exit = true;
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
        }

        egui::Panel::top("nav")
            .exact_size(42.0)
            .frame(Frame::new().fill(p.surface).inner_margin(Margin::symmetric(14, 0)))
            .show(ui, |ui| self.navigation(ui));

        let main_frame = Frame::new()
            .fill(p.bg)
            .inner_margin(Margin {
                left: 18,
                right: 18,
                top: 16,
                bottom: 12,
            });
        egui::CentralPanel::default()
            .frame(main_frame)
            .show(ui, |ui| match self.page {
                Page::Apps | Page::Folders | Page::Files | Page::Recent => self.show_grid(ui),
                Page::GeminiProxy => self.proxy.show(ui),
                Page::Settings => self.show_settings(ui),
            });
    }
}

/// 精准查找属于当前进程的 QuickGrid 主窗口句柄。
fn find_own_window_hwnd() -> Option<windows::Win32::Foundation::HWND> {
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId};

    let title: Vec<u16> = single_instance::WINDOW_TITLE
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let hwnd = unsafe { FindWindowW(None, PCWSTR(title.as_ptr())).ok()? };
    if hwnd == HWND::default() {
        return None;
    }
    let mut pid: u32 = 0;
    unsafe {
        let _ = GetWindowThreadProcessId(hwnd, Some(&mut pid));
    }
    if pid == std::process::id() {
        Some(hwnd)
    } else {
        None
    }
}

/// 安装系统中文字体，避免名称显示为方框。
fn install_cjk_font(ctx: &egui::Context) {
    let candidates = [
        r"C:\Windows\Fonts\msyh.ttc",
        r"C:\Windows\Fonts\msyh.ttf",
        r"C:\Windows\Fonts\simhei.ttf",
    ];
    let Some(bytes) = candidates.iter().find_map(|path| std::fs::read(path).ok()) else {
        tracing::warn!("未找到中文字体，界面中文可能无法显示");
        return;
    };
    let mut fonts = FontDefinitions::default();
    fonts
        .font_data
        .insert("cjk".to_string(), FontData::from_owned(bytes).into());
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        fonts
            .families
            .entry(family)
            .or_default()
            .insert(0, "cjk".to_string());
    }
    ctx.set_fonts(fonts);
}

/// 注册热键。调用方决定是否替换旧注册。
fn register_hotkey(text: &str) -> Result<HotkeyRegistration, String> {
    HotkeyRegistration::register(text)
}

/// 当前热键是否在本帧按下。
fn hotkey_pressed(hotkey: Option<&HotkeyRegistration>) -> bool {
    let Some(hotkey) = hotkey else {
        return false;
    };
    global_hotkey::GlobalHotKeyEvent::receiver()
        .try_iter()
        .any(|event| event.id == hotkey.id() && event.state == global_hotkey::HotKeyState::Pressed)
}

/// 显示并聚焦窗口，位置落到光标所在显示器居中。
fn show_window(ctx: &egui::Context, window_size: [f32; 2]) {
    if let Some((x, y)) = launch::cursor_monitor_center_pos((window_size[0], window_size[1])) {
        ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(x, y)));
    }
    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    ctx.request_repaint();
}

/// 隐藏窗口，程序继续驻留托盘。
fn hide_window(ctx: &egui::Context) {
    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
}
