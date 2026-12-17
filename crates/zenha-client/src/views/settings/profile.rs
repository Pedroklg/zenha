//! Display name, avatar and account recovery controls.

use super::*;
use zenha_protocol::MAX_RECOVERY_CODE_INPUT_LEN;

const AVATAR_PREVIEW_SIZE: f32 = 48.0;
const UNLINK_WARNING: &str = "Esse dispositivo não entra mais na conta e um novo código de recuperação será gerado. Se ele estiver em uma chamada, pode continuar nela até sair.";

pub(super) fn profile_tab(
    ui: &mut egui::Ui,
    view: &mut SettingsView<'_>,
    actions: &mut Vec<UserAction>,
) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("Nome:").color(theme::TEXT_SECONDARY));
        let response = ui.add(egui::TextEdit::singleline(view.name_draft).desired_width(200.0));
        let enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let save = ui.add_enabled(view.can_save_name, egui::Button::new("Salvar nome"));
        if view.can_save_name && (save.clicked() || enter) {
            actions.push(UserAction::SaveDisplayName);
        }
    });
    if let Some(error) = &view.name_error {
        ui.small(RichText::new(error).color(theme::ERROR));
    }
    ui.add_space(ROW_GAP);
    avatar_row(ui, view, actions);
    account_section(
        ui,
        view.can_admin,
        view.has_device_secret,
        view.account,
        actions,
    );
}

fn account_section(
    ui: &mut egui::Ui,
    can_use: bool,
    has_device_secret: bool,
    account: &mut AccountState,
    actions: &mut Vec<UserAction>,
) {
    section_heading(ui, "Conta", true);
    if !can_use {
        ui.weak("Entre em um servidor para gerenciar sua conta.");
        return;
    }
    let status = if has_device_secret {
        "Este PC está vinculado à sua conta."
    } else {
        "Este PC ainda não está vinculado a uma conta."
    };
    ui.label(RichText::new(status).color(theme::TEXT_SECONDARY));
    ui.add_space(ROW_GAP);

    if has_device_secret {
        device_controls(ui, account, actions);
    }
    ui.label("Usar código de recuperação");
    ui.add_space(CONTROL_GAP);
    let rec_resp = ui.add_enabled(
        !account.busy,
        egui::TextEdit::singleline(&mut account.recovery_input)
            .password(true)
            .char_limit(MAX_RECOVERY_CODE_INPUT_LEN)
            .desired_width(COMBO_WIDTH)
            .hint_text("XXXXX-XXXXX-XXXXX-XXXXX"),
    );
    let enter = rec_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    ui.add_space(CONTROL_GAP);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = ROW_GAP;
        let can_submit = !account.busy && !account.recovery_input.trim().is_empty();
        if ui
            .add_enabled(can_submit, egui::Button::new("Usar código de recuperação"))
            .clicked()
            || (can_submit && enter)
        {
            actions.push(UserAction::SubmitRecoveryCode);
        }
        if account.busy {
            ui.spinner();
        }
    });

    ui.add_space(GROUP_GAP);
    let rotate_btn = ui.add_enabled(
        has_device_secret && !account.busy,
        egui::Button::new("Gerar novo código"),
    );
    if rotate_btn.clicked() {
        actions.push(UserAction::RequestRotateRecoveryCode);
    }
    ui.add_space(CONTROL_GAP);
    ui.small(
        RichText::new("Ao gerar um novo código, o anterior deixa de valer imediatamente.")
            .color(theme::TEXT_WEAK),
    );

    let message = match (&account.error, &account.notice) {
        (Some(error), _) => Some((theme::ERROR, error)),
        (None, Some(notice)) => Some((theme::ACCENT_TEXT, notice)),
        (None, None) => None,
    };
    if let Some((color, text)) = message {
        ui.add_space(ROW_GAP);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = ROW_GAP;
            if ui.small_button("Fechar").clicked() {
                actions.push(UserAction::DismissAccountNotice);
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
            });
        });
    }
}

fn can_remove_avatar(version: Option<&str>) -> bool {
    version.is_some()
}

