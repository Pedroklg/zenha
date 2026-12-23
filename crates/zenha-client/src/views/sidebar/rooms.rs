//! Sidebar room list and its occupant rows.

use std::collections::{BTreeMap, BTreeSet};

use eframe::egui::{
    self, Align, Color32, CornerRadius, Layout, RichText, Sense, Stroke, StrokeKind, Vec2,
};
use zenha_protocol::{RoomSummary, VoiceState};

use crate::icons;
use crate::state::{
    AdminState, LocalShare, ShareState, UserAction, participant_volume_for, sidebar_order,
};
use crate::theme;
use crate::ui_model::ParticipantView;
use crate::views::participant_menu::{
    ParticipantMenuCtx, StreamMenu, is_participant_menu_open, participant_menu,
    participant_volume_badge,
};

const ROOM_ROW_HEIGHT: f32 = 38.0;
const OCCUPANT_ROW_HEIGHT: f32 = 28.0;
const OCCUPANT_AVATAR_SIZE: f32 = 20.0;
const ROW_ICON_SIZE: f32 = 14.0;
const CHILD_INDENT: f32 = 16.0;
const FOLD_BUTTON_SIZE: f32 = 24.0;
const SPEAKING_FADE_IN: f32 = 0.08;
const SPEAKING_FADE_OUT: f32 = 0.25;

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
    pub(super) stream_volume: u8,
    pub(super) participant_volumes: &'a BTreeMap<String, u16>,
    pub(super) rooms: &'a [RoomSummary],
    pub(super) collapsed_rooms: &'a BTreeSet<String>,
    pub(super) rooms_error: Option<&'a str>,
    pub(super) moderation: &'a AdminState,
}

pub(super) fn rooms_list(
    ui: &mut egui::Ui,
    view: RoomsListView<'_>,
    actions: &mut Vec<UserAction>,
) {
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
            ui.spacing_mut().item_spacing.y = 0.0;
            for (room_idx, summary, depth) in sidebar_order(view.rooms) {
                let is_current = view.current_room == Some(summary.name.as_str());
                if depth > 0 && !is_current && is_folded(&view, summary) {
                    continue;
                }
                let occupants = visible_occupants(summary, is_current, view.participants);
                let mut hidden_count = if occupants.is_empty() {
                    summary.occupant_count()
                } else {
                    0
                };
                let mut children = view
                    .rooms
                    .iter()
                    .filter(|r| depth == 0 && r.parent.as_ref() == Some(&summary.name))
                    .peekable();
                let collapsed = children
                    .peek()
                    .is_some()
                    .then(|| view.collapsed_rooms.contains(&summary.name));
                if collapsed == Some(true) {
                    hidden_count += children
                        .filter(|r| view.current_room != Some(r.name.as_str()))
                        .map(RoomSummary::occupant_count)
                        .sum::<usize>();
                }
                let (row_resp, toggled) = room_row(
                    ui,
                    summary.display_title(),
                    hidden_count,
                    is_current,
                    summary.locked,
                    f32::from(depth) * CHILD_INDENT,
                    collapsed,
                );
                if toggled {
                    actions.push(UserAction::ToggleRoomCollapsed(summary.name.clone()));
                }
                if row_resp.clicked() && !is_current {
                    let action = if view.current_room.is_some() {
                        UserAction::SwitchRoom(summary.name.clone())
                    } else {
                        UserAction::JoinRoom(summary.name.clone())
                    };
                    actions.push(action);
                }
                if view.moderation.is_global_admin() {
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
                let names: Vec<&str> = occupants.iter().map(|(name, _)| name.as_str()).collect();
                for (idx, (name, voice)) in occupants.iter().enumerate() {
                    let live = unique_live(is_current, name, &names, view.participants);
                    let menu = occupant_menu(is_current, idx, live, summary, &view);
                    let row_id = menu.as_ref().map_or_else(
                        || egui::IdSalt::new(("occupant_row_anon", &summary.name, idx, name)),
                        |menu| egui::IdSalt::new(("occupant_row", &summary.name, menu.identity)),
                    );
                    let occupant = Occupant {
                        name,
                        voice: *voice,
                        speaking: is_occupant_speaking(is_current, name, view.participants),
                        sharing: live.is_some_and(|p| is_sharing(&view, &p.identity)),
                        live,
                    };
                    ui.push_id(row_id, |ui| {
                        occupant_row(ui, &occupant, depth, menu, actions)
                    });
                }
                ui.add_space(if occupants.is_empty() { 4.0 } else { 8.0 });
            }
        });
}

