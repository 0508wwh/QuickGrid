//! QuickGrid 主窗口：顶部分类导航、快捷网格与内置工具路由。

use std::path::{Path, PathBuf};
use std::time::Duration;

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId,
    Frame, Key, Margin, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, Vec2,
};

pub mod theme;
pub mod widgets;

use crate::core::config::{self, Config, Shortcut, ShortcutKind};
use crate::core::hotkey::HotkeyRegistration;
use crate::core::icon::IconCache;
use crate::core::launch;
use crate::core::tray::Tray;
use crate::tools::proxy::ProxyPanel;
use widgets::{
    category_chip, empty_state, footer_bar, ghost_bar_button, primary_button, sample_chip,
    status_dot,
};

/// 顶部导航当前页。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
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

/// 当前类型下的类别子标签筛选。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
enum CategoryFilter {
    /// 显示当前类型全部项目。
    #[default]
    All,
    /// 仅显示未设置类别的项目。
    Uncategorized,
    /// 仅显示指定类别的项目。
    Named(String),
}

/// 主窗口状态。
pub struct LauncherApp {
    /// 用户配置。
    config: Config,
    /// 已注册热键。
    hotkey: Option<HotkeyRegistration>,
    /// 托盘。字段保持存活，避免图标被释放。
    _tray: Option<Tray>,
    /// 顶部导航当前页。
    page: Page,
    /// 设置页中的热键草稿。
    hotkey_draft: String,
    /// 最近一次操作反馈。
    status: String,
    /// 最近一次热键状态是否正常。
    status_ok: bool,
    /// 内置 Gemini / Antigravity 代理工具面板。
    proxy: ProxyPanel,
    /// 程序/文件图标纹理缓存。
    icons: IconCache,
    /// 是否允许真正退出。
    allow_exit: bool,
    /// 窗口当前是否显示。隐藏后仍要自己记住，不能靠视口矩形判断。
    window_visible: bool,
    /// 任务栏图标是否已经设上。窗口句柄可能晚一帧才可用。
    taskbar_icon_set: bool,
    /// 当前分类的临时搜索词，不写入配置。
    search: String,
    /// 程序、文件夹、文件各自当前选中的类别子标签。
    selected_categories: [CategoryFilter; 3],
    /// 卡片菜单里输入新类别的临时草稿。
    category_draft: String,
}

