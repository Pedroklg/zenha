//! `TokenClient` implementation for `FakeTokenClient`.

use std::collections::BTreeMap;

use super::token::AdminTokenCall;

use async_trait::async_trait;
use zenha_protocol::{
    AccountResponse, AdminLoginRequest, AdminLoginResponse, AdminRoom, AdminUser, AdminWebhook,
    AvatarUploadResponse, ChatHistoryResponse, ChatMessage, CreateRoomRequest,
    CreateWebhookRequest, CreatedWebhook, MoveParticipantRequest, RecoverAccountRequest,
    RecoveryCodeResponse, RecoveryTicketResponse, RegisterAccountRequest, RoomSummary,
    RotateRecoveryCodeRequest, SaveChatRequest, TokenRequest, TokenResponse, UnlockRoomRequest,
    UnlockRoomResponse, UpdateInviteRequest, UpdateRoomRequest,
};

use crate::api::SessionError;
use crate::net::token::TokenClient;

use super::lock;
use super::token::FakeTokenClient;

#[async_trait]
impl TokenClient for FakeTokenClient {
    async fn register_account(
        &self,
        request: RegisterAccountRequest,
    ) -> Result<AccountResponse, SessionError> {
        let mut state = lock(&self.state);
        state.register_calls.push(request.clone());
        if let Some(result) = state.register_results.pop_front() {
            return result;
        }
        if state.reject_invite {
            return Err(SessionError::InviteRejected);
        }
        if !state.accounts_enabled {
            return Err(SessionError::AccountUnsupported);
        }
        let n = state.register_calls.len();
        Ok(AccountResponse {
            user_id: request.client_id,
            device_secret: format!("fake-device-secret-{n}"),
            recovery_code: format!("FAKE{n}-11111-22222-33333"),
        })
    }

    async fn recover_account(
        &self,
        request: RecoverAccountRequest,
    ) -> Result<AccountResponse, SessionError> {
        let mut state = lock(&self.state);
        state.recover_calls.push(request);
        if let Some(result) = state.recover_results.pop_front() {
            return result;
        }
        if state.reject_invite {
            return Err(SessionError::InviteRejected);
        }
        let n = state.recover_calls.len();
        Ok(AccountResponse {
            user_id: "recovered-user".to_owned(),
            device_secret: format!("recovered-secret-{n}"),
            recovery_code: format!("RECV{n}-11111-22222-33333"),
        })
    }

    async fn create_device_link(
        &self,
        request: zenha_protocol::DeviceLinkRequest,
    ) -> Result<zenha_protocol::RecoveryTicketResponse, SessionError> {
        if lock(&self.state).reject_device_secret {
            return Err(SessionError::DeviceSecretRejected);
        }
        Ok(zenha_protocol::RecoveryTicketResponse {
            code: format!("LINK-{}", request.device_secret),
            expires_at_unix_ms: 600_000,
        })
    }

    async fn create_room_invite(
        &self,
        request: zenha_protocol::RoomInviteRequest,
    ) -> Result<zenha_protocol::RoomInviteResponse, SessionError> {
        if lock(&self.state).reject_device_secret {
            return Err(SessionError::DeviceSecretRejected);
        }
        Ok(zenha_protocol::RoomInviteResponse {
            code: request.rooms.join(","),
        })
    }

    async fn accept_room_invite(
        &self,
        request: zenha_protocol::AcceptRoomInviteRequest,
    ) -> Result<zenha_protocol::AcceptRoomInviteResponse, SessionError> {
        let mut state = lock(&self.state);
        state.accept_room_invite_calls.push(request.clone());
        if state.reject_device_secret {
            return Err(SessionError::DeviceSecretRejected);
        }
        if request.code == "vencido" {
            return Err(SessionError::RoomInviteRejected);
        }
        let granted: Vec<String> = request.code.split(',').map(str::to_owned).collect();
        for room in &mut state.rooms {
            room.unlocked |= granted.contains(&room.name);
        }
        Ok(zenha_protocol::AcceptRoomInviteResponse { rooms: granted })
    }

