//! 用户配置：热键、自定义项目和使用记录。

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Once;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// 配置文件名。与程序数据放在同一目录。
const FILE_NAME: &str = "config.toml";

/// 默认呼出热键。使用物理键名，便于直接交给热键库解析。
pub const DEFAULT_HOTKEY: &str = "alt+Space";

/// 最近使用记录保留条数。
const MAX_RECENTS: usize = 32;

/// 窗口呼出触发方式。
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum TriggerMode {
    /// 鼠标位于任务栏时，左键双击唤出（默认）。
    #[default]
    #[serde(alias = "taskbar_long_press")]
    TaskbarDoubleClick,
    /// 仅使用全局键盘热键唤出。
    KeyboardHotkey,
    /// 同时启用任务栏双击左键与全局键盘热键。
    Both,
}

/// 外观主题模式。
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    /// 跟随 Windows 系统浅色/深色设置（默认）。
    #[default]
    System,
    /// 固定使用浅色模式。
    Light,
    /// 固定使用深色模式。
    Dark,
}

impl ThemeMode {
    /// 设置页展示名称。
    pub fn label(self) -> &'static str {
        match self {
            Self::System => "跟随 Windows",
            Self::Light => "浅色",
            Self::Dark => "深色",
        }
    }

    /// 全部可选模式。
    pub const ALL: [Self; 3] = [Self::System, Self::Light, Self::Dark];
}

/// 界面配色方案（每套方案均内置浅色与深色两套调校色板）。
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ColorScheme {
    /// 晴空蓝（默认）。
    #[default]
    SkyBlue,
    /// 森氧绿。
    Emerald,
    /// 暖阳橙。
    Amber,
    /// 星雾紫。
    Violet,
    /// 石墨灰。
    Graphite,
}

impl ColorScheme {
    /// 设置页展示名称。
    pub fn label(self) -> &'static str {
        match self {
            Self::SkyBlue => "晴空蓝",
            Self::Emerald => "森氧绿",
            Self::Amber => "暖阳橙",
            Self::Violet => "星雾紫",
            Self::Graphite => "石墨灰",
        }
    }

    /// 全部可选配色方案。
    pub const ALL: [Self; 5] = [
        Self::SkyBlue,
        Self::Emerald,
        Self::Amber,
        Self::Violet,
        Self::Graphite,
    ];
}

impl TriggerMode {
    /// 是否启用任务栏左键双击唤出。
    pub fn uses_taskbar_double_click(self) -> bool {
        matches!(self, Self::TaskbarDoubleClick | Self::Both)
    }

    /// 是否启用全局键盘热键唤出。
    pub fn uses_keyboard_hotkey(self) -> bool {
        matches!(self, Self::KeyboardHotkey | Self::Both)
    }

    /// 设置页展示名称。
    pub fn label(self) -> &'static str {
        match self {
            Self::TaskbarDoubleClick => "任务栏双击左键",
            Self::KeyboardHotkey => "键盘热键",
            Self::Both => "同时启用",
        }
    }
}

/// 持久化配置。旧文件里的 `folders` 会在读取后并入 `items`。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    /// 呼出方式（默认任务栏双击左键）。
    #[serde(default)]
    pub trigger_mode: TriggerMode,
    /// 全局热键，例如 `alt+Space`。
    #[serde(default = "default_hotkey")]
    pub hotkey: String,
    /// 外观主题模式（默认跟随 Windows）。
    #[serde(default)]
    pub theme_mode: ThemeMode,
    /// 界面配色方案（默认晴空蓝）。
    #[serde(default)]
    pub color_scheme: ColorScheme,
    /// 上次记忆的窗口尺寸 `[宽, 高]`（逻辑像素）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_size: Option<[f32; 2]>,
    /// 用户添加的程序、文件夹和文件。
    #[serde(default)]
    pub items: Vec<Shortcut>,
    /// 最近成功打开的路径，新记录在前。
    pub recents: Vec<String>,
    /// 各类型下显式保存的类别列表（支持空分类，保持创建顺序）。
    #[serde(default, skip_serializing_if = "CategoryLists::is_empty")]
    pub categories: CategoryLists,
    /// 旧版只保存文件夹。读取后迁移，保存时不再写出。
    #[serde(default, skip_serializing)]
    folders: Vec<LegacyFolder>,
    /// 加载配置时遇到的非致命告警（如损坏备份提示），不持久化。
    #[serde(skip)]
    pub load_warning: Option<String>,
}

