//! One line per shared screen at the top of the room center; the watched one carries the controls.

use eframe::egui::{
    self, Align, CornerRadius, Layout, Margin, RichText, Sense, Stroke, StrokeKind, Vec2,
};

use super::HEADER_HEIGHT;
use super::center::chat_toggle_button;
use crate::icons;
use crate::state::{LocalShare, RoomState, ShareState, UserAction};
use crate::theme;
use crate::views::room_watch::{stream_mute_button, stream_volume_slider};
use crate::views::share::VideoRenderer;

/// Below this width a line shows only the name and its main button.
const NAME_ONLY_WIDTH: f32 = 340.0;
/// Line width, without margins, that still fits the volume slider next to the name.
const SLIDER_WIDTH: f32 = 448.0;
const PREVIEW_SIZE: Vec2 = Vec2::new(240.0, 135.0);

pub(super) fn stream_lines(
    ui: &mut egui::Ui,
    state: &RoomState,
    stream_volume: u8,
    preview_renderer: &mut VideoRenderer,
    chat_visible: bool,
    actions: &mut Vec<UserAction>,
) {
    own_line(ui, &state.share, preview_renderer, actions);
    let narrow = ui.available_width() < NAME_ONLY_WIDTH;
    for identity in &state.share.remote {
        let name = state
            .participants
            .iter()
            .find(|p| p.identity == *identity)
            .map_or(identity.as_str(), |p| p.name.as_str());
        if state.share.is_watching(identity) {
            let title = if narrow {
                name.to_owned()
            } else {
                format!("Tela de {name}")
            };
            stream_line(ui, &title, true, |ui| {
                watch_controls(ui, stream_volume, chat_visible, state.chat.unread, actions);
            });
        } else {
            let title = if narrow {
                name.to_owned()
            } else {
                format!("{name} está transmitindo")
            };
            stream_line(ui, &title, false, |ui| {
                let watch = theme::accent_button_ui(ui, "Assistir");
                name_button(&watch, &format!("Assistir {name}"));
                if watch.clicked() {
                    actions.push(UserAction::Watch(identity.clone()));
                }
            });
        }
    }
}

fn own_line(
    ui: &mut egui::Ui,
    share: &ShareState,
    preview_renderer: &mut VideoRenderer,
    actions: &mut Vec<UserAction>,
) {
    let Some(preview) = share
        .preview
        .as_ref()
        .filter(|_| share.local == LocalShare::Active)
    else {
        return;
    };
    let narrow = ui.available_width() < NAME_ONLY_WIDTH;
    let title = if narrow {
        "Você"
    } else {
        "Você está transmitindo"
    };
    stream_line(ui, title, false, |ui| {
        let stop = ui.button("Parar");
        name_button(&stop, "Parar minha transmissão");
        if stop.clicked() {
            actions.push(UserAction::StopShare);
        }
        if !narrow {
            let label = if share.preview_collapsed {
                "Ver prévia"
            } else {
                "Ocultar prévia"
            };
            if ui.button(label).clicked() {
                actions.push(UserAction::ToggleSharePreviewCollapsed);
            }
        }
    });

    let notice = share.fps_adaptation_notice();
    let show_preview = !share.preview_collapsed && !narrow;
    if notice.is_none() && !show_preview {
        return;
    }
    let details = egui::Frame::new()
        .fill(theme::PANEL_DARK)
        .inner_margin(Margin::symmetric(20, 12))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 8.0;
            if show_preview {
                ui.allocate_ui(PREVIEW_SIZE, |ui| {
                    preview_renderer.show_feed(
                        ui,
                        preview.serial,
                        &preview.feed,
                        "Iniciando prévia…",
                    );
                });
            }
            if let Some(notice) = notice {
                ui.add(
                    egui::Label::new(
                        RichText::new(notice)
                            .size(12.0)
                            .color(theme::STATUS_PENDING),
                    )
                    .wrap(),
                );
            }
        });
    bottom_border(ui, details.response.rect);
}

