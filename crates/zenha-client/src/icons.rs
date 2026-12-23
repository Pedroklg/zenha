//! Icons drawn as glyphs of the bundled Lucide font, and the icon buttons.

use eframe::egui::{
    self, Color32, CornerRadius, FontId, Painter, Rect, Response, Sense, Stroke, StrokeKind, Vec2,
};

use crate::theme;

const BUTTON_ICON_SIZE: f32 = 16.0;

fn glyph(painter: &Painter, rect: Rect, color: Color32, code: char) {
    let size = rect.width().min(rect.height());
    let font = FontId::new(size, theme::icon_family());
    let galley = painter.layout_no_wrap(code.to_string(), font, color);
    let origin = rect.center() - galley.mesh_bounds.center().to_vec2();
    painter.galley(origin, galley, color);
}

pub fn mic(painter: &Painter, rect: Rect, color: Color32, off: bool) {
    glyph(
        painter,
        rect,
        color,
        if off { '\u{E119}' } else { '\u{E118}' },
    );
}

pub fn headphones(painter: &Painter, rect: Rect, color: Color32, off: bool) {
    glyph(
        painter,
        rect,
        color,
        if off { '\u{E629}' } else { '\u{E0F1}' },
    );
}

pub fn speaker(painter: &Painter, rect: Rect, color: Color32, off: bool) {
    glyph(
        painter,
        rect,
        color,
        if off { '\u{E1AC}' } else { '\u{E1AB}' },
    );
}

pub fn gear(painter: &Painter, rect: Rect, color: Color32, _off: bool) {
    glyph(painter, rect, color, '\u{E154}');
}

pub fn paperclip(painter: &Painter, rect: Rect, color: Color32, _off: bool) {
    glyph(painter, rect, color, '\u{E12D}');
}

pub fn phone_off(painter: &Painter, rect: Rect, color: Color32, _off: bool) {
    glyph(painter, rect, color, '\u{E10E}');
}

pub fn arrow_bar_right(painter: &Painter, rect: Rect, color: Color32, _off: bool) {
    glyph(painter, rect, color, '\u{E459}');
}

pub fn chat_bubble(painter: &Painter, rect: Rect, color: Color32, _off: bool) {
    glyph(painter, rect, color, '\u{E116}');
}

pub fn maximize(painter: &Painter, rect: Rect, color: Color32, _off: bool) {
    glyph(painter, rect, color, '\u{E112}');
}

pub fn plus(painter: &Painter, rect: Rect, color: Color32, _off: bool) {
    glyph(painter, rect, color, '\u{E13D}');
}

pub fn close(painter: &Painter, rect: Rect, color: Color32, _off: bool) {
    glyph(painter, rect, color, '\u{E1B2}');
}

/// Drawn as lines: the bundled icon font has no chevron.
pub fn chevron(painter: &Painter, rect: Rect, color: Color32, collapsed: bool) {
    let (long, short) = (rect.width() * 0.25, rect.width() * 0.125);
    let points = [(-long, -short), (0.0, short), (long, -short)].map(|(x, y)| {
        rect.center()
            + if collapsed {
                Vec2::new(y, x)
            } else {
                Vec2::new(x, y)
            }
    });
    painter.line(points.to_vec(), Stroke::new(1.5, color));
}

pub fn padlock(painter: &Painter, rect: Rect, color: Color32) {
    let center = rect.center();
    let stroke = Stroke::new(1.0, color);
    let point = |x, y| center + egui::vec2(x, y);
    painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
        [
            point(-2.5, -0.5),
            point(-2.5, -7.0),
            point(2.5, -7.0),
            point(2.5, -0.5),
        ],
        false,
        Color32::TRANSPARENT,
        stroke,
    ));
    painter.rect_stroke(
        Rect::from_center_size(point(0.0, 2.5), egui::vec2(9.0, 6.0)),
        CornerRadius::same(1),
        stroke,
        StrokeKind::Middle,
    );
}

