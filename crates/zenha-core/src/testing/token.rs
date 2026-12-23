//! `FakeTokenClient`: fake token client with programmable responses and recorded calls.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::{Arc, Mutex};

use zenha_protocol::{
    AccountResponse, AdminLoginRequest, AdminLoginResponse, AdminRoom, AdminUser, AdminWebhook,
    AvatarUploadResponse, ChatHistoryResponse, ChatMessage, CreateRoomRequest,
    CreateWebhookRequest, CreatedWebhook, MoveParticipantRequest, RecoverAccountRequest,
    RecoveryCodeResponse, RecoveryTicketResponse, RegisterAccountRequest, RoomSummary,
    RotateRecoveryCodeRequest, SaveChatRequest, TokenRequest, UnlockRoomRequest,
    UpdateInviteRequest, UpdateRoomRequest,
};

use crate::api::SessionError;

use super::lock;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdminTokenCall {
    Login(AdminLoginRequest),
    CreateRoom {
        jwt: String,
        request: CreateRoomRequest,
    },
    UpdateRoom {
        jwt: String,
        id: String,
        request: UpdateRoomRequest,
    },
    DeleteRoom {
        jwt: String,
        id: String,
    },
    MuteParticipant {
        jwt: String,
        room: String,
        identity: String,
    },
    StopShareParticipant {
        jwt: String,
        room: String,
        identity: String,
    },
    KickParticipant {
        jwt: String,
        room: String,
        identity: String,
    },
    MoveParticipant {
        jwt: String,
        room: String,
        identity: String,
        request: MoveParticipantRequest,
    },
    DeleteChat {
        jwt: String,
        room: String,
        id: String,
    },
    RotateInvite {
        jwt: String,
        request: UpdateInviteRequest,
    },
    ListWebhooks {
        jwt: String,
    },
    CreateWebhook {
        jwt: String,
        request: CreateWebhookRequest,
    },
    DeleteWebhook {
        jwt: String,
        id: String,
    },
    ListUsers {
        jwt: String,
    },
    ListRoomModerators {
        jwt: String,
        room: String,
    },
    AddRoomModerator {
        jwt: String,
        room: String,
        user_id: String,
    },
    RemoveRoomModerator {
        jwt: String,
        room: String,
        user_id: String,
    },
    ListRoomMembers {
        jwt: String,
        room: String,
    },
    AddRoomMember {
        jwt: String,
        room: String,
        user_id: String,
    },
    RemoveRoomMember {
        jwt: String,
        room: String,
        user_id: String,
    },
    CreateRecoveryTicket {
        jwt: String,
        user_id: String,
    },
    UnlinkUserDevices {
        jwt: String,
        user_id: String,
    },
}

#[derive(Debug)]
pub(super) struct TokenState {
    pub(super) requests: Vec<TokenRequest>,
    pub(super) reject_invite: bool,
    pub(super) reject_device_secret: bool,
    pub(super) require_account: bool,
    pub(super) accounts_enabled: bool,
    pub(super) remaining_failures: u32,
    pub(super) register_calls: Vec<RegisterAccountRequest>,
    pub(super) recover_calls: Vec<RecoverAccountRequest>,
    pub(super) rotate_recovery_calls: Vec<RotateRecoveryCodeRequest>,
    pub(super) register_results: VecDeque<Result<AccountResponse, SessionError>>,
    pub(super) recover_results: VecDeque<Result<AccountResponse, SessionError>>,
    pub(super) rotate_recovery_results: VecDeque<Result<RecoveryCodeResponse, SessionError>>,
    pub(super) rooms: Vec<RoomSummary>,
    pub(super) rooms_calls: usize,
    pub(super) rooms_keys: Vec<BTreeMap<String, String>>,
    pub(super) rooms_admin_tokens: Vec<Option<String>>,
    pub(super) rooms_device_secrets: Vec<Option<String>>,
    pub(super) unlock_calls: Vec<(String, UnlockRoomRequest)>,
    pub(super) accept_room_invite_calls: Vec<zenha_protocol::AcceptRoomInviteRequest>,
    pub(super) room_locks: HashMap<String, FakeRoomLock>,
    pub(super) chat_history_pages: HashMap<Option<String>, ChatHistoryResponse>,
    pub(super) save_calls: Vec<(String, String, SaveChatRequest)>,
    pub(super) history_calls: Vec<(String, String, Option<String>)>,
    pub(super) delete_calls: Vec<(String, String, String)>,
    pub(super) save_results: VecDeque<Result<ChatMessage, SessionError>>,
    pub(super) history_results: VecDeque<Result<ChatHistoryResponse, SessionError>>,
    pub(super) delete_results: VecDeque<Result<(), SessionError>>,
    pub(super) admin_calls: Vec<AdminTokenCall>,
    pub(super) admin_login_results: VecDeque<Result<AdminLoginResponse, SessionError>>,
    pub(super) admin_room_results: VecDeque<Result<AdminRoom, SessionError>>,
    pub(super) admin_unit_results: VecDeque<Result<(), SessionError>>,
    pub(super) admin_webhook_list_results: VecDeque<Result<Vec<AdminWebhook>, SessionError>>,
    pub(super) admin_webhook_created_results: VecDeque<Result<CreatedWebhook, SessionError>>,
    pub(super) admin_users_results: VecDeque<Result<Vec<AdminUser>, SessionError>>,
    pub(super) admin_room_users_results: VecDeque<Result<Vec<String>, SessionError>>,
    pub(super) admin_recovery_ticket_results:
        VecDeque<Result<RecoveryTicketResponse, SessionError>>,
    pub(super) avatars: HashMap<(String, String), Vec<u8>>,
    pub(super) upload_avatar_calls: Vec<(String, Vec<u8>)>,
    pub(super) delete_avatar_calls: Vec<String>,
    pub(super) download_avatar_calls: Vec<(String, String, Option<String>)>,
    pub(super) upload_avatar_results: VecDeque<Result<AvatarUploadResponse, SessionError>>,
    pub(super) delete_avatar_results: VecDeque<Result<(), SessionError>>,
}

