//! "Pessoas" tab of the global admin settings: users, room roles, recovery tickets and device unlinking.

use std::time::{Duration, Instant};

use eframe::egui::{self, CornerRadius, Margin, RichText, Stroke};
use zenha_protocol::{AdminUser, RoomSummary};

use super::{CONTROL_GAP, ROW_GAP};
use crate::format::format_local_last_used;
use crate::state::{AdminState, CreatedTicketNotice, UserAction, room_display_title};
use crate::theme;

const COPY_FEEDBACK_DURATION: Duration = Duration::from_secs(2);

pub(super) fn people_section(
    ui: &mut egui::Ui,
    admin: &mut AdminState,
    rooms: &[RoomSummary],
    actions: &mut Vec<UserAction>,
) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = ROW_GAP;
        ui.label(RichText::new("Contas registradas").font(theme::semibold(14.0)));
        if ui
            .add_enabled(!admin.people.loading, egui::Button::new("Atualizar"))
            .clicked()
        {
            actions.push(UserAction::RefreshAdminUsers);
        }
        if admin.people.loading {
            ui.spinner();
        }
    });
    ui.add_space(ROW_GAP);

    if let Some(ticket) = &admin.people.created_ticket {
        ticket_box(ui, ticket, actions);
        ui.add_space(ROW_GAP);
    }

    if admin.people.users.is_empty() {
        if admin.people.loading {
            ui.weak("Carregando pessoas…");
        } else {
            ui.weak("Nenhuma conta registrada ainda.");
        }
        return;
    }

    let expanded_id = admin.people.expanded_user.clone();
    for user in &admin.people.users {
        let is_expanded = expanded_id.as_deref() == Some(user.user_id.as_str());
        user_card(ui, user, rooms, is_expanded, actions);
        ui.add_space(ROW_GAP);
    }
}

fn ticket_box(ui: &mut egui::Ui, ticket: &CreatedTicketNotice, actions: &mut Vec<UserAction>) {
    egui::Frame::new()
        .fill(theme::CONTROL)
        .stroke(Stroke::new(1.0, theme::ACCENT))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(10))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.label(
                RichText::new(format!("Código de acesso para {}", ticket.user_name))
                    .font(theme::semibold(13.0))
                    .color(theme::ACCENT_TEXT),
            );
            ui.add_space(CONTROL_GAP);
            ui.label(
                RichText::new(&ticket.code.0)
                    .monospace()
                    .size(16.0)
                    .color(theme::TEXT),
            );
            ui.add_space(CONTROL_GAP);
            ui.colored_label(
                theme::STATUS_PENDING,
                "Este código vale por 24 horas, serve uma única vez e não aparece de novo.",
            );
            ui.add_space(CONTROL_GAP);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = ROW_GAP;
                let copy_id = ui.make_persistent_id(("created_ticket_copied", &ticket.code.0));
                let copied_at = ui.ctx().data(|d| d.get_temp::<Instant>(copy_id));
                let copied = copied_at.is_some_and(|at| {
                    let elapsed = at.elapsed();
                    if elapsed < COPY_FEEDBACK_DURATION {
                        ui.ctx()
                            .request_repaint_after(COPY_FEEDBACK_DURATION - elapsed);
                        true
                    } else {
                        false
                    }
                });
                let label = if copied { "Copiado!" } else { "Copiar" };
                if theme::accent_button_ui(ui, label).clicked() {
                    ui.ctx().copy_text(ticket.code.0.clone());
                    ui.ctx()
                        .data_mut(|d| d.insert_temp(copy_id, Instant::now()));
                    ui.ctx().request_repaint_after(COPY_FEEDBACK_DURATION);
                }
                if ui.button("Fechar").clicked() {
                    actions.push(UserAction::DismissRecoveryTicket);
                }
            });
        });
}

