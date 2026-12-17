use eframe::egui::{self, CornerRadius, Margin, RichText, Stroke};
use zenha_protocol::MAX_CHAT_MESSAGE_LEN;

use super::linked_text::linked_text;
use super::room::{FOOTER_HEIGHT, HEADER_HEIGHT};
use super::webhook_card;
use crate::chat_images::{ChatImages, ThumbState, ViewerImage, fit_within, pending_paste_thumb_id};
use crate::format::{
    format_day_divider, format_local_hhmm, format_size, local_day_at, local_today,
};
use crate::icons;
use crate::state::{ChatEntry, ChatState, ImageViewer, PendingPastedImage, UserAction};
use crate::theme;
use crate::ui_model::{ChatMessageView, FileTransferView, ParticipantView, TransferStateView};

/// Shows the modal viewer with the selected chat image.
pub fn viewer(
    ctx: &egui::Context,
    viewer: Option<&ImageViewer>,
    image_cache: &mut ViewerImage,
) -> Vec<UserAction> {
    let Some(viewer) = viewer else {
        return Vec::new();
    };
    let mut actions = Vec::new();
    let mut close = false;
    let screen = ctx.content_rect().size();
    let max_width = (screen.x - 96.0).max(160.0);
    let max_height = (screen.y - 180.0).max(160.0);
    let frame = egui::Frame::window(&ctx.global_style())
        .fill(theme::PANEL)
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(16));

    let modal = egui::Modal::new(egui::Id::unique(("chat_image_viewer", &viewer.id)))
        .backdrop_color(egui::Color32::from_black_alpha(190))
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_min_width(260.0_f32.min(max_width));
            ui.set_max_width(max_width);
            ui.horizontal(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let close_button =
                        egui::Button::new(RichText::new("×").size(20.0).color(theme::TEXT_WEAK))
                            .frame(false);
                    if ui.add(close_button).on_hover_text("Fechar").clicked() {
                        close = true;
                    }
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(&viewer.name).font(theme::semibold(14.0)),
                            )
                            .truncate(),
                        );
                        ui.weak(format!("· {}", format_size(viewer.size)));
                    });
                });
            });
            ui.add_space(10.0);

            match image_cache.texture(ctx, &viewer.id, &viewer.path) {
                ThumbState::Ready(texture) => {
                    let size = texture.resolution_vec2();
                    let (width, height) = fit_within(size.x, size.y, max_width, max_height);
                    ui.vertical_centered(|ui| {
                        ui.add(
                            egui::Image::new(&texture)
                                .fit_to_exact_size(egui::vec2(width, height))
                                .corner_radius(CornerRadius::same(6)),
                        );
                    });
                }
                ThumbState::Loading => {
                    ui.add_space(24.0);
                    ui.vertical_centered(|ui| {
                        ui.spinner();
                    });
                    ui.add_space(24.0);
                }
                ThumbState::Failed => {
                    ui.add_space(16.0);
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new("Não foi possível abrir a imagem.").color(theme::ERROR),
                        );
                    });
                    ui.add_space(16.0);
                }
            }

            if let Some(error) = &viewer.error {
                ui.add_space(8.0);
                ui.label(RichText::new(error).color(theme::ERROR));
            }

            ui.add_space(12.0);
            ui.horizontal_wrapped(|ui| {
                if ui.button("Abrir no Windows").clicked() {
                    actions.push(UserAction::OpenImageExternally(viewer.path.clone()));
                }
                if !viewer.outgoing && ui.button("Salvar").clicked() {
                    actions.push(UserAction::SaveReceivedFile {
                        source: viewer.path.clone(),
                        name: viewer.name.clone(),
                    });
                }
                if ui.button("Fechar").clicked() {
                    close = true;
                }
            });
        });

    if close || modal.should_close() {
        actions.push(UserAction::CloseImageViewer);
    }
    actions
}

const THUMB_MAX: (f32, f32) = (240.0, 180.0);
const PASTE_THUMB_MAX: (f32, f32) = (64.0, 48.0);
const SCROLL_TO_BOTTOM_THRESHOLD: f32 = 24.0;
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
            .frame(
                egui::Frame::new()
                    .fill(fill)
                    .inner_margin(Margin::symmetric(0, 16)),
            )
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

