//! Token server HTTP client: rooms, chat, administration and avatars.

use std::collections::BTreeMap;
use std::time::Duration;

use async_trait::async_trait;
use reqwest::{StatusCode, header};
use zenha_protocol::{
    AccountResponse, AdminLoginRequest, AdminLoginResponse, AdminRoom, AdminUser,
    AdminUsersResponse, AdminWebhook, AvatarUploadResponse, ChatHistoryResponse, ChatMessage,
    CreateRoomRequest, CreateWebhookRequest, CreatedWebhook, INVALID_DEVICE_SECRET_ERROR,
    MoveParticipantRequest, RecoverAccountRequest, RecoveryCodeResponse, RecoveryTicketResponse,
    RegisterAccountRequest, RoomSummary, RoomUsersResponse, RoomsResponse,
    RotateRecoveryCodeRequest, SaveChatRequest, TokenRequest, TokenResponse, UnlockRoomRequest,
    UnlockRoomResponse, UpdateInviteRequest, UpdateRoomRequest, WebhooksResponse,
    validate_room_name,
};

use crate::api::SessionError;
use errors::{
    avatar_status_error, read_error_message, recover_account_error, register_account_error,
    rotate_recovery_code_error, send_admin_request, send_avatar_request, send_chat_request,
    status_error, token_status_error, transport_error, unlock_status_error,
};

mod errors;
mod requests;
#[cfg(test)]
mod tests;
mod unavailable;

pub(crate) use unavailable::UnavailableTokenClient;

const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const INVITE_HEADER: &str = "x-invite-code";
const MAX_AVATAR_DOWNLOAD_BYTES: usize = 512 * 1024;

