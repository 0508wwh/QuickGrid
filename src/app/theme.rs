//! 动态主题系统：支持跟随 Windows 浅色/深色模式以及多套可切换配色方案。

use eframe::egui::{self, Color32, CornerRadius, Id, Stroke};

use crate::core::config::{ColorScheme, ThemeMode};

/// 存储在 egui Context 临时数据中的当前色板键。
const PALETTE_DATA_KEY: &str = "quickgrid_active_palette";

/// 当前已解析的主题快照。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedTheme {
    /// 配置中的外观模式。
    pub mode: ThemeMode,
    /// 配置中的配色方案。
    pub scheme: ColorScheme,
    /// 最终生效是否为深色外观。
    pub is_dark: bool,
    /// 对应当前外观与配色的完整语义色板。
    pub palette: Palette,
}

impl ResolvedTheme {
    /// 生成设置页徽章文案（如「浅色 · 晴空蓝」或「深色 · 森氧绿」）。
    pub fn badge_label(self) -> String {
        let tone = if self.is_dark { "深色" } else { "浅色" };
        format!("{tone} · {}", self.scheme.label())
    }
}

/// 界面全量语义色板，所有页面与控件统一从此读取颜色。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    /// 主内容区画布背景。
    pub bg: Color32,
    /// 顶部栏与卡片表面背景。
    pub surface: Color32,
    /// 输入框背景。
    pub input_bg: Color32,
    /// 卡片悬停背景。
    pub card_hover: Color32,
    /// 通用分隔线。
    pub divider: Color32,
    /// 卡片默认描边。
    pub card_border: Color32,
    /// 卡片悬停描边。
    pub card_hover_border: Color32,
    /// 输入框描边。
    pub input_border: Color32,
    /// 主文字颜色。
    pub text: Color32,
    /// 次要说明文字颜色。
    pub muted: Color32,
    /// 导航默认文字颜色。
    pub nav_text: Color32,
    /// 顶部分类和窗口按钮悬停背景。
    pub nav_hover: Color32,
    /// 主题主色。
    pub accent: Color32,
    /// 主题主色悬停/激活文字与强调色。
    pub accent_dark: Color32,
    /// 主题主色按下。
    pub accent_pressed: Color32,
    /// 主题主色实心按钮上的前景文字色。
    pub accent_fg: Color32,
    /// 选区高亮底色。
    pub selection_bg: Color32,
    /// 品牌四格右上角亮格颜色。
    pub brand_highlight: Color32,
    /// 提示与状态块浅底。
    pub hint_bg: Color32,
    /// 次要胶囊底色。
    pub pill_bg: Color32,
    /// 危险操作悬停背景。
    pub danger_bg: Color32,
    /// 危险操作文字/实心背景。
    pub danger_fg: Color32,
    /// 正常运行状态点颜色。
    pub ok_dot: Color32,
    /// 代理运行绿色按钮。
    pub ok_strong: Color32,
    /// 程序徽章背景与前景。
    pub app_bg: Color32,
    pub app_fg: Color32,
    /// 文件夹徽章背景与前景。
    pub dir_bg: Color32,
    pub dir_fg: Color32,
    /// 文件徽章背景与前景。
    pub file_bg: Color32,
    pub file_fg: Color32,
    /// 日志区控制台背景与文字。
    pub log_bg: Color32,
    pub log_text: Color32,
    pub log_muted: Color32,
}

/// 各配色方案的主题主色组。
#[derive(Debug, Clone, Copy)]
struct AccentTokens {
    accent: Color32,
    accent_dark: Color32,
    accent_pressed: Color32,
    accent_fg: Color32,
    hover_tint: Color32,
    hover_border: Color32,
    selection_bg: Color32,
    brand_highlight: Color32,
}

