//! Chat file transfers and the image viewer.

use crate::chat_images::{ChatImages, ThumbState, ViewerImage, fit_within};
use crate::format::{format_local_hhmm, format_size};
use crate::icons;
use crate::state::{ImageViewer, UserAction};
use crate::theme;
use crate::ui_model::{FileTransferView, ParticipantView, TransferStateView};
use eframe::egui::{self, CornerRadius, Margin, RichText, Stroke};

const THUMB_MAX: (f32, f32) = (240.0, 180.0);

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
                    if icons::icon_button(ui, 32.0, icons::close, false, "Fechar").clicked() {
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

pub(super) fn author_color(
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

pub(super) fn file_entry(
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
                    let probe = egui::Rect::from_min_size(
                        ui.cursor().min,
                        egui::vec2(THUMB_MAX.0.min(ui.available_width()).max(1.0), THUMB_MAX.1),
                    );
                    let visible = ui.is_rect_visible(probe);
                    let thumb = if !file.is_image {
                        Some(ThumbState::Failed)
                    } else if visible {
                        Some(images.texture(ui.ctx(), &file.id, path))
                    } else {
                        images.cached_texture(ui.ctx(), &file.id)
                    };
                    let show_caption = match thumb {
                        Some(ThumbState::Ready(texture)) => {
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
                        Some(ThumbState::Loading) => {
                            if visible {
                                ui.spinner();
                            } else {
                                ui.allocate_exact_size(
                                    egui::vec2(160.0, 90.0),
                                    egui::Sense::hover(),
                                );
                            }
                            true
                        }
                        None => {
                            ui.allocate_exact_size(egui::vec2(160.0, 90.0), egui::Sense::hover());
                            true
                        }
                        Some(ThumbState::Failed) => {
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
                        } else if ui.button("Salvar").clicked() {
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
