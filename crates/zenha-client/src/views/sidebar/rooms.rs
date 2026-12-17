//! Sidebar room list and its occupant rows.

use std::collections::BTreeMap;

use eframe::egui::{self, Align, Color32, CornerRadius, Layout, RichText, Sense, Vec2};
use zenha_protocol::{RoomSummary, VoiceState};

use crate::icons;
use crate::state::{
    ModerationScope, ShareState, UserAction, participant_volume_for, sidebar_order,
};
use crate::theme;
use crate::ui_model::ParticipantView;
use crate::views::participant_menu::{
    ADMIN_MENU_TOOLTIP, ParticipantMenuCtx, VOLUME_MENU_TOOLTIP, VolumeMenuScope,
    is_volume_menu_open, menu_trigger_button, participant_volume_badge, participant_volume_menu,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RoomsEmptyState {
    Loading,
    Error,
}

pub(super) fn rooms_empty_state(
    rooms_empty: bool,
    rooms_error: Option<&str>,
) -> Option<RoomsEmptyState> {
    if !rooms_empty {
        return None;
    }
    if rooms_error.is_some() {
        Some(RoomsEmptyState::Error)
    } else {
        Some(RoomsEmptyState::Loading)
    }
}

pub(super) fn occupant_indent(depth: u8) -> f32 {
    20.0 + f32::from(depth) * CHILD_INDENT
}

pub(super) struct RoomsListView<'a> {
    pub(super) current_room: Option<&'a str>,
    pub(super) local_identity: &'a str,
    pub(super) participants: &'a [ParticipantView],
    pub(super) share: Option<&'a ShareState>,
    pub(super) participant_volumes: &'a BTreeMap<String, u16>,
    pub(super) rooms: &'a [RoomSummary],
    pub(super) rooms_error: Option<&'a str>,
    pub(super) moderation: &'a ModerationScope,
}