/// 程序、文件夹、文件各自保存的类别列表。
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct CategoryLists {
    /// 程序分类列表。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub app: Vec<String>,
    /// 文件夹分类列表。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub folder: Vec<String>,
    /// 文件分类列表。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub file: Vec<String>,
}

impl CategoryLists {
    /// 是否三种类型下均无显式分类。
    fn is_empty(&self) -> bool {
        self.app.is_empty() && self.folder.is_empty() && self.file.is_empty()
    }

    /// 返回指定类型的分类列表只读引用。
    fn of(&self, kind: ShortcutKind) -> &[String] {
        match kind {
            ShortcutKind::App => &self.app,
            ShortcutKind::Folder => &self.folder,
            ShortcutKind::File => &self.file,
        }
    }

    /// 返回指定类型的分类列表可变引用。
    fn of_mut(&mut self, kind: ShortcutKind) -> &mut Vec<String> {
        match kind {
            ShortcutKind::App => &mut self.app,
            ShortcutKind::Folder => &mut self.folder,
            ShortcutKind::File => &mut self.file,
        }
    }
}

/// 一个可点击打开的项目。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Shortcut {
    /// 列表中显示的名称。
    pub name: String,
    /// 绝对路径。
    pub path: PathBuf,
    /// 项目类型，决定放在哪个导航页。
    pub kind: ShortcutKind,
    /// 类别子标签。为空时归入「未分类」。
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub category: String,
    /// 是否置顶显示。
    #[serde(default, skip_serializing_if = "is_false")]
    pub pinned: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

/// 左侧导航对应的项目类型。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ShortcutKind {
    /// 可执行程序。
    App,
    /// 文件夹。
    Folder,
    /// 普通文件。
    File,
}

/// 旧版文件夹记录。只用于读取历史配置。
#[derive(Debug, Clone, Serialize, Deserialize)]
struct LegacyFolder {
    /// 显示名称。
    name: String,
    /// 文件夹路径。
    path: PathBuf,
}

/// 供 serde 反序列化默认热键使用。
fn default_hotkey() -> String {
    DEFAULT_HOTKEY.to_string()
}

impl Default for Config {
    fn default() -> Self {
        Self {
            trigger_mode: TriggerMode::default(),
            hotkey: DEFAULT_HOTKEY.to_string(),
            theme_mode: ThemeMode::default(),
            color_scheme: ColorScheme::default(),
            window_size: None,
            items: Vec::new(),
            recents: Vec::new(),
            categories: CategoryLists::default(),
            folders: Vec::new(),
            load_warning: None,
        }
    }
}

impl ShortcutKind {
    /// 导航和空状态使用的中文名称。
    pub fn label(self) -> &'static str {
        match self {
            Self::App => "程序",
            Self::Folder => "文件夹",
            Self::File => "文件",
        }
    }
}

