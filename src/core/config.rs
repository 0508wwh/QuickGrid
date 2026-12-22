//! 用户配置：热键、自定义项目和使用记录。

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// 配置文件名。与程序数据放在同一目录。
const FILE_NAME: &str = "config.toml";

/// 默认呼出热键。使用物理键名，便于直接交给热键库解析。
pub const DEFAULT_HOTKEY: &str = "alt+Space";

/// 最近使用记录保留条数。
const MAX_RECENTS: usize = 32;

/// 持久化配置。旧文件里的 `folders` 会在读取后并入 `items`。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    /// 全局热键，例如 `alt+Space`。
    pub hotkey: String,
    /// 用户添加的程序、文件夹和文件。
    #[serde(default)]
    pub items: Vec<Shortcut>,
    /// 最近成功打开的路径，新记录在前。
    pub recents: Vec<String>,
    /// 旧版只保存文件夹。读取后迁移，保存时不再写出。
    #[serde(default, skip_serializing)]
    folders: Vec<LegacyFolder>,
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

impl Default for Config {
    fn default() -> Self {
        Self {
            hotkey: DEFAULT_HOTKEY.to_string(),
            items: Vec::new(),
            recents: Vec::new(),
            folders: Vec::new(),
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
    /// 读取配置，并把旧版文件夹迁移到统一列表。
    pub fn load(path: &Path) -> Self {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Self::default(),
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "读取配置失败，使用默认配置");
                return Self::default();
            }
        };
        let mut config = match toml::from_str::<Self>(&text) {
            Ok(config) => config,
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "配置格式无效，使用默认配置");
                return Self::default();
            }
        };
        let legacy = std::mem::take(&mut config.folders);
        for folder in legacy {
            config.add(folder.name, folder.path, ShortcutKind::Folder);
        }
        config
    }

    /// 保存配置。父目录不存在时一并创建。
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let text = toml::to_string_pretty(self).map_err(std::io::Error::other)?;
        fs::write(path, text)
    }

    /// 添加项目。同路径已存在时只更新名称和类型。
    pub fn add(&mut self, name: String, path: PathBuf, kind: ShortcutKind) {
        self.add_with_category(name, path, kind, String::new());
    }

    /// 添加项目并指定类别。同路径已存在时更新名称、类型与非空类别。
    pub fn add_with_category(
        &mut self,
        name: String,
        path: PathBuf,
        kind: ShortcutKind,
        category: String,
    ) {
        let name = name.trim().to_string();
        let category = category.trim().to_string();
        if name.is_empty() || !path.exists() {
            return;
        }
        if let Some(existing) = self.items.iter_mut().find(|item| item.path == path) {
            existing.name = name;
            existing.kind = kind;
            if !category.is_empty() {
                existing.category = category;
            }
            return;
        }
        self.items.push(Shortcut {
            name,
            path,
            kind,
            category,
        });
    }

    /// 更新指定路径项目的类别。传入空串表示移至「未分类」。
    pub fn set_category(&mut self, path: &Path, category: &str) {
        let category = category.trim().to_string();
        if let Some(existing) = self.items.iter_mut().find(|item| item.path == path) {
            existing.category = category;
        }
    }

    /// 按路径移除项目。
    pub fn remove(&mut self, path: &Path) {
        self.items.retain(|item| item.path != path);
        let key = path.to_string_lossy();
        self.recents.retain(|item| item != key.as_ref());
    }

    /// 返回指定类型的项目。
    pub fn of_kind(&self, kind: ShortcutKind) -> Vec<&Shortcut> {
        self.items.iter().filter(|item| item.kind == kind).collect()
    }

    /// 返回指定类型下已出现的非空类别列表，保持首次出现顺序。
    pub fn categories_of(&self, kind: ShortcutKind) -> Vec<String> {
        let mut categories = Vec::new();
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
        self.recents.retain(|item| item != &key);
        self.recents.insert(0, key);
        self.recents.truncate(MAX_RECENTS);
    }
}

/// 程序数据目录：新环境使用 `%APPDATA%\QuickGrid`；若已存在旧版 `%APPDATA%\Kuaijie` 且尚未建立新目录，则自动兼容沿用。
pub fn data_dir() -> PathBuf {
    let Some(roaming) =
        known_folders::get_known_folder_path(known_folders::KnownFolder::RoamingAppData)
    else {
        return PathBuf::from(".quickgrid");
    };
    let primary = roaming.join("QuickGrid");
    let legacy = roaming.join("Kuaijie");
    if !primary.exists() && legacy.exists() {
        return legacy;
    }
    primary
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
        assert!(config.categories_of(ShortcutKind::Folder).is_empty());
        assert!(config.has_uncategorized(ShortcutKind::Folder));
    }
}