#[async_trait]
pub trait TokenClient: Send + Sync + 'static {
    async fn register_account(
        &self,
        request: RegisterAccountRequest,
    ) -> Result<AccountResponse, SessionError>;
    async fn recover_account(
        &self,
        request: RecoverAccountRequest,
    ) -> Result<AccountResponse, SessionError>;
    async fn manage_devices(
        &self,
        _request: zenha_protocol::DevicesRequest,
    ) -> Result<zenha_protocol::DevicesResponse, SessionError> {
        Err(SessionError::AccountUnsupported)
    }
    async fn create_device_link(
        &self,
        _request: zenha_protocol::DeviceLinkRequest,
    ) -> Result<zenha_protocol::RecoveryTicketResponse, SessionError> {
        Err(SessionError::AccountUnsupported)
    }
    async fn create_room_invite(
        &self,
        _request: zenha_protocol::RoomInviteRequest,
    ) -> Result<zenha_protocol::RoomInviteResponse, SessionError> {
        Err(SessionError::RoomInviteUnsupported)
    }
    async fn accept_room_invite(
        &self,
        _request: zenha_protocol::AcceptRoomInviteRequest,
    ) -> Result<zenha_protocol::AcceptRoomInviteResponse, SessionError> {
        Err(SessionError::RoomInviteUnsupported)
    }
    async fn rotate_recovery_code(
        &self,
        request: RotateRecoveryCodeRequest,
    ) -> Result<RecoveryCodeResponse, SessionError>;
    async fn fetch_token(&self, request: TokenRequest) -> Result<TokenResponse, SessionError>;
    async fn fetch_rooms(
        &self,
        invite_code: &str,
        room_keys: &BTreeMap<String, String>,
        admin_jwt: Option<&str>,
        device_secret: Option<&str>,
    ) -> Result<Vec<RoomSummary>, SessionError>;
    async fn unlock_room(
        &self,
        room: &str,
        request: UnlockRoomRequest,
    ) -> Result<UnlockRoomResponse, SessionError>;
    async fn save_chat(
        &self,
        jwt: &str,
        room: &str,
        request: SaveChatRequest,
    ) -> Result<ChatMessage, SessionError>;
    async fn fetch_chat_history(
        &self,
        jwt: &str,
        room: &str,
        before: Option<&str>,
    ) -> Result<ChatHistoryResponse, SessionError>;
    async fn delete_chat(&self, jwt: &str, room: &str, id: &str) -> Result<(), SessionError>;
    async fn admin_login(
        &self,
        request: AdminLoginRequest,
    ) -> Result<AdminLoginResponse, SessionError>;
    async fn admin_create_room(
        &self,
        jwt: &str,
        request: CreateRoomRequest,
    ) -> Result<AdminRoom, SessionError>;
    async fn admin_update_room(
        &self,
        jwt: &str,
        id: &str,
        request: UpdateRoomRequest,
    ) -> Result<AdminRoom, SessionError>;
    async fn admin_delete_room(&self, jwt: &str, id: &str) -> Result<(), SessionError>;
    async fn admin_mute_participant(
        &self,
        jwt: &str,
        room: &str,
        identity: &str,
    ) -> Result<(), SessionError>;
    async fn admin_stop_share_participant(
        &self,
        jwt: &str,
        room: &str,
        identity: &str,
    ) -> Result<(), SessionError>;
    async fn admin_kick_participant(
        &self,
        jwt: &str,
        room: &str,
        identity: &str,
    ) -> Result<(), SessionError>;
    async fn admin_move_participant(
        &self,
        jwt: &str,
        room: &str,
        identity: &str,
        request: MoveParticipantRequest,
    ) -> Result<(), SessionError>;
    async fn admin_delete_chat(&self, jwt: &str, room: &str, id: &str) -> Result<(), SessionError>;
    async fn admin_rotate_invite(
        &self,
        jwt: &str,
        request: UpdateInviteRequest,
    ) -> Result<(), SessionError>;
    async fn admin_list_webhooks(&self, jwt: &str) -> Result<Vec<AdminWebhook>, SessionError>;
    async fn admin_create_webhook(
        &self,
        jwt: &str,
        request: &CreateWebhookRequest,
    ) -> Result<CreatedWebhook, SessionError>;
    async fn admin_delete_webhook(&self, jwt: &str, id: &str) -> Result<(), SessionError>;
    async fn admin_list_users(&self, jwt: &str) -> Result<Vec<AdminUser>, SessionError>;
    async fn admin_list_room_moderators(
        &self,
        jwt: &str,
        room: &str,
    ) -> Result<Vec<String>, SessionError>;
    async fn admin_add_room_moderator(
        &self,
        jwt: &str,
        room: &str,
        user_id: &str,
    ) -> Result<(), SessionError>;
    async fn admin_remove_room_moderator(
        &self,
        jwt: &str,
        room: &str,
        user_id: &str,
    ) -> Result<(), SessionError>;
    async fn admin_list_room_members(
        &self,
        jwt: &str,
        room: &str,
    ) -> Result<Vec<String>, SessionError>;
    async fn admin_add_room_member(
        &self,
        jwt: &str,
        room: &str,
        user_id: &str,
    ) -> Result<(), SessionError>;
    async fn admin_remove_room_member(
        &self,
        jwt: &str,
        room: &str,
        user_id: &str,
    ) -> Result<(), SessionError>;
    async fn admin_create_recovery_ticket(
        &self,
        jwt: &str,
        user_id: &str,
    ) -> Result<RecoveryTicketResponse, SessionError>;
    async fn admin_unlink_user_devices(&self, jwt: &str, user_id: &str)
    -> Result<(), SessionError>;
    async fn upload_avatar(
        &self,
        jwt: &str,
        bytes: Vec<u8>,
    ) -> Result<AvatarUploadResponse, SessionError>;
    async fn delete_avatar(&self, jwt: &str) -> Result<(), SessionError>;
    async fn download_avatar(
        &self,
        jwt: &str,
        identity: &str,
        version: Option<&str>,
    ) -> Result<Option<Vec<u8>>, SessionError>;
}

#[derive(Debug, Clone)]
pub struct HttpTokenClient {
    http: reqwest::Client,
    base_url: String,
}

impl HttpTokenClient {
    pub fn new(token_server_url: &str) -> Result<Self, SessionError> {
        if !crate::secure_server_url(token_server_url) {
            return Err(SessionError::InvalidInput(
                "Use HTTPS para servidores remotos.".into(),
            ));
        }
        super::install_crypto_provider();
        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(REQUEST_TIMEOUT)
            .build()
            .map_err(|err| SessionError::Internal(err.to_string()))?;
        Ok(Self {
            http,
            base_url: token_server_url.trim_end_matches('/').to_owned(),
        })
    }
}

