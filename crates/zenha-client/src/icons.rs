//! Vector icons drawn via `egui::Painter`.

use std::f32::consts::PI;

use eframe::egui::{
    self, Color32, CornerRadius, Painter, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Vec2,
};

use crate::theme;

const STROKE_WIDTH: f32 = 1.8;
const ARC_SEGMENTS: usize = 12;

pub fn mic(painter: &Painter, rect: Rect, color: Color32, off: bool) {
    let stroke = Stroke::new(STROKE_WIDTH, color);
    let c = rect.center();
    let w = rect.width();
    let h = rect.height();

    let cap_w = w * 0.32;
    let cap_h = h * 0.46;
    let cap_top = rect.top() + h * 0.08;
    let cap_rect = Rect::from_min_size(
        Pos2::new(c.x - cap_w * 0.5, cap_top),
        Vec2::new(cap_w, cap_h),
    );
    let cap_radius = (cap_w * 0.5).round().clamp(1.0, 16.0) as u8;
    painter.rect_stroke(
        cap_rect,
        CornerRadius::same(cap_radius),
        stroke,
        StrokeKind::Inside,
    );

    let arc_center = Pos2::new(c.x, cap_rect.top() + cap_h * 0.62);
    let arc_r = w * 0.28;
    let arc_points: Vec<Pos2> = (0..=ARC_SEGMENTS)
        .map(|i| {
            let t = i as f32 / ARC_SEGMENTS as f32;
            let angle = t * PI;
            Pos2::new(
                arc_center.x + arc_r * angle.cos(),
                arc_center.y + arc_r * angle.sin(),
            )
        })
        .collect();
    painter.line(arc_points, stroke);

    let stem_top = arc_center.y + arc_r;
    let stem_bottom = rect.bottom() - h * 0.10;
    painter.line_segment(
        [Pos2::new(c.x, stem_top), Pos2::new(c.x, stem_bottom)],
        stroke,
    );

    if off {
        draw_slash(painter, rect, stroke);
    }
}

pub fn headphones(painter: &Painter, rect: Rect, color: Color32, off: bool) {
    let stroke = Stroke::new(STROKE_WIDTH, color);
    let c = rect.center();
    let w = rect.width();
    let h = rect.height();

    let arc_r = w * 0.36;
    let arc_center = Pos2::new(c.x, rect.top() + h * 0.48);
    let arc_points: Vec<Pos2> = (0..=ARC_SEGMENTS)
        .map(|i| {
            let t = i as f32 / ARC_SEGMENTS as f32;
            let angle = PI + t * PI;
            Pos2::new(
                arc_center.x + arc_r * angle.cos(),
                arc_center.y + arc_r * angle.sin(),
            )
        })
        .collect();
    painter.line(arc_points, stroke);

    let cup_w = w * 0.18;
    let cup_h = h * 0.34;
    let cup_top = arc_center.y - h * 0.04;
    let cup_radius = (cup_w * 0.45).round().clamp(1.0, 12.0) as u8;

    let left_cup = Rect::from_min_size(
        Pos2::new(arc_center.x - arc_r - cup_w * 0.35, cup_top),
        Vec2::new(cup_w, cup_h),
    );
    let right_cup = Rect::from_min_size(
        Pos2::new(arc_center.x + arc_r - cup_w * 0.65, cup_top),
        Vec2::new(cup_w, cup_h),
    );
    painter.rect_stroke(
        left_cup,
        CornerRadius::same(cup_radius),
        stroke,
        StrokeKind::Inside,
    );
    painter.rect_stroke(
        right_cup,
        CornerRadius::same(cup_radius),
        stroke,
        StrokeKind::Inside,
    );

    if off {
        draw_slash(painter, rect, stroke);
    }
}

fn draw_slash(painter: &Painter, rect: Rect, stroke: Stroke) {
    let inset = rect.width() * 0.12;
    painter.line_segment(
        [
            Pos2::new(rect.left() + inset, rect.top() + inset),
            Pos2::new(rect.right() - inset, rect.bottom() - inset),
        ],
        stroke,
    );
}