fn user_card(
    ui: &mut egui::Ui,
    user: &AdminUser,
    rooms: &[RoomSummary],
    expanded: bool,
    actions: &mut Vec<UserAction>,
) {
    let display_name = if user.last_name.is_empty() {
        user.user_id.as_str()
    } else {
        user.last_name.as_str()
    };
    let devices_label = match user.device_count {
        0 => "0 PCs".to_owned(),
        1 => "1 PC".to_owned(),
        n => format!("{n} PCs"),
    };
    let last_used = format_local_last_used(user.last_used_unix_ms);

    ui.push_id(("admin_user", &user.user_id), |ui| {
        egui::Frame::new()
            .fill(theme::PANEL_DARK)
            .stroke(Stroke::new(1.0, theme::BORDER))
            .corner_radius(CornerRadius::same(8))
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = ROW_GAP;
                    ui.label(RichText::new(display_name).font(theme::semibold(13.5)));
                    if user.is_admin {
                        role_badge(ui, "Admin", theme::ACCENT_TEXT);
                    }
                    if !user.moderated_rooms.is_empty() {
                        let room_names: Vec<&str> = user
                            .moderated_rooms
                            .iter()
                            .map(|id| room_display_title(rooms, id))
                            .collect();
                        role_badge(
                            ui,
                            &format!("Mod: {}", room_names.join(", ")),
                            theme::STATUS_PENDING,
                        );
                    }
                    if !user.member_rooms.is_empty() {
                        let room_names: Vec<&str> = user
                            .member_rooms
                            .iter()
                            .map(|id| room_display_title(rooms, id))
                            .collect();
                        role_badge(
                            ui,
                            &format!("Membro: {}", room_names.join(", ")),
                            theme::TEXT_SECONDARY,
                        );
                    }
                });
                ui.add_space(2.0);
                ui.small(
                    RichText::new(format!("Último uso: {last_used} · {devices_label}"))
                        .color(theme::TEXT_WEAK),
                );
                ui.add_space(6.0);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = ROW_GAP;
                    let rooms_label = if expanded { "Ocultar salas" } else { "Salas" };
                    if ui.small_button(rooms_label).clicked() {
                        actions.push(UserAction::ToggleExpandAdminUser(user.user_id.clone()));
                    }
                    if ui.small_button("Gerar código de acesso").clicked() {
                        actions.push(UserAction::CreateRecoveryTicket(user.user_id.clone()));
                    }
                    if ui
                        .add_enabled(
                            user.device_count > 0,
                            egui::Button::new("Desvincular PCs").small(),
                        )
                        .clicked()
                    {
                        actions.push(UserAction::OpenUnlinkUserDevices(user.user_id.clone()));
                    }
                });
                if expanded {
                    ui.add_space(6.0);
                    ui.separator();
                    ui.add_space(4.0);
                    if rooms.is_empty() {
                        ui.weak("Nenhuma sala disponível.");
                    }
                    for room in rooms {
                        ui.push_id(("user_room", &room.name), |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 12.0;
                                let label = if room.locked {
                                    format!("{} (privada)", room.display_title())
                                } else {
                                    room.display_title().to_owned()
                                };
                                ui.label(RichText::new(label).size(12.5));
                                ui.allocate_ui_with_layout(
                                    egui::vec2(ui.available_width(), ui.spacing().interact_size.y),
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let mut is_member =
                                            user.member_rooms.iter().any(|r| r == &room.name);
                                        if ui.checkbox(&mut is_member, "Membro").changed() {
                                            actions.push(UserAction::ToggleRoomMember {
                                                room: room.name.clone(),
                                                user_id: user.user_id.clone(),
                                                enable: is_member,
                                            });
                                        }
                                        let mut is_mod =
                                            user.moderated_rooms.iter().any(|r| r == &room.name);
                                        if ui.checkbox(&mut is_mod, "Mod").changed() {
                                            actions.push(UserAction::ToggleRoomModerator {
                                                room: room.name.clone(),
                                                user_id: user.user_id.clone(),
                                                enable: is_mod,
                                            });
                                        }
                                    },
                                );
                            });
                        });
                    }
                }
            });
    });
}

fn role_badge(ui: &mut egui::Ui, label: &str, color: egui::Color32) {
    egui::Frame::new()
        .fill(theme::CONTROL)
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(label).size(11.5).color(color));
        });
}