pub(super) fn rooms_list(
    ui: &mut egui::Ui,
    view: RoomsListView<'_>,
    actions: &mut Vec<UserAction>,
) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new("SALAS")
                .font(theme::semibold(11.0))
                .color(theme::TEXT_WEAK),
        );
        if view.moderation.can_manage_server() {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let add = egui::Button::new(RichText::new("+").font(theme::semibold(14.0)))
                    .small()
                    .min_size(Vec2::splat(26.0));
                if ui.add(add).on_hover_text("Criar sala").clicked() {
                    actions.push(UserAction::OpenCreateRoom);
                }
            });
        }
    });
    ui.add_space(6.0);

    match rooms_empty_state(view.rooms.is_empty(), view.rooms_error) {
        Some(RoomsEmptyState::Loading) => {
            ui.weak("Carregando salas…");
        }
        Some(RoomsEmptyState::Error) => {
            ui.label(
                RichText::new("Sem conexão com o servidor")
                    .size(13.0)
                    .color(theme::TEXT_WEAK),
            );
            ui.add_space(6.0);
            if ui.button("Tentar novamente").clicked() {
                actions.push(UserAction::RefreshRooms);
            }
        }
        None => {}
    }

    let room_count = view.rooms.len();
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            for (room_idx, summary, depth) in sidebar_order(view.rooms) {
                let is_current = view.current_room == Some(summary.name.as_str());
                let row_resp = room_row(
                    ui,
                    summary.display_title(),
                    summary.occupant_count(),
                    is_current,
                    summary.locked,
                    f32::from(depth) * CHILD_INDENT,
                );
                if row_resp.clicked() && !is_current {
                    let action = if view.current_room.is_some() {
                        UserAction::SwitchRoom(summary.name.clone())
                    } else {
                        UserAction::JoinRoom(summary.name.clone())
                    };
                    actions.push(action);
                }
                if view.moderation.can_manage_server() {
                    row_resp.context_menu(|ui| {
                        if ui.button("Editar").clicked() {
                            actions.push(UserAction::OpenEditRoom(summary.name.clone()));
                            ui.close();
                        }
                        if ui
                            .add_enabled(room_idx > 0, egui::Button::new("Mover para cima"))
                            .clicked()
                        {
                            actions.push(UserAction::MoveRoomUp(summary.name.clone()));
                            ui.close();
                        }
                        if ui
                            .add_enabled(
                                room_idx + 1 < room_count,
                                egui::Button::new("Mover para baixo"),
                            )
                            .clicked()
                        {
                            actions.push(UserAction::MoveRoomDown(summary.name.clone()));
                            ui.close();
                        }
                        ui.separator();
                        if ui
                            .button(RichText::new("Apagar").color(theme::ERROR))
                            .clicked()
                        {
                            actions.push(UserAction::OpenDeleteRoom(summary.name.clone()));
                            ui.close();
                        }
                    });
                }
                let occupants = visible_occupants(summary, is_current, view.participants);
                if !occupants.is_empty() {
                    ui.add_space(2.0);
                    let can_moderate = view.moderation.can_moderate_room(&summary.name);
                    let names: Vec<&str> =
                        occupants.iter().map(|(name, _)| name.as_str()).collect();
                    for (idx, (name, voice)) in occupants.iter().enumerate() {
                        let speaking = is_occupant_speaking(is_current, name, view.participants);
                        let target = occupant_menu_target(
                            is_current,
                            can_moderate,
                            idx,
                            name,
                            &names,
                            summary,
                            &view,
                        );
                        let row_id = target.map_or_else(
                            || egui::IdSalt::new(("occupant_row_anon", &summary.name, idx, name)),
                            |target| {
                                egui::IdSalt::new(("occupant_row", &summary.name, target.identity))
                            },
                        );
                        ui.push_id(row_id, |ui| {
                            occupant_row(
                                ui,
                                name,
                                *voice,
                                speaking,
                                depth,
                                target,
                                OccupantAdminCtx {
                                    is_admin: can_moderate,
                                    share: view.share,
                                    current_room: &summary.name,
                                    rooms: view.rooms,
                                },
                                actions,
                            );
                        });
                    }
                    ui.add_space(6.0);
                } else {
                    ui.add_space(4.0);
                }
            }
        });
}

const CHILD_INDENT: f32 = 16.0;

fn room_row(
    ui: &mut egui::Ui,
    name: &str,
    count: usize,
    is_current: bool,
    locked: bool,
    indent: f32,
) -> egui::Response {
    let desired = Vec2::new(ui.available_width(), 44.0);
    let (full, response) = ui.allocate_exact_size(desired, Sense::click());
    let rect = full.with_min_x(full.left() + indent);
    if ui.is_rect_visible(rect) {
        let painter = ui.painter().clone();
        let hovered = ui.ctx().dragged_id().is_none() && ui.rect_contains_pointer(rect);
        let bg = if is_current {
            theme::ACTIVE_ROOM_BG
        } else if hovered {
            theme::CONTROL
        } else {
            Color32::TRANSPARENT
        };
        if bg != Color32::TRANSPARENT {
            painter.rect_filled(rect, CornerRadius::same(8), bg);
        }
        let (name_font, name_color) = if is_current {
            (theme::semibold(15.0), theme::ACCENT_TEXT)
        } else {
            (egui::FontId::proportional(15.0), theme::TEXT)
        };
        let count_color = if is_current {
            theme::ACCENT_TEXT
        } else {
            theme::TEXT_WEAK
        };
        let count_space = if locked { 54.0 } else { 36.0 };
        let left_rect = egui::Rect::from_min_max(
            egui::pos2(rect.left() + 12.0, rect.top()),
            egui::pos2(
                (rect.right() - count_space).max(rect.left() + 32.0),
                rect.bottom(),
            ),
        );
        if locked {
            let icon = egui::Rect::from_center_size(
                egui::pos2(rect.right() - 40.0, rect.center().y),
                Vec2::splat(13.0),
            );
            icons::padlock(&painter, icon, count_color);
            let lock_resp = ui.interact(
                icon.expand(4.0),
                response.id.with("padlock"),
                Sense::hover(),
            );
            lock_resp.on_hover_text("Sala protegida por senha");
        }
        ui.scope_builder(egui::UiBuilder::new().max_rect(left_rect), |ui| {
            ui.set_clip_rect(left_rect.intersect(ui.clip_rect()));
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add(
                    egui::Label::new(RichText::new(name).font(name_font).color(name_color))
                        .truncate()
                        .selectable(false),
                );
            });
        });
        let right_pos = egui::pos2(rect.right() - 12.0, rect.center().y);
        painter.text(
            right_pos,
            egui::Align2::RIGHT_CENTER,
            count.to_string(),
            egui::FontId::proportional(12.0),
            count_color,
        );
    }
    response
}