    async fn rotate_recovery_code(
        &self,
        request: RotateRecoveryCodeRequest,
    ) -> Result<RecoveryCodeResponse, SessionError> {
        let mut state = lock(&self.state);
        state.rotate_recovery_calls.push(request);
        if let Some(result) = state.rotate_recovery_results.pop_front() {
            return result;
        }
        if state.reject_device_secret {
            return Err(SessionError::DeviceSecretRejected);
        }
        let n = state.rotate_recovery_calls.len();
        Ok(RecoveryCodeResponse {
            recovery_code: format!("ROT0{n}-AAAAA-BBBBB-CCCCC"),
        })
    }

    async fn fetch_token(&self, request: TokenRequest) -> Result<TokenResponse, SessionError> {
        let mut state = lock(&self.state);
        state.requests.push(request.clone());
        if state.reject_invite {
            return Err(SessionError::InviteRejected);
        }
        if state.reject_device_secret && request.device_secret.is_some() {
            return Err(SessionError::DeviceSecretRejected);
        }
        if state.require_account && request.device_secret.is_none() {
            return Err(SessionError::AccountRequired);
        }
        if state.remaining_failures > 0 {
            state.remaining_failures -= 1;
            return Err(SessionError::TokenServer("fake failure".to_owned()));
        }
        if let Some(room_lock) = state.room_locks.get(&request.room)
            && request.room_key.as_deref() != Some(room_lock.key.as_str())
        {
            return Err(SessionError::RoomLocked(request.room));
        }
        Ok(TokenResponse {
            token: format!("token-{}-{}", request.room, state.requests.len()),
            livekit_url: "ws://fake.invalid".to_owned(),
        })
    }

    async fn fetch_rooms(
        &self,
        _invite_code: &str,
        room_keys: &BTreeMap<String, String>,
        admin_jwt: Option<&str>,
        device_secret: Option<&str>,
    ) -> Result<Vec<RoomSummary>, SessionError> {
        let mut state = lock(&self.state);
        state.rooms_calls += 1;
        state.rooms_keys.push(room_keys.clone());
        state.rooms_admin_tokens.push(admin_jwt.map(str::to_owned));
        state
            .rooms_device_secrets
            .push(device_secret.map(str::to_owned));
        if state.reject_invite {
            return Err(SessionError::InviteRejected);
        }
        if state.reject_device_secret && device_secret.is_some() {
            return Err(SessionError::DeviceSecretRejected);
        }
        Ok(state.rooms.clone())
    }

    async fn unlock_room(
        &self,
        room: &str,
        request: UnlockRoomRequest,
    ) -> Result<UnlockRoomResponse, SessionError> {
        let mut state = lock(&self.state);
        state.unlock_calls.push((room.to_owned(), request.clone()));
        if state.reject_device_secret && request.device_secret.is_some() {
            return Err(SessionError::DeviceSecretRejected);
        }
        match state.room_locks.get(room) {
            Some(room_lock) if room_lock.password == request.password => Ok(UnlockRoomResponse {
                room: room_lock.owner.clone(),
                room_key: room_lock.key.clone(),
            }),
            Some(_) => Err(SessionError::RoomPasswordRejected),
            None => Err(SessionError::TokenServer("room has no password".to_owned())),
        }
    }

    async fn save_chat(
        &self,
        jwt: &str,
        room: &str,
        request: SaveChatRequest,
    ) -> Result<ChatMessage, SessionError> {
        let mut state = lock(&self.state);
        state
            .save_calls
            .push((jwt.to_owned(), room.to_owned(), request.clone()));
        if let Some(result) = state.save_results.pop_front() {
            return result;
        }
        let sender = state
            .requests
            .iter()
            .rev()
            .find(|req| req.room == room)
            .map_or_else(|| "local".to_owned(), |req| req.display_name.clone());
        Ok(ChatMessage {
            id: request.id,
            sender,
            sent_at_unix_ms: request.sent_at_unix_ms,
            text: request.text,
            saved: true,
        })
    }

    async fn fetch_chat_history(
        &self,
        jwt: &str,
        room: &str,
        before: Option<&str>,
    ) -> Result<ChatHistoryResponse, SessionError> {
        let mut state = lock(&self.state);
        let cursor = before.map(str::to_owned);
        state
            .history_calls
            .push((jwt.to_owned(), room.to_owned(), cursor.clone()));
        if let Some(result) = state.history_results.pop_front() {
            return result;
        }
        Ok(state
            .chat_history_pages
            .get(&cursor)
            .cloned()
            .unwrap_or(ChatHistoryResponse {
                messages: Vec::new(),
                has_more: false,
                webhook_posts: Vec::new(),
            }))
    }