impl Palette {
    /// 按深浅外观与配色方案构建完整语义色板。
    pub fn resolve(is_dark: bool, scheme: ColorScheme) -> Self {
        let tokens = accent_tokens(is_dark, scheme);
        if is_dark {
            Self {
                bg: Color32::from_rgb(15, 20, 29),
                surface: Color32::from_rgb(24, 31, 44),
                input_bg: Color32::from_rgb(18, 24, 35),
                card_hover: tokens.hover_tint,
                divider: Color32::from_rgb(44, 54, 72),
                card_border: Color32::from_rgb(47, 58, 77),
                card_hover_border: tokens.hover_border,
                input_border: Color32::from_rgb(63, 76, 99),
                text: Color32::from_rgb(236, 242, 250),
                muted: Color32::from_rgb(148, 163, 184),
                nav_text: Color32::from_rgb(179, 192, 210),
                nav_hover: tokens.hover_tint,
                accent: tokens.accent,
                accent_dark: tokens.accent_dark,
                accent_pressed: tokens.accent_pressed,
                accent_fg: tokens.accent_fg,
                selection_bg: tokens.selection_bg,
                brand_highlight: tokens.brand_highlight,
                hint_bg: Color32::from_rgb(30, 39, 55),
                pill_bg: Color32::from_rgb(34, 44, 62),
                danger_bg: Color32::from_rgb(69, 24, 30),
                danger_fg: Color32::from_rgb(248, 113, 113),
                ok_dot: Color32::from_rgb(52, 211, 153),
                ok_strong: Color32::from_rgb(22, 163, 74),
                app_bg: Color32::from_rgb(30, 52, 84),
                app_fg: Color32::from_rgb(147, 197, 253),
                dir_bg: Color32::from_rgb(66, 48, 20),
                dir_fg: Color32::from_rgb(252, 211, 77),
                file_bg: Color32::from_rgb(19, 58, 46),
                file_fg: Color32::from_rgb(110, 231, 183),
                log_bg: Color32::from_rgb(10, 14, 22),
                log_text: Color32::from_rgb(226, 232, 240),
                log_muted: Color32::from_rgb(148, 163, 184),
            }
        } else {
            let bg = match scheme {
                ColorScheme::SkyBlue => Color32::from_rgb(243, 247, 253),
                ColorScheme::Emerald => Color32::from_rgb(242, 249, 246),
                ColorScheme::Amber => Color32::from_rgb(252, 248, 242),
                ColorScheme::Violet => Color32::from_rgb(247, 245, 253),
                ColorScheme::Graphite => Color32::from_rgb(245, 246, 248),
            };
            Self {
                bg,
                surface: Color32::WHITE,
                input_bg: Color32::WHITE,
                card_hover: tokens.hover_tint,
                divider: Color32::from_rgb(226, 231, 239),
                card_border: Color32::from_rgb(225, 230, 238),
                card_hover_border: tokens.hover_border,
                input_border: Color32::from_rgb(207, 216, 229),
                text: Color32::from_rgb(24, 39, 63),
                muted: Color32::from_rgb(94, 108, 129),
                nav_text: Color32::from_rgb(71, 85, 105),
                nav_hover: tokens.hover_tint,
                accent: tokens.accent,
                accent_dark: tokens.accent_dark,
                accent_pressed: tokens.accent_pressed,
                accent_fg: tokens.accent_fg,
                selection_bg: tokens.selection_bg,
                brand_highlight: tokens.brand_highlight,
                hint_bg: Color32::from_rgb(248, 250, 252),
                pill_bg: Color32::from_rgb(238, 242, 247),
                danger_bg: Color32::from_rgb(254, 242, 242),
                danger_fg: Color32::from_rgb(220, 38, 38),
                ok_dot: Color32::from_rgb(16, 185, 129),
                ok_strong: Color32::from_rgb(22, 163, 74),
                app_bg: Color32::from_rgb(239, 246, 255),
                app_fg: Color32::from_rgb(37, 99, 235),
                dir_bg: Color32::from_rgb(255, 251, 235),
                dir_fg: Color32::from_rgb(217, 119, 6),
                file_bg: Color32::from_rgb(236, 253, 245),
                file_fg: Color32::from_rgb(5, 150, 105),
                log_bg: Color32::from_rgb(15, 23, 42),
                log_text: Color32::from_rgb(226, 232, 240),
                log_muted: Color32::from_rgb(148, 163, 184),
            }
        }
    }

