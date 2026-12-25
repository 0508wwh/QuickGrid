//! 顶部标题拖动条与分类导航栏组件。

use eframe::egui::{self, Align2, Color32, CornerRadius, FontId, Rect, Sense, Stroke, StrokeKind, Vec2};

use crate::app::theme;
use crate::app::widgets::ghost_bar_button;

/// 顶部分类图标种类。
pub enum NavGlyph {
    /// 程序。
    App,
    /// 文件夹。
    Folder,
    /// 文件。
    File,
    /// 最近。
    Recent,
    /// 代理。
    Proxy,
    /// 设置。
    Settings,
}

/// 绘制顶部拖动条。按住空白处移动窗口，返回 `(点击隐藏, 点击退出)`。
pub fn drag_bar(ui: &mut egui::Ui) -> (bool, bool) {
    let p = theme::of(ui);
    let bar_rect = ui.max_rect();
    let painter = ui.painter();

    painter.line_segment(
        [bar_rect.left_bottom(), bar_rect.right_bottom()],
        Stroke::new(1.0, p.divider),
    );

    let logo_rect = Rect::from_center_size(
        bar_rect.left_center() + Vec2::new(10.0, 0.0),
        Vec2::splat(20.0),
    );
    paint_brand_mark(painter, logo_rect, p);
    painter.text(
        logo_rect.right_center() + Vec2::new(8.0, 0.0),
        Align2::LEFT_CENTER,
        "QuickGrid",
        FontId::proportional(13.0),
        p.text,
    );

    let quit_rect = Rect::from_center_size(
        bar_rect.right_center() + Vec2::new(-24.0, 0.0),
        Vec2::new(48.0, 26.0),
    );
    let hide_rect = Rect::from_center_size(
        quit_rect.left_center() + Vec2::new(-28.0, 0.0),
        Vec2::new(48.0, 26.0),
    );
    let drag_rect = Rect::from_min_max(
        bar_rect.min,
        egui::pos2(hide_rect.left() - 6.0, bar_rect.max.y),
    );

    let drag_resp = ui.interact(drag_rect, ui.scope_id().with("drag_area"), Sense::drag());
    if drag_resp.drag_started() {
        ui.ctx().send_viewport_cmd(egui::ViewportCommand::StartDrag);
    }

    let hide_resp = ghost_bar_button(ui, hide_rect, "hide_btn", "隐藏", false);
    let quit_resp = ghost_bar_button(ui, quit_rect, "quit_btn", "退出", true);
    (hide_resp.clicked(), quit_resp.clicked())
}

/// 顶部分类页签。选中项带下划线，代理运行时额外显示状态点。
pub fn nav_item(
    ui: &mut egui::Ui,
    label: &str,
    glyph: NavGlyph,
    selected: bool,
    running: bool,
) -> egui::Response {
    let p = theme::of(ui);
    let color = if selected { p.accent_dark } else { p.nav_text };
    let painter = ui.painter().clone();
    let text = painter.layout_no_wrap(label.to_owned(), FontId::proportional(14.0), color);
    let width = text.size().x + 50.0 + if running { 13.0 } else { 0.0 };
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, 42.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, selected, label));
    if response.hovered() || response.has_focus() {
        painter.rect_filled(rect.shrink2(Vec2::new(1.0, 3.0)), 7, p.nav_hover);
    }
    if selected {
        let bar = Rect::from_center_size(
            rect.center_bottom() - Vec2::new(0.0, 1.5),
            Vec2::new(width - 16.0, 3.0),
        );
        painter.rect_filled(bar, 2, p.accent);
    }
    paint_nav_glyph(&painter, rect.left_center() + Vec2::new(20.0, 0.0), glyph, color);
    painter.galley(rect.left_center() + Vec2::new(35.0, -text.size().y / 2.0), text, color);
    if running {
        painter.circle_filled(rect.right_center() - Vec2::new(14.0, 0.0), 3.5, p.ok_dot);
        response.on_hover_text("Gemini 代理运行中")
    } else {
        response
    }
}

