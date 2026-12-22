//! 通用界面控件：按钮、空状态、底部状态条。

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Rect, RichText, Sense, Stroke, StrokeKind, Vec2,
};

use crate::app::theme;

/// 绘制主操作蓝底按钮。
pub fn primary_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    colored_button(ui, label, theme::ACCENT, Color32::WHITE, 32.0)
}

/// 绘制实心着色按钮（如启动/停止代理）。
pub fn colored_button(
    ui: &mut egui::Ui,
    label: &str,
    fill: Color32,
    text: Color32,
    height: f32,
) -> egui::Response {
    let button = egui::Button::new(RichText::new(label).color(text).size(13.0))
        .fill(fill)
        .stroke(Stroke::NONE)
        .corner_radius(CornerRadius::same(8))
        .min_size(Vec2::new(0.0, height));
    ui.add(button)
}

/// 绘制描边次要按钮。
pub fn secondary_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let button = egui::Button::new(RichText::new(label).color(theme::TEXT).size(12.5))
        .fill(theme::SURFACE)
        .stroke(Stroke::new(1.0, theme::INPUT_BORDER))
        .corner_radius(CornerRadius::same(8))
        .min_size(Vec2::new(0.0, 30.0));
    ui.add(button)
}

/// 绘制顶部无边框幽灵按钮。
pub fn ghost_bar_button(
    ui: &mut egui::Ui,
    rect: Rect,
    id: &str,
    label: &str,
    danger: bool,
) -> egui::Response {
    let resp = ui.interact(rect, ui.scope_id().with(id), Sense::click());
    let (bg, fg) = if resp.hovered() {
        if danger {
            (theme::DANGER_BG, theme::DANGER_FG)
        } else {
            (theme::NAV_HOVER, theme::TEXT)
        }
    } else {
        (Color32::TRANSPARENT, theme::MUTED)
    };
    ui.painter().rect_filled(rect, CornerRadius::same(6), bg);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(12.0),
        fg,
    );
    resp
}

/// 绘制设置页里的示例热键胶囊。
pub fn sample_chip(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let button = egui::Button::new(RichText::new(label).color(theme::MUTED).size(11.5))
        .fill(theme::PILL_BG)
        .stroke(Stroke::new(1.0, theme::DIVIDER))
        .corner_radius(CornerRadius::same(6));
    ui.add(button)
}

/// 绘制类别子标签胶囊。
pub fn category_chip(ui: &mut egui::Ui, label: &str, selected: bool) -> egui::Response {
    let painter = ui.painter().clone();
    let text_color = if selected {
        Color32::WHITE
    } else {
        theme::NAV_TEXT
    };
    let galley = painter.layout_no_wrap(label.to_owned(), FontId::proportional(12.0), text_color);
    let size = Vec2::new(galley.size().x + 20.0, 26.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, label));
    let hovered = response.hovered() || response.has_focus();
    let (fill, border, fg) = if selected {
        let fill = if hovered { theme::ACCENT_DARK } else { theme::ACCENT };
        (fill, fill, Color32::WHITE)
    } else if hovered {
        (theme::NAV_HOVER, theme::CARD_HOVER_BORDER, theme::ACCENT_DARK)
    } else {
        (theme::SURFACE, theme::CARD_BORDER, theme::NAV_TEXT)
    };
    painter.rect_filled(rect, CornerRadius::same(13), fill);
    painter.rect_stroke(rect, CornerRadius::same(13), Stroke::new(1.0, border), StrokeKind::Inside);
    let galley = if fg == text_color {
        galley
    } else {
        painter.layout_no_wrap(label.to_owned(), FontId::proportional(12.0), fg)
    };
    painter.galley(rect.center() - galley.size() / 2.0, galley, fg);
    response
}

/// 绘制类别栏里的轻量操作胶囊（如新建分类、重命名）。
pub fn category_action_chip(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let painter = ui.painter().clone();
    let galley = painter.layout_no_wrap(label.to_owned(), FontId::proportional(12.0), theme::ACCENT_DARK);
    let size = Vec2::new(galley.size().x + 18.0, 26.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let hovered = response.hovered() || response.has_focus();
    let (fill, border) = if hovered {
        (theme::NAV_HOVER, theme::CARD_HOVER_BORDER)
    } else {
        (theme::PILL_BG, theme::DIVIDER)
    };
    painter.rect_filled(rect, CornerRadius::same(13), fill);
    painter.rect_stroke(rect, CornerRadius::same(13), Stroke::new(1.0, border), StrokeKind::Inside);
    painter.galley(rect.center() - galley.size() / 2.0, galley, theme::ACCENT_DARK);
    response
}

/// 绘制与类别胶囊等高的极简图标确认/取消按钮。
pub fn inline_icon_button(ui: &mut egui::Ui, label: &str, primary: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let hovered = response.hovered() || response.has_focus();
    let (fill, border, fg) = if primary {
        let fill = if hovered { theme::ACCENT_DARK } else { theme::ACCENT };
        (fill, fill, Color32::WHITE)
    } else if hovered {
        (theme::NAV_HOVER, theme::CARD_HOVER_BORDER, theme::TEXT)
    } else {
        (theme::SURFACE, theme::CARD_BORDER, theme::MUTED)
    };
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(13), fill);
    painter.rect_stroke(rect, CornerRadius::same(13), Stroke::new(1.0, border), StrokeKind::Inside);
    painter.text(rect.center(), Align2::CENTER_CENTER, label, FontId::proportional(12.5), fg);
    response
}

/// 绘制空状态说明卡片。
pub fn empty_state(ui: &mut egui::Ui, message: &str) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 96.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(10), theme::SURFACE);
    painter.rect_stroke(
        rect,
        CornerRadius::same(10),
        Stroke::new(1.0, theme::CARD_BORDER),
        StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        message,
        FontId::proportional(13.0),
        theme::MUTED,
    );
}

/// 绘制网格或工具页底部的状态提示条。
pub fn footer_bar(ui: &mut egui::Ui, left: &str, right: &str, ok: bool) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 26.0), Sense::hover());
    let painter = ui.painter();
    painter.line_segment(
        [rect.left_top(), rect.right_top()],
        Stroke::new(1.0, theme::DIVIDER),
    );
    let dot_center = rect.left_center() + Vec2::new(4.0, 3.0);
    let dot_color = if ok { theme::OK_DOT } else { theme::DANGER_FG };
    painter.circle_filled(dot_center, 3.5, dot_color);
    // 给右侧快捷提示保留空间，长路径错误可悬停查看全文。
    let font = FontId::proportional(11.5);
    let hint = painter.layout_no_wrap(right.to_owned(), font.clone(), theme::MUTED);
    let right_pos = rect.right_center() + Vec2::new(0.0, 3.0);
    let right_rect = Align2::RIGHT_CENTER.anchor_size(right_pos, hint.size());
    painter.galley(right_rect.min, hint, theme::MUTED);
    let start = dot_center + Vec2::new(10.0, 0.0);
    let mut job = egui::text::LayoutJob::simple_singleline(left.to_owned(), font, theme::MUTED);
    job.wrap = egui::text::TextWrapping::truncate_at_width((right_rect.left() - start.x - 12.0).max(0.0));
    let message = painter.layout_job(job);
    if message.elided {
        ui.interact(rect, ui.scope_id().with("full_status"), Sense::hover()).on_hover_text(left);
    }
    painter.galley(Align2::LEFT_CENTER.anchor_size(start, message.size()).min, message, theme::MUTED);
}

/// 绘制小圆点状态标识。
pub fn status_dot(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 3.8, color);
}
