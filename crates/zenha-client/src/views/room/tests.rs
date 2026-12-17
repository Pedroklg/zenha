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
    AccountState, AppState, ConnectionStatus, LobbyVoiceState, LocalShare, ModerationScope,
    RoomState, Screen, UserAction, WatchState,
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
        root_top: f32,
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
                state.root_top = ui.max_rect().top();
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
                    &ModerationScope::default(),
                    &mut AccountState::default(),
                );
            },
            HarnessState {
                room,
                rooms,
                renderer: VideoRenderer::default(),
                preview: VideoRenderer::default(),
                images: ChatImages::default(),
                volumes: BTreeMap::new(),
                root_top: 0.0,
            },
        );
    harness.run_steps(3);

    let share_btn = harness.get_by_label("Transmitir tela").rect();
    let leave_btn = harness.get_by_label("Sair da sala").rect();
    let voice_status = harness.get_by_label("Voz conectada").rect();
    let mic_btn = harness.get_by_label("Desligar microfone").rect();
    let people_lbl = harness.get_by_label("2 pessoas na sala").rect();
    let collapse_btn = harness.get_by_label("Recolher chat").rect();
    let zenha_lbl = harness.get_by_label("Zenha").rect();
    let host_lbl = harness.get_by_label("voz.exemplo").rect();

    assert!(harness.query_by_label("Chat").is_none());
    assert!(harness.query_by_label("Abrir chat").is_none());
    assert!(share_btn.left() >= 0.0);
    assert!(leave_btn.right() <= 216.0);
    assert!(share_btn.right() < leave_btn.left());
    assert!(share_btn.bottom() < mic_btn.top());
    assert!(leave_btn.bottom() < mic_btn.top());
    assert!(voice_status.left() >= share_btn.right());
    assert!(voice_status.right() <= leave_btn.left());
    let root_top = harness.state().root_top;
    assert!(people_lbl.right() <= collapse_btn.left());
    assert!(
        zenha_lbl.top() >= root_top && host_lbl.bottom() <= root_top + 48.0,
        "root_top={root_top}, zenha={zenha_lbl:?}, host={host_lbl:?}"
    );
    assert!(
        zenha_lbl.bottom() <= host_lbl.top(),
        "zenha={zenha_lbl:?}, host={host_lbl:?}"
    );
    assert!(
        people_lbl.bottom() <= root_top + 48.0,
        "root_top={root_top}, people={people_lbl:?}"
    );
    assert!(
        collapse_btn.bottom() <= root_top + 48.0,
        "root_top={root_top}, collapse={collapse_btn:?}"
    );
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
        root_top: f32,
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
                state.root_top = ui.max_rect().top();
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
                    &ModerationScope::default(),
                    &mut AccountState::default(),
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
                root_top: 0.0,
            },
        );
    harness.run_steps(3);

    assert!(harness.query_by_label("Chat").is_none());
    assert!(harness.query_by_label("Abrir chat").is_none());
    assert!(harness.query_by_label("Recolher chat").is_some());
    let root_top = harness.state().root_top;
    let live_rect = harness.get_by_label("AO VIVO").rect();
    let title_rect = harness.get_by_label("Tela de Ana").rect();
    let stop_rect = harness.get_by_label("Parar de assistir").rect();
    let fullscreen_rect = harness.get_by_label("Tela cheia").rect();
    assert!(live_rect.top() >= root_top && title_rect.top() >= root_top);
    assert!(live_rect.bottom() <= stop_rect.top());
    assert!(title_rect.bottom() <= stop_rect.top());
    assert!(fullscreen_rect.right() < stop_rect.left());
    assert!(
        stop_rect.bottom() <= root_top + 76.0 && fullscreen_rect.bottom() <= root_top + 76.0,
        "root_top={root_top}, live={live_rect:?}, title={title_rect:?}, stop={stop_rect:?}, full={fullscreen_rect:?}"
    );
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
                    &ModerationScope::default(),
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
                    &ModerationScope::default(),
                    &mut AccountState::default(),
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
                    &ModerationScope::default(),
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
                    &ModerationScope::default(),
                    &mut AccountState::default(),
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

