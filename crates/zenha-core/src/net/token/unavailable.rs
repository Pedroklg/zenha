//! Token client used before sign-in: every call fails with "not signed in".

use std::collections::BTreeMap;

use async_trait::async_trait;
use zenha_protocol::{
    AccountResponse, AdminLoginRequest, AdminLoginResponse, AdminRoom, AdminUser, AdminWebhook,
    AvatarUploadResponse, ChatHistoryResponse, ChatMessage, CreateRoomRequest,
    CreateWebhookRequest, CreatedWebhook, MoveParticipantRequest, RecoverAccountRequest,
    RecoveryCodeResponse, RecoveryTicketResponse, RegisterAccountRequest, RoomSummary,
    RotateRecoveryCodeRequest, SaveChatRequest, TokenRequest, TokenResponse, UnlockRoomRequest,
    UnlockRoomResponse, UpdateInviteRequest, UpdateRoomRequest,
};

use super::TokenClient;
use crate::api::SessionError;

#[derive(Debug, Clone, Copy)]
pub(crate) struct UnavailableTokenClient;

#[async_trait]
impl TokenClient for UnavailableTokenClient {
    async fn register_account(
        &self,
        _request: RegisterAccountRequest,
    ) -> Result<AccountResponse, SessionError> {
        Err(SessionError::TokenServer("not signed in".to_owned()))
    }

    async fn recover_account(
        &self,
        _request: RecoverAccountRequest,
    ) -> Result<AccountResponse, SessionError> {
        Err(SessionError::TokenServer("not signed in".to_owned()))
    }

    async fn rotate_recovery_code(
        &self,
        _request: RotateRecoveryCodeRequest,
    ) -> Result<RecoveryCodeResponse, SessionError> {
        Err(SessionError::TokenServer("not signed in".to_owned()))
    }

    async fn fetch_token(&self, _request: TokenRequest) -> Result<TokenResponse, SessionError> {
        Err(SessionError::TokenServer("not signed in".to_owned()))
    }

    async fn fetch_rooms(
        &self,
        _invite_code: &str,
        _room_keys: &BTreeMap<String, String>,
        _admin_jwt: Option<&str>,
        _device_secret: Option<&str>,
    ) -> Result<Vec<RoomSummary>, SessionError> {
        Err(SessionError::TokenServer("not signed in".to_owned()))
    }

    async fn unlock_room(
        &self,
        _room: &str,
        _request: UnlockRoomRequest,
    ) -> Result<UnlockRoomResponse, SessionError> {
        Err(SessionError::TokenServer("not signed in".to_owned()))
    }

    async fn save_chat(
        &self,
        _jwt: &str,
        _room: &str,
        _request: SaveChatRequest,
    ) -> Result<ChatMessage, SessionError> {
        Err(SessionError::TokenServer("not signed in".to_owned()))
    }

    async fn fetch_chat_history(
        &self,
        _jwt: &str,
        _room: &str,
        _before: Option<&str>,
    ) -> Result<ChatHistoryResponse, SessionError> {
        Err(SessionError::TokenServer("not signed in".to_owned()))
    }

    async fn delete_chat(&self, _jwt: &str, _room: &str, _id: &str) -> Result<(), SessionError> {
        Err(SessionError::TokenServer("not signed in".to_owned()))
    }

    async fn admin_login(
        &self,
        _request: AdminLoginRequest,
    ) -> Result<AdminLoginResponse, SessionError> {
        Err(SessionError::TokenServer("not signed in".to_owned()))
    }

    async fn admin_create_room(
        &self,
        _jwt: &str,
        _request: CreateRoomRequest,
    ) -> Result<AdminRoom, SessionError> {
        Err(SessionError::TokenServer("not signed in".to_owned()))
    }

    async fn admin_update_room(
        &self,
        _jwt: &str,
        _id: &str,
        _request: UpdateRoomRequest,
    ) -> Result<AdminRoom, SessionError> {
        Err(SessionError::TokenServer("not signed in".to_owned()))
    }

    async fn admin_delete_room(&self, _jwt: &str, _id: &str) -> Result<(), SessionError> {
        Err(SessionError::TokenServer("not signed in".to_owned()))
    }

    async fn admin_mute_participant(
        &self,
        _jwt: &str,
        _room: &str,
        _identity: &str,
    ) -> Result<(), SessionError> {
        Err(SessionError::TokenServer("not signed in".to_owned()))
    }

