//! Admin section of the settings.

use super::people::people_section;
use super::webhooks::webhooks_section;
use super::*;
use crate::state::{AdminTab, room_display_title};

pub(super) fn admin_section(
    ui: &mut egui::Ui,
    can_admin: bool,
    admin: &mut AdminState,
    rooms: &[RoomSummary],
    actions: &mut Vec<UserAction>,
) {
    section_heading(ui, "Administração", true);

    if !can_admin {
        ui.weak("Entre em um servidor para usar as ferramentas de administrador.");
        return;
    }

    if admin.is_global_admin() {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = ROW_GAP;
            ui.label(RichText::new("Admin ativo").color(theme::ACCENT_TEXT));
            if ui.button("Sair do admin").clicked() {
                actions.push(UserAction::AdminLogout);
            }
        });
        ui.add_space(ROW_GAP);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = ROW_GAP;
            if ui
                .selectable_label(admin.tab == AdminTab::General, "Geral")
                .clicked()
            {
                actions.push(UserAction::SelectAdminTab(AdminTab::General));
            }
            if ui
                .selectable_label(admin.tab == AdminTab::People, "Pessoas")
                .clicked()
            {
                actions.push(UserAction::SelectAdminTab(AdminTab::People));
            }
        });
        ui.add_space(ROW_GAP);
        match admin.tab {
            AdminTab::General => {
                ui.label("Novo código de convite");
                ui.add_space(CONTROL_GAP);
                let invite_resp = ui.add(
                    egui::TextEdit::singleline(&mut admin.new_invite_input)
                        .desired_width(INVITE_INPUT_WIDTH)
                        .hint_text("Mínimo 8 caracteres"),
                );
                let invite_error = crate::state::invite_code_error(&admin.new_invite_input);
                ui.add_space(CONTROL_GAP);
                ui.horizontal(|ui| {
                    let rotate_btn =
                        ui.add_enabled(invite_error.is_none(), egui::Button::new("Trocar convite"));
                    let rotate_clicked = if let Some(hint) = &invite_error {
                        rotate_btn.on_disabled_hover_text(hint.as_str()).clicked()
                    } else {
                        rotate_btn.clicked()
                    };
                    let enter =
                        invite_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    if invite_error.is_none() && (rotate_clicked || enter) {
                        actions.push(UserAction::RequestRotateInvite);
                    }
                });
                webhooks_section(ui, admin, rooms, actions);
            }
            AdminTab::People => {
                people_section(ui, admin, rooms, actions);
            }
        }
    } else {
        if admin.active && !admin.moderated_rooms.is_empty() {
            let titles: Vec<&str> = admin
                .moderated_rooms
                .iter()
                .map(|id| room_display_title(rooms, id))
                .collect();
            ui.label(
                RichText::new(format!("Moderador em: {}", titles.join(", ")))
                    .color(theme::ACCENT_TEXT),
            );
            ui.add_space(ROW_GAP);
        }
        ui.label("Senha de administrador");
        ui.add_space(CONTROL_GAP);
        let pw_resp = ui.add_enabled(
            !admin.logging_in,
            egui::TextEdit::singleline(&mut admin.password_input)
                .password(true)
                .desired_width(COMBO_WIDTH),
        );
        ui.add_space(ROW_GAP);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = ROW_GAP;
            let enter = pw_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui
                .add_enabled(!admin.logging_in, egui::Button::new("Entrar como admin"))
                .clicked()
                || (!admin.logging_in && enter)
            {
                actions.push(UserAction::AdminLogin);
            }
            if admin.logging_in {
                ui.spinner();
            }
        });
    }

    let message = match (&admin.error, &admin.notice) {
        (Some(error), _) => Some((theme::ERROR, error)),
        (None, Some(notice)) => Some((theme::ACCENT_TEXT, notice)),
        (None, None) => None,
    };
    if let Some((color, text)) = message {
        ui.add_space(ROW_GAP);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = ROW_GAP;
            if ui.small_button("Fechar").clicked() {
                actions.push(UserAction::DismissAdminNotice);
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
            });
        });
    }
}

#[cfg(test)]
mod tests {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    use super::*;

    #[test]
    fn rotate_invite_disabled_below_min_length_and_long_banner_stays_within_bounds() {
        let admin = AdminState {
            active: true,
            is_global_admin: true,
            new_invite_input: "curta".to_owned(),
            error: Some(
                "Mensagem de erro muito longa que precisa quebrar de linha sem cortar o botão fechar na direita."
                    .to_owned(),
            ),
            ..AdminState::default()
        };
        let mut harness = Harness::builder()
            .with_size(egui::Vec2::new(420.0, 360.0))
            .with_accessibility_check(false)
            .with_context_setup(theme::install)
            .build_ui_state(
                |ui, (state, actions): &mut (AdminState, Vec<UserAction>)| {
                    admin_section(ui, true, state, &[], actions);
                },
                (admin, Vec::new()),
            );
        harness.run_steps(2);

        let rotate = harness.get_by_label("Trocar convite");
        rotate.click();
        harness.run_steps(1);
        assert!(harness.state().1.is_empty());

        let close_rect = harness.get_by_label("Fechar").rect();
        assert!(close_rect.right() <= 420.0);

        harness.state_mut().0.new_invite_input = "codigo-valido-123".to_owned();
        harness.run_steps(2);
        harness.get_by_label("Trocar convite").click();
        harness.run_steps(1);
        assert_eq!(harness.state().1, vec![UserAction::RequestRotateInvite]);
    }