impl LauncherApp {
    /// 创建应用并套用浅色主题。
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        install_cjk_font(&cc.egui_ctx);
        cc.egui_ctx.set_visuals(theme::panel_visuals());
        let config = Config::load(&config::config_path());
        let hotkey = register_hotkey(&config.hotkey);
        let (status, status_ok) = match &hotkey {
            Ok(_) => ("热键已就绪".to_owned(), true),
            Err(error) => (error.clone(), false),
        };
        let tray = Tray::new().map_err(|error| tracing::warn!("{error}")).ok();
        Self {
            hotkey_draft: config.hotkey.clone(),
            config,
            hotkey: hotkey.ok(),
            _tray: tray,
            page: Page::Apps,
            status,
            status_ok,
            proxy: ProxyPanel::new(),
            icons: IconCache::default(),
            allow_exit: false,
            window_visible: true,
            taskbar_icon_set: false,
            search: String::new(),
            selected_categories: [CategoryFilter::All, CategoryFilter::All, CategoryFilter::All],
            category_draft: String::new(),
        }
    }

    /// 打开路径。成功后记入最近使用并隐藏窗口。
    fn open_path(&mut self, path: &Path, ctx: &egui::Context) {
        match launch::open_path(path) {
            Ok(()) => {
                self.config.remember(path);
                let _ = self.config.save(&config::config_path());
                self.hide(ctx);
            }
            Err(error) => {
                self.status = error;
                self.status_ok = false;
            }
        }
    }

    /// 选择并添加一个程序、文件夹或文件；若当前选中具体类别，则自动归入该类别。
    fn add_current(&mut self) {
        let Some(kind) = self.page.kind() else {
            return;
        };
        let Some(path) = pick_path(kind) else {
            return;
        };
        let name = path
            .file_stem()
            .or_else(|| path.file_name())
            .and_then(|name| name.to_str())
            .unwrap_or(kind.label())
            .to_string();
        let category = match &self.selected_categories[kind_index(kind)] {
            CategoryFilter::Named(cat) => cat.clone(),
            CategoryFilter::All | CategoryFilter::Uncategorized => String::new(),
        };
        self.config.add_with_category(name, path, kind, category);
        self.search.clear();
        let _ = self.config.save(&config::config_path());
        self.status = format!("已添加{}", kind.label());
        self.status_ok = true;
    }

    /// 保存设置页中的热键。失败时保留旧热键。
    fn apply_hotkey(&mut self) {
        let draft = self.hotkey_draft.trim();
        match register_hotkey(draft) {
            Ok(registration) => {
                self.config.hotkey = draft.to_string();
                self.status = format!("热键已改为 {}", registration.label());
                self.status_ok = true;
                self.hotkey = Some(registration);
                let _ = self.config.save(&config::config_path());
            }
            Err(error) => {
                self.status = error;
                self.status_ok = false;
            }
        }
    }

    /// 左侧为快捷分类，右侧为内置工具和设置，窄窗口也保留全部入口。
    fn navigation(&mut self, ui: &mut egui::Ui) {
        let mut tab = |ui: &mut egui::Ui, page, label, glyph| {
            let running = page == Page::GeminiProxy && self.proxy.is_running();
            if nav_item(ui, label, glyph, self.page == page, running).clicked() {
                if self.page != page {
                    self.search.clear();
                    self.page = page;
                }
                if page == Page::GeminiProxy {
                    self.proxy.on_show();
                }
            }
        };
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            tab(ui, Page::Apps, "程序", NavGlyph::App);
            tab(ui, Page::Folders, "文件夹", NavGlyph::Folder);
            tab(ui, Page::Files, "文件", NavGlyph::File);
            tab(ui, Page::Recent, "最近", NavGlyph::Recent);
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                tab(ui, Page::Settings, "设置", NavGlyph::Settings);
                tab(ui, Page::GeminiProxy, "Gemini 代理", NavGlyph::Proxy);
            });
        });
    }

    /// 最近记录沿用打开顺序；找不到已配置的快捷项时按路径恢复显示信息。
    fn recent_items(&self) -> Vec<Shortcut> {
        self.config.recents.iter().map(|key| {
            let path = PathBuf::from(key);
            if let Some(item) = self.config.items.iter().find(|item| item.path == path) {
                return item.clone();
            }
            Shortcut {
                name: path.file_name().and_then(|n| n.to_str()).unwrap_or(key).to_owned(),
                kind: infer_kind(&path),
                path,
                category: String::new(),
            }
        }).collect()
    }

    /// 快捷分类和最近记录共用搜索及网格；最近页只允许打开。
    fn show_grid(&mut self, ui: &mut egui::Ui) {
        let kind = self.page.kind();
        let title = kind.map_or("最近", |k| k.label());
        let mut add = false;
        let mut changed = false;
        let mut enter = false;
        let count_pos = ui.horizontal(|ui| {
            let heading = ui.label(RichText::new(title).strong().size(20.0));
            let count_pos = heading.rect.right_center() + Vec2::new(10.0, 1.0);
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                if kind.is_some() {
                    add = primary_button(ui, &format!("＋ 添加{title}")).clicked();
                }
                let edit = egui::TextEdit::singleline(&mut self.search)
                    .id_salt("shortcut_search")
                    .hint_text(format!("搜索{title}"))
                    .desired_width(170.0)
                    .margin(Margin::symmetric(10, 7));
                let response = ui.add(edit).on_hover_text("按名称或路径搜索，回车打开第一项");
                changed = response.changed();
                enter = response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            });
            count_pos
        }).inner;
        if add {
            self.add_current();
        }

        let mut items = match kind {
            Some(k) => self.config.of_kind(k).into_iter().cloned().collect(),
            None => self.recent_items(),
        };
        let categories = kind.map(|k| self.config.categories_of(k)).unwrap_or_default();
        if let Some(k) = kind {
            let idx = kind_index(k);
            let has_uncat = self.config.has_uncategorized(k);
            let valid = match &self.selected_categories[idx] {
                CategoryFilter::All => true,
                CategoryFilter::Uncategorized => has_uncat,
                CategoryFilter::Named(cat) => categories.iter().any(|c| c == cat),
            };
            if !valid {
                self.selected_categories[idx] = CategoryFilter::All;
            }

            ui.add_space(10.0);
            let total = items.len();
            let uncat_count = items.iter().filter(|i| i.category.trim().is_empty()).count();
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                let all_selected = self.selected_categories[idx] == CategoryFilter::All;
                if category_chip(ui, &format!("全部 ({total})"), all_selected).clicked() {
                    self.selected_categories[idx] = CategoryFilter::All;
                    changed = true;
                }
                for cat in &categories {
                    let count = items.iter().filter(|i| i.category.trim() == cat).count();
                    let selected = matches!(&self.selected_categories[idx], CategoryFilter::Named(cur) if cur == cat);
                    if category_chip(ui, &format!("{cat} ({count})"), selected).clicked() {
                        self.selected_categories[idx] = CategoryFilter::Named(cat.clone());
                        changed = true;
                    }
                }
                if has_uncat {
                    let selected = self.selected_categories[idx] == CategoryFilter::Uncategorized;
                    if category_chip(ui, &format!("未分类 ({uncat_count})"), selected).clicked() {
                        self.selected_categories[idx] = CategoryFilter::Uncategorized;
                        changed = true;
                    }
                }
            });

            match &self.selected_categories[idx] {
                CategoryFilter::All => {}
                CategoryFilter::Uncategorized => {
                    items.retain(|item| item.category.trim().is_empty());
                }
                CategoryFilter::Named(cat) => {
                    items.retain(|item| item.category.trim() == cat);
                }
            }
        }

        let query = self.search.trim().to_lowercase();
        if !query.is_empty() {
            items.retain(|item| {
                item.name.to_lowercase().contains(&query)
                    || item.category.to_lowercase().contains(&query)
                    || item.path.to_string_lossy().to_lowercase().contains(&query)
            });
        }
        ui.add_space(10.0);
        ui.painter().text(count_pos, Align2::LEFT_CENTER, format!("{} 项", items.len()), FontId::proportional(12.0), theme::MUTED);
        let mut open = if enter { items.first().map(|item| item.path.clone()) } else { None };
        let mut remove = None;
        let mut set_category = None;
        let height = (ui.available_height() - 32.0).max(0.0);
        ui.allocate_ui(Vec2::new(ui.available_width(), height), |ui| {
            ui.set_min_height(height);
            if items.is_empty() {
                let message = if !query.is_empty() {
                    "没有匹配的项目".to_owned()
                } else if kind.is_some() {
                    format!("还没有{title}，点右上角添加")
                } else {
                    "还没有打开记录".to_owned()
                };
                empty_state(ui, &message);
                return;
            }

            let gap = 10.0;
            let columns = ((ui.available_width() + gap) / 118.0).floor().max(1.0) as usize;
            // 紧凑网格，放大窗口后同屏展示更多项目。
            let tile_height = if height < 320.0 { 74.0 } else { 86.0 };
            ui.spacing_mut().item_spacing = Vec2::splat(gap);
            let row_count = items.len().div_ceil(columns);
            let mut scroll = ScrollArea::vertical().id_salt(title).auto_shrink([false, false]);
            if changed {
                scroll = scroll.vertical_scroll_offset(0.0);
            }
            // 只为可见行提取 Shell 图标，宽度按实际滚动区分配，余量留给浮动滚动条。
            scroll.show_rows(ui, tile_height, row_count, |ui, rows| {
                let scroll_space = if row_count as f32 * (tile_height + gap) - gap > height { 8.0 } else { 0.0 };
                let width = ((ui.available_width() - scroll_space + gap) / columns as f32 - gap).floor();
                for row in rows {
                    ui.horizontal(|ui| {
                        for item in items.iter().skip(row * columns).take(columns) {
                            let icon = self.icons.get(ui.ctx(), &item.path);
                            let size = Vec2::new(width, tile_height);
                            match shortcut_tile(
                                ui,
                                item,
                                icon,
                                size,
                                kind.is_some(),
                                &categories,
                                &mut self.category_draft,
                            ) {
                                Some(TileAction::Open) => open = Some(item.path.clone()),
                                Some(TileAction::Remove) => remove = Some(item.path.clone()),
                                Some(TileAction::SetCategory(cat)) => {
                                    set_category = Some((item.path.clone(), cat));
                                }
                                None => {}
                            }
                        }
                    });
                }
            });
        });

        let hotkey = self.hotkey.as_ref().map(|h| h.label()).unwrap_or_default();
        let hint = if hotkey.is_empty() {
            "Esc 隐藏".to_string()
        } else {
            format!("{hotkey} 呼出　 Esc 隐藏")
        };
        footer_bar(ui, &self.status, &hint, self.status_ok);
        if let Some(path) = remove {
            self.config.remove(&path);
            let _ = self.config.save(&config::config_path());
        } else if let Some((path, cat)) = set_category {
            self.config.set_category(&path, &cat);
            let _ = self.config.save(&config::config_path());
            self.status = if cat.is_empty() {
                "已移至未分类".to_owned()
            } else {
                format!("已归入分类：{cat}")
            };
            self.status_ok = true;
        } else if let Some(path) = open {
            self.open_path(&path, ui.ctx());
        }
    }

    /// 绘制热键设置。
    fn show_settings(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new("设置").strong().size(18.0).color(theme::TEXT));
            ui.label(RichText::new("热键与行为").size(12.0).color(theme::MUTED));
        });
        ui.add_space(12.0);

        let body_height = (ui.available_height() - 30.0).max(0.0);
        ui.allocate_ui(Vec2::new(ui.available_width(), body_height), |ui| {
            Frame::new()
                .fill(theme::SURFACE)
                .stroke(Stroke::new(1.0, theme::CARD_BORDER))
                .corner_radius(CornerRadius::same(10))
                .inner_margin(Margin::same(16))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new("全局呼出热键").strong().size(13.0).color(theme::TEXT));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        let edit = egui::TextEdit::singleline(&mut self.hotkey_draft)
                            .desired_width(240.0)
                            .margin(Margin::symmetric(10, 7));
                        ui.add(edit);
                        ui.add_space(4.0);
                        if primary_button(ui, "保存").clicked() {
                            self.apply_hotkey();
                        }
                    });
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("常用示例：").size(11.5).color(theme::MUTED));
                        for sample in ["alt+Space", "ctrl+shift+Space"] {
                            if sample_chip(ui, sample).clicked() {
                                self.hotkey_draft = sample.to_string();
                            }
                        }
                    });
                    ui.add_space(14.0);
                    Frame::new()
                        .fill(theme::HINT_BG)
                        .stroke(Stroke::new(1.0, theme::DIVIDER))
                        .corner_radius(CornerRadius::same(8))
                        .inner_margin(Margin::symmetric(12, 9))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                let dot_color = if self.status_ok {
                                    theme::OK_DOT
                                } else {
                                    theme::DANGER_FG
                                };
                                status_dot(ui, dot_color);
                                ui.label(
                                    RichText::new(format!("{}（按下后在光标所在显示器弹出）", self.status))
                                        .size(12.0)
                                        .color(theme::TEXT),
                                );
                            });
                        });
                });
        });

        footer_bar(ui, &self.status, "Esc 隐藏到托盘", self.status_ok);
    }

    /// 把品牌图标设到当前窗口，任务栏和 Alt-Tab 才会换掉默认图标。
    fn ensure_taskbar_icon(&mut self) {
        if self.taskbar_icon_set {
            return;
        }
        use windows::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, SendMessageW, ICON_BIG, ICON_SMALL, WM_SETICON,
        };
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        let hwnd = unsafe { GetForegroundWindow() };
        if hwnd.0.is_null() {
            return;
        }
        let Some((big, small)) = crate::core::icon::brand_window_icons() else {
            return;
        };
        unsafe {
            let _ = SendMessageW(hwnd, WM_SETICON, Some(WPARAM(ICON_BIG as usize)), Some(LPARAM(big.0 as isize)));
            let _ = SendMessageW(hwnd, WM_SETICON, Some(WPARAM(ICON_SMALL as usize)), Some(LPARAM(small.0 as isize)));
        }
        self.taskbar_icon_set = true;
    }

    /// 托盘和热键共用：可见则隐藏，隐藏则显示。
    fn toggle(&mut self, ctx: &egui::Context) {
        if self.window_visible {
            self.hide(ctx);
        } else {
            self.show(ctx);
        }
    }

    /// 显示并聚焦窗口，位置落到光标所在显示器。
    fn show(&mut self, ctx: &egui::Context) {
        self.window_visible = true;
        show_window(ctx);
    }

    /// 隐藏窗口，程序继续驻留托盘。
    fn hide(&mut self, ctx: &egui::Context) {
        self.window_visible = false;
        hide_window(ctx);
    }
}