#[async_trait]
impl TokenClient for HttpTokenClient {
    async fn register_account(
        &self,
        request: RegisterAccountRequest,
    ) -> Result<AccountResponse, SessionError> {
        errors::send_account_request(
            self.http.post(self.url("/account/register")).json(&request),
            register_account_error,
        )
        .await
    }

    async fn recover_account(
        &self,
        request: RecoverAccountRequest,
    ) -> Result<AccountResponse, SessionError> {
        errors::send_account_request(
            self.http.post(self.url("/account/recover")).json(&request),
            recover_account_error,
        )
        .await
    }

    async fn manage_devices(
        &self,
        request: zenha_protocol::DevicesRequest,
    ) -> Result<zenha_protocol::DevicesResponse, SessionError> {
        errors::send_account_request(
            self.http.post(self.url("/account/devices")).json(&request),
            rotate_recovery_code_error,
        )
        .await
    }

    async fn create_device_link(
        &self,
        request: zenha_protocol::DeviceLinkRequest,
    ) -> Result<zenha_protocol::RecoveryTicketResponse, SessionError> {
        errors::send_account_request(
            self.http
                .post(self.url("/account/device-link"))
                .json(&request),
            rotate_recovery_code_error,
        )
        .await
    }

    async fn create_room_invite(
        &self,
        request: zenha_protocol::RoomInviteRequest,
    ) -> Result<zenha_protocol::RoomInviteResponse, SessionError> {
        errors::send_account_request(
            self.http.post(self.url("/room-invites")).json(&request),
            errors::room_invite_error,
        )
        .await
    }

    async fn accept_room_invite(
        &self,
        request: zenha_protocol::AcceptRoomInviteRequest,
    ) -> Result<zenha_protocol::AcceptRoomInviteResponse, SessionError> {
        errors::send_account_request(
            self.http
                .post(self.url("/room-invites/accept"))
                .json(&request),
            errors::room_invite_error,
        )
        .await
    }

    async fn rotate_recovery_code(
        &self,
        request: RotateRecoveryCodeRequest,
    ) -> Result<RecoveryCodeResponse, SessionError> {
        errors::send_account_request(
            self.http
                .post(self.url("/account/recovery-code"))
                .json(&request),
            rotate_recovery_code_error,
        )
        .await
    }

    async fn fetch_token(&self, request: TokenRequest) -> Result<TokenResponse, SessionError> {
        let response = self
            .token_http_request(&request)
            .send()
            .await
            .map_err(|err| transport_error(&err))?;
        let status = response.status();
        if !status.is_success() {
            let body_error = read_error_message(response).await;
            return Err(token_status_error(
                status,
                body_error.as_deref(),
                &request.room,
            ));
        }
        let token = response
            .json::<TokenResponse>()
            .await
            .map_err(|err| transport_error(&err))?;
        if self.base_url.to_ascii_lowercase().starts_with("https://")
            && !token.livekit_url.starts_with("wss://")
        {
            return Err(SessionError::InvalidInput(
                "O servidor de voz precisa usar WSS.".into(),
            ));
        }
        Ok(token)
    }

    async fn fetch_rooms(
        &self,
        invite_code: &str,
        room_keys: &BTreeMap<String, String>,
        admin_jwt: Option<&str>,
        device_secret: Option<&str>,
    ) -> Result<Vec<RoomSummary>, SessionError> {
        let response = self
            .rooms_http_request(invite_code, room_keys, admin_jwt, device_secret)
            .send()
            .await
            .map_err(|err| transport_error(&err))?;
        let status = response.status();
        if status == StatusCode::UNAUTHORIZED {
            let body_error = read_error_message(response).await;
            return Err(
                if body_error.as_deref() == Some(INVALID_DEVICE_SECRET_ERROR) {
                    SessionError::DeviceSecretRejected
                } else {
                    SessionError::InviteRejected
                },
            );
        }
        if !status.is_success() {
            return Err(status_error(status));
        }
        let body = response
            .json::<RoomsResponse>()
            .await
            .map_err(|err| transport_error(&err))?;
        Ok(body.rooms)
    }