    #[test]
    fn admin_people_tab_manages_roles_ticket_and_unlinking_while_hiding_password_field() {
        let rooms = vec![
            RoomSummary {
                name: "geral".to_owned(),
                title: "Geral".to_owned(),
                ..RoomSummary::default()
            },
            RoomSummary {
                name: "vip".to_owned(),
                title: "VIP".to_owned(),
                locked: true,
                ..RoomSummary::default()
            },
        ];
        let mut admin = AdminState {
            active: true,
            is_global_admin: true,
            tab: AdminTab::People,
            ..AdminState::default()
        };
        admin.people.users = vec![zenha_protocol::AdminUser {
            user_id: "u-ana".to_owned(),
            last_name: "Ana".to_owned(),
            last_used_unix_ms: Some(1_712_000_000_000),
            device_count: 2,
            is_admin: false,
            moderated_rooms: vec!["geral".to_owned()],
            member_rooms: Vec::new(),
        }];
        admin.people.expanded_user = Some("u-ana".to_owned());
        admin.people.created_ticket = Some(crate::state::CreatedTicketNotice {
            user_id: "u-ana".to_owned(),
            user_name: "Ana".to_owned(),
            code: crate::state::SecretText("TKT01-ZENHA-23456-789AB".to_owned()),
            expires_at_unix_ms: 1_712_086_400_000,
        });

        let mut harness =
            Harness::builder()
                .with_size(egui::Vec2::new(560.0, 640.0))
                .with_accessibility_check(false)
                .with_context_setup(theme::install)
                .build_ui_state(
                    |ui,
                     (state, rooms, actions): &mut (
                        AdminState,
                        Vec<RoomSummary>,
                        Vec<UserAction>,
                    )| {
                        admin_section(ui, true, state, rooms, actions);
                    },
                    (admin, rooms, Vec::new()),
                );
        harness.run_steps(2);

        // Password login is hidden when already global admin.
        assert!(harness.query_by_label("Senha de administrador").is_none());
        assert!(harness.query_by_label("Pessoas").is_some());
        assert!(harness.query_by_label("Ana").is_some());
        assert!(harness.query_by_label("TKT01-ZENHA-23456-789AB").is_some());
        assert!(
            harness
                .query_by_label(
                    "Este código vale por 24 horas, serve uma única vez e não aparece de novo."
                )
                .is_some()
        );

        // Toggle Mod on VIP (second "Mod" checkbox) and Membro on VIP (second "Membro" checkbox).
        harness
            .query_all_by_role_and_label(egui::accesskit::Role::CheckBox, "Mod")
            .nth(1)
            .expect("VIP Mod checkbox")
            .click();
        harness.run_steps(2);
        assert!(
            harness
                .state()
                .2
                .contains(&UserAction::ToggleRoomModerator {
                    room: "vip".to_owned(),
                    user_id: "u-ana".to_owned(),
                    enable: true,
                })
        );

        harness
            .query_all_by_role_and_label(egui::accesskit::Role::CheckBox, "Membro")
            .nth(1)
            .expect("VIP Membro checkbox")
            .click();
        harness.run_steps(2);
        assert!(harness.state().2.contains(&UserAction::ToggleRoomMember {
            room: "vip".to_owned(),
            user_id: "u-ana".to_owned(),
            enable: true,
        }));

        harness.get_by_label("Gerar código de acesso").click();
        harness.run_steps(2);
        assert!(
            harness
                .state()
                .2
                .contains(&UserAction::CreateRecoveryTicket("u-ana".to_owned()))
        );

        harness.get_by_label("Desvincular PCs").click();
        harness.run_steps(2);
        assert!(
            harness
                .state()
                .2
                .contains(&UserAction::OpenUnlinkUserDevices("u-ana".to_owned()))
        );
    }

    #[test]
    fn room_moderator_sees_assigned_rooms_badge_without_global_admin_tools() {
        let rooms = vec![RoomSummary {
            name: "geral".to_owned(),
            title: "Geral".to_owned(),
            ..RoomSummary::default()
        }];
        let admin = AdminState {
            active: true,
            is_global_admin: false,
            moderated_rooms: vec!["geral".to_owned()],
            ..AdminState::default()
        };
        let mut harness =
            Harness::builder()
                .with_size(egui::Vec2::new(480.0, 320.0))
                .with_accessibility_check(false)
                .with_context_setup(theme::install)
                .build_ui_state(
                    |ui,
                     (state, rooms, actions): &mut (
                        AdminState,
                        Vec<RoomSummary>,
                        Vec<UserAction>,
                    )| {
                        admin_section(ui, true, state, rooms, actions);
                    },
                    (admin, rooms, Vec::new()),
                );
        harness.run_steps(2);

        assert!(harness.query_by_label("Moderador em: Geral").is_some());
        assert!(harness.query_by_label("Pessoas").is_none());
        assert!(harness.query_by_label("Trocar convite").is_none());
        assert!(harness.query_by_label("Webhooks").is_none());
    }
}