#[derive(Clone, Copy)]
struct OccupantMenuTarget<'a> {
    identity: &'a str,
    volume: Option<u16>,
}

struct OccupantAdminCtx<'a> {
    is_admin: bool,
    share: Option<&'a ShareState>,
    current_room: &'a str,
    rooms: &'a [RoomSummary],
}

const VOICE_ICON_SIZE: f32 = 13.0;

#[expect(
    clippy::too_many_arguments,
    reason = "egui row renderer takes occupant voice state, depth, menu target and actions directly"
)]
fn occupant_row(
    ui: &mut egui::Ui,
    name: &str,
    voice: VoiceState,
    speaking: bool,
    depth: u8,
    target: Option<OccupantMenuTarget<'_>>,
    admin: OccupantAdminCtx<'_>,
    actions: &mut Vec<UserAction>,
) {
    let interactive = target.is_some();
    let sense = if interactive {
        Sense::click()
    } else {
        Sense::hover()
    };
    let row_rect = egui::Rect::from_min_size(
        ui.cursor().min,
        Vec2::new(ui.available_width(), ui.spacing().interact_size.y),
    );
    let menu_open = target.is_some_and(|target| {
        is_volume_menu_open(ui.ctx(), VolumeMenuScope::Sidebar, target.identity)
    });
    let highlight_rect = row_rect.with_min_x(row_rect.left() + f32::from(depth) * CHILD_INDENT);
    let row_hovered = interactive
        && (menu_open
            || (ui.ctx().dragged_id().is_none() && ui.rect_contains_pointer(highlight_rect)));
    if row_hovered && ui.is_rect_visible(highlight_rect) {
        ui.painter()
            .rect_filled(highlight_rect, CornerRadius::same(6), theme::CONTROL);
    }

    let has_volume = target.is_some_and(|target| target.volume.is_some());
    let trigger_label = if has_volume {
        "Ajustar volume"
    } else {
        "Moderar participante"
    };
    let mut trigger_resp = None;
    let row_response = ui
        .scope_builder(
            egui::UiBuilder::new()
                .max_rect(row_rect)
                .layout(Layout::left_to_right(Align::Center))
                .sense(sense),
            |ui| {
                ui.set_min_width(ui.available_width());
                ui.add_space(occupant_indent(depth));
                let (dot_rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                let dot_color = if speaking {
                    theme::SPEAKING
                } else {
                    theme::INACTIVE_DOT
                };
                ui.painter()
                    .circle_filled(dot_rect.center(), 4.0, dot_color);
                let text_color = if speaking {
                    theme::TEXT
                } else {
                    theme::TEXT_WEAK
                };
                let volume_badge = target
                    .and_then(|target| target.volume)
                    .and_then(|volume| participant_volume_badge(volume, false));
                let icon_count = u8::from(voice.muted) + u8::from(voice.deafened);
                let icons_width = f32::from(icon_count) * (VOICE_ICON_SIZE + 4.0);
                let badge_width = if volume_badge.is_some() { 44.0 } else { 0.0 };
                let trigger_width = if row_hovered { 24.0 } else { 0.0 };
                let max_name_width =
                    (ui.available_width() - badge_width - icons_width - trigger_width).max(24.0);
                ui.scope(|ui| {
                    ui.set_max_width(max_name_width);
                    let mut label =
                        egui::Label::new(RichText::new(name).size(13.0).color(text_color))
                            .truncate();
                    if interactive {
                        label = label.selectable(false);
                    }
                    ui.add(label);
                });
                if let Some(badge) = volume_badge {
                    ui.label(RichText::new(badge).size(11.0).color(theme::TEXT_WEAK));
                }
                if voice.muted {
                    let (rect, response) =
                        ui.allocate_exact_size(Vec2::splat(VOICE_ICON_SIZE), Sense::hover());
                    icons::mic(ui.painter(), rect, theme::TEXT_WEAK, true);
                    response.on_hover_text("Microfone desligado");
                }
                if voice.deafened {
                    let (rect, response) =
                        ui.allocate_exact_size(Vec2::splat(VOICE_ICON_SIZE), Sense::hover());
                    icons::headphones(ui.painter(), rect, theme::TEXT_WEAK, true);
                    response.on_hover_text("Fone desligado");
                }
                if row_hovered {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        trigger_resp = Some(menu_trigger_button(
                            ui,
                            Vec2::new(20.0, 22.0),
                            menu_open,
                            true,
                            trigger_label,
                        ));
                    });
                }
            },
        )
        .response;

    if let Some(target) = target {
        let is_sharing = has_volume
            && admin
                .share
                .is_some_and(|share| share.is_sharing_remote(target.identity));
        participant_volume_menu(
            &row_response,
            ParticipantMenuCtx {
                scope: VolumeMenuScope::Sidebar,
                identity: target.identity,
                current_volume: target.volume,
                is_admin: admin.is_admin,
                is_sharing,
                current_room: admin.current_room,
                rooms: admin.rooms,
                trigger_response: trigger_resp.as_ref(),
            },
            actions,
        );
        let tooltip = if has_volume {
            VOLUME_MENU_TOOLTIP
        } else {
            ADMIN_MENU_TOOLTIP
        };
        row_response.on_hover_text(tooltip);
    }
}