    async fn delete_chat(&self, jwt: &str, room: &str, id: &str) -> Result<(), SessionError> {
        let mut state = lock(&self.state);
        state
            .delete_calls
            .push((jwt.to_owned(), room.to_owned(), id.to_owned()));
        if let Some(result) = state.delete_results.pop_front() {
            return result;
        }
        Ok(())
    }

    async fn admin_login(
        &self,
        request: AdminLoginRequest,
    ) -> Result<AdminLoginResponse, SessionError> {
        let mut state = lock(&self.state);
        let password_empty = request.password.is_empty();
        let has_secret = request.device_secret.is_some();
        state.admin_calls.push(AdminTokenCall::Login(request));
        if let Some(result) = state.admin_login_results.pop_front() {
            return result;
        }
        if state.reject_device_secret && has_secret {
            return Err(SessionError::DeviceSecretRejected);
        }
        if password_empty {
            return Err(SessionError::AdminForbidden);
        }
        Ok(AdminLoginResponse {
            token: "admin-jwt-1".to_owned(),
            expires_at: 9_999_999_999,
            is_admin: true,
            moderated_rooms: Vec::new(),
        })
    }

    async fn admin_create_room(
        &self,
        jwt: &str,
        request: CreateRoomRequest,
    ) -> Result<AdminRoom, SessionError> {
        let mut state = lock(&self.state);
        state.admin_calls.push(AdminTokenCall::CreateRoom {
            jwt: jwt.to_owned(),
            request: request.clone(),
        });
        if let Some(result) = state.admin_room_results.pop_front() {
            return result;
        }
        Ok(AdminRoom {
            id: "new-room".to_owned(),
            title: request.title,
            position: 0,
            locked: request.password.is_some(),
            parent: request.parent,
        })
    }

    async fn admin_update_room(
        &self,
        jwt: &str,
        id: &str,
        request: UpdateRoomRequest,
    ) -> Result<AdminRoom, SessionError> {
        let mut state = lock(&self.state);
        state.admin_calls.push(AdminTokenCall::UpdateRoom {
            jwt: jwt.to_owned(),
            id: id.to_owned(),
            request: request.clone(),
        });
        if let Some(result) = state.admin_room_results.pop_front() {
            return result;
        }
        Ok(AdminRoom {
            id: id.to_owned(),
            title: request.title.unwrap_or_else(|| "Updated".to_owned()),
            position: request.position.unwrap_or(0),
            ..AdminRoom::default()
        })
    }

    async fn admin_delete_room(&self, jwt: &str, id: &str) -> Result<(), SessionError> {
        let mut state = lock(&self.state);
        state.admin_calls.push(AdminTokenCall::DeleteRoom {
            jwt: jwt.to_owned(),
            id: id.to_owned(),
        });
        state.admin_unit_results.pop_front().unwrap_or(Ok(()))
    }

    async fn admin_mute_participant(
        &self,
        jwt: &str,
        room: &str,
        identity: &str,
    ) -> Result<(), SessionError> {
        let mut state = lock(&self.state);
        state.admin_calls.push(AdminTokenCall::MuteParticipant {
            jwt: jwt.to_owned(),
            room: room.to_owned(),
            identity: identity.to_owned(),
        });
        state.admin_unit_results.pop_front().unwrap_or(Ok(()))
    }

    async fn admin_stop_share_participant(
        &self,
        jwt: &str,
        room: &str,
        identity: &str,
    ) -> Result<(), SessionError> {
        let mut state = lock(&self.state);
        state
            .admin_calls
            .push(AdminTokenCall::StopShareParticipant {
                jwt: jwt.to_owned(),
                room: room.to_owned(),
                identity: identity.to_owned(),
            });
        state.admin_unit_results.pop_front().unwrap_or(Ok(()))
    }

    async fn admin_kick_participant(
        &self,
        jwt: &str,
        room: &str,
        identity: &str,
    ) -> Result<(), SessionError> {
        let mut state = lock(&self.state);
        state.admin_calls.push(AdminTokenCall::KickParticipant {
            jwt: jwt.to_owned(),
            room: room.to_owned(),
            identity: identity.to_owned(),
        });
        state.admin_unit_results.pop_front().unwrap_or(Ok(()))
    }

