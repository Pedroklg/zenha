use eframe::egui;

use crate::state::UserAction;
use crate::theme;

pub fn connecting(ui: &mut egui::Ui, room: &str) -> Vec<UserAction> {
    let mut actions = Vec::new();
    egui::CentralPanel::default()
        .frame(theme::central_frame())
        .show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(80.0);
                ui.spinner();
                ui.add_space(12.0);
                ui.label(format!("Conectando à sala \"{room}\"..."));
                ui.add_space(12.0);
                let no_modal_or_popup = ui.ctx().memory(|m| m.top_modal_layer().is_none())
                    && !ui.ctx().any_popup_open()
                    && !egui::Popup::is_any_open(ui.ctx());
                if ui.button("Cancelar").clicked()
                    || (no_modal_or_popup
                        && ui
                            .ctx()
                            .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)))
                {
                    actions.push(UserAction::CancelConnect);
                }
            });
        });
    actions
}

pub fn demo_banner(ui: &mut egui::Ui, text: &str) {
    egui::Panel::top("demo_banner").show(ui, |ui| {
        ui.colored_label(ui.visuals().warn_fg_color, text);
    });
}

#[cfg(test)]
mod tests {
    use egui_kittest::Harness;

    use super::*;

    #[test]
    fn connecting_cancels_on_escape_when_no_modal_is_open() {
        let mut harness = Harness::builder()
            .with_size(egui::Vec2::new(640.0, 400.0))
            .build_ui_state(
                |ui, canceled: &mut Vec<UserAction>| {
                    theme::install(ui.ctx());
                    canceled.extend(connecting(ui, "geral"));
                },
                Vec::new(),
            );
        harness.run_steps(2);
        harness.key_press(egui::Key::Escape);
        harness.run_steps(2);
        assert!(harness.state().contains(&UserAction::CancelConnect));
    }
}
