//! State transition for each `UserAction`.

mod moderation;
mod settings;

use zenha_core::AdminAction;

use crate::ui_model::UiCommand;

use super::{
    AdminTab, AppState, LocalShare, PendingPastedImage, RoomState, Screen, SettingsConfirm,
    UserAction,
};

impl AppState {
    pub fn handle_action(&mut self, action: UserAction) -> Vec<UiCommand> {
        match action {
            UserAction::SubmitOnboarding => self.submit_onboarding(),
            UserAction::ToggleInviteLink => {
                self.onboarding.link_open = !self.onboarding.link_open;
                self.onboarding.focus_link = self.onboarding.link_open;
                self.onboarding.link_error = None;
                Vec::new()
            }
            UserAction::PasteInviteLink(text) => {
                self.paste_invite_link(text);
                Vec::new()
            }
            UserAction::ToggleOnboardingRecovery => {
                self.onboarding.recovery_open = !self.onboarding.recovery_open;
                self.onboarding.focus_recovery = self.onboarding.recovery_open;
                self.onboarding.recovery_error = None;
                Vec::new()
            }
            UserAction::JoinRoom(room) => self.join_room(room),
            UserAction::SubmitRoomPassword => self.submit_room_password(),
            UserAction::CancelRoomPassword => {
                self.room_password = None;
                Vec::new()
            }
            UserAction::CancelConnect => self.cancel_connect(),
            #[cfg(test)]
            UserAction::ChangeServer => self.change_server(),
            UserAction::RequestChangeServer => self.request_change_server(),
            UserAction::SaveDisplayName => self.save_display_name(),
            UserAction::PickAvatar => Vec::new(),
            UserAction::SetAvatar(path) => {
                self.avatar_notice = None;
                vec![UiCommand::SetAvatar { path }]
            }
            UserAction::RemoveAvatar => {
                self.avatar_notice = None;
                if self.avatar_version.is_some() {
                    vec![UiCommand::ClearAvatar]
                } else {
                    Vec::new()
                }
            }
            UserAction::CopyInviteLink => self.copy_invite_link(),
            UserAction::ToggleInviteRoom(room) => {
                self.toggle_invite_room(room);
                Vec::new()
            }
            UserAction::Leave => self.leave(),
            UserAction::SwitchRoom(room) => self.switch_room(room),
            UserAction::ToggleMute => self.toggle_mute(),
            UserAction::ToggleDeafen => self.toggle_deafen(),
            UserAction::SendChat => self.with_room(RoomState::send_chat),
            UserAction::LoadOlderChat => self.with_room(RoomState::load_older_chat),
            UserAction::DeleteChat(id) => self.delete_chat_message(id),
            UserAction::AttachFile(path) => self.with_room(|_| vec![UiCommand::SendFile { path }]),
            UserAction::StagePastedImage(image) => {
                self.stage_pasted_image(image);
                Vec::new()
            }
            UserAction::SendPastedImage => self.with_room(|room| {
                room.chat
                    .pending_paste
                    .take()
                    .map_or_else(Vec::new, |pending| {
                        vec![UiCommand::SendFile { path: pending.path }]
                    })
            }),
            UserAction::CancelPastedImage => {
                self.discard_pending_paste();
                Vec::new()
            }
            UserAction::PickFile
            | UserAction::SaveReceivedFile { .. }
            | UserAction::OpenImageExternally(_) => Vec::new(),
            UserAction::OpenImageViewer(id) => self.with_room(|room| {
                room.chat.open_image(&id);
                Vec::new()
            }),
            UserAction::CloseImageViewer => self.with_room(|room| {
                room.chat.close_image();
                Vec::new()
            }),
            UserAction::DismissChatNotice => self.with_room(|room| {
                room.chat.notice = None;
                Vec::new()
            }),
            UserAction::OpenSettings => self.open_settings(),
            UserAction::CloseSettings => self.close_settings(),
            UserAction::SelectSettingsTab(tab) => {
                self.settings_tab = tab;
                self.hotkeys.capturing = None;
                self.hotkeys.capture_error = None;
                self.list_devices()
            }
            UserAction::ConfirmSettingsAction => match self.settings_confirm.take() {
                Some(SettingsConfirm::ChangeServer) => self.change_server(),
                Some(SettingsConfirm::RotateInvite) => self.rotate_invite(),
                Some(SettingsConfirm::RotateRecoveryCode) => self.rotate_recovery_code(),
                None => Vec::new(),
            },
            UserAction::CancelSettingsConfirm => {
                self.settings_confirm = None;
                Vec::new()
            }
            UserAction::StartHotkeyCapture(action) => {
                self.hotkeys.capturing = Some(action);
                self.hotkeys.capture_error = None;
                Vec::new()
            }
            UserAction::CancelHotkeyCapture => {
                self.hotkeys.capturing = None;
                self.hotkeys.capture_error = None;
                Vec::new()
            }
            UserAction::RejectHotkey(message) => {
                self.hotkeys.capture_error = Some(message);
                Vec::new()
            }
            UserAction::SetHotkey(action, binding) => {
                self.set_hotkey(action, binding);
                Vec::new()
            }
            UserAction::HotkeyPressed(action) => self.apply_hotkey(action),
            UserAction::RefreshAudioDevices => {
                self.audio.devices_refreshing = true;
                vec![UiCommand::RefreshAudioDevices]
            }
            UserAction::SelectInputDevice(id) => self.select_input(id),
            UserAction::SelectOutputDevice(id) => self.select_output(id),
            UserAction::SelectNoiseMode(mode) => self.select_noise(mode),
            UserAction::SetEchoCancellation(enabled) => self.set_echo_cancellation(enabled),
            UserAction::SelectVoiceMode(mode) => self.select_voice_mode(mode),
            UserAction::SetStreamVolume(percent) => self.set_stream_volume(percent),
            UserAction::ToggleStreamMute => self.toggle_stream_mute(),
            UserAction::DismissMissingDeviceNotice => self.with_room(|room| {
                room.missing_device_dismissed = true;
                Vec::new()
            }),
            UserAction::SetParticipantVolume { identity, percent } => {
                self.set_participant_volume(identity, percent)
            }
            UserAction::SetNoiseGate(threshold) => self.set_noise_gate(threshold),
            UserAction::SaveAudioSettings => {
                self.pending_save = Some(self.settings_snapshot());
                Vec::new()
            }
            UserAction::SetCloseToTray(enabled) => {
                self.close_to_tray = enabled;
                self.pending_save = Some(self.settings_snapshot());
                Vec::new()
            }
            UserAction::SetRoomSounds(enabled) => {
                self.room_sounds = enabled;
                self.pending_save = Some(self.settings_snapshot());
                Vec::new()
            }
            UserAction::SetMutedOnJoin(enabled) => {
                self.muted_on_join = enabled;
                if matches!(self.screen, Screen::Lobby) && enabled && !self.lobby_voice.deafened {
                    self.lobby_voice.muted = true;
                }
                self.pending_save = Some(self.settings_snapshot());
                Vec::new()
            }
            UserAction::OpenSharePicker => self.open_picker(),
            UserAction::CloseSharePicker => {
                self.picker.close();
                vec![UiCommand::CancelCaptureTargets]
            }
            UserAction::RefreshCaptureTargets => {
                self.picker.reset_loading();
                vec![UiCommand::RefreshCaptureTargets]
            }
            UserAction::SelectCaptureTarget(id) => {
                if self.picker.targets.iter().any(|t| t.id == id) {
                    self.picker.selected = Some(id);
                }
                Vec::new()
            }
            UserAction::SelectSharePreset(preset) => {
                if self.picker.preset != preset {
                    self.picker.preset = preset;
                    self.pending_save = Some(self.settings_snapshot());
                }
                Vec::new()
            }
            UserAction::StartShare => self.start_share(),
            UserAction::StopShare => self.with_room(|room| {
                if room.share.local == LocalShare::Active {
                    vec![UiCommand::StopScreenShare]
                } else {
                    Vec::new()
                }
            }),
            UserAction::ToggleSharePreviewCollapsed => self.with_room(|room| {
                room.share.toggle_preview_collapsed();
                Vec::new()
            }),
            UserAction::DismissShareError => self.with_room(|room| {
                room.share.error = None;
                Vec::new()
            }),
            UserAction::Watch(identity) => self.with_room(|room| room.share.watch(identity)),
            UserAction::StopWatching => self.with_room(|room| room.share.stop_watching()),
            UserAction::ToggleFullscreen => self.with_room(|room| {
                room.share.toggle_fullscreen();
                Vec::new()
            }),
            UserAction::ToggleChat => {
                self.toggle_chat();
                Vec::new()
            }
            UserAction::ToggleRoomExpanded(room) => {
                if !self.expanded_rooms.remove(&room) {
                    self.expanded_rooms.insert(room);
                }
                self.pending_save = Some(self.settings_snapshot());
                Vec::new()
            }
            UserAction::CheckForUpdates => {
                self.check_for_updates();
                Vec::new()
            }
            UserAction::StartUpdate => {
                self.start_update();
                Vec::new()
            }
            UserAction::ConfirmUpdate => {
                self.confirm_update();
                Vec::new()
            }
            UserAction::CancelUpdateConfirm => {
                self.cancel_update_confirm();
                Vec::new()
            }
            UserAction::CancelUpdateDownload => {
                self.cancel_update_download();
                Vec::new()
            }
            UserAction::RetryUpdate => {
                self.retry_update();
                Vec::new()
            }
            UserAction::DismissUpdate => {
                self.dismiss_update();
                Vec::new()
            }
            UserAction::DismissLobbyNotice => {
                self.lobby_notice = None;
                Vec::new()
            }
            UserAction::RefreshRooms => {
                self.lobby_error = None;
                vec![UiCommand::RefreshRooms]
            }
            #[cfg(test)]
            UserAction::RotateInvite => self.rotate_invite(),
            UserAction::RequestRotateInvite => self.request_rotate_invite(),
            UserAction::CreateWebhook => self.create_webhook(),
            UserAction::OpenRevokeWebhook(id) => {
                self.open_revoke_webhook(id);
                Vec::new()
            }
            UserAction::DismissCreatedWebhook => {
                self.admin.webhooks.created = None;
                Vec::new()
            }
            UserAction::CopyPersonalHook => {
                self.copy_personal_hook();
                Vec::new()
            }
            UserAction::RetryPersonalHook => {
                self.request_personal_hook(true);
                Vec::new()
            }
            UserAction::DismissAdminNotice => {
                self.admin.error = None;
                self.admin.notice = None;
                Vec::new()
            }
            UserAction::OpenCreateRoom => self.open_create_room(),
            UserAction::OpenEditRoom(id) => {
                if self.admin.is_global_admin() {
                    self.open_edit_room(id);
                }
                Vec::new()
            }
            UserAction::OpenDeleteRoom(id) => self.open_delete_room(id),
            UserAction::MoveRoomUp(id) => self.move_room(&id, -1),
            UserAction::MoveRoomDown(id) => self.move_room(&id, 1),
            UserAction::ConfirmAdminDialog => self.confirm_admin_dialog(),
            UserAction::CancelAdminDialog => {
                self.admin.dialog = None;
                Vec::new()
            }
            UserAction::AdminMuteParticipant { identity } => self.mute_participant(identity),
            UserAction::AdminStopShareParticipant { identity } => {
                self.stop_participant_share(identity)
            }
            UserAction::AdminMoveParticipant { identity, to_room } => {
                self.move_participant(identity, to_room)
            }
            UserAction::OpenKickParticipant { identity } => self.open_kick_participant(identity),
            UserAction::CopyRecoveryCode => {
                if let Some(dialog) = &mut self.account.code_dialog {
                    dialog.copied = true;
                }
                Vec::new()
            }
            UserAction::ConfirmRecoveryCodeSaved => {
                self.confirm_recovery_code_saved();
                Vec::new()
            }
            UserAction::SubmitRecoveryCode => self.submit_recovery_code(),
            UserAction::DismissRecoveryPrompt => {
                self.account.recovery_prompt = None;
                self.account.error = None;
                Vec::new()
            }
            UserAction::DismissAccountNotice => {
                self.account.error = None;
                self.account.notice = None;
                Vec::new()
            }
            UserAction::CreateDeviceLink => self.create_device_link(),
            UserAction::ManageDevices { reveal, unlink } => self.manage_devices(reveal, unlink),
            UserAction::RequestRotateRecoveryCode => self.request_rotate_recovery_code(),
            UserAction::SelectAdminTab(tab) => {
                self.admin.tab = tab;
                if tab == AdminTab::People {
                    self.request_admin_users(false).into_iter().collect()
                } else {
                    Vec::new()
                }
            }
            UserAction::RefreshAdminUsers => self.request_admin_users(true).into_iter().collect(),
            UserAction::ToggleExpandAdminUser(user_id) => {
                if self.admin.people.expanded_user.as_deref() == Some(user_id.as_str()) {
                    self.admin.people.expanded_user = None;
                } else {
                    self.admin.people.expanded_user = Some(user_id);
                }
                Vec::new()
            }
            UserAction::ToggleRoomModerator { .. }
            | UserAction::ToggleRoomMember { .. }
            | UserAction::CreateRecoveryTicket(_)
                if !self.admin.is_global_admin() =>
            {
                Vec::new()
            }
            UserAction::ToggleRoomModerator {
                room,
                user_id,
                enable,
            } => {
                let action = if enable {
                    AdminAction::AddRoomModerator { room, user_id }
                } else {
                    AdminAction::RemoveRoomModerator { room, user_id }
                };
                vec![UiCommand::Admin(action)]
            }
            UserAction::ToggleRoomMember {
                room,
                user_id,
                enable,
            } => {
                let action = if enable {
                    AdminAction::AddRoomMember { room, user_id }
                } else {
                    AdminAction::RemoveRoomMember { room, user_id }
                };
                vec![UiCommand::Admin(action)]
            }
            UserAction::CreateRecoveryTicket(user_id) => {
                self.admin.error = None;
                self.admin.notice = None;
                vec![UiCommand::Admin(AdminAction::CreateRecoveryTicket {
                    user_id,
                })]
            }
            UserAction::DismissRecoveryTicket => {
                self.admin.people.created_ticket = None;
                Vec::new()
            }
            UserAction::OpenUnlinkUserDevices(user_id) => {
                self.open_unlink_user_devices(user_id);
                Vec::new()
            }
        }
    }

    fn delete_chat_message(&mut self, id: String) -> Vec<UiCommand> {
        let can_moderate = matches!(
            &self.screen,
            Screen::InRoom(room) if self.admin.can_moderate_room(&room.room)
        );
        self.with_room(|room| room.delete_chat(id, can_moderate))
    }

    fn stage_pasted_image(&mut self, image: PendingPastedImage) {
        if let Screen::InRoom(room) = &mut self.screen {
            if let Some(previous) = room.chat.pending_paste.replace(image)
                && room
                    .chat
                    .pending_paste
                    .as_ref()
                    .is_some_and(|current| current.path != previous.path)
            {
                self.pending_paste_deletes.push(previous.path);
            }
        } else {
            self.pending_paste_deletes.push(image.path);
        }
    }

    fn toggle_chat(&mut self) {
        if let Screen::InRoom(state) = &mut self.screen {
            state.chat.open = !state.chat.open;
            self.chat_open = state.chat.open;
            if state.chat.open {
                state.chat.unread = 0;
            }
            self.pending_save = Some(self.settings_snapshot());
        }
    }
}