fn is_folded(view: &RoomsListView<'_>, room: &RoomSummary) -> bool {
    room.parent
        .as_ref()
        .is_some_and(|parent| view.collapsed_rooms.contains(parent))
}

/// `collapsed` is `None` for a room without child rooms. Returns the row and whether the
/// arrow that hides the child rooms was clicked.
fn room_row(
    ui: &mut egui::Ui,
    name: &str,
    count: usize,
    is_current: bool,
    locked: bool,
    indent: f32,
    collapsed: Option<bool>,
) -> (egui::Response, bool) {
    let desired = Vec2::new(ui.available_width(), ROOM_ROW_HEIGHT);
    let (full, response) = ui.allocate_exact_size(desired, Sense::click());
    let rect = full.with_min_x(full.left() + indent);
    let mut toggled = false;
    if ui.is_rect_visible(rect) {
        let painter = ui.painter().clone();
        let bg = if is_current {
            theme::ACTIVE_ROOM_BG
        } else if response.is_pointer_button_down_on() {
            theme::CONTROL_PRESSED
        } else if response.hovered() {
            theme::CONTROL
        } else {
            Color32::TRANSPARENT
        };
        if bg != Color32::TRANSPARENT {
            painter.rect_filled(rect, CornerRadius::same(8), bg);
        }
        focus_ring(ui, rect, &response);
        let (name_font, name_color) = if is_current {
            (theme::semibold(14.0), theme::ACCENT_TEXT)
        } else {
            (egui::FontId::proportional(14.0), theme::TEXT_SECONDARY)
        };
        let mut name_right = rect.right() - 10.0;
        if locked {
            let icon = egui::Rect::from_center_size(
                egui::pos2(rect.right() - 18.0, rect.center().y),
                Vec2::splat(14.0),
            );
            icons::padlock(&painter, icon, theme::TEXT_WEAK);
            let lock_resp = ui.interact(
                icon.expand(4.0),
                response.id.with("padlock"),
                Sense::hover(),
            );
            lock_resp.on_hover_text("Sala protegida por senha");
            name_right = icon.left() - 8.0;
        }
        if let Some(collapsed) = collapsed {
            let button = egui::Rect::from_center_size(
                egui::pos2(name_right - FOLD_BUTTON_SIZE * 0.5 + 4.0, rect.center().y),
                Vec2::splat(FOLD_BUTTON_SIZE),
            );
            toggled = fold_button(ui, button, response.id.with("fold"), name, collapsed);
            name_right = button.left() - 4.0;
        }
        if count > 0 {
            let count_rect = painter.text(
                egui::pos2(name_right, rect.center().y),
                egui::Align2::RIGHT_CENTER,
                count.to_string(),
                egui::FontId::proportional(12.0),
                theme::TEXT_WEAK,
            );
            name_right = count_rect.left() - 8.0;
        }
        let left_rect = rect
            .with_min_x(rect.left() + 10.0)
            .with_max_x(name_right.max(rect.left() + 10.0));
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
    }
    let label = if is_current {
        format!("Sala atual: {name}")
    } else {
        format!("Entrar em {name}")
    };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &label));
    (response, toggled)
}

fn fold_button(ui: &egui::Ui, rect: egui::Rect, id: egui::Id, room: &str, collapsed: bool) -> bool {
    let response = ui.interact(rect, id, Sense::click());
    let color = if response.hovered() {
        ui.painter()
            .rect_filled(rect, CornerRadius::same(6), theme::CONTROL_HOVER);
        theme::TEXT
    } else {
        theme::TEXT_WEAK
    };
    icons::chevron(ui.painter(), rect.shrink(4.0), color, collapsed);
    focus_ring(ui, rect, &response);
    let verb = if collapsed { "Mostrar" } else { "Recolher" };
    let label = format!("{verb} salas de {room}");
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &label));
    response.on_hover_text(&label).clicked()
}

fn focus_ring(ui: &egui::Ui, rect: egui::Rect, response: &egui::Response) {
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(1.5, theme::TEXT),
            StrokeKind::Inside,
        );
    }
}

