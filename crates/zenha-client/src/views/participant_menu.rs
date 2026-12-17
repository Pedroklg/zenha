//! Context menu for individual volume and admin actions on participants.

use eframe::egui::{self, RichText, Vec2};
use zenha_protocol::RoomSummary;

use crate::state::{DEFAULT_PARTICIPANT_VOLUME, MAX_PARTICIPANT_VOLUME, UserAction};
use crate::theme;

pub(super) const VOLUME_MENU_TOOLTIP: &str = "Clique direito para ajustar o volume";
pub(super) const ADMIN_MENU_TOOLTIP: &str = "Clique direito para moderar";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum VolumeMenuScope {
    Sidebar,
    Grid,
    Strip,
}

fn participant_volume_popup_id(scope: VolumeMenuScope, identity: &str) -> egui::Id {
    egui::Id::unique(("participant_volume_popup", scope, identity))
}

pub(super) fn is_volume_menu_open(
    ctx: &egui::Context,
    scope: VolumeMenuScope,
    identity: &str,
) -> bool {
    egui::Popup::is_id_open(ctx, participant_volume_popup_id(scope, identity))
}

pub(super) fn menu_trigger_button(
    ui: &mut egui::Ui,
    size: Vec2,
    active: bool,
    emphasized: bool,
    label: &str,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let color = if active {
        theme::ACCENT_TEXT
    } else if response.hovered() || response.is_pointer_button_down_on() || emphasized {
        theme::TEXT_SECONDARY
    } else {
        theme::TEXT_WEAK
    };
    if ui.is_rect_visible(rect) {
        let bg = if active || response.is_pointer_button_down_on() {
            Some(theme::CONTROL_HOVER)
        } else if response.hovered() {
            Some(theme::CONTROL)
        } else {
            None
        };
        if let Some(fill) = bg {
            ui.painter()
                .rect_filled(rect, egui::CornerRadius::same(6), fill);
        }
        let center = rect.center();
        let radius = 1.4;
        let step_y = 3.8;
        for dy in [-step_y, 0.0, step_y] {
            ui.painter()
                .circle_filled(egui::pos2(center.x, center.y + dy), radius, color);
        }
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), label));
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(label)
}

pub(super) fn participant_volume_badge(volume: u16, is_self: bool) -> Option<String> {
    if is_self || volume == DEFAULT_PARTICIPANT_VOLUME {
        None
    } else {
        Some(format!("{volume}%"))
    }
}

pub(super) struct ParticipantMenuCtx<'a> {
    pub(super) scope: VolumeMenuScope,
    pub(super) identity: &'a str,
    pub(super) current_volume: Option<u16>,
    pub(super) is_admin: bool,
    pub(super) is_sharing: bool,
    pub(super) current_room: &'a str,
    pub(super) rooms: &'a [RoomSummary],
    pub(super) trigger_response: Option<&'a egui::Response>,
}