fn author_color(
    sender: &str,
    outgoing: bool,
    participants: &[ParticipantView],
    local_identity: &str,
) -> egui::Color32 {
    if outgoing {
        return theme::name_color(local_identity);
    }
    let identity = participants
        .iter()
        .find(|p| p.name == sender || p.identity == sender)
        .map_or(sender, |p| p.identity.as_str());
    theme::name_color(identity)
}

fn notice(ui: &mut egui::Ui, chat: &ChatState, actions: &mut Vec<UserAction>) {
    let Some(text) = &chat.notice else {
        return;
    };
    ui.horizontal_wrapped(|ui| {
        ui.weak(text);
        if ui.small_button("Fechar").clicked() {
            actions.push(UserAction::DismissChatNotice);
        }
    });
    ui.add_space(4.0);
}

fn entry_time_ms(entry: &ChatEntry) -> u64 {
    match entry {
        ChatEntry::Text(message) => message.sent_at_unix_ms,
        ChatEntry::File(file) => file.sent_at_unix_ms,
        ChatEntry::Webhook(post) => post.sent_at_unix_ms,
    }
}

fn is_scrolled_up(content_height: f32, viewport_height: f32, offset_y: f32) -> bool {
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
fn messages(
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
        if chat.has_more {
            if chat.history_loading {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    ui.add(egui::Spinner::new().size(16.0));
                    ui.weak("Carregando…");
                });
            } else if ui.button("Carregar anteriores").clicked() {
                actions.push(UserAction::LoadOlderChat);
            }
            ui.add_space(6.0);
        }
        if chat.messages.is_empty() {
            ui.weak("Nenhuma mensagem ainda.");
        }
        let today = local_today();
        let mut last_day = None;
        for entry in &chat.messages {
            if let Some(day) = local_day_at(entry_time_ms(entry))
                && last_day != Some(day)
            {
                if last_day.is_some() {
                    ui.add_space(2.0);
                }
                day_divider(ui, &format_day_divider(day, today));
                last_day = Some(day);
            }
            match entry {
                ChatEntry::Text(message) => {
                    text_entry(ui, message, local_identity, is_admin, actions);
                    ui.add_space(10.0);
                }
                ChatEntry::File(file) => {
                    file_entry(ui, file, participants, local_identity, images, actions);
                    ui.add_space(10.0);
                }
                ChatEntry::Webhook(post) => {
                    webhook_card::card(ui, post);
                    ui.add_space(10.0);
                }
            }
        }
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

