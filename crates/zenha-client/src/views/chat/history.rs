//! Chat history, grouping, scrolling and text message actions.

use super::{attachments::file_entry, column};
use crate::chat_images::ChatImages;
use crate::format::{format_day_divider, format_local_hhmm, local_day_at, local_today};
use crate::icons;
use crate::state::{ChatEntry, ChatState, UserAction};
use crate::theme;
use crate::ui_model::{ChatMessageView, ParticipantView};
use crate::views::{linked_text::linked_text, webhook_card};
use eframe::egui::{self, CornerRadius, RichText, Stroke};

const SCROLL_TO_BOTTOM_THRESHOLD: f32 = 24.0;
const LIST_PADDING: f32 = 16.0;
const ENTRY_GAP: f32 = 10.0;
const GROUPED_GAP: f32 = 2.0;
pub(super) const GROUP_WINDOW_MS: u64 = 5 * 60 * 1000;

fn entry_time_ms(entry: &ChatEntry) -> u64 {
    match entry {
        ChatEntry::Text(message) => message.sent_at_unix_ms,
        ChatEntry::File(file) => file.sent_at_unix_ms,
        ChatEntry::Webhook(post) => post.sent_at_unix_ms,
    }
}

/// A text message joins the one right before it when the same person wrote both
/// within a few minutes and nothing else came in between.
pub(super) fn groups_with_previous(
    previous: Option<&ChatEntry>,
    message: &ChatMessageView,
    same_day: bool,
) -> bool {
    let Some(ChatEntry::Text(previous)) = previous else {
        return false;
    };
    same_day
        && previous.sender_id == message.sender_id
        && message
            .sent_at_unix_ms
            .checked_sub(previous.sent_at_unix_ms)
            .is_some_and(|gap| gap <= GROUP_WINDOW_MS)
}

pub(super) fn is_scrolled_up(content_height: f32, viewport_height: f32, offset_y: f32) -> bool {
    let max_offset = (content_height - viewport_height).max(0.0);
    max_offset - offset_y.clamp(0.0, max_offset) > SCROLL_TO_BOTTOM_THRESHOLD
}

fn day_divider(ui: &mut egui::Ui, label: &str) {
    let avail = ui.available_width();
    let line_stroke = Stroke::new(1.0, theme::BORDER);
    let font = egui::FontId::proportional(11.5);
    let text_w = ui
        .fonts_mut(|fonts| fonts.layout_no_wrap(label.to_owned(), font.clone(), theme::TEXT_WEAK))
        .size()
        .x;
    let gap = 8.0;
    let line_w = ((avail - text_w - gap * 2.0) * 0.5).floor().max(0.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        if line_w > 0.0 {
            let (left_rect, _) =
                ui.allocate_exact_size(egui::vec2(line_w, 16.0), egui::Sense::hover());
            ui.painter()
                .hline(left_rect.x_range(), left_rect.center().y, line_stroke);
        }
        ui.label(RichText::new(label).font(font).color(theme::TEXT_WEAK));
        if line_w > 0.0 {
            let (right_rect, _) =
                ui.allocate_exact_size(egui::vec2(line_w, 16.0), egui::Sense::hover());
            ui.painter()
                .hline(right_rect.x_range(), right_rect.center().y, line_stroke);
        }
    });
    ui.add_space(6.0);
}