/// Added from the right edge inwards.
fn watch_controls(
    ui: &mut egui::Ui,
    stream_volume: u8,
    chat_visible: bool,
    unread: usize,
    actions: &mut Vec<UserAction>,
) {
    let with_slider = ui.max_rect().width() >= SLIDER_WIDTH;
    let stop = ui.button("Parar");
    name_button(&stop, "Parar de assistir");
    if stop.clicked() {
        actions.push(UserAction::StopWatching);
    }
    if chat_toggle_button(ui, chat_visible, unread) {
        actions.push(UserAction::ToggleChat);
    }
    if icons::icon_button(ui, 32.0, icons::maximize, false, "Tela cheia").clicked() {
        actions.push(UserAction::ToggleFullscreen);
    }
    if with_slider {
        ui.allocate_ui_with_layout(
            Vec2::new(146.0, 32.0),
            Layout::left_to_right(Align::Center),
            |ui| {
                ui.spacing_mut().slider_width = 80.0;
                stream_volume_slider(ui, stream_volume, actions);
            },
        );
    }
    stream_mute_button(ui, 32.0, stream_volume, actions);
}

fn stream_line(
    ui: &mut egui::Ui,
    title: &str,
    watching: bool,
    controls: impl FnOnce(&mut egui::Ui),
) {
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), HEADER_HEIGHT),
        Sense::hover(),
    );
    ui.painter()
        .rect_filled(rect, CornerRadius::ZERO, theme::PANEL);
    bottom_border(ui, rect);
    let inner = egui::Rect::from_min_max(
        egui::pos2(rect.left() + 20.0, rect.top()),
        egui::pos2(rect.right() - 12.0, rect.bottom()),
    );
    let builder = egui::UiBuilder::new()
        .id_salt(("stream_line", title))
        .max_rect(inner)
        .layout(Layout::right_to_left(Align::Center));
    ui.scope_builder(builder, |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        controls(ui);
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            let (icon, _) = ui.allocate_exact_size(Vec2::splat(16.0), Sense::hover());
            icons::monitor(ui.painter(), icon, theme::TEXT_WEAK);
            let text = RichText::new(title).color(theme::TEXT);
            let text = if watching {
                text.font(theme::semibold(14.0))
            } else {
                text
            };
            ui.add(egui::Label::new(text).truncate().selectable(false));
        });
    });
}

fn bottom_border(ui: &egui::Ui, rect: egui::Rect) {
    ui.painter().rect_stroke(
        rect.with_min_y(rect.bottom() - 1.0),
        CornerRadius::ZERO,
        Stroke::new(1.0, theme::BORDER),
        StrokeKind::Inside,
    );
}

/// Short visible text, full name for tooltips and screen readers.
pub(super) fn name_button(response: &egui::Response, label: &str) {
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    response.clone().on_hover_text(label);
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::ui_model::{FeedHandle, FrameFeed, UiFrame};

    struct CountingFeed(AtomicUsize);

    impl FrameFeed for CountingFeed {
        fn take_newer(&self, _last_seen: &mut u64) -> Option<UiFrame> {
            self.0.fetch_add(1, Ordering::Relaxed);
            None
        }
    }

    #[test]
    fn collapsed_preview_stops_pulling_frames_from_feed() {
        let counter = Arc::new(CountingFeed(AtomicUsize::new(0)));
        let feed = FeedHandle(Arc::clone(&counter) as Arc<dyn FrameFeed>);
        let mut share = ShareState::with_test_preview(feed, true);
        let mut renderer = VideoRenderer::default();
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut draw = |share: &ShareState| {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                own_line(ui, share, &mut renderer, &mut Vec::new());
            });
            out.textures_delta.clear();
            counter.0.load(Ordering::Relaxed)
        };

        assert_eq!(draw(&share), 0);
        share.preview_collapsed = false;
        assert_eq!(draw(&share), 1);
    }
}
