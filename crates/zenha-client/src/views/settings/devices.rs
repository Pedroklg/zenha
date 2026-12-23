//! Linking a browser or phone to the account, and the devices already linked.

use std::time::{Duration, Instant};

use super::profile::account_message;
use super::*;
use qrcodegen::{QrCode, QrCodeEcc};
use zenha_protocol::DEVICE_LINK_TTL_MS;

const STEPS: [&str; 3] = [
    "1. Clique em \"Gerar link\".",
    "2. No celular, leia o QR code com a câmera. Em outro computador, abra o link no navegador.",
    "3. Na página que abrir, clique em \"Vincular\". Pronto: é a mesma conta deste PC.",
];
const UNLINK_WARNING: &str = "Esse dispositivo não entra mais na conta e um novo código de recuperação será gerado. Se ele estiver em uma chamada, pode continuar nela até sair.";

pub(super) fn devices_tab(
    ui: &mut egui::Ui,
    view: &mut SettingsView<'_>,
    actions: &mut Vec<UserAction>,
) {
    section_heading(ui, "Usar no navegador ou no celular", false);
    if !view.can_admin {
        ui.weak("Entre em um servidor para vincular outro dispositivo.");
        return;
    }
    if !view.has_device_secret {
        ui.weak("Este PC ainda não está vinculado a uma conta. Vincule em Perfil, com seu código de recuperação.");
        return;
    }
    for step in STEPS {
        ui.add(egui::Label::new(RichText::new(step).color(theme::TEXT_SECONDARY)).wrap());
    }
    ui.add_space(ROW_GAP);
    let account = &mut *view.account;
    ui.add_enabled_ui(!account.busy, |ui| {
        device_link_controls(ui, account, Instant::now(), actions);
    });
    account_message(ui, account, actions);
    section_heading(ui, "Dispositivos vinculados", true);
    ui.add_enabled_ui(!account.busy, |ui| linked_devices(ui, account, actions));
}

const QR_MODULE: f32 = 4.0;
const QR_QUIET_ZONE: i32 = 4;

fn qr_code(ui: &mut egui::Ui, text: &str) {
    let Ok(code) = QrCode::encode_text(text, QrCodeEcc::Low) else {
        return;
    };
    let side = code.size() + 2 * QR_QUIET_ZONE;
    #[expect(
        clippy::cast_precision_loss,
        reason = "a QR code has at most 177 modules per side"
    )]
    let px = |modules: i32| modules as f32 * QR_MODULE;
    let (rect, response) =
        ui.allocate_exact_size(egui::Vec2::splat(px(side)), egui::Sense::hover());
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Image, true, "QR code para vincular")
    });
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, egui::Color32::WHITE);
    for y in 0..code.size() {
        for x in (0..code.size()).filter(|&x| code.get_module(x, y)) {
            let min = rect.min + egui::vec2(px(x + QR_QUIET_ZONE), px(y + QR_QUIET_ZONE));
            painter.rect_filled(
                egui::Rect::from_min_size(min, egui::Vec2::splat(QR_MODULE)),
                0.0,
                egui::Color32::BLACK,
            );
        }
    }
}

fn device_link_controls(
    ui: &mut egui::Ui,
    account: &mut AccountState,
    now: Instant,
    actions: &mut Vec<UserAction>,
) {
    let Some(link) = &account.device_link else {
        if theme::accent_button_ui(ui, "Gerar link").clicked() {
            actions.push(UserAction::CreateDeviceLink);
        }
        return;
    };
    let Some(left) = Duration::from_millis(DEVICE_LINK_TTL_MS)
        .checked_sub(now.saturating_duration_since(link.received_at))
        .filter(|left| !left.is_zero())
    else {
        account.device_link = None;
        account.notice = Some("O link de vínculo expirou. Gere outro.".to_owned());
        return;
    };
    ui.ctx().request_repaint_after(left);
    qr_code(ui, &link.url.0);
    ui.add_space(ROW_GAP);
    ui.add(
        egui::TextEdit::multiline(&mut link.url.0.as_str())
            .font(egui::TextStyle::Monospace)
            .desired_rows(1)
            .desired_width(f32::INFINITY),
    );
    ui.add_space(CONTROL_GAP);
    let mut hide = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = ROW_GAP;
        if theme::accent_button_ui(ui, "Copiar link").clicked() {
            ui.ctx().copy_text(link.url.0.clone());
        }
        hide = ui.button("Ocultar").clicked();
    });
    ui.add_space(CONTROL_GAP);
    help_text(
        ui,
        "Vale por 10 minutos e uma vez só. Não mande para ninguém: ele entra na sua conta.",
    );
    if hide {
        account.device_link = None;
    }
}

fn linked_devices(ui: &mut egui::Ui, a: &mut AccountState, actions: &mut Vec<UserAction>) {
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
    if ui.button("Atualizar lista").clicked() {
        actions.push(UserAction::ManageDevices {
            reveal: false,
            unlink: None,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_link_shows_the_qr_code_until_it_expires() {
        use egui_kittest::{Harness, kittest::Queryable as _};

        let received_at = Instant::now();
        let ttl = Duration::from_millis(DEVICE_LINK_TTL_MS);
        let account = AccountState {
            device_link: Some(crate::state::DeviceLink {
                url: crate::state::SecretText("https://voz.exemplo/#vincular=X".to_owned()),
                received_at,
            }),
            ..AccountState::default()
        };
        let mut harness = Harness::builder()
            .with_size(egui::Vec2::new(560.0, 640.0))
            .with_accessibility_check(false)
            .with_context_setup(theme::install)
            .build_ui_state(
                |ui, state: &mut (AccountState, Instant, Vec<UserAction>)| {
                    device_link_controls(ui, &mut state.0, state.1, &mut state.2);
                },
                (
                    account,
                    received_at + ttl - Duration::from_millis(1),
                    Vec::new(),
                ),
            );
        harness.run_steps(2);
        assert!(harness.query_by_label("QR code para vincular").is_some());
        assert!(harness.query_by_label("Copiar link").is_some());
        assert!(
            harness
                .query_all_by_value("https://voz.exemplo/#vincular=X")
                .next()
                .is_some()
        );

        harness.state_mut().1 = received_at + ttl;
        harness.run_steps(2);
        assert!(harness.state().0.device_link.is_none());
        harness.get_by_label("Gerar link").click();
        harness.run_steps(2);
        assert_eq!(harness.state().2, vec![UserAction::CreateDeviceLink]);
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
                    linked_devices(ui, &mut state.0, &mut state.1);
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
