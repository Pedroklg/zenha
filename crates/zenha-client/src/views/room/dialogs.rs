//! Room dialogs: password, administration and update confirmation.

use eframe::egui::{self, CornerRadius, Margin, RichText, Stroke};
use zenha_protocol::{MAX_ROOM_PASSWORD_LEN, MAX_ROOM_TITLE_LEN, RoomSummary};

use crate::state::{
    AdminDialog, RecoveryCodeDialog, RoomPasswordDialog, UserAction, parent_options,
};
use crate::theme;

pub fn room_password_dialog(
    ctx: &egui::Context,
    dialog: &mut Option<RoomPasswordDialog>,
) -> Vec<UserAction> {
    let Some(current) = dialog.as_mut() else {
        return Vec::new();
    };
    let mut actions = Vec::new();
    let frame = egui::Frame::window(&ctx.global_style())
        .fill(theme::PANEL)
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(18));
    let modal = egui::Modal::new(egui::Id::unique("room_password_dialog"))
        .backdrop_color(egui::Color32::from_black_alpha(180))
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_min_width(320.0);
            ui.set_max_width(400.0);
            ui.label(
                RichText::new("Sala com senha")
                    .font(theme::display(18.0))
                    .color(theme::TEXT),
            );
            ui.add_space(8.0);
            ui.label(
                RichText::new(format!(
                    "Digite a senha para entrar em \"{}\".",
                    current.title
                ))
                .color(theme::TEXT_SECONDARY),
            );
            ui.add_space(10.0);
            let input = ui.add_enabled(
                !current.busy,
                egui::TextEdit::singleline(&mut current.password.0)
                    .password(true)
                    .char_limit(MAX_ROOM_PASSWORD_LEN)
                    .desired_width(f32::INFINITY)
                    .hint_text("Senha da sala"),
            );
            let enter = input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if !enter && ui.ctx().memory(|m| m.focused().is_none()) {
                input.request_focus();
            }
            if let Some(err) = &current.error {
                ui.add_space(6.0);
                ui.colored_label(theme::ERROR, err);
            }
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                let label = if current.busy {
                    "Entrando…"
                } else {
                    "Entrar"
                };
                let confirm = theme::add_accent(ui, !current.busy, theme::accent_button(label));
                if confirm.clicked() || enter {
                    actions.push(UserAction::SubmitRoomPassword);
                }
                if ui.button("Cancelar").clicked() {
                    actions.push(UserAction::CancelRoomPassword);
                }
            });
        });
    if modal.should_close() {
        actions.push(UserAction::CancelRoomPassword);
    }
    actions
}

pub fn admin_dialog(
    ctx: &egui::Context,
    dialog: &mut Option<AdminDialog>,
    rooms: &[RoomSummary],
) -> Vec<UserAction> {
    let Some(current) = dialog.as_mut() else {
        return Vec::new();
    };
    let mut actions = Vec::new();
    let frame = egui::Frame::window(&ctx.global_style())
        .fill(theme::PANEL)
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(18));

    let modal = egui::Modal::new(egui::Id::unique("admin_dialog"))
        .backdrop_color(egui::Color32::from_black_alpha(180))
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_min_width(320.0);
            ui.set_max_width(400.0);
            match current {
                AdminDialog::CreateRoom {
                    title,
                    password,
                    parent,
                    error,
                } => {
                    room_edit_dialog_ui(
                        ui,
                        ("Nova sala", "Criar"),
                        RoomEditFields {
                            title,
                            password: &mut password.0,
                            remove_password: None,
                            parent,
                            parents: parent_options(rooms, None),
                        },
                        error.as_deref(),
                        &mut actions,
                    );
                }
                AdminDialog::EditRoom {
                    id,
                    title,
                    password,
                    remove_password,
                    locked,
                    parent,
                    error,
                    ..
                } => {
                    room_edit_dialog_ui(
                        ui,
                        ("Editar sala", "Salvar"),
                        RoomEditFields {
                            title,
                            password: &mut password.0,
                            remove_password: locked.then_some(remove_password),
                            parent,
                            parents: parent_options(rooms, Some(id)),
                        },
                        error.as_deref(),
                        &mut actions,
                    );
                }
                AdminDialog::DeleteRoom { title, .. } => {
                    confirm_danger_dialog_ui(
                        ui,
                        "Apagar sala",
                        &format!(
                            "Apagar a sala \"{title}\"? Todos os participantes serão removidos dela."
                        ),
                        "Apagar",
                        &mut actions,
                    );
                }
                AdminDialog::KickParticipant { room, name, .. } => {
                    let room_title = crate::state::room_display_title(rooms, room);
                    confirm_danger_dialog_ui(
                        ui,
                        "Remover participante",
                        &format!("Remover \"{name}\" da sala \"{room_title}\"?"),
                        "Remover",
                        &mut actions,
                    );
                }
                AdminDialog::RevokeWebhook { name, .. } => {
                    confirm_danger_dialog_ui(
                        ui,
                        "Revogar webhook",
                        &format!(
                            "Revogar o webhook \"{name}\"? A integração deixa de funcionar e a URL antiga para de valer."
                        ),
                        "Revogar",
                        &mut actions,
                    );
                }
                AdminDialog::UnlinkUserDevices { name, .. } => {
                    confirm_danger_dialog_ui(
                        ui,
                        "Desvincular PCs",
                        &format!(
                            "Desvincular todos os PCs de \"{name}\"? O código de recuperação dela também deixa de valer. Depois, gere um código de acesso para ela entrar de novo."
                        ),
                        "Desvincular",
                        &mut actions,
                    );
                }
            }
        });

    if modal.should_close() {
        actions.push(UserAction::CancelAdminDialog);
    }
    actions
}