impl Config {
    /// 读取配置，并把旧版文件夹迁移到统一列表。解析失败时先自动备份损坏文件。
    pub fn load(path: &Path) -> Self {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Self::default(),
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "读取配置失败，使用默认配置");
                let mut cfg = Self::default();
                cfg.load_warning = Some(format!("读取配置失败（{error}），已临时使用默认配置"));
                return cfg;
            }
        };
        let mut config = match toml::from_str::<Self>(&text) {
            Ok(config) => config,
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "配置格式无效，已备份并使用默认配置");
                let backup = backup_corrupt_file(path);
                let mut cfg = Self::default();
                cfg.load_warning = Some(match backup {
                    Some(bak) => format!("原配置解析失败，已备份至 {}", bak.display()),
                    None => "原配置解析失败，已临时使用默认配置".to_string(),
                });
                return cfg;
            }
        };
        let legacy = std::mem::take(&mut config.folders);
        for folder in legacy {
            config.add(folder.name, folder.path, ShortcutKind::Folder);
        }
        if config.normalize_app_shortcuts() {
            let _ = config.save(path);
        }
        config
    }

    /// 原子保存配置（先写临时文件再替换目标，避免中途断电或崩溃损坏原配置）。
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let text = toml::to_string_pretty(self).map_err(std::io::Error::other)?;
        atomic_write_text(path, &text)
    }

    /// 添加项目。同路径已存在时只更新名称和类型。
    pub fn add(&mut self, name: String, path: PathBuf, kind: ShortcutKind) {
        self.add_with_category(name, path, kind, String::new());
    }

    /// 添加项目并指定类别。程序快捷方式会自动解析为目标 `.exe`，同路径已存在时更新而非重复添加。
    pub fn add_with_category(
        &mut self,
        name: String,
        path: PathBuf,
        kind: ShortcutKind,
        category: String,
    ) {
        let path = if kind == ShortcutKind::App {
            crate::core::launch::normalize_app_path(&path)
        } else {
            path
        };
        let name = name.trim().to_string();
        let category = category.trim().to_string();
        if name.is_empty() || !path.exists() {
            return;
        }
        if let Some(existing) = self
            .items
            .iter_mut()
            .find(|item| paths_equal(&item.path, &path))
        {
            existing.name = name;
            existing.path = path;
            existing.kind = kind;
            if !category.is_empty() {
                existing.category = category.clone();
                self.ensure_category(kind, &category);
            }
            return;
        }
        if !category.is_empty() {
            self.ensure_category(kind, &category);
        }
        self.items.push(Shortcut {
            name,
            path,
            kind,
            category,
            pinned: false,
        });
    }

    /// 检查配置中是否已存在指定路径（Windows 路径大小写不敏感）。
    pub fn contains_path(&self, path: &Path) -> bool {
        self.items.iter().any(|item| paths_equal(&item.path, path))
    }

    /// 将已收录的程序 `.lnk` 规范化为目标 `.exe`，并按规范化路径去重（保留靠前项的名称与分类）。
    /// 返回是否有实际变更。
    pub fn normalize_app_shortcuts(&mut self) -> bool {
        let mut changed = false;
        let mut deduped: Vec<Shortcut> = Vec::with_capacity(self.items.len());
        for mut item in std::mem::take(&mut self.items) {
            if item.kind == ShortcutKind::App {
                let resolved = crate::core::launch::normalize_app_path(&item.path);
                if resolved != item.path {
                    item.path = resolved;
                    changed = true;
                }
            }
            if let Some(existing) = deduped
                .iter_mut()
                .find(|entry| entry.kind == item.kind && paths_equal(&entry.path, &item.path))
            {
                if existing.category.trim().is_empty() && !item.category.trim().is_empty() {
                    existing.category = item.category;
                }
                changed = true;
            } else {
                deduped.push(item);
            }
        }
        self.items = deduped;

        let mut new_recents: Vec<String> = Vec::with_capacity(self.recents.len());
        for raw in std::mem::take(&mut self.recents) {
            let orig = PathBuf::from(&raw);
            let resolved = crate::core::launch::normalize_app_path(&orig);
            let resolved_str = resolved.to_string_lossy().to_string();
            if resolved_str != raw {
                changed = true;
            }
            if new_recents
                .iter()
                .any(|existing| paths_equal(Path::new(existing), &resolved))
            {
                changed = true;
            } else {
                new_recents.push(resolved_str);
            }
        }
        self.recents = new_recents;
        changed
    }

    /// 更新指定路径项目的类别。传入空串表示移至「未分类」。
    pub fn set_category(&mut self, path: &Path, category: &str) {
        let category = category.trim().to_string();
        let mut matched_kind = None;
        if let Some(existing) = self
            .items
            .iter_mut()
            .find(|item| paths_equal(&item.path, path))
        {
            existing.category = category.clone();
            matched_kind = Some(existing.kind);
        }
        if let Some(kind) = matched_kind
            && !category.is_empty()
        {
            self.ensure_category(kind, &category);
        }
    }

    /// 确保非空类别记录在指定类型的分类列表中。
    fn ensure_category(&mut self, kind: ShortcutKind, category: &str) {
        let cat = category.trim();
        if cat.is_empty() {
            return;
        }
        let list = self.categories.of_mut(kind);
        if !list.iter().any(|existing| existing == cat) {
            list.push(cat.to_string());
        }
    }

    /// 校验分类名称是否合法。
    fn validate_category_name(name: &str) -> Result<String, &'static str> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err("类别名称不能为空");
        }
        if matches!(trimmed, "全部" | "未分类") {
            return Err("类别名称不能使用「全部」或「未分类」");
        }
        Ok(trimmed.to_string())
    }

    /// 在指定类型下新建一个分类（允许初始为空）。
    pub fn add_category(&mut self, kind: ShortcutKind, name: &str) -> Result<String, &'static str> {
        let name = Self::validate_category_name(name)?;
        if self.categories_of(kind).iter().any(|existing| existing == &name) {
            return Err("该类别已存在");
        }
        let mut merged = self.categories_of(kind);
        merged.push(name.clone());
        *self.categories.of_mut(kind) = merged;
        Ok(name)
    }

    /// 重命名指定类型下的类别，并同步更新该类型下所有归属项目。
    pub fn rename_category(
        &mut self,
        kind: ShortcutKind,
        old_name: &str,
        new_name: &str,
    ) -> Result<String, &'static str> {
        let old_name = old_name.trim();
        let new_name = Self::validate_category_name(new_name)?;
        let mut merged = self.categories_of(kind);
        let Some(pos) = merged.iter().position(|existing| existing == old_name) else {
            return Err("原类别不存在");
        };
        if old_name == new_name {
            return Ok(new_name);
        }
        if merged.iter().any(|existing| existing == &new_name) {
            return Err("目标类别名称已存在");
        }
        merged[pos] = new_name.clone();
        *self.categories.of_mut(kind) = merged;
        for item in self.items.iter_mut().filter(|item| item.kind == kind) {
            if item.category.trim() == old_name {
                item.category = new_name.clone();
            }
        }
        Ok(new_name)
    }

    /// 删除指定类型下的类别，原归属项目自动移至「未分类」。
    pub fn remove_category(&mut self, kind: ShortcutKind, name: &str) -> bool {
        let name = name.trim();
        let mut merged = self.categories_of(kind);
        let before = merged.len();
        merged.retain(|existing| existing != name);
        if merged.len() == before {
            return false;
        }
        *self.categories.of_mut(kind) = merged;
        for item in self.items.iter_mut().filter(|item| item.kind == kind) {
            if item.category.trim() == name {
                item.category.clear();
            }
        }
        true
    }

    /// 按路径移除项目。
    pub fn remove(&mut self, path: &Path) {
        self.items.retain(|item| !paths_equal(&item.path, path));
        self.recents
            .retain(|item| !paths_equal(Path::new(item), path));
    }

    /// 重命名指定路径项目的显示名称（不修改磁盘文件或文件夹）。
    pub fn rename(&mut self, path: &Path, new_name: &str) -> Result<String, &'static str> {
        let trimmed = new_name.trim();
        if trimmed.is_empty() {
            return Err("名称不能为空");
        }
        let Some(existing) = self
            .items
            .iter_mut()
            .find(|item| paths_equal(&item.path, path))
        else {
            return Err("项目不存在");
        };
        existing.name = trimmed.to_string();
        Ok(existing.name.clone())
    }

    /// 切换指定路径项目的置顶状态，返回新状态。
    pub fn toggle_pin(&mut self, path: &Path) -> Option<bool> {
        let item = self
            .items
            .iter_mut()
            .find(|item| paths_equal(&item.path, path))?;
        item.pinned = !item.pinned;
        Some(item.pinned)
    }

    /// 在同类型与同置顶分区内前移（delta < 0）或后移（delta > 0）快捷项顺序。
    pub fn move_item(&mut self, path: &Path, kind: ShortcutKind, delta: isize) -> bool {
        if delta == 0 {
            return false;
        }
        let Some(src_idx) = self
            .items
            .iter()
            .position(|item| item.kind == kind && paths_equal(&item.path, path))
        else {
            return false;
        };
        let pinned = self.items[src_idx].pinned;
        let peer_indices: Vec<usize> = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.kind == kind && item.pinned == pinned)
            .map(|(i, _)| i)
            .collect();
        let Some(pos) = peer_indices.iter().position(|&i| i == src_idx) else {
            return false;
        };
        let target_pos = if delta < 0 {
            pos.checked_sub(delta.unsigned_abs())
        } else {
            pos.checked_add(delta as usize)
                .filter(|&p| p < peer_indices.len())
        };
        let Some(target_pos) = target_pos else {
            return false;
        };
        let dst_idx = peer_indices[target_pos];
        self.items.swap(src_idx, dst_idx);
        true
    }

    /// 修复快捷项的目标路径（保留显示名、分类和置顶状态）。
    pub fn update_path(&mut self, old_path: &Path, new_path: PathBuf) -> Result<PathBuf, &'static str> {
        let Some(idx) = self
            .items
            .iter()
            .position(|item| paths_equal(&item.path, old_path))
        else {
            return Err("项目不存在");
        };
        let kind = self.items[idx].kind;
        let resolved = if kind == ShortcutKind::App {
            crate::core::launch::normalize_app_path(&new_path)
        } else {
            new_path
        };
        if !resolved.exists() {
            return Err("目标路径不存在");
        }
        if self
            .items
            .iter()
            .enumerate()
            .any(|(i, item)| i != idx && paths_equal(&item.path, &resolved))
        {
            return Err("目标路径已在列表中");
        }
        self.items[idx].path = resolved.clone();
        Ok(resolved)
    }

    /// 返回指定类型的项目（置顶项自动排在前面，各自保持原顺序）。
    pub fn of_kind(&self, kind: ShortcutKind) -> Vec<&Shortcut> {
        let mut pinned = Vec::new();
        let mut regular = Vec::new();
        for item in self.items.iter().filter(|item| item.kind == kind) {
            if item.pinned {
                pinned.push(item);
            } else {
                regular.push(item);
            }
        }
        pinned.extend(regular);
        pinned
    }

    /// 返回指定类型下已出现的非空类别列表（含已新建的空分类），保持创建与首次出现顺序。
    pub fn categories_of(&self, kind: ShortcutKind) -> Vec<String> {
        let mut categories = Vec::new();
        for cat in self.categories.of(kind) {
            let cat = cat.trim();
            if !cat.is_empty() && !categories.iter().any(|existing| existing == cat) {
                categories.push(cat.to_string());
            }
        }
        for item in self.items.iter().filter(|item| item.kind == kind) {
            let cat = item.category.trim();
            if !cat.is_empty() && !categories.iter().any(|existing| existing == cat) {
                categories.push(cat.to_string());
            }
        }
        categories
    }

    /// 判断指定类型下是否存在未分类项目。
    pub fn has_uncategorized(&self, kind: ShortcutKind) -> bool {
        self.items
            .iter()
            .any(|item| item.kind == kind && item.category.trim().is_empty())
    }

    /// 把成功打开的路径记到最前，并去掉更早的重复项。
    pub fn remember(&mut self, path: &Path) {
        let key = path.to_string_lossy().to_string();
        self.recents
            .retain(|item| !paths_equal(Path::new(item), path));
        self.recents.insert(0, key);
        self.recents.truncate(MAX_RECENTS);
    }
}

