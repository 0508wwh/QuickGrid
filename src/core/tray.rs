//! 托盘图标与退出菜单。

use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use super::icon::brand_icon_rgba;

/// 退出菜单标识。
const QUIT_ID: &str = "quit";

/// 托盘图标。持有期间图标保持可见。
pub struct Tray {
    /// 图标句柄。
    _icon: TrayIcon,
}

impl Tray {
    /// 创建托盘。左键不弹菜单，留给主窗口切换。
    pub fn new() -> Result<Self, String> {
        let menu = Menu::new();
        let quit = MenuItem::with_id(QUIT_ID, "退出", true, None);
        menu
            .append(&quit)
            .map_err(|error| format!("无法创建托盘菜单：{error}"))?;
        let icon = TrayIconBuilder::new()
            .with_tooltip("QuickGrid")
            .with_icon(brand_tray_icon())
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .build()
            .map_err(|error| format!("无法创建托盘图标：{error}"))?;
        Ok(Self { _icon: icon })
    }

    /// 本帧是否在托盘图标上松开左键。右键留给退出菜单。
    pub fn toggle_requested() -> bool {
        TrayIconEvent::receiver().try_iter().any(|event| {
            matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            )
        })
    }

    /// 本帧是否收到退出请求。
    pub fn quit_requested() -> bool {
        MenuEvent::receiver()
            .try_iter()
            .any(|event| event.id.0 == QUIT_ID)
    }
}

/// 托盘使用与任务栏相同的品牌图标。
fn brand_tray_icon() -> Icon {
    let (width, height, rgba) = brand_icon_rgba();
    Icon::from_rgba(rgba, width, height).expect("托盘图标尺寸与像素数量一致")
}
