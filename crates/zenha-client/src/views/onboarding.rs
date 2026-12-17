use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Stroke, Vec2};
use zenha_protocol::MAX_RECOVERY_CODE_INPUT_LEN;

use crate::state::{LoginErrors, LoginForm, OnboardingState, UserAction};
use crate::theme;

const CARD_WIDTH: f32 = 420.0;

pub fn show(
    ui: &mut egui::Ui,
    form: &mut LoginForm,
    onboarding: &mut OnboardingState,
    show_password: bool,
) -> Vec<UserAction> {
    let mut actions = Vec::new();
    let mut submitted = false;

    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(theme::BG))
        .show(ui, |ui| {
            let errors = form.errors();
            let valid = errors.is_empty();

            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let top_pad = (ui.available_height() - 440.0).max(32.0) * 0.42;
                    ui.add_space(top_pad);

                    ui.horizontal(|ui| {
                        let side_pad = ((ui.available_width() - CARD_WIDTH) * 0.5).max(16.0);
                        ui.add_space(side_pad);

                        let width = (ui.available_width() - side_pad).min(CARD_WIDTH);
                        egui::Frame::new()
                            .fill(theme::PANEL)
                            .stroke(Stroke::new(1.0, theme::BORDER))
                            .corner_radius(CornerRadius::same(14))
                            .inner_margin(Margin::same(36))
                            .show(ui, |ui| {
                                ui.set_width((width - 72.0).max(200.0));
                                ui.vertical(|ui| {
                                    submitted = card_contents(
                                        ui,
                                        form,
                                        onboarding,
                                        &errors,
                                        show_password,
                                        valid,
                                        &mut actions,
                                    );
                                });
                            });
                    });
                    ui.add_space(24.0);
                });
        });

    if submitted && form.is_valid() {
        actions.push(UserAction::SubmitOnboarding);
    }

    actions
}

fn card_contents(
    ui: &mut egui::Ui,
    form: &mut LoginForm,
    onboarding: &mut OnboardingState,
    errors: &LoginErrors,
    show_password: bool,
    valid: bool,
    actions: &mut Vec<UserAction>,
) -> bool {
    let mut submitted = false;
    let width = ui.available_width();

    ui.label(
        RichText::new("Zenha")
            .font(theme::display(30.0))
            .color(theme::TEXT),
    );
    ui.add_space(20.0);

    field_label(ui, "Como você quer ser chamado");
    let name_resp = ui.add(
        egui::TextEdit::singleline(&mut form.display_name)
            .desired_width(width)
            .margin(Margin::symmetric(14, 10)),
    );
    submitted |= enter_pressed(ui, &name_resp);
    if !form.display_name.is_empty()
        && let Some(err) = &errors.display_name
    {
        ui.small(RichText::new(err).color(theme::ERROR));
    }
    ui.add_space(12.0);

    field_label(ui, "Endereço do servidor");
    let server_resp = ui.add(
        egui::TextEdit::singleline(&mut form.server_url)
            .hint_text("https://voz.exemplo")
            .desired_width(width)
            .margin(Margin::symmetric(14, 10)),
    );
    submitted |= enter_pressed(ui, &server_resp);
    if !form.server_url.is_empty()
        && let Some(err) = &errors.server_url
    {
        ui.small(RichText::new(err).color(theme::ERROR));
    }

    if show_password {
        ui.add_space(12.0);
        if onboarding.password_rejected {
            egui::Frame::new()
                .fill(theme::ERROR_BG)
                .stroke(Stroke::new(1.0, theme::ERROR_BORDER))
                .corner_radius(CornerRadius::same(8))
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_width((width - 24.0).max(120.0));
                    ui.label(
                        RichText::new("Senha recusada pelo servidor.")
                            .size(13.0)
                            .color(theme::ERROR),
                    );
                });
            ui.add_space(8.0);
        }
        field_label(ui, "Senha do servidor");
        let toggle_label = if onboarding.password_visible {
            "Ocultar"
        } else {
            "Mostrar"
        };
        let toggle_w = 72.0;
        let spacing = ui.spacing().item_spacing.x;
        let input_w = (width - toggle_w - spacing).max(120.0);
        let pwd_resp = ui.horizontal(|ui| {
            let resp = ui.add(
                egui::TextEdit::singleline(&mut form.invite_code)
                    .password(!onboarding.password_visible)
                    .desired_width(input_w)
                    .margin(Margin::symmetric(14, 10)),
            );
            let toggle = egui::Button::new(
                RichText::new(toggle_label)
                    .size(12.5)
                    .color(theme::TEXT_SECONDARY),
            )
            .corner_radius(CornerRadius::same(8))
            .min_size(Vec2::new(toggle_w, 38.0));
            if ui.add(toggle).clicked() {
                onboarding.password_visible = !onboarding.password_visible;
            }
            resp
        });
        submitted |= enter_pressed(ui, &pwd_resp.inner);
    }

    ui.add_space(20.0);
    let enter_btn = theme::accent_button("Entrar").min_size(Vec2::new(width, 42.0));
    let enter_resp = theme::add_accent(ui, valid, enter_btn);
    if enter_resp.clicked() {
        submitted = true;
    }
    if let Some(hint) = errors
        .display_name
        .as_deref()
        .or(errors.server_url.as_deref())
    {
        enter_resp.on_disabled_hover_text(hint);
    }

    ui.add_space(10.0);
    let paste_clicked = ui
        .scope(|ui| {
            let widgets = &mut ui.visuals_mut().widgets;
            widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
            widgets.inactive.bg_fill = Color32::TRANSPARENT;
            widgets.inactive.bg_stroke = Stroke::new(1.0, theme::BORDER);
            widgets.hovered.weak_bg_fill = theme::CONTROL;
            widgets.hovered.bg_fill = theme::CONTROL;
            widgets.hovered.bg_stroke = Stroke::new(1.0, theme::BORDER);
            widgets.active.weak_bg_fill = theme::CONTROL_HOVER;
            widgets.active.bg_fill = theme::CONTROL_HOVER;
            widgets.active.bg_stroke = Stroke::new(1.0, theme::ACCENT);
            let paste_btn = egui::Button::new(
                RichText::new("Colar um link de convite")
                    .font(theme::semibold(13.0))
                    .color(theme::TEXT_SECONDARY),
            )
            .corner_radius(CornerRadius::same(8))
            .min_size(Vec2::new(width, 38.0));
            ui.add(paste_btn).clicked()
        })
        .inner;
    if paste_clicked {
        actions.push(UserAction::ToggleInviteLink);
    }

    if onboarding.link_open {
        ui.add_space(8.0);
        let link_resp = ui.add(
            egui::TextEdit::singleline(&mut onboarding.link_input)
                .hint_text("zenha://entrar?servidor=...&senha=...")
                .desired_width(width)
                .margin(Margin::symmetric(12, 8)),
        );
        if onboarding.focus_link {
            link_resp.request_focus();
            onboarding.focus_link = false;
        }
        if link_resp.changed() {
            actions.push(UserAction::PasteInviteLink(onboarding.link_input.clone()));
        }
        if let Some(err) = &onboarding.link_error {
            ui.small(RichText::new(err).color(theme::ERROR));
        }
    }

    ui.add_space(8.0);
    let recovery_link = egui::Button::new(
        RichText::new("Já tenho conta")
            .size(13.0)
            .color(theme::ACCENT_TEXT),
    )
    .frame(false);
    if ui
        .add(recovery_link)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .clicked()
    {
        actions.push(UserAction::ToggleOnboardingRecovery);
    }

    if onboarding.recovery_open {
        ui.add_space(6.0);
        field_label(ui, "Código de recuperação");
        let rec_resp = ui.add(
            egui::TextEdit::singleline(&mut onboarding.recovery_input)
                .char_limit(MAX_RECOVERY_CODE_INPUT_LEN)
                .hint_text("XXXXX-XXXXX-XXXXX-XXXXX")
                .desired_width(width)
                .margin(Margin::symmetric(12, 8)),
        );
        if onboarding.focus_recovery {
            rec_resp.request_focus();
            onboarding.focus_recovery = false;
        }
        submitted |= enter_pressed(ui, &rec_resp);
        ui.small(
            RichText::new("Cole seu código de recuperação ou código de acesso do admin.")
                .color(theme::TEXT_WEAK),
        );
        if let Some(err) = &onboarding.recovery_error {
            ui.small(RichText::new(err).color(theme::ERROR));
        }
    }

    submitted
}