pub fn padlock(painter: &Painter, rect: Rect, color: Color32) {
    let stroke = Stroke::new(1.5, color);
    let c = rect.center();
    let w = rect.width();
    let h = rect.height();
    let body = Rect::from_min_max(
        Pos2::new(c.x - w * 0.32, rect.top() + h * 0.46),
        Pos2::new(c.x + w * 0.32, rect.bottom() - h * 0.08),
    );
    painter.rect_filled(body, CornerRadius::same(2), color);
    let r = w * 0.2;
    let shackle: Vec<Pos2> = (0..=ARC_SEGMENTS)
        .map(|i| {
            let angle = PI + PI * i as f32 / ARC_SEGMENTS as f32;
            Pos2::new(
                c.x + r * angle.cos(),
                body.top() - h * 0.1 + r * angle.sin(),
            )
        })
        .collect();
    painter.line_segment([Pos2::new(c.x - r, body.top()), shackle[0]], stroke);
    painter.line_segment(
        [Pos2::new(c.x + r, body.top()), shackle[ARC_SEGMENTS]],
        stroke,
    );
    painter.line(shackle, stroke);
}

pub fn bookmark(painter: &Painter, rect: Rect, color: Color32) {
    let w = rect.width();
    let h = rect.height();
    let left = rect.left() + w * 0.22;
    let right = rect.right() - w * 0.22;
    let top = rect.top() + h * 0.12;
    let bottom = rect.bottom() - h * 0.10;
    let notch = bottom - h * 0.24;
    let top_left = Pos2::new(left, top);
    let points = vec![
        top_left,
        Pos2::new(right, top),
        Pos2::new(right, bottom),
        Pos2::new(rect.center().x, notch),
        Pos2::new(left, bottom),
        top_left,
    ];
    painter.line(points, Stroke::new(1.5, color));
}

pub fn gear(painter: &Painter, rect: Rect, color: Color32, _off: bool) {
    let stroke = Stroke::new(STROKE_WIDTH, color);
    let tooth_stroke = Stroke::new(STROKE_WIDTH * 1.15, color);
    let c = rect.center();
    let r = rect.width().min(rect.height()) * 0.5;

    for i in 0..8 {
        let angle = i as f32 * (PI * 0.25);
        let dir = Vec2::new(angle.cos(), angle.sin());
        painter.line_segment([c + dir * (r * 0.62), c + dir * (r * 0.96)], tooth_stroke);
    }
    painter.circle_stroke(c, r * 0.66, stroke);
    painter.circle_stroke(c, r * 0.28, stroke);
}

#[expect(dead_code, reason = "kept public in icons for compatibility")]
pub fn temporary_clock(painter: &Painter, rect: Rect, color: Color32) {
    let center = rect.center();
    let radius = rect.width().min(rect.height()) * 0.42;
    let stroke = Stroke::new(1.5, color);
    painter.circle_stroke(center, radius, stroke);
    painter.line_segment(
        [center, Pos2::new(center.x, center.y - radius * 0.56)],
        stroke,
    );
    painter.line_segment(
        [
            center,
            Pos2::new(center.x + radius * 0.46, center.y + radius * 0.24),
        ],
        stroke,
    );
}

pub fn paperclip(painter: &Painter, rect: Rect, color: Color32, _off: bool) {
    let s = rect.width().min(rect.height());
    let c = rect.center();
    let stroke = Stroke::new(1.6, color);

    let r_outer = s * 0.285;
    let r_top = s * 0.19;
    let r_inner = s * 0.095;
    let x_outer_right = c.x + r_outer;
    let x_inner_left = c.x - r_inner;

    let top_y = rect.top() + r_top + s * 0.06;
    let bottom_y = rect.bottom() - r_outer - s * 0.06;
    let inner_bottom_y = rect.bottom() - r_outer - s * 0.12;

    let mut points = Vec::with_capacity(ARC_SEGMENTS * 3 + 5);
    points.push(Pos2::new(x_outer_right, top_y + s * 0.14));
    for i in 0..=ARC_SEGMENTS {
        let angle = (i as f32 / ARC_SEGMENTS as f32) * PI;
        points.push(Pos2::new(
            c.x + r_outer * angle.cos(),
            bottom_y + r_outer * angle.sin(),
        ));
    }
    let top_center = Pos2::new(c.x - r_inner, top_y);
    for i in 0..=ARC_SEGMENTS {
        let angle = PI + (i as f32 / ARC_SEGMENTS as f32) * PI;
        points.push(Pos2::new(
            top_center.x + r_top * angle.cos(),
            top_center.y + r_top * angle.sin(),
        ));
    }
    for i in 0..=ARC_SEGMENTS {
        let angle = (i as f32 / ARC_SEGMENTS as f32) * PI;
        points.push(Pos2::new(
            c.x + r_inner * angle.cos(),
            inner_bottom_y + r_inner * angle.sin(),
        ));
    }
    points.push(Pos2::new(x_inner_left, top_y + s * 0.16));
    painter.line(points, stroke);
}

