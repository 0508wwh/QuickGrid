//! 晴空蓝统一主题色板与全局控件视觉配置。

use eframe::egui::{self, Color32, Stroke};

/// 主内容区画布背景。
pub const BG: Color32 = Color32::from_rgb(243, 247, 253);
/// 顶部栏与卡片表面背景。
pub const SURFACE: Color32 = Color32::WHITE;
/// 卡片悬停背景。
pub const CARD_HOVER: Color32 = Color32::from_rgb(225, 235, 255);
/// 通用分隔线。
pub const DIVIDER: Color32 = Color32::from_rgb(226, 231, 239);
/// 卡片默认描边。
pub const CARD_BORDER: Color32 = Color32::from_rgb(225, 230, 238);
/// 卡片悬停描边。
pub const CARD_HOVER_BORDER: Color32 = Color32::from_rgb(37, 99, 235);
/// 输入框描边。
pub const INPUT_BORDER: Color32 = Color32::from_rgb(207, 216, 229);
/// 主文字颜色。
pub const TEXT: Color32 = Color32::from_rgb(24, 39, 63);
/// 次要说明文字颜色。
pub const MUTED: Color32 = Color32::from_rgb(94, 108, 129);
/// 导航默认文字颜色。
pub const NAV_TEXT: Color32 = Color32::from_rgb(71, 85, 105);
/// 顶部分类和窗口按钮悬停背景。
pub const NAV_HOVER: Color32 = Color32::from_rgb(225, 235, 255);
/// 主题主色。
pub const ACCENT: Color32 = Color32::from_rgb(37, 99, 235);
/// 主题主色悬停/激活文字。
pub const ACCENT_DARK: Color32 = Color32::from_rgb(29, 78, 216);
/// 主题主色按下。
pub const ACCENT_PRESSED: Color32 = Color32::from_rgb(30, 64, 175);
/// 提示与状态块浅底。
pub const HINT_BG: Color32 = Color32::from_rgb(248, 250, 252);
/// 类型胶囊底色。
pub const PILL_BG: Color32 = Color32::from_rgb(238, 242, 247);
/// 危险操作悬停背景。
pub const DANGER_BG: Color32 = Color32::from_rgb(254, 242, 242);
/// 危险操作文字/实心背景。
pub const DANGER_FG: Color32 = Color32::from_rgb(220, 38, 38);
/// 正常运行状态点颜色。
pub const OK_DOT: Color32 = Color32::from_rgb(16, 185, 129);
/// 代理运行绿色按钮。
pub const OK_STRONG: Color32 = Color32::from_rgb(22, 163, 74);
/// 程序徽章背景与前景。
pub const APP_BG: Color32 = Color32::from_rgb(239, 246, 255);
pub const APP_FG: Color32 = Color32::from_rgb(37, 99, 235);
/// 文件夹徽章背景与前景。
pub const DIR_BG: Color32 = Color32::from_rgb(255, 251, 235);
pub const DIR_FG: Color32 = Color32::from_rgb(217, 119, 6);
/// 文件徽章背景与前景。
pub const FILE_BG: Color32 = Color32::from_rgb(236, 253, 245);
pub const FILE_FG: Color32 = Color32::from_rgb(5, 150, 105);
/// 日志区深色控制台背景。
pub const LOG_BG: Color32 = Color32::from_rgb(15, 23, 42);
/// 日志区文字颜色。
pub const LOG_TEXT: Color32 = Color32::from_rgb(226, 232, 240);

/// 构建晴空蓝全局控件配色。
pub fn panel_visuals() -> egui::Visuals {
    let mut visuals = egui::Visuals::light();
    visuals.panel_fill = BG;
    visuals.window_fill = SURFACE;
    visuals.extreme_bg_color = SURFACE;
    visuals.faint_bg_color = HINT_BG;
    visuals.override_text_color = Some(TEXT);
    visuals.window_stroke = Stroke::new(1.0, CARD_BORDER);

    visuals.widgets.noninteractive.bg_fill = SURFACE;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, INPUT_BORDER);
    visuals.widgets.noninteractive.fg_stroke.color = TEXT;

    visuals.widgets.inactive.bg_fill = SURFACE;
    visuals.widgets.inactive.weak_bg_fill = SURFACE;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, INPUT_BORDER);
    visuals.widgets.inactive.fg_stroke.color = TEXT;

    visuals.widgets.hovered.bg_fill = ACCENT_DARK;
    visuals.widgets.hovered.weak_bg_fill = ACCENT_DARK;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, ACCENT);
    visuals.widgets.hovered.fg_stroke.color = Color32::WHITE;

    visuals.widgets.active.bg_fill = ACCENT_PRESSED;
    visuals.widgets.active.weak_bg_fill = ACCENT_PRESSED;
    visuals.widgets.active.fg_stroke.color = Color32::WHITE;

    visuals.selection.bg_fill = Color32::from_rgba_unmultiplied(37, 99, 235, 38);
    visuals.selection.stroke = Stroke::new(1.0, ACCENT);
    visuals
}
