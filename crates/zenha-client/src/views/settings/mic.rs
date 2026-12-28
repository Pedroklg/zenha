//! Microphone meter and noise gate sensitivity, drawn as one control.

use super::*;

const SENSITIVITY_LABEL: &str = "Sensibilidade do microfone";
const SENSITIVITY_SLIDER_LABEL: &str = "Sensibilidade do microfone (dB)";
const BLOCK_RADIUS: u8 = 10;
const BLOCK_MARGIN: i8 = 14;
const TRACK_HEIGHT: f32 = 10.0;
const TRACK_RADIUS: u8 = 5;
const MARKER_WIDTH: f32 = 4.0;
const MARKER_HEIGHT: f32 = 28.0;
const BLOCK_ROW_HEIGHT: f32 = 18.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MicMeterView {
    Level(MicLevelView),
    Message(&'static str),
}

pub(super) fn mic_meter_view(in_room: bool, mic_level: Option<MicLevelView>) -> MicMeterView {
    if !in_room {
        MicMeterView::Message("Entre em uma sala para ver o nível do microfone.")
    } else if let Some(level) = mic_level {
        MicMeterView::Level(level)
    } else {
        MicMeterView::Message("Aguardando sinal do microfone…")
    }
}

pub(super) fn gate_status_label(gate_open: bool, mic_muted: bool) -> &'static str {
    match (gate_open, mic_muted) {
        (true, false) => "Passando",
        (false, false) => "Cortado",
        (true, true) => "Mutado: sua voz passaria",
        (false, true) => "Mutado: seria cortado",
    }
}

/// Position on the meter, from 0 at the floor to 1 at 0 dB. Level and threshold share it.
pub(super) fn meter_fraction(level_db: i8) -> f32 {
    ((f32::from(level_db) - METER_FLOOR_DB) / -METER_FLOOR_DB).clamp(0.0, 1.0)
}

pub(super) fn clamp_gate_db(db: i8) -> i8 {
    db.clamp(GATE_MIN_DB, GATE_MAX_DB)
}

pub(super) fn step_gate_db(current: i8, steps: i32) -> i8 {
    let next = (i32::from(current) + steps).clamp(i32::from(GATE_MIN_DB), i32::from(GATE_MAX_DB));
    i8::try_from(next).unwrap_or(GATE_DEFAULT_DB)
}

pub(super) fn gate_db_at(track: egui::Rect, x: f32) -> i8 {
    let fraction = if track.width() > 0.0 {
        ((x - track.left()) / track.width()).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let db = (METER_FLOOR_DB - fraction * METER_FLOOR_DB).round();
    clamp_gate_db(db as i8)
}

pub(super) fn threshold_marker_x(track: egui::Rect, threshold_db: i8) -> f32 {
    let raw = track.left() + meter_fraction(threshold_db) * track.width();
    let half = MARKER_WIDTH / 2.0;
    if track.width() >= MARKER_WIDTH {
        raw.clamp(track.left() + half, track.right() - half)
    } else {
        raw
    }
}

pub(super) fn gate_toggle(ui: &mut egui::Ui, audio: &AudioState, actions: &mut Vec<UserAction>) {
    let mut enabled = audio.noise_gate.is_some();
    if checkbox_with_help(
        ui,
        &mut enabled,
        "Porta de ruído",
        "Corta o som abaixo da marca acima.",
    ) {
        actions.push(UserAction::SetNoiseGate(enabled.then_some(GATE_DEFAULT_DB)));
        actions.push(UserAction::SaveAudioSettings);
    }
}

pub(super) fn sensitivity_control(
    ui: &mut egui::Ui,
    audio: &AudioState,
    in_room: bool,
    mic_muted: bool,
    actions: &mut Vec<UserAction>,
) {
    let enabled = audio.noise_gate.is_some();
    let current = clamp_gate_db(audio.noise_gate.unwrap_or(GATE_DEFAULT_DB));
    let meter = mic_meter_view(in_room, audio.mic_level);
    egui::Frame::new()
        .fill(theme::PANEL_DARK)
        .corner_radius(egui::CornerRadius::same(BLOCK_RADIUS))
        .inner_margin(egui::Margin::same(BLOCK_MARGIN))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            block_header(ui, meter, mic_muted);
            ui.add_space(ROW_GAP);
            gate_track(ui, current, enabled, meter, actions);
            ui.add_space(CONTROL_GAP);
            block_footer(ui);
        });
}