    async fn admin_stop_share_participant(
        &self,
        _jwt: &str,
        _room: &str,
        _identity: &str,
    ) -> Result<(), SessionError> {
        Err(SessionError::TokenServer("not signed in".to_owned()))
    }

    async fn admin_kick_participant(
        &self,
        _jwt: &str,
        _room: &str,
        _identity: &str,
    ) -> Result<(), SessionError> {
        Err(SessionError::TokenServer("not signed in".to_owned()))
    }

    async fn admin_move_participant(
        &self,
        _jwt: &str,
        _room: &str,
        _identity: &str,
        _request: MoveParticipantRequest,
    ) -> Result<(), SessionError> {
        Err(SessionError::TokenServer("not signed in".to_owned()))
    }

    async fn admin_delete_chat(
        &self,
        _jwt: &str,
        _room: &str,
        _id: &str,
    ) -> Result<(), SessionError> {
        Err(SessionError::TokenServer("not signed in".to_owned()))
    }

    async fn admin_rotate_invite(
        &self,
        _jwt: &str,
        _request: UpdateInviteRequest,
    ) -> Result<(), SessionError> {
        Err(SessionError::TokenServer("not signed in".to_owned()))
    }

    async fn admin_list_webhooks(&self, _jwt: &str) -> Result<Vec<AdminWebhook>, SessionError> {
        Err(SessionError::TokenServer("not signed in".to_owned()))
    }

    async fn admin_create_webhook(
        &self,
        _jwt: &str,
        _request: &CreateWebhookRequest,
    ) -> Result<CreatedWebhook, SessionError> {
        Err(SessionError::TokenServer("not signed in".to_owned()))
    }

    async fn admin_delete_webhook(&self, _jwt: &str, _id: &str) -> Result<(), SessionError> {
        Err(SessionError::TokenServer("not signed in".to_owned()))
    }

    async fn admin_list_users(&self, _jwt: &str) -> Result<Vec<AdminUser>, SessionError> {
        Err(SessionError::TokenServer("not signed in".to_owned()))
    }

    async fn admin_list_room_moderators(
        &self,
        _jwt: &str,
        _room: &str,
    ) -> Result<Vec<String>, SessionError> {
        Err(SessionError::TokenServer("not signed in".to_owned()))
    }

    async fn admin_add_room_moderator(
        &self,
        _jwt: &str,
        _room: &str,
        _user_id: &str,
    ) -> Result<(), SessionError> {
        Err(SessionError::TokenServer("not signed in".to_owned()))
    }

    async fn admin_remove_room_moderator(
        &self,
        _jwt: &str,
        _room: &str,
        _user_id: &str,
    ) -> Result<(), SessionError> {
        Err(SessionError::TokenServer("not signed in".to_owned()))
    }

    async fn admin_list_room_members(
        &self,
        _jwt: &str,
        _room: &str,
    ) -> Result<Vec<String>, SessionError> {
        Err(SessionError::TokenServer("not signed in".to_owned()))
    }

    async fn admin_add_room_member(
        &self,
        _jwt: &str,
        _room: &str,
        _user_id: &str,
    ) -> Result<(), SessionError> {
        Err(SessionError::TokenServer("not signed in".to_owned()))
    }

    async fn admin_remove_room_member(
        &self,
        _jwt: &str,
        _room: &str,
        _user_id: &str,
    ) -> Result<(), SessionError> {
        Err(SessionError::TokenServer("not signed in".to_owned()))
    }

    async fn admin_create_recovery_ticket(
        &self,
        _jwt: &str,
        _user_id: &str,
    ) -> Result<RecoveryTicketResponse, SessionError> {
        Err(SessionError::TokenServer("not signed in".to_owned()))
    }

    async fn admin_unlink_user_devices(
        &self,
        _jwt: &str,
        _user_id: &str,
    ) -> Result<(), SessionError> {
        Err(SessionError::TokenServer("not signed in".to_owned()))
    }

    async fn upload_avatar(
        &self,
        _jwt: &str,
        _bytes: Vec<u8>,
    ) -> Result<AvatarUploadResponse, SessionError> {
        Err(SessionError::TokenServer("not signed in".to_owned()))
    }

    async fn delete_avatar(&self, _jwt: &str) -> Result<(), SessionError> {
        Err(SessionError::TokenServer("not signed in".to_owned()))
    }

    async fn download_avatar(
        &self,
        _jwt: &str,
        _identity: &str,
        _version: Option<&str>,
    ) -> Result<Option<Vec<u8>>, SessionError> {
        Err(SessionError::TokenServer("not signed in".to_owned()))
    }
}
