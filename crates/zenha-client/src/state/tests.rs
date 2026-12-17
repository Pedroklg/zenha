//! Tests for `AppState` transitions.

use crate::ui_model::UiEvent;

use super::test_support::{person, state_with_code, valid_settings};
use super::*;

#[test]
fn avatar_actions_events_and_credentials_follow_the_local_photo() {
    let mut state = AppState::new(&valid_settings(), None);
    assert!(state.credentials().avatar_version.is_none());
    assert!(state.handle_action(UserAction::RemoveAvatar).is_empty());
    let path = PathBuf::from("foto.png");
    assert_eq!(
        state.handle_action(UserAction::SetAvatar(path.clone())),
        vec![UiCommand::SetAvatar { path }]
    );

    state.apply_event(UiEvent::LocalAvatarChanged {
        version: Some("0123456789abcdef".to_owned()),
    });
    assert_eq!(state.avatar_version.as_deref(), Some("0123456789abcdef"));
    assert_eq!(
        state.take_pending_save().unwrap().avatar_version.as_deref(),
        Some("0123456789abcdef")
    );
    assert_eq!(
        state.credentials().avatar_version.as_deref(),
        Some("0123456789abcdef")
    );
    assert_eq!(
        state.handle_action(UserAction::RemoveAvatar),
        vec![UiCommand::ClearAvatar]
    );

    state.apply_event(UiEvent::AvatarFailed {
        message: "falhou".to_owned(),
    });
    assert_eq!(state.avatar_notice.as_deref(), Some("falhou"));
    state.apply_event(UiEvent::LocalAvatarChanged { version: None });
    assert!(state.avatar_notice.is_none());
    assert!(state.take_pending_save().unwrap().avatar_version.is_none());
}

#[test]
fn close_to_tray_loads_from_settings_and_saves_on_change() {
    let mut state = AppState::new(&valid_settings(), None);
    assert!(state.close_to_tray);
    assert!(
        state
            .handle_action(UserAction::SetCloseToTray(false))
            .is_empty()
    );
    assert!(!state.close_to_tray);
    let saved = state.take_pending_save().unwrap();
    assert!(!saved.close_to_tray);

    let restored = AppState::new(&saved, None);
    assert!(!restored.close_to_tray);
}

#[test]
fn tray_state_tracks_room_title_mute_and_deafen() {
    let mut state = state_with_code();
    assert_eq!(state.tray_state(), None);

    state.handle_action(UserAction::SubmitOnboarding);
    state.apply_event(UiEvent::RoomsUpdated(vec![RoomSummary {
        name: "geral".to_owned(),
        title: "Geral".to_owned(),
        ..RoomSummary::default()
    }]));
    assert_eq!(state.tray_state(), None);

    state.handle_action(UserAction::JoinRoom("geral".to_owned()));
    assert_eq!(state.tray_state(), None);

    state.apply_event(UiEvent::Joined {
        room: "geral".to_owned(),
        local_identity: "pedro".to_owned(),
        participants: vec![person("ana")],
    });
    assert_eq!(
        state.tray_state(),
        Some(TrayVoiceState {
            muted: false,
            deafened: false,
            room_title: "Geral".to_owned(),
        })
    );

    state.handle_action(UserAction::ToggleMute);
    assert_eq!(
        state.tray_state(),
        Some(TrayVoiceState {
            muted: true,
            deafened: false,
            room_title: "Geral".to_owned(),
        })
    );

    state.handle_action(UserAction::ToggleDeafen);
    assert_eq!(
        state.tray_state(),
        Some(TrayVoiceState {
            muted: true,
            deafened: true,
            room_title: "Geral".to_owned(),
        })
    );

    state.handle_action(UserAction::Leave);
    assert_eq!(state.tray_state(), None);
}

#[test]
fn is_connected_to_room_requires_connected_room_state() {
    let mut state = state_with_code();
    assert!(!state.is_connected_to_room());

    state.handle_action(UserAction::SubmitOnboarding);
    assert!(!state.is_connected_to_room());

    state.handle_action(UserAction::JoinRoom("geral".to_owned()));
    assert!(!state.is_connected_to_room());

    state.apply_event(UiEvent::Joined {
        room: "geral".to_owned(),
        local_identity: "pedro".to_owned(),
        participants: vec![person("ana")],
    });
    assert!(state.is_connected_to_room());

    if let Screen::InRoom(room) = &mut state.screen {
        room.status = ConnectionStatus::Reconnecting;
    }
    assert!(!state.is_connected_to_room());

    if let Screen::InRoom(room) = &mut state.screen {
        room.status = ConnectionStatus::Connected;
    }
    assert!(state.is_connected_to_room());

    state.handle_action(UserAction::Leave);
    assert!(!state.is_connected_to_room());
}