pub(super) fn participant_volume_menu(
    card_response: &egui::Response,
    menu: ParticipantMenuCtx<'_>,
    actions: &mut Vec<UserAction>,
) {
    let ctx = &card_response.ctx;
    let popup_id = participant_volume_popup_id(menu.scope, menu.identity);
    let dirty_id = popup_id.with("dirty");
    let anchor_id = popup_id.with("btn_anchor");
    let mut needs_save = ctx.data_mut(|d| d.get_temp::<bool>(dirty_id).unwrap_or(false));
    let trigger_clicked = menu.trigger_response.is_some_and(egui::Response::clicked);

    let open_command = if trigger_clicked {
        if egui::Popup::is_id_open(ctx, popup_id) {
            ctx.data_mut(|d| d.remove::<egui::Rect>(anchor_id));
            Some(egui::SetOpenCommand::Bool(false))
        } else {
            if let Some(trigger) = menu.trigger_response {
                let mut rect = trigger.interact_rect;
                if let Some(to_global) = ctx.layer_transform_to_global(trigger.layer_id) {
                    rect = to_global * rect;
                }
                ctx.data_mut(|d| d.insert_temp(anchor_id, rect));
            }
            Some(egui::SetOpenCommand::Bool(true))
        }
    } else if card_response.container_secondary_clicked() {
        ctx.data_mut(|d| d.remove::<egui::Rect>(anchor_id));
        Some(egui::SetOpenCommand::Bool(true))
    } else if card_response.container_clicked() {
        ctx.data_mut(|d| d.remove::<egui::Rect>(anchor_id));
        Some(egui::SetOpenCommand::Bool(false))
    } else {
        None
    };

    let button_anchor = ctx.data(|d| d.get_temp::<egui::Rect>(anchor_id));
    let mut builder = egui::Popup::menu(card_response)
        .id(popup_id)
        .open_memory(open_command)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    builder = match button_anchor {
        Some(rect) => builder.anchor(egui::PopupAnchor::ParentRect(rect)),
        None => builder.at_pointer_fixed(),
    };

    let popup = builder.show(|ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        if let Some(current_volume) = menu.current_volume {
            ui.label(
                RichText::new("Volume")
                    .font(theme::semibold(13.0))
                    .color(theme::TEXT),
            );
            ui.spacing_mut().slider_width = 160.0;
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
            if menu.is_sharing && ui.button("Parar transmissão").clicked() {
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
    if closing {
        ctx.data_mut(|d| d.remove::<egui::Rect>(anchor_id));
    }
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
    fn participant_volume_popup_ids_are_stable_and_distinct_per_scope() {
        let sidebar_a1 = participant_volume_popup_id(VolumeMenuScope::Sidebar, "id-ana");
        let sidebar_a2 = participant_volume_popup_id(VolumeMenuScope::Sidebar, "id-ana");
        let grid_a = participant_volume_popup_id(VolumeMenuScope::Grid, "id-ana");
        let strip_a = participant_volume_popup_id(VolumeMenuScope::Strip, "id-ana");
        let sidebar_b = participant_volume_popup_id(VolumeMenuScope::Sidebar, "id-bruno");

        assert_eq!(sidebar_a1, sidebar_a2);
        assert_ne!(sidebar_a1, grid_a);
        assert_ne!(sidebar_a1, strip_a);
        assert_ne!(grid_a, strip_a);
        assert_ne!(sidebar_a1, sidebar_b);
    }

    #[test]
    fn menu_trigger_button_opens_volume_popup_on_left_click() {
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;

        let mut harness = Harness::builder()
            .with_size(Vec2::new(400.0, 300.0))
            .with_accessibility_check(false)
            .with_context_setup(theme::install)
            .build_ui(|ui| {
                let mut trigger = None;
                let resp = egui::Frame::new()
                    .show(ui, |ui| {
                        ui.label("Ana");
                        trigger = Some(menu_trigger_button(
                            ui,
                            Vec2::splat(24.0),
                            false,
                            true,
                            "Ajustar volume",
                        ));
                    })
                    .response;
                let mut actions = Vec::new();
                participant_volume_menu(
                    &resp,
                    ParticipantMenuCtx {
                        scope: VolumeMenuScope::Grid,
                        identity: "id-ana",
                        current_volume: Some(100),
                        is_admin: false,
                        is_sharing: false,
                        current_room: "geral",
                        rooms: &[],
                        trigger_response: trigger.as_ref(),
                    },
                    &mut actions,
                );
            });
        harness.run_steps(2);
        assert!(!is_volume_menu_open(
            &harness.ctx,
            VolumeMenuScope::Grid,
            "id-ana"
        ));

        harness.get_by_label("Ajustar volume").click();
        harness.run_steps(2);
        assert!(is_volume_menu_open(
            &harness.ctx,
            VolumeMenuScope::Grid,
            "id-ana"
        ));
        assert!(harness.query_by_label("Restaurar 100%").is_some());
    }
}
