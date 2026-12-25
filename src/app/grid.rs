//! 快捷项网格视图：搜索、类别子标签管理、异步图标卡片、键盘导航与拖拽添加。

use std::path::{Path, PathBuf};

use eframe::egui::{
    self, Align, Align2, Color32, FontId, Key, Margin, Rect, RichText, ScrollArea, Sense, Stroke,
    StrokeKind, Vec2,
};

use crate::app::theme;
use crate::app::widgets::{
    category_action_chip, category_chip, empty_state, footer_bar, inline_icon_button,
    primary_button,
};
use crate::core::config::{Shortcut, ShortcutKind};
use crate::core::launch;

use super::{CategoryEditor, CategoryFilter, LauncherApp, TileRename};

/// 卡片操作意图，由主窗口统一执行持久化与状态反馈。
enum TileAction {
    Open,
    OpenParent,
    TogglePin,
    MoveEarlier,
    MoveLater,
    RepairPath,
    Remove,
    StartRename,
    CommitRename,
    CancelRename,
    SetCategory(String),
}

impl LauncherApp {
    /// 快捷分类和最近记录共用搜索及网格；支持键盘方向键选卡、置顶排序、失效提示与拖拽添加。
    pub(super) fn show_grid(&mut self, ui: &mut egui::Ui) {
        let p = self.active_theme.palette;
        let kind = self.page.kind();
        let title = kind.map_or("最近", |k| k.label());
        let mut add = false;
        let mut changed = false;
        let mut search_enter = false;
        let count_pos = ui
            .horizontal(|ui| {
                let heading = ui.label(RichText::new(title).strong().size(20.0).color(p.text));
                let count_pos = heading.rect.right_center() + Vec2::new(10.0, 1.0);
                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                    if kind.is_some() {
                        add = primary_button(ui, &format!("＋ 添加{title}")).clicked();
                    }
                    let edit = egui::TextEdit::singleline(&mut self.search)
                        .id_salt("shortcut_search")
                        .hint_text(format!("搜索{title}（方向键选卡，回车打开）"))
                        .desired_width(210.0)
                        .margin(Margin::symmetric(10, 7));
                    let response = ui
                        .add(edit)
                        .on_hover_text("按名称、类别或路径搜索；支持方向键选择卡片，回车直接打开");
                    if self.focus_search_next {
                        response.request_focus();
                        self.focus_search_next = false;
                    }
                    changed = response.changed();
                    search_enter =
                        response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                });
                count_pos
            })
            .inner;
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
                        Some(CategoryEditor::Rename { kind: ek, old_name, .. })
                            if *ek == k && old_name == cat
                    );
                    if is_renaming {
                        if let Some(CategoryEditor::Rename {
                            draft,
                            request_focus,
                            ..
                        }) = &mut self.category_editor
                        {
                            let (sub, can) = inline_category_input(
                                ui,
                                "cat_rename_input",
                                "输入名称",
                                draft,
                                request_focus,
                            );
                            editor_submit |= sub;
                            editor_cancel |= can;
                        }
                        continue;
                    }
                    let count = items.iter().filter(|i| i.category.trim() == cat).count();
                    let selected = matches!(
                        &self.selected_categories[idx],
                        CategoryFilter::Named(cur) if cur == cat
                    );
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
                    if let Some(CategoryEditor::Create {
                        draft,
                        request_focus,
                        ..
                    }) = &mut self.category_editor
                    {
                        let (sub, can) = inline_category_input(
                            ui,
                            "cat_create_input",
                            "新分类名",
                            draft,
                            request_focus,
                        );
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
                    self.save_config();
                    if matches!(
                        &self.selected_categories[idx],
                        CategoryFilter::Named(cur) if cur == &target_cat
                    ) {
                        self.selected_categories[idx] = CategoryFilter::All;
                    }
                    if matches!(
                        &self.category_editor,
                        Some(CategoryEditor::Rename { kind: ek, old_name, .. })
                            if *ek == k && old_name == &target_cat
                    ) {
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
                                self.save_config();
                                self.selected_categories[idx] =
                                    CategoryFilter::Named(created.clone());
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
                                self.save_config();
                                if matches!(
                                    &self.selected_categories[idx],
                                    CategoryFilter::Named(cur) if cur == &old_name
                                ) {
                                    self.selected_categories[idx] =
                                        CategoryFilter::Named(renamed.clone());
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

        let gap = 10.0;
        let columns = ((ui.available_width() + gap) / 118.0).floor().max(1.0) as usize;
        if changed || items.is_empty() {
            self.selected_tile_idx = None;
        } else if let Some(idx) = self.selected_tile_idx {
            if idx >= items.len() {
                self.selected_tile_idx = Some(items.len() - 1);
            }
        }

        // 键盘方向键在网格中选卡（仅在无内联编辑时响应）
        let mut keyboard_enter = false;
        if !items.is_empty() && self.category_editor.is_none() && self.tile_rename.is_none() {
            let (left, right, up, down, enter_key) = ui.input(|i| {
                (
                    i.key_pressed(Key::ArrowLeft),
                    i.key_pressed(Key::ArrowRight),
                    i.key_pressed(Key::ArrowUp),
                    i.key_pressed(Key::ArrowDown),
                    i.key_pressed(Key::Enter),
                )
            });
            let len = items.len();
            if down {
                self.selected_tile_idx = Some(match self.selected_tile_idx {
                    None => 0,
                    Some(cur) => (cur + columns).min(len - 1),
                });
            } else if up {
                self.selected_tile_idx = Some(match self.selected_tile_idx {
                    None => 0,
                    Some(cur) => cur.saturating_sub(columns),
                });
            } else if right && !ui.ctx().egui_wants_keyboard_input() {
                self.selected_tile_idx = Some(match self.selected_tile_idx {
                    None => 0,
                    Some(cur) => (cur + 1).min(len - 1),
                });
            } else if left && !ui.ctx().egui_wants_keyboard_input() {
                self.selected_tile_idx = Some(match self.selected_tile_idx {
                    None => 0,
                    Some(cur) => cur.saturating_sub(1),
                });
            }
            if enter_key
                && !ui.ctx().egui_wants_keyboard_input()
                && self.selected_tile_idx.is_some()
            {
                keyboard_enter = true;
            }
        }

        ui.add_space(10.0);
        ui.painter().text(
            count_pos,
            Align2::LEFT_CENTER,
            format!("{} 项", items.len()),
            FontId::proportional(12.0),
            p.muted,
        );

        let mut open = if search_enter || keyboard_enter {
            let target_idx = self.selected_tile_idx.unwrap_or(0);
            items.get(target_idx).map(|item| item.path.clone())
        } else {
            None
        };
        let mut open_parent = None;
        let mut toggle_pin = None;
        let mut move_item = None;
        let mut repair_path = None;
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
                        CategoryFilter::Named(cat) => {
                            format!("分类「{cat}」还没有{title}，点右上角添加或直接拖入文件")
                        }
                        CategoryFilter::All | CategoryFilter::Uncategorized => {
                            format!("还没有{title}，点右上角添加或直接拖入文件")
                        }
                    }
                } else {
                    "还没有打开记录".to_owned()
                };
                empty_state(ui, &message);
                return;
            }

            let tile_height = if height < 320.0 { 74.0 } else { 86.0 };
            ui.spacing_mut().item_spacing = Vec2::splat(gap);
            let row_count = items.len().div_ceil(columns);
            let mut scroll = ScrollArea::vertical().id_salt(title).auto_shrink([false, false]);
            if changed {
                scroll = scroll.vertical_scroll_offset(0.0);
            }
            scroll.show_rows(ui, tile_height, row_count, |ui, rows| {
                let scroll_space =
                    if row_count as f32 * (tile_height + gap) - gap > height { 8.0 } else { 0.0 };
                let width =
                    ((ui.available_width() - scroll_space + gap) / columns as f32 - gap).floor();
                for row in rows {
                    ui.horizontal(|ui| {
                        let start_idx = row * columns;
                        for (offset, item) in items.iter().skip(start_idx).take(columns).enumerate()
                        {
                            let global_idx = start_idx + offset;
                            let (icon, exists) = self.icons.get(&item.path);
                            let size = Vec2::new(width, tile_height);
                            let kb_selected = self.selected_tile_idx == Some(global_idx);
                            let renaming =
                                self.tile_rename.as_mut().filter(|r| r.path == item.path);
                            match shortcut_tile(
                                ui,
                                item,
                                icon,
                                exists,
                                kb_selected,
                                size,
                                kind.is_some(),
                                &categories,
                                &mut self.category_draft,
                                renaming,
                            ) {
                                Some(TileAction::Open) => open = Some(item.path.clone()),
                                Some(TileAction::OpenParent) => {
                                    open_parent = Some(item.path.clone())
                                }
                                Some(TileAction::TogglePin) => toggle_pin = Some(item.path.clone()),
                                Some(TileAction::MoveEarlier) => {
                                    move_item = Some((item.path.clone(), -1))
                                }
                                Some(TileAction::MoveLater) => {
                                    move_item = Some((item.path.clone(), 1))
                                }
                                Some(TileAction::RepairPath) => {
                                    repair_path = Some((item.path.clone(), item.kind))
                                }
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
                        self.save_config();
                        self.status = format!("已重命名为：{new_name}");
                        self.status_ok = true;
                    }
                    Err(err) => {
                        self.status = err.to_owned();
                        self.status_ok = false;
                    }
                }
            }
        } else if let Some(path) = toggle_pin {
            if let Some(pinned) = self.config.toggle_pin(&path) {
                self.save_config();
                self.status = if pinned {
                    "已置顶该项目".to_owned()
                } else {
                    "已取消置顶".to_owned()
                };
                self.status_ok = true;
            }
        } else if let Some((path, delta)) = move_item {
            if let Some(k) = kind {
                if self.config.move_item(&path, k, delta) {
                    self.save_config();
                    self.status = if delta < 0 {
                        "已前移排序".to_owned()
                    } else {
                        "已后移排序".to_owned()
                    };
                    self.status_ok = true;
                }
            }
        } else if let Some((old_path, item_kind)) = repair_path {
            if let Some(new_path) = pick_path(item_kind) {
                match self.config.update_path(&old_path, new_path) {
                    Ok(updated) => {
                        self.icons.evict(&old_path);
                        self.icons.evict(&updated);
                        self.save_config();
                        self.status = format!("已更新路径：{}", updated.display());
                        self.status_ok = true;
                    }
                    Err(err) => {
                        self.status = err.to_owned();
                        self.status_ok = false;
                    }
                }
            }
        } else if let Some(path) = open_parent {
            match launch::open_parent_dir(&path) {
                Ok(()) => self.hide(ui.ctx()),
                Err(err) => {
                    self.status = err;
                    self.status_ok = false;
                }
            }
        } else if let Some(path) = remove {
            if self.tile_rename.as_ref().is_some_and(|r| r.path == path) {
                self.tile_rename = None;
            }
            self.config.remove(&path);
            self.icons.evict(&path);
            self.save_config();
            self.status = "已从列表移除".to_owned();
            self.status_ok = true;
        } else if let Some((path, cat)) = set_category {
            if matches!(cat.trim(), "全部" | "未分类") {
                self.status = "类别名称不能使用「全部」或「未分类」".to_owned();
                self.status_ok = false;
            } else {
                self.config.set_category(&path, &cat);
                self.save_config();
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

    /// 处理拖入窗口的本地文件/文件夹列表。
    pub(super) fn handle_dropped_files(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        let mut added = 0usize;
        let mut updated = 0usize;
        let mut last_kind = None;
        for raw_path in paths {
            if !raw_path.exists() {
                continue;
            }
            let kind = infer_kind(&raw_path);
            let resolved_path = if kind == ShortcutKind::App {
                launch::normalize_app_path(&raw_path)
            } else {
                raw_path
            };
            let name = resolved_path
                .file_stem()
                .or_else(|| resolved_path.file_name())
                .and_then(|n| n.to_str())
                .unwrap_or(kind.label())
                .to_string();
            let category = if self.page.kind() == Some(kind) {
                match &self.selected_categories[kind_index(kind)] {
                    CategoryFilter::Named(cat) => cat.clone(),
                    CategoryFilter::All | CategoryFilter::Uncategorized => String::new(),
                }
            } else {
                String::new()
            };
            let existed = self.config.contains_path(&resolved_path);
            self.config
                .add_with_category(name, resolved_path.clone(), kind, category);
            self.icons.evict(&resolved_path);
            if existed {
                updated += 1;
            } else {
                added += 1;
            }
            last_kind = Some(kind);
        }
        if added + updated == 0 {
            return;
        }
        self.save_config();
        if let Some(k) = last_kind {
            if self.page.kind().is_none() {
                self.page = super::Page::from_kind(k);
            }
        }
        self.status = match (added, updated) {
            (a, 0) => format!("已拖入添加 {a} 个快捷项"),
            (0, u) => format!("已更新 {u} 个已有快捷项"),
            (a, u) => format!("已添加 {a} 项，更新 {u} 项"),
        };
        self.status_ok = true;
    }

    /// 选择并添加一个程序、文件夹或文件。
    pub(super) fn add_current(&mut self) {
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
            .add_with_category(name, resolved_path.clone(), kind, category);
        self.icons.evict(&resolved_path);
        self.search.clear();
        self.save_config();
        self.status = if existed {
            format!("该{}已存在，已更新信息", kind.label())
        } else {
            format!("已添加{}", kind.label())
        };
        self.status_ok = true;
    }
}

/// 项目类型在数组中的下标。
pub(super) fn kind_index(kind: ShortcutKind) -> usize {
    match kind {
        ShortcutKind::App => 0,
        ShortcutKind::Folder => 1,
        ShortcutKind::File => 2,
    }
}

/// 根据路径特征推断快捷项类型。
pub(super) fn infer_kind(path: &Path) -> ShortcutKind {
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
            .set_title("选择程序")
            .add_filter("程序", &["exe", "lnk"])
            .pick_file(),
        ShortcutKind::Folder => dialog.set_title("选择文件夹").pick_folder(),
        ShortcutKind::File => dialog.set_title("选择文件").pick_file(),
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

/// 紧凑大图标快捷卡片。
#[allow(clippy::too_many_arguments)]
fn shortcut_tile(
    ui: &mut egui::Ui,
    item: &Shortcut,
    icon: Option<&egui::TextureHandle>,
    exists: bool,
    kb_selected: bool,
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
        let area =
            Rect::from_min_size(rect.right_top() + Vec2::new(-26.0, 2.0), Vec2::new(24.0, 22.0));
        ui.interact(area, id.with("more"), Sense::click())
    });
    let active = is_renaming
        || kb_selected
        || response.hovered()
        || response.has_focus()
        || more.as_ref().is_some_and(|m| m.hovered() || m.has_focus());
    let painter = ui.painter();
    let (fill, border, stroke_w) = if kb_selected {
        (p.card_hover, p.accent, 1.5)
    } else if active {
        (p.card_hover, p.card_hover_border, 1.0)
    } else {
        (p.surface, p.card_border, 1.0)
    };
    painter.rect_filled(rect, 10, fill);
    painter.rect_stroke(rect, 10, Stroke::new(stroke_w, border), StrokeKind::Inside);

    // 左上角置顶圆点标识
    if item.pinned {
        painter.circle_filled(rect.left_top() + Vec2::new(9.0, 9.0), 3.0, p.accent);
    }

    let compact = size.y < 80.0;
    let center = rect.center() - Vec2::new(0.0, if compact { 9.0 } else { 11.0 });
    let icon_rect = Rect::from_center_size(center, Vec2::splat(if compact { 28.0 } else { 32.0 }));
    if let Some(texture) = icon {
        let tint = if exists {
            Color32::WHITE
        } else {
            Color32::from_white_alpha(120)
        };
        painter.image(
            texture.id(),
            icon_rect,
            Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
            tint,
        );
    } else {
        let (mark, bg, fg) = kind_badge(item.kind, p);
        painter.rect_filled(icon_rect, 8, bg);
        painter.text(center, Align2::CENTER_CENTER, mark, FontId::proportional(14.0), fg);
    }

    // 失效路径红色角标
    if !exists {
        let badge_center = icon_rect.right_bottom() + Vec2::new(-1.0, -1.0);
        painter.circle_filled(badge_center, 6.0, p.danger_fg);
        painter.text(
            badge_center,
            Align2::CENTER_CENTER,
            "!",
            FontId::proportional(9.5),
            Color32::WHITE,
        );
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

    let name_color = if exists { p.text } else { p.muted };
    let mut job =
        egui::text::LayoutJob::simple_singleline(item.name.clone(), FontId::proportional(12.0), name_color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(size.x - 14.0);
    let name = painter.layout_job(job);
    let pos = rect.center_bottom()
        - Vec2::new(name.size().x / 2.0, name.size().y + if compact { 7.0 } else { 9.0 });
    painter.galley(pos, name, name_color);

    let mut context_action = None;
    if removable {
        response.context_menu(|ui| {
            context_action = tile_menu_contents(ui, item, exists, categories, category_draft, p);
        });
    } else {
        response.context_menu(|ui| {
            if ui.button("打开").clicked() {
                context_action = Some(TileAction::Open);
                ui.close();
            }
            if ui.button("打开所在文件夹").clicked() {
                context_action = Some(TileAction::OpenParent);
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
        let result = menu.show(|ui| tile_menu_contents(ui, item, exists, categories, category_draft, p));
        if result.is_some() || more.clicked() || more.hovered() {
            return result.and_then(|r| r.inner);
        }
    }

    let mut tip = if item.category.trim().is_empty() {
        format!("{} · {}\n{}", item.name, item.kind.label(), item.path.display())
    } else {
        format!(
            "{} · {} / {}\n{}",
            item.name,
            item.kind.label(),
            item.category,
            item.path.display()
        )
    };
    if item.pinned {
        tip.push_str("\n[已置顶]");
    }
    if !exists {
        tip.push_str("\n⚠ 目标路径不存在，可右键「修复路径」或移除");
    }
    response.on_hover_text(tip).clicked().then_some(TileAction::Open)
}

/// 卡片右键与「…」菜单共用内容。
fn tile_menu_contents(
    ui: &mut egui::Ui,
    item: &Shortcut,
    exists: bool,
    categories: &[String],
    category_draft: &mut String,
    p: theme::Palette,
) -> Option<TileAction> {
    if ui.button("打开").clicked() {
        ui.close();
        return Some(TileAction::Open);
    }
    if ui.button("打开所在文件夹").clicked() {
        ui.close();
        return Some(TileAction::OpenParent);
    }
    ui.separator();
    let pin_label = if item.pinned { "取消置顶" } else { "置顶" };
    if ui.button(pin_label).clicked() {
        ui.close();
        return Some(TileAction::TogglePin);
    }
    if ui.button("前移").clicked() {
        ui.close();
        return Some(TileAction::MoveEarlier);
    }
    if ui.button("后移").clicked() {
        ui.close();
        return Some(TileAction::MoveLater);
    }
    ui.separator();
    if ui.button("重命名").clicked() {
        ui.close();
        return Some(TileAction::StartRename);
    }
    let repair_label = if exists { "更换目标路径" } else { "修复失效路径" };
    if ui.button(repair_label).clicked() {
        ui.close();
        return Some(TileAction::RepairPath);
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
    ui.separator();
    if ui.button(RichText::new("从列表移除").color(p.danger_fg)).clicked() {
        ui.close();
        return Some(TileAction::Remove);
    }
    None
}