impl eframe::App for LauncherApp {
    /// 隐藏期间仍处理热键、托盘与代理后台消息。
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        ctx.request_repaint_after(Duration::from_millis(120));
        self.ensure_taskbar_icon();
        self.proxy.poll();
        if Tray::quit_requested() {
            self.proxy.shutdown();
            self.allow_exit = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if hotkey_pressed(self.hotkey.as_ref()) || Tray::toggle_requested() {
            self.toggle(ctx);
        }
        if ctx.input(|input| input.viewport().close_requested()) && !self.allow_exit {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.hide(ctx);
        }
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            self.hide(ctx);
        }
    }

    /// 绘制标题栏、顶部导航和当前页面。
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let mut quit = false;
        let mut hide = false;
        let top_frame = Frame::new()
            .fill(theme::SURFACE)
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
            .frame(Frame::new().fill(theme::SURFACE).inner_margin(Margin::symmetric(14, 0)))
            .show(ui, |ui| self.navigation(ui));

        let main_frame = Frame::new()
            .fill(theme::BG)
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

impl Page {
    /// 当前页对应的可添加类型。工具、最近和设置没有添加动作。
    fn kind(self) -> Option<ShortcutKind> {
        match self {
            Self::Apps => Some(ShortcutKind::App),
            Self::Folders => Some(ShortcutKind::Folder),
            Self::Files => Some(ShortcutKind::File),
            Self::Recent | Self::GeminiProxy | Self::Settings => None,
        }
    }
}