    /// 构建与当前色板一致的 egui 全局控件样式。
    pub fn to_visuals(self, is_dark: bool) -> egui::Visuals {
        let mut visuals = if is_dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        visuals.panel_fill = self.bg;
        visuals.window_fill = self.surface;
        visuals.extreme_bg_color = self.input_bg;
        visuals.faint_bg_color = self.hint_bg;
        visuals.override_text_color = Some(self.text);
        visuals.window_stroke = Stroke::new(1.0, self.card_border);
        visuals.window_corner_radius = CornerRadius::same(10);
        visuals.menu_corner_radius = CornerRadius::same(8);

        visuals.widgets.noninteractive.bg_fill = self.surface;
        visuals.widgets.noninteractive.weak_bg_fill = self.surface;
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, self.divider);
        visuals.widgets.noninteractive.fg_stroke.color = self.text;

        visuals.widgets.inactive.bg_fill = self.pill_bg;
        visuals.widgets.inactive.weak_bg_fill = self.surface;
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, self.input_border);
        visuals.widgets.inactive.fg_stroke.color = self.text;

        visuals.widgets.hovered.bg_fill = self.nav_hover;
        visuals.widgets.hovered.weak_bg_fill = self.nav_hover;
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, self.accent);
        visuals.widgets.hovered.fg_stroke.color = self.text;

        visuals.widgets.active.bg_fill = self.accent;
        visuals.widgets.active.weak_bg_fill = self.accent;
        visuals.widgets.active.bg_stroke = Stroke::new(1.0, self.accent_dark);
        visuals.widgets.active.fg_stroke.color = self.accent_fg;

        visuals.widgets.open.bg_fill = self.nav_hover;
        visuals.widgets.open.weak_bg_fill = self.nav_hover;
        visuals.widgets.open.bg_stroke = Stroke::new(1.0, self.accent);
        visuals.widgets.open.fg_stroke.color = self.text;

        visuals.selection.bg_fill = self.selection_bg;
        visuals.selection.stroke = Stroke::new(1.0, self.accent);
        visuals
    }
}

/// 返回设置页配色色点展示用的代表主色。
pub fn scheme_swatch(scheme: ColorScheme, is_dark: bool) -> Color32 {
    accent_tokens(is_dark, scheme).accent
}

/// 计算当前应生效的主题快照（不修改 egui Context）。
pub fn resolve(ctx: &egui::Context, mode: ThemeMode, scheme: ColorScheme) -> ResolvedTheme {
    let is_dark = match mode {
        ThemeMode::Light => false,
        ThemeMode::Dark => true,
        ThemeMode::System => detect_system_dark(ctx),
    };
    ResolvedTheme {
        mode,
        scheme,
        is_dark,
        palette: Palette::resolve(is_dark, scheme),
    }
}

/// 将已解析主题应用到 egui Context，并同时覆盖 Light/Dark 槽位防止意外回退。
pub fn apply(ctx: &egui::Context, resolved: ResolvedTheme) {
    let visuals = resolved.palette.to_visuals(resolved.is_dark);
    let egui_theme = if resolved.is_dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };
    ctx.data_mut(|d| d.insert_temp(Id::unique(PALETTE_DATA_KEY), resolved.palette));
    ctx.set_theme(egui_theme);
    ctx.set_visuals_of(egui::Theme::Light, visuals.clone());
    ctx.set_visuals_of(egui::Theme::Dark, visuals);
}

/// 从当前 Ui 关联的 Context 读取生效色板。
pub fn of(ui: &egui::Ui) -> Palette {
    of_ctx(ui.ctx())
}

/// 从 egui Context 读取生效色板。
pub fn of_ctx(ctx: &egui::Context) -> Palette {
    ctx.data(|d| d.get_temp::<Palette>(Id::unique(PALETTE_DATA_KEY)))
        .unwrap_or_else(|| Palette::resolve(false, ColorScheme::SkyBlue))
}

