//! State transition for each `UiEvent` coming from the session.

use zenha_core::{Cue, RemovalReason};
use zenha_protocol::{RoomSummary, VoiceState};

use crate::ui_model::{AudioDeviceView, UiCommand, UiEvent};

use super::admin::upsert_admin_room;
use super::room::{RoomEventOutcome, apply_room_event};
use super::{
    AdminDialog, AdminTab, AppState, CredentialOp, MicLevelView, Screen, room_display_title,
};

impl AppState {
    pub fn apply_event(&mut self, event: UiEvent) {
        match event {
            UiEvent::RoomsUpdated(rooms) => self.on_rooms_updated(rooms),
            UiEvent::RoomsFailed { message } => {
                self.release_account_request(&message);
                if self.room_password.as_ref().is_some_and(|d| d.busy) {
                    self.on_room_unlock_failed(message);
                } else {
                    self.route_banner_error(message);
                }
            }
            UiEvent::RoomUnlocked { room, key } => {
                let commands = self.on_room_unlocked(&room, &key.0);
                self.pending_commands.extend(commands);
            }
            UiEvent::RoomUnlockFailed { message } => self.on_room_unlock_failed(message),
            UiEvent::RoomLocked { room } => self.on_room_locked(room),
            UiEvent::InviteRejected => self.on_invite_rejected(),
            UiEvent::AudioDevicesUpdated {
                inputs, outputs, ..
            } => self.on_audio_devices_updated(inputs, outputs),
            UiEvent::Joined {
                room,
                local_identity,
                participants,
            } => self.on_joined(room, local_identity, participants),
            UiEvent::LocalAvatarChanged { version } => {
                self.avatar_notice = None;
                if self.avatar_version != version {
                    self.avatar_version = version;
                    self.pending_save = Some(self.settings_snapshot());
                }
            }
            UiEvent::AvatarFailed { message } => self.avatar_notice = Some(message),
            UiEvent::AvatarCached { .. } => {}
            UiEvent::CaptureTargetsUpdated(targets) => self.picker.set_targets(targets),
            UiEvent::CaptureThumbnail {
                id,
                width,
                height,
                rgba,
            } => self.picker.set_thumbnail(id, width, height, rgba),
            UiEvent::Failed { message } => {
                self.pending_move_notice = None;
                if matches!(self.screen, Screen::Connecting { .. } | Screen::InRoom(_)) {
                    self.lobby_error = Some(message);
                }
                self.leave_to_lobby();
            }
            UiEvent::MicLevel {
                level_db,
                gate_open,
            } => {
                if matches!(self.screen, Screen::InRoom(_)) && self.audio.noise.uses_own_capture() {
                    self.audio.mic_level = Some(MicLevelView {
                        level_db,
                        gate_open,
                    });
                }
            }
            UiEvent::Left => {
                self.pending_move_notice = None;
                self.leave_to_lobby();
            }
            UiEvent::AccountReady {
                user_id,
                device_secret,
                recovery_code,
            } => self.on_account_ready(user_id, device_secret.0, recovery_code.0),
            UiEvent::DeviceLinkCreated { code } => self.on_device_link_created(&code.0),
            UiEvent::RoomInviteCreated { code } => self.on_room_invite_created(&code.0),
            UiEvent::RoomInviteAccepted => self.pending_room_invite = None,
            UiEvent::RoomInviteFailed {
                message,
                code_refused,
            } => self.on_room_invite_failed(message, code_refused),
            UiEvent::DevicesUpdated {
                devices,
                code_valid,
                new_code,
            } => self.devices_updated(devices, code_valid, new_code),
            UiEvent::RecoveryCodeRotated { recovery_code } => {
                self.on_recovery_code_rotated(recovery_code.0);
            }
            UiEvent::AccountRecoveryRequired { reason } => {
                self.on_account_recovery_required(reason);
            }
            UiEvent::AccountFailed { message } => self.on_account_failed(message),
            UiEvent::AdminChanged {
                active,
                is_admin,
                moderated_rooms,
            } => self.on_admin_changed(active, is_admin, moderated_rooms),
            UiEvent::AdminRoomCreated(room) | UiEvent::AdminRoomUpdated(room) => {
                if !matches!(self.screen, Screen::Onboarding) {
                    upsert_admin_room(&mut self.rooms, room);
                }
            }
            UiEvent::AdminRoomDeleted { id } => {
                if !matches!(self.screen, Screen::Onboarding) {
                    self.rooms.retain(|r| r.name != id);
                    self.prune_admin_dialog_for_rooms();
                }
            }
            UiEvent::AdminInviteRotated => self.on_admin_invite_rotated(),
            UiEvent::AdminWebhooks(webhooks) => self.on_webhooks_listed(webhooks),
            UiEvent::AdminWebhookCreated(created) => self.on_webhook_created(created),
            UiEvent::AdminWebhookDeleted { id } => self.on_webhook_deleted(&id),
            UiEvent::AdminUsers(users) => self.on_admin_users_listed(users),
            UiEvent::AdminRoomModeratorAdded { room, user_id } => {
                self.on_admin_room_moderator_changed(&room, &user_id, true);
            }
            UiEvent::AdminRoomModeratorRemoved { room, user_id } => {
                self.on_admin_room_moderator_changed(&room, &user_id, false);
            }
            UiEvent::AdminRoomMemberAdded { room, user_id } => {
                self.on_admin_room_member_changed(&room, &user_id, true);
            }
            UiEvent::AdminRoomMemberRemoved { room, user_id } => {
                self.on_admin_room_member_changed(&room, &user_id, false);
            }
            UiEvent::AdminRecoveryTicketCreated { user_id, ticket } => {
                self.on_admin_recovery_ticket_created(user_id, ticket);
            }
            UiEvent::AdminUserDevicesUnlinked { user_id } => {
                self.on_admin_user_devices_unlinked(&user_id);
            }
            UiEvent::AdminStoppedScreenShare => {
                self.set_chat_notice("Um admin parou sua transmissão".to_owned());
            }
            UiEvent::MovedByAdmin { to_room } => self.on_moved_by_admin(&to_room),
            UiEvent::RemovedFromRoom { reason } => self.on_removed_from_room(reason),
            UiEvent::AdminFailed { message } => self.on_admin_failed(message),
            UiEvent::CommandFailed { message } => {
                self.release_account_request(&message);
                self.route_banner_error(message);
            }
            other => self.on_room_event(other),
        }
    }