fn occupant_menu_target<'a>(
    is_current: bool,
    can_moderate: bool,
    idx: usize,
    name: &str,
    names: &[&str],
    summary: &'a RoomSummary,
    view: &RoomsListView<'a>,
) -> Option<OccupantMenuTarget<'a>> {
    if is_current {
        return occupant_volume_target(
            is_current,
            name,
            names,
            view.participants,
            view.local_identity,
        )
        .map(|participant| OccupantMenuTarget {
            identity: &participant.identity,
            volume: Some(participant_volume_for(
                view.participant_volumes,
                &participant.identity,
            )),
        });
    }
    if !can_moderate || summary.identities.len() != summary.participants.len() {
        return None;
    }
    summary
        .identity_of(idx)
        .filter(|id| view.local_identity.is_empty() || *id != view.local_identity)
        .map(|identity| OccupantMenuTarget {
            identity,
            volume: None,
        })
}

fn occupant_volume_target<'a>(
    is_current_room: bool,
    name: &str,
    summary_participants: &[&str],
    current_participants: &'a [ParticipantView],
    local_identity: &str,
) -> Option<&'a ParticipantView> {
    if !is_current_room {
        return None;
    }
    if summary_participants
        .iter()
        .filter(|candidate| **candidate == name)
        .count()
        != 1
    {
        return None;
    }
    let mut matches = current_participants.iter().filter(|p| p.name == name);
    let target = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    let is_self = !local_identity.is_empty() && target.identity == local_identity;
    if is_self { None } else { Some(target) }
}

fn is_occupant_speaking(
    is_current_room: bool,
    name: &str,
    current_participants: &[ParticipantView],
) -> bool {
    is_current_room
        && current_participants
            .iter()
            .any(|p| p.name == name && p.speaking)
}

