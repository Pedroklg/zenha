use super::mic::{
    MicMeterView, gate_db_at, gate_status_label, meter_fraction, mic_meter_view, step_gate_db,
    threshold_marker_x,
};
use super::*;
use crate::platform::settings::NoiseMode;
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;

#[test]
fn meter_maps_minus_70_to_0_db_onto_the_bar() {
    assert_eq!(meter_fraction(-100), 0.0);
    assert_eq!(meter_fraction(-70), 0.0);
    assert!((meter_fraction(-35) - 0.5).abs() < 1e-6);
    assert_eq!(meter_fraction(0), 1.0);
}

#[test]
fn mic_meter_view_selects_message_or_level() {
    let level = MicLevelView {
        level_db: -35,
        gate_open: true,
    };
    assert_eq!(
        mic_meter_view(false, None),
        MicMeterView::Message("Entre em uma sala para ver o nível do microfone.")
    );
    assert_eq!(
        mic_meter_view(false, Some(level)),
        MicMeterView::Message("Entre em uma sala para ver o nível do microfone.")
    );
    assert_eq!(
        mic_meter_view(true, None),
        MicMeterView::Message("Aguardando sinal do microfone…")
    );
    assert_eq!(
        mic_meter_view(true, Some(level)),
        MicMeterView::Level(level)
    );
}

#[test]
fn gate_status_says_what_would_happen_while_muted() {
    assert_eq!(gate_status_label(true, false), "Passando");
    assert_eq!(gate_status_label(false, false), "Cortado");
    assert_eq!(gate_status_label(true, true), "Mutado: sua voz passaria");
    assert_eq!(gate_status_label(false, true), "Mutado: seria cortado");
}

#[test]
fn threshold_marker_x_maps_gate_db_onto_meter_bar() {
    let rect = egui::Rect::from_min_size(egui::pos2(100.0, 10.0), egui::vec2(240.0, 20.0));
    assert!((threshold_marker_x(rect, -70) - 102.0).abs() < 1e-3);
    assert!((threshold_marker_x(rect, -35) - 220.0).abs() < 1e-3);
    assert!((threshold_marker_x(rect, 0) - 338.0).abs() < 1e-3);
}

#[test]
fn pointer_and_marker_share_one_scale_within_the_gate_limits() {
    let rect = egui::Rect::from_min_size(egui::pos2(100.0, 10.0), egui::vec2(240.0, 20.0));
    for db in GATE_MIN_DB + 1..=GATE_MAX_DB {
        assert_eq!(gate_db_at(rect, threshold_marker_x(rect, db)), db);
    }
    assert_eq!(gate_db_at(rect, 0.0), GATE_MIN_DB);
    assert_eq!(gate_db_at(rect, 1000.0), GATE_MAX_DB);
    assert_eq!(gate_db_at(egui::Rect::ZERO, 10.0), GATE_MIN_DB);
}

#[test]
fn keyboard_steps_stay_within_the_gate_limits() {
    assert_eq!(step_gate_db(-45, 1), -44);
    assert_eq!(step_gate_db(-45, -2), -47);
    assert_eq!(step_gate_db(GATE_MAX_DB, 1), GATE_MAX_DB);
    assert_eq!(step_gate_db(GATE_MIN_DB, -1), GATE_MIN_DB);
}

struct AudioHarness {
    account: AccountState,
    audio: AudioState,
    hotkeys: HotkeyState,
    personal_hook: PersonalHookState,
    admin: AdminState,
    name_draft: String,
    actions: Vec<UserAction>,
}

fn audio_harness(size: egui::Vec2, audio: AudioState) -> Harness<'static, AudioHarness> {
    let mut harness = Harness::builder()
        .with_size(size)
        .with_accessibility_check(false)
        .with_context_setup(theme::install)
        .build_ui_state(
            |ui, state: &mut AudioHarness| {
                let actions = show(
                    ui.ctx(),
                    SettingsView {
                        tab: SettingsTab::Audio,
                        settings_confirm: None,
                        server_url: "https://voz.exemplo",
                        name_draft: &mut state.name_draft,
                        name_error: None,
                        can_save_name: false,
                        in_room: true,
                        mic_muted: false,
                        audio: &state.audio,
                        hotkeys: &state.hotkeys,
                        close_to_tray: true,
                        room_sounds: true,
                        update_check: &UpdateCheck::Idle,
                        can_start_update: false,
                        muted_on_join: false,
                        invite_copied: false,
                        invite_rooms: &InviteRooms::default(),
                        can_admin: true,
                        has_device_secret: false,
                        personal_hook: &state.personal_hook,
                        account: &mut state.account,
                        admin: &mut state.admin,
                        rooms: &[],
                        avatar_identity: "pedro",
                        avatar_version: None,
                        avatar_notice: None,
                    },
                );
                for action in &actions {
                    match action {
                        UserAction::RefreshAudioDevices => {
                            state.audio.devices_refreshing = true;
                        }
                        UserAction::SetNoiseGate(gate) => state.audio.noise_gate = *gate,
                        _ => {}
                    }
                }
                state.actions.extend(actions);
            },
            AudioHarness {
                audio: AudioState {
                    open: true,
                    loaded: true,
                    ..audio
                },
                hotkeys: HotkeyState::default(),
                personal_hook: PersonalHookState::default(),
                account: AccountState::default(),
                admin: AdminState::default(),
                name_draft: "Pedro".to_owned(),
                actions: Vec::new(),
            },
        );
    harness.run_steps(2);
    harness
}