fn block_header(ui: &mut egui::Ui, meter: MicMeterView, mic_muted: bool) {
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = BLOCK_ROW_HEIGHT;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new(SENSITIVITY_LABEL)
                    .font(theme::semibold(13.0))
                    .color(theme::TEXT),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let (text, color) = match meter {
                    MicMeterView::Level(level) => (
                        gate_status_label(level.gate_open, mic_muted),
                        if level.gate_open {
                            theme::SPEAKING
                        } else {
                            theme::TEXT_WEAK
                        },
                    ),
                    MicMeterView::Message(message) => (message, theme::TEXT_WEAK),
                };
                ui.add(egui::Label::new(RichText::new(text).size(12.0).color(color)).wrap());
            });
        });
    });
}

fn block_footer(ui: &mut egui::Ui) {
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = BLOCK_ROW_HEIGHT;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Pega tudo")
                    .size(12.0)
                    .color(theme::TEXT_WEAK),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(
                    RichText::new("Só fala alta")
                        .size(12.0)
                        .color(theme::TEXT_WEAK),
                );
            });
        });
    });
}

fn requested_value(ui: &egui::Ui, id: egui::Id) -> Option<f64> {
    use egui::accesskit::{Action, ActionData};
    ui.input(|input| {
        input
            .accesskit_action_requests(id, Action::SetValue)
            .filter_map(|request| match request.data {
                Some(ActionData::NumericValue(value)) => Some(value),
                _ => None,
            })
            .last()
    })
}

fn gate_track(
    ui: &mut egui::Ui,
    current: i8,
    enabled: bool,
    meter: MicMeterView,
    actions: &mut Vec<UserAction>,
) {
    let sense = if enabled {
        egui::Sense::drag()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), MARKER_HEIGHT), sense);

    let mut db = current;
    if enabled {
        if let Some(pos) = response.interact_pointer_pos() {
            db = gate_db_at(rect, pos.x);
        }
        if response.has_focus() {
            ui.memory_mut(|memory| {
                memory.set_focus_lock_filter(
                    response.id,
                    egui::EventFilter {
                        horizontal_arrows: true,
                        ..egui::EventFilter::default()
                    },
                );
            });
            let steps = ui.input(|input| {
                let right = i32::try_from(input.num_presses(egui::Key::ArrowRight));
                let left = i32::try_from(input.num_presses(egui::Key::ArrowLeft));
                right.unwrap_or(0) - left.unwrap_or(0)
            });
            if steps != 0 {
                db = step_gate_db(current, steps);
            }
        }
        if let Some(requested) = requested_value(ui, response.id) {
            db = clamp_gate_db(requested.round() as i8);
        }
        if response.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
    }
    let changed = db != current;
    if changed {
        actions.push(UserAction::SetNoiseGate(Some(db)));
    }
    if enabled && (response.drag_stopped() || (changed && !response.dragged())) {
        actions.push(UserAction::SaveAudioSettings);
    }
    response
        .widget_info(|| egui::WidgetInfo::slider(enabled, f64::from(db), SENSITIVITY_SLIDER_LABEL));
    if enabled {
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_min_numeric_value(f64::from(GATE_MIN_DB));
            node.set_max_numeric_value(f64::from(GATE_MAX_DB));
            node.set_numeric_value_step(1.0);
            node.add_action(egui::accesskit::Action::SetValue);
        });
    }

    if !ui.is_rect_visible(rect) {
        return;
    }
    let painter = ui.painter();
    let track = egui::Rect::from_center_size(rect.center(), egui::vec2(rect.width(), TRACK_HEIGHT));
    let radius = egui::CornerRadius::same(TRACK_RADIUS);
    painter.rect_filled(track, radius, theme::CONTROL);
    if let MicMeterView::Level(level) = meter {
        let width = meter_fraction(level.level_db) * track.width();
        if width > 0.0 {
            let color = if level.gate_open {
                theme::SPEAKING
            } else {
                theme::BORDER_HOVER
            };
            let fill = egui::Rect::from_min_size(track.min, egui::vec2(width, track.height()));
            painter.rect_filled(fill, radius, color);
        }
    }
    if enabled {
        let marker = egui::Rect::from_center_size(
            egui::pos2(threshold_marker_x(rect, db), rect.center().y),
            egui::vec2(MARKER_WIDTH, MARKER_HEIGHT),
        );
        painter.rect_filled(marker, egui::CornerRadius::same(2), theme::TEXT);
    }
    if response.has_focus() {
        painter.rect_stroke(
            rect.expand(2.0),
            egui::CornerRadius::same(4),
            egui::Stroke::new(2.0, theme::TEXT),
            egui::StrokeKind::Outside,
        );
    }
}