/// 根据路径特征推断最近记录的显示类型。
fn infer_kind(path: &Path) -> ShortcutKind {
    if path.is_dir() {
        return ShortcutKind::Folder;
    }
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase());
    match ext.as_deref() {
        Some("exe" | "lnk" | "bat" | "cmd") => ShortcutKind::App,
        _ => ShortcutKind::File,
    }
}

/// 返回项目类型对应的徽章文字、背景色和前景色。
fn kind_badge(kind: ShortcutKind) -> (&'static str, Color32, Color32) {
    match kind {
        ShortcutKind::App => ("程", theme::APP_BG, theme::APP_FG),
        ShortcutKind::Folder => ("夹", theme::DIR_BG, theme::DIR_FG),
        ShortcutKind::File => ("文", theme::FILE_BG, theme::FILE_FG),
    }
}

/// 按类型弹出系统选择框。
fn pick_path(kind: ShortcutKind) -> Option<PathBuf> {
    let dialog = rfd::FileDialog::new();
    match kind {
        ShortcutKind::App => dialog
            .set_title("添加程序")
            .add_filter("程序", &["exe", "lnk"])
            .pick_file(),
        ShortcutKind::Folder => dialog.set_title("添加文件夹").pick_folder(),
        ShortcutKind::File => dialog.set_title("添加文件").pick_file(),
    }
}