/// 检测操作系统当前是否为深色模式（Windows 优先读注册表，失败时回退 egui 探测）。
pub fn detect_system_dark(ctx: &egui::Context) -> bool {
    #[cfg(target_os = "windows")]
    if let Some(is_dark) = windows_apps_use_dark_theme() {
        return is_dark;
    }
    ctx.system_theme() == Some(egui::Theme::Dark)
}

/// 读取 Windows 注册表 `AppsUseLightTheme`（0 为深色，非 0 为浅色）。
#[cfg(target_os = "windows")]
fn windows_apps_use_dark_theme() -> Option<bool> {
    use windows::core::w;
    use windows::Win32::System::Registry::{
        RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD,
    };

    let mut value: u32 = 1;
    let mut size = std::mem::size_of::<u32>() as u32;
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut size),
        )
    };
    if status.is_ok() {
        Some(value == 0)
    } else {
        None
    }
}

/// 按深浅外观与配色方案返回对应主色组。
fn accent_tokens(is_dark: bool, scheme: ColorScheme) -> AccentTokens {
    match (is_dark, scheme) {
        (false, ColorScheme::SkyBlue) => AccentTokens {
            accent: Color32::from_rgb(37, 99, 235),
            accent_dark: Color32::from_rgb(29, 78, 216),
            accent_pressed: Color32::from_rgb(30, 64, 175),
            accent_fg: Color32::WHITE,
            hover_tint: Color32::from_rgb(225, 235, 255),
            hover_border: Color32::from_rgb(37, 99, 235),
            selection_bg: Color32::from_rgba_unmultiplied(37, 99, 235, 42),
            brand_highlight: Color32::from_rgb(86, 200, 250),
        },
        (true, ColorScheme::SkyBlue) => AccentTokens {
            accent: Color32::from_rgb(59, 130, 246),
            accent_dark: Color32::from_rgb(96, 165, 250),
            accent_pressed: Color32::from_rgb(37, 99, 235),
            accent_fg: Color32::WHITE,
            hover_tint: Color32::from_rgb(30, 44, 68),
            hover_border: Color32::from_rgb(96, 165, 250),
            selection_bg: Color32::from_rgba_unmultiplied(59, 130, 246, 68),
            brand_highlight: Color32::from_rgb(125, 211, 252),
        },
        (false, ColorScheme::Emerald) => AccentTokens {
            accent: Color32::from_rgb(5, 150, 105),
            accent_dark: Color32::from_rgb(4, 120, 87),
            accent_pressed: Color32::from_rgb(6, 95, 70),
            accent_fg: Color32::WHITE,
            hover_tint: Color32::from_rgb(220, 247, 236),
            hover_border: Color32::from_rgb(5, 150, 105),
            selection_bg: Color32::from_rgba_unmultiplied(5, 150, 105, 42),
            brand_highlight: Color32::from_rgb(110, 231, 183),
        },
        (true, ColorScheme::Emerald) => AccentTokens {
            accent: Color32::from_rgb(16, 185, 129),
            accent_dark: Color32::from_rgb(52, 211, 153),
            accent_pressed: Color32::from_rgb(5, 150, 105),
            accent_fg: Color32::from_rgb(8, 26, 20),
            hover_tint: Color32::from_rgb(22, 49, 44),
            hover_border: Color32::from_rgb(52, 211, 153),
            selection_bg: Color32::from_rgba_unmultiplied(16, 185, 129, 64),
            brand_highlight: Color32::from_rgb(110, 231, 183),
        },
        (false, ColorScheme::Amber) => AccentTokens {
            accent: Color32::from_rgb(217, 119, 6),
            accent_dark: Color32::from_rgb(180, 83, 9),
            accent_pressed: Color32::from_rgb(146, 64, 14),
            accent_fg: Color32::WHITE,
            hover_tint: Color32::from_rgb(254, 240, 215),
            hover_border: Color32::from_rgb(217, 119, 6),
            selection_bg: Color32::from_rgba_unmultiplied(217, 119, 6, 42),
            brand_highlight: Color32::from_rgb(253, 224, 71),
        },
        (true, ColorScheme::Amber) => AccentTokens {
            accent: Color32::from_rgb(245, 158, 11),
            accent_dark: Color32::from_rgb(251, 191, 36),
            accent_pressed: Color32::from_rgb(217, 119, 6),
            accent_fg: Color32::from_rgb(31, 20, 5),
            hover_tint: Color32::from_rgb(56, 42, 24),
            hover_border: Color32::from_rgb(251, 191, 36),
            selection_bg: Color32::from_rgba_unmultiplied(245, 158, 11, 64),
            brand_highlight: Color32::from_rgb(253, 224, 71),
        },
        (false, ColorScheme::Violet) => AccentTokens {
            accent: Color32::from_rgb(124, 58, 237),
            accent_dark: Color32::from_rgb(109, 40, 217),
            accent_pressed: Color32::from_rgb(91, 33, 182),
            accent_fg: Color32::WHITE,
            hover_tint: Color32::from_rgb(237, 231, 254),
            hover_border: Color32::from_rgb(124, 58, 237),
            selection_bg: Color32::from_rgba_unmultiplied(124, 58, 237, 42),
            brand_highlight: Color32::from_rgb(196, 181, 253),
        },
        (true, ColorScheme::Violet) => AccentTokens {
            accent: Color32::from_rgb(139, 92, 246),
            accent_dark: Color32::from_rgb(167, 139, 250),
            accent_pressed: Color32::from_rgb(124, 58, 237),
            accent_fg: Color32::WHITE,
            hover_tint: Color32::from_rgb(41, 33, 66),
            hover_border: Color32::from_rgb(167, 139, 250),
            selection_bg: Color32::from_rgba_unmultiplied(139, 92, 246, 68),
            brand_highlight: Color32::from_rgb(196, 181, 253),
        },
        (false, ColorScheme::Graphite) => AccentTokens {
            accent: Color32::from_rgb(51, 65, 85),
            accent_dark: Color32::from_rgb(30, 41, 59),
            accent_pressed: Color32::from_rgb(15, 23, 42),
            accent_fg: Color32::WHITE,
            hover_tint: Color32::from_rgb(226, 232, 240),
            hover_border: Color32::from_rgb(71, 85, 105),
            selection_bg: Color32::from_rgba_unmultiplied(51, 65, 85, 42),
            brand_highlight: Color32::from_rgb(148, 163, 184),
        },
        (true, ColorScheme::Graphite) => AccentTokens {
            accent: Color32::from_rgb(148, 163, 184),
            accent_dark: Color32::from_rgb(203, 213, 225),
            accent_pressed: Color32::from_rgb(100, 116, 139),
            accent_fg: Color32::from_rgb(15, 23, 42),
            hover_tint: Color32::from_rgb(42, 50, 64),
            hover_border: Color32::from_rgb(148, 163, 184),
            selection_bg: Color32::from_rgba_unmultiplied(148, 163, 184, 60),
            brand_highlight: Color32::from_rgb(226, 232, 240),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn light_and_dark_palettes_have_distinct_backgrounds_and_text() {
        for scheme in ColorScheme::ALL {
            let light = Palette::resolve(false, scheme);
            let dark = Palette::resolve(true, scheme);
            assert_ne!(light.bg, dark.bg);
            assert_ne!(light.surface, dark.surface);
            assert_ne!(light.text, dark.text);
            assert_ne!(light.bg, light.text);
            assert_ne!(dark.bg, dark.text);
        }
    }

    #[test]
    fn visuals_follow_dark_flag_and_override_text() {
        let dark = Palette::resolve(true, ColorScheme::SkyBlue);
        let visuals = dark.to_visuals(true);
        assert!(visuals.dark_mode);
        assert_eq!(visuals.override_text_color, Some(dark.text));
        assert_eq!(visuals.panel_fill, dark.bg);

        let light = Palette::resolve(false, ColorScheme::Emerald);
        let visuals = light.to_visuals(false);
        assert!(!visuals.dark_mode);
        assert_eq!(visuals.override_text_color, Some(light.text));
        assert_eq!(visuals.panel_fill, light.bg);
    }
}
