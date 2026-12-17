//! Message editor and pending image preview.

use eframe::egui::{self, CornerRadius, Margin, RichText, Stroke};
use zenha_protocol::MAX_CHAT_MESSAGE_LEN;

use crate::chat_images::{ChatImages, ThumbState, fit_within, pending_paste_thumb_id};
use crate::format::format_size;
use crate::icons;
use crate::state::{ChatState, PendingPastedImage, UserAction};
use crate::theme;

const PASTE_THUMB_MAX: (f32, f32) = (64.0, 48.0);
pub(super) const INPUT_BUTTON_SIZE: f32 = 28.0;
const INPUT_RADIUS: u8 = 10;
const FULL_HINT_MIN_WIDTH: f32 = 170.0;

pub(super) fn pending_paste_card(
    ui: &mut egui::Ui,
    pending: &PendingPastedImage,
    images: &mut ChatImages,
    actions: &mut Vec<UserAction>,
) {
    let thumb_id = pending_paste_thumb_id(&pending.path);
    egui::Frame::new()
        .fill(theme::CONTROL)
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(8))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                match images.texture(ui.ctx(), &thumb_id, &pending.path) {
                    ThumbState::Ready(texture) => {
                        let size = texture.resolution_vec2();
                        let (width, height) =
                            fit_within(size.x, size.y, PASTE_THUMB_MAX.0, PASTE_THUMB_MAX.1);
                        ui.add(
                            egui::Image::new(&texture)
                                .fit_to_exact_size(egui::vec2(width.max(1.0), height.max(1.0)))
                                .corner_radius(CornerRadius::same(4)),
                        );
                    }
                    ThumbState::Loading => {
                        ui.allocate_ui_with_layout(
                            egui::vec2(PASTE_THUMB_MAX.0, PASTE_THUMB_MAX.1),
                            egui::Layout::centered_and_justified(egui::Direction::TopDown),
                            |ui| {
                                ui.spinner();
                            },
                        );
                    }
                    ThumbState::Failed => {}
                }
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.add(
                        egui::Label::new(
                            RichText::new(&pending.name)
                                .font(theme::semibold(13.0))
                                .color(theme::TEXT),
                        )
                        .truncate(),
                    );
                    ui.weak(format_size(pending.size));
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        if theme::accent_button_ui(ui, "Enviar").clicked() {
                            actions.push(UserAction::SendPastedImage);
                        }
                        if ui.button("Cancelar").clicked() {
                            actions.push(UserAction::CancelPastedImage);
                        }
                    });
                });
            });
        });
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SaveToggleState {
    active: bool,
    tooltip: &'static str,
    hint: &'static str,
    short_hint: &'static str,
}

fn save_toggle_state(save: bool) -> SaveToggleState {
    if save {
        SaveToggleState {
            active: true,
            tooltip: "Mensagem será salva",
            hint: "Mensagem salva",
            short_hint: "Salva",
        }
    } else {
        SaveToggleState {
            active: false,
            tooltip: "Mensagem temporária (clique para salvar)",
            hint: "Mensagem temporária",
            short_hint: "Temporária",
        }
    }
}

pub(super) fn input(
    ui: &mut egui::Ui,
    chat: &mut ChatState,
    actions: &mut Vec<UserAction>,
) -> bool {
    let mut submitted = false;
    let mut focused = false;
    let can_send = chat.can_send();
    let toggle = save_toggle_state(chat.save);
    let mut frame = egui::Frame::new()
        .fill(theme::BG)
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(CornerRadius::same(INPUT_RADIUS))
        .inner_margin(Margin::symmetric(3, 1))
        .begin(ui);
    {
        let ui = &mut frame.content_ui;
        ui.set_min_width(ui.available_width());
        ui.spacing_mut().interact_size.y = INPUT_BUTTON_SIZE;
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.horizontal(|ui| {
            if icons::icon_button(
                ui,
                INPUT_BUTTON_SIZE,
                icons::paperclip,
                false,
                "Anexar arquivo",
            )
            .clicked()
            {
                actions.push(UserAction::PickFile);
            }
            submitted = ui
                .with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let send_clicked = ui
                        .add_enabled_ui(can_send, |ui| {
                            icons::strong_icon_button(
                                ui,
                                INPUT_BUTTON_SIZE,
                                icons::send,
                                "Enviar mensagem",
                            )
                        })
                        .inner
                        .clicked();
                    if icons::toggle_icon_button(
                        ui,
                        INPUT_BUTTON_SIZE,
                        icons::bookmark,
                        toggle.active,
                        toggle.tooltip,
                    )
                    .clicked()
                    {
                        chat.save = !chat.save;
                    }
                    let enter = ui
                        .with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            let hint = if ui.available_width() < FULL_HINT_MIN_WIDTH {
                                toggle.short_hint
                            } else {
                                toggle.hint
                            };
                            let response = ui.add(
                                egui::TextEdit::singleline(&mut chat.draft)
                                    .frame(egui::Frame::NONE.inner_margin(Margin::symmetric(6, 0)))
                                    .hint_text(hint)
                                    .align(egui::Align2::LEFT_CENTER)
                                    .char_limit(MAX_CHAT_MESSAGE_LEN)
                                    .desired_width(f32::INFINITY),
                            );
                            focused = response.has_focus();
                            let enter = response.lost_focus()
                                && ui.input(|i| i.key_pressed(egui::Key::Enter));
                            if enter {
                                response.request_focus();
                            }
                            enter
                        })
                        .inner;
                    enter || (can_send && send_clicked)
                })
                .inner;
        });
    }
    frame.frame.stroke = Stroke::new(
        1.0,
        if focused {
            theme::BORDER_HOVER
        } else {
            theme::BORDER
        },
    );
    frame.end(ui);
    if chat.show_counter() {
        ui.weak(format!("{}/{}", chat.draft_len(), MAX_CHAT_MESSAGE_LEN));
    }
    submitted
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn save_toggle_highlights_only_when_save_enabled() {
        let temporary = save_toggle_state(false);
        assert!(!temporary.active);
        assert_eq!(
            temporary.tooltip,
            "Mensagem temporária (clique para salvar)"
        );
        assert_eq!(temporary.hint, "Mensagem temporária");

        let saved = save_toggle_state(true);
        assert!(saved.active);
        assert_eq!(saved.tooltip, "Mensagem será salva");
        assert_eq!(saved.hint, "Mensagem salva");
    }
}