pub fn update_confirm_dialog(ctx: &egui::Context, confirming: bool) -> Vec<UserAction> {
    if !confirming {
        return Vec::new();
    }
    let mut actions = Vec::new();
    let frame = egui::Frame::window(&ctx.global_style())
        .fill(theme::PANEL)
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(18));

    let modal = egui::Modal::new(egui::Id::unique("update_confirm_dialog"))
        .backdrop_color(egui::Color32::from_black_alpha(180))
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_min_width(320.0);
            ui.set_max_width(400.0);
            ui.label(
                RichText::new("Atualizar Zenha")
                    .font(theme::display(18.0))
                    .color(theme::TEXT),
            );
            ui.add_space(8.0);
            ui.label(
                RichText::new("Atualizar agora? Você vai sair da sala.")
                    .color(theme::TEXT_SECONDARY),
            );
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                if theme::accent_button_ui(ui, "Atualizar").clicked() {
                    actions.push(UserAction::ConfirmUpdate);
                }
                if ui.button("Cancelar").clicked() {
                    actions.push(UserAction::CancelUpdateConfirm);
                }
            });
        });

    if modal.should_close() {
        actions.push(UserAction::CancelUpdateConfirm);
    }
    actions
}

pub fn recovery_code_dialog(
    ctx: &egui::Context,
    dialog: &mut Option<RecoveryCodeDialog>,
) -> Vec<UserAction> {
    let Some(current) = dialog.as_mut() else {
        return Vec::new();
    };
    let mut actions = Vec::new();
    let frame = egui::Frame::window(&ctx.global_style())
        .fill(theme::PANEL)
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::same(20));

    // Deliberately ignores Esc and backdrop clicks: the user must confirm saving the code.
    let _modal = egui::Modal::new(egui::Id::unique("recovery_code_dialog"))
        .backdrop_color(egui::Color32::from_black_alpha(195))
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_min_width(360.0);
            ui.set_max_width(440.0);
            let title = if current.rotated {
                "Guarde seu novo código de recuperação"
            } else {
                "Guarde seu código de recuperação"
            };
            ui.label(
                RichText::new(title)
                    .font(theme::display(19.0))
                    .color(theme::TEXT),
            );
            ui.add_space(8.0);
            ui.add(
                egui::Label::new(
                    RichText::new(
                        "Este código serve para entrar na sua conta em outro PC ou depois de formatar. Ele só aparece esta vez.",
                    )
                    .color(theme::TEXT_SECONDARY),
                )
                .wrap(),
            );
            ui.add_space(12.0);
            egui::Frame::new()
                .fill(theme::PANEL_DARK)
                .stroke(Stroke::new(1.0, theme::ACCENT))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(14, 12))
                .show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.vertical_centered(|ui| {
                        ui.label(
                            RichText::new(&current.code.0)
                                .monospace()
                                .size(20.0)
                                .color(theme::TEXT),
                        );
                    });
                });
            ui.add_space(10.0);
            let copy_label = if current.copied {
                "Copiado!"
            } else {
                "Copiar"
            };
            if ui.button(copy_label).clicked() {
                ui.ctx().copy_text(current.code.0.clone());
                actions.push(UserAction::CopyRecoveryCode);
            }
            ui.add_space(12.0);
            ui.checkbox(
                &mut current.confirmed,
                "Anotei ou salvei este código em um lugar seguro",
            );
            ui.add_space(12.0);
            let confirm = theme::add_accent(ui, current.confirmed, theme::accent_button("Já guardei"));
            if confirm.clicked() && current.confirmed {
                actions.push(UserAction::ConfirmRecoveryCodeSaved);
            }
        });
    actions
}