pub fn bookmark(painter: &Painter, rect: Rect, color: Color32) {
    glyph(painter, rect, color, '\u{E060}');
}

pub fn send(painter: &Painter, rect: Rect, color: Color32) {
    glyph(painter, rect, color, '\u{E152}');
}

pub fn monitor(painter: &Painter, rect: Rect, color: Color32) {
    glyph(painter, rect, color, '\u{E11D}');
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tone {
    Plain,
    /// A toggle that is on, shown without color: raised fill and bright icon.
    Selected,
    /// A main action shown without color: bright icon, fill only on hover.
    Strong,
    /// Something is switched off, such as the microphone.
    Off,
    /// Something is running, such as the own stream.
    Active,
    /// A way out, such as leaving the room.
    Danger,
}

impl Tone {
    /// Fill and icon color.
    fn colors(self, hovered: bool, pressed: bool) -> (Color32, Color32) {
        let pick = |idle, hover, press| {
            if pressed {
                press
            } else if hovered {
                hover
            } else {
                idle
            }
        };
        match self {
            Self::Plain => (
                pick(
                    Color32::TRANSPARENT,
                    theme::CONTROL_HOVER,
                    theme::CONTROL_PRESSED,
                ),
                pick(theme::TEXT_SECONDARY, theme::TEXT, theme::TEXT),
            ),
            Self::Selected => (
                pick(
                    theme::CONTROL_HOVER,
                    theme::BORDER_HOVER,
                    theme::CONTROL_PRESSED,
                ),
                theme::TEXT,
            ),
            Self::Strong => (
                pick(
                    Color32::TRANSPARENT,
                    theme::CONTROL_HOVER,
                    theme::CONTROL_PRESSED,
                ),
                theme::TEXT,
            ),
            Self::Off => (
                pick(
                    theme::ERROR_BG,
                    theme::ERROR_HOVER_BG,
                    theme::ERROR_PRESSED_BG,
                ),
                theme::ERROR,
            ),
            Self::Active => (
                pick(theme::ACCENT, theme::ACCENT_HOVER, theme::ACCENT_PRESSED),
                theme::ON_ACCENT,
            ),
            Self::Danger => (
                pick(
                    Color32::TRANSPARENT,
                    theme::ERROR_HOVER_BG,
                    theme::ERROR_PRESSED_BG,
                ),
                theme::ERROR,
            ),
        }
    }
}

fn button(
    ui: &mut egui::Ui,
    size: f32,
    icon: impl FnOnce(&Painter, Rect, Color32),
    tone: Tone,
    tooltip: &str,
) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    let enabled = ui.is_enabled();
    let hovered = enabled && response.hovered();
    let pressed = enabled && response.is_pointer_button_down_on();
    if hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    if ui.is_rect_visible(rect) {
        let (fill, color) = tone.colors(hovered, pressed);
        let color = if enabled {
            color
        } else {
            ui.visuals().disable(color)
        };
        let painter = ui.painter();
        let radius = CornerRadius::same(8);
        painter.rect_filled(rect, radius, fill);
        if response.has_focus() {
            painter.rect_stroke(
                rect,
                radius,
                Stroke::new(2.0, theme::TEXT),
                StrokeKind::Inside,
            );
        }
        let icon_rect = Rect::from_center_size(rect.center(), Vec2::splat(BUTTON_ICON_SIZE));
        icon(painter, icon_rect, color);
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, tooltip));
    response.on_hover_text(tooltip)
}

pub fn icon_button(
    ui: &mut egui::Ui,
    size: f32,
    icon: fn(&Painter, Rect, Color32, bool),
    off: bool,
    tooltip: &str,
) -> Response {
    let tone = if off { Tone::Off } else { Tone::Plain };
    button(
        ui,
        size,
        |painter, rect, color| icon(painter, rect, color, off),
        tone,
        tooltip,
    )
}

