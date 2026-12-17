//! UI commands and admin actions handled by the simulated session.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use zenha_core::{AdminAction, DeviceSecret, RecoveryCode, RemovalReason};
use zenha_protocol::{AdminRoom, RecoveryTicketResponse, VoiceState, normalize_recovery_code};

use crate::ui_model::{UiCommand, UiEvent};

use super::fixtures::demo_targets;
use super::{
    DEMO_AVATAR_IDENTITY, DEMO_AVATAR_VERSION, DEMO_MOD_PASSWORD, DemoOccupant, DemoRoom,
    DemoSession, SELF_IDENTITY,
};

impl DemoSession {
    pub(super) fn handle(&mut self, command: UiCommand) {
        match command {
            UiCommand::Join { room } => self.join(room),
            UiCommand::UnlockRoom { room, password } => self.unlock(&room, &password),
            UiCommand::Leave => {
                self.scheduled.clear();
                self.room = None;
                self.mic_meter = None;
                self.participants.clear();
                self.reset_share();
                self.schedule(Duration::ZERO, UiEvent::Left);
            }
            UiCommand::SetMuted(muted) => self.set_muted(muted),
            UiCommand::SetDeafened(_) | UiCommand::SetAvatar { .. } | UiCommand::ClearAvatar => {}
            UiCommand::SetDisplayName { name } => self.set_display_name(name),
            UiCommand::SendChat { text, save } => self.chat(text, save),
            UiCommand::LoadChatHistory { before } => self.load_chat_history(before),
            UiCommand::DeleteChat { id } => self.delete_chat(id),
            UiCommand::SendFile { path } => self.send_file(path),
            UiCommand::RefreshAudioDevices => self.publish_audio_devices(),
            UiCommand::SetInputDevice(id) => {
                self.input = id;
                self.publish_audio_devices();
            }
            UiCommand::SetNoiseGate(threshold) => {
                self.noise_gate = threshold;
            }
            UiCommand::SetNoiseSuppression(_)
            | UiCommand::SetEchoCancellation(_)
            | UiCommand::SetStreamVolume(_)
            | UiCommand::SetParticipantVolume { .. }
            | UiCommand::PlayCue(_) => {}
            UiCommand::SetOutputDevice(id) => {
                self.output = id;
                self.publish_audio_devices();
            }
            UiCommand::RefreshCaptureTargets => {
                self.scheduled
                    .retain(|s| !matches!(s.event, UiEvent::CaptureThumbnail { .. }));
                let targets = demo_targets();
                self.schedule(
                    Duration::ZERO,
                    UiEvent::CaptureTargetsUpdated(targets.clone()),
                );
                for (index, target) in targets.into_iter().enumerate() {
                    let width = zenha_core::CAPTURE_THUMBNAIL_MAX_SIDE;
                    let height = (width * 9 / 16).max(2);
                    let bgra =
                        zenha_core::TestPatternSource::render(width, height, index as u64 * 12);
                    let frame = zenha_core::BgraFrame {
                        width,
                        height,
                        stride: width as usize * 4,
                        data: &bgra,
                    };
                    if let Ok(vf) = zenha_core::bgra_to_video_frame(&frame, width) {
                        let delay = if self.delays.reply.is_zero() {
                            Duration::ZERO
                        } else {
                            Duration::from_millis((index as u64 + 1) * 90)
                        };
                        self.schedule(
                            delay,
                            UiEvent::CaptureThumbnail {
                                id: target.id,
                                width: vf.width as usize,
                                height: vf.height as usize,
                                rgba: vf.rgba,
                            },
                        );
                    }
                }
            }
            UiCommand::CancelCaptureTargets => self.cancel_capture_targets(),
            UiCommand::StartScreenShare { target_id, .. } => self.start_share(&target_id),
            UiCommand::StopScreenShare => {
                if self.share_preview.take().is_some() {
                    self.schedule(Duration::ZERO, UiEvent::ScreenShareStopped);
                }
            }
            UiCommand::WatchScreenShare { identity } => self.watch_share(identity),
            UiCommand::StopWatching => {
                if self.watch.take().is_some() {
                    self.schedule(Duration::ZERO, UiEvent::WatchingStopped);
                }
            }
            UiCommand::SetUiVisible(_) => {}
            UiCommand::SetMicMeter(enabled) => self.mic_meter_on = enabled,
            UiCommand::RefreshRooms => {
                let rooms = self.rooms();
                self.schedule(Duration::ZERO, UiEvent::RoomsUpdated(rooms));
            }
            UiCommand::AdminLogin { password } => {
                if password.is_empty() {
                    self.schedule(
                        Duration::ZERO,
                        UiEvent::AdminFailed {
                            message: "Senha de administrador incorreta.".to_owned(),
                        },
                    );
                } else if password == DEMO_MOD_PASSWORD {
                    self.admin_active = true;
                    self.admin_is_global = false;
                    self.admin_moderated_rooms = vec!["geral".to_owned()];
                    self.schedule(
                        Duration::ZERO,
                        UiEvent::AdminChanged {
                            active: true,
                            is_admin: false,
                            moderated_rooms: self.admin_moderated_rooms.clone(),
                        },
                    );
                    let rooms = self.rooms();
                    self.schedule(Duration::ZERO, UiEvent::RoomsUpdated(rooms));
                } else {
                    self.admin_active = true;
                    self.admin_is_global = true;
                    self.admin_moderated_rooms.clear();
                    self.schedule(
                        Duration::ZERO,
                        UiEvent::AdminChanged {
                            active: true,
                            is_admin: true,
                            moderated_rooms: Vec::new(),
                        },
                    );
                    let rooms = self.rooms();
                    self.schedule(Duration::ZERO, UiEvent::RoomsUpdated(rooms));
                }
            }
            UiCommand::AdminLogout => {
                self.admin_active = false;
                self.admin_is_global = false;
                self.admin_moderated_rooms.clear();
                self.schedule(
                    Duration::ZERO,
                    UiEvent::AdminChanged {
                        active: false,
                        is_admin: false,
                        moderated_rooms: Vec::new(),
                    },
                );
                let rooms = self.rooms();
                self.schedule(Duration::ZERO, UiEvent::RoomsUpdated(rooms));
            }
            UiCommand::Admin(action) => self.handle_admin(action),
            UiCommand::RecoverAccount { code } => self.handle_recover_account(&code),
            UiCommand::ManageDevices { cached, unlink } => {
                self.handle_manage_devices(cached.is_some(), unlink.is_some());
            }
            UiCommand::RotateRecoveryCode => self.handle_rotate_recovery_code(),
        }
    }

