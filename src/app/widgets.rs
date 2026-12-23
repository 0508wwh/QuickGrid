//! 通用界面控件：按钮、分类胶囊、配色色点、空状态、底部状态条。

use eframe::egui::{
    self, Align2, Color32, CornerRadius, FontId, Rect, RichText, Sense, Stroke, StrokeKind, Vec2,
};

use crate::app::theme;

/// 绘制主操作着色按钮。
pub fn primary_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let p = theme::of(ui);
    colored_button(ui, label, p.accent, p.accent_fg, 32.0)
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
    let p = theme::of(ui);
    let button = egui::Button::new(RichText::new(label).color(p.text).size(12.5))
        .fill(p.surface)
        .stroke(Stroke::new(1.0, p.input_border))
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
    let p = theme::of(ui);
    let resp = ui.interact(rect, ui.scope_id().with(id), Sense::click());
    let (bg, fg) = if resp.hovered() {
        if danger {
            (p.danger_bg, p.danger_fg)
        } else {
            (p.nav_hover, p.text)
        }
    } else {
        (Color32::TRANSPARENT, p.muted)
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

/// 绘制设置页里的示例热键或预设时长胶囊。
pub fn sample_chip(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let p = theme::of(ui);
    let button = egui::Button::new(RichText::new(label).color(p.muted).size(11.5))
        .fill(p.pill_bg)
        .stroke(Stroke::new(1.0, p.divider))
        .corner_radius(CornerRadius::same(6));
    ui.add(button)
}

/// 绘制类别子标签或选项胶囊。
pub fn category_chip(ui: &mut egui::Ui, label: &str, selected: bool) -> egui::Response {
    let p = theme::of(ui);
    let painter = ui.painter().clone();
    let text_color = if selected { p.accent_fg } else { p.nav_text };
    let galley = painter.layout_no_wrap(label.to_owned(), FontId::proportional(12.0), text_color);
    let size = Vec2::new(galley.size().x + 20.0, 26.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, label));
    let hovered = response.hovered() || response.has_focus();
    let (fill, border, fg) = if selected {
        let fill = if hovered { p.accent_pressed } else { p.accent };
        (fill, fill, p.accent_fg)
    } else if hovered {
        (p.nav_hover, p.card_hover_border, p.accent_dark)
    } else {
        (p.surface, p.card_border, p.nav_text)
    };
    painter.rect_filled(rect, CornerRadius::same(13), fill);
    painter.rect_stroke(
        rect,
        CornerRadius::same(13),
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );
    let galley = if fg == text_color {
        galley
    } else {
        painter.layout_no_wrap(label.to_owned(), FontId::proportional(12.0), fg)
    };
    painter.galley(rect.center() - galley.size() / 2.0, galley, fg);
    response
}

/// 绘制带主题色圆点的配色方案选择胶囊。
pub fn color_scheme_chip(
    ui: &mut egui::Ui,
    label: &str,
    swatch: Color32,
    selected: bool,
) -> egui::Response {
    let p = theme::of(ui);
    let painter = ui.painter().clone();
    let fg = if selected { p.text } else { p.nav_text };
    let galley = painter.layout_no_wrap(label.to_owned(), FontId::proportional(12.0), fg);
    let size = Vec2::new(galley.size().x + 34.0, 28.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, label));
    let hovered = response.hovered() || response.has_focus();
    let (fill, border, border_width) = if selected {
        (p.nav_hover, swatch, 1.5)
    } else if hovered {
        (p.nav_hover, p.card_hover_border, 1.0)
    } else {
        (p.surface, p.card_border, 1.0)
    };
    painter.rect_filled(rect, CornerRadius::same(14), fill);
    painter.rect_stroke(
        rect,
        CornerRadius::same(14),
        Stroke::new(border_width, border),
        StrokeKind::Inside,
    );
    let dot_center = rect.left_center() + Vec2::new(13.0, 0.0);
    painter.circle_filled(dot_center, 5.0, swatch);
    if selected {
        painter.circle_stroke(dot_center, 5.0, Stroke::new(1.0, p.surface));
    }
    let text_pos = egui::pos2(dot_center.x + 10.0, rect.center().y - galley.size().y / 2.0);
    painter.galley(text_pos, galley, fg);
    response
}

