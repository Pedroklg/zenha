//! Tests for the room text helpers and room/sidebar/watch layouts.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use eframe::egui;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use zenha_protocol::RoomSummary;

use crate::chat_images::ChatImages;
use crate::platform::settings::Settings;
use crate::state::{
    AccountState, AdminState, AppState, ConnectionStatus, LobbyVoiceState, LocalShare, RoomState,
    Screen, ShareState, UserAction, WatchState,
};
use crate::theme;
use crate::ui_model::{FeedHandle, FrameFeed, ParticipantView, UiEvent, UiFrame};
use crate::views::share::VideoRenderer;

use super::center::connection_banner_text;
use super::{
    ChatFit, chat_max_width_for_remaining, fit_chat, local_display_name, show, show_lobby,
};

struct EmptyFeed;

impl FrameFeed for EmptyFeed {
    fn take_newer(&self, _last_seen: &mut u64) -> Option<UiFrame> {
        None
    }
}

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

fn room_state_with(participants: Vec<ParticipantView>) -> RoomState {
    let settings = Settings {
        client_id: "id-self".to_owned(),
        display_name: "Lucas".to_owned(),
        token_server_url: "http://localhost:8080".to_owned(),
        ..Settings::default()
    };
    let mut app = AppState::new(&settings, Some("segredo".to_owned()));
    app.handle_action(UserAction::JoinRoom("geral".to_owned()));
    app.apply_event(UiEvent::Joined {
        room: "geral".to_owned(),
        local_identity: "id-self".to_owned(),
        participants,
    });
    match app.screen {
        Screen::InRoom(room) => *room,
        other => panic!("expected InRoom, got {other:?}"),
    }
}

struct RoomHarness {
    room: RoomState,
    rooms: Vec<RoomSummary>,
    renderer: VideoRenderer,
    preview: VideoRenderer,
    images: ChatImages,
    volumes: BTreeMap<String, u16>,
    stream_volume: u8,
    actions: Vec<UserAction>,
}

fn room_harness(size: (f32, f32), room: RoomState) -> Harness<'static, RoomHarness> {
    let rooms = vec![RoomSummary {
        name: "geral".to_owned(),
        title: "Geral".to_owned(),
        participants: room.participants.iter().map(|p| p.name.clone()).collect(),
        participant_count: 2,
        ..RoomSummary::default()
    }];
    let mut harness = Harness::builder()
        .with_size(egui::Vec2::new(size.0, size.1))
        .with_accessibility_check(false)
        .with_context_setup(theme::install)
        .build_ui_state(
            |ui, state: &mut RoomHarness| {
                state.actions.extend(show(
                    ui,
                    &mut state.room,
                    &state.rooms,
                    &BTreeSet::new(),
                    "voz.exemplo",
                    &mut state.renderer,
                    &mut state.preview,
                    &mut state.images,
                    state.stream_volume,
                    &state.volumes,
                    Some("Segure F9 para falar"),
                    None,
                    &AdminState::default(),
                    &mut AccountState::default(),
                ));
            },
            RoomHarness {
                room,
                rooms,
                renderer: VideoRenderer::default(),
                preview: VideoRenderer::default(),
                images: ChatImages::default(),
                volumes: BTreeMap::new(),
                stream_volume: 100,
                actions: Vec::new(),
            },
        );
    harness.run_steps(3);
    harness
}

fn click(harness: &mut Harness<'_, RoomHarness>, label: &str) -> Vec<UserAction> {
    harness.state_mut().actions.clear();
    harness.get_by_label(label).click();
    harness.run_steps(2);
    std::mem::take(&mut harness.state_mut().actions)
}

fn feed() -> FeedHandle {
    FeedHandle(Arc::new(EmptyFeed))
}

fn sharing_room(watching: Option<&str>) -> RoomState {
    let mut room = room_state_with(vec![
        participant("id-self", "Lucas"),
        participant("id-ana", "Ana"),
        participant("id-bia", "Bia"),
    ]);
    room.share.remote = vec!["id-ana".to_owned(), "id-bia".to_owned()];
    room.share.watching = watching.map(|identity| WatchState {
        identity: identity.to_owned(),
        feed: feed(),
        fullscreen: false,
        serial: 1,
    });
    room
}