    fn handle_recover_account(&mut self, code: &str) {
        let Some(normalized) = normalize_recovery_code(code) else {
            self.schedule(
                Duration::ZERO,
                UiEvent::AccountFailed {
                    message: "Código de recuperação inválido ou expirado.".to_owned(),
                },
            );
            return;
        };
        self.recovery_counter += 1;
        let next_code = format!("REC{:02}-ZENHA-23456-789AB", self.recovery_counter % 100);
        self.schedule(
            Duration::ZERO,
            UiEvent::AccountReady {
                user_id: SELF_IDENTITY.to_owned(),
                device_secret: DeviceSecret(format!(
                    "demo-device-secret-{}",
                    self.recovery_counter
                )),
                recovery_code: RecoveryCode(next_code),
            },
        );
        if normalized.starts_with("MOD") {
            self.admin_active = true;
            self.admin_is_global = false;
            self.admin_moderated_rooms = vec!["geral".to_owned()];
            self.schedule(
                Duration::ZERO,
                UiEvent::AdminChanged {
                    active: true,
                    is_admin: false,
                    moderated_rooms: self.admin_moderated_rooms.clone(),
                },
            );
        } else if normalized.starts_with("ADM") {
            self.admin_active = true;
            self.admin_is_global = true;
            self.admin_moderated_rooms.clear();
            self.schedule(
                Duration::ZERO,
                UiEvent::AdminChanged {
                    active: true,
                    is_admin: true,
                    moderated_rooms: Vec::new(),
                },
            );
        }
    }