    fn on_rooms_updated(&mut self, mut rooms: Vec<RoomSummary>) {
        if !matches!(self.screen, Screen::Onboarding) {
            for room in &mut rooms {
                sort_room_occupants(room);
            }
            self.rooms = rooms;
            self.lobby_error = None;
            self.prune_admin_dialog_for_rooms();
            if let Some((server, password)) = self.pending_password_save.take() {
                self.saved_credential = Some((server.clone(), password.clone()));
                self.pending_credential_ops
                    .push(CredentialOp::Store { server, password });
            }
        }
    }

    fn on_audio_devices_updated(
        &mut self,
        inputs: Vec<AudioDeviceView>,
        outputs: Vec<AudioDeviceView>,
    ) {
        self.audio.inputs = inputs;
        self.audio.outputs = outputs;
        self.audio.loaded = true;
        self.sync_room_missing_device_notice();
        if self.audio.devices_refreshing {
            self.audio.devices_refreshing = false;
            self.audio.devices_refresh_seq = self.audio.devices_refresh_seq.wrapping_add(1);
        }
    }

    fn on_admin_changed(&mut self, active: bool, is_admin: bool, moderated_rooms: Vec<String>) {
        if active {
            self.admin.active = true;
            self.admin.is_global_admin = is_admin;
            self.admin.moderated_rooms = moderated_rooms;
            self.admin.error = None;
            if self.audio.open && is_admin {
                if let Some(command) = self.request_webhooks() {
                    self.pending_commands.push(command);
                }
                if self.admin.tab == AdminTab::People
                    && let Some(command) = self.request_admin_users(false)
                {
                    self.pending_commands.push(command);
                }
            }
        } else {
            self.admin.reset();
        }
        if !matches!(self.screen, Screen::Onboarding) {
            self.pending_commands.push(UiCommand::RefreshRooms);
        }
    }

    fn on_admin_invite_rotated(&mut self) {
        let code = std::mem::take(&mut self.admin.new_invite_input);
        if !code.is_empty() {
            self.active_password = code.clone();
            if !self.form.invite_code.is_empty() {
                self.form.invite_code = code.clone();
            }
            if let Some((server, _)) = self.saved_credential.take() {
                self.saved_credential = Some((server.clone(), code.clone()));
                self.pending_credential_ops.push(CredentialOp::Store {
                    server,
                    password: code,
                });
            }
        }
        self.admin
            .set_notice("Código de convite atualizado.".to_owned());
    }