fn text_entry(
    ui: &mut egui::Ui,
    message: &ChatMessageView,
    local_identity: &str,
    is_admin: bool,
    actions: &mut Vec<UserAction>,
) {
    let is_self = !local_identity.is_empty() && message.sender_id == local_identity;
    let color = theme::name_color(&message.sender_id);
    let entry = ui.push_id(&message.id, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.label(
                RichText::new(&message.sender)
                    .font(theme::semibold(14.0))
                    .color(color),
            );
            ui.weak(format_local_hhmm(message.sent_at_unix_ms));
            if message.saved {
                let (icon_rect, icon_resp) =
                    ui.allocate_exact_size(egui::Vec2::splat(13.0), egui::Sense::hover());
                if ui.is_rect_visible(icon_rect) {
                    icons::bookmark(ui.painter(), icon_rect, theme::TEXT_WEAK);
                }
                icon_resp.on_hover_text("Mensagem salva");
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
}

fn file_entry(
    ui: &mut egui::Ui,
    file: &FileTransferView,
    participants: &[ParticipantView],
    local_identity: &str,
    images: &mut ChatImages,
    actions: &mut Vec<UserAction>,
) {
    let color = author_color(&file.sender, file.outgoing, participants, local_identity);
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(&file.sender)
                .font(theme::semibold(14.0))
                .color(color),
        );
        ui.weak(format_local_hhmm(file.sent_at_unix_ms));
    });
    ui.add_space(4.0);

    egui::Frame::new()
        .fill(theme::CONTROL)
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            let label = format!("{} ({})", file.name, format_size(file.size));
            match &file.state {
                TransferStateView::InProgress { bytes } => {
                    ui.label(RichText::new(label).font(theme::semibold(13.0)));
                    let fraction = if file.size == 0 {
                        0.0
                    } else {
                        (*bytes as f32 / file.size as f32).clamp(0.0, 1.0)
                    };
                    let text = if file.outgoing {
                        "Enviando…"
                    } else {
                        "Recebendo…"
                    };
                    ui.add(
                        egui::ProgressBar::new(fraction)
                            .text(RichText::new(text).color(theme::TEXT)),
                    );
                }
                TransferStateView::Failed(message) => {
                    ui.label(RichText::new(&file.name).font(theme::semibold(13.0)));
                    ui.colored_label(theme::ERROR, format!("Falhou: {message}"));
                }
                TransferStateView::Done { path } => {
                    let thumb = if file.is_image {
                        images.texture(ui.ctx(), &file.id, path)
                    } else {
                        ThumbState::Failed
                    };
                    let show_caption = match thumb {
                        ThumbState::Ready(texture) => {
                            let size = texture.resolution_vec2();
                            let max_w = THUMB_MAX.0.min(ui.available_width());
                            let (width, height) = fit_within(size.x, size.y, max_w, THUMB_MAX.1);
                            let response = ui
                                .add(
                                    egui::Image::new(&texture)
                                        .fit_to_exact_size(egui::vec2(width, height))
                                        .corner_radius(CornerRadius::same(6))
                                        .sense(egui::Sense::click()),
                                )
                                .on_hover_cursor(egui::CursorIcon::PointingHand)
                                .on_hover_text("Clique para ampliar");
                            if response.clicked() {
                                actions.push(UserAction::OpenImageViewer(file.id.clone()));
                            }
                            true
                        }
                        ThumbState::Loading => {
                            ui.spinner();
                            true
                        }
                        ThumbState::Failed => {
                            ui.label(RichText::new(label).font(theme::semibold(13.0)));
                            false
                        }
                    };
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        if show_caption {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(format!(
                                        "{} · {}",
                                        file.name,
                                        format_size(file.size)
                                    ))
                                    .color(ui.visuals().weak_text_color()),
                                )
                                .truncate(),
                            );
                        }
                        if file.outgoing {
                            ui.weak(if show_caption {
                                "· enviado"
                            } else {
                                "Enviado"
                            });
                        } else if ui.small_button("Salvar").clicked() {
                            actions.push(UserAction::SaveReceivedFile {
                                source: path.clone(),
                                name: file.name.clone(),
                            });
                        }
                    });
                }
            }
        });
}

fn pending_paste_card(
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
}

fn save_toggle_state(save: bool) -> SaveToggleState {
    if save {
        SaveToggleState {
            active: true,
            tooltip: "Mensagem será salva",
        }
    } else {
        SaveToggleState {
            active: false,
            tooltip: "Mensagem temporária (clique para salvar)",
        }
    }
}