struct Occupant<'a> {
    name: &'a str,
    voice: VoiceState,
    speaking: bool,
    sharing: bool,
    live: Option<&'a ParticipantView>,
}

fn occupant_row(
    ui: &mut egui::Ui,
    occupant: &Occupant<'_>,
    depth: u8,
    menu: Option<ParticipantMenuCtx<'_>>,
    actions: &mut Vec<UserAction>,
) {
    let sense = if menu.is_some() {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), OCCUPANT_ROW_HEIGHT), sense);
    if ui.is_rect_visible(rect) {
        let highlight = rect.with_min_x(rect.left() + f32::from(depth) * CHILD_INDENT);
        let menu_open = menu
            .as_ref()
            .is_some_and(|menu| is_participant_menu_open(ui.ctx(), menu.identity));
        if menu_open || (menu.is_some() && response.hovered()) {
            ui.painter()
                .rect_filled(highlight, CornerRadius::same(6), theme::CONTROL);
        }
        focus_ring(ui, highlight, &response);
        let inner = egui::Rect::from_min_max(
            egui::pos2(rect.left() + occupant_indent(depth), rect.top()),
            egui::pos2(rect.right() - 10.0, rect.bottom()),
        );
        let ring_id = response.id.with("speaking_ring");
        let builder = egui::UiBuilder::new()
            .max_rect(inner)
            .layout(Layout::right_to_left(Align::Center));
        ui.scope_builder(builder, |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let volume = menu.as_ref().and_then(|menu| menu.current_volume);
            occupant_status(ui, occupant, volume);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                occupant_avatar(ui, occupant, ring_id);
                ui.add(
                    egui::Label::new(RichText::new(occupant.name).size(13.0).color(
                        if occupant.speaking {
                            theme::TEXT
                        } else {
                            theme::TEXT_SECONDARY
                        },
                    ))
                    .truncate()
                    .selectable(false),
                );
            });
        });
    }
    if let Some(menu) = menu {
        let label = format!("Opções de {}", occupant.name);
        response
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), &label));
        participant_menu(response, menu, actions);
    }
}

/// Right-aligned status, drawn from the outer edge inwards.
fn occupant_status(ui: &mut egui::Ui, occupant: &Occupant<'_>, volume: Option<u16>) {
    let mut icon = |paint: &dyn Fn(&egui::Painter, egui::Rect), label: &str| {
        let (rect, response) = ui.allocate_exact_size(Vec2::splat(ROW_ICON_SIZE), Sense::hover());
        paint(ui.painter(), rect);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, label));
        response.on_hover_text(label);
    };
    let color = theme::TEXT_WEAK;
    if occupant.voice.deafened {
        icon(
            &|painter, rect| icons::headphones(painter, rect, color, true),
            "Fone desligado",
        );
    } else if occupant.voice.muted {
        icon(
            &|painter, rect| icons::mic(painter, rect, color, true),
            "Microfone desligado",
        );
    }
    if occupant.sharing {
        icon(
            &|painter, rect| icons::monitor(painter, rect, color),
            "Transmitindo a tela",
        );
    }
    if let Some(badge) = volume.and_then(|volume| participant_volume_badge(volume, false)) {
        ui.label(RichText::new(badge).size(11.0).color(color));
    }
}

fn occupant_avatar(ui: &mut egui::Ui, occupant: &Occupant<'_>, ring_id: egui::Id) {
    let size = OCCUPANT_AVATAR_SIZE;
    let center = egui::pos2(
        ui.available_rect_before_wrap().left() + size * 0.5,
        ui.available_rect_before_wrap().center().y,
    );
    if let Some(live) = occupant.live {
        theme::avatar(
            ui,
            size,
            &live.identity,
            &live.name,
            live.avatar_version.as_deref(),
        );
    } else {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
        let painter = ui.painter();
        painter.circle_filled(rect.center(), size * 0.5, theme::CONTROL_HOVER);
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            theme::initial(occupant.name),
            theme::semibold(8.0),
            theme::TEXT_SECONDARY,
        );
    }
    let fade = if occupant.speaking {
        SPEAKING_FADE_IN
    } else {
        SPEAKING_FADE_OUT
    };
    let ring = ui
        .ctx()
        .animate_bool_with_time(ring_id, occupant.speaking, fade);
    if ring > 0.0 {
        ui.painter().circle_stroke(
            center,
            size * 0.5 + 2.0,
            Stroke::new(2.0, theme::SPEAKING.gamma_multiply(ring)),
        );
    }
}