    fn on_moved_by_admin(&mut self, to_room: &str) {
        let title = room_display_title(&self.rooms, to_room).to_owned();
        let message = format!("Um admin moveu você para {title}");
        self.pending_move_notice = Some(message.clone());
        self.set_chat_notice(message);
        if matches!(
            &self.admin.dialog,
            Some(AdminDialog::KickParticipant { .. })
        ) {
            self.admin.dialog = None;
        }
    }

    fn on_removed_from_room(&mut self, reason: RemovalReason) {
        self.pending_move_notice = None;
        if !matches!(self.screen, Screen::Onboarding | Screen::Lobby) {
            self.leave_to_lobby();
        }
        if !matches!(self.screen, Screen::Onboarding) {
            let message = match reason {
                RemovalReason::Kicked => "Você foi removido da sala".to_owned(),
                RemovalReason::RoomDeleted => "A sala foi apagada".to_owned(),
                RemovalReason::JoinedElsewhere => {
                    "Você entrou nesta sala por outro dispositivo".to_owned()
                }
            };
            self.lobby_notice = Some(message);
        }
    }

    fn on_admin_failed(&mut self, message: String) {
        self.admin.webhooks.creating = false;
        self.admin.people.loading = false;
        self.admin.set_error(message.clone());
        if !self.audio.open {
            self.notify(message);
        }
    }

    pub(super) fn notify(&mut self, message: String) {
        match &mut self.screen {
            Screen::InRoom(room) => room.chat.set_notice(message),
            Screen::Lobby | Screen::Connecting { .. } => self.lobby_notice = Some(message),
            Screen::Onboarding => {}
        }
    }

    fn on_room_event(&mut self, other: UiEvent) {
        if let UiEvent::ParticipantLeft { ref identity } = other
            && matches!(
                &self.admin.dialog,
                Some(AdminDialog::KickParticipant { identity: target, .. })
                    if target == identity
            )
        {
            self.admin.dialog = None;
        }
        let window_focused = self.window_focused;
        let outcome = if let Screen::InRoom(state) = &mut self.screen {
            apply_room_event(state, other, window_focused)
        } else {
            RoomEventOutcome::default()
        };
        if let Some(summary) = outcome.gc_summary {
            self.pending_gc_notifications.push(summary);
        }
        if let Some(cue) = outcome.cue
            && let Some(cmd) = self.room_cue(cue)
        {
            if cue == Cue::ConnectionLost
                && let Screen::InRoom(state) = &mut self.screen
            {
                state.connection_lost_cued = true;
            }
            self.pending_commands.push(cmd);
        }
    }

    fn route_banner_error(&mut self, message: String) {
        match &mut self.screen {
            Screen::InRoom(room) => room.chat.set_notice(message),
            Screen::Lobby | Screen::Connecting { .. } => self.lobby_error = Some(message),
            Screen::Onboarding => {}
        }
    }
}

fn sort_room_occupants(room: &mut RoomSummary) {
    let len = room.participants.len();
    if len <= 1 {
        if !room.identities.is_empty() && room.identities.len() != len {
            room.identities.clear();
        }
        return;
    }
    let has_voice = room.voice.len() == len;
    let has_identities = room.identities.len() == len;
    if !has_identities && !room.identities.is_empty() {
        room.identities.clear();
    }
    let mut entries: Vec<(String, VoiceState, String)> = (0..len)
        .map(|i| {
            (
                std::mem::take(&mut room.participants[i]),
                if has_voice {
                    room.voice[i]
                } else {
                    VoiceState::default()
                },
                if has_identities {
                    std::mem::take(&mut room.identities[i])
                } else {
                    String::new()
                },
            )
        })
        .collect();
    entries.sort_by_cached_key(|(name, _, _)| name.to_lowercase());
    room.participants.clear();
    if has_voice {
        room.voice.clear();
    }
    if has_identities {
        room.identities.clear();
    }
    for (name, voice, identity) in entries {
        room.participants.push(name);
        if has_voice {
            room.voice.push(voice);
        }
        if has_identities {
            room.identities.push(identity);
        }
    }
}