#[test]
fn command_failed_and_rooms_failed_route_to_active_screen_banner() {
    let mut state = state_with_code();
    state.handle_action(UserAction::SubmitOnboarding);
    assert_eq!(state.screen, Screen::Lobby);

    state.apply_event(UiEvent::CommandFailed {
        message: "Erro no lobby".to_owned(),
    });
    assert_eq!(state.lobby_error.as_deref(), Some("Erro no lobby"));

    state.handle_action(UserAction::JoinRoom("geral".to_owned()));
    state.apply_event(UiEvent::Joined {
        room: "geral".to_owned(),
        local_identity: "pedro".to_owned(),
        participants: vec![person("ana")],
    });
    state.apply_event(UiEvent::CommandFailed {
        message: "Erro na sala".to_owned(),
    });
    match &state.screen {
        Screen::InRoom(room) => {
            assert_eq!(room.chat.notice.as_deref(), Some("Erro na sala"));
        }
        other => panic!("expected room screen, got {other:?}"),
    }

    state.apply_event(UiEvent::RoomsFailed {
        message: "Servidor offline".to_owned(),
    });
    match &state.screen {
        Screen::InRoom(room) => {
            assert_eq!(room.chat.notice.as_deref(), Some("Servidor offline"));
        }
        other => panic!("expected room screen, got {other:?}"),
    }
}

#[test]
fn settings_tab_is_remembered_and_confirmations_guard_destructive_actions() {
    use super::test_support::in_room;

    let mut state = state_with_code();
    state.handle_action(UserAction::SubmitOnboarding);
    assert_eq!(state.screen, Screen::Lobby);
    state.handle_action(UserAction::OpenSettings);
    assert_eq!(state.settings_tab, SettingsTab::Audio);

    state.handle_action(UserAction::SelectSettingsTab(SettingsTab::Server));
    state.handle_action(UserAction::CloseSettings);
    state.handle_action(UserAction::OpenSettings);
    assert_eq!(state.settings_tab, SettingsTab::Server);

    // RequestChangeServer from Lobby leaves immediately without confirmation.
    assert!(
        !state
            .handle_action(UserAction::RequestChangeServer)
            .is_empty()
            || state.screen == Screen::Onboarding
    );
    assert_eq!(state.settings_confirm, None);

    // Re-enter a room: RequestChangeServer opens confirmation first.
    state.form.invite_code = "segredo".to_owned();
    state.handle_action(UserAction::SubmitOnboarding);
    in_room(&mut state);
    state.handle_action(UserAction::OpenSettings);
    assert!(
        state
            .handle_action(UserAction::RequestChangeServer)
            .is_empty()
    );
    assert_eq!(state.settings_confirm, Some(SettingsConfirm::ChangeServer));

    state.handle_action(UserAction::CancelSettingsConfirm);
    assert_eq!(state.settings_confirm, None);
    assert!(matches!(state.screen, Screen::InRoom(_)));

    state.handle_action(UserAction::RequestChangeServer);
    state.handle_action(UserAction::ConfirmSettingsAction);
    assert_eq!(state.screen, Screen::Onboarding);
    assert_eq!(state.settings_confirm, None);

    // Admin rotate invite requires confirmation when valid.
    state.admin.active = true;
    state.admin.is_global_admin = true;
    state.admin.new_invite_input = "nova-senha-123".to_owned();
    assert!(
        state
            .handle_action(UserAction::RequestRotateInvite)
            .is_empty()
    );
    assert_eq!(state.settings_confirm, Some(SettingsConfirm::RotateInvite));
    let cmds = state.handle_action(UserAction::ConfirmSettingsAction);
    assert_eq!(
        cmds,
        vec![UiCommand::Admin(zenha_core::AdminAction::RotateInvite {
            new_code: "nova-senha-123".to_owned(),
        })]
    );
}
