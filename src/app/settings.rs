//! 设置页面：外观主题、呼出方式、开机自启动（含路径漂移检测）与数据配置。

use eframe::egui::{
    self, Align, Color32, CornerRadius, Frame, Key, Margin, RichText, ScrollArea, Sense, Stroke,
    Vec2,
};

use crate::app::theme;
use crate::app::widgets::{
    category_chip, color_scheme_chip, footer_bar, primary_button, sample_chip, secondary_button,
    status_dot,
};
use crate::core::autostart::AutostartState;
use crate::core::config::{self, ColorScheme, ShortcutKind, ThemeMode, TriggerMode};
use crate::core::launch;

use super::LauncherApp;

impl LauncherApp {
    /// 绘制规范分组布局的设置页面。
    pub(super) fn show_settings(&mut self, ui: &mut egui::Ui) {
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
        let mut repair_autostart = false;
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
                    let badge_color = if self.status_ok { p.ok_dot } else { p.danger_fg };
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
                    let autostart_enabled = self.autostart_state.is_enabled();
                    settings_card(ui, "窗口与托盘", None, |ui| {
                        settings_row(ui, "开机自启动", 26.0, |ui| {
                            ui.vertical(|ui| {
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                                    if category_chip(ui, "开启", autostart_enabled).clicked() {
                                        next_autostart = Some(true);
                                    }
                                    if category_chip(ui, "关闭", !autostart_enabled).clicked() {
                                        next_autostart = Some(false);
                                    }
                                    if matches!(self.autostart_state, AutostartState::StalePath(_))
                                        && secondary_button(ui, "更新为当前路径").clicked()
                                    {
                                        repair_autostart = true;
                                    }
                                });
                                ui.add_space(4.0);
                                match &self.autostart_state {
                                    AutostartState::StalePath(old) => {
                                        ui.label(
                                            RichText::new(format!(
                                                "检测到自启动仍指向旧路径（{old}），建议点击“更新为当前路径”。"
                                            ))
                                            .size(11.5)
                                            .color(p.danger_fg),
                                        );
                                    }
                                    _ => {
                                        ui.label(
                                            RichText::new(
                                                "登录 Windows 后自动在后台启动并驻留托盘，不主动弹出窗口。",
                                            )
                                            .size(11.5)
                                            .color(p.muted),
                                        );
                                    }
                                }
                            });
                        });
                        settings_divider(ui);
                        settings_text_row(ui, "弹出位置", "自动在当前光标所在显示器居中弹出，并记忆窗口大小");
                        settings_divider(ui);
                        settings_text_row(ui, "快捷操作", "支持拖拽文件到窗口添加、方向键选卡、Ctrl+1~6 切页、Esc 隐藏");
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
        } else if repair_autostart {
            self.apply_autostart(true, true);
        } else if let Some(enabled) = next_autostart {
            self.apply_autostart(enabled, false);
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