const SENSITIVITY: &str = "Sensibilidade do microfone (dB)";

fn gated_audio(gate: Option<i8>) -> AudioState {
    AudioState {
        noise: NoiseMode::Enhanced,
        noise_gate: gate,
        mic_level: Some(MicLevelView {
            level_db: -30,
            gate_open: true,
        }),
        ..AudioState::default()
    }
}

#[test]
fn dragging_the_sensitivity_mark_changes_the_gate_and_saves_on_release() {
    let mut harness = audio_harness(egui::vec2(900.0, 698.0), gated_audio(Some(-45)));
    harness.get_by_label("Passando");
    let track = harness.get_by_label(SENSITIVITY).rect();

    harness.drag_at(egui::pos2(
        track.left() + track.width() * 0.5,
        track.center().y,
    ));
    harness.run_steps(1);
    assert_eq!(harness.state().audio.noise_gate, Some(-35));
    assert!(
        !harness
            .state()
            .actions
            .contains(&UserAction::SaveAudioSettings)
    );

    harness.drop_at(egui::pos2(track.right(), track.center().y));
    harness.run_steps(2);
    assert_eq!(harness.state().audio.noise_gate, Some(GATE_MAX_DB));
    assert_eq!(
        harness.state().actions.last(),
        Some(&UserAction::SaveAudioSettings)
    );
}

#[test]
fn arrows_move_the_focused_sensitivity_mark_by_one_db() {
    let mut harness = audio_harness(egui::vec2(900.0, 698.0), gated_audio(Some(-45)));
    harness.get_by_label(SENSITIVITY).focus();
    harness.run_steps(2);
    harness.key_press(egui::Key::ArrowRight);
    harness.run_steps(2);
    assert_eq!(
        harness.state().actions,
        [
            UserAction::SetNoiseGate(Some(-44)),
            UserAction::SaveAudioSettings
        ]
    );
}

#[test]
fn sensitivity_is_disabled_without_gate_and_hidden_without_suppression() {
    let mut harness = audio_harness(egui::vec2(900.0, 698.0), gated_audio(None));
    let track = harness.get_by_label(SENSITIVITY).rect();
    harness.drag_at(track.center());
    harness.run_steps(1);
    harness.drop_at(track.center());
    harness.run_steps(2);
    assert!(harness.state().actions.is_empty());

    harness.state_mut().audio.noise = NoiseMode::Off;
    harness.run_steps(2);
    for hidden in [SENSITIVITY, "Porta de ruído", "Cancelamento de eco"] {
        assert!(harness.query_by_label(hidden).is_none(), "{hidden}");
    }
    harness.get_by_label("Modo de voz");
}

#[test]
fn audio_tab_fits_without_scrolling_and_stacks_fields_when_narrow() {
    let last = "Ligue se você usa caixa de som. Com fone não precisa.";
    let wide = audio_harness(egui::vec2(1280.0, 698.0), gated_audio(Some(-45)));
    let mic = wide.get_by_label("Microfone").rect();
    let output = wide.get_by_label("Saída de áudio").rect();
    assert_eq!(mic.top(), output.top());
    let body_bottom = (698.0 + BODY_MAX_HEIGHT) / 2.0;
    assert!(wide.get_by_label(last).rect().bottom() <= body_bottom);

    let narrow = audio_harness(egui::vec2(640.0, 698.0), gated_audio(Some(-45)));
    let mic = narrow.get_by_label("Microfone").rect();
    let output = narrow.get_by_label("Saída de áudio").rect();
    assert!(output.top() > mic.bottom());
    assert!(narrow.get_by_label(SENSITIVITY).rect().right() <= 640.0 - 24.0);
}

#[test]
fn missing_devices_explain_fallback_and_refresh_shows_feedback() {
    let mut harness = audio_harness(
        egui::vec2(900.0, 620.0),
        AudioState {
            input: Some("old-mic".to_owned()),
            output: Some("old-out".to_owned()),
            ..AudioState::default()
        },
    );
    harness.get_by_label("Microfone salvo não encontrado; usando o padrão do sistema.");
    harness.get_by_label("Saída salva não encontrada; usando o padrão do sistema.");

    harness.get_by_label("Atualizar lista").click();
    harness.run_steps(2);
    harness.get_by_label("Atualizando…");
    assert!(
        harness
            .state()
            .actions
            .contains(&UserAction::RefreshAudioDevices)
    );

    let state = harness.state_mut();
    state.audio.devices_refreshing = false;
    state.audio.devices_refresh_seq = 1;
    harness.run_steps(2);
    harness.get_by_label("Lista atualizada.");
}