#[derive(Debug, Clone)]
pub(super) struct FakeRoomLock {
    pub(super) owner: String,
    pub(super) password: String,
    pub(super) key: String,
}

#[derive(Debug, Clone)]
pub struct FakeTokenClient {
    pub(super) state: Arc<Mutex<TokenState>>,
}

impl Default for FakeTokenClient {
    fn default() -> Self {
        Self::new()
    }
}

impl FakeTokenClient {
    pub fn new() -> Self {
        Self {
            state: Arc::new(Mutex::new(TokenState {
                requests: Vec::new(),
                reject_invite: false,
                reject_device_secret: false,
                require_account: false,
                accounts_enabled: false,
                remaining_failures: 0,
                register_calls: Vec::new(),
                recover_calls: Vec::new(),
                rotate_recovery_calls: Vec::new(),
                register_results: VecDeque::new(),
                recover_results: VecDeque::new(),
                rotate_recovery_results: VecDeque::new(),
                rooms: Vec::new(),
                rooms_calls: 0,
                rooms_keys: Vec::new(),
                rooms_admin_tokens: Vec::new(),
                rooms_device_secrets: Vec::new(),
                unlock_calls: Vec::new(),
                accept_room_invite_calls: Vec::new(),
                room_locks: HashMap::new(),
                chat_history_pages: HashMap::new(),
                save_calls: Vec::new(),
                history_calls: Vec::new(),
                delete_calls: Vec::new(),
                save_results: VecDeque::new(),
                history_results: VecDeque::new(),
                delete_results: VecDeque::new(),
                admin_calls: Vec::new(),
                admin_login_results: VecDeque::new(),
                admin_room_results: VecDeque::new(),
                admin_unit_results: VecDeque::new(),
                admin_webhook_list_results: VecDeque::new(),
                admin_webhook_created_results: VecDeque::new(),
                admin_users_results: VecDeque::new(),
                admin_room_users_results: VecDeque::new(),
                admin_recovery_ticket_results: VecDeque::new(),
                avatars: HashMap::new(),
                upload_avatar_calls: Vec::new(),
                delete_avatar_calls: Vec::new(),
                download_avatar_calls: Vec::new(),
                upload_avatar_results: VecDeque::new(),
                delete_avatar_results: VecDeque::new(),
            })),
        }
    }

    pub fn set_reject_invite(&self, reject: bool) {
        lock(&self.state).reject_invite = reject;
    }

    pub fn set_reject_device_secret(&self, reject: bool) {
        lock(&self.state).reject_device_secret = reject;
    }

    pub fn set_require_account(&self, require: bool) {
        lock(&self.state).require_account = require;
    }

    pub fn enable_accounts(&self) {
        lock(&self.state).accounts_enabled = true;
    }

    pub fn push_register_result(&self, result: Result<AccountResponse, SessionError>) {
        lock(&self.state).register_results.push_back(result);
    }

    pub fn push_recover_result(&self, result: Result<AccountResponse, SessionError>) {
        lock(&self.state).recover_results.push_back(result);
    }

    pub fn push_rotate_recovery_result(&self, result: Result<RecoveryCodeResponse, SessionError>) {
        lock(&self.state).rotate_recovery_results.push_back(result);
    }

    pub fn register_calls(&self) -> Vec<RegisterAccountRequest> {
        lock(&self.state).register_calls.clone()
    }

    pub fn recover_calls(&self) -> Vec<RecoverAccountRequest> {
        lock(&self.state).recover_calls.clone()
    }

    pub fn rotate_recovery_calls(&self) -> Vec<RotateRecoveryCodeRequest> {
        lock(&self.state).rotate_recovery_calls.clone()
    }

    pub fn rooms_device_secrets(&self) -> Vec<Option<String>> {
        lock(&self.state).rooms_device_secrets.clone()
    }

    pub fn unlock_calls(&self) -> Vec<(String, UnlockRoomRequest)> {
        lock(&self.state).unlock_calls.clone()
    }