#[test]
fn resolves_local_display_name_from_participants_or_fallback() {
    let list = vec![participant("id-1", "Lucas")];
    assert_eq!(local_display_name(&list, "id-1"), "Lucas");
    assert_eq!(local_display_name(&list, "id-2"), "id-2");
    assert_eq!(local_display_name(&list, ""), "Você");
}

#[test]
fn connection_banner_text_maps_non_connected_states() {
    assert_eq!(connection_banner_text(ConnectionStatus::Connected), None);
    assert_eq!(
        connection_banner_text(ConnectionStatus::Reconnecting),
        Some("Conexão perdida. Reconectando…")
    );
    assert_eq!(
        connection_banner_text(ConnectionStatus::Connecting),
        Some("Conectando à sala…")
    );
}

#[test]
fn chat_budget_protects_the_center_width() {
    assert_eq!(chat_max_width_for_remaining(900.0), Some(480.0));
    assert_eq!(chat_max_width_for_remaining(654.0), Some(314.0));
    assert_eq!(chat_max_width_for_remaining(580.0), Some(240.0));
    assert_eq!(chat_max_width_for_remaining(500.0), Some(240.0));
    assert_eq!(chat_max_width_for_remaining(460.0), None);
}

#[test]
fn chat_folds_only_while_watching_in_a_narrow_window_and_comes_back_after() {
    let idle = ChatFit::default();
    let (fit, open) = fit_chat(idle, 720.0, false, true);
    assert!(open, "narrow window without a stream keeps the chat");

    let (fit, open) = fit_chat(fit, 720.0, true, open);
    assert!(!open, "watching starts with the chat folded");
    let (fit, open) = fit_chat(fit, 720.0, true, open);
    assert!(!open);
    let (_, open) = fit_chat(fit, 720.0, false, open);
    assert!(open, "chat comes back when watching ends");

    let (fit, open) = fit_chat(fit, 720.0, true, true);
    assert!(open, "reopening by hand is respected");
    let (fit, open) = fit_chat(fit, 720.0, true, !open);
    let (_, open) = fit_chat(fit, 720.0, false, open);
    assert!(!open, "closing by hand is respected");

    let (fit, open) = fit_chat(idle, 900.0, true, true);
    assert!(open, "wide window keeps the chat beside the stream");
    let (_, open) = fit_chat(fit, 760.0, true, open);
    assert!(!open, "shrinking the window folds it");
}

#[test]
fn center_without_streams_is_just_notices_and_chat_at_the_minimum_window() {
    let mut room = room_state_with(vec![
        participant("id-self", "Lucas"),
        participant("id-ana", "Ana"),
    ]);
    room.status = ConnectionStatus::Reconnecting;
    room.chat.open = false;
    let missing = "Microfone escolhido está indisponível; usando o padrão do sistema.";
    room.missing_device_notice = Some(missing);
    let harness = room_harness((720.0, 440.0), room);

    for absent in ["Chat da sala", "Recolher chat", "Abrir chat", "Parar"] {
        assert!(harness.query_by_label(absent).is_none(), "{absent}");
    }
    for present in [
        "Conexão perdida. Reconectando…",
        missing,
        "Segure F9 para falar",
        "Sala atual: Geral",
    ] {
        assert!(harness.query_by_label(present).is_some(), "{present}");
    }
    let input = harness.get_by_role(egui::accesskit::Role::TextInput).rect();
    assert!(input.left() >= 216.0 && input.right() <= 720.0, "{input:?}");
    assert!(input.bottom() <= 440.0, "{input:?}");

    let brand = harness.get_by_label("Zenha").rect();
    let version = concat!("v", env!("CARGO_PKG_VERSION"), " · voz.exemplo");
    let subtitle = harness.get_by_label(version).rect();
    let first_room = harness.get_by_label("Sala atual: Geral").rect();
    assert!(brand.bottom() + 2.0 <= subtitle.top());
    assert!(subtitle.bottom() + 16.0 <= first_room.top());
    assert!(harness.query_all_by_label("Geral").any(|label| {
        first_room.contains(label.rect().center())
            && (brand.left() - label.rect().left()).abs() < 1.0
    }));

    let share = harness.get_by_label("Transmitir tela").rect();
    let leave = harness.get_by_label("Sair da sala").rect();
    let status = harness.get_by_label("Voz conectada").rect();
    let mic = harness.get_by_label("Desligar microfone").rect();
    assert!(share.right() <= status.left() && status.right() <= leave.left());
    assert!(leave.right() <= 216.0 && leave.bottom() < mic.top());
}