/// 绘制类别栏里的轻量操作胶囊（如新建分类）。
pub fn category_action_chip(ui: &mut egui::Ui, label: &str) -> egui::Response {
    let p = theme::of(ui);
    let painter = ui.painter().clone();
    let galley = painter.layout_no_wrap(label.to_owned(), FontId::proportional(12.0), p.accent_dark);
    let size = Vec2::new(galley.size().x + 18.0, 26.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let hovered = response.hovered() || response.has_focus();
    let (fill, border) = if hovered {
        (p.nav_hover, p.card_hover_border)
    } else {
        (p.pill_bg, p.divider)
    };
    painter.rect_filled(rect, CornerRadius::same(13), fill);
    painter.rect_stroke(
        rect,
        CornerRadius::same(13),
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );
    painter.galley(rect.center() - galley.size() / 2.0, galley, p.accent_dark);
    response
}

/// 绘制与类别胶囊等高的极简图标确认/取消按钮。
pub fn inline_icon_button(ui: &mut egui::Ui, label: &str, primary: bool) -> egui::Response {
    let p = theme::of(ui);
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(26.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    let hovered = response.hovered() || response.has_focus();
    let (fill, border, fg) = if primary {
        let fill = if hovered { p.accent_pressed } else { p.accent };
        (fill, fill, p.accent_fg)
    } else if hovered {
        (p.nav_hover, p.card_hover_border, p.text)
    } else {
        (p.surface, p.card_border, p.muted)
    };
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(13), fill);
    painter.rect_stroke(
        rect,
        CornerRadius::same(13),
        Stroke::new(1.0, border),
        StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(12.5),
        fg,
    );
    response
}

/// 绘制空状态说明卡片。
pub fn empty_state(ui: &mut egui::Ui, message: &str) {
    let p = theme::of(ui);
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 96.0), Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, CornerRadius::same(10), p.surface);
    painter.rect_stroke(
        rect,
        CornerRadius::same(10),
        Stroke::new(1.0, p.card_border),
        StrokeKind::Inside,
    );
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        message,
        FontId::proportional(13.0),
        p.muted,
    );
}

/// 绘制网格或工具页底部的状态提示条。
pub fn footer_bar(ui: &mut egui::Ui, left: &str, right: &str, ok: bool) {
    let p = theme::of(ui);
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 26.0), Sense::hover());
    let painter = ui.painter();
    painter.line_segment(
        [rect.left_top(), rect.right_top()],
        Stroke::new(1.0, p.divider),
    );
    let dot_center = rect.left_center() + Vec2::new(4.0, 3.0);
    let dot_color = if ok { p.ok_dot } else { p.danger_fg };
    painter.circle_filled(dot_center, 3.5, dot_color);
    // 给右侧快捷提示保留空间，长路径错误可悬停查看全文。
    let font = FontId::proportional(11.5);
    let hint = painter.layout_no_wrap(right.to_owned(), font.clone(), p.muted);
    let right_pos = rect.right_center() + Vec2::new(0.0, 3.0);
    let right_rect = Align2::RIGHT_CENTER.anchor_size(right_pos, hint.size());
    painter.galley(right_rect.min, hint, p.muted);
    let start = dot_center + Vec2::new(10.0, 0.0);
    let mut job = egui::text::LayoutJob::simple_singleline(left.to_owned(), font, p.muted);
    job.wrap = egui::text::TextWrapping::truncate_at_width((right_rect.left() - start.x - 12.0).max(0.0));
    let message = painter.layout_job(job);
    if message.elided {
        ui.interact(rect, ui.scope_id().with("full_status"), Sense::hover())
            .on_hover_text(left);
    }
    painter.galley(
        Align2::LEFT_CENTER.anchor_size(start, message.size()).min,
        message,
        p.muted,
    );
}

/// 绘制小圆点状态标识。
pub fn status_dot(ui: &mut egui::Ui, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 3.8, color);
}