struct RoomEditFields<'a> {
    title: &'a mut String,
    password: &'a mut String,
    /// `Some` when the room already has a password and it can be removed.
    remove_password: Option<&'a mut bool>,
    parent: &'a mut Option<String>,
    parents: Vec<&'a RoomSummary>,
}

fn room_edit_dialog_ui(
    ui: &mut egui::Ui,
    (heading, confirm_label): (&str, &str),
    fields: RoomEditFields<'_>,
    error: Option<&str>,
    actions: &mut Vec<UserAction>,
) {
    let RoomEditFields {
        title,
        password,
        remove_password,
        parent,
        parents,
    } = fields;
    ui.label(
        RichText::new(heading)
            .font(theme::display(18.0))
            .color(theme::TEXT),
    );
    ui.add_space(10.0);
    let input = ui.add(
        egui::TextEdit::singleline(title)
            .char_limit(MAX_ROOM_TITLE_LEN)
            .desired_width(f32::INFINITY)
            .hint_text("Nome da sala"),
    );
    let title_enter = input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    if !title_enter && ui.ctx().memory(|m| m.focused().is_none()) {
        input.request_focus();
    }
    ui.add_space(10.0);
    let has_password = remove_password.is_some();
    let removing = remove_password.as_deref().copied().unwrap_or(false);
    let hint = if has_password {
        "Nova senha (vazio mantém a atual)"
    } else {
        "Senha (vazio = sala pública)"
    };
    let password_input = ui.add_enabled(
        !removing,
        egui::TextEdit::singleline(password)
            .password(true)
            .char_limit(MAX_ROOM_PASSWORD_LEN)
            .desired_width(f32::INFINITY)
            .hint_text(hint),
    );
    if let Some(remove) = remove_password {
        ui.checkbox(remove, "Remover a senha");
    }
    if !parents.is_empty() || parent.is_some() {
        ui.add_space(10.0);
        let selected = parent.as_deref().map_or("Nenhuma", |id| {
            parents
                .iter()
                .find(|r| r.name == id)
                .map_or(id, |r| r.display_title())
        });
        egui::ComboBox::from_label("Sala-mãe")
            .selected_text(selected.to_owned())
            .show_ui(ui, |ui| {
                ui.selectable_value(parent, None, "Nenhuma");
                for room in &parents {
                    ui.selectable_value(parent, Some(room.name.clone()), room.display_title());
                }
            });
    }
    if let Some(err) = error {
        ui.add_space(6.0);
        ui.colored_label(theme::ERROR, err);
    }
    ui.add_space(14.0);
    ui.horizontal(|ui| {
        let enter = title_enter
            || (password_input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)));
        if theme::accent_button_ui(ui, confirm_label).clicked() || enter {
            actions.push(UserAction::ConfirmAdminDialog);
        }
        if ui.button("Cancelar").clicked() {
            actions.push(UserAction::CancelAdminDialog);
        }
    });
}

fn confirm_danger_dialog_ui(
    ui: &mut egui::Ui,
    heading: &str,
    body: &str,
    confirm_label: &str,
    actions: &mut Vec<UserAction>,
) {
    ui.label(
        RichText::new(heading)
            .font(theme::display(18.0))
            .color(theme::TEXT),
    );
    ui.add_space(8.0);
    ui.label(RichText::new(body).color(theme::TEXT_SECONDARY));
    ui.add_space(14.0);
    ui.horizontal(|ui| {
        if theme::danger_button(ui, confirm_label).clicked() {
            actions.push(UserAction::ConfirmAdminDialog);
        }
        if ui.button("Cancelar").clicked() {
            actions.push(UserAction::CancelAdminDialog);
        }
    });
}

