//! Dismissible room notices.

use eframe::egui::{self, Align, Color32, CornerRadius, Layout, Margin, RichText, Stroke};
use zenha_protocol::MAX_RECOVERY_CODE_INPUT_LEN;

use crate::state::{AccountState, RoomState, UserAction, recovery_prompt_message};
use crate::theme;

pub(super) fn account_recovery_banner(
    ui: &mut egui::Ui,
    account: &mut AccountState,
    actions: &mut Vec<UserAction>,
) {
    let Some(reason) = account.recovery_prompt else {
        return;
    };
    let message = recovery_prompt_message(reason);
    egui::Frame::new()
        .fill(theme::PANEL_DARK)
        .stroke(Stroke::new(1.0, theme::STATUS_PENDING))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.with_layout(Layout::right_to_left(Align::TOP), |ui| {
                if ui.small_button("Fechar").clicked() {
                    actions.push(UserAction::DismissRecoveryPrompt);
                }
                ui.add_space(8.0);
                ui.with_layout(Layout::left_to_right(Align::TOP), |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(
                        egui::Label::new(
                            RichText::new(message)
                                .size(13.0)
                                .color(theme::STATUS_PENDING),
                        )
                        .wrap(),
                    );
                });
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let input = ui.add_enabled(
                    !account.busy,
                    egui::TextEdit::singleline(&mut account.recovery_input)
                        .char_limit(MAX_RECOVERY_CODE_INPUT_LEN)
                        .desired_width(240.0)
                        .hint_text("XXXXX-XXXXX-XXXXX-XXXXX"),
                );
                let enter = input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let submit =
                    theme::add_accent(ui, !account.busy, theme::accent_button("Recuperar conta"));
                if (submit.clicked() || enter) && !account.busy {
                    actions.push(UserAction::SubmitRecoveryCode);
                }
                if account.busy {
                    ui.spinner();
                }
            });
            if let Some(err) = &account.error {
                ui.add_space(4.0);
                ui.small(RichText::new(err).color(theme::ERROR));
            }
        });
    ui.add_space(12.0);
}

pub(super) fn share_error_banner(
    ui: &mut egui::Ui,
    error: Option<&str>,
    actions: &mut Vec<UserAction>,
) {
    if let Some(error) = error {
        dismissible_banner(
            ui,
            error,
            theme::ERROR,
            theme::ERROR_BG,
            theme::ERROR_BORDER,
            || UserAction::DismissShareError,
            actions,
        );
    }
}

pub(super) fn collapsed_chat_notice_banner(
    ui: &mut egui::Ui,
    state: &RoomState,
    chat_visible: bool,
    actions: &mut Vec<UserAction>,
) {
    if chat_visible {
        return;
    }
    if let Some(message) = state.chat.notice.as_deref() {
        dismissible_banner(
            ui,
            message,
            theme::TEXT,
            theme::PANEL_DARK,
            theme::BORDER,
            || UserAction::DismissChatNotice,
            actions,
        );
    }
}

pub(super) fn dismissible_banner(
    ui: &mut egui::Ui,
    message: &str,
    text_color: Color32,
    fill: Color32,
    border: Color32,
    dismiss_action: impl FnOnce() -> UserAction,
    actions: &mut Vec<UserAction>,
) {
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            let row = egui::Vec2::new(ui.available_width(), ui.spacing().interact_size.y);
            ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
                if ui.button("Fechar").clicked() {
                    actions.push(dismiss_action());
                }
                ui.add_space(8.0);
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.set_width(ui.available_width());
                    ui.add(egui::Label::new(RichText::new(message).color(text_color)).wrap());
                });
            });
        });
    ui.add_space(12.0);
}

#[cfg(test)]
mod tests {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    use super::*;

    #[test]
    fn long_banner_wraps_message_and_keeps_close_button_visible() {
        let long_msg = "Arquivo salvo em C:\\Users\\Usuario\\Documents\\pasta_muito_comprida\\subpasta\\relatorio_final_do_campeonato.zip";
        let mut harness = Harness::builder()
            .with_size(egui::Vec2::new(280.0, 200.0))
            .with_accessibility_check(false)
            .with_context_setup(theme::install)
            .build_ui_state(
                |ui, actions: &mut Vec<UserAction>| {
                    dismissible_banner(
                        ui,
                        long_msg,
                        theme::TEXT,
                        theme::PANEL_DARK,
                        theme::BORDER,
                        || UserAction::DismissChatNotice,
                        actions,
                    );
                },
                Vec::new(),
            );
        harness.run_steps(2);

        let close = harness.get_by_label("Fechar").rect();
        let text = harness.get_by_label(long_msg).rect();
        assert!(close.right() <= 280.0, "close button overflowed: {close:?}");
        assert!(
            text.right() <= close.left(),
            "text overlapped close: {text:?} vs {close:?}"
        );
        assert!(text.height() > 24.0, "expected message to wrap: {text:?}");

        harness.get_by_label("Fechar").click();
        harness.run_steps(2);
        assert_eq!(harness.state().as_slice(), &[UserAction::DismissChatNotice]);
    }

    #[test]
    fn account_recovery_banner_submits_code_and_can_be_dismissed() {
        let account = AccountState {
            recovery_prompt: Some(zenha_core::AccountRecoveryReason::AlreadyClaimed),
            recovery_input: "ABCD2-EFGH3-JKMN4-PQRST".to_owned(),
            ..AccountState::default()
        };
        let mut harness = Harness::builder()
            .with_size(egui::Vec2::new(640.0, 220.0))
            .with_accessibility_check(false)
            .with_context_setup(theme::install)
            .build_ui_state(
                |ui, state: &mut (AccountState, Vec<UserAction>)| {
                    account_recovery_banner(ui, &mut state.0, &mut state.1);
                },
                (account, Vec::new()),
            );
        harness.run_steps(2);

        assert!(
            harness
                .query_by_label(recovery_prompt_message(
                    zenha_core::AccountRecoveryReason::AlreadyClaimed
                ))
                .is_some()
        );
        harness.get_by_label("Recuperar conta").click();
        harness.run_steps(2);
        assert!(harness.state().1.contains(&UserAction::SubmitRecoveryCode));

        harness.get_by_label("Fechar").click();
        harness.run_steps(2);
        assert!(
            harness
                .state()
                .1
                .contains(&UserAction::DismissRecoveryPrompt)
        );
    }
}