pub fn send(painter: &Painter, rect: Rect, color: Color32) {
    let w = rect.width();
    let h = rect.height();
    let left = rect.left() + w * 0.10;
    let right = rect.right() - w * 0.08;
    let top = rect.top() + h * 0.16;
    let bottom = rect.bottom() - h * 0.16;
    let cy = rect.center().y;
    let tip = Pos2::new(right, cy);
    let notch = Pos2::new(left + w * 0.24, cy);
    let stroke = Stroke::new(1.6, color);
    let outline = vec![
        Pos2::new(left, top),
        tip,
        Pos2::new(left, bottom),
        notch,
        Pos2::new(left, top),
    ];
    painter.line(outline, stroke);
    painter.line_segment([notch, tip], stroke);
}

pub fn monitor(painter: &Painter, rect: Rect, color: Color32) {
    let stroke = Stroke::new(STROKE_WIDTH, color);
    let c = rect.center();
    let w = rect.width();
    let h = rect.height();

    let screen = Rect::from_min_max(
        Pos2::new(rect.left() + w * 0.06, rect.top() + h * 0.12),
        Pos2::new(rect.right() - w * 0.06, rect.top() + h * 0.72),
    );
    let radius = (w * 0.12).round().clamp(1.0, 4.0) as u8;
    painter.rect_stroke(
        screen,
        CornerRadius::same(radius),
        stroke,
        StrokeKind::Inside,
    );

    let base_y = rect.bottom() - h * 0.12;
    painter.line_segment(
        [
            Pos2::new(c.x, screen.bottom() - 0.5),
            Pos2::new(c.x, base_y),
        ],
        stroke,
    );
    painter.line_segment(
        [
            Pos2::new(c.x - w * 0.24, base_y),
            Pos2::new(c.x + w * 0.24, base_y),
        ],
        stroke,
    );
}

pub fn phone_off(painter: &Painter, rect: Rect, color: Color32, off: bool) {
    let w = rect.width();
    let h = rect.height();
    let pt = |x: f32, y: f32| Pos2::new(rect.left() + w * x, rect.top() + h * y);
    let start = pt(0.14, 0.76);
    let outline = vec![
        start,
        pt(0.20, 0.56),
        pt(0.32, 0.32),
        pt(0.56, 0.20),
        pt(0.76, 0.14),
        pt(0.88, 0.26),
        pt(0.73, 0.40),
        pt(0.62, 0.30),
        pt(0.48, 0.48),
        pt(0.30, 0.62),
        pt(0.40, 0.73),
        pt(0.26, 0.88),
        start,
    ];
    painter.line(outline, Stroke::new(1.5, color));

    if off {
        draw_slash(painter, rect, Stroke::new(STROKE_WIDTH, color));
    }
}

fn paint_arrow_bar(painter: &Painter, rect: Rect, color: Color32, point_right: bool) {
    let stroke = Stroke::new(STROKE_WIDTH, color);
    let w = rect.width();
    let h = rect.height();
    let cy = rect.center().y;
    let head_dx = w * 0.24;
    let head_dy = h * 0.24;

    let (bar_x, tail_x, tip_x, wing_x) = if point_right {
        let tip = rect.right() - w * 0.30;
        (
            rect.right() - w * 0.10,
            rect.left() + w * 0.08,
            tip,
            tip - head_dx,
        )
    } else {
        let tip = rect.left() + w * 0.30;
        (
            rect.left() + w * 0.10,
            rect.right() - w * 0.08,
            tip,
            tip + head_dx,
        )
    };

    painter.line_segment(
        [
            Pos2::new(bar_x, rect.top() + h * 0.12),
            Pos2::new(bar_x, rect.bottom() - h * 0.12),
        ],
        stroke,
    );
    painter.line_segment([Pos2::new(tail_x, cy), Pos2::new(tip_x, cy)], stroke);
    painter.line(
        vec![
            Pos2::new(wing_x, cy - head_dy),
            Pos2::new(tip_x, cy),
            Pos2::new(wing_x, cy + head_dy),
        ],
        stroke,
    );
}

pub fn arrow_bar_right(painter: &Painter, rect: Rect, color: Color32, _off: bool) {
    paint_arrow_bar(painter, rect, color, true);
}