/// 规范化 Windows 路径并做大小写不敏感比较，防止斜杠或大小写差异导致重复收录。
pub fn paths_equal(a: &Path, b: &Path) -> bool {
    normalize_path_key(a) == normalize_path_key(b)
}

/// 生成用于相等比较与缓存索引的规范路径键。
pub fn normalize_path_key(path: &Path) -> String {
    let mut s = path.to_string_lossy().replace('/', "\\");
    if let Some(stripped) = s.strip_prefix(r"\\?\") {
        s = stripped.to_string();
    }
    while s.len() > 3 && s.ends_with('\\') {
        s.pop();
    }
    s.to_lowercase()
}

/// 原子写入文本文件：先写入同目录临时文件并刷盘，再用替换语义落盘。
fn atomic_write_text(path: &Path, text: &str) -> std::io::Result<()> {
    let tmp = path.with_extension(format!("toml.tmp.{}", std::process::id()));
    let write_res = (|| -> std::io::Result<()> {
        let mut file = fs::File::create(&tmp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(err) = write_res {
        let _ = fs::remove_file(&tmp);
        return Err(err);
    }
    replace_file_atomically(&tmp, path).map_err(|err| {
        let _ = fs::remove_file(&tmp);
        err
    })
}

/// 使用 Windows `MoveFileExW` 原子替换目标文件，非 Windows 回退到 `fs::rename`。
#[cfg(target_os = "windows")]
fn replace_file_atomically(src: &Path, dst: &Path) -> std::io::Result<()> {
    use windows::core::HSTRING;
    use windows::Win32::Storage::FileSystem::{
        MoveFileExW, MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH,
    };

    let src_w = HSTRING::from(src.as_os_str());
    let dst_w = HSTRING::from(dst.as_os_str());
    unsafe { MoveFileExW(&src_w, &dst_w, MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH) }
        .map_err(|e| std::io::Error::other(format!("MoveFileExW 失败：{e}")))
}

#[cfg(not(target_os = "windows"))]
fn replace_file_atomically(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::rename(src, dst)
}

/// 将损坏的配置文件备份到同目录，防止后续写入直接覆盖清空。
fn backup_corrupt_file(path: &Path) -> Option<PathBuf> {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let backup = path.with_extension(format!("toml.corrupt.{ts}.bak"));
    fs::copy(path, &backup).ok()?;
    Some(backup)
}

/// 程序数据目录：固定使用 `%APPDATA%\QuickGrid`。
/// 首次运行时若新目录尚不存在且检测到旧版 `%APPDATA%\Kuaijie`，会自动复制迁移 `config.toml` 与 `proxy`。
pub fn data_dir() -> PathBuf {
    let Some(roaming) =
        known_folders::get_known_folder_path(known_folders::KnownFolder::RoamingAppData)
    else {
        return PathBuf::from(".quickgrid");
    };
    let primary = roaming.join("QuickGrid");
    let legacy = roaming.join("Kuaijie");
    static MIGRATE_ONCE: Once = Once::new();
    MIGRATE_ONCE.call_once(|| {
        migrate_legacy_dir(&legacy, &primary);
    });
    primary
}

/// 若新目录不存在且旧目录存在，则复制迁移配置文件与代理目录（保留旧目录作备份）。
fn migrate_legacy_dir(legacy: &Path, primary: &Path) {
    if primary.exists() || !legacy.exists() {
        return;
    }
    if let Err(error) = fs::create_dir_all(primary) {
        tracing::warn!(path = %primary.display(), %error, "创建 QuickGrid 数据目录失败");
        return;
    }
    let legacy_cfg = legacy.join(FILE_NAME);
    if legacy_cfg.is_file() {
        let _ = fs::copy(&legacy_cfg, primary.join(FILE_NAME));
    }
    let legacy_proxy = legacy.join("proxy");
    if legacy_proxy.is_dir() {
        let _ = copy_dir_recursive(&legacy_proxy, &primary.join("proxy"));
    }
}

/// 递归复制目录内容，用于旧版代理数据一次性迁移。
fn copy_dir_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir_recursive(&src_path, &dst_path)?;
        } else {
            fs::copy(&src_path, &dst_path)?;
        }
    }
    Ok(())
}