/// 绘制顶部拖动条。按住空白处移动窗口。
fn drag_bar(ui: &mut egui::Ui) -> (bool, bool) {
    let bar_rect = ui.max_rect();
    let painter = ui.painter();

    painter.line_segment(
        [bar_rect.left_bottom(), bar_rect.right_bottom()],
        Stroke::new(1.0, theme::DIVIDER),
    );

    let logo_rect = Rect::from_center_size(
        bar_rect.left_center() + Vec2::new(10.0, 0.0),
        Vec2::splat(20.0),
    );
    paint_brand_mark(painter, logo_rect);
    painter.text(
        logo_rect.right_center() + Vec2::new(8.0, 0.0),
        Align2::LEFT_CENTER,
        "QuickGrid",
        FontId::proportional(13.0),
        theme::TEXT,
    );

    let quit_rect = Rect::from_center_size(
        bar_rect.right_center() + Vec2::new(-24.0, 0.0),
        Vec2::new(48.0, 26.0),
    );
    let hide_rect = Rect::from_center_size(
        quit_rect.left_center() + Vec2::new(-28.0, 0.0),
        Vec2::new(48.0, 26.0),
    );
    let drag_rect = Rect::from_min_max(
        bar_rect.min,
        egui::pos2(hide_rect.left() - 6.0, bar_rect.max.y),
    );

    let drag_resp = ui.interact(drag_rect, ui.scope_id().with("drag_area"), Sense::drag());
    if drag_resp.drag_started() {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }

    let hide_resp = ghost_bar_button(ui, hide_rect, "hide_btn", "隐藏", false);
    let quit_resp = ghost_bar_button(ui, quit_rect, "quit_btn", "退出", true);
    (hide_resp.clicked(), quit_resp.clicked())
}