pub fn chat_bubble(painter: &Painter, rect: Rect, color: Color32, _off: bool) {
    let center = rect.center() + Vec2::new(rect.width() * 0.04, -rect.height() * 0.04);
    let radius = rect.width().min(rect.height()) * 0.42;
    let start = 0.80 * PI;
    let sweep = 1.75 * PI;
    let steps = 28;
    let mut points: Vec<Pos2> = (0..=steps)
        .map(|i| {
            let angle = start - sweep * i as f32 / steps as f32;
            center + radius * Vec2::new(angle.cos(), angle.sin())
        })
        .collect();
    points.push(rect.left_bottom() + Vec2::new(rect.width() * 0.06, -rect.height() * 0.06));
    if let Some(first) = points.first().copied() {
        points.push(first);
    }
    painter.line(points, Stroke::new(STROKE_WIDTH, color));
}

fn button_interaction(ui: &egui::Ui, response: &Response) -> (bool, bool, bool) {
    let enabled = ui.is_enabled();
    let hovered = enabled && response.hovered();
    let pressed = enabled && response.is_pointer_button_down_on();
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    (enabled, hovered, pressed)
}

fn accent_icon_colors(
    active: bool,
    enabled: bool,
    hovered: bool,
    pressed: bool,
    visuals: &egui::Visuals,
) -> (Color32, Color32, Color32) {
    let (bg, border, fg) = if active {
        if pressed {
            (
                Color32::from_rgb(0x10, 0x22, 0x1A),
                theme::ACCENT_TEXT,
                theme::ACCENT_TEXT,
            )
        } else if hovered {
            (
                Color32::from_rgb(0x1B, 0x38, 0x2B),
                theme::ACCENT,
                theme::ACCENT_TEXT,
            )
        } else {
            (theme::ACTIVE_ROOM_BG, theme::ACCENT, theme::ACCENT_TEXT)
        }
    } else if pressed {
        (theme::CONTROL_PRESSED, theme::ACCENT, theme::TEXT)
    } else if hovered {
        (theme::CONTROL_HOVER, theme::BORDER_HOVER, theme::TEXT)
    } else {
        (theme::CONTROL, theme::BORDER, theme::TEXT_WEAK)
    };
    if enabled {
        (bg, border, fg)
    } else {
        (bg, visuals.disable(border), visuals.disable(fg))
    }
}

fn icon_button_colors(
    off: bool,
    enabled: bool,
    hovered: bool,
    pressed: bool,
    visuals: &egui::Visuals,
) -> (Color32, Color32, Color32) {
    let (bg, border, fg) = if off {
        if pressed {
            (theme::ERROR_PRESSED_BG, theme::ERROR, theme::ERROR)
        } else if hovered {
            (
                theme::ERROR_HOVER_BG,
                theme::ERROR_HOVER_BORDER,
                theme::ERROR,
            )
        } else {
            (theme::ERROR_BG, theme::ERROR_BORDER, theme::ERROR)
        }
    } else if pressed {
        (theme::CONTROL_PRESSED, theme::ACCENT, theme::TEXT)
    } else if hovered {
        (theme::CONTROL_HOVER, theme::BORDER_HOVER, theme::TEXT)
    } else {
        (theme::CONTROL, theme::BORDER, theme::TEXT)
    };
    if enabled {
        (bg, border, fg)
    } else {
        (bg, visuals.disable(border), visuals.disable(fg))
    }
}

fn frameless_icon_button_colors(
    enabled: bool,
    hovered: bool,
    pressed: bool,
    visuals: &egui::Visuals,
) -> (Option<(Color32, Color32)>, Color32) {
    if !enabled {
        return (None, visuals.disable(theme::TEXT_WEAK));
    }
    if pressed {
        (Some((theme::CONTROL_PRESSED, theme::ACCENT)), theme::TEXT)
    } else if hovered {
        (
            Some((theme::CONTROL_HOVER, theme::BORDER_HOVER)),
            theme::TEXT,
        )
    } else {
        (None, theme::TEXT_WEAK)
    }
}

fn paint_icon_button_contents(
    ui: &mut egui::Ui,
    rect: Rect,
    size: f32,
    frame: Option<(Color32, Color32)>,
    fg: Color32,
    icon: fn(&Painter, Rect, Color32, bool),
    off: bool,
) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter();
    if let Some((bg, border)) = frame {
        painter.rect_filled(rect, CornerRadius::same(8), bg);
        painter.rect_stroke(
            rect,
            CornerRadius::same(8),
            Stroke::new(1.0, border),
            StrokeKind::Inside,
        );
    }
    let icon_rect = rect.shrink(size * 0.27);
    icon(painter, icon_rect, fg, off);
}