    fn handle_manage_devices(&mut self, has_code: bool, unlink: bool) {
        let device = |id: &str, current| zenha_protocol::LinkedDevice {
            id: id.to_owned(),
            current,
            last_name: "Você".to_owned(),
            last_used_unix_ms: 1_766_000_000_000,
        };
        let mut devices = vec![device("a1b2c3", true)];
        if !unlink {
            devices.push(device("d4e5f6", false));
        }
        self.schedule(
            Duration::ZERO,
            UiEvent::DevicesUpdated {
                devices,
                code_valid: has_code && !unlink,
                new_code: unlink.then(|| RecoveryCode("NEW00-ZENHA-23456-789AB".to_owned())),
            },
        );
    }

    fn handle_rotate_recovery_code(&mut self) {
        self.recovery_counter += 1;
        let next_code = format!("NEW{:02}-ZENHA-23456-789AB", self.recovery_counter % 100);
        self.schedule(
            Duration::ZERO,
            UiEvent::RecoveryCodeRotated {
                recovery_code: RecoveryCode(next_code),
            },
        );
    }

    fn emit_admin_forbidden(&mut self) {
        self.schedule(
            Duration::ZERO,
            UiEvent::AdminFailed {
                message: "Você não tem permissão para fazer isso.".to_owned(),
            },
        );
    }

    fn require_global_admin(&mut self) -> bool {
        if !self.admin_is_global {
            self.emit_admin_forbidden();
            return false;
        }
        true
    }

    fn require_room_moderator(&mut self, room: &str) -> bool {
        if !self.can_moderate_room(room) {
            self.emit_admin_forbidden();
            return false;
        }
        true
    }