#[expect(
    clippy::too_many_arguments,
    reason = "egui list takes chat state, identity, image cache and layout directly"
)]
pub(super) fn messages(
    ui: &mut egui::Ui,
    chat: &ChatState,
    participants: &[ParticipantView],
    local_identity: &str,
    is_admin: bool,
    images: &mut ChatImages,
    side_margin: f32,
    actions: &mut Vec<UserAction>,
) {
    let jump_bottom_id = ui.make_persistent_id("chat_jump_to_bottom");
    let jump_to_bottom = ui.ctx().data_mut(|d| {
        let pending = d.get_temp::<bool>(jump_bottom_id).unwrap_or(false);
        d.remove::<bool>(jump_bottom_id);
        pending
    });

    let scroll = egui::ScrollArea::vertical()
        .stick_to_bottom(true)
        .auto_shrink([false, false]);

    let list = |ui: &mut egui::Ui| {
        ui.add_space(LIST_PADDING);
        if chat.has_more {
            ui.vertical_centered(|ui| {
                if chat.history_loading {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        ui.add(egui::Spinner::new().size(16.0));
                        ui.weak("Carregando…");
                    });
                } else if ui
                    .add(
                        egui::Button::new(
                            RichText::new("Carregar anteriores").color(theme::TEXT_WEAK),
                        )
                        .frame(false),
                    )
                    .clicked()
                {
                    actions.push(UserAction::LoadOlderChat);
                }
            });
            ui.add_space(6.0);
        }
        if chat.messages.is_empty() {
            ui.weak("Nenhuma mensagem ainda.");
        }
        let today = local_today();
        let mut last_day = None;
        let mut previous: Option<&ChatEntry> = None;
        for entry in &chat.messages {
            let mut new_day = false;
            if let Some(day) = local_day_at(entry_time_ms(entry))
                && last_day != Some(day)
            {
                if last_day.is_some() {
                    ui.add_space(ENTRY_GAP + 2.0);
                }
                day_divider(ui, &format_day_divider(day, today));
                last_day = Some(day);
                new_day = true;
            }
            let grouped = match entry {
                ChatEntry::Text(message) => groups_with_previous(previous, message, !new_day),
                ChatEntry::File(_) | ChatEntry::Webhook(_) => false,
            };
            if previous.is_some() && !new_day {
                ui.add_space(if grouped { GROUPED_GAP } else { ENTRY_GAP });
            }
            match entry {
                ChatEntry::Text(message) => {
                    text_entry(ui, message, local_identity, is_admin, grouped, actions);
                }
                ChatEntry::File(file) => {
                    file_entry(ui, file, participants, local_identity, images, actions);
                }
                ChatEntry::Webhook(post) => {
                    webhook_card::card(ui, post);
                }
            }
            previous = Some(entry);
        }
        ui.add_space(LIST_PADDING);
        // An infinite offset breaks egui's rubber-band spring, so scroll to the end explicitly.
        if jump_to_bottom {
            ui.scroll_to_cursor_animation(
                Some(egui::Align::BOTTOM),
                egui::style::ScrollAnimation::none(),
            );
        }
    };
    let scroll_out = scroll.show(ui, |ui| column(ui, side_margin, list));

    if !chat.messages.is_empty()
        && !jump_to_bottom
        && is_scrolled_up(
            scroll_out.content_size.y,
            scroll_out.inner_rect.height(),
            scroll_out.state.clamped_offset().y,
        )
    {
        let anchor = scroll_out.inner_rect.shrink2(egui::vec2(side_margin, 0.0));
        let btn_area = egui::Rect::from_min_max(
            egui::pos2(anchor.left(), (anchor.bottom() - 36.0).max(anchor.top())),
            egui::pos2(anchor.right(), (anchor.bottom() - 4.0).max(anchor.top())),
        );
        let clicked = ui
            .scope_builder(
                egui::UiBuilder::new()
                    .max_rect(btn_area)
                    .layout(egui::Layout::right_to_left(egui::Align::Max)),
                |ui| {
                    let btn = egui::Button::new(
                        RichText::new("Ir para o fim").size(12.0).color(theme::TEXT),
                    )
                    .corner_radius(CornerRadius::same(14));
                    ui.add(btn).clicked()
                },
            )
            .inner;
        if clicked {
            ui.ctx().data_mut(|d| d.insert_temp(jump_bottom_id, true));
            ui.ctx().request_repaint();
        }
    }
}