fn input(ui: &mut egui::Ui, chat: &mut ChatState, actions: &mut Vec<UserAction>) -> bool {
    let mut submitted = false;
    let button_size = ui.spacing().interact_size.y;
    let can_send = chat.can_send();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        if icons::icon_button(ui, button_size, icons::paperclip, false, "Anexar arquivo").clicked()
        {
            actions.push(UserAction::PickFile);
        }
        submitted = ui
            .with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let send_clicked = ui
                    .add_enabled_ui(can_send, |ui| {
                        icons::accent_icon_button(
                            ui,
                            button_size,
                            icons::send,
                            can_send,
                            "Enviar mensagem",
                        )
                    })
                    .inner
                    .clicked();
                let toggle = save_toggle_state(chat.save);
                if icons::accent_icon_button(
                    ui,
                    button_size,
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
                        let response = ui.add(
                            egui::TextEdit::singleline(&mut chat.draft)
                                .hint_text("Mensagem")
                                .char_limit(MAX_CHAT_MESSAGE_LEN)
                                .desired_width(f32::INFINITY),
                        );
                        let enter =
                            response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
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
    if chat.show_counter() {
        ui.weak(format!("{}/{}", chat.draft_len(), MAX_CHAT_MESSAGE_LEN));
    }
    submitted
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn save_toggle_highlights_only_when_save_enabled() {
        let temporary = save_toggle_state(false);
        assert!(!temporary.active);
        assert_eq!(
            temporary.tooltip,
            "Mensagem temporária (clique para salvar)"
        );

        let saved = save_toggle_state(true);
        assert!(saved.active);
        assert_eq!(saved.tooltip, "Mensagem será salva");
    }

    #[test]
    fn scrolled_up_helper_requires_distance_above_threshold() {
        assert!(!is_scrolled_up(200.0, 300.0, 0.0));
        assert!(!is_scrolled_up(500.0, 300.0, 200.0));
        assert!(!is_scrolled_up(500.0, 300.0, 180.0));
        assert!(is_scrolled_up(500.0, 300.0, 100.0));
        assert!(is_scrolled_up(500.0, 300.0, 0.0));
    }

    #[test]
    fn author_color_follows_the_identity_behind_the_name() {
        let participants = vec![ParticipantView {
            identity: "id-ana".to_owned(),
            name: "Ana".to_owned(),
            muted: false,
            deafened: false,
            speaking: false,
            avatar_version: None,
        }];
        assert_eq!(
            author_color("Qualquer", true, &participants, "id-self"),
            theme::name_color("id-self")
        );
        assert_eq!(
            author_color("Ana", false, &participants, "id-self"),
            theme::name_color("id-ana")
        );
    }

    #[test]
    fn chat_input_placeholder_fits_and_attach_matches_height_at_minimum_panel_width() {
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;

        struct ChatHarness {
            chat: ChatState,
            images: ChatImages,
        }

        let chat = ChatState::new();
        let mut harness = Harness::builder()
            .with_size(egui::Vec2::new(240.0, 400.0))
            .with_accessibility_check(false)
            .with_context_setup(theme::install)
            .build_ui_state(
                |ui, state| {
                    let _ = show(
                        ui,
                        &mut state.chat,
                        &[],
                        "id-self",
                        false,
                        &mut state.images,
                        ChatPlacement::Side,
                    );
                },
                ChatHarness {
                    chat,
                    images: ChatImages::default(),
                },
            );
        harness.run_steps(2);

        let attach = harness.get_by_label("Anexar arquivo").rect();
        let input = harness.get_by_role(egui::accesskit::Role::TextInput).rect();
        let temp = harness
            .get_by_label("Mensagem temporária (clique para salvar)")
            .rect();
        let send = harness.get_by_label("Enviar mensagem").rect();

        assert!((attach.height() - input.height()).abs() <= 1.0);
        assert!(attach.right() < input.left());
        assert!(input.right() < temp.left());
        assert!(temp.right() < send.left());

        let style = harness.ctx.global_style();
        let font_id = egui::TextStyle::Body.resolve(&style);
        let padding_x = style.spacing.button_padding.x * 2.0;
        let placeholder_width = harness.ctx.fonts_mut(|fonts| {
            fonts
                .layout_no_wrap("Mensagem".to_owned(), font_id, theme::TEXT_WEAK)
                .size()
                .x
        });
        assert!(
            input.width() >= placeholder_width + padding_x,
            "input width {} too narrow for placeholder {} + padding {}",
            input.width(),
            placeholder_width,
            padding_x
        );
    }

    #[test]
    fn send_button_respects_draft_and_paste_and_header_close_toggles_chat() {
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;

        struct ChatHarness {
            chat: ChatState,
            images: ChatImages,
            actions: Vec<UserAction>,
        }

        let mut harness = Harness::builder()
            .with_size(egui::Vec2::new(340.0, 420.0))
            .with_accessibility_check(false)
            .with_context_setup(theme::install)
            .build_ui_state(
                |ui, state: &mut ChatHarness| {
                    state.actions.extend(show(
                        ui,
                        &mut state.chat,
                        &[],
                        "id-self",
                        false,
                        &mut state.images,
                        ChatPlacement::Side,
                    ));
                },
                ChatHarness {
                    chat: ChatState::new(),
                    images: ChatImages::default(),
                    actions: Vec::new(),
                },
            );
        harness.run_steps(2);

        harness.get_by_label("Enviar mensagem").click();
        harness.run_steps(2);
        assert!(!harness.state().actions.contains(&UserAction::SendChat));

        harness.state_mut().chat.draft = "oi".to_owned();
        harness.run_steps(1);
        harness.get_by_label("Enviar mensagem").click();
        harness.run_steps(2);
        assert!(harness.state().actions.contains(&UserAction::SendChat));

        harness.get_by_label("Recolher chat").click();
        harness.run_steps(2);
        assert!(harness.state().actions.contains(&UserAction::ToggleChat));
    }

    #[test]
    fn non_image_file_shows_name_once_and_history_loading_shows_spinner_label() {
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;

        struct ChatHarness {
            chat: ChatState,
            images: ChatImages,
        }

        let mut chat = ChatState::new();
        chat.has_more = true;
        chat.history_loading = true;
        chat.messages.push_back(ChatEntry::File(FileTransferView {
            id: "f-1".to_owned(),
            sender: "Ana".to_owned(),
            name: "relatorio.pdf".to_owned(),
            size: 2048,
            is_image: false,
            outgoing: false,
            sent_at_unix_ms: 1_797_125_400_000,
            state: TransferStateView::Done {
                path: PathBuf::from("relatorio.pdf"),
            },
        }));

        let mut harness = Harness::builder()
            .with_size(egui::Vec2::new(340.0, 420.0))
            .with_accessibility_check(false)
            .with_context_setup(theme::install)
            .build_ui_state(
                |ui, state: &mut ChatHarness| {
                    let _ = show(
                        ui,
                        &mut state.chat,
                        &[],
                        "id-self",
                        false,
                        &mut state.images,
                        ChatPlacement::Side,
                    );
                },
                ChatHarness {
                    chat,
                    images: ChatImages::default(),
                },
            );
        harness.run_steps(2);

        harness.get_by_label("Carregando…");
        assert!(harness.query_by_label("Carregar anteriores").is_none());
        assert_eq!(
            harness.query_all_by_label_contains("relatorio.pdf").count(),
            1
        );
        harness.get_by_label("Salvar");
    }

    #[test]
    fn message_context_menu_copies_text_and_confirms_delete_for_saved_messages() {
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;

        struct ChatHarness {
            chat: ChatState,
            images: ChatImages,
            actions: Vec<UserAction>,
        }

        let mut chat = ChatState::new();
        chat.messages.push_back(ChatEntry::Text(ChatMessageView {
            id: "msg-temp".to_owned(),
            sender_id: "id-ana".to_owned(),
            sender: "Ana".to_owned(),
            sent_at_unix_ms: 1_797_125_400_000,
            text: "mensagem temporária".to_owned(),
            saved: false,
        }));
        chat.messages.push_back(ChatEntry::Text(ChatMessageView {
            id: "msg-saved".to_owned(),
            sender_id: "id-self".to_owned(),
            sender: "Você".to_owned(),
            sent_at_unix_ms: 1_797_125_460_000,
            text: "mensagem salva".to_owned(),
            saved: true,
        }));

        let mut harness = Harness::builder()
            .with_size(egui::Vec2::new(360.0, 480.0))
            .with_accessibility_check(false)
            .with_context_setup(theme::install)
            .build_ui_state(
                |ui, state: &mut ChatHarness| {
                    state.actions.extend(show(
                        ui,
                        &mut state.chat,
                        &[],
                        "id-self",
                        false,
                        &mut state.images,
                        ChatPlacement::Side,
                    ));
                },
                ChatHarness {
                    chat,
                    images: ChatImages::default(),
                    actions: Vec::new(),
                },
            );
        harness.run_steps(2);

        harness
            .get_by_label("mensagem temporária")
            .click_secondary();
        harness.run_steps(2);
        harness.get_by_label("Copiar texto").click();
        harness.step();
        assert!(harness.state().actions.is_empty());
        assert!(harness.output().platform_output.commands.iter().any(|cmd| {
            matches!(cmd, egui::OutputCommand::CopyText(text) if text == "mensagem temporária")
        }));

        harness.get_by_label("mensagem salva").click_secondary();
        harness.run_steps(2);
        harness.get_by_label("Copiar texto");
        harness.get_by_label("Apagar mensagem").click();
        harness.run_steps(2);
        assert!(harness.state().actions.is_empty());

        harness.get_by_label("Confirmar").click();
        harness.run_steps(2);
        assert_eq!(
            harness.state().actions,
            vec![UserAction::DeleteChat("msg-saved".to_owned())]
        );
    }

    #[test]
    fn drag_hover_overlay_and_jump_to_bottom_button_work() {
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;

        struct ChatHarness {
            chat: ChatState,
            images: ChatImages,
        }

        let mut chat = ChatState::new();
        for idx in 0_u32..30 {
            chat.messages.push_back(ChatEntry::Text(ChatMessageView {
                id: format!("m-{idx}"),
                sender_id: "id-ana".to_owned(),
                sender: "Ana".to_owned(),
                sent_at_unix_ms: 1_797_125_400_000 + u64::from(idx) * 1_000,
                text: format!("Linha {idx} de conversa no chat"),
                saved: false,
            }));
        }

        let mut harness = Harness::builder()
            .with_size(egui::Vec2::new(360.0, 360.0))
            .with_accessibility_check(false)
            .with_context_setup(theme::install)
            .build_ui_state(
                |ui, state: &mut ChatHarness| {
                    let _ = show(
                        ui,
                        &mut state.chat,
                        &[],
                        "id-self",
                        false,
                        &mut state.images,
                        ChatPlacement::Side,
                    );
                },
                ChatHarness {
                    chat,
                    images: ChatImages::default(),
                },
            );
        harness.run_steps(3);

        assert!(harness.query_by_label("Ir para o fim").is_none());
        assert!(
            harness
                .query_by_label("Solte arquivos para enviar no chat")
                .is_none()
        );

        harness.input_mut().hovered_files.push(egui::HoveredFile {
            path: Some(PathBuf::from("teste.png")),
            mime: String::new(),
        });
        harness.run_steps(2);
        harness.get_by_label("Solte arquivos para enviar no chat");
        harness.input_mut().hovered_files.clear();
        harness.run_steps(2);
        assert!(
            harness
                .query_by_label("Solte arquivos para enviar no chat")
                .is_none()
        );

        let visible = harness.get_by_label("Linha 29 de conversa no chat").rect();
        harness
            .input_mut()
            .events
            .push(egui::Event::PointerMoved(visible.center()));
        harness.run_steps(1);
        harness.input_mut().events.push(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, 600.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers: egui::Modifiers::NONE,
        });
        harness.run_steps(3);

        harness.get_by_label("Ir para o fim").click();
        harness.run_steps(10);
        assert!(harness.query_by_label("Ir para o fim").is_none());
        let last = harness.get_by_label("Linha 29 de conversa no chat").rect();
        assert!(
            last.top().is_finite() && last.bottom() <= 360.0 && last.top() >= 0.0,
            "{last:?}"
        );
    }

    #[test]
    fn image_viewer_has_a_close_button_in_the_top_right_corner() {
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;

        let image = ImageViewer {
            id: "img-1".to_owned(),
            name: "print.png".to_owned(),
            size: 1024,
            path: std::path::PathBuf::from("missing-image.png"),
            outgoing: false,
            error: None,
        };
        let mut harness = Harness::builder()
            .with_size(egui::Vec2::new(800.0, 600.0))
            .with_accessibility_check(false)
            .with_context_setup(theme::install)
            .build_ui_state(
                |ui, actions: &mut Vec<UserAction>| {
                    let mut cache = ViewerImage::default();
                    actions.extend(viewer(ui.ctx(), Some(&image), &mut cache));
                },
                Vec::new(),
            );
        harness.run_steps(2);

        let close = harness.get_by_label("×").rect();
        let title = harness.get_by_label("print.png").rect();
        let bottom = harness.get_by_label("Fechar").rect();
        assert!(close.left() > title.right());
        assert!(close.bottom() < bottom.top());

        harness.get_by_label("×").click();
        harness.run_steps(2);
        assert!(harness.state().contains(&UserAction::CloseImageViewer));
    }
}