fn is_sharing(view: &RoomsListView<'_>, identity: &str) -> bool {
    view.share.is_some_and(|share| {
        share.is_sharing_remote(identity)
            || (identity == view.local_identity && share.local == LocalShare::Active)
    })
}

fn occupant_menu<'a>(
    is_current: bool,
    idx: usize,
    live: Option<&'a ParticipantView>,
    summary: &'a RoomSummary,
    view: &RoomsListView<'a>,
) -> Option<ParticipantMenuCtx<'a>> {
    let can_moderate = view.moderation.can_moderate_room(&summary.name);
    let is_self = |id: &str| !view.local_identity.is_empty() && id == view.local_identity;
    let menu = |identity, current_volume, stream| ParticipantMenuCtx {
        identity,
        current_volume,
        stream,
        is_admin: can_moderate,
        current_room: &summary.name,
        rooms: view.rooms,
    };
    if is_current {
        let id = live?.identity.as_str();
        if is_self(id) {
            return None;
        }
        let stream = view
            .share
            .filter(|share| share.is_sharing_remote(id))
            .map(|share| StreamMenu {
                watching: share.is_watching(id),
                volume: view.stream_volume,
            });
        let volume = participant_volume_for(view.participant_volumes, id);
        return Some(menu(id, Some(volume), stream));
    }
    if !can_moderate || summary.identities.len() != summary.participants.len() {
        return None;
    }
    summary
        .identity_of(idx)
        .filter(|id| !is_self(id))
        .map(|id| menu(id, None, None))
}