    async fn unlock_room(
        &self,
        room: &str,
        request: UnlockRoomRequest,
    ) -> Result<UnlockRoomResponse, SessionError> {
        validate_room_name(room).map_err(|err| SessionError::InvalidInput(err.to_string()))?;
        let response = self
            .http
            .post(self.url(&format!("/rooms/{room}/unlock")))
            .json(&request)
            .send()
            .await
            .map_err(|err| transport_error(&err))?;
        let status = response.status();
        if !status.is_success() {
            let body_error = read_error_message(response).await;
            return Err(unlock_status_error(status, body_error.as_deref()));
        }
        response
            .json::<UnlockRoomResponse>()
            .await
            .map_err(|err| transport_error(&err))
    }

    async fn save_chat(
        &self,
        jwt: &str,
        room: &str,
        request: SaveChatRequest,
    ) -> Result<ChatMessage, SessionError> {
        let url = self.chat_url(room)?;
        let response =
            send_chat_request(self.http.post(url).bearer_auth(jwt).json(&request)).await?;
        response
            .json::<ChatMessage>()
            .await
            .map_err(|err| transport_error(&err))
    }

    async fn fetch_chat_history(
        &self,
        jwt: &str,
        room: &str,
        before: Option<&str>,
    ) -> Result<ChatHistoryResponse, SessionError> {
        let url = self.chat_history_url(room, before)?;
        let response = send_chat_request(
            self.http
                .get(url)
                .bearer_auth(jwt)
                .header(header::ACCEPT, "application/json"),
        )
        .await?;
        response
            .json::<ChatHistoryResponse>()
            .await
            .map_err(|err| transport_error(&err))
    }

    async fn delete_chat(&self, jwt: &str, room: &str, id: &str) -> Result<(), SessionError> {
        let url = self.chat_delete_url(room, id)?;
        let _ = send_chat_request(self.http.delete(url).bearer_auth(jwt)).await?;
        Ok(())
    }

    async fn admin_login(
        &self,
        request: AdminLoginRequest,
    ) -> Result<AdminLoginResponse, SessionError> {
        let response = send_admin_request(
            self.http.post(self.url("/admin/login")).json(&request),
            true,
            false,
        )
        .await?;
        response
            .json::<AdminLoginResponse>()
            .await
            .map_err(|err| transport_error(&err))
    }

    async fn admin_create_room(
        &self,
        jwt: &str,
        request: CreateRoomRequest,
    ) -> Result<AdminRoom, SessionError> {
        let response = send_admin_request(
            self.http
                .post(self.url("/admin/rooms"))
                .bearer_auth(jwt)
                .json(&request),
            false,
            false,
        )
        .await?;
        response
            .json::<AdminRoom>()
            .await
            .map_err(|err| transport_error(&err))
    }

    async fn admin_update_room(
        &self,
        jwt: &str,
        id: &str,
        request: UpdateRoomRequest,
    ) -> Result<AdminRoom, SessionError> {
        let url = self.admin_room_url(id)?;
        let response = send_admin_request(
            self.http.patch(url).bearer_auth(jwt).json(&request),
            false,
            true,
        )
        .await?;
        response
            .json::<AdminRoom>()
            .await
            .map_err(|err| transport_error(&err))
    }

    async fn admin_delete_room(&self, jwt: &str, id: &str) -> Result<(), SessionError> {
        let url = self.admin_room_url(id)?;
        let _ = send_admin_request(self.http.delete(url).bearer_auth(jwt), false, true).await?;
        Ok(())
    }

    async fn admin_mute_participant(
        &self,
        jwt: &str,
        room: &str,
        identity: &str,
    ) -> Result<(), SessionError> {
        let url = self.admin_participant_url(room, identity, "mute")?;
        let _ = send_admin_request(self.http.post(url).bearer_auth(jwt), false, true).await?;
        Ok(())
    }

