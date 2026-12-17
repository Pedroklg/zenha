//! Lobby list of the rooms that have someone in them.

use eframe::egui::{
    self, Align, Align2, CornerRadius, Layout, Margin, RichText, Sense, Stroke, Vec2,
};
use zenha_protocol::RoomSummary;

use super::streams::name_button;
use crate::icons;
use crate::state::{UserAction, sidebar_order};
use crate::theme;

const LIST_WIDTH: f32 = 720.0;
const AVATAR_SIZE: f32 = 32.0;
const AVATAR_STEP: f32 = 24.0;
const MAX_AVATARS: usize = 4;
/// Below this row width the avatars give their space to the names.
const AVATARS_MIN_WIDTH: f32 = 400.0;

/// Returns `false` when every room is empty, so the caller can show its hint instead.
pub(super) fn occupied_rooms(
    ui: &mut egui::Ui,
    rooms: &[RoomSummary],
    actions: &mut Vec<UserAction>,
) -> bool {
    let occupied: Vec<&RoomSummary> = sidebar_order(rooms)
        .into_iter()
        .map(|(_, room, _)| room)
        .filter(|room| room.occupant_count() > 0)
        .collect();
    if occupied.is_empty() {
        return false;
    }
    ui.set_max_width(LIST_WIDTH.min(ui.available_width()));
    ui.label(
        RichText::new("Quem está nas salas")
            .font(theme::display(20.0))
            .color(theme::TEXT),
    );
    ui.add_space(12.0);
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 10.0;
            for room in occupied {
                room_row(ui, room, actions);
            }
        });
    true
}

fn room_row(ui: &mut egui::Ui, room: &RoomSummary, actions: &mut Vec<UserAction>) {
    egui::Frame::new()
        .fill(theme::PANEL)
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::symmetric(18, 14))
        .show(ui, |ui| {
            let row = Vec2::new(ui.available_width(), 40.0);
            ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let enter = ui.button("Entrar");
                name_button(&enter, &format!("Entrar em {}", room.display_title()));
                if enter.clicked() {
                    actions.push(UserAction::JoinRoom(room.name.clone()));
                }
                if row.x >= AVATARS_MIN_WIDTH {
                    avatar_stack(ui, &room.participants);
                }
                if room.locked {
                    let (rect, response) =
                        ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                    icons::padlock(ui.painter(), rect, theme::TEXT_WEAK);
                    response.on_hover_text("Sala protegida por senha");
                }
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let title = room.display_title();
                    let text = RichText::new(title)
                        .font(theme::semibold(15.0))
                        .color(theme::TEXT);
                    let label = format!("Sala {title}");
                    ui.add(egui::Label::new(text).truncate().selectable(false))
                        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &label));
                    let people = people_text(&room.participants, room.occupant_count());
                    let text = RichText::new(people).size(13.0).color(theme::TEXT_WEAK);
                    ui.add(egui::Label::new(text).truncate().selectable(false));
                });
            });
        });
}

/// Names when the server sends them, otherwise how many people are inside.
fn people_text(names: &[String], count: usize) -> String {
    match names {
        [] if count == 1 => "1 pessoa".to_owned(),
        [] => format!("{count} pessoas"),
        [only] => only.clone(),
        [first @ .., last] => format!("{} e {last}", first.join(", ")),
    }
}

fn avatar_stack(ui: &mut egui::Ui, names: &[String]) {
    let shown = &names[..names.len().min(MAX_AVATARS)];
    if shown.is_empty() {
        return;
    }
    let width = AVATAR_SIZE + AVATAR_STEP * (shown.len() - 1) as f32;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, AVATAR_SIZE), Sense::hover());
    let painter = ui.painter();
    for (idx, name) in shown.iter().enumerate() {
        let center =
            rect.left_center() + Vec2::new(AVATAR_SIZE * 0.5 + AVATAR_STEP * idx as f32, 0.0);
        painter.circle(
            center,
            AVATAR_SIZE * 0.5,
            theme::CONTROL_HOVER,
            Stroke::new(2.0, theme::PANEL),
        );
        painter.text(
            center,
            Align2::CENTER_CENTER,
            theme::initial(name),
            theme::semibold(13.0),
            theme::TEXT_SECONDARY,
        );
    }
}

#[cfg(test)]
mod tests {
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    use super::*;

    #[test]
    fn people_text_lists_names_or_falls_back_to_the_count() {
        let names = |list: &[&str]| -> Vec<String> { list.iter().map(|n| (*n).into()).collect() };
        assert_eq!(people_text(&[], 1), "1 pessoa");
        assert_eq!(people_text(&[], 3), "3 pessoas");
        assert_eq!(people_text(&names(&["Ana"]), 1), "Ana");
        assert_eq!(
            people_text(&names(&["Ana", "Bia", "Caio"]), 3),
            "Ana, Bia e Caio"
        );
    }

    #[test]
    fn only_occupied_rooms_are_listed_and_enter_joins_them() {
        let room = |name: &str, people: &[&str]| RoomSummary {
            name: name.to_owned(),
            title: name.to_uppercase(),
            participants: people.iter().map(|p| (*p).to_owned()).collect(),
            ..RoomSummary::default()
        };
        let rooms = [room("geral", &["Ana", "Bia"]), room("jogos", &[])];
        let mut harness = Harness::builder()
            .with_size(Vec2::new(500.0, 300.0))
            .with_accessibility_check(false)
            .with_context_setup(theme::install)
            .build_ui_state(
                |ui, actions: &mut Vec<UserAction>| {
                    assert!(occupied_rooms(ui, &rooms, actions));
                    assert!(!occupied_rooms(ui, &rooms[1..], actions));
                },
                Vec::new(),
            );
        harness.run_steps(2);
        assert!(harness.query_by_label("Ana e Bia").is_some());
        assert!(harness.query_by_label("Entrar em JOGOS").is_none());
        harness.get_by_label("Entrar em GERAL").click();
        harness.run_steps(2);
        assert_eq!(
            harness.state().as_slice(),
            &[UserAction::JoinRoom("geral".to_owned())]
        );
    }
}