#[test]
fn profile_account_section_supports_recovery_and_rotate_confirmation() {
    struct ProfileHarness {
        audio: AudioState,
        hotkeys: HotkeyState,
        personal_hook: PersonalHookState,
        account: AccountState,
        admin: AdminState,
        name_draft: String,
        settings_confirm: Option<SettingsConfirm>,
        actions: Vec<UserAction>,
    }

    let mut harness = Harness::builder()
        .with_size(egui::Vec2::new(820.0, 620.0))
        .with_accessibility_check(false)
        .with_context_setup(theme::install)
        .build_ui_state(
            |ui, state: &mut ProfileHarness| {
                let actions = show(
                    ui.ctx(),
                    SettingsView {
                        tab: SettingsTab::Profile,
                        settings_confirm: state.settings_confirm,
                        server_url: "https://voz.exemplo",
                        name_draft: &mut state.name_draft,
                        name_error: None,
                        can_save_name: false,
                        in_room: false,
                        mic_muted: false,
                        audio: &state.audio,
                        hotkeys: &state.hotkeys,
                        close_to_tray: true,
                        room_sounds: true,
                        update_check: &UpdateCheck::Idle,
                        can_start_update: false,
                        muted_on_join: false,
                        invite_copied: false,
                        invite_rooms: &InviteRooms::default(),
                        can_admin: true,
                        has_device_secret: true,
                        personal_hook: &state.personal_hook,
                        account: &mut state.account,
                        admin: &mut state.admin,
                        rooms: &[],
                        avatar_identity: "pedro",
                        avatar_version: None,
                        avatar_notice: None,
                    },
                );
                for action in &actions {
                    if matches!(action, UserAction::RequestRotateRecoveryCode) {
                        state.settings_confirm = Some(SettingsConfirm::RotateRecoveryCode);
                    }
                }
                state.actions.extend(actions);
            },
            ProfileHarness {
                audio: AudioState {
                    open: true,
                    ..AudioState::default()
                },
                hotkeys: HotkeyState::default(),
                personal_hook: PersonalHookState::default(),
                account: AccountState {
                    recovery_input: "ABCD2-EFGH3-JKMN4-PQRST".to_owned(),
                    ..AccountState::default()
                },
                admin: AdminState::default(),
                name_draft: "Pedro".to_owned(),
                settings_confirm: None,
                actions: Vec::new(),
            },
        );
    harness.run_steps(2);

    harness
        .get_by_role_and_label(egui::accesskit::Role::Button, "Usar código de recuperação")
        .click();
    harness.run_steps(2);
    assert!(
        harness
            .state()
            .actions
            .contains(&UserAction::SubmitRecoveryCode)
    );

    harness.get_by_label("Gerar novo código").click();
    harness.run_steps(3);
    assert!(
        harness
            .state()
            .actions
            .contains(&UserAction::RequestRotateRecoveryCode)
    );
    assert!(
        harness
            .query_by_label("Gerar novo código de recuperação?")
            .is_some()
    );
    assert!(
        harness
            .query_by_label(
                "O código antigo deixará de valer na hora. Guarde o novo código assim que ele aparecer."
            )
            .is_some()
    );

    harness
        .query_all_by_label("Gerar novo código")
        .last()
        .expect("confirm button")
        .click();
    harness.run_steps(2);
    assert!(
        harness
            .state()
            .actions
            .contains(&UserAction::ConfirmSettingsAction)
    );
}

#[test]
fn private_rooms_of_the_user_can_be_picked_for_the_invite() {
    let vip = RoomSummary {
        name: "vip".to_owned(),
        title: "Sala VIP".to_owned(),
        locked: true,
        unlocked: true,
        ..RoomSummary::default()
    };
    let closed = RoomSummary {
        title: "Fechada".to_owned(),
        unlocked: false,
        ..vip.clone()
    };
    let mut harness = Harness::builder().build_ui_state(
        move |ui, actions: &mut Vec<UserAction>| {
            invite_rooms_controls(
                ui,
                &InviteRooms::default(),
                &[vip.clone(), closed.clone()],
                actions,
            );
        },
        Vec::new(),
    );
    assert!(harness.query_by_label("Fechada").is_none());
    harness.get_by_label("Sala VIP").click();
    harness.run();
    assert_eq!(
        harness.state(),
        &[UserAction::ToggleInviteRoom("vip".to_owned())]
    );
}