pub fn accent_icon_button(
    ui: &mut egui::Ui,
    size: f32,
    icon: fn(&Painter, Rect, Color32),
    active: bool,
    tooltip: &str,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let (enabled, hovered, pressed) = button_interaction(ui, &response);
    if ui.is_rect_visible(rect) {
        let (bg, border, fg) = accent_icon_colors(active, enabled, hovered, pressed, ui.visuals());
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(6), bg);
        painter.rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(1.0, border),
            StrokeKind::Inside,
        );
        let icon_rect = rect.shrink(size * 0.24);
        icon(painter, icon_rect, fg);
    }
    response.on_hover_text(tooltip)
}

pub fn icon_button(
    ui: &mut egui::Ui,
    size: f32,
    icon: fn(&Painter, Rect, Color32, bool),
    off: bool,
    tooltip: &str,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let (enabled, hovered, pressed) = button_interaction(ui, &response);
    let (bg, border, fg) = icon_button_colors(off, enabled, hovered, pressed, ui.visuals());
    paint_icon_button_contents(ui, rect, size, Some((bg, border)), fg, icon, off);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, tooltip));
    response.on_hover_text(tooltip)
}

pub fn frameless_icon_button(
    ui: &mut egui::Ui,
    size: f32,
    icon: fn(&Painter, Rect, Color32, bool),
    tooltip: &str,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let (enabled, hovered, pressed) = button_interaction(ui, &response);
    let (frame, fg) = frameless_icon_button_colors(enabled, hovered, pressed, ui.visuals());
    paint_icon_button_contents(ui, rect, size, frame, fg, icon, false);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, tooltip));
    response.on_hover_text(tooltip)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_button_colors_change_on_hover_and_press_including_off_state() {
        let visuals = egui::Visuals::dark();

        let idle_on = icon_button_colors(false, true, false, false, &visuals);
        let hover_on = icon_button_colors(false, true, true, false, &visuals);
        let press_on = icon_button_colors(false, true, true, true, &visuals);
        assert_ne!(idle_on, hover_on);
        assert_ne!(hover_on, press_on);

        let idle_off = icon_button_colors(true, true, false, false, &visuals);
        let hover_off = icon_button_colors(true, true, true, false, &visuals);
        let press_off = icon_button_colors(true, true, true, true, &visuals);
        assert_ne!(idle_off, hover_off);
        assert_ne!(hover_off, press_off);

        let disabled = icon_button_colors(false, false, false, false, &visuals);
        assert_ne!(disabled, idle_on);
    }

    #[test]
    fn accent_icon_button_colors_change_on_hover_press_and_active() {
        let visuals = egui::Visuals::dark();

        let idle_inactive = accent_icon_colors(false, true, false, false, &visuals);
        let hover_inactive = accent_icon_colors(false, true, true, false, &visuals);
        let press_inactive = accent_icon_colors(false, true, true, true, &visuals);
        assert_ne!(idle_inactive, hover_inactive);
        assert_ne!(hover_inactive, press_inactive);

        let idle_active = accent_icon_colors(true, true, false, false, &visuals);
        let hover_active = accent_icon_colors(true, true, true, false, &visuals);
        let press_active = accent_icon_colors(true, true, true, true, &visuals);
        assert_ne!(idle_active, idle_inactive);
        assert_ne!(idle_active, hover_active);
        assert_ne!(hover_active, press_active);
    }

    #[test]
    fn frameless_icon_button_hides_frame_when_idle_and_shows_on_hover_and_press() {
        let visuals = egui::Visuals::dark();

        let (idle_frame, idle_fg) = frameless_icon_button_colors(true, false, false, &visuals);
        let (hover_frame, hover_fg) = frameless_icon_button_colors(true, true, false, &visuals);
        let (press_frame, press_fg) = frameless_icon_button_colors(true, true, true, &visuals);
        let (disabled_frame, disabled_fg) =
            frameless_icon_button_colors(false, true, false, &visuals);

        assert_eq!(idle_frame, None);
        assert!(hover_frame.is_some());
        assert!(press_frame.is_some());
        assert_ne!(hover_frame, press_frame);
        assert_ne!(idle_fg, hover_fg);
        assert_eq!(hover_fg, press_fg);
        assert_eq!(disabled_frame, None);
        assert_ne!(disabled_fg, idle_fg);
    }
}
