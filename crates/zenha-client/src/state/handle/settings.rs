//! Settings lifecycle, shortcuts and live audio adjustments.

use crate::platform::hotkeys::HotkeyAction;
use crate::state::audio::update_participant_volume;
use crate::state::{AdminTab, AppState, SettingsTab};
use crate::ui_model::UiCommand;

impl AppState {
    pub(super) fn open_settings(&mut self) -> Vec<UiCommand> {
        self.audio.open = true;
        self.audio.devices_refreshing = false;
        self.settings_confirm = None;
        self.name_draft.clone_from(&self.form.display_name);
        self.invite_copied = false;
        self.invite_rooms.reset_selection();
        self.personal_hook.copied = false;
        self.request_personal_hook(false);
        self.admin.notice = None;
        let mut commands = vec![UiCommand::RefreshAudioDevices];
        commands.extend(self.request_webhooks());
        if self.admin.tab == AdminTab::People {
            commands.extend(self.request_admin_users(false));
        }
        commands.extend(self.list_devices());
        commands
    }

    pub(super) fn list_devices(&mut self) -> Vec<UiCommand> {
        if self.settings_tab == SettingsTab::Devices {
            self.manage_devices(false, None)
        } else {
            Vec::new()
        }
    }

    pub(super) fn close_settings(&mut self) -> Vec<UiCommand> {
        self.account.revealed = false;
        self.account.device_link = None;
        self.account.reveal_pending = false;
        self.account.confirm_unlink = None;
        self.account.devices = None;
        self.audio.open = false;
        self.audio.devices_refreshing = false;
        self.settings_confirm = None;
        self.hotkeys.capturing = None;
        self.hotkeys.capture_error = None;
        self.invite_copied = false;
        self.personal_hook.copied = false;
        self.admin.error = None;
        self.admin.notice = None;
        self.admin.webhooks.close_session();
        self.admin.people.close_session();
        self.account.error = None;
        self.account.notice = None;
        Vec::new()
    }

    pub(super) fn apply_hotkey(&mut self, action: HotkeyAction) -> Vec<UiCommand> {
        if self.hotkeys.capturing.is_some() {
            return Vec::new();
        }
        match action {
            HotkeyAction::ToggleMute => self.toggle_mute(),
            HotkeyAction::ToggleDeafen => self.toggle_deafen(),
            HotkeyAction::PushToTalk => Vec::new(),
        }
    }

    pub(super) fn set_participant_volume(
        &mut self,
        identity: String,
        percent: u16,
    ) -> Vec<UiCommand> {
        let Some(applied) = update_participant_volume(
            &mut self.audio.participant_volumes,
            identity.clone(),
            percent,
        ) else {
            return Vec::new();
        };
        vec![UiCommand::SetParticipantVolume {
            identity,
            percent: applied,
        }]
    }

    pub(super) fn set_noise_gate(&mut self, threshold: Option<i8>) -> Vec<UiCommand> {
        if self.audio.noise_gate == threshold {
            return Vec::new();
        }
        self.audio.noise_gate = threshold;
        vec![UiCommand::SetNoiseGate(threshold)]
    }
}