/// The live participant behind a listed name, only when the name is unique on both sides.
fn unique_live<'a>(
    is_current_room: bool,
    name: &str,
    listed_names: &[&str],
    participants: &'a [ParticipantView],
) -> Option<&'a ParticipantView> {
    if !is_current_room
        || listed_names
            .iter()
            .filter(|listed| **listed == name)
            .count()
            != 1
    {
        return None;
    }
    let mut matches = participants.iter().filter(|p| p.name == name);
    let found = matches.next()?;
    matches.next().is_none().then_some(found)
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
    fn unique_live_matches_one_name_in_the_current_room_and_skips_duplicates() {
        let ana = participant("id-ana", "Ana");
        let two_anas = vec![ana.clone(), participant("id-ana-2", "Ana")];
        let live = vec![participant("id-self", "Lucas"), ana];
        let found = |current, name, listed: &[&str], live: &[ParticipantView]| {
            unique_live(current, name, listed, live).map(|p| p.identity.clone())
        };

        let listed = ["Lucas", "Ana"];
        assert_eq!(
            found(true, "Ana", &listed, &live).as_deref(),
            Some("id-ana")
        );
        assert_eq!(
            found(true, "Lucas", &listed, &live).as_deref(),
            Some("id-self")
        );
        assert!(found(false, "Ana", &listed, &live).is_none());
        assert!(found(true, "Bruno", &listed, &live).is_none());
        assert!(found(true, "Ana", &["Ana", "Ana"], &live).is_none());
        assert!(found(true, "Ana", &["Ana"], &two_anas).is_none());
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
            moderation: AdminState,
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
                            stream_volume: 100,
                            participant_volumes: &state.volumes,
                            rooms: &state.rooms,
                            collapsed_rooms: &BTreeSet::new(),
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
                    moderation: AdminState {
                        is_global_admin: true,
                        active: true,
                        ..AdminState::default()
                    },
                    actions: Vec::new(),
                },
            );
        harness.run_steps(2);

        // Missing identity (old server) never opens a menu even for active admin.
        assert!(harness.query_by_label("Opções de Duda").is_none());

        // Remote occupant with known identity ("Carla" in "Jogos") opens admin-only menu.
        harness.get_by_label("Carla").click();
        harness.run_steps(4);

        assert!(is_participant_menu_open(&harness.ctx, "id-carla"));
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
        harness.state_mut().moderation = AdminState::default();
        harness.run_steps(2);
        harness.get_by_label("Carla").click_secondary();
        harness.run_steps(4);
        assert!(!is_participant_menu_open(&harness.ctx, "id-carla"));

        // Admin in Lobby (no current room) can still open menu on Carla, and never on self.
        harness.state_mut().moderation = AdminState {
            is_global_admin: true,
            active: true,
            ..AdminState::default()
        };
        harness.state_mut().current_room = None;
        harness.state_mut().participants.clear();
        harness.run_steps(2);
        harness.get_by_label("Lucas").click_secondary();
        harness.run_steps(4);
        assert!(!is_participant_menu_open(&harness.ctx, "id-self"));
        harness.get_by_label("Carla").click_secondary();
        harness.run_steps(4);
        assert!(is_participant_menu_open(&harness.ctx, "id-carla"));
    }

    #[test]
    fn collapsing_a_room_hides_its_children_but_the_current_one() {
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;

        let room = |name: &str, parent: Option<&str>, participant_count| RoomSummary {
            name: name.to_owned(),
            title: name.to_owned(),
            parent: parent.map(str::to_owned),
            participant_count,
            ..RoomSummary::default()
        };
        let rooms = [
            room("Mix", None, 0),
            room("Time 1", Some("Mix"), 0),
            room("Time 2", Some("Mix"), 3),
            room("Jogos", None, 0),
        ];
        let mut harness = Harness::builder()
            .with_size(Vec2::new(256.0, 400.0))
            .with_context_setup(theme::install)
            .build_ui_state(
                |ui, (collapsed, actions): &mut (BTreeSet<String>, Vec<UserAction>)| {
                    rooms_list(
                        ui,
                        RoomsListView {
                            current_room: Some("Time 1"),
                            local_identity: "id-self",
                            participants: &[],
                            share: None,
                            stream_volume: 100,
                            participant_volumes: &BTreeMap::new(),
                            rooms: &rooms,
                            collapsed_rooms: collapsed,
                            rooms_error: None,
                            moderation: &AdminState::default(),
                        },
                        actions,
                    );
                },
                (BTreeSet::new(), Vec::new()),
            );
        harness.run_steps(2);
        assert!(harness.query_by_label("Entrar em Time 2").is_some());
        assert!(harness.query_by_label("Recolher salas de Jogos").is_none());

        harness.get_by_label("Recolher salas de Mix").click();
        harness.run_steps(2);
        assert_eq!(
            harness.state().1,
            [UserAction::ToggleRoomCollapsed("Mix".to_owned())]
        );

        harness.state_mut().0.insert("Mix".to_owned());
        harness.run_steps(2);
        assert!(harness.query_by_label("Entrar em Time 2").is_none());
        assert!(harness.query_by_label("Sala atual: Time 1").is_some());
        assert!(harness.query_by_label("Entrar em Jogos").is_some());
        assert!(harness.query_by_label("Mostrar salas de Mix").is_some());
    }

    #[test]
    fn room_moderator_sees_moderation_menu_only_in_assigned_rooms_and_no_create_room_button() {
        use egui_kittest::Harness;
        use egui_kittest::kittest::Queryable;

        struct ModHarness {
            rooms: Vec<RoomSummary>,
            volumes: BTreeMap<String, u16>,
            moderation: AdminState,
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
                            stream_volume: 100,
                            participant_volumes: &state.volumes,
                            rooms: &state.rooms,
                            collapsed_rooms: &BTreeSet::new(),
                            rooms_error: None,
                            moderation: &state.moderation,
                        },
                        &mut state.actions,
                    );
                },
                ModHarness {
                    rooms,
                    volumes: BTreeMap::new(),
                    moderation: AdminState {
                        is_global_admin: false,
                        moderated_rooms: vec!["geral".to_owned()],
                        active: true,
                        ..AdminState::default()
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
        assert!(!is_participant_menu_open(&harness.ctx, "id-carla"));

        // Can moderate occupant in assigned room "Geral".
        harness.get_by_label("Ana").click_secondary();
        harness.run_steps(4);
        assert!(is_participant_menu_open(&harness.ctx, "id-ana"));
        assert!(harness.query_by_label("Desligar microfone dele").is_some());
        assert!(harness.query_by_label("Remover da sala").is_some());
    }
}