    async fn admin_move_participant(
        &self,
        jwt: &str,
        room: &str,
        identity: &str,
        request: MoveParticipantRequest,
    ) -> Result<(), SessionError> {
        let mut state = lock(&self.state);
        state.admin_calls.push(AdminTokenCall::MoveParticipant {
            jwt: jwt.to_owned(),
            room: room.to_owned(),
            identity: identity.to_owned(),
            request,
        });
        state.admin_unit_results.pop_front().unwrap_or(Ok(()))
    }

    async fn admin_delete_chat(&self, jwt: &str, room: &str, id: &str) -> Result<(), SessionError> {
        let mut state = lock(&self.state);
        state.admin_calls.push(AdminTokenCall::DeleteChat {
            jwt: jwt.to_owned(),
            room: room.to_owned(),
            id: id.to_owned(),
        });
        state.admin_unit_results.pop_front().unwrap_or(Ok(()))
    }

    async fn admin_rotate_invite(
        &self,
        jwt: &str,
        request: UpdateInviteRequest,
    ) -> Result<(), SessionError> {
        let mut state = lock(&self.state);
        state.admin_calls.push(AdminTokenCall::RotateInvite {
            jwt: jwt.to_owned(),
            request,
        });
        state.admin_unit_results.pop_front().unwrap_or(Ok(()))
    }

    async fn admin_list_webhooks(&self, jwt: &str) -> Result<Vec<AdminWebhook>, SessionError> {
        let mut state = lock(&self.state);
        state.admin_calls.push(AdminTokenCall::ListWebhooks {
            jwt: jwt.to_owned(),
        });
        state
            .admin_webhook_list_results
            .pop_front()
            .unwrap_or(Ok(Vec::new()))
    }

    async fn admin_create_webhook(
        &self,
        jwt: &str,
        request: &CreateWebhookRequest,
    ) -> Result<CreatedWebhook, SessionError> {
        let mut state = lock(&self.state);
        state.admin_calls.push(AdminTokenCall::CreateWebhook {
            jwt: jwt.to_owned(),
            request: request.clone(),
        });
        if let Some(result) = state.admin_webhook_created_results.pop_front() {
            return result;
        }
        Ok(CreatedWebhook {
            webhook: AdminWebhook {
                id: "hook1".to_owned(),
                room: request.room.clone(),
                name: request.name.clone(),
                created_at_unix_ms: 1,
            },
            url: "http://fake.invalid/hooks/hook1/fake-token".to_owned(),
        })
    }

    async fn admin_delete_webhook(&self, jwt: &str, id: &str) -> Result<(), SessionError> {
        let mut state = lock(&self.state);
        state.admin_calls.push(AdminTokenCall::DeleteWebhook {
            jwt: jwt.to_owned(),
            id: id.to_owned(),
        });
        state.admin_unit_results.pop_front().unwrap_or(Ok(()))
    }

    async fn admin_list_users(&self, jwt: &str) -> Result<Vec<AdminUser>, SessionError> {
        let mut state = lock(&self.state);
        state.admin_calls.push(AdminTokenCall::ListUsers {
            jwt: jwt.to_owned(),
        });
        state
            .admin_users_results
            .pop_front()
            .unwrap_or(Ok(Vec::new()))
    }

    async fn admin_list_room_moderators(
        &self,
        jwt: &str,
        room: &str,
    ) -> Result<Vec<String>, SessionError> {
        let mut state = lock(&self.state);
        state.admin_calls.push(AdminTokenCall::ListRoomModerators {
            jwt: jwt.to_owned(),
            room: room.to_owned(),
        });
        state
            .admin_room_users_results
            .pop_front()
            .unwrap_or(Ok(Vec::new()))
    }

    async fn admin_add_room_moderator(
        &self,
        jwt: &str,
        room: &str,
        user_id: &str,
    ) -> Result<(), SessionError> {
        let mut state = lock(&self.state);
        state.admin_calls.push(AdminTokenCall::AddRoomModerator {
            jwt: jwt.to_owned(),
            room: room.to_owned(),
            user_id: user_id.to_owned(),
        });
        state.admin_unit_results.pop_front().unwrap_or(Ok(()))
    }

    async fn admin_remove_room_moderator(
        &self,
        jwt: &str,
        room: &str,
        user_id: &str,
    ) -> Result<(), SessionError> {
        let mut state = lock(&self.state);
        state.admin_calls.push(AdminTokenCall::RemoveRoomModerator {
            jwt: jwt.to_owned(),
            room: room.to_owned(),
            user_id: user_id.to_owned(),
        });
        state.admin_unit_results.pop_front().unwrap_or(Ok(()))
    }