/// 配置文件路径。
pub fn config_path() -> PathBuf {
    data_dir().join(FILE_NAME)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_updates_same_path() {
        let mut config = Config::default();
        let path = std::env::temp_dir();
        config.add("旧名称".to_string(), path.clone(), ShortcutKind::Folder);
        config.add("新名称".to_string(), path, ShortcutKind::Folder);
        assert_eq!(config.items.len(), 1);
        assert_eq!(config.items[0].name, "新名称");
    }

    #[test]
    fn legacy_folders_move_into_items() {
        let raw = r#"
hotkey = "alt+Space"
recents = []
[[folders]]
name = "下载"
path = "C:/Users/Public"
"#;
        let config: Config = toml::from_str(raw).unwrap();
        assert_eq!(config.folders.len(), 1);
        assert!(config.items.is_empty());
    }

    #[test]
    fn category_roundtrip_and_filtering() {
        let mut config = Config::default();
        let path = std::env::temp_dir();
        config.add_with_category(
            "示例".to_string(),
            path.clone(),
            ShortcutKind::Folder,
            "工作目录".to_string(),
        );
        assert_eq!(config.categories_of(ShortcutKind::Folder), vec!["工作目录"]);
        assert!(!config.has_uncategorized(ShortcutKind::Folder));

        config.set_category(&path, "");
        assert_eq!(config.categories_of(ShortcutKind::Folder), vec!["工作目录"]);
        assert!(config.has_uncategorized(ShortcutKind::Folder));

        assert!(config.remove_category(ShortcutKind::Folder, "工作目录"));
        assert!(config.categories_of(ShortcutKind::Folder).is_empty());
    }

    #[test]
    fn add_and_rename_category_updates_items_and_persists() {
        let mut config = Config::default();
        let path = std::env::temp_dir();
        let other_path = std::env::current_dir().unwrap();
        assert_eq!(
            config.add_category(ShortcutKind::App, "  开发工具  "),
            Ok("开发工具".to_string())
        );
        assert!(config.add_category(ShortcutKind::App, "开发工具").is_err());
        assert!(config.add_category(ShortcutKind::App, "").is_err());
        assert!(config.add_category(ShortcutKind::App, "未分类").is_err());

        config.add_with_category(
            "示例程序".to_string(),
            path,
            ShortcutKind::App,
            "开发工具".to_string(),
        );
        config.add_with_category(
            "同名目录分类".to_string(),
            other_path,
            ShortcutKind::Folder,
            "开发工具".to_string(),
        );

        assert_eq!(
            config.rename_category(ShortcutKind::App, "开发工具", "常用开发"),
            Ok("常用开发".to_string())
        );
        assert_eq!(config.categories_of(ShortcutKind::App), vec!["常用开发"]);
        assert_eq!(config.of_kind(ShortcutKind::App)[0].category, "常用开发");
        // 其他类型的同名分类不受影响。
        assert_eq!(config.categories_of(ShortcutKind::Folder), vec!["开发工具"]);

        let raw = toml::to_string_pretty(&config).unwrap();
        let reloaded: Config = toml::from_str(&raw).unwrap();
        assert_eq!(reloaded.categories_of(ShortcutKind::App), vec!["常用开发"]);
    }

    #[test]
    fn rename_shortcut_updates_display_name() {
        let mut config = Config::default();
        let folder = std::env::temp_dir();
        config.add("原目录".to_string(), folder.clone(), ShortcutKind::Folder);
        assert!(config.rename(&folder, "   ").is_err());
        assert_eq!(
            config.rename(&folder, "  常用目录  "),
            Ok("常用目录".to_string())
        );
        assert_eq!(config.of_kind(ShortcutKind::Folder)[0].name, "常用目录");
    }

    #[test]
    fn trigger_mode_defaults_to_taskbar_double_click_and_reads_legacy_alias() {
        let raw = r#"
hotkey = "alt+Space"
recents = []
"#;
        let config: Config = toml::from_str(raw).unwrap();
        assert_eq!(config.trigger_mode, TriggerMode::TaskbarDoubleClick);

        let legacy = r#"
trigger_mode = "taskbar_long_press"
taskbar_hold_ms = 450
hotkey = "alt+Space"
recents = []
"#;
        let mut migrated: Config = toml::from_str(legacy).unwrap();
        assert_eq!(migrated.trigger_mode, TriggerMode::TaskbarDoubleClick);

        migrated.trigger_mode = TriggerMode::Both;
        let saved = toml::to_string_pretty(&migrated).unwrap();
        let reloaded: Config = toml::from_str(&saved).unwrap();
        assert_eq!(reloaded.trigger_mode, TriggerMode::Both);
    }

    #[test]
    fn migrate_legacy_dir_copies_config_and_proxy_without_removing_legacy() {
        let root = std::env::temp_dir().join(format!("quickgrid_migrate_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        let legacy = root.join("Kuaijie");
        let primary = root.join("QuickGrid");
        fs::create_dir_all(legacy.join("proxy").join("core")).unwrap();
        fs::write(legacy.join(FILE_NAME), "hotkey = \"alt+Space\"\n").unwrap();
        fs::write(legacy.join("proxy").join("settings.json"), "{}").unwrap();
        fs::write(legacy.join("proxy").join("core").join("config.yaml"), "port: 7890\n").unwrap();
        fs::write(legacy.join("kuaijie.log"), "old log").unwrap();

        migrate_legacy_dir(&legacy, &primary);

        assert!(primary.join(FILE_NAME).is_file());
        assert!(primary.join("proxy").join("settings.json").is_file());
        assert!(primary.join("proxy").join("core").join("config.yaml").is_file());
        assert!(!primary.join("kuaijie.log").exists());
        assert!(legacy.join(FILE_NAME).is_file());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn theme_preferences_default_and_roundtrip() {
        let raw = r#"
hotkey = "alt+Space"
recents = []
"#;
        let mut config: Config = toml::from_str(raw).unwrap();
        assert_eq!(config.theme_mode, ThemeMode::System);
        assert_eq!(config.color_scheme, ColorScheme::SkyBlue);

        config.theme_mode = ThemeMode::Dark;
        config.color_scheme = ColorScheme::Emerald;
        let saved = toml::to_string_pretty(&config).unwrap();
        let reloaded: Config = toml::from_str(&saved).unwrap();
        assert_eq!(reloaded.theme_mode, ThemeMode::Dark);
        assert_eq!(reloaded.color_scheme, ColorScheme::Emerald);
    }

    #[test]
    fn paths_equal_ignores_case_and_slashes() {
        assert!(paths_equal(
            Path::new(r"C:\Program Files\App\app.exe"),
            Path::new("c:/program files/app/APP.EXE")
        ));
        assert!(paths_equal(
            Path::new(r"\\?\D:\Tools\"),
            Path::new(r"d:\tools")
        ));
    }

    #[test]
    fn normalize_app_shortcuts_deduplicates_case_insensitively() {
        let mut config = Config::default();
        config.items.push(Shortcut {
            name: "Cursor".to_string(),
            path: PathBuf::from(r"C:\Apps\Cursor\Cursor.exe"),
            kind: ShortcutKind::App,
            category: "AI 与开发".to_string(),
            pinned: false,
        });
        config.items.push(Shortcut {
            name: "Cursor 重复".to_string(),
            path: PathBuf::from(r"c:\apps\cursor\cursor.exe"),
            kind: ShortcutKind::App,
            category: "其他".to_string(),
            pinned: false,
        });
        assert!(config.normalize_app_shortcuts());
        assert_eq!(config.items.len(), 1);
        assert_eq!(config.items[0].name, "Cursor");
        assert_eq!(config.items[0].category, "AI 与开发");
    }

    #[test]
    fn pin_and_move_item_orders_correctly() {
        let mut config = Config::default();
        config.items.push(Shortcut {
            name: "A".into(),
            path: PathBuf::from(r"C:\A.exe"),
            kind: ShortcutKind::App,
            category: String::new(),
            pinned: false,
        });
        config.items.push(Shortcut {
            name: "B".into(),
            path: PathBuf::from(r"C:\B.exe"),
            kind: ShortcutKind::App,
            category: String::new(),
            pinned: false,
        });
        config.items.push(Shortcut {
            name: "C".into(),
            path: PathBuf::from(r"C:\C.exe"),
            kind: ShortcutKind::App,
            category: String::new(),
            pinned: false,
        });
        assert!(config.move_item(Path::new(r"C:\C.exe"), ShortcutKind::App, -1));
        let names: Vec<_> = config.of_kind(ShortcutKind::App).iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, vec!["A", "C", "B"]);

        assert_eq!(config.toggle_pin(Path::new(r"C:\B.exe")), Some(true));
        let names: Vec<_> = config.of_kind(ShortcutKind::App).iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, vec!["B", "A", "C"]);
    }

    #[test]
    fn corrupt_config_is_backed_up_on_load() {
        let root = std::env::temp_dir().join(format!("quickgrid_corrupt_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let path = root.join(FILE_NAME);
        fs::write(&path, "not valid toml = [[[").unwrap();

        let loaded = Config::load(&path);
        assert!(loaded.load_warning.is_some());
        let has_bak = fs::read_dir(&root)
            .unwrap()
            .filter_map(Result::ok)
            .any(|e| e.file_name().to_string_lossy().contains(".corrupt."));
        assert!(has_bak);
        let _ = fs::remove_dir_all(&root);
    }
}