/// A locked room the server hides is still listed for whoever is inside it, from the live participants.
/// In the current room the live microphone and headphones state wins over the last `/rooms` poll.
fn visible_occupants(
    summary: &RoomSummary,
    is_current: bool,
    participants: &[ParticipantView],
) -> Vec<(String, VoiceState)> {
    let live_voice = |p: &ParticipantView| VoiceState {
        muted: p.muted,
        deafened: p.deafened,
    };
    if is_current && summary.locked && summary.participants.is_empty() {
        return participants
            .iter()
            .map(|p| (p.name.clone(), live_voice(p)))
            .collect();
    }
    summary
        .participants
        .iter()
        .enumerate()
        .map(|(idx, name)| {
            let live = participants
                .iter()
                .find(|p| is_current && p.name == *name)
                .map(live_voice);
            (name.clone(), live.unwrap_or_else(|| summary.voice_of(idx)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn participant(identity: &str, name: &str) -> ParticipantView {
        ParticipantView {
            identity: identity.to_owned(),
            name: name.to_owned(),
            muted: false,
            deafened: false,
            speaking: false,
            avatar_version: None,
        }
    }

    #[test]
    fn occupant_speaking_is_true_only_in_current_room_when_speaking() {
        let list = vec![ParticipantView {
            identity: "id-ana".to_owned(),
            name: "Ana".to_owned(),
            muted: false,
            deafened: false,
            speaking: true,
            avatar_version: None,
        }];
        assert!(is_occupant_speaking(true, "Ana", &list));
        assert!(!is_occupant_speaking(false, "Ana", &list));
        assert!(!is_occupant_speaking(true, "Bruno", &list));
    }

    #[test]
    fn locked_room_lists_live_participants_only_for_whoever_is_inside() {
        let hidden = RoomSummary {
            name: "vip".to_owned(),
            participant_count: 2,
            locked: true,
            ..RoomSummary::default()
        };
        let live = vec![
            participant("id-self", "Lucas"),
            participant("id-ana", "Ana"),
        ];
        let names = |occupants: Vec<(String, VoiceState)>| -> Vec<String> {
            occupants.into_iter().map(|(name, _)| name).collect()
        };
        assert_eq!(
            names(visible_occupants(&hidden, true, &live)),
            vec!["Lucas", "Ana"]
        );
        assert!(visible_occupants(&hidden, false, &live).is_empty());
        let open = RoomSummary {
            participants: vec!["Bia".to_owned()],
            ..hidden.clone()
        };
        assert_eq!(names(visible_occupants(&open, true, &live)), vec!["Bia"]);
    }

    #[test]
    fn occupant_voice_comes_from_the_live_list_in_the_current_room_and_the_poll_elsewhere() {
        let off = VoiceState {
            muted: true,
            deafened: true,
        };
        let summary = RoomSummary {
            name: "geral".to_owned(),
            participants: vec!["Ana".to_owned(), "Bia".to_owned()],
            voice: vec![VoiceState::default(), off],
            ..RoomSummary::default()
        };
        let mut ana = participant("id-ana", "Ana");
        ana.deafened = true;
        let live = vec![ana, participant("id-bia", "Bia")];
        let voices = |is_current| -> Vec<VoiceState> {
            visible_occupants(&summary, is_current, &live)
                .into_iter()
                .map(|(_, voice)| voice)
                .collect()
        };
        assert_eq!(
            voices(false),
            vec![VoiceState::default(), off],
            "another room uses the polled state"
        );
        assert_eq!(
            voices(true),
            vec![
                VoiceState {
                    muted: false,
                    deafened: true
                },
                VoiceState::default()
            ],
            "the current room uses the live state"
        );
        let old_server = RoomSummary {
            voice: Vec::new(),
            ..summary.clone()
        };
        assert!(
            visible_occupants(&old_server, false, &live)
                .iter()
                .all(|(_, voice)| *voice == VoiceState::default())
        );
    }

    #[test]
    fn occupant_volume_target_matches_unique_remote_in_current_room() {
        let summary = vec!["Lucas", "Ana"];
        let participants = vec![
            participant("id-self", "Lucas"),
            participant("id-ana", "Ana"),
        ];

        let target = occupant_volume_target(true, "Ana", &summary, &participants, "id-self");
        assert_eq!(target.map(|p| p.identity.as_str()), Some("id-ana"));
        assert!(
            occupant_volume_target(true, "Lucas", &summary, &participants, "id-self").is_none()
        );
        assert!(occupant_volume_target(false, "Ana", &summary, &participants, "id-self").is_none());
        assert!(
            occupant_volume_target(true, "Bruno", &summary, &participants, "id-self").is_none()
        );
    }

    #[test]
    fn occupant_volume_target_skips_duplicate_names_in_participants_or_summary() {
        let summary = vec!["Ana", "Ana", "Bruno"];
        let two_remotes = vec![
            participant("id-self", "Lucas"),
            participant("id-ana-1", "Ana"),
            participant("id-ana-2", "Ana"),
            participant("id-bruno", "Bruno"),
        ];
        assert!(occupant_volume_target(true, "Ana", &summary, &two_remotes, "id-self").is_none());
        assert_eq!(
            occupant_volume_target(true, "Bruno", &summary, &two_remotes, "id-self")
                .map(|p| p.identity.as_str()),
            Some("id-bruno")
        );

        let summary_single_ana = vec!["Ana"];
        let self_and_remote_same_name = vec![
            participant("id-self", "Ana"),
            participant("id-remote-ana", "Ana"),
        ];
        assert!(
            occupant_volume_target(
                true,
                "Ana",
                &summary_single_ana,
                &self_and_remote_same_name,
                "id-self"
            )
            .is_none()
        );

        let single_remote = vec![participant("id-ana-1", "Ana")];
        assert!(occupant_volume_target(true, "Ana", &summary, &single_remote, "id-self").is_none());
    }

    #[test]
    fn occupant_indent_scales_with_room_depth() {
        assert_eq!(occupant_indent(0), 20.0);
        assert_eq!(occupant_indent(1), 36.0);
        assert_eq!(occupant_indent(2), 52.0);
    }

    #[test]
    fn rooms_empty_state_distinguishes_loading_from_server_error() {
        assert_eq!(rooms_empty_state(false, None), None);
        assert_eq!(rooms_empty_state(false, Some("erro")), None);
        assert_eq!(
            rooms_empty_state(true, None),
            Some(RoomsEmptyState::Loading)
        );
        assert_eq!(
            rooms_empty_state(true, Some("sem conexão")),
            Some(RoomsEmptyState::Error)
        );
    }

    #[test]
    fn remote_room_occupant_menu_shows_admin_actions_without_volume_and_omits_target_room() {
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;

        struct SidebarHarness {
            current_room: Option<String>,
            local_identity: String,
            participants: Vec<ParticipantView>,
            volumes: BTreeMap<String, u16>,
            rooms: Vec<RoomSummary>,
            moderation: ModerationScope,
            actions: Vec<UserAction>,
        }

        let rooms = vec![
            RoomSummary {
                name: "geral".to_owned(),
                title: "Geral".to_owned(),
                participants: vec!["Lucas".to_owned(), "Ana".to_owned()],
                identities: vec!["id-self".to_owned(), "id-ana".to_owned()],
                participant_count: 2,
                ..RoomSummary::default()
            },
            RoomSummary {
                name: "jogos".to_owned(),
                title: "Jogos".to_owned(),
                participants: vec!["Carla".to_owned()],
                identities: vec!["id-carla".to_owned()],
                participant_count: 1,
                ..RoomSummary::default()
            },
            RoomSummary {
                name: "afk".to_owned(),
                title: "AFK".to_owned(),
                ..RoomSummary::default()
            },
            RoomSummary {
                name: "legado".to_owned(),
                title: "Legado".to_owned(),
                participants: vec!["Duda".to_owned()],
                participant_count: 1,
                ..RoomSummary::default()
            },
        ];

        let mut harness = Harness::builder()
            .with_size(Vec2::new(320.0, 500.0))
            .with_accessibility_check(false)
            .with_context_setup(theme::install)
            .build_ui_state(
                |ui, state: &mut SidebarHarness| {
                    rooms_list(
                        ui,
                        RoomsListView {
                            current_room: state.current_room.as_deref(),
                            local_identity: &state.local_identity,
                            participants: &state.participants,
                            share: None,
                            participant_volumes: &state.volumes,
                            rooms: &state.rooms,
                            rooms_error: None,
                            moderation: &state.moderation,
                        },
                        &mut state.actions,
                    );
                },
                SidebarHarness {
                    current_room: Some("geral".to_owned()),
                    local_identity: "id-self".to_owned(),
                    participants: vec![
                        participant("id-self", "Lucas"),
                        participant("id-ana", "Ana"),
                    ],
                    volumes: BTreeMap::new(),
                    rooms,
                    moderation: ModerationScope {
                        is_global_admin: true,
                        moderated_rooms: Vec::new(),
                    },
                    actions: Vec::new(),
                },
            );
        harness.run_steps(2);

        // Missing identity (old server) never opens a menu even for active admin.
        harness.get_by_label("Duda").hover();
        harness.run_steps(2);
        assert!(harness.query_by_label("Moderar participante").is_none());

        // Remote occupant with known identity ("Carla" in "Jogos") opens admin-only menu.
        harness.get_by_label("Carla").hover();
        harness.run_steps(2);
        harness.get_by_label("Moderar participante").click();
        harness.run_steps(4);

        assert!(is_volume_menu_open(
            &harness.ctx,
            VolumeMenuScope::Sidebar,
            "id-carla"
        ));
        assert!(harness.query_by_label("Volume").is_none());
        assert!(harness.query_by_label("Restaurar 100%").is_none());
        assert!(harness.query_by_label("Parar transmissão").is_none());
        assert!(harness.query_by_label("Desligar microfone dele").is_some());
        assert!(harness.query_by_label("Remover da sala").is_some());

        // "Mover para…" lists rooms except Carla's room ("Jogos").
        harness.get_by_label("Mover para…").click();
        harness.run_steps(4);
        assert_eq!(harness.query_all_by_label("Jogos").count(), 1);
        assert_eq!(harness.query_all_by_label("Geral").count(), 2);
        assert_eq!(harness.query_all_by_label("AFK").count(), 2);

        // Click "Geral" in the submenu (the second "Geral" label; first is the sidebar room row).
        let move_geral = harness
            .query_all_by_label("Geral")
            .last()
            .expect("Geral option in move submenu");
        move_geral.click();
        harness.run_steps(4);
        assert!(
            harness
                .state()
                .actions
                .contains(&UserAction::AdminMoveParticipant {
                    identity: "id-carla".to_owned(),
                    to_room: "geral".to_owned(),
                })
        );

        // Reopen on Carla and test mute + kick actions.
        harness.state_mut().actions.clear();
        harness.get_by_label("Carla").click_secondary();
        harness.run_steps(4);
        harness.get_by_label("Desligar microfone dele").click();
        harness.run_steps(4);
        assert!(
            harness
                .state()
                .actions
                .contains(&UserAction::AdminMuteParticipant {
                    identity: "id-carla".to_owned(),
                })
        );

        harness.state_mut().actions.clear();
        harness.get_by_label("Carla").click_secondary();
        harness.run_steps(4);
        harness.get_by_label("Remover da sala").click();
        harness.run_steps(4);
        assert!(
            harness
                .state()
                .actions
                .contains(&UserAction::OpenKickParticipant {
                    identity: "id-carla".to_owned(),
                })
        );

        // Current room occupant ("Ana") still keeps volume controls + admin actions.
        harness.get_by_label("Ana").click_secondary();
        harness.run_steps(4);
        assert!(harness.query_by_label("Volume").is_some());
        assert!(harness.query_by_label("Restaurar 100%").is_some());
        assert!(harness.query_by_label("Desligar microfone dele").is_some());

        // Non-admin does not open menu in another room.
        harness.state_mut().moderation = ModerationScope::default();
        harness.run_steps(2);
        harness.get_by_label("Carla").click_secondary();
        harness.run_steps(4);
        assert!(!is_volume_menu_open(
            &harness.ctx,
            VolumeMenuScope::Sidebar,
            "id-carla"
        ));

        // Admin in Lobby (no current room) can still open menu on Carla, and never on self.
        harness.state_mut().moderation = ModerationScope {
            is_global_admin: true,
            moderated_rooms: Vec::new(),
        };
        harness.state_mut().current_room = None;
        harness.state_mut().participants.clear();
        harness.run_steps(2);
        harness.get_by_label("Lucas").click_secondary();
        harness.run_steps(4);
        assert!(!is_volume_menu_open(
            &harness.ctx,
            VolumeMenuScope::Sidebar,
            "id-self"
        ));
        harness.get_by_label("Carla").click_secondary();
        harness.run_steps(4);
        assert!(is_volume_menu_open(
            &harness.ctx,
            VolumeMenuScope::Sidebar,
            "id-carla"
        ));
    }

    #[test]
    fn room_moderator_sees_moderation_menu_only_in_assigned_rooms_and_no_create_room_button() {
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;

        struct ModHarness {
            rooms: Vec<RoomSummary>,
            volumes: BTreeMap<String, u16>,
            moderation: ModerationScope,
            actions: Vec<UserAction>,
        }

        let rooms = vec![
            RoomSummary {
                name: "geral".to_owned(),
                title: "Geral".to_owned(),
                participants: vec!["Ana".to_owned()],
                identities: vec!["id-ana".to_owned()],
                participant_count: 1,
                ..RoomSummary::default()
            },
            RoomSummary {
                name: "jogos".to_owned(),
                title: "Jogos".to_owned(),
                participants: vec!["Carla".to_owned()],
                identities: vec!["id-carla".to_owned()],
                participant_count: 1,
                ..RoomSummary::default()
            },
        ];

        let mut harness = Harness::builder()
            .with_size(Vec2::new(320.0, 420.0))
            .with_accessibility_check(false)
            .with_context_setup(theme::install)
            .build_ui_state(
                |ui, state: &mut ModHarness| {
                    rooms_list(
                        ui,
                        RoomsListView {
                            current_room: None,
                            local_identity: "id-self",
                            participants: &[],
                            share: None,
                            participant_volumes: &state.volumes,
                            rooms: &state.rooms,
                            rooms_error: None,
                            moderation: &state.moderation,
                        },
                        &mut state.actions,
                    );
                },
                ModHarness {
                    rooms,
                    volumes: BTreeMap::new(),
                    moderation: ModerationScope {
                        is_global_admin: false,
                        moderated_rooms: vec!["geral".to_owned()],
                    },
                    actions: Vec::new(),
                },
            );
        harness.run_steps(2);

        // Room moderator does not see the "+" create room button or room CRUD context menu.
        assert!(harness.query_by_label("+").is_none());
        harness.get_by_label("Geral").click_secondary();
        harness.run_steps(2);
        assert!(harness.query_by_label("Editar").is_none());
        assert!(harness.query_by_label("Apagar").is_none());

        // Cannot moderate occupant in unassigned room "Jogos".
        harness.get_by_label("Carla").click_secondary();
        harness.run_steps(3);
        assert!(!is_volume_menu_open(
            &harness.ctx,
            VolumeMenuScope::Sidebar,
            "id-carla"
        ));

        // Can moderate occupant in assigned room "Geral".
        harness.get_by_label("Ana").click_secondary();
        harness.run_steps(4);
        assert!(is_volume_menu_open(
            &harness.ctx,
            VolumeMenuScope::Sidebar,
            "id-ana"
        ));
        assert!(harness.query_by_label("Desligar microfone dele").is_some());
        assert!(harness.query_by_label("Remover da sala").is_some());
    }
}
