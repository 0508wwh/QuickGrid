//! QuickGrid 主窗口：顶部分类导航、快捷网格与内置工具路由。

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId,
    Frame, Key, Margin, Rect, RichText, ScrollArea, Sense, Stroke, StrokeKind, Vec2,
};

pub mod theme;
pub mod widgets;

use crate::core::autostart;
use crate::core::config::{
    self, ColorScheme, Config, Shortcut, ShortcutKind, ThemeMode, TriggerMode,
};
use crate::core::hotkey::HotkeyRegistration;
use crate::core::icon::IconCache;
use crate::core::launch;
use crate::core::taskbar_trigger::TaskbarDoubleClickWatcher;
use crate::core::tray::Tray;
use crate::tools::proxy::ProxyPanel;
use widgets::{
    category_action_chip, category_chip, color_scheme_chip, empty_state, footer_bar,
    ghost_bar_button, inline_icon_button, primary_button, sample_chip, secondary_button,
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

/// 类别栏内联编辑状态（新建或重命名）。
#[derive(Debug, Clone, PartialEq, Eq)]
enum CategoryEditor {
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
struct TileRename {
    /// 目标快捷项路径。
    path: PathBuf,
    /// 当前名称草稿。
    draft: String,
    /// 首帧请求输入焦点。
    request_focus: bool,
}

/// 主窗口状态。
pub struct LauncherApp {
    /// 用户配置。
    config: Config,
    /// 已注册热键。
    hotkey: Option<HotkeyRegistration>,
    /// 任务栏左键双击监听。
    taskbar_watcher: TaskbarDoubleClickWatcher,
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
    /// 类别栏内联新建/重命名状态。
    category_editor: Option<CategoryEditor>,
    /// 快捷项卡片内联重命名状态。
    tile_rename: Option<TileRename>,
    /// 当前已解析并生效的主题快照。
    active_theme: theme::ResolvedTheme,
    /// 上次检查 Windows 系统深浅色的时间。
    last_theme_check: Instant,
    /// 当前是否已开启 Windows 开机自启动。
    autostart_enabled: bool,
}

impl LauncherApp {
    /// 创建应用并按用户配置应用动态主题（默认跟随 Windows 浅色/深色模式）。
    pub fn new(cc: &eframe::CreationContext<'_>, start_visible: bool) -> Self {
        install_cjk_font(&cc.egui_ctx);
        let config = Config::load(&config::config_path());
        let active_theme = theme::resolve(&cc.egui_ctx, config.theme_mode, config.color_scheme);
        theme::apply(&cc.egui_ctx, active_theme);
        let taskbar_watcher = TaskbarDoubleClickWatcher::start(
            cc.egui_ctx.clone(),
            config.trigger_mode.uses_taskbar_double_click(),
        );
        let (hotkey, status, status_ok) = if config.trigger_mode.uses_keyboard_hotkey() {
            match register_hotkey(&config.hotkey) {
                Ok(reg) => {
                    let msg = match config.trigger_mode {
                        TriggerMode::Both => format!(
                            "任务栏双击左键与热键 {} 已就绪",
                            reg.label()
                        ),
                        _ => format!("热键 {} 已就绪", reg.label()),
                    };
                    (Some(reg), msg, true)
                }
                Err(error) => (None, error, false),
            }
        } else {
            (None, "任务栏双击左键已就绪".to_owned(), true)
        };
        let tray = Tray::new().map_err(|error| tracing::warn!("{error}")).ok();
        Self {
            hotkey_draft: config.hotkey.clone(),
            config,
            hotkey,
            taskbar_watcher,
            _tray: tray,
            page: Page::Apps,
            status,
            status_ok,
            proxy: ProxyPanel::new(),
            icons: IconCache::default(),
            allow_exit: false,
            window_visible: start_visible,
            taskbar_icon_set: false,
            search: String::new(),
            selected_categories: [CategoryFilter::All, CategoryFilter::All, CategoryFilter::All],
            category_draft: String::new(),
            category_editor: None,
            tile_rename: None,
            active_theme,
            last_theme_check: Instant::now(),
            autostart_enabled: autostart::is_enabled(),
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
    fn apply_theme_mode(&mut self, ctx: &egui::Context, mode: ThemeMode) {
        if self.config.theme_mode == mode {
            return;
        }
        self.config.theme_mode = mode;
        let _ = self.config.save(&config::config_path());
        self.sync_theme(ctx, true);
        self.status = format!(
            "外观模式已改为：{}（当前 {}）",
            mode.label(),
            self.active_theme.badge_label()
        );
        self.status_ok = true;
    }

    /// 切换配色方案并持久化。
    fn apply_color_scheme(&mut self, ctx: &egui::Context, scheme: ColorScheme) {
        if self.config.color_scheme == scheme {
            return;
        }
        self.config.color_scheme = scheme;
        let _ = self.config.save(&config::config_path());
        self.sync_theme(ctx, true);
        self.status = format!("配色方案已改为：{}", scheme.label());
        self.status_ok = true;
    }

    /// 开启或关闭 Windows 开机自启动（读写当前用户 Run 注册表项）。
    fn apply_autostart(&mut self, enabled: bool) {
        if self.autostart_enabled == enabled {
            return;
        }
        match autostart::set_enabled(enabled) {
            Ok(()) => {
                self.autostart_enabled = autostart::is_enabled();
                self.status = if self.autostart_enabled {
                    "已开启开机自启动（登录后静默驻留托盘）".to_owned()
                } else {
                    "已关闭开机自启动".to_owned()
                };
                self.status_ok = true;
            }
            Err(error) => {
                self.autostart_enabled = autostart::is_enabled();
                self.status = error;
                self.status_ok = false;
            }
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

    /// 选择并添加一个程序、文件夹或文件；程序快捷方式会自动解析为目标 `.exe`，若已存在则去重更新。
    fn add_current(&mut self) {
        let Some(kind) = self.page.kind() else {
            return;
        };
        let Some(path) = pick_path(kind) else {
            return;
        };
        let resolved_path = if kind == ShortcutKind::App {
            launch::normalize_app_path(&path)
        } else {
            path
        };
        let name = resolved_path
            .file_stem()
            .or_else(|| resolved_path.file_name())
            .and_then(|name| name.to_str())
            .unwrap_or(kind.label())
            .to_string();
        let category = match &self.selected_categories[kind_index(kind)] {
            CategoryFilter::Named(cat) => cat.clone(),
            CategoryFilter::All | CategoryFilter::Uncategorized => String::new(),
        };
        let existed = self.config.contains_path(&resolved_path);
        self.config
            .add_with_category(name, resolved_path, kind, category);
        self.search.clear();
        let _ = self.config.save(&config::config_path());
        self.status = if existed {
            format!("该{}已存在，已更新信息", kind.label())
        } else {
            format!("已添加{}", kind.label())
        };
        self.status_ok = true;
    }

    /// 保存设置页中的热键。失败时保留旧热键。
    fn apply_hotkey(&mut self) {
        let draft = self.hotkey_draft.trim();
        if !self.config.trigger_mode.uses_keyboard_hotkey() {
            self.config.hotkey = draft.to_string();
            let _ = self.config.save(&config::config_path());
            self.status = format!("已保存热键配置：{draft}");
            self.status_ok = true;
            return;
        }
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

    /// 切换呼出触发方式并立即持久化。
    fn apply_trigger_mode(&mut self, mode: TriggerMode) {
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
                        let _ = self.config.save(&config::config_path());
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
        let _ = self.config.save(&config::config_path());
    }

    /// 底部栏右侧显示的呼出与隐藏提示。
    fn wakeup_hint(&self) -> String {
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

    /// 左侧为快捷分类，右侧为内置工具和设置，窄窗口也保留全部入口。
    fn navigation(&mut self, ui: &mut egui::Ui) {
        let mut tab = |ui: &mut egui::Ui, page, label, glyph| {
            let running = page == Page::GeminiProxy && self.proxy.is_running();
            if nav_item(ui, label, glyph, self.page == page, running).clicked() {
                if self.page != page {
                    self.search.clear();
                    self.category_editor = None;
                    self.tile_rename = None;
                    self.page = page;
                }
                if page == Page::GeminiProxy {
                    self.proxy.on_show();
                } else if page == Page::Settings {
                    self.autostart_enabled = autostart::is_enabled();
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
            if let Some(item) = self
                .config
                .items
                .iter()
                .find(|item| config::paths_equal(&item.path, &path))
            {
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
        let p = self.active_theme.palette;
        let kind = self.page.kind();
        let title = kind.map_or("最近", |k| k.label());
        let mut add = false;
        let mut changed = false;
        let mut enter = false;
        let count_pos = ui.horizontal(|ui| {
            let heading = ui.label(RichText::new(title).strong().size(20.0).color(p.text));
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
        let mut categories = kind.map(|k| self.config.categories_of(k)).unwrap_or_default();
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
            let mut start_create = false;
            let mut start_rename: Option<String> = None;
            let mut delete_category: Option<String> = None;
            let mut editor_submit = false;
            let mut editor_cancel = false;
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
                let all_selected = self.selected_categories[idx] == CategoryFilter::All;
                if category_chip(ui, &format!("全部 ({total})"), all_selected).clicked() {
                    self.selected_categories[idx] = CategoryFilter::All;
                    changed = true;
                }
                for cat in &categories {
                    let is_renaming = matches!(
                        &self.category_editor,
                        Some(CategoryEditor::Rename { kind: ek, old_name, .. }) if *ek == k && old_name == cat
                    );
                    if is_renaming {
                        if let Some(CategoryEditor::Rename { draft, request_focus, .. }) = &mut self.category_editor {
                            let (sub, can) = inline_category_input(ui, "cat_rename_input", "输入名称", draft, request_focus);
                            editor_submit |= sub;
                            editor_cancel |= can;
                        }
                        continue;
                    }
                    let count = items.iter().filter(|i| i.category.trim() == cat).count();
                    let selected = matches!(&self.selected_categories[idx], CategoryFilter::Named(cur) if cur == cat);
                    let resp = category_chip(ui, &format!("{cat} ({count})"), selected)
                        .on_hover_text("单击筛选，双击或右键重命名");
                    if resp.double_clicked() {
                        start_rename = Some(cat.clone());
                    } else if resp.clicked() {
                        self.selected_categories[idx] = CategoryFilter::Named(cat.clone());
                        changed = true;
                    }
                    resp.context_menu(|ui| {
                        if ui.button("重命名分类").clicked() {
                            start_rename = Some(cat.clone());
                            ui.close();
                        }
                        if ui.button(RichText::new("删除分类").color(p.danger_fg)).clicked() {
                            delete_category = Some(cat.clone());
                            ui.close();
                        }
                    });
                }
                if has_uncat {
                    let selected = self.selected_categories[idx] == CategoryFilter::Uncategorized;
                    if category_chip(ui, &format!("未分类 ({uncat_count})"), selected).clicked() {
                        self.selected_categories[idx] = CategoryFilter::Uncategorized;
                        changed = true;
                    }
                }
                let is_creating = matches!(
                    &self.category_editor,
                    Some(CategoryEditor::Create { kind: ek, .. }) if *ek == k
                );
                if is_creating {
                    if let Some(CategoryEditor::Create { draft, request_focus, .. }) = &mut self.category_editor {
                        let (sub, can) = inline_category_input(ui, "cat_create_input", "新分类名", draft, request_focus);
                        editor_submit |= sub;
                        editor_cancel |= can;
                    }
                } else if category_action_chip(ui, "＋ 新建分类").clicked() {
                    start_create = true;
                }
            });

            if start_create {
                self.tile_rename = None;
                self.category_editor = Some(CategoryEditor::Create {
                    kind: k,
                    draft: String::new(),
                    request_focus: true,
                });
            } else if let Some(old_name) = start_rename {
                self.tile_rename = None;
                self.category_editor = Some(CategoryEditor::Rename {
                    kind: k,
                    draft: old_name.clone(),
                    old_name,
                    request_focus: true,
                });
            } else if let Some(target_cat) = delete_category {
                if self.config.remove_category(k, &target_cat) {
                    let _ = self.config.save(&config::config_path());
                    if matches!(&self.selected_categories[idx], CategoryFilter::Named(cur) if cur == &target_cat) {
                        self.selected_categories[idx] = CategoryFilter::All;
                    }
                    if matches!(&self.category_editor, Some(CategoryEditor::Rename { kind: ek, old_name, .. }) if *ek == k && old_name == &target_cat) {
                        self.category_editor = None;
                    }
                    categories = self.config.categories_of(k);
                    items = self.config.of_kind(k).into_iter().cloned().collect();
                    self.status = format!("已删除分类：{target_cat}（原项目移至未分类）");
                    self.status_ok = true;
                    changed = true;
                }
            } else if editor_cancel {
                self.category_editor = None;
            } else if editor_submit {
                match self.category_editor.clone() {
                    Some(CategoryEditor::Create { draft, .. }) => {
                        match self.config.add_category(k, &draft) {
                            Ok(created) => {
                                let _ = self.config.save(&config::config_path());
                                self.selected_categories[idx] = CategoryFilter::Named(created.clone());
                                self.category_editor = None;
                                categories = self.config.categories_of(k);
                                self.status = format!("已新建分类：{created}");
                                self.status_ok = true;
                                changed = true;
                            }
                            Err(err) => {
                                self.status = err.to_owned();
                                self.status_ok = false;
                            }
                        }
                    }
                    Some(CategoryEditor::Rename { old_name, draft, .. }) => {
                        match self.config.rename_category(k, &old_name, &draft) {
                            Ok(renamed) => {
                                let _ = self.config.save(&config::config_path());
                                if matches!(&self.selected_categories[idx], CategoryFilter::Named(cur) if cur == &old_name) {
                                    self.selected_categories[idx] = CategoryFilter::Named(renamed.clone());
                                }
                                self.category_editor = None;
                                categories = self.config.categories_of(k);
                                items = self.config.of_kind(k).into_iter().cloned().collect();
                                self.status = if old_name == renamed {
                                    "类别名称未变化".to_owned()
                                } else {
                                    format!("已重命名分类：{old_name} → {renamed}")
                                };
                                self.status_ok = true;
                                changed = true;
                            }
                            Err(err) => {
                                self.status = err.to_owned();
                                self.status_ok = false;
                            }
                        }
                    }
                    None => {}
                }
            }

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
        ui.painter().text(count_pos, Align2::LEFT_CENTER, format!("{} 项", items.len()), FontId::proportional(12.0), p.muted);
        let mut open = if enter { items.first().map(|item| item.path.clone()) } else { None };
        let mut remove = None;
        let mut set_category = None;
        let mut start_tile_rename = None;
        let mut commit_tile_rename = false;
        let mut cancel_tile_rename = false;
        let height = (ui.available_height() - 32.0).max(0.0);
        ui.allocate_ui(Vec2::new(ui.available_width(), height), |ui| {
            ui.set_min_height(height);
            if items.is_empty() {
                let message = if !query.is_empty() {
                    "没有匹配的项目".to_owned()
                } else if let Some(k) = kind {
                    match &self.selected_categories[kind_index(k)] {
                        CategoryFilter::Named(cat) => format!("分类「{cat}」还没有{title}，点右上角添加"),
                        CategoryFilter::All | CategoryFilter::Uncategorized => {
                            format!("还没有{title}，点右上角添加")
                        }
                    }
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
                            let renaming = self.tile_rename.as_mut().filter(|r| r.path == item.path);
                            match shortcut_tile(
                                ui,
                                item,
                                icon,
                                size,
                                kind.is_some(),
                                &categories,
                                &mut self.category_draft,
                                renaming,
                            ) {
                                Some(TileAction::Open) => open = Some(item.path.clone()),
                                Some(TileAction::Remove) => remove = Some(item.path.clone()),
                                Some(TileAction::StartRename) => {
                                    start_tile_rename = Some((item.path.clone(), item.name.clone()));
                                }
                                Some(TileAction::CommitRename) => commit_tile_rename = true,
                                Some(TileAction::CancelRename) => cancel_tile_rename = true,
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

        let hint = self.wakeup_hint();
        footer_bar(ui, &self.status, &hint, self.status_ok);
        if let Some((path, name)) = start_tile_rename {
            self.category_editor = None;
            self.tile_rename = Some(TileRename {
                path,
                draft: name,
                request_focus: true,
            });
        } else if cancel_tile_rename {
            self.tile_rename = None;
        } else if commit_tile_rename {
            if let Some(rename) = self.tile_rename.take() {
                match self.config.rename(&rename.path, &rename.draft) {
                    Ok(new_name) => {
                        let _ = self.config.save(&config::config_path());
                        self.status = format!("已重命名为：{new_name}");
                        self.status_ok = true;
                    }
                    Err(err) => {
                        self.status = err.to_owned();
                        self.status_ok = false;
                    }
                }
            }
        } else if let Some(path) = remove {
            if self.tile_rename.as_ref().is_some_and(|r| r.path == path) {
                self.tile_rename = None;
            }
            self.config.remove(&path);
            let _ = self.config.save(&config::config_path());
        } else if let Some((path, cat)) = set_category {
            if matches!(cat.trim(), "全部" | "未分类") {
                self.status = "类别名称不能使用「全部」或「未分类」".to_owned();
                self.status_ok = false;
            } else {
                self.config.set_category(&path, &cat);
                let _ = self.config.save(&config::config_path());
                self.status = if cat.is_empty() {
                    "已移至未分类".to_owned()
                } else {
                    format!("已归入分类：{cat}")
                };
                self.status_ok = true;
            }
        } else if let Some(path) = open {
            self.open_path(&path, ui.ctx());
        }
    }

    /// 绘制规范分组布局的设置页面。
    fn show_settings(&mut self, ui: &mut egui::Ui) {
        let p = self.active_theme.palette;
        ui.horizontal(|ui| {
            ui.label(RichText::new("设置").strong().size(20.0).color(p.text));
            ui.add_space(4.0);
            ui.label(
                RichText::new("外观主题、呼出方式、窗口行为与数据")
                    .size(12.0)
                    .color(p.muted),
            );
        });
        ui.add_space(12.0);

        let mut next_theme_mode = None;
        let mut next_color_scheme = None;
        let mut next_mode = None;
        let mut next_autostart = None;
        let mut save_hotkey = false;
        let mut open_data_dir = false;

        let body_height = (ui.available_height() - 32.0).max(0.0);
        ui.allocate_ui(Vec2::new(ui.available_width(), body_height), |ui| {
            ScrollArea::vertical()
                .id_salt("settings_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let content_width = ui.available_width().min(740.0);
                    ui.set_max_width(content_width);

                    // 分组 1：外观与主题
                    let theme_badge = self.active_theme.badge_label();
                    settings_card(ui, "外观与主题", Some((theme_badge.as_str(), p.accent)), |ui| {
                        settings_row(ui, "外观模式", 26.0, |ui| {
                            ui.vertical(|ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                                    for mode in ThemeMode::ALL {
                                        let selected = self.config.theme_mode == mode;
                                        if category_chip(ui, mode.label(), selected).clicked() {
                                            next_theme_mode = Some(mode);
                                        }
                                    }
                                });
                                if self.config.theme_mode == ThemeMode::System {
                                    ui.add_space(4.0);
                                    let sys_tone = if self.active_theme.is_dark { "深色" } else { "浅色" };
                                    ui.label(
                                        RichText::new(format!(
                                            "当前检测到 Windows 为{sys_tone}模式，系统切换时自动同步。"
                                        ))
                                        .size(11.5)
                                        .color(p.muted),
                                    );
                                }
                            });
                        });

                        settings_divider(ui);
                        settings_row(ui, "配色方案", 28.0, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                                for scheme in ColorScheme::ALL {
                                    let selected = self.config.color_scheme == scheme;
                                    let swatch = theme::scheme_swatch(scheme, self.active_theme.is_dark);
                                    if color_scheme_chip(ui, scheme.label(), swatch, selected).clicked() {
                                        next_color_scheme = Some(scheme);
                                    }
                                }
                            });
                        });
                    });

                    ui.add_space(12.0);

                    // 分组 2：呼出方式
                    let badge_text = if self.status_ok { "已生效" } else { "配置异常" };
                    let badge_color = if self.status_ok {
                        p.ok_dot
                    } else {
                        p.danger_fg
                    };
                    settings_card(ui, "呼出方式", Some((badge_text, badge_color)), |ui| {
                        settings_row(ui, "触发方式", 26.0, |ui| {
                            ui.vertical(|ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                                    for mode in [
                                        TriggerMode::TaskbarDoubleClick,
                                        TriggerMode::KeyboardHotkey,
                                        TriggerMode::Both,
                                    ] {
                                        let selected = self.config.trigger_mode == mode;
                                        if category_chip(ui, mode.label(), selected).clicked() {
                                            next_mode = Some(mode);
                                        }
                                    }
                                });
                                if self.config.trigger_mode.uses_taskbar_double_click() {
                                    ui.add_space(4.0);
                                    ui.label(
                                        RichText::new(
                                            "鼠标位于主屏或副屏任务栏时，双击左键即可唤出或隐藏。",
                                        )
                                        .size(11.5)
                                        .color(p.muted),
                                    );
                                }
                            });
                        });

                        if self.config.trigger_mode.uses_keyboard_hotkey() {
                            settings_divider(ui);
                            settings_row(ui, "全局热键", 32.0, |ui| {
                                ui.vertical(|ui| {
                                    ui.horizontal(|ui| {
                                        let edit = egui::TextEdit::singleline(&mut self.hotkey_draft)
                                            .id_salt("settings_hotkey_input")
                                            .hint_text("例如 alt+Space")
                                            .desired_width(210.0)
                                            .margin(Margin::symmetric(10, 6));
                                        let resp = ui.add(edit);
                                        if resp.lost_focus()
                                            && ui.input(|i| i.key_pressed(Key::Enter))
                                        {
                                            save_hotkey = true;
                                        }
                                        ui.add_space(4.0);
                                        if primary_button(ui, "保存").clicked() {
                                            save_hotkey = true;
                                        }
                                    });
                                    ui.add_space(6.0);
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(
                                            RichText::new("常用示例：")
                                                .size(11.5)
                                                .color(p.muted),
                                        );
                                        for sample in ["alt+Space", "ctrl+shift+Space"] {
                                            if sample_chip(ui, sample).clicked() {
                                                self.hotkey_draft = sample.to_string();
                                            }
                                        }
                                    });
                                });
                            });
                        }

                        if !self.status_ok {
                            settings_divider(ui);
                            ui.horizontal(|ui| {
                                status_dot(ui, p.danger_fg);
                                ui.label(
                                    RichText::new(&self.status)
                                        .size(12.0)
                                        .color(p.danger_fg),
                                );
                            });
                        }
                    });

                    ui.add_space(12.0);

                    // 分组 3：窗口与托盘行为
                    settings_card(ui, "窗口与托盘", None, |ui| {
                        settings_row(ui, "开机自启动", 26.0, |ui| {
                            ui.vertical(|ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                                    if category_chip(ui, "开启", self.autostart_enabled).clicked() {
                                        next_autostart = Some(true);
                                    }
                                    if category_chip(ui, "关闭", !self.autostart_enabled).clicked() {
                                        next_autostart = Some(false);
                                    }
                                });
                                ui.add_space(4.0);
                                ui.label(
                                    RichText::new("登录 Windows 后自动在后台启动并驻留托盘，不主动弹出窗口。")
                                        .size(11.5)
                                        .color(p.muted),
                                );
                            });
                        });
                        settings_divider(ui);
                        settings_text_row(ui, "弹出位置", "自动在当前光标所在显示器弹出");
                        settings_divider(ui);
                        settings_text_row(ui, "快速隐藏", "按 Esc 键或点击顶部「隐藏」收起到系统托盘");
                        settings_divider(ui);
                        settings_text_row(ui, "托盘操作", "单击托盘图标切换窗口，右键选择「退出」结束程序");
                    });

                    ui.add_space(12.0);

                    // 分组 4：数据与配置
                    let cfg_path = config::config_path();
                    let app_count = self.config.of_kind(ShortcutKind::App).len();
                    let folder_count = self.config.of_kind(ShortcutKind::Folder).len();
                    let file_count = self.config.of_kind(ShortcutKind::File).len();
                    let recent_count = self.config.recents.len();
                    settings_card(ui, "数据与配置", None, |ui| {
                        settings_row(ui, "配置文件", 30.0, |ui| {
                            ui.horizontal(|ui| {
                                ui.set_min_height(30.0);
                                let path_text = cfg_path.display().to_string();
                                ui.add(
                                    egui::Label::new(RichText::new(&path_text).size(12.0).color(p.text))
                                        .truncate(),
                                )
                                .on_hover_text(&path_text);
                                ui.add_space(6.0);
                                if secondary_button(ui, "打开数据目录").clicked() {
                                    open_data_dir = true;
                                }
                            });
                        });
                        settings_divider(ui);
                        settings_text_row(
                            ui,
                            "当前收录",
                            &format!(
                                "程序 {app_count} 项 · 文件夹 {folder_count} 项 · 文件 {file_count} 项 · 最近 {recent_count} 条"
                            ),
                        );
                    });
                });
        });

        if let Some(mode) = next_theme_mode {
            self.apply_theme_mode(ui.ctx(), mode);
        } else if let Some(scheme) = next_color_scheme {
            self.apply_color_scheme(ui.ctx(), scheme);
        } else if let Some(mode) = next_mode {
            self.apply_trigger_mode(mode);
        } else if let Some(enabled) = next_autostart {
            self.apply_autostart(enabled);
        } else if save_hotkey {
            self.apply_hotkey();
        } else if open_data_dir {
            let dir = config::data_dir();
            let _ = std::fs::create_dir_all(&dir);
            if let Err(err) = launch::open_path(&dir) {
                self.status = err;
                self.status_ok = false;
            }
        }

        let hint = self.wakeup_hint();
        footer_bar(ui, &self.status, &hint, self.status_ok);
    }

    /// 把品牌图标设到当前窗口，任务栏和 Alt-Tab 才会换掉默认图标。
    fn ensure_taskbar_icon(&mut self) {
        if self.taskbar_icon_set || !self.window_visible {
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
        if self.config.theme_mode == ThemeMode::System {
            self.sync_theme(ctx, false);
        }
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
        if self.config.theme_mode == ThemeMode::System
            && self.last_theme_check.elapsed() >= Duration::from_secs(1)
        {
            self.sync_theme(ctx, false);
        }
        if Tray::quit_requested() {
            self.proxy.shutdown();
            self.allow_exit = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if hotkey_pressed(self.hotkey.as_ref())
            || self.taskbar_watcher.take_triggered()
            || Tray::toggle_requested()
        {
            self.toggle(ctx);
        }
        if ctx.input(|input| input.viewport().close_requested()) && !self.allow_exit {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.hide(ctx);
        }
        if ctx.input(|input| input.key_pressed(Key::Escape)) {
            if self.category_editor.is_some() || self.tile_rename.is_some() {
                self.category_editor = None;
                self.tile_rename = None;
            } else {
                self.hide(ctx);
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
fn kind_badge(kind: ShortcutKind, p: theme::Palette) -> (&'static str, Color32, Color32) {
    match kind {
        ShortcutKind::App => ("程", p.app_bg, p.app_fg),
        ShortcutKind::Folder => ("夹", p.dir_bg, p.dir_fg),
        ShortcutKind::File => ("文", p.file_bg, p.file_fg),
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
    let p = theme::of(ui);
    let bar_rect = ui.max_rect();
    let painter = ui.painter();

    painter.line_segment(
        [bar_rect.left_bottom(), bar_rect.right_bottom()],
        Stroke::new(1.0, p.divider),
    );

    let logo_rect = Rect::from_center_size(
        bar_rect.left_center() + Vec2::new(10.0, 0.0),
        Vec2::splat(20.0),
    );
    paint_brand_mark(painter, logo_rect, p);
    painter.text(
        logo_rect.right_center() + Vec2::new(8.0, 0.0),
        Align2::LEFT_CENTER,
        "QuickGrid",
        FontId::proportional(13.0),
        p.text,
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
    let p = theme::of(ui);
    let color = if selected { p.accent_dark } else { p.nav_text };
    let painter = ui.painter().clone();
    let text = painter.layout_no_wrap(label.to_owned(), FontId::proportional(14.0), color);
    let width = text.size().x + 50.0 + if running { 13.0 } else { 0.0 };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 42.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, label));
    if response.hovered() || response.has_focus() {
        painter.rect_filled(rect.shrink2(Vec2::new(1.0, 3.0)), 7, p.nav_hover);
    }
    if selected {
        let bar = Rect::from_center_size(rect.center_bottom() - Vec2::new(0.0, 1.5), Vec2::new(width - 16.0, 3.0));
        painter.rect_filled(bar, 2, p.accent);
    }
    paint_nav_glyph(&painter, rect.left_center() + Vec2::new(20.0, 0.0), glyph, color);
    painter.galley(rect.left_center() + Vec2::new(35.0, -text.size().y / 2.0), text, color);
    if running {
        painter.circle_filled(rect.right_center() - Vec2::new(14.0, 0.0), 3.5, p.ok_dot);
        response.on_hover_text("Gemini 代理运行中")
    } else {
        response
    }
}

/// 绘制左上角品牌标记：圆角四格（随当前主题主色变化）。
fn paint_brand_mark(painter: &egui::Painter, rect: Rect, p: theme::Palette) {
    painter.rect_filled(rect, CornerRadius::same(5), p.accent);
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
        (1, 0, p.brand_highlight),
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

/// 类别栏原位极简输入框（回车或点 ✓ 确认，Esc 或点 × 取消）。
fn inline_category_input(
    ui: &mut egui::Ui,
    id_salt: &str,
    hint: &str,
    draft: &mut String,
    request_focus: &mut bool,
) -> (bool, bool) {
    let mut submit = false;
    let mut cancel = false;
    let edit = egui::TextEdit::singleline(draft)
        .id_salt(id_salt)
        .hint_text(hint)
        .font(FontId::proportional(12.0))
        .desired_width(104.0)
        .margin(Margin::symmetric(8, 3));
    let resp = ui.add(edit);
    if *request_focus {
        resp.request_focus();
        *request_focus = false;
    }
    if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
        submit = true;
    }
    if inline_icon_button(ui, "✓", true).on_hover_text("确定").clicked() {
        submit = true;
    }
    if inline_icon_button(ui, "×", false).on_hover_text("取消").clicked() {
        cancel = true;
    }
    (submit, cancel)
}

/// 卡片只报告意图，配置更新、启动与隐藏统一交给主窗口。
enum TileAction {
    Open,
    Remove,
    StartRename,
    CommitRename,
    CancelRename,
    SetCategory(String),
}

/// 紧凑大图标快捷卡片。图标纹理由缓存持有，名称超宽时省略，悬停显示完整路径。
#[allow(clippy::too_many_arguments)]
fn shortcut_tile(
    ui: &mut egui::Ui,
    item: &Shortcut,
    icon: Option<&egui::TextureHandle>,
    size: Vec2,
    removable: bool,
    categories: &[String],
    category_draft: &mut String,
    renaming: Option<&mut TileRename>,
) -> Option<TileAction> {
    let p = theme::of(ui);
    let (_, rect) = ui.allocate_space(size);
    let id = ui.make_persistent_id(&item.path);
    let is_renaming = renaming.is_some();
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &item.name));
    let more = (removable && !is_renaming).then(|| {
        let area = Rect::from_min_size(rect.right_top() + Vec2::new(-26.0, 2.0), Vec2::new(24.0, 22.0));
        ui.interact(area, id.with("more"), Sense::click())
    });
    let active = is_renaming
        || response.hovered()
        || response.has_focus()
        || more.as_ref().is_some_and(|m| m.hovered() || m.has_focus());
    let painter = ui.painter();
    let (fill, border) = if active {
        (p.card_hover, p.card_hover_border)
    } else {
        (p.surface, p.card_border)
    };
    painter.rect_filled(rect, 10, fill);
    painter.rect_stroke(rect, 10, Stroke::new(1.0, border), StrokeKind::Inside);

    let compact = size.y < 80.0;
    let center = rect.center() - Vec2::new(0.0, if compact { 9.0 } else { 11.0 });
    let icon_rect = Rect::from_center_size(center, Vec2::splat(if compact { 28.0 } else { 32.0 }));
    if let Some(texture) = icon {
        painter.image(texture.id(), icon_rect, Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)), Color32::WHITE);
    } else {
        let (mark, bg, fg) = kind_badge(item.kind, p);
        painter.rect_filled(icon_rect, 8, bg);
        painter.text(center, Align2::CENTER_CENTER, mark, FontId::proportional(14.0), fg);
    }

    if let Some(rename) = renaming {
        let edit_rect = Rect::from_min_max(
            egui::pos2(rect.left() + 6.0, rect.bottom() - 26.0),
            egui::pos2(rect.right() - 6.0, rect.bottom() - 4.0),
        );
        let edit = egui::TextEdit::singleline(&mut rename.draft)
            .id_salt(("tile_rename", &item.path))
            .font(FontId::proportional(12.0))
            .margin(Margin::symmetric(4, 2));
        let edit_resp = ui.put(edit_rect, edit);
        if rename.request_focus {
            edit_resp.request_focus();
            rename.request_focus = false;
        }
        if edit_resp.lost_focus() {
            if ui.input(|i| i.key_pressed(Key::Escape)) {
                return Some(TileAction::CancelRename);
            }
            return Some(TileAction::CommitRename);
        }
        return None;
    }

    let mut job = egui::text::LayoutJob::simple_singleline(item.name.clone(), FontId::proportional(12.0), p.text);
    job.wrap = egui::text::TextWrapping::truncate_at_width(size.x - 14.0);
    let name = painter.layout_job(job);
    let pos = rect.center_bottom() - Vec2::new(name.size().x / 2.0, name.size().y + if compact { 7.0 } else { 9.0 });
    painter.galley(pos, name, p.text);

    let mut context_action = None;
    if removable {
        response.context_menu(|ui| {
            if ui.button("打开").clicked() {
                context_action = Some(TileAction::Open);
                ui.close();
            }
            if ui.button("重命名").clicked() {
                context_action = Some(TileAction::StartRename);
                ui.close();
            }
            if ui.button(RichText::new("从列表移除").color(p.danger_fg)).clicked() {
                context_action = Some(TileAction::Remove);
                ui.close();
            }
        });
    }
    if context_action.is_some() {
        return context_action;
    }

    if let Some(more) = more {
        more.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "更多操作"));
        let menu = egui::Popup::menu(&more);
        let hover = more.hovered() || more.has_focus();
        if active || menu.is_open() {
            if hover {
                painter.rect_filled(more.rect, 5, p.nav_hover);
            }
            for dx in [-4.5, 0.0, 4.5] {
                painter.circle_filled(more.rect.center() + Vec2::new(dx, 0.0), 1.4, p.muted);
            }
        }
        let result = menu.show(|ui| {
            if ui.button("打开").clicked() {
                ui.close();
                return Some(TileAction::Open);
            }
            if ui.button("重命名").clicked() {
                ui.close();
                return Some(TileAction::StartRename);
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
            if ui.button(RichText::new("从列表移除").color(p.danger_fg)).clicked() {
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

/// 设置页分组卡片容器，顶部显示分组标题与可选状态标识。
fn settings_card(
    ui: &mut egui::Ui,
    title: &str,
    badge: Option<(&str, Color32)>,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    let p = theme::of(ui);
    Frame::new()
        .fill(p.surface)
        .stroke(Stroke::new(1.0, p.card_border))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(18, 14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(RichText::new(title).strong().size(14.0).color(p.text));
                if let Some((text, color)) = badge {
                    ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(text).size(11.5).color(p.muted));
                        status_dot(ui, color);
                    });
                }
            });
            settings_divider(ui);
            add_contents(ui);
        });
}

/// 设置页分组卡片内的规范左右双列行（左侧标签按右侧首行控件高度垂直居中对齐）。
fn settings_row(
    ui: &mut egui::Ui,
    label: &str,
    first_line_height: f32,
    add_control: impl FnOnce(&mut egui::Ui),
) {
    let p = theme::of(ui);
    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(104.0, first_line_height),
            egui::Layout::left_to_right(Align::Center),
            |ui| {
                ui.label(RichText::new(label).size(12.5).color(p.muted));
            },
        );
        ui.vertical(|ui| {
            ui.set_width(ui.available_width());
            add_control(ui);
        });
    });
}

/// 设置页纯文本说明行（左右两列共用 22px 行高垂直居中对齐）。
fn settings_text_row(ui: &mut egui::Ui, label: &str, value: &str) {
    let p = theme::of(ui);
    settings_row(ui, label, 22.0, |ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(ui.available_width(), 22.0),
            egui::Layout::left_to_right(Align::Center),
            |ui| {
                ui.label(RichText::new(value).size(12.5).color(p.text));
            },
        );
    });
}

/// 设置页卡片内横向细分隔线。
fn settings_divider(ui: &mut egui::Ui) {
    let p = theme::of(ui);
    ui.add_space(8.0);
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 1.0), Sense::hover());
    ui.painter().line_segment(
        [rect.left_center(), rect.right_center()],
        Stroke::new(1.0, p.divider),
    );
    ui.add_space(10.0);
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
