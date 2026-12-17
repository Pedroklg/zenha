//! Menu of a person in the sidebar: watch, stream sound, individual volume and admin actions.

use eframe::egui::{self, RichText};
use zenha_protocol::RoomSummary;

use super::room_watch::stream_volume_slider;
use crate::state::{DEFAULT_PARTICIPANT_VOLUME, MAX_PARTICIPANT_VOLUME, UserAction};
use crate::theme;

const MENU_WIDTH: f32 = 216.0;

fn participant_menu_id(identity: &str) -> egui::Id {
    egui::Id::unique(("participant_menu", identity))
}

pub(super) fn is_participant_menu_open(ctx: &egui::Context, identity: &str) -> bool {
    egui::Popup::is_id_open(ctx, participant_menu_id(identity))
}

pub(super) fn participant_volume_badge(volume: u16, is_self: bool) -> Option<String> {
    if is_self || volume == DEFAULT_PARTICIPANT_VOLUME {
        None
    } else {
        Some(format!("{volume}%"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct StreamMenu {
    pub(super) watching: bool,
    pub(super) volume: u8,
}

pub(super) struct ParticipantMenuCtx<'a> {
    pub(super) identity: &'a str,
    pub(super) current_volume: Option<u16>,
    /// `Some` while this person shares their screen in the current room.
    pub(super) stream: Option<StreamMenu>,
    pub(super) is_admin: bool,
    pub(super) current_room: &'a str,
    pub(super) rooms: &'a [RoomSummary],
}

impl ParticipantMenuCtx<'_> {
    fn tooltip(&self) -> &'static str {
        if self.stream.is_some() {
            "Assistir, volume e opções"
        } else if self.current_volume.is_some() {
            "Volume e opções"
        } else {
            "Moderar"
        }
    }
}

/// Opens with either mouse button or the keyboard, anchored to the row.
pub(super) fn participant_menu(
    row: egui::Response,
    menu: ParticipantMenuCtx<'_>,
    actions: &mut Vec<UserAction>,
) {
    let ctx = &row.ctx;
    let popup_id = participant_menu_id(menu.identity);
    let dirty_id = popup_id.with("dirty");
    let mut needs_save = ctx.data_mut(|d| d.get_temp::<bool>(dirty_id).unwrap_or(false));

    let open_command = if row.clicked() {
        Some(egui::SetOpenCommand::Toggle)
    } else if row.secondary_clicked() {
        Some(egui::SetOpenCommand::Bool(true))
    } else {
        None
    };
    let popup = egui::Popup::menu(&row)
        .id(popup_id)
        .open_memory(open_command)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);

    let popup = popup.show(|ui| {
        ui.set_width(MENU_WIDTH);
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.spacing_mut().slider_width = MENU_WIDTH - 72.0;
        if let Some(stream) = menu.stream {
            if stream.watching {
                if ui.button("Parar de assistir").clicked() {
                    actions.push(UserAction::StopWatching);
                    ui.close();
                }
                ui.label(RichText::new("Som da transmissão").color(theme::TEXT_SECONDARY));
                stream_volume_slider(ui, stream.volume, actions);
            } else if ui.button("Assistir transmissão").clicked() {
                actions.push(UserAction::Watch(menu.identity.to_owned()));
                ui.close();
            }
            ui.separator();
        }
        if let Some(current_volume) = menu.current_volume {
            ui.label(RichText::new("Volume").color(theme::TEXT_SECONDARY));
            let mut value = current_volume;
            let slider = ui.add(
                egui::Slider::new(&mut value, 0..=MAX_PARTICIPANT_VOLUME)
                    .step_by(5.0)
                    .suffix("%"),
            );
            if value != current_volume {
                actions.push(UserAction::SetParticipantVolume {
                    identity: menu.identity.to_owned(),
                    percent: value,
                });
                needs_save = true;
            }
            if slider.drag_stopped() || (slider.changed() && !slider.dragged()) {
                actions.push(UserAction::SaveAudioSettings);
                needs_save = false;
            }
            if ui.button("Restaurar 100%").clicked() {
                if current_volume != DEFAULT_PARTICIPANT_VOLUME
                    || value != DEFAULT_PARTICIPANT_VOLUME
                {
                    actions.push(UserAction::SetParticipantVolume {
                        identity: menu.identity.to_owned(),
                        percent: DEFAULT_PARTICIPANT_VOLUME,
                    });
                }
                actions.push(UserAction::SaveAudioSettings);
                needs_save = false;
                ui.close();
            }
        }

        if menu.is_admin {
            if menu.current_volume.is_some() {
                ui.separator();
            }
            if ui.button("Desligar microfone dele").clicked() {
                actions.push(UserAction::AdminMuteParticipant {
                    identity: menu.identity.to_owned(),
                });
                ui.close();
            }
            if menu.stream.is_some() && ui.button("Parar transmissão").clicked() {
                actions.push(UserAction::AdminStopShareParticipant {
                    identity: menu.identity.to_owned(),
                });
                ui.close();
            }
            let other_rooms: Vec<&RoomSummary> = menu
                .rooms
                .iter()
                .filter(|r| r.name != menu.current_room)
                .collect();
            if !other_rooms.is_empty() {
                ui.menu_button("Mover para…", |ui| {
                    for target in other_rooms {
                        if ui.button(target.display_title()).clicked() {
                            actions.push(UserAction::AdminMoveParticipant {
                                identity: menu.identity.to_owned(),
                                to_room: target.name.clone(),
                            });
                            ui.close();
                        }
                    }
                });
            }
            if ui
                .button(RichText::new("Remover da sala").color(theme::ERROR))
                .clicked()
            {
                actions.push(UserAction::OpenKickParticipant {
                    identity: menu.identity.to_owned(),
                });
                ui.close();
            }
        }
    });

    let closing = popup.as_ref().is_some_and(|p| p.response.should_close())
        || !egui::Popup::is_id_open(ctx, popup_id);
    if needs_save && closing {
        actions.push(UserAction::SaveAudioSettings);
        needs_save = false;
    }
    ctx.data_mut(|d| {
        if needs_save {
            d.insert_temp(dirty_id, true);
        } else {
            d.remove::<bool>(dirty_id);
        }
    });
    row.on_hover_text(menu.tooltip());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn participant_volume_badge_shows_only_for_non_default_remote_participants() {
        assert_eq!(participant_volume_badge(100, false), None);
        assert_eq!(participant_volume_badge(70, false), Some("70%".to_owned()));
        assert_eq!(
            participant_volume_badge(165, false),
            Some("165%".to_owned())
        );
        assert_eq!(participant_volume_badge(70, true), None);
    }

    #[test]
    fn menu_opens_with_either_button_and_offers_watch_only_while_sharing() {
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;

        struct MenuHarness {
            stream: Option<StreamMenu>,
            actions: Vec<UserAction>,
        }

        let mut harness = Harness::builder()
            .with_size(egui::Vec2::new(400.0, 400.0))
            .with_accessibility_check(false)
            .with_context_setup(theme::install)
            .build_ui_state(
                |ui, state: &mut MenuHarness| {
                    let row = ui.button("Ana");
                    participant_menu(
                        row,
                        ParticipantMenuCtx {
                            identity: "id-ana",
                            current_volume: Some(100),
                            stream: state.stream,
                            is_admin: false,
                            current_room: "geral",
                            rooms: &[],
                        },
                        &mut state.actions,
                    );
                },
                MenuHarness {
                    stream: None,
                    actions: Vec::new(),
                },
            );
        harness.run_steps(2);
        assert!(!is_participant_menu_open(&harness.ctx, "id-ana"));

        harness.get_by_label("Ana").click();
        harness.run_steps(3);
        assert!(is_participant_menu_open(&harness.ctx, "id-ana"));
        assert!(harness.query_by_label("Restaurar 100%").is_some());
        assert!(harness.query_by_label("Assistir transmissão").is_none());

        harness.get_by_label("Ana").click();
        harness.run_steps(3);
        assert!(!is_participant_menu_open(&harness.ctx, "id-ana"));

        harness.state_mut().stream = Some(StreamMenu {
            watching: false,
            volume: 80,
        });
        harness.get_by_label("Ana").click_secondary();
        harness.run_steps(3);
        assert!(harness.query_by_label("Som da transmissão").is_none());
        harness.get_by_label("Assistir transmissão").click();
        harness.run_steps(3);
        assert_eq!(
            harness.state().actions,
            vec![UserAction::Watch("id-ana".to_owned())]
        );
        assert!(!is_participant_menu_open(&harness.ctx, "id-ana"));

        harness.state_mut().stream = Some(StreamMenu {
            watching: true,
            volume: 80,
        });
        harness.get_by_label("Ana").click();
        harness.run_steps(3);
        assert!(harness.query_by_label("Som da transmissão").is_some());
        harness.get_by_label("Parar de assistir").click();
        harness.run_steps(3);
        assert!(harness.state().actions.contains(&UserAction::StopWatching));
    }
}