#[test]
fn headers_align_at_48px_and_toggle_chat_button_tracks_open_closed_and_unread_states() {
    struct HeaderHarness {
        room: RoomState,
        rooms: Vec<RoomSummary>,
        renderer: VideoRenderer,
        preview: VideoRenderer,
        images: ChatImages,
        volumes: BTreeMap<String, u16>,
        actions: Vec<UserAction>,
        root_top: f32,
    }

    let room = room_state_with(vec![
        participant("id-self", "Lucas"),
        participant("id-ana", "Ana"),
    ]);
    let rooms = vec![RoomSummary {
        name: "geral".to_owned(),
        title: "Geral".to_owned(),
        participant_count: 2,
        ..RoomSummary::default()
    }];

    let mut harness = Harness::builder()
        .with_size(egui::Vec2::new(960.0, 500.0))
        .with_accessibility_check(false)
        .with_context_setup(theme::install)
        .build_ui_state(
            |ui, state: &mut HeaderHarness| {
                state.root_top = ui.max_rect().top();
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
                    &ModerationScope::default(),
                    &mut AccountState::default(),
                ));
            },
            HeaderHarness {
                room,
                rooms,
                renderer: VideoRenderer::default(),
                preview: VideoRenderer::default(),
                images: ChatImages::default(),
                volumes: BTreeMap::new(),
                actions: Vec::new(),
                root_top: 0.0,
            },
        );
    harness.run_steps(3);

    assert!(harness.query_by_label("Chat").is_none());
    assert!(harness.query_by_label("Abrir chat").is_none());
    let zenha = harness.get_by_label("Zenha").rect();
    let host = harness.get_by_label("voz.exemplo").rect();
    let salas = harness.get_by_label("SALAS").rect();
    let room_title = harness
        .query_all_by_label("Geral")
        .map(|node| node.rect())
        .find(|rect| rect.left() >= 256.0)
        .expect("room header title");
    let people_lbl = harness.get_by_label("2 pessoas na sala").rect();
    let chat_title = harness.get_by_label("Chat da sala").rect();
    let collapse_btn = harness.get_by_label("Recolher chat").rect();

    let root_top = harness.state().root_top;
    assert!(
        zenha.top() >= root_top && host.bottom() <= root_top + 48.0,
        "root_top={root_top}, zenha={zenha:?}, host={host:?}"
    );
    assert!(zenha.bottom() <= host.top());
    assert!(salas.top() >= root_top + 48.0);
    assert!(room_title.top() >= root_top && room_title.bottom() <= root_top + 48.0);
    assert!(people_lbl.top() >= root_top && people_lbl.bottom() <= root_top + 48.0);
    assert!(chat_title.top() >= root_top && chat_title.bottom() <= root_top + 48.0);
    assert!(collapse_btn.top() >= root_top && collapse_btn.bottom() <= root_top + 48.0);
    assert!(
        (room_title.center().y - chat_title.center().y).abs() <= 4.0,
        "room header ({room_title:?}) misaligned with chat header ({chat_title:?})"
    );

    harness.get_by_label("Recolher chat").click();
    harness.run_steps(2);
    assert!(harness.state().actions.contains(&UserAction::ToggleChat));

    harness.state_mut().actions.clear();
    harness.state_mut().room.chat.open = false;
    harness.state_mut().room.chat.unread = 3;
    harness.run_steps(2);

    assert!(harness.query_by_label("Chat").is_none());
    assert!(harness.query_by_label("Recolher chat").is_none());
    let open_btn = harness.get_by_label("Abrir chat").rect();
    let badge_3 = harness.get_by_label("3").rect();
    assert!(open_btn.top() >= root_top && open_btn.bottom() <= root_top + 48.0);
    assert!(people_lbl.right() < open_btn.left());
    assert!(badge_3.center().x > open_btn.center().x);
    assert!(badge_3.center().y < open_btn.center().y);

    harness.state_mut().room.chat.unread = 15;
    harness.run_steps(2);
    assert!(harness.query_by_label("15").is_none());
    let badge_9_plus = harness.get_by_label("9+").rect();
    assert!(badge_9_plus.center().x > open_btn.center().x);
    assert!(badge_9_plus.center().y < open_btn.center().y);

    harness.get_by_label("Abrir chat").click();
    harness.run_steps(2);
    assert!(harness.state().actions.contains(&UserAction::ToggleChat));
}

#[test]
fn narrow_width_with_chat_open_flag_shows_open_button_and_collapsed_notice() {
    struct NarrowHarness {
        room: RoomState,
        rooms: Vec<RoomSummary>,
        renderer: VideoRenderer,
        preview: VideoRenderer,
        images: ChatImages,
        volumes: BTreeMap<String, u16>,
    }

    let mut room = room_state_with(vec![participant("id-self", "Lucas")]);
    room.chat.open = true;
    room.chat.unread = 4;
    room.chat.notice = Some("Arquivo salvo em teste.txt".to_owned());

    let rooms = vec![RoomSummary {
        name: "geral".to_owned(),
        title: "Geral".to_owned(),
        participant_count: 1,
        ..RoomSummary::default()
    }];

    // Remaining width is 640 - 216 = 424 < 480, so chat_max_width_for_remaining returns None.
    let mut harness = Harness::builder()
        .with_size(egui::Vec2::new(640.0, 440.0))
        .with_accessibility_check(false)
        .with_context_setup(theme::install)
        .build_ui_state(
            |ui, state: &mut NarrowHarness| {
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
                    &ModerationScope::default(),
                    &mut AccountState::default(),
                );
            },
            NarrowHarness {
                room,
                rooms,
                renderer: VideoRenderer::default(),
                preview: VideoRenderer::default(),
                images: ChatImages::default(),
                volumes: BTreeMap::new(),
            },
        );
    harness.run_steps(2);

    assert!(harness.query_by_label("Chat da sala").is_none());
    assert!(harness.query_by_label("Recolher chat").is_none());
    assert!(harness.query_by_label("Abrir chat").is_some());
    assert!(harness.query_by_label("4").is_some());
    assert!(
        harness
            .query_by_label("Arquivo salvo em teste.txt")
            .is_some()
    );
}