/// 顶部分类图标种类。
enum NavGlyph {
    /// 程序。
    App,
    /// 文件夹。
    Folder,
    /// 文件。
    File,
    /// 最近。
    Recent,
    /// 代理。
    Proxy,
    /// 设置。
    Settings,
}

/// 顶部分类页签。选中项带下划线，代理运行时额外显示状态点。
fn nav_item(
    ui: &mut egui::Ui,
    label: &str,
    glyph: NavGlyph,
    selected: bool,
    running: bool,
) -> egui::Response {
    let color = if selected { theme::ACCENT_DARK } else { theme::NAV_TEXT };
    let painter = ui.painter().clone();
    let text = painter.layout_no_wrap(label.to_owned(), FontId::proportional(14.0), color);
    let width = text.size().x + 50.0 + if running { 13.0 } else { 0.0 };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 42.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, label));
    if response.hovered() || response.has_focus() {
        painter.rect_filled(rect.shrink2(Vec2::new(1.0, 3.0)), 7, theme::NAV_HOVER);
    }
    if selected {
        let bar = Rect::from_center_size(rect.center_bottom() - Vec2::new(0.0, 1.5), Vec2::new(width - 16.0, 3.0));
        painter.rect_filled(bar, 2, theme::ACCENT);
    }
    paint_nav_glyph(&painter, rect.left_center() + Vec2::new(20.0, 0.0), glyph, color);
    painter.galley(rect.left_center() + Vec2::new(35.0, -text.size().y / 2.0), text, color);
    if running {
        painter.circle_filled(rect.right_center() - Vec2::new(14.0, 0.0), 3.5, theme::OK_DOT);
        response.on_hover_text("Gemini 代理运行中")
    } else {
        response
    }
}

/// 绘制左上角品牌标记：方案 A 晴空圆角四格（右上天青亮格）。
fn paint_brand_mark(painter: &egui::Painter, rect: Rect) {
    painter.rect_filled(rect, CornerRadius::same(5), theme::ACCENT);
    painter.rect_stroke(
        rect,
        CornerRadius::same(5),
        Stroke::new(1.0, Color32::from_white_alpha(56)),
        StrokeKind::Inside,
    );
    let cell = 4.6;
    let gap = 1.4;
    let origin = rect.center() - Vec2::splat(cell + gap / 2.0);
    let cells = [
        (0, 0, Color32::WHITE),
        (1, 0, Color32::from_rgb(86, 200, 250)),
        (0, 1, Color32::from_white_alpha(115)),
        (1, 1, Color32::WHITE),
    ];
    for (col, row, color) in cells {
        let min = origin + Vec2::new(col as f32 * (cell + gap), row as f32 * (cell + gap));
        painter.rect_filled(
            Rect::from_min_size(min, Vec2::splat(cell)),
            CornerRadius::same(1),
            color,
        );
    }
}