    pub fn accept_room_invite_calls(&self) -> Vec<zenha_protocol::AcceptRoomInviteRequest> {
        lock(&self.state).accept_room_invite_calls.clone()
    }

    pub fn push_admin_users_result(&self, result: Result<Vec<AdminUser>, SessionError>) {
        lock(&self.state).admin_users_results.push_back(result);
    }

    pub fn push_admin_room_users_result(&self, result: Result<Vec<String>, SessionError>) {
        lock(&self.state).admin_room_users_results.push_back(result);
    }

    pub fn push_admin_recovery_ticket_result(
        &self,
        result: Result<RecoveryTicketResponse, SessionError>,
    ) {
        lock(&self.state)
            .admin_recovery_ticket_results
            .push_back(result);
    }

    pub fn fail_next(&self, count: u32) {
        lock(&self.state).remaining_failures = count;
    }

    pub fn set_rooms(&self, rooms: Vec<RoomSummary>) {
        lock(&self.state).rooms = rooms;
    }

    /// Locks `room`: the token requires `key`, obtained by unlocking with `password` (owner: `owner`).
    pub fn lock_room(&self, room: &str, owner: &str, password: &str, key: &str) {
        lock(&self.state).room_locks.insert(
            room.to_owned(),
            FakeRoomLock {
                owner: owner.to_owned(),
                password: password.to_owned(),
                key: key.to_owned(),
            },
        );
    }

    /// Keys sent in each `fetch_rooms`.
    pub fn rooms_keys(&self) -> Vec<BTreeMap<String, String>> {
        lock(&self.state).rooms_keys.clone()
    }

    /// Admin tokens sent in each `fetch_rooms`.
    pub fn rooms_admin_tokens(&self) -> Vec<Option<String>> {
        lock(&self.state).rooms_admin_tokens.clone()
    }

    pub fn requests(&self) -> Vec<TokenRequest> {
        lock(&self.state).requests.clone()
    }

    pub fn set_chat_history_page(&self, before: Option<String>, page: ChatHistoryResponse) {
        lock(&self.state).chat_history_pages.insert(before, page);
    }

    pub fn push_save_result(&self, result: Result<ChatMessage, SessionError>) {
        lock(&self.state).save_results.push_back(result);
    }

    pub fn push_history_result(&self, result: Result<ChatHistoryResponse, SessionError>) {
        lock(&self.state).history_results.push_back(result);
    }

    pub fn push_delete_result(&self, result: Result<(), SessionError>) {
        lock(&self.state).delete_results.push_back(result);
    }

    pub fn save_calls(&self) -> Vec<(String, String, SaveChatRequest)> {
        lock(&self.state).save_calls.clone()
    }

    pub fn history_calls(&self) -> Vec<(String, String, Option<String>)> {
        lock(&self.state).history_calls.clone()
    }

    pub fn delete_calls(&self) -> Vec<(String, String, String)> {
        lock(&self.state).delete_calls.clone()
    }

    pub fn rooms_calls(&self) -> usize {
        lock(&self.state).rooms_calls
    }

    pub fn admin_calls(&self) -> Vec<AdminTokenCall> {
        lock(&self.state).admin_calls.clone()
    }

    pub fn push_admin_login_result(&self, result: Result<AdminLoginResponse, SessionError>) {
        lock(&self.state).admin_login_results.push_back(result);
    }

    pub fn push_admin_room_result(&self, result: Result<AdminRoom, SessionError>) {
        lock(&self.state).admin_room_results.push_back(result);
    }

    pub fn push_admin_unit_result(&self, result: Result<(), SessionError>) {
        lock(&self.state).admin_unit_results.push_back(result);
    }

    pub fn push_admin_webhook_list_result(&self, result: Result<Vec<AdminWebhook>, SessionError>) {
        lock(&self.state)
            .admin_webhook_list_results
            .push_back(result);
    }

    pub fn push_admin_webhook_created_result(&self, result: Result<CreatedWebhook, SessionError>) {
        lock(&self.state)
            .admin_webhook_created_results
            .push_back(result);
    }

    pub fn set_avatar_bytes(&self, identity: &str, version: &str, bytes: Vec<u8>) {
        lock(&self.state)
            .avatars
            .insert((identity.to_owned(), version.to_owned()), bytes);
    }

    pub fn push_upload_avatar_result(&self, result: Result<AvatarUploadResponse, SessionError>) {
        lock(&self.state).upload_avatar_results.push_back(result);
    }

    pub fn push_delete_avatar_result(&self, result: Result<(), SessionError>) {
        lock(&self.state).delete_avatar_results.push_back(result);
    }

    pub fn upload_avatar_calls(&self) -> Vec<(String, Vec<u8>)> {
        lock(&self.state).upload_avatar_calls.clone()
    }

    pub fn delete_avatar_calls(&self) -> Vec<String> {
        lock(&self.state).delete_avatar_calls.clone()
    }

    pub fn download_avatar_calls(&self) -> Vec<(String, String, Option<String>)> {
        lock(&self.state).download_avatar_calls.clone()
    }
}