    async fn admin_list_room_members(
        &self,
        jwt: &str,
        room: &str,
    ) -> Result<Vec<String>, SessionError> {
        let mut state = lock(&self.state);
        state.admin_calls.push(AdminTokenCall::ListRoomMembers {
            jwt: jwt.to_owned(),
            room: room.to_owned(),
        });
        state
            .admin_room_users_results
            .pop_front()
            .unwrap_or(Ok(Vec::new()))
    }

    async fn admin_add_room_member(
        &self,
        jwt: &str,
        room: &str,
        user_id: &str,
    ) -> Result<(), SessionError> {
        let mut state = lock(&self.state);
        state.admin_calls.push(AdminTokenCall::AddRoomMember {
            jwt: jwt.to_owned(),
            room: room.to_owned(),
            user_id: user_id.to_owned(),
        });
        state.admin_unit_results.pop_front().unwrap_or(Ok(()))
    }

    async fn admin_remove_room_member(
        &self,
        jwt: &str,
        room: &str,
        user_id: &str,
    ) -> Result<(), SessionError> {
        let mut state = lock(&self.state);
        state.admin_calls.push(AdminTokenCall::RemoveRoomMember {
            jwt: jwt.to_owned(),
            room: room.to_owned(),
            user_id: user_id.to_owned(),
        });
        state.admin_unit_results.pop_front().unwrap_or(Ok(()))
    }

    async fn admin_create_recovery_ticket(
        &self,
        jwt: &str,
        user_id: &str,
    ) -> Result<RecoveryTicketResponse, SessionError> {
        let mut state = lock(&self.state);
        state
            .admin_calls
            .push(AdminTokenCall::CreateRecoveryTicket {
                jwt: jwt.to_owned(),
                user_id: user_id.to_owned(),
            });
        if let Some(result) = state.admin_recovery_ticket_results.pop_front() {
            return result;
        }
        Ok(RecoveryTicketResponse {
            code: "TICK1-22222-33333-44444".to_owned(),
            expires_at_unix_ms: 9_999_999_999_000,
        })
    }

    async fn admin_unlink_user_devices(
        &self,
        jwt: &str,
        user_id: &str,
    ) -> Result<(), SessionError> {
        let mut state = lock(&self.state);
        state.admin_calls.push(AdminTokenCall::UnlinkUserDevices {
            jwt: jwt.to_owned(),
            user_id: user_id.to_owned(),
        });
        state.admin_unit_results.pop_front().unwrap_or(Ok(()))
    }

    async fn upload_avatar(
        &self,
        jwt: &str,
        bytes: Vec<u8>,
    ) -> Result<AvatarUploadResponse, SessionError> {
        let mut state = lock(&self.state);
        state
            .upload_avatar_calls
            .push((jwt.to_owned(), bytes.clone()));
        if let Some(result) = state.upload_avatar_results.pop_front() {
            return result;
        }
        let version = "0123456789abcdef".to_owned();
        if let Some(client_id) = state.requests.last().map(|r| r.client_id.clone()) {
            state.avatars.insert((client_id, version.clone()), bytes);
        }
        Ok(AvatarUploadResponse { version })
    }

    async fn delete_avatar(&self, jwt: &str) -> Result<(), SessionError> {
        let mut state = lock(&self.state);
        state.delete_avatar_calls.push(jwt.to_owned());
        state.delete_avatar_results.pop_front().unwrap_or(Ok(()))
    }

    async fn download_avatar(
        &self,
        jwt: &str,
        identity: &str,
        version: Option<&str>,
    ) -> Result<Option<Vec<u8>>, SessionError> {
        let mut state = lock(&self.state);
        state.download_avatar_calls.push((
            jwt.to_owned(),
            identity.to_owned(),
            version.map(str::to_owned),
        ));
        let key = version.map(|v| (identity.to_owned(), v.to_owned()));
        let found = match key {
            Some(pair) => state.avatars.get(&pair).cloned(),
            None => state
                .avatars
                .iter()
                .find(|((id, _), _)| id == identity)
                .map(|(_, data)| data.clone()),
        };
        Ok(found)
    }
}