    async fn admin_stop_share_participant(
        &self,
        jwt: &str,
        room: &str,
        identity: &str,
    ) -> Result<(), SessionError> {
        let url = self.admin_participant_url(room, identity, "stop-share")?;
        let _ = send_admin_request(self.http.post(url).bearer_auth(jwt), false, true).await?;
        Ok(())
    }

    async fn admin_kick_participant(
        &self,
        jwt: &str,
        room: &str,
        identity: &str,
    ) -> Result<(), SessionError> {
        let url = self.admin_participant_url(room, identity, "kick")?;
        let _ = send_admin_request(self.http.post(url).bearer_auth(jwt), false, true).await?;
        Ok(())
    }

    async fn admin_move_participant(
        &self,
        jwt: &str,
        room: &str,
        identity: &str,
        request: MoveParticipantRequest,
    ) -> Result<(), SessionError> {
        let url = self.admin_participant_url(room, identity, "move")?;
        let _ = send_admin_request(
            self.http.post(url).bearer_auth(jwt).json(&request),
            false,
            true,
        )
        .await?;
        Ok(())
    }

    async fn admin_delete_chat(&self, jwt: &str, room: &str, id: &str) -> Result<(), SessionError> {
        let url = self.admin_chat_delete_url(room, id)?;
        let _ = send_admin_request(self.http.delete(url).bearer_auth(jwt), false, true).await?;
        Ok(())
    }

    async fn admin_rotate_invite(
        &self,
        jwt: &str,
        request: UpdateInviteRequest,
    ) -> Result<(), SessionError> {
        let _ = send_admin_request(
            self.http
                .post(self.url("/admin/invite"))
                .bearer_auth(jwt)
                .json(&request),
            false,
            false,
        )
        .await?;
        Ok(())
    }

    async fn admin_list_webhooks(&self, jwt: &str) -> Result<Vec<AdminWebhook>, SessionError> {
        let response = send_admin_request(
            self.http.get(self.url("/admin/webhooks")).bearer_auth(jwt),
            false,
            false,
        )
        .await?;
        let body = response
            .json::<WebhooksResponse>()
            .await
            .map_err(|err| transport_error(&err))?;
        Ok(body.webhooks)
    }

    async fn admin_create_webhook(
        &self,
        jwt: &str,
        request: &CreateWebhookRequest,
    ) -> Result<CreatedWebhook, SessionError> {
        let response = send_admin_request(
            self.http
                .post(self.url("/admin/webhooks"))
                .bearer_auth(jwt)
                .json(request),
            false,
            false,
        )
        .await?;
        let mut created = response
            .json::<CreatedWebhook>()
            .await
            .map_err(|err| transport_error(&err))?;
        created.url = self.url(&created.url);
        Ok(created)
    }

    async fn admin_delete_webhook(&self, jwt: &str, id: &str) -> Result<(), SessionError> {
        let url = self.admin_webhook_url(id)?;
        let _ = send_admin_request(self.http.delete(url).bearer_auth(jwt), false, true).await?;
        Ok(())
    }

    async fn admin_list_users(&self, jwt: &str) -> Result<Vec<AdminUser>, SessionError> {
        let response = send_admin_request(
            self.http.get(self.url("/admin/users")).bearer_auth(jwt),
            false,
            false,
        )
        .await?;
        let body = response
            .json::<AdminUsersResponse>()
            .await
            .map_err(|err| transport_error(&err))?;
        Ok(body.users)
    }

    async fn admin_list_room_moderators(
        &self,
        jwt: &str,
        room: &str,
    ) -> Result<Vec<String>, SessionError> {
        let url = self.admin_room_users_url(room, "moderators")?;
        let response = send_admin_request(self.http.get(url).bearer_auth(jwt), false, true).await?;
        let body = response
            .json::<RoomUsersResponse>()
            .await
            .map_err(|err| transport_error(&err))?;
        Ok(body.user_ids)
    }

    async fn admin_add_room_moderator(
        &self,
        jwt: &str,
        room: &str,
        user_id: &str,
    ) -> Result<(), SessionError> {
        let url = self.admin_room_user_url(room, "moderators", user_id)?;
        let _ = send_admin_request(self.http.put(url).bearer_auth(jwt), false, true).await?;
        Ok(())
    }