fn saved_marker(ui: &mut egui::Ui) {
    let (icon_rect, icon_resp) =
        ui.allocate_exact_size(egui::Vec2::splat(13.0), egui::Sense::hover());
    if ui.is_rect_visible(icon_rect) {
        icons::bookmark(ui.painter(), icon_rect, theme::TEXT_WEAK);
    }
    icon_resp.on_hover_text("Mensagem salva");
}

fn text_entry(
    ui: &mut egui::Ui,
    message: &ChatMessageView,
    local_identity: &str,
    is_admin: bool,
    grouped: bool,
    actions: &mut Vec<UserAction>,
) {
    let is_self = !local_identity.is_empty() && message.sender_id == local_identity;
    let color = theme::name_color(&message.sender_id);
    let entry = ui.push_id(&message.id, |ui| {
        if grouped {
            if message.saved {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.spacing_mut().interact_size.y = 0.0;
                    linked_text(ui, &message.text, theme::TEXT_SECONDARY);
                    saved_marker(ui);
                });
            } else {
                linked_text(ui, &message.text, theme::TEXT_SECONDARY);
            }
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(&message.sender)
                    .font(theme::semibold(14.0))
                    .color(color),
            );
            ui.weak(format_local_hhmm(message.sent_at_unix_ms));
            if message.saved {
                saved_marker(ui);
            }
        });
        linked_text(ui, &message.text, theme::TEXT_SECONDARY);
    });

    let menu_id = ui.make_persistent_id(("chat_msg_menu", &message.id));
    let confirm_id = menu_id.with("confirm_delete");
    let can_delete = message.saved && (is_self || is_admin);
    let open_cmd = if entry.response.container_secondary_clicked() {
        ui.ctx().data_mut(|d| d.remove::<bool>(confirm_id));
        Some(egui::SetOpenCommand::Bool(true))
    } else if entry.response.container_clicked() {
        Some(egui::SetOpenCommand::Bool(false))
    } else {
        None
    };

    let popup = egui::Popup::menu(&entry.response)
        .id(menu_id)
        .open_memory(open_cmd)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .at_pointer_fixed()
        .show(|ui| {
            ui.set_min_width(156.0);
            if ui.button("Copiar texto").clicked() {
                ui.ctx().copy_text(message.text.clone());
                ui.close();
            }
            if can_delete {
                let confirming = ui
                    .ctx()
                    .data(|d| d.get_temp::<bool>(confirm_id).unwrap_or(false));
                ui.separator();
                if confirming {
                    ui.label(
                        RichText::new("Apagar mensagem salva?")
                            .size(12.0)
                            .color(theme::TEXT_WEAK),
                    );
                    ui.horizontal(|ui| {
                        if ui
                            .button(RichText::new("Confirmar").color(theme::ERROR))
                            .clicked()
                        {
                            actions.push(UserAction::DeleteChat(message.id.clone()));
                            ui.ctx().data_mut(|d| d.remove::<bool>(confirm_id));
                            ui.close();
                        }
                        if ui.button("Cancelar").clicked() {
                            ui.ctx().data_mut(|d| d.remove::<bool>(confirm_id));
                            ui.close();
                        }
                    });
                } else if ui
                    .button(RichText::new("Apagar mensagem").color(theme::ERROR))
                    .clicked()
                {
                    ui.ctx().data_mut(|d| d.insert_temp(confirm_id, true));
                    ui.ctx().request_repaint();
                }
            }
        });

    if popup.is_none() || popup.as_ref().is_some_and(|p| p.response.should_close()) {
        ui.ctx().data_mut(|d| d.remove::<bool>(confirm_id));
    }

    if grouped && popup.is_none() {
        let mut tooltip = egui::Tooltip::for_widget(&entry.response);
        tooltip.popup = tooltip.popup.open(entry.response.container_hovered());
        tooltip.at_pointer().show(|ui| {
            ui.label(format_local_hhmm(message.sent_at_unix_ms));
        });
    }
}