pub fn accent_icon_button(
    ui: &mut egui::Ui,
    size: f32,
    icon: fn(&Painter, Rect, Color32),
    active: bool,
    tooltip: &str,
) -> Response {
    let tone = if active { Tone::Active } else { Tone::Plain };
    button(ui, size, icon, tone, tooltip)
}

pub fn toggle_icon_button(
    ui: &mut egui::Ui,
    size: f32,
    icon: fn(&Painter, Rect, Color32),
    on: bool,
    tooltip: &str,
) -> Response {
    let tone = if on { Tone::Selected } else { Tone::Plain };
    button(ui, size, icon, tone, tooltip)
}

pub fn strong_icon_button(
    ui: &mut egui::Ui,
    size: f32,
    icon: fn(&Painter, Rect, Color32),
    tooltip: &str,
) -> Response {
    button(ui, size, icon, Tone::Strong, tooltip)
}

pub fn danger_icon_button(
    ui: &mut egui::Ui,
    size: f32,
    icon: fn(&Painter, Rect, Color32, bool),
    tooltip: &str,
) -> Response {
    button(
        ui,
        size,
        |painter, rect, color| icon(painter, rect, color, false),
        Tone::Danger,
        tooltip,
    )
}

#[cfg(test)]
mod tests {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    use super::*;

    #[test]
    fn every_tone_changes_fill_on_hover_and_press_and_tones_differ() {
        let tones = [
            Tone::Plain,
            Tone::Selected,
            Tone::Strong,
            Tone::Off,
            Tone::Active,
            Tone::Danger,
        ];
        for tone in tones {
            let idle = tone.colors(false, false);
            let hover = tone.colors(true, false);
            let press = tone.colors(true, true);
            assert_ne!(idle.0, hover.0, "{tone:?}");
            assert_ne!(hover.0, press.0, "{tone:?}");
            for other in tones.into_iter().filter(|other| *other != tone) {
                assert_ne!(idle, other.colors(false, false), "{tone:?} vs {other:?}");
            }
        }
    }

    #[test]
    fn hover_centers_the_visible_icon_in_the_button() {
        let mut harness = Harness::builder()
            .with_context_setup(theme::install)
            .build_ui(|ui| {
                icon_button(ui, 32.0, plus, false, "Criar sala");
            });
        let button = harness.get_by_label("Criar sala");
        let center = button.rect().center();
        button.hover();
        harness.run_steps(2);
        let shapes = &harness.output().shapes;
        assert!(
            shapes
                .iter()
                .any(|s| matches!(&s.shape, egui::Shape::Rect(r)
            if r.fill == theme::CONTROL_HOVER && r.rect.center() == center))
        );
        assert!(
            shapes
                .iter()
                .any(|s| matches!(&s.shape, egui::Shape::Text(t)
            if t.visual_bounding_rect().center().distance(center) <= 0.5))
        );
    }

    #[test]
    fn icon_font_has_every_glyph_and_buttons_have_accessible_names() {
        let mut harness = Harness::builder()
            .with_context_setup(theme::install)
            .build_ui(|ui| {
                accent_icon_button(ui, 32.0, send, false, "Enviar mensagem");
                danger_icon_button(ui, 32.0, phone_off, "Sair da sala");
                let font = FontId::new(16.0, theme::icon_family());
                let codes = "\u{E118}\u{E119}\u{E0F1}\u{E629}\u{E1AB}\u{E1AC}\u{E154}\u{E12D}\u{E10E}\u{E459}\u{E116}\u{E112}\u{E13D}\u{E060}\u{E152}\u{E11D}\u{E1B2}";
                assert!(ui.fonts_mut(|fonts| fonts.has_glyphs(&font, codes)));
            });
        harness.run_steps(2);
        assert!(harness.query_by_label("Enviar mensagem").is_some());
        assert!(harness.query_by_label("Sair da sala").is_some());
    }
}
