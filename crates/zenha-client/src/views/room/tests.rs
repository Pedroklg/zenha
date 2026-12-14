//! Tests for the room text helpers and room/sidebar/watch layouts.

use std::collections::BTreeMap;
use std::sync::Arc;

use eframe::egui;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use zenha_protocol::RoomSummary;

use crate::chat_images::ChatImages;
use crate::platform::settings::Settings;
use crate::state::{
    AppState, ConnectionStatus, LobbyVoiceState, LocalShare, RoomState, Screen, UserAction,
    WatchState,
};
use crate::theme;
use crate::ui_model::{FeedHandle, FrameFeed, ParticipantView, UiEvent, UiFrame};
use crate::views::share::VideoRenderer;

use super::center::{connection_banner_text, people_count_label};
use super::{
    chat_max_width_for_remaining, local_display_name, should_auto_collapse_chat, show, show_lobby,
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

#[test]
fn formats_people_count_in_portuguese() {
    assert_eq!(people_count_label(0), "0 pessoas na sala");
    assert_eq!(people_count_label(1), "1 pessoa na sala");
    assert_eq!(people_count_label(4), "4 pessoas na sala");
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
fn chat_budget_and_auto_collapse_protect_center_width() {
    assert_eq!(chat_max_width_for_remaining(900.0), Some(480.0));
    assert_eq!(chat_max_width_for_remaining(654.0), Some(314.0));
    assert_eq!(chat_max_width_for_remaining(580.0), Some(240.0));
    assert_eq!(chat_max_width_for_remaining(500.0), Some(240.0));
    assert_eq!(chat_max_width_for_remaining(460.0), None);

    assert!(!should_auto_collapse_chat(None, 760.0));
    assert!(!should_auto_collapse_chat(Some(760.0), 750.0));
    assert!(should_auto_collapse_chat(Some(800.0), 760.0));
    assert!(!should_auto_collapse_chat(Some(800.0), 800.0));
}

#[test]
fn minimum_window_800x440_keeps_voice_panel_and_header_count_visible_with_chat_open() {
    struct HarnessState {
        room: RoomState,
        rooms: Vec<RoomSummary>,
        renderer: VideoRenderer,
        preview: VideoRenderer,
        images: ChatImages,
        volumes: BTreeMap<String, u16>,
    }

    let mut room = room_state_with(vec![
        participant("id-self", "Lucas"),
        participant("id-ana", "Ana"),
    ]);
    room.status = ConnectionStatus::Reconnecting;
    room.missing_device_notice =
        Some("Microfone escolhido está indisponível; usando o padrão do sistema.");

    let rooms = vec![RoomSummary {
        name: "geral".to_owned(),
        title: "Sala com um título muito comprido para testar truncamento no cabeçalho".to_owned(),
        participant_count: 2,
        ..RoomSummary::default()
    }];

    let mut harness = Harness::builder()
        .with_size(egui::Vec2::new(800.0, 440.0))
        .with_accessibility_check(false)
        .with_context_setup(theme::install)
        .build_ui_state(
            |ui, state: &mut HarnessState| {
                let _ = show(
                    ui,
                    &mut state.room,
                    &state.rooms,
                    "voz.exemplo",
                    &mut state.renderer,
                    &mut state.preview,
                    &mut state.images,
                    100,
                    &state.volumes,
                    Some("Segure F9 para falar"),
                    None,
                    false,
                );
            },
            HarnessState {
                room,
                rooms,
                renderer: VideoRenderer::default(),
                preview: VideoRenderer::default(),
                images: ChatImages::default(),
                volumes: BTreeMap::new(),
            },
        );
    harness.run_steps(3);

    let share_btn = harness.get_by_label("Transmitir tela").rect();
    let leave_btn = harness.get_by_label("Sair da sala").rect();
    let voice_status = harness.get_by_label("Voz conectada").rect();
    let mic_btn = harness.get_by_label("Desligar microfone").rect();
    let people_lbl = harness.get_by_label("2 pessoas na sala").rect();
    let chat_btn = harness.get_by_label("Chat").rect();

    assert!(share_btn.left() >= 0.0);
    assert!(leave_btn.right() <= 216.0);
    assert!(share_btn.right() < leave_btn.left());
    assert!(share_btn.bottom() < mic_btn.top());
    assert!(leave_btn.bottom() < mic_btn.top());
    assert!(voice_status.left() >= share_btn.right());
    assert!(voice_status.right() <= leave_btn.left());
    assert!(people_lbl.right() < chat_btn.left());
    assert!(
        harness
            .query_by_label("Conexão perdida. Reconectando…")
            .is_some()
    );
    assert!(
        harness
            .query_by_label("Microfone escolhido está indisponível; usando o padrão do sistema.")
            .is_some()
    );
    assert!(harness.query_by_label("Segure F9 para falar").is_some());
}

#[test]
fn watching_mode_at_150_dpi_keeps_title_and_voice_controls_visible() {
    struct WatchHarness {
        room: RoomState,
        rooms: Vec<RoomSummary>,
        renderer: VideoRenderer,
        preview: VideoRenderer,
        images: ChatImages,
        volumes: BTreeMap<String, u16>,
        actions: Vec<UserAction>,
    }

    let mut ana = participant("id-ana", "Ana");
    ana.muted = true;
    let mut room = room_state_with(vec![participant("id-self", "Lucas"), ana]);
    room.share.remote = vec!["id-ana".to_owned()];
    room.share.watching = Some(WatchState {
        identity: "id-ana".to_owned(),
        feed: FeedHandle(Arc::new(EmptyFeed)),
        fullscreen: false,
        serial: 1,
    });

    let rooms = vec![RoomSummary {
        name: "geral".to_owned(),
        title: "Geral".to_owned(),
        participant_count: 2,
        ..RoomSummary::default()
    }];

    // 1366x768 at 150% DPI (~910x512 logical).
    let mut harness = Harness::builder()
        .with_size(egui::Vec2::new(910.0, 512.0))
        .with_accessibility_check(false)
        .with_context_setup(theme::install)
        .build_ui_state(
            |ui, state: &mut WatchHarness| {
                state.actions.extend(show(
                    ui,
                    &mut state.room,
                    &state.rooms,
                    "voz.exemplo",
                    &mut state.renderer,
                    &mut state.preview,
                    &mut state.images,
                    0,
                    &state.volumes,
                    None,
                    None,
                    false,
                ));
            },
            WatchHarness {
                room,
                rooms,
                renderer: VideoRenderer::default(),
                preview: VideoRenderer::default(),
                images: ChatImages::default(),
                volumes: BTreeMap::new(),
                actions: Vec::new(),
            },
        );
    harness.run_steps(3);

    assert!(harness.query_by_label("AO VIVO").is_some());
    assert!(harness.query_by_label("Tela de Ana").is_some());
    assert!(harness.query_by_label("Parar de assistir").is_some());
    let share_btn = harness.get_by_label("Transmitir tela").rect();
    let leave_btn = harness.get_by_label("Sair da sala").rect();
    let gear_btn = harness.get_by_label("Configurações").rect();
    assert!(share_btn.right() < leave_btn.left());
    assert!(leave_btn.right() <= 256.0);
    assert!(share_btn.bottom() < gear_btn.top());
    assert!(harness.query_by_label("Mutado").is_some());

    harness.get_by_label("Ativar som da transmissão").click();
    harness.run_steps(2);
    assert!(
        harness
            .state()
            .actions
            .contains(&UserAction::ToggleStreamMute)
    );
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
                    "voz.exemplo",
                    Some("Falha ao conectar"),
                    None,
                    None,
                    false,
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
fn participant_card_shows_sharing_and_muted_status_together() {
    struct GridHarness {
        room: RoomState,
        rooms: Vec<RoomSummary>,
        renderer: VideoRenderer,
        preview: VideoRenderer,
        images: ChatImages,
        volumes: BTreeMap<String, u16>,
    }

    let mut ana = participant("id-ana", "Ana");
    ana.muted = true;
    let mut room = room_state_with(vec![participant("id-self", "Lucas"), ana]);
    room.chat.open = false;
    room.share.remote = vec!["id-ana".to_owned()];

    let mut harness = Harness::builder()
        .with_size(egui::Vec2::new(900.0, 500.0))
        .with_accessibility_check(false)
        .with_context_setup(theme::install)
        .build_ui_state(
            |ui, state: &mut GridHarness| {
                let _ = show(
                    ui,
                    &mut state.room,
                    &state.rooms,
                    "voz.exemplo",
                    &mut state.renderer,
                    &mut state.preview,
                    &mut state.images,
                    100,
                    &state.volumes,
                    None,
                    None,
                    false,
                );
            },
            GridHarness {
                room,
                rooms: vec![RoomSummary {
                    name: "geral".to_owned(),
                    title: "Geral".to_owned(),
                    ..RoomSummary::default()
                }],
                renderer: VideoRenderer::default(),
                preview: VideoRenderer::default(),
                images: ChatImages::default(),
                volumes: BTreeMap::new(),
            },
        );
    harness.run_steps(2);

    assert!(harness.query_by_label("Transmitindo").is_some());
    assert!(harness.query_by_label("Assistir").is_some());
    // Check that the muted icon hover description was registered on the sharing card.
    assert!(
        harness
            .query_all_by_label("Microfone desligado")
            .next()
            .is_some()
    );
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
                    "voz.exemplo",
                    None,
                    None,
                    None,
                    false,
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
    struct VoiceHarness {
        room: RoomState,
        rooms: Vec<RoomSummary>,
        renderer: VideoRenderer,
        preview: VideoRenderer,
        images: ChatImages,
        volumes: BTreeMap<String, u16>,
        actions: Vec<UserAction>,
    }

    let mut room = room_state_with(vec![participant("id-self", "Lucas")]);
    room.room = "jogos".to_owned();
    let rooms = vec![RoomSummary {
        name: "jogos".to_owned(),
        title: "Jogos".to_owned(),
        participant_count: 1,
        ..RoomSummary::default()
    }];

    let mut harness = Harness::builder()
        .with_size(egui::Vec2::new(900.0, 500.0))
        .with_accessibility_check(false)
        .with_context_setup(theme::install)
        .build_ui_state(
            |ui, state: &mut VoiceHarness| {
                state.actions.extend(show(
                    ui,
                    &mut state.room,
                    &state.rooms,
                    "voz.exemplo",
                    &mut state.renderer,
                    &mut state.preview,
                    &mut state.images,
                    100,
                    &state.volumes,
                    None,
                    None,
                    false,
                ));
            },
            VoiceHarness {
                room,
                rooms,
                renderer: VideoRenderer::default(),
                preview: VideoRenderer::default(),
                images: ChatImages::default(),
                volumes: BTreeMap::new(),
                actions: Vec::new(),
            },
        );
    harness.run_steps(2);

    let gear_top = harness.get_by_label("Configurações").rect().top();
    assert!(harness.query_by_label("Voz conectada").is_some());
    assert!(
        harness
            .query_all_by_label("Jogos")
            .any(|node| node.rect().bottom() < gear_top && node.rect().top() > 350.0)
    );
    harness.get_by_label("Transmitir tela").click();
    harness.run_steps(2);
    assert!(
        harness
            .state()
            .actions
            .contains(&UserAction::OpenSharePicker)
    );

    harness.state_mut().actions.clear();
    harness.state_mut().room.share.local = LocalShare::Starting;
    harness.run_steps(2);
    assert!(harness.query_by_label("Iniciando…").is_some());
    harness.get_by_label("Iniciando transmissão...").click();
    harness.run_steps(2);
    assert!(harness.state().actions.is_empty());

    harness.state_mut().room.share.local = LocalShare::Active;
    harness.run_steps(2);
    assert!(
        harness
            .query_all_by_label("Transmitindo")
            .any(|node| node.rect().bottom() < gear_top && node.rect().top() > 350.0)
    );
    harness.get_by_label("Parar transmissão").click();
    harness.run_steps(2);
    assert!(harness.state().actions.contains(&UserAction::StopShare));

    harness.state_mut().actions.clear();
    harness.get_by_label("Sair da sala").click();
    harness.run_steps(2);
    assert!(harness.state().actions.contains(&UserAction::Leave));
}
