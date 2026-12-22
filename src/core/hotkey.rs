//! 全局热键解析与注册。

use global_hotkey::hotkey::HotKey;
use global_hotkey::GlobalHotKeyManager;

/// 已注册热键。管理器必须活过注册周期，否则热键会失效。
pub struct HotkeyRegistration {
    /// 热键管理器。字段保持存活，释放后热键会注销。
    _manager: GlobalHotKeyManager,
    /// 当前热键，供事件过滤。
    hotkey: HotKey,
}

impl HotkeyRegistration {
    /// 注册热键。字符串无效或被其他程序占用时返回错误说明。
    pub fn register(text: &str) -> Result<Self, String> {
        let hotkey = text
            .parse::<HotKey>()
            .map_err(|error| format!("热键“{text}”无效：{error}"))?;
        let manager = GlobalHotKeyManager::new().map_err(|error| format!("无法创建热键管理器：{error}"))?;
        manager
            .register(hotkey)
            .map_err(|error| format!("热键“{text}”注册失败：{error}"))?;
        Ok(Self { _manager: manager, hotkey })
    }

    /// 当前热键标识。
    pub fn id(&self) -> u32 {
        self.hotkey.id()
    }

    /// 显示用的热键文本。
    pub fn label(&self) -> String {
        self.hotkey.into_string()
    }
}