fn avatar_row(ui: &mut egui::Ui, view: &SettingsView<'_>, actions: &mut Vec<UserAction>) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = ROW_GAP;
        ui.label(RichText::new("Foto:").color(theme::TEXT_SECONDARY));
        theme::avatar(
            ui,
            AVATAR_PREVIEW_SIZE,
            view.avatar_identity,
            view.name_draft.as_str(),
            view.avatar_version,
        );
        if ui.button("Escolher foto").clicked() {
            actions.push(UserAction::PickAvatar);
        }
        let remove = ui.add_enabled(
            can_remove_avatar(view.avatar_version),
            egui::Button::new("Remover foto"),
        );
        if remove.clicked() {
            actions.push(UserAction::RemoveAvatar);
        }
    });
    if let Some(notice) = view.avatar_notice {
        ui.small(RichText::new(notice).color(theme::ERROR));
    }
}

fn device_controls(ui: &mut egui::Ui, a: &mut AccountState, actions: &mut Vec<UserAction>) {
    ui.add_enabled_ui(!a.busy, |ui| {
        ui.horizontal_wrapped(|ui| {
            if a.revealed
                && let Some(code) = &a.cached_code
            {
                ui.monospace(&code.0);
                if ui.button("Copiar").clicked() {
                    ui.ctx().copy_text(code.0.clone());
                }
                if ui.button("Ocultar").clicked() {
                    a.revealed = false;
                }
            } else if ui.button("Mostrar código de recuperação").clicked() {
                actions.push(UserAction::ManageDevices {
                    reveal: true,
                    unlink: None,
                });
            }
            if ui.button("Dispositivos vinculados").clicked() {
                actions.push(UserAction::ManageDevices {
                    reveal: false,
                    unlink: None,
                });
            }
        });
        if let Some(devices) = &a.devices {
            for d in devices {
                ui.horizontal_wrapped(|ui| {
                    let used = crate::format::format_local_last_used(Some(d.last_used_unix_ms));
                    let id = d.id.chars().take(6).collect::<String>();
                    ui.label(format!("{} · {id} · {used}", d.last_name));
                    if d.current {
                        ui.weak("Este PC");
                    } else if ui.button("Desvincular").clicked() {
                        a.confirm_unlink = Some(d.id.clone());
                    }
                });
                if a.confirm_unlink.as_ref() == Some(&d.id) {
                    ui.weak(UNLINK_WARNING);
                    ui.horizontal(|ui| {
                        if ui.button("Cancelar").clicked() {
                            a.confirm_unlink = None;
                        }
                        if ui.button("Confirmar desvinculação").clicked() {
                            actions.push(UserAction::ManageDevices {
                                reveal: false,
                                unlink: Some(d.id.clone()),
                            });
                        }
                    });
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remove_avatar_is_enabled_only_with_a_photo() {
        assert!(!can_remove_avatar(None));
        assert!(can_remove_avatar(Some("0123456789abcdef")));
    }

    #[test]
    fn unlinking_another_device_needs_confirmation() {
        use egui_kittest::{Harness, kittest::Queryable as _};

        let device = |id: &str, current| zenha_protocol::LinkedDevice {
            id: id.to_owned(),
            current,
            last_name: "Ana".to_owned(),
            last_used_unix_ms: 1_712_000_000_000,
        };
        let account = AccountState {
            devices: Some(vec![device("a1b2c3", true), device("d4e5f6", false)]),
            ..AccountState::default()
        };
        let mut harness = Harness::builder()
            .with_size(egui::Vec2::new(560.0, 640.0))
            .with_accessibility_check(false)
            .with_context_setup(theme::install)
            .build_ui_state(
                |ui, state: &mut (AccountState, Vec<UserAction>)| {
                    device_controls(ui, &mut state.0, &mut state.1);
                },
                (account, Vec::new()),
            );
        harness.run_steps(2);
        assert!(harness.query_by_label("Este PC").is_some());
        harness.get_by_label("Desvincular").click();
        harness.run_steps(2);
        assert!(harness.state().1.is_empty());
        assert!(harness.query_by_label(UNLINK_WARNING).is_some());
        harness.get_by_label("Confirmar desvinculação").click();
        harness.run_steps(2);
        assert_eq!(
            harness.state().1,
            vec![UserAction::ManageDevices {
                reveal: false,
                unlink: Some("d4e5f6".to_owned()),
            }]
        );
    }
}