    async fn admin_remove_room_moderator(
        &self,
        jwt: &str,
        room: &str,
        user_id: &str,
    ) -> Result<(), SessionError> {
        let url = self.admin_room_user_url(room, "moderators", user_id)?;
        let _ = send_admin_request(self.http.delete(url).bearer_auth(jwt), false, true).await?;
        Ok(())
    }

    async fn admin_list_room_members(
        &self,
        jwt: &str,
        room: &str,
    ) -> Result<Vec<String>, SessionError> {
        let url = self.admin_room_users_url(room, "members")?;
        let response = send_admin_request(self.http.get(url).bearer_auth(jwt), false, true).await?;
        let body = response
            .json::<RoomUsersResponse>()
            .await
            .map_err(|err| transport_error(&err))?;
        Ok(body.user_ids)
    }

    async fn admin_add_room_member(
        &self,
        jwt: &str,
        room: &str,
        user_id: &str,
    ) -> Result<(), SessionError> {
        let url = self.admin_room_user_url(room, "members", user_id)?;
        let _ = send_admin_request(self.http.put(url).bearer_auth(jwt), false, true).await?;
        Ok(())
    }

    async fn admin_remove_room_member(
        &self,
        jwt: &str,
        room: &str,
        user_id: &str,
    ) -> Result<(), SessionError> {
        let url = self.admin_room_user_url(room, "members", user_id)?;
        let _ = send_admin_request(self.http.delete(url).bearer_auth(jwt), false, true).await?;
        Ok(())
    }

    async fn admin_create_recovery_ticket(
        &self,
        jwt: &str,
        user_id: &str,
    ) -> Result<RecoveryTicketResponse, SessionError> {
        let url = self.admin_user_url(user_id, "recovery-ticket")?;
        let response =
            send_admin_request(self.http.post(url).bearer_auth(jwt), false, true).await?;
        response
            .json::<RecoveryTicketResponse>()
            .await
            .map_err(|err| transport_error(&err))
    }

    async fn admin_unlink_user_devices(
        &self,
        jwt: &str,
        user_id: &str,
    ) -> Result<(), SessionError> {
        let url = self.admin_user_url(user_id, "devices")?;
        let _ = send_admin_request(self.http.delete(url).bearer_auth(jwt), false, true).await?;
        Ok(())
    }

    async fn upload_avatar(
        &self,
        jwt: &str,
        bytes: Vec<u8>,
    ) -> Result<AvatarUploadResponse, SessionError> {
        let response = send_avatar_request(
            self.http
                .put(self.url("/avatar"))
                .bearer_auth(jwt)
                .header(header::CONTENT_TYPE, "application/octet-stream")
                .body(bytes),
        )
        .await?;
        response
            .json::<AvatarUploadResponse>()
            .await
            .map_err(|err| transport_error(&err))
    }

    async fn delete_avatar(&self, jwt: &str) -> Result<(), SessionError> {
        let _ = send_avatar_request(self.http.delete(self.url("/avatar")).bearer_auth(jwt)).await?;
        Ok(())
    }

    async fn download_avatar(
        &self,
        jwt: &str,
        identity: &str,
        version: Option<&str>,
    ) -> Result<Option<Vec<u8>>, SessionError> {
        let url = self.avatar_get_url(identity, version)?;
        let response = self
            .http
            .get(url)
            .bearer_auth(jwt)
            .header(header::ACCEPT, "image/png")
            .send()
            .await
            .map_err(|err| transport_error(&err))?;
        let status = response.status();
        if status == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !status.is_success() {
            let body_error = read_error_message(response).await;
            return Err(avatar_status_error(status, body_error.as_deref()));
        }
        if response
            .content_length()
            .is_some_and(|len| len > MAX_AVATAR_DOWNLOAD_BYTES as u64)
        {
            return Err(SessionError::Avatar("avatar response too large".to_owned()));
        }
        let bytes = response
            .bytes()
            .await
            .map_err(|err| transport_error(&err))?;
        if bytes.len() > MAX_AVATAR_DOWNLOAD_BYTES {
            return Err(SessionError::Avatar("avatar response too large".to_owned()));
        }
        Ok(Some(bytes.to_vec()))
    }
}