#[test]
fn each_shared_screen_gets_one_line_and_own_preview_starts_hidden() {
    let mut room = sharing_room(None);
    let share = ShareState::with_test_preview(feed(), true);
    room.share.local = share.local;
    room.share.preview = share.preview;
    room.share.preview_collapsed = true;
    let mut harness = room_harness((720.0, 600.0), room);

    let tops: Vec<f32> = [
        "Você está transmitindo",
        "Ana está transmitindo",
        "Bia está transmitindo",
    ]
    .iter()
    .map(|title| harness.get_by_label(title).rect().center().y)
    .collect();
    assert!((tops[1] - tops[0] - 48.0).abs() < 1.0, "{tops:?}");
    assert!((tops[2] - tops[1] - 48.0).abs() < 1.0, "{tops:?}");

    assert!(click(&mut harness, "Assistir Bia").contains(&UserAction::Watch("id-bia".to_owned())));
    assert!(click(&mut harness, "Ver prévia").contains(&UserAction::ToggleSharePreviewCollapsed));
    assert!(click(&mut harness, "Parar minha transmissão").contains(&UserAction::StopShare));
}

#[test]
fn watching_turns_the_line_into_controls_with_the_chat_beside() {
    let mut room = sharing_room(Some("id-ana"));
    room.chat.unread = 0;
    let mut harness = room_harness((1080.0, 600.0), room);

    assert!(harness.query_by_label("Chat da sala").is_some());
    assert!(harness.query_by_label("Abrir chat").is_none());
    assert!(harness.query_by_label("Bia está transmitindo").is_some());

    let title = harness.get_by_label("Tela de Ana").rect();
    let mute = harness.get_by_label("Silenciar transmissão").rect();
    let full = harness.get_by_label("Tela cheia").rect();
    let stop = harness.get_by_label("Parar de assistir").rect();
    let collapse = harness.get_by_label("Recolher chat").rect();
    assert!(title.right() <= mute.left() && mute.right() < full.left());
    assert!(full.right() < stop.left() && stop.right() <= collapse.left());
    assert!((title.center().y - stop.center().y).abs() <= 4.0);
    assert!((title.center().y - collapse.center().y).abs() <= 4.0);

    for (label, action) in [
        ("Silenciar transmissão", UserAction::ToggleStreamMute),
        ("Tela cheia", UserAction::ToggleFullscreen),
        ("Parar de assistir", UserAction::StopWatching),
        ("Assistir Bia", UserAction::Watch("id-bia".to_owned())),
        ("Recolher chat", UserAction::ToggleChat),
    ] {
        assert!(click(&mut harness, label).contains(&action), "{label}");
    }
}