/// 在导航项左侧画一个 12 像素的线框图标。
fn paint_nav_glyph(painter: &egui::Painter, center: egui::Pos2, glyph: NavGlyph, color: Color32) {
    let stroke = Stroke::new(1.4, color);
    let r = Rect::from_center_size(center, Vec2::splat(12.0));
    match glyph {
        NavGlyph::App => {
            painter.rect_stroke(r, CornerRadius::same(2), stroke, StrokeKind::Inside);
            painter.line_segment([r.left_top() + Vec2::new(0.0, 3.0), r.right_top() + Vec2::new(0.0, 3.0)], stroke);
        }
        NavGlyph::Folder => {
            let tab = Rect::from_min_max(r.left_top(), r.left_top() + Vec2::new(5.0, 3.0));
            painter.rect_stroke(tab, CornerRadius::same(1), stroke, StrokeKind::Inside);
            painter.rect_stroke(
                Rect::from_min_max(r.left_top() + Vec2::new(0.0, 2.5), r.right_bottom()),
                CornerRadius::same(1),
                stroke,
                StrokeKind::Inside,
            );
        }
        NavGlyph::File => {
            painter.line_segment([r.left_top() + Vec2::new(2.0, 1.0), r.right_top() + Vec2::new(-3.0, 1.0)], stroke);
            painter.line_segment([r.right_top() + Vec2::new(-3.0, 1.0), r.right_top() + Vec2::new(-3.0, 4.0)], stroke);
            painter.line_segment([r.right_top() + Vec2::new(-3.0, 4.0), r.right_bottom() + Vec2::new(-1.0, -1.0)], stroke);
            painter.line_segment([r.left_top() + Vec2::new(2.0, 1.0), r.left_bottom() + Vec2::new(2.0, -1.0)], stroke);
            painter.line_segment([r.left_bottom() + Vec2::new(2.0, -1.0), r.right_bottom() + Vec2::new(-1.0, -1.0)], stroke);
        }
        NavGlyph::Recent => {
            painter.circle_stroke(center, 5.0, stroke);
            painter.line_segment([center, center + Vec2::new(0.0, -3.2)], stroke);
            painter.line_segment([center, center + Vec2::new(2.6, 1.2)], stroke);
        }
        NavGlyph::Proxy => {
            painter.circle_stroke(center + Vec2::new(-2.2, 0.0), 3.2, stroke);
            painter.circle_stroke(center + Vec2::new(2.2, 0.0), 3.2, stroke);
        }
        NavGlyph::Settings => {
            painter.circle_stroke(center, 2.2, stroke);
            for offset in [Vec2::new(0.0, -4.6), Vec2::new(4.6, 0.0), Vec2::new(0.0, 4.6), Vec2::new(-4.6, 0.0)] {
                painter.line_segment([center + offset * 0.55, center + offset], stroke);
            }
        }
    }
}

/// 项目类型在数组中的下标。
fn kind_index(kind: ShortcutKind) -> usize {
    match kind {
        ShortcutKind::App => 0,
        ShortcutKind::Folder => 1,
        ShortcutKind::File => 2,
    }
}

/// 卡片只报告意图，配置更新、启动与隐藏统一交给主窗口。
enum TileAction {
    Open,
    Remove,
    SetCategory(String),
}