    pub(super) fn handle_admin(&mut self, action: AdminAction) {
        if !self.admin_active {
            self.schedule(
                Duration::ZERO,
                UiEvent::AdminFailed {
                    message: "Sessão de administrador expirada. Entre novamente.".to_owned(),
                },
            );
            return;
        }
        match action {
            AdminAction::CreateRoom {
                title,
                password,
                parent,
            } => {
                if !self.require_global_admin() {
                    return;
                }
                self.room_counter += 1;
                let id = format!("demo-sala-{}", self.room_counter);
                let position = self.rooms_list.len();
                let password = password.filter(|p| !p.is_empty());
                let parent = parent.filter(|p| !p.is_empty());
                let created = AdminRoom {
                    id: id.clone(),
                    title: title.clone(),
                    position,
                    locked: password.is_some(),
                    parent: parent.clone(),
                };
                self.rooms_list.push(DemoRoom {
                    id,
                    title,
                    idle_occupants: Vec::new(),
                    password,
                    parent,
                });
                self.schedule(Duration::ZERO, UiEvent::AdminRoomCreated(created));
                let rooms = self.rooms();
                self.schedule(Duration::ZERO, UiEvent::RoomsUpdated(rooms));
            }
            AdminAction::UpdateRoom {
                id,
                title,
                position,
                password,
                parent,
            } => {
                if !self.require_global_admin() {
                    return;
                }
                let Some(idx) = self.rooms_list.iter().position(|r| r.id == id) else {
                    self.schedule(
                        Duration::ZERO,
                        UiEvent::AdminFailed {
                            message: "Sala, participante ou mensagem não encontrado no servidor."
                                .to_owned(),
                        },
                    );
                    return;
                };
                let mut entry = self.rooms_list.remove(idx);
                if let Some(title) = title {
                    entry.title = title;
                }
                if let Some(password) = password {
                    entry.password = Some(password).filter(|p| !p.is_empty());
                    self.unlocked.retain(|owner| *owner != entry.id);
                }
                if let Some(parent) = parent {
                    entry.parent = Some(parent).filter(|p| !p.is_empty());
                }
                let final_pos = position.unwrap_or(idx).min(self.rooms_list.len());
                let updated = AdminRoom {
                    id: entry.id.clone(),
                    title: entry.title.clone(),
                    position: final_pos,
                    locked: entry.password.is_some(),
                    parent: entry.parent.clone(),
                };
                self.rooms_list.insert(final_pos, entry);
                self.schedule(Duration::ZERO, UiEvent::AdminRoomUpdated(updated));
                let rooms = self.rooms();
                self.schedule(Duration::ZERO, UiEvent::RoomsUpdated(rooms));
            }
            AdminAction::DeleteRoom { id } => {
                if !self.require_global_admin() {
                    return;
                }
                if self.rooms_list.len() <= 1 {
                    self.schedule(
                        Duration::ZERO,
                        UiEvent::AdminFailed {
                            message: "Não é possível apagar a última sala.".to_owned(),
                        },
                    );
                    return;
                }
                let before = self.rooms_list.len();
                self.rooms_list.retain(|r| r.id != id);
                for room in &mut self.rooms_list {
                    if room.parent.as_deref() == Some(id.as_str()) {
                        room.parent = None;
                    }
                }
                if self.rooms_list.len() == before {
                    self.schedule(
                        Duration::ZERO,
                        UiEvent::AdminFailed {
                            message: "Sala, participante ou mensagem não encontrado no servidor."
                                .to_owned(),
                        },
                    );
                    return;
                }
                if self.room.as_deref() == Some(id.as_str()) {
                    self.room = None;
                    self.mic_meter = None;
                    self.participants.clear();
                    self.share_preview = None;
                    self.watch = None;
                    self.ana_sharing = false;
                    self.schedule(Duration::ZERO, UiEvent::Left);
                    self.schedule(
                        Duration::ZERO,
                        UiEvent::RemovedFromRoom {
                            reason: RemovalReason::RoomDeleted,
                        },
                    );
                }
                self.schedule(Duration::ZERO, UiEvent::AdminRoomDeleted { id });
                let rooms = self.rooms();
                self.schedule(Duration::ZERO, UiEvent::RoomsUpdated(rooms));
            }
            AdminAction::MuteParticipant { room, identity } => {
                if self.require_room_moderator(&room) {
                    self.demo_mute_participant(&room, &identity);
                }
            }
            AdminAction::StopShareParticipant { room, identity } => {
                if self.require_room_moderator(&room) {
                    self.stop_remote_demo_share(&identity);
                }
            }
            AdminAction::KickParticipant { room, identity } => {
                if self.require_room_moderator(&room) {
                    self.demo_kick_participant(&room, identity);
                }
            }
            AdminAction::MoveParticipant {
                room,
                identity,
                to_room,
            } => {
                if self.require_room_moderator(&room) {
                    self.demo_move_participant(&room, identity, &to_room);
                }
            }
            AdminAction::DeleteChat { room, id } => {
                if self.require_room_moderator(&room) {
                    self.schedule(
                        Duration::ZERO,
                        UiEvent::ChatDeleted {
                            id,
                            sender: String::new(),
                        },
                    );
                }
            }
            AdminAction::RotateInvite { .. } => {
                if self.require_global_admin() {
                    self.schedule(Duration::ZERO, UiEvent::AdminInviteRotated);
                }
            }
            AdminAction::ListWebhooks => {
                if self.require_global_admin() {
                    self.list_webhooks();
                }
            }
            AdminAction::CreateWebhook { room, name } => {
                if self.require_global_admin() {
                    self.create_webhook(room, name);
                }
            }
            AdminAction::DeleteWebhook { id } => {
                if self.require_global_admin() {
                    self.delete_webhook(id);
                }
            }
            AdminAction::ListUsers => {
                if self.require_global_admin() {
                    let users = self.demo_users.clone();
                    self.schedule(Duration::ZERO, UiEvent::AdminUsers(users));
                }
            }
            AdminAction::AddRoomModerator { room, user_id } => {
                if !self.require_global_admin() {
                    return;
                }
                let Some(user) = self.demo_users.iter_mut().find(|u| u.user_id == user_id) else {
                    self.emit_admin_not_found();
                    return;
                };
                if !user.moderated_rooms.contains(&room) {
                    user.moderated_rooms.push(room.clone());
                    user.moderated_rooms.sort();
                }
                self.schedule(
                    Duration::ZERO,
                    UiEvent::AdminRoomModeratorAdded { room, user_id },
                );
            }
            AdminAction::RemoveRoomModerator { room, user_id } => {
                if !self.require_global_admin() {
                    return;
                }
                let Some(user) = self.demo_users.iter_mut().find(|u| u.user_id == user_id) else {
                    self.emit_admin_not_found();
                    return;
                };
                user.moderated_rooms.retain(|r| r != &room);
                self.schedule(
                    Duration::ZERO,
                    UiEvent::AdminRoomModeratorRemoved { room, user_id },
                );
            }
            AdminAction::ListRoomModerators { .. } | AdminAction::ListRoomMembers { .. } => {
                let _ = self.require_global_admin();
            }
            AdminAction::AddRoomMember { room, user_id } => {
                if !self.require_global_admin() {
                    return;
                }
                let Some(user) = self.demo_users.iter_mut().find(|u| u.user_id == user_id) else {
                    self.emit_admin_not_found();
                    return;
                };
                if !user.member_rooms.contains(&room) {
                    user.member_rooms.push(room.clone());
                    user.member_rooms.sort();
                }
                self.schedule(
                    Duration::ZERO,
                    UiEvent::AdminRoomMemberAdded { room, user_id },
                );
            }
            AdminAction::RemoveRoomMember { room, user_id } => {
                if !self.require_global_admin() {
                    return;
                }
                let Some(user) = self.demo_users.iter_mut().find(|u| u.user_id == user_id) else {
                    self.emit_admin_not_found();
                    return;
                };
                user.member_rooms.retain(|r| r != &room);
                self.schedule(
                    Duration::ZERO,
                    UiEvent::AdminRoomMemberRemoved { room, user_id },
                );
            }
            AdminAction::CreateRecoveryTicket { user_id } => {
                if !self.require_global_admin() {
                    return;
                }
                if !self.demo_users.iter().any(|u| u.user_id == user_id) {
                    self.emit_admin_not_found();
                    return;
                }
                self.ticket_counter += 1;
                let now_ms = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX));
                let ticket = RecoveryTicketResponse {
                    code: format!("TKT{:02}-ZENHA-23456-789AB", self.ticket_counter % 100),
                    expires_at_unix_ms: now_ms.saturating_add(86_400_000),
                };
                self.schedule(
                    Duration::ZERO,
                    UiEvent::AdminRecoveryTicketCreated { user_id, ticket },
                );
            }
            AdminAction::UnlinkUserDevices { user_id } => {
                if !self.require_global_admin() {
                    return;
                }
                let Some(user) = self.demo_users.iter_mut().find(|u| u.user_id == user_id) else {
                    self.emit_admin_not_found();
                    return;
                };
                user.device_count = 0;
                self.schedule(
                    Duration::ZERO,
                    UiEvent::AdminUserDevicesUnlinked { user_id },
                );
            }
        }
    }

    fn emit_admin_not_found(&mut self) {
        self.schedule(
            Duration::ZERO,
            UiEvent::AdminFailed {
                message: "Sala, participante ou mensagem não encontrado no servidor.".to_owned(),
            },
        );
    }

    fn stop_remote_demo_share(&mut self, identity: &str) {
        if identity == DEMO_AVATAR_IDENTITY && self.ana_sharing {
            self.ana_sharing = false;
            if self.watch.take().is_some() {
                self.schedule(Duration::ZERO, UiEvent::WatchingStopped);
            }
            self.schedule(
                Duration::ZERO,
                UiEvent::RemoteScreenShareStopped {
                    identity: identity.to_owned(),
                },
            );
        }
    }

    fn demo_mute_participant(&mut self, room: &str, identity: &str) {
        if self.room.as_deref() == Some(room) {
            let Some(participant) = self
                .participants
                .iter_mut()
                .find(|p| p.identity == identity)
            else {
                self.emit_admin_not_found();
                return;
            };
            participant.muted = true;
            let updated = participant.clone();
            self.schedule(Duration::ZERO, UiEvent::ParticipantUpdated(updated));
            let rooms = self.rooms();
            self.schedule(Duration::ZERO, UiEvent::RoomsUpdated(rooms));
            return;
        }
        let Some(target_room) = self.rooms_list.iter_mut().find(|r| r.id == room) else {
            self.emit_admin_not_found();
            return;
        };
        let Some(occupant) = target_room
            .idle_occupants
            .iter_mut()
            .find(|o| o.identity == identity)
        else {
            self.emit_admin_not_found();
            return;
        };
        occupant.voice.muted = true;
        let rooms = self.rooms();
        self.schedule(Duration::ZERO, UiEvent::RoomsUpdated(rooms));
    }

    fn demo_kick_participant(&mut self, room: &str, identity: String) {
        if self.room.as_deref() == Some(room) {
            let before = self.participants.len();
            self.participants.retain(|p| p.identity != identity);
            if self.participants.len() == before {
                self.emit_admin_not_found();
                return;
            }
            self.stop_remote_demo_share(&identity);
            self.schedule(Duration::ZERO, UiEvent::ParticipantLeft { identity });
            let rooms = self.rooms();
            self.schedule(Duration::ZERO, UiEvent::RoomsUpdated(rooms));
            return;
        }
        let Some(target_room) = self.rooms_list.iter_mut().find(|r| r.id == room) else {
            self.emit_admin_not_found();
            return;
        };
        let Some(pos) = target_room
            .idle_occupants
            .iter()
            .position(|o| o.identity == identity)
        else {
            self.emit_admin_not_found();
            return;
        };
        target_room.idle_occupants.remove(pos);
        let rooms = self.rooms();
        self.schedule(Duration::ZERO, UiEvent::RoomsUpdated(rooms));
    }

    fn demo_move_participant(&mut self, room: &str, identity: String, to_room: &str) {
        if room == to_room || !self.rooms_list.iter().any(|r| r.id == to_room) {
            self.emit_admin_not_found();
            return;
        }
        let occupant = if self.room.as_deref() == Some(room) {
            let Some(pos) = self
                .participants
                .iter()
                .position(|p| p.identity == identity)
            else {
                self.emit_admin_not_found();
                return;
            };
            let removed = self.participants.remove(pos);
            self.stop_remote_demo_share(&identity);
            self.schedule(
                Duration::ZERO,
                UiEvent::ParticipantLeft {
                    identity: identity.clone(),
                },
            );
            DemoOccupant {
                identity: removed.identity,
                name: removed.name,
                voice: VoiceState {
                    muted: removed.muted,
                    deafened: removed.deafened,
                },
            }
        } else {
            let Some(source) = self.rooms_list.iter_mut().find(|r| r.id == room) else {
                self.emit_admin_not_found();
                return;
            };
            let Some(pos) = source
                .idle_occupants
                .iter()
                .position(|o| o.identity == identity)
            else {
                self.emit_admin_not_found();
                return;
            };
            source.idle_occupants.remove(pos)
        };

        if self.room.as_deref() == Some(to_room) {
            let mut participant = Self::participant(&occupant.identity, &occupant.name);
            participant.muted = occupant.voice.muted;
            participant.deafened = occupant.voice.deafened;
            if occupant.identity == DEMO_AVATAR_IDENTITY {
                participant.avatar_version = Some(DEMO_AVATAR_VERSION.to_owned());
            }
            self.participants.push(participant.clone());
            self.schedule(Duration::ZERO, UiEvent::ParticipantJoined(participant));
        } else if let Some(dest) = self.rooms_list.iter_mut().find(|r| r.id == to_room) {
            dest.idle_occupants.push(occupant);
        }
        let rooms = self.rooms();
        self.schedule(Duration::ZERO, UiEvent::RoomsUpdated(rooms));
    }
}