#[test]
fn watching_in_the_default_window_folds_the_chat_and_shows_the_unread_badge() {
    let mut harness = room_harness((720.0, 600.0), sharing_room(None));
    assert!(harness.state().room.chat.open);

    harness.state_mut().room.share.watching = sharing_room(Some("id-ana")).share.watching;
    harness.state_mut().room.chat.unread = 12;
    harness.run_steps(3);
    assert!(harness.query_by_label("Chat da sala").is_none());
    let open = harness.get_by_label("Abrir chat").rect();
    let badge = harness.get_by_label("9+").rect();
    let stop = harness.get_by_label("Parar de assistir").rect();
    assert!(badge.center().x > open.center().x && badge.center().y < open.center().y);
    assert!(open.right() < stop.left() && stop.right() <= 720.0);
    assert!(click(&mut harness, "Abrir chat").contains(&UserAction::ToggleChat));

    harness.state_mut().room.chat.open = true;
    harness.run_steps(3);
    assert!(harness.query_by_label("Chat da sala").is_some());
    let stop = harness.get_by_label("Parar de assistir").rect();
    let collapse = harness.get_by_label("Recolher chat").rect();
    assert!(stop.right() <= collapse.left(), "{stop:?} vs {collapse:?}");
    assert!(harness.query_by_label("Tela de Ana").is_none());
    assert!(harness.query_by_label("Bia está transmitindo").is_none());
}

#[test]
fn lobby_shows_server_error_state_and_retry_button_in_sidebar() {
    let mut harness = Harness::builder()
        .with_size(egui::Vec2::new(900.0, 500.0))
        .with_accessibility_check(false)
        .with_context_setup(theme::install)
        .build_ui_state(
            |ui, actions: &mut Vec<UserAction>| {
                actions.extend(show_lobby(
                    ui,
                    "Lucas",
                    ("id-self", None),
                    LobbyVoiceState::default(),
                    &[],
                    &BTreeSet::new(),
                    "voz.exemplo",
                    Some("Falha ao conectar"),
                    None,
                    None,
                    &AdminState::default(),
                    &mut AccountState::default(),
                ));
            },
            Vec::new(),
        );
    harness.run_steps(2);

    assert!(
        harness
            .query_by_label("Sem conexão com o servidor")
            .is_some()
    );
    harness.get_by_label("Tentar novamente").click();
    harness.run_steps(2);
    assert!(harness.state().contains(&UserAction::RefreshRooms));
}

#[test]
fn lobby_hides_voice_panel_and_leave_button() {
    let rooms = vec![RoomSummary {
        name: "geral".to_owned(),
        title: "Geral".to_owned(),
        ..RoomSummary::default()
    }];
    let mut harness = Harness::builder()
        .with_size(egui::Vec2::new(900.0, 500.0))
        .with_accessibility_check(false)
        .with_context_setup(theme::install)
        .build_ui_state(
            |ui, actions: &mut Vec<UserAction>| {
                actions.extend(show_lobby(
                    ui,
                    "Lucas",
                    ("id-self", None),
                    LobbyVoiceState::default(),
                    &rooms,
                    &BTreeSet::new(),
                    "voz.exemplo",
                    None,
                    None,
                    None,
                    &AdminState::default(),
                    &mut AccountState::default(),
                ));
            },
            Vec::new(),
        );
    harness.run_steps(2);

    assert!(harness.query_by_label("Sair da sala").is_none());
    assert!(harness.query_by_label("Transmitir tela").is_none());
    assert!(harness.query_by_label("Voz conectada").is_none());
    assert!(harness.query_by_label("Configurações").is_some());
}

#[test]
fn sidebar_voice_panel_reflects_all_local_share_states() {
    let mut harness = room_harness(
        (900.0, 500.0),
        room_state_with(vec![participant("id-self", "Lucas")]),
    );
    assert!(harness.query_by_label("Voz conectada").is_some());
    assert!(click(&mut harness, "Transmitir tela").contains(&UserAction::OpenSharePicker));

    harness.state_mut().room.share.local = LocalShare::Starting;
    harness.run_steps(2);
    assert!(harness.query_by_label("Iniciando…").is_some());
    assert!(click(&mut harness, "Iniciando transmissão…").is_empty());

    harness.state_mut().room.share.local = LocalShare::Active;
    harness.run_steps(2);
    assert!(harness.query_by_label("Transmitindo").is_some());
    assert!(click(&mut harness, "Parar transmissão").contains(&UserAction::StopShare));
    assert!(click(&mut harness, "Sair da sala").contains(&UserAction::Leave));
}
