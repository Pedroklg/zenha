//! Layout shared by the central and side chat panels.

mod attachments;
mod composer;
mod history;
#[cfg(test)]
mod tests;

use super::room::{FOOTER_HEIGHT, HEADER_HEIGHT};
use crate::chat_images::ChatImages;
use crate::icons;
use crate::state::{ChatState, UserAction};
use crate::theme;
use crate::ui_model::ParticipantView;
pub use attachments::viewer;
use composer::{input, pending_paste_card};
use eframe::egui::{self, CornerRadius, Margin, RichText, Stroke};
use history::messages;

const MAX_DROPPED_FILES_HINT: usize = 5;
const CENTER_COLUMN_WIDTH: f32 = 760.0;
const CENTER_MIN_MARGIN: f32 = 24.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChatPlacement {
    /// Fills the room center.
    Center,
    /// Resizable panel beside the watched screen.
    Side,
}

pub fn show(
    ui: &mut egui::Ui,
    chat: &mut ChatState,
    participants: &[ParticipantView],
    local_identity: &str,
    is_admin: bool,
    images: &mut ChatImages,
    placement: ChatPlacement,
) -> Vec<UserAction> {
    let mut actions = Vec::new();
    let side = placement == ChatPlacement::Side;
    let mut body = |ui: &mut egui::Ui| {
        let (fill, input_margin, message_margin) = if side {
            side_header(ui, &mut actions);
            (theme::PANEL, 12.0, 16.0)
        } else {
            let margin = center_margin(ui.available_width());
            (theme::BG, margin, margin)
        };

        let input_pad_y = ((FOOTER_HEIGHT - ui.spacing().interact_size.y) / 2.0).max(0.0) as i8;
        egui::Panel::bottom("chat_input")
            .show_separator_line(false)
            .frame(
                egui::Frame::new()
                    .fill(fill)
                    .inner_margin(Margin::symmetric(0, input_pad_y)),
            )
            .show(ui, |ui| {
                let full = ui.clip_rect();
                let top = ui.max_rect().top() - f32::from(input_pad_y);
                ui.painter()
                    .hline(full.x_range(), top, Stroke::new(1.0, theme::BORDER));
                column(ui, input_margin, |ui| {
                    notice(ui, chat, &mut actions);
                    if let Some(pending) = &chat.pending_paste {
                        pending_paste_card(ui, pending, images, &mut actions);
                        ui.add_space(8.0);
                    }
                    if input(ui, chat, &mut actions) {
                        if chat.draft.trim().is_empty() && chat.pending_paste.is_some() {
                            actions.push(UserAction::SendPastedImage);
                        } else {
                            actions.push(UserAction::SendChat);
                        }
                    }
                });
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(fill))
            .show(ui, |ui| {
                messages(
                    ui,
                    chat,
                    participants,
                    local_identity,
                    is_admin,
                    images,
                    message_margin,
                    &mut actions,
                );
            });
    };
    if side {
        egui::Panel::right("chat_panel")
            .default_size(320.0)
            .size_range(240.0..=480.0)
            .frame(egui::Frame::new().fill(theme::PANEL))
            .show(ui, body);
    } else {
        body(ui);
    }

    let hovered_files = ui.ctx().input(|i| i.raw.hovered_files.len());
    if hovered_files > 0 {
        drop_overlay(ui.ctx(), hovered_files);
    }

    actions
}

/// Side margin that keeps lines readable when the chat fills a wide center.
fn center_margin(width: f32) -> f32 {
    ((width - CENTER_COLUMN_WIDTH) * 0.5).max(CENTER_MIN_MARGIN)
}

fn column<R>(ui: &mut egui::Ui, margin: f32, content: impl FnOnce(&mut egui::Ui) -> R) -> R {
    let rect = ui.available_rect_before_wrap();
    let rect = rect.shrink2(egui::vec2(margin, 0.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), content)
        .inner
}

fn side_header(ui: &mut egui::Ui, actions: &mut Vec<UserAction>) {
    egui::Panel::top("chat_header")
        .exact_size(HEADER_HEIGHT)
        .show_separator_line(false)
        .frame(egui::Frame::new().fill(theme::PANEL).inner_margin(Margin {
            left: 10,
            right: 16,
            top: 0,
            bottom: 0,
        }))
        .show(ui, |ui| {
            let rect = ui.max_rect();
            ui.allocate_ui_with_layout(
                rect.size(),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    if icons::icon_button(ui, 28.0, icons::arrow_bar_right, false, "Recolher chat")
                        .clicked()
                    {
                        actions.push(UserAction::ToggleChat);
                    }
                    ui.add(
                        egui::Label::new(
                            RichText::new("Chat da sala")
                                .font(theme::display(16.0))
                                .color(theme::TEXT),
                        )
                        .truncate(),
                    );
                },
            );
            let full = ui.clip_rect();
            ui.painter().hline(
                full.x_range(),
                rect.bottom(),
                Stroke::new(1.0, theme::BORDER),
            );
        });
}

fn drop_overlay(ctx: &egui::Context, count: usize) {
    let screen = ctx.content_rect();
    egui::Area::new(egui::Id::unique("chat_drop_overlay"))
        .order(egui::Order::Foreground)
        .interactable(false)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            ui.set_min_size(screen.size());
            ui.set_max_size(screen.size());
            ui.painter().rect_filled(
                screen,
                CornerRadius::ZERO,
                egui::Color32::from_rgba_unmultiplied(0x0F, 0x11, 0x15, 190),
            );
            ui.allocate_ui_with_layout(
                screen.size(),
                egui::Layout::top_down(egui::Align::Center),
                |ui| {
                    ui.add_space((screen.height() * 0.5 - 48.0).max(16.0));
                    egui::Frame::new()
                        .fill(theme::PANEL)
                        .stroke(Stroke::new(1.5, theme::ACCENT))
                        .corner_radius(CornerRadius::same(12))
                        .inner_margin(Margin::symmetric(28, 20))
                        .show(ui, |ui| {
                            ui.vertical_centered(|ui| {
                                ui.label(
                                    RichText::new("Solte arquivos para enviar no chat")
                                        .font(theme::display(18.0))
                                        .color(theme::TEXT),
                                );
                                ui.add_space(4.0);
                                let detail = if count > MAX_DROPPED_FILES_HINT {
                                    format!("Até {MAX_DROPPED_FILES_HINT} arquivos por vez")
                                } else if count == 1 {
                                    "1 arquivo pronto para envio".to_owned()
                                } else {
                                    format!("{count} arquivos prontos para envio")
                                };
                                ui.weak(detail);
                            });
                        });
                },
            );
        });
}

fn notice(ui: &mut egui::Ui, chat: &ChatState, actions: &mut Vec<UserAction>) {
    let Some(text) = &chat.notice else {
        return;
    };
    ui.horizontal_wrapped(|ui| {
        ui.weak(text);
        if ui.button("Fechar").clicked() {
            actions.push(UserAction::DismissChatNotice);
        }
    });
    ui.add_space(4.0);
}