#[cfg(test)]
mod password_dialog_tests {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    use super::*;
    use crate::state::SecretText;

    #[test]
    fn enter_in_the_room_password_field_submits() {
        let dialog = RoomPasswordDialog {
            room: "geral".to_owned(),
            title: "geral".to_owned(),
            password: SecretText(String::new()),
            error: None,
            busy: false,
        };
        let mut harness = Harness::builder().build_ui_state(
            |ui, state: &mut (Option<RoomPasswordDialog>, Vec<UserAction>)| {
                theme::install(ui.ctx());
                let actions = room_password_dialog(ui.ctx(), &mut state.0);
                state.1.extend(actions);
            },
            (Some(dialog), Vec::new()),
        );
        harness.run_steps(2);
        harness
            .get_by_role(egui::accesskit::Role::PasswordInput)
            .type_text("abc");
        harness.run_steps(2);
        harness.key_press(egui::Key::Enter);
        harness.run_steps(2);
        assert!(
            harness.state().1.contains(&UserAction::SubmitRoomPassword),
            "{:?}",
            harness.state().1
        );
    }

    #[test]
    fn danger_confirmation_dialog_confirms_and_cancels() {
        let dialog = AdminDialog::DeleteRoom {
            id: "vip".to_owned(),
            title: "VIP".to_owned(),
        };
        let mut harness = Harness::builder().build_ui_state(
            |ui, state: &mut (Option<AdminDialog>, Vec<UserAction>)| {
                theme::install(ui.ctx());
                let actions = admin_dialog(ui.ctx(), &mut state.0, &[]);
                state.1.extend(actions);
            },
            (Some(dialog), Vec::new()),
        );
        harness.run_steps(2);

        harness.get_by_label("Apagar").click();
        harness.run_steps(2);
        assert!(harness.state().1.contains(&UserAction::ConfirmAdminDialog));
    }

    #[test]
    fn recovery_code_modal_requires_checkbox_before_confirming_and_ignores_escape() {
        let dialog = RecoveryCodeDialog {
            code: SecretText("ABCD2-EFGH3-JKMN4-PQRST".to_owned()),
            copied: false,
            confirmed: false,
            rotated: false,
        };
        let mut harness = Harness::builder()
            .with_size(egui::Vec2::new(640.0, 480.0))
            .with_accessibility_check(false)
            .with_context_setup(theme::install)
            .build_ui_state(
                |ui, state: &mut (Option<RecoveryCodeDialog>, Vec<UserAction>)| {
                    let actions = recovery_code_dialog(ui.ctx(), &mut state.0);
                    state.1.extend(actions);
                },
                (Some(dialog), Vec::new()),
            );
        harness.run_steps(2);

        assert!(harness.query_by_label("ABCD2-EFGH3-JKMN4-PQRST").is_some());

        // Copy button emits CopyRecoveryCode and reflects copied feedback.
        harness.get_by_label("Copiar").click();
        harness.run_steps(2);
        assert!(harness.state().1.contains(&UserAction::CopyRecoveryCode));
        if let Some(dialog) = &mut harness.state_mut().0 {
            dialog.copied = true;
        }
        harness.run_steps(2);
        assert!(harness.query_by_label("Copiado!").is_some());

        // Escape and clicking "Já guardei" while unchecked do not emit confirmation.
        harness.key_press(egui::Key::Escape);
        harness.run_steps(2);
        harness.get_by_label("Já guardei").click();
        harness.run_steps(2);
        assert!(
            !harness
                .state()
                .1
                .contains(&UserAction::ConfirmRecoveryCodeSaved)
        );

        // Checking confirmation enables "Já guardei" and emits ConfirmRecoveryCodeSaved.
        harness
            .get_by_label("Anotei ou salvei este código em um lugar seguro")
            .click();
        harness.run_steps(2);
        assert!(harness.state().0.as_ref().is_some_and(|d| d.confirmed));

        harness.get_by_label("Já guardei").click();
        harness.run_steps(2);
        assert!(
            harness
                .state()
                .1
                .contains(&UserAction::ConfirmRecoveryCodeSaved)
        );
    }
}
