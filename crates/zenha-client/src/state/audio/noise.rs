//! Noise suppression, noise gate and microphone level reading.

use crate::platform::settings::NoiseMode;
use crate::state::{AppState, SettingsTab};
use crate::ui_model::UiCommand;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MicLevelView {
    pub level_db: i8,
    pub gate_open: bool,
}

impl AppState {
    pub(in crate::state) fn select_noise(&mut self, mode: NoiseMode) -> Vec<UiCommand> {
        if self.audio.noise == mode {
            return Vec::new();
        }
        self.audio.noise = mode;
        if !mode.uses_own_capture() {
            self.audio.mic_level = None;
        }
        self.pending_save = Some(self.settings_snapshot());
        vec![UiCommand::SetNoiseSuppression(mode)]
    }

    pub(in crate::state) fn set_echo_cancellation(&mut self, enabled: bool) -> Vec<UiCommand> {
        if self.audio.echo_cancellation == enabled {
            return Vec::new();
        }
        self.audio.echo_cancellation = enabled;
        self.pending_save = Some(self.settings_snapshot());
        vec![UiCommand::SetEchoCancellation(enabled)]
    }

    /// The level meter only matters while the Audio tab is open on a visible window.
    pub fn sync_mic_meter(&mut self, window_visible: bool) -> Option<UiCommand> {
        let wanted = self.audio.open && window_visible && self.settings_tab == SettingsTab::Audio;
        if self.audio.mic_meter_on == wanted {
            return None;
        }
        self.audio.mic_meter_on = wanted;
        Some(UiCommand::SetMicMeter(wanted))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::UserAction;
    use crate::state::test_support::{in_room, valid_settings};
    use crate::ui_model::UiEvent;

    #[test]
    fn noise_gate_applies_without_saving_then_saves_and_restores_on_join() {
        let mut state = AppState::new(&valid_settings(), None);
        assert_eq!(state.audio.noise_gate, None);
        assert_eq!(
            state.handle_action(UserAction::SetNoiseGate(Some(-45))),
            vec![UiCommand::SetNoiseGate(Some(-45))]
        );
        assert!(state.take_pending_save().is_none());
        assert!(
            state
                .handle_action(UserAction::SetNoiseGate(Some(-45)))
                .is_empty()
        );
        state.handle_action(UserAction::SaveAudioSettings);
        let saved = state.take_pending_save().unwrap();
        assert_eq!(saved.noise_gate_db, Some(-45));

        let mut restored = AppState::new(&saved, Some("segredo".to_owned()));
        let commands = restored.handle_action(UserAction::JoinRoom("geral".to_owned()));
        assert!(commands.contains(&UiCommand::SetNoiseGate(Some(-45))));

        let mut off = AppState::new(&valid_settings(), Some("segredo".to_owned()));
        let commands = off.handle_action(UserAction::JoinRoom("geral".to_owned()));
        assert!(
            !commands
                .iter()
                .any(|c| matches!(c, UiCommand::SetNoiseGate(_)))
        );
    }

    #[test]
    fn mic_level_follows_events_and_clears_on_leave_and_mode_change() {
        let mut settings = valid_settings();
        settings.noise_suppression = NoiseMode::Enhanced;
        let mut state = AppState::new(&settings, None);
        state.form.invite_code = "segredo".to_owned();
        let level = UiEvent::MicLevel {
            level_db: -38,
            gate_open: true,
        };
        state.apply_event(level.clone());
        assert_eq!(state.audio.mic_level, None);

        in_room(&mut state);
        state.apply_event(level.clone());
        assert_eq!(
            state.audio.mic_level,
            Some(MicLevelView {
                level_db: -38,
                gate_open: true
            })
        );

        state.handle_action(UserAction::SelectNoiseMode(NoiseMode::Reduced));
        state.apply_event(level.clone());
        assert!(state.audio.mic_level.is_some());

        state.handle_action(UserAction::SelectNoiseMode(NoiseMode::Off));
        assert_eq!(state.audio.mic_level, None);
        state.apply_event(level.clone());
        assert_eq!(state.audio.mic_level, None);

        state.handle_action(UserAction::SelectNoiseMode(NoiseMode::Enhanced));
        state.apply_event(level.clone());
        assert!(state.audio.mic_level.is_some());
        state.apply_event(UiEvent::Left);
        assert_eq!(state.audio.mic_level, None);

        in_room(&mut state);
        state.apply_event(level.clone());
        state.handle_action(UserAction::Leave);
        assert_eq!(state.audio.mic_level, None);

        in_room(&mut state);
        state.apply_event(level);
        state.apply_event(UiEvent::Failed {
            message: "x".to_owned(),
        });
        assert_eq!(state.audio.mic_level, None);
    }

    #[test]
    fn mic_meter_follows_settings_and_window_visibility_sending_only_changes() {
        let mut state = AppState::new(&valid_settings(), None);
        assert_eq!(state.sync_mic_meter(true), None);
        assert_eq!(state.sync_mic_meter(false), None);

        state.audio.open = true;
        assert_eq!(
            state.sync_mic_meter(true),
            Some(UiCommand::SetMicMeter(true))
        );
        assert_eq!(state.sync_mic_meter(true), None);

        assert_eq!(
            state.sync_mic_meter(false),
            Some(UiCommand::SetMicMeter(false))
        );
        assert_eq!(state.sync_mic_meter(false), None);
        assert_eq!(
            state.sync_mic_meter(true),
            Some(UiCommand::SetMicMeter(true))
        );

        state.audio.open = false;
        assert_eq!(
            state.sync_mic_meter(true),
            Some(UiCommand::SetMicMeter(false))
        );
        assert_eq!(state.sync_mic_meter(true), None);

        state.audio.open = true;
        assert_eq!(
            state.sync_mic_meter(true),
            Some(UiCommand::SetMicMeter(true))
        );
        state.settings_tab = SettingsTab::Profile;
        assert_eq!(
            state.sync_mic_meter(true),
            Some(UiCommand::SetMicMeter(false))
        );
        state.settings_tab = SettingsTab::Audio;
        assert_eq!(
            state.sync_mic_meter(true),
            Some(UiCommand::SetMicMeter(true))
        );
    }

    #[test]
    fn noise_mode_is_sent_saved_and_restored_on_join() {
        let mut state = AppState::new(&valid_settings(), None);
        assert_eq!(
            state.handle_action(UserAction::SelectNoiseMode(NoiseMode::Reduced)),
            vec![UiCommand::SetNoiseSuppression(NoiseMode::Reduced)]
        );
        assert!(
            state
                .handle_action(UserAction::SelectNoiseMode(NoiseMode::Reduced))
                .is_empty()
        );
        let saved = state.take_pending_save().unwrap();
        assert_eq!(saved.noise_suppression, NoiseMode::Reduced);

        let mut restored = AppState::new(&saved, Some("segredo".to_owned()));
        let commands = restored.handle_action(UserAction::JoinRoom("geral".to_owned()));
        assert!(commands.contains(&UiCommand::SetNoiseSuppression(NoiseMode::Reduced)));
    }

    #[test]
    fn echo_cancellation_is_sent_saved_and_restored_on_join() {
        let mut state = AppState::new(&valid_settings(), None);
        assert!(!state.audio.echo_cancellation);
        assert_eq!(
            state.handle_action(UserAction::SetEchoCancellation(true)),
            vec![UiCommand::SetEchoCancellation(true)]
        );
        assert!(
            state
                .handle_action(UserAction::SetEchoCancellation(true))
                .is_empty()
        );
        let saved = state.take_pending_save().unwrap();
        assert!(saved.echo_cancellation);

        let mut restored = AppState::new(&saved, Some("segredo".to_owned()));
        let commands = restored.handle_action(UserAction::JoinRoom("geral".to_owned()));
        assert!(commands.contains(&UiCommand::SetEchoCancellation(true)));

        let mut off = AppState::new(&valid_settings(), Some("segredo".to_owned()));
        let commands = off.handle_action(UserAction::JoinRoom("geral".to_owned()));
        assert!(!commands.contains(&UiCommand::SetEchoCancellation(true)));
    }
}