fn field_label(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(13.0).color(theme::TEXT_SECONDARY));
    ui.add_space(4.0);
}

fn enter_pressed(ui: &egui::Ui, response: &egui::Response) -> bool {
    response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
}

#[cfg(test)]
mod tests {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    use super::*;

    #[test]
    fn password_visibility_toggles_and_link_input_gets_focus_when_opened() {
        let mut harness = Harness::builder()
            .with_size(Vec2::new(640.0, 620.0))
            .with_accessibility_check(false)
            .build_ui_state(
                |ui, (form, onboarding): &mut (LoginForm, OnboardingState)| {
                    theme::install(ui.ctx());
                    let actions = show(ui, form, onboarding, true);
                    for action in actions {
                        if matches!(action, UserAction::ToggleInviteLink) {
                            onboarding.link_open = !onboarding.link_open;
                            onboarding.focus_link = onboarding.link_open;
                        }
                    }
                },
                (LoginForm::default(), OnboardingState::default()),
            );

        harness.run_steps(2);
        assert!(!harness.state().1.password_visible);
        harness.get_by_label("Mostrar").click();
        harness.run_steps(2);
        assert!(harness.state().1.password_visible);
        harness.get_by_label("Ocultar").click();
        harness.run_steps(2);
        assert!(!harness.state().1.password_visible);

        harness.get_by_label("Colar um link de convite").click();
        harness.run_steps(3);
        assert!(harness.state().1.link_open);
        assert!(!harness.state().1.focus_link);
        assert!(harness.ctx.text_edit_focused());
    }

    #[test]
    fn already_have_account_link_opens_recovery_code_input() {
        let mut harness = Harness::builder()
            .with_size(Vec2::new(640.0, 680.0))
            .with_accessibility_check(false)
            .build_ui_state(
                |ui, (form, onboarding): &mut (LoginForm, OnboardingState)| {
                    theme::install(ui.ctx());
                    let actions = show(ui, form, onboarding, true);
                    for action in actions {
                        if matches!(action, UserAction::ToggleOnboardingRecovery) {
                            onboarding.recovery_open = !onboarding.recovery_open;
                            onboarding.focus_recovery = onboarding.recovery_open;
                        }
                    }
                },
                (LoginForm::default(), OnboardingState::default()),
            );

        harness.run_steps(2);
        assert!(!harness.state().1.recovery_open);
        assert!(harness.query_by_label("Código de recuperação").is_none());

        harness.get_by_label("Já tenho conta").click();
        harness.run_steps(3);
        assert!(harness.state().1.recovery_open);
        assert!(harness.query_by_label("Código de recuperação").is_some());
        assert!(harness.ctx.text_edit_focused());
    }
}