/// 紧凑大图标快捷卡片。图标纹理由缓存持有，名称超宽时省略，悬停显示完整路径。
fn shortcut_tile(
    ui: &mut egui::Ui,
    item: &Shortcut,
    icon: Option<&egui::TextureHandle>,
    size: Vec2,
    removable: bool,
    categories: &[String],
    category_draft: &mut String,
) -> Option<TileAction> {
    let (_, rect) = ui.allocate_space(size);
    let id = ui.make_persistent_id(&item.path);
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &item.name));
    let more = removable.then(|| {
        let area = Rect::from_min_size(rect.right_top() + Vec2::new(-26.0, 2.0), Vec2::new(24.0, 22.0));
        ui.interact(area, id.with("more"), Sense::click())
    });
    let active = response.hovered() || response.has_focus()
        || more.as_ref().is_some_and(|m| m.hovered() || m.has_focus());
    let painter = ui.painter();
    let (fill, border) = if active {
        (theme::CARD_HOVER, theme::CARD_HOVER_BORDER)
    } else {
        (theme::SURFACE, theme::CARD_BORDER)
    };
    painter.rect_filled(rect, 10, fill);
    painter.rect_stroke(rect, 10, Stroke::new(1.0, border), StrokeKind::Inside);

    let compact = size.y < 80.0;
    let center = rect.center() - Vec2::new(0.0, if compact { 9.0 } else { 11.0 });
    let icon_rect = Rect::from_center_size(center, Vec2::splat(if compact { 28.0 } else { 32.0 }));
    if let Some(texture) = icon {
        painter.image(texture.id(), icon_rect, Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)), Color32::WHITE);
    } else {
        let (mark, bg, fg) = kind_badge(item.kind);
        painter.rect_filled(icon_rect, 8, bg);
        painter.text(center, Align2::CENTER_CENTER, mark, FontId::proportional(14.0), fg);
    }

    let mut job = egui::text::LayoutJob::simple_singleline(item.name.clone(), FontId::proportional(12.0), theme::TEXT);
    job.wrap = egui::text::TextWrapping::truncate_at_width(size.x - 14.0);
    let name = painter.layout_job(job);
    let pos = rect.center_bottom() - Vec2::new(name.size().x / 2.0, name.size().y + if compact { 7.0 } else { 9.0 });
    painter.galley(pos, name, theme::TEXT);

    if let Some(more) = more {
        more.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "更多操作"));
        let menu = egui::Popup::menu(&more);
        let hover = more.hovered() || more.has_focus();
        if active || menu.is_open() {
            if hover {
                painter.rect_filled(more.rect, 5, theme::NAV_HOVER);
            }
            for dx in [-4.5, 0.0, 4.5] {
                painter.circle_filled(more.rect.center() + Vec2::new(dx, 0.0), 1.4, theme::MUTED);
            }
        }
        let result = menu.show(|ui| {
            if ui.button("打开").clicked() {
                ui.close();
                return Some(TileAction::Open);
            }
            let mut cat_action = None;
            ui.menu_button("移动分类", |ui| {
                for cat in categories {
                    let label = if item.category.trim() == cat {
                        format!("✓ {cat}")
                    } else {
                        cat.clone()
                    };
                    if ui.button(label).clicked() {
                        cat_action = Some(TileAction::SetCategory(cat.clone()));
                        ui.close();
                    }
                }
                let uncat_label = if item.category.trim().is_empty() {
                    "✓ 未分类"
                } else {
                    "未分类"
                };
                if ui.button(uncat_label).clicked() {
                    cat_action = Some(TileAction::SetCategory(String::new()));
                    ui.close();
                }
                ui.separator();
                ui.horizontal(|ui| {
                    let edit = egui::TextEdit::singleline(category_draft)
                        .hint_text("新类别名")
                        .desired_width(92.0);
                    let resp = ui.add(edit);
                    let submit = ui.button("确定").clicked()
                        || (resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)));
                    if submit {
                        let trimmed = category_draft.trim().to_string();
                        if !trimmed.is_empty() {
                            category_draft.clear();
                            cat_action = Some(TileAction::SetCategory(trimmed));
                            ui.close();
                        }
                    }
                });
            });
            if cat_action.is_some() {
                return cat_action;
            }
            if ui.button(RichText::new("从列表移除").color(theme::DANGER_FG)).clicked() {
                ui.close();
                return Some(TileAction::Remove);
            }
            None
        });
        if result.is_some() || more.clicked() || more.hovered() {
            return result.and_then(|r| r.inner);
        }
    }

    let tip = if item.category.trim().is_empty() {
        format!("{} · {}\n{}", item.name, item.kind.label(), item.path.display())
    } else {
        format!("{} · {} / {}\n{}", item.name, item.kind.label(), item.category, item.path.display())
    };
    response.on_hover_text(tip).clicked().then_some(TileAction::Open)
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

/// 显示并聚焦窗口，位置落到光标所在显示器。
fn show_window(ctx: &egui::Context) {
    if let Some((x, y)) = launch::cursor_monitor_origin() {
        ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(
            x + 60.0,
            y + 40.0,
        )));
    }
    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
    ctx.request_repaint();
}

/// 隐藏窗口，程序继续驻留托盘。
fn hide_window(ctx: &egui::Context) {
    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
}