fn watching_room_with_closed_chat(unread: usize) -> (RoomState, Vec<RoomSummary>) {
    let mut room = room_state_with(vec![
        participant("id-self", "Lucas"),
        participant("id-ana", "Ana"),
    ]);
    room.chat.open = false;
    room.chat.unread = unread;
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
    (room, rooms)
}

#[test]
fn watching_mode_with_closed_chat_shows_open_button_and_unread_badge() {
    struct WatchClosedHarness {
        room: RoomState,
        rooms: Vec<RoomSummary>,
        renderer: VideoRenderer,
        preview: VideoRenderer,
        images: ChatImages,
        volumes: BTreeMap<String, u16>,
        actions: Vec<UserAction>,
        root_top: f32,
    }

    let (room, rooms) = watching_room_with_closed_chat(12);
    let mut harness = Harness::builder()
        .with_size(egui::Vec2::new(680.0, 512.0))
        .with_accessibility_check(false)
        .with_context_setup(theme::install)
        .build_ui_state(
            |ui, state: &mut WatchClosedHarness| {
                state.root_top = ui.max_rect().top();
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
                    &ModerationScope::default(),
                    &mut AccountState::default(),
                ));
            },
            WatchClosedHarness {
                room,
                rooms,
                renderer: VideoRenderer::default(),
                preview: VideoRenderer::default(),
                images: ChatImages::default(),
                volumes: BTreeMap::new(),
                actions: Vec::new(),
                root_top: 0.0,
            },
        );
    harness.run_steps(3);

    let root_top = harness.state().root_top;
    assert!(harness.query_by_label("Chat").is_none());
    let title_rect = harness.get_by_label("Tela de Ana").rect();
    let stop_rect = harness.get_by_label("Parar de assistir").rect();
    let open_rect = harness.get_by_label("Abrir chat").rect();
    let fullscreen_rect = harness.get_by_label("Tela cheia").rect();
    let badge_rect = harness.get_by_label("9+").rect();

    assert!(title_rect.bottom() <= open_rect.top());
    assert!(fullscreen_rect.right() < open_rect.left());
    assert!(open_rect.right() < stop_rect.left());
    assert!(badge_rect.right() <= stop_rect.left());
    assert!(
        open_rect.bottom() <= root_top + 76.0,
        "root_top={root_top}, title={title_rect:?}, open={open_rect:?}, stop={stop_rect:?}, full={fullscreen_rect:?}"
    );

    harness.get_by_label("Abrir chat").click();
    harness.run_steps(2);
    assert!(harness.state().actions.contains(&UserAction::ToggleChat));
}

#[test]
fn watching_mode_wide_header_fits_48px_with_open_button_and_badge() {
    struct WideWatchHarness {
        room: RoomState,
        rooms: Vec<RoomSummary>,
        renderer: VideoRenderer,
        preview: VideoRenderer,
        images: ChatImages,
        volumes: BTreeMap<String, u16>,
        root_top: f32,
    }

    let (room, rooms) = watching_room_with_closed_chat(5);
    let mut harness = Harness::builder()
        .with_size(egui::Vec2::new(1080.0, 600.0))
        .with_accessibility_check(false)
        .with_context_setup(theme::install)
        .build_ui_state(
            |ui, state: &mut WideWatchHarness| {
                state.root_top = ui.max_rect().top();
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
                    &ModerationScope::default(),
                    &mut AccountState::default(),
                );
            },
            WideWatchHarness {
                room,
                rooms,
                renderer: VideoRenderer::default(),
                preview: VideoRenderer::default(),
                images: ChatImages::default(),
                volumes: BTreeMap::new(),
                root_top: 0.0,
            },
        );
    harness.run_steps(3);

    let root_top = harness.state().root_top;
    let live_rect = harness.get_by_label("AO VIVO").rect();
    let title_rect = harness.get_by_label("Tela de Ana").rect();
    let open_rect = harness.get_by_label("Abrir chat").rect();
    let stop_rect = harness.get_by_label("Parar de assistir").rect();
    let fullscreen_rect = harness.get_by_label("Tela cheia").rect();
    let badge_rect = harness.get_by_label("5").rect();

    assert!(live_rect.top() >= root_top && live_rect.bottom() <= root_top + 48.0);
    assert!(title_rect.top() >= root_top && title_rect.bottom() <= root_top + 48.0);
    assert!(open_rect.top() >= root_top && open_rect.bottom() <= root_top + 48.0);
    assert!(stop_rect.top() >= root_top && stop_rect.bottom() <= root_top + 48.0);
    assert!(fullscreen_rect.top() >= root_top && fullscreen_rect.bottom() <= root_top + 48.0);
    assert!(title_rect.right() < fullscreen_rect.left());
    assert!(fullscreen_rect.right() < open_rect.left());
    assert!(open_rect.right() < stop_rect.left());
    assert!(badge_rect.right() <= stop_rect.left());
}