/// 绘制左上角品牌标记：圆角四格（随当前主题主色变化）。
fn paint_brand_mark(painter: &egui::Painter, rect: Rect, p: theme::Palette) {
    painter.rect_filled(rect, CornerRadius::same(5), p.accent);
    painter.rect_stroke(
        rect,
        CornerRadius::same(5),
        Stroke::new(1.0, Color32::from_white_alpha(56)),
        StrokeKind::Inside,
    );
    let cell = 4.6;
    let gap = 1.4;
    let origin = rect.center() - Vec2::splat(cell + gap / 2.0);
    let cells = [
        (0, 0, Color32::WHITE),
        (1, 0, p.brand_highlight),
        (0, 1, Color32::from_white_alpha(115)),
        (1, 1, Color32::WHITE),
    ];
    for (col, row, color) in cells {
        let min = origin + Vec2::new(col as f32 * (cell + gap), row as f32 * (cell + gap));
        painter.rect_filled(
            Rect::from_min_size(min, Vec2::splat(cell)),
            CornerRadius::same(1),
            color,
        );
    }
}

/// 在导航项左侧画一个 12 像素的线框图标。
fn paint_nav_glyph(painter: &egui::Painter, center: egui::Pos2, glyph: NavGlyph, color: Color32) {
    let stroke = Stroke::new(1.4, color);
    let r = Rect::from_center_size(center, Vec2::splat(12.0));
    match glyph {
        NavGlyph::App => {
            painter.rect_stroke(r, CornerRadius::same(2), stroke, StrokeKind::Inside);
            painter.line_segment(
                [r.left_top() + Vec2::new(0.0, 3.0), r.right_top() + Vec2::new(0.0, 3.0)],
                stroke,
            );
        }
        NavGlyph::Folder => {
            let tab = Rect::from_min_max(r.left_top(), r.left_top() + Vec2::new(5.0, 3.0));
            painter.rect_stroke(tab, CornerRadius::same(1), stroke, StrokeKind::Inside);
            painter.rect_stroke(
                Rect::from_min_max(r.left_top() + Vec2::new(0.0, 2.5), r.right_bottom()),
                CornerRadius::same(1),
                stroke,
                StrokeKind::Inside,
            );
        }
        NavGlyph::File => {
            painter.line_segment(
                [r.left_top() + Vec2::new(2.0, 1.0), r.right_top() + Vec2::new(-3.0, 1.0)],
                stroke,
            );
            painter.line_segment(
                [r.right_top() + Vec2::new(-3.0, 1.0), r.right_top() + Vec2::new(-3.0, 4.0)],
                stroke,
            );
            painter.line_segment(
                [r.right_top() + Vec2::new(-3.0, 4.0), r.right_bottom() + Vec2::new(-1.0, -1.0)],
                stroke,
            );
            painter.line_segment(
                [r.left_top() + Vec2::new(2.0, 1.0), r.left_bottom() + Vec2::new(2.0, -1.0)],
                stroke,
            );
            painter.line_segment(
                [r.left_bottom() + Vec2::new(2.0, -1.0), r.right_bottom() + Vec2::new(-1.0, -1.0)],
                stroke,
            );
        }
        NavGlyph::Recent => {
            painter.circle_stroke(center, 5.0, stroke);
            painter.line_segment([center, center + Vec2::new(0.0, -3.2)], stroke);
            painter.line_segment([center, center + Vec2::new(2.6, 1.2)], stroke);
        }
        NavGlyph::Proxy => {
            painter.circle_stroke(center + Vec2::new(-2.2, 0.0), 3.2, stroke);
            painter.circle_stroke(center + Vec2::new(2.2, 0.0), 3.2, stroke);
        }
        NavGlyph::Settings => {
            painter.circle_stroke(center, 2.2, stroke);
            for offset in [
                Vec2::new(0.0, -4.6),
                Vec2::new(4.6, 0.0),
                Vec2::new(0.0, 4.6),
                Vec2::new(-4.6, 0.0),
            ] {
                painter.line_segment([center + offset * 0.55, center + offset], stroke);
            }
        }
    }
}
