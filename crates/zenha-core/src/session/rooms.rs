//! Joining, switching and refreshing the room list.

use std::collections::BTreeMap;
use std::pin::Pin;
use std::time::Duration;

use tokio::time::Sleep;
use zenha_protocol::{
    AcceptRoomInviteRequest, RoomInviteRequest, RoomSummary, UnlockRoomRequest, validate_client_id,
    validate_display_name, validate_room_name, validate_room_password,
};

use crate::api::{AccountRecoveryReason, Event, RoomKey, SessionError};

use super::Session;

pub(super) const ROOMS_CHANGED_DEBOUNCE: Duration = Duration::from_millis(200);

pub(super) async fn wait_optional(sleep: &mut Option<Pin<Box<Sleep>>>) {
    match sleep {
        Some(timer) => timer.as_mut().await,
        None => std::future::pending().await,
    }
}

/// Key to join `room`: its own or, if none, the parent room's.
pub(super) fn room_key_for(
    keys: &BTreeMap<String, String>,
    parent: Option<&str>,
    room: &str,
) -> Option<String> {
    keys.get(room)
        .or_else(|| parent.and_then(|p| keys.get(p)))
        .cloned()
}

impl Session {
    pub(super) fn room_key(&self, room: &str) -> Option<String> {
        if let Some((destination, key)) = &self.move_key
            && destination == room
        {
            return Some(key.clone());
        }
        let parent = self.room_parents.get(room).map(String::as_str);
        room_key_for(&self.config.room_keys, parent, room)
    }

    pub(super) fn forget_room_key(&mut self, room: &str) {
        self.config.room_keys.remove(room);
        if let Some(parent) = self.room_parents.get(room) {
            self.config.room_keys.remove(parent);
        }
    }

    pub(super) async fn unlock_room(&mut self, room: String, password: String) {
        let valid = validate_room_name(&room).and_then(|()| validate_room_password(&password));
        if let Err(err) = valid {
            self.emit(Event::CommandFailed(SessionError::InvalidInput(
                err.to_string(),
            )));
            return;
        }
        // A first visit can be to a private room. Bind the password check to the account.
        self.register_now().await;
        let request = UnlockRoomRequest {
            invite_code: self.config.invite_code.clone(),
            password,
            device_secret: self.config.device_secret.clone(),
        };
        match self.tokens.unlock_room(&room, request).await {
            Ok(unlocked) => {
                self.config
                    .room_keys
                    .insert(unlocked.room.clone(), unlocked.room_key.clone());
                self.emit(Event::RoomUnlocked {
                    room: unlocked.room,
                    key: RoomKey(unlocked.room_key),
                });
                self.refresh_rooms_or_queue();
            }
            Err(SessionError::DeviceSecretRejected) => {
                self.emit(Event::AccountRecoveryRequired {
                    reason: AccountRecoveryReason::DeviceSecretRejected,
                });
                self.emit(Event::CommandFailed(SessionError::DeviceSecretRejected));
            }
            Err(err) => self.emit(Event::CommandFailed(err)),
        }
    }

    pub(super) async fn create_room_invite(&mut self, rooms: Vec<String>) {
        let Some(device_secret) = self.config.device_secret.clone() else {
            self.emit(Event::RoomInviteFailed(SessionError::AccountRequired));
            return;
        };
        let request = RoomInviteRequest {
            device_secret,
            rooms,
        };
        match self.tokens.create_room_invite(request).await {
            Ok(created) => self.emit(Event::RoomInviteCreated {
                code: RoomKey(created.code),
            }),
            Err(err) => self.fail_room_invite(err),
        }
    }

    /// The client asks again on `AccountReady`. Registering here would give a new account to
    /// someone who mistyped a recovery code.
    pub(super) async fn accept_room_invite(&mut self, code: String) {
        let Some(device_secret) = self.config.device_secret.clone() else {
            self.emit(Event::RoomInviteFailed(SessionError::AccountRequired));
            return;
        };
        let request = AcceptRoomInviteRequest {
            invite_code: self.config.invite_code.clone(),
            device_secret,
            code,
        };
        match self.tokens.accept_room_invite(request).await {
            Ok(_) => {
                self.emit(Event::RoomInviteAccepted);
                self.refresh_rooms_or_queue();
            }
            Err(err) => self.fail_room_invite(err),
        }
    }

    fn fail_room_invite(&mut self, err: SessionError) {
        if matches!(err, SessionError::DeviceSecretRejected) {
            self.emit(Event::AccountRecoveryRequired {
                reason: AccountRecoveryReason::DeviceSecretRejected,
            });
        }
        self.emit(Event::RoomInviteFailed(err));
    }

    pub(super) async fn join(&mut self, room: String) {
        let valid = validate_room_name(&room)
            .and_then(|()| validate_display_name(&self.config.display_name))
            .and_then(|()| validate_client_id(&self.config.client_id));
        if let Err(err) = valid {
            self.emit(Event::CommandFailed(SessionError::InvalidInput(
                err.to_string(),
            )));
            return;
        }
        if self.teardown().await {
            self.emit(Event::Left);
        }
        self.emit(Event::Connecting);
        self.start_attempt(room, None);
    }

    pub(super) async fn set_display_name(&mut self, name: String) {
        if let Err(err) = validate_display_name(&name) {
            self.emit(Event::CommandFailed(SessionError::InvalidInput(
                err.to_string(),
            )));
            return;
        }
        let name = name.trim().to_owned();
        self.config.display_name.clone_from(&name);
        if self.connected()
            && let Err(err) = self.backend.set_display_name(&name).await
        {
            self.emit(Event::CommandFailed(err));
        }
    }

    pub(super) fn refresh_rooms(&mut self) {
        if self.rooms_refresh_in_flight {
            return;
        }
        self.rooms_refresh_in_flight = true;
        let tokens = self.tokens.clone();
        let rooms_tx = self.rooms_tx.clone();
        let invite_code = self.config.invite_code.clone();
        let room_keys = self.config.room_keys.clone();
        let admin_jwt = self.active_admin_token();
        let device_secret = self.config.device_secret.clone();
        tokio::spawn(async move {
            let _ = rooms_tx.send(
                tokens
                    .fetch_rooms(
                        &invite_code,
                        &room_keys,
                        admin_jwt.as_deref(),
                        device_secret.as_deref(),
                    )
                    .await,
            );
        });
    }

    pub(super) fn refresh_rooms_or_queue(&mut self) {
        if self.rooms_refresh_in_flight {
            self.rooms_refresh_queued = true;
            return;
        }
        self.refresh_rooms();
    }

    pub(super) async fn on_rooms(&mut self, result: Result<Vec<RoomSummary>, SessionError>) {
        self.rooms_refresh_in_flight = false;
        match result {
            Ok(rooms) => {
                self.room_parents = rooms
                    .iter()
                    .filter_map(|r| Some((r.name.clone(), r.parent.clone()?)))
                    .collect();
                self.emit(Event::RoomsUpdated(rooms));
                self.register_from_lobby().await;
                self.try_auto_admin_login().await;
            }
            Err(SessionError::DeviceSecretRejected) => {
                self.emit(Event::AccountRecoveryRequired {
                    reason: AccountRecoveryReason::DeviceSecretRejected,
                });
                self.emit(Event::CommandFailed(SessionError::DeviceSecretRejected));
            }
            Err(err) => self.emit(Event::CommandFailed(err)),
        }
        if std::mem::take(&mut self.rooms_refresh_queued) {
            self.refresh_rooms();
        }
    }

    pub(super) fn schedule_rooms_refresh(&mut self) {
        self.rooms_refresh_sleep = Some(Box::pin(tokio::time::sleep(ROOMS_CHANGED_DEBOUNCE)));
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;
    use std::time::Duration;

    use tokio::sync::mpsc;
    use zenha_protocol::{ROOMS_CHANGED_TOPIC, RoomSummary};

    use crate::api::{AccountRecoveryReason, Command, Event, RoomKey, SessionError};
    use crate::backend::BackendEvent;
    use crate::handle::EventSink;
    use crate::net::backoff::ReconnectPolicy;
    use crate::testing::{BackendCall, FakeBackend, FakeTokenClient};

    use super::super::run;
    use super::super::test_support::{Harness, config, harness, harness_with};
    use super::{ROOMS_CHANGED_DEBOUNCE, room_key_for};

    #[tokio::test(start_paused = true)]
    async fn invalid_room_name_is_rejected_without_connecting() {
        let mut h = harness();
        h.send(Command::Join {
            room: "Bad Room".to_owned(),
        });
        assert!(matches!(
            h.next().await,
            Event::CommandFailed(SessionError::InvalidInput(_))
        ));
        assert_eq!(h.backend.connect_count(), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn invalid_client_id_is_rejected_without_connecting() {
        let backend = FakeBackend::new();
        let tokens = FakeTokenClient::new();
        let (command_tx, command_rx) = mpsc::unbounded_channel();
        let (event_tx, mut event_rx) = mpsc::unbounded_channel();
        let mut bad_config = config();
        bad_config.client_id = "Bad_Id".to_owned();
        tokio::spawn(run(
            bad_config,
            Arc::new(backend.clone()),
            Arc::new(tokens),
            command_rx,
            EventSink::new(event_tx),
            ReconnectPolicy::default(),
        ));
        command_tx
            .send(Command::Join {
                room: "geral".to_owned(),
            })
            .unwrap();
        assert!(matches!(
            event_rx.recv().await.unwrap(),
            Event::CommandFailed(SessionError::InvalidInput(_))
        ));
        assert_eq!(backend.connect_count(), 0);
    }

    #[tokio::test(start_paused = true)]
    async fn refresh_rooms_emits_rooms_updated() {
        let mut h = harness();
        let rooms = vec![RoomSummary {
            name: "geral".to_owned(),
            title: String::new(),
            participants: vec!["ana".to_owned()],
            ..RoomSummary::default()
        }];
        h.tokens.set_rooms(rooms.clone());
        h.send(Command::RefreshRooms);
        assert_eq!(h.next().await, Event::RoomsUpdated(rooms));
    }

    #[tokio::test(start_paused = true)]
    async fn rooms_changed_debounces_burst_into_single_refresh_preserving_title() {
        let mut h = harness();
        h.tokens.set_rooms(vec![RoomSummary {
            name: "geral".to_owned(),
            title: "Sala Geral".to_owned(),
            participants: vec!["ana".to_owned()],
            ..RoomSummary::default()
        }]);
        h.join("geral").await;

        for _ in 0..4 {
            assert!(
                h.backend
                    .emit_server_data(ROOMS_CHANGED_TOPIC, b"{}".to_vec())
            );
            tokio::time::advance(Duration::from_millis(50)).await;
            tokio::task::yield_now().await;
        }
        assert_eq!(h.tokens.rooms_calls(), 0);

        tokio::time::advance(ROOMS_CHANGED_DEBOUNCE).await;
        let Event::RoomsUpdated(rooms) = h.next().await else {
            panic!("expected RoomsUpdated");
        };
        assert_eq!(h.tokens.rooms_calls(), 1);
        assert_eq!(rooms.len(), 1);
        assert_eq!(rooms[0].title, "Sala Geral");
    }

    #[tokio::test(start_paused = true)]
    async fn set_display_name_renames_in_room_and_on_the_next_token() {
        let mut h = harness();
        h.send(Command::SetDisplayName {
            name: "  Ana  ".to_owned(),
        });
        h.join("geral").await;
        assert_eq!(h.tokens.requests()[0].display_name, "Ana");
        assert!(
            !h.backend
                .calls()
                .contains(&BackendCall::SetDisplayName("Ana".to_owned()))
        );

        h.send(Command::SetDisplayName {
            name: "Bia".to_owned(),
        });
        h.send(Command::SetDisplayName {
            name: "   ".to_owned(),
        });
        assert!(matches!(
            h.next().await,
            Event::CommandFailed(SessionError::InvalidInput(_))
        ));
        assert!(
            h.backend
                .calls()
                .contains(&BackendCall::SetDisplayName("Bia".to_owned()))
        );

        h.send(Command::Leave);
        assert_eq!(h.next().await, Event::Left);
        h.join("jogos").await;
        assert_eq!(h.tokens.requests().last().unwrap().display_name, "Bia");
    }

    #[tokio::test(start_paused = true)]
    async fn backend_name_change_is_forwarded() {
        let mut h = harness();
        h.join("geral").await;
        assert!(h.backend.emit(BackendEvent::NameChanged {
            identity: "ana".to_owned(),
            name: "Ana Paula".to_owned(),
        }));
        assert_eq!(
            h.next().await,
            Event::ParticipantNameChanged {
                identity: "ana".to_owned(),
                name: "Ana Paula".to_owned(),
            }
        );
    }

    #[tokio::test]
    async fn unlocking_stores_the_key_and_the_parent_key_opens_children() {
        let mut h = harness();
        h.tokens.set_rooms(vec![
            RoomSummary {
                name: "vip".to_owned(),
                locked: true,
                ..RoomSummary::default()
            },
            RoomSummary {
                name: "filha".to_owned(),
                locked: true,
                parent: Some("vip".to_owned()),
                ..RoomSummary::default()
            },
        ]);
        h.tokens.lock_room("vip", "vip", "senha", "chave-vip");
        h.tokens.lock_room("filha", "vip", "senha", "chave-vip");

        h.send(Command::UnlockRoom {
            room: "filha".to_owned(),
            password: "errada".to_owned(),
        });
        assert_eq!(
            h.next().await,
            Event::CommandFailed(SessionError::RoomPasswordRejected)
        );

        h.send(Command::UnlockRoom {
            room: "filha".to_owned(),
            password: "senha".to_owned(),
        });
        assert_eq!(
            h.next().await,
            Event::RoomUnlocked {
                room: "vip".to_owned(),
                key: RoomKey("chave-vip".to_owned()),
            }
        );
        assert!(matches!(h.next().await, Event::RoomsUpdated(_)));
        assert_eq!(
            h.tokens
                .rooms_keys()
                .last()
                .and_then(|k| k.get("vip"))
                .map(String::as_str),
            Some("chave-vip")
        );

        h.join("filha").await;
        let request = h.tokens.requests().last().cloned().unwrap();
        assert_eq!(request.room, "filha");
        assert_eq!(request.room_key.as_deref(), Some("chave-vip"));
    }

    fn linked_harness() -> Harness {
        let mut config = config();
        config.device_secret = Some("saved-secret".to_owned());
        harness_with(config)
    }

    #[tokio::test]
    async fn room_invite_is_created_and_opens_the_rooms_for_who_accepts_it() {
        let mut h = linked_harness();
        h.tokens.set_rooms(vec![RoomSummary {
            name: "vip".to_owned(),
            locked: true,
            ..RoomSummary::default()
        }]);

        h.send(Command::CreateRoomInvite {
            rooms: vec!["vip".to_owned()],
        });
        assert_eq!(
            h.next().await,
            Event::RoomInviteCreated {
                code: RoomKey("vip".to_owned()),
            }
        );

        h.send(Command::AcceptRoomInvite {
            code: "vip".to_owned(),
        });
        assert_eq!(h.next().await, Event::RoomInviteAccepted);
        let Event::RoomsUpdated(rooms) = h.next().await else {
            panic!("rooms must be refreshed");
        };
        assert!(rooms[0].unlocked);
        let calls = h.tokens.accept_room_invite_calls();
        assert_eq!(calls[0].device_secret, "saved-secret");
        assert_eq!(calls[0].invite_code, config().invite_code);

        h.send(Command::AcceptRoomInvite {
            code: "vencido".to_owned(),
        });
        assert_eq!(
            h.next().await,
            Event::RoomInviteFailed(SessionError::RoomInviteRejected)
        );
    }

    #[tokio::test]
    async fn room_invite_with_a_revoked_device_asks_for_recovery() {
        let mut h = linked_harness();
        h.tokens.set_reject_device_secret(true);
        for command in [
            Command::CreateRoomInvite {
                rooms: vec!["vip".to_owned()],
            },
            Command::AcceptRoomInvite {
                code: "vip".to_owned(),
            },
        ] {
            h.send(command);
            assert_eq!(
                h.next().await,
                Event::AccountRecoveryRequired {
                    reason: AccountRecoveryReason::DeviceSecretRejected,
                }
            );
            assert_eq!(
                h.next().await,
                Event::RoomInviteFailed(SessionError::DeviceSecretRejected)
            );
        }
    }

    #[tokio::test]
    async fn room_invite_never_creates_an_account() {
        let mut h = harness_with(config());
        h.tokens.enable_accounts();
        h.send(Command::AcceptRoomInvite {
            code: "vip".to_owned(),
        });
        assert_eq!(
            h.next().await,
            Event::RoomInviteFailed(SessionError::AccountRequired)
        );
        assert!(h.tokens.register_calls().is_empty());
    }

    #[tokio::test]
    async fn locked_room_fails_without_retry_and_drops_the_stale_key() {
        let mut config = config();
        config
            .room_keys
            .insert("vip".to_owned(), "velha".to_owned());
        let mut h = harness_with(config);
        h.tokens.lock_room("vip", "vip", "senha", "nova");

        h.send(Command::Join {
            room: "vip".to_owned(),
        });
        assert_eq!(h.next().await, Event::Connecting);
        assert_eq!(
            h.next().await,
            Event::Failed(SessionError::RoomLocked("vip".to_owned()))
        );
        assert_eq!(h.tokens.requests().len(), 1);
        assert_eq!(h.tokens.requests()[0].room_key.as_deref(), Some("velha"));

        h.send(Command::RefreshRooms);
        assert!(matches!(h.next().await, Event::RoomsUpdated(_)));
        assert!(h.tokens.rooms_keys().last().unwrap().is_empty());
    }

    #[test]
    fn room_key_falls_back_to_the_parent() {
        let keys = BTreeMap::from([("mae".to_owned(), "k".to_owned())]);
        assert_eq!(room_key_for(&keys, None, "mae").as_deref(), Some("k"));
        assert_eq!(
            room_key_for(&keys, Some("mae"), "filha").as_deref(),
            Some("k")
        );
        assert_eq!(room_key_for(&keys, None, "filha"), None);
    }

    #[tokio::test(start_paused = true)]
    async fn concurrent_refresh_rooms_deduplicates_and_queues_change_follow_up() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        use async_trait::async_trait;
        use tokio::sync::Notify;
        use zenha_protocol::{
            AccountResponse, AdminLoginRequest, AdminLoginResponse, AdminRoom, AdminUser,
            AdminWebhook, AvatarUploadResponse, ChatHistoryResponse, ChatMessage,
            CreateRoomRequest, CreateWebhookRequest, CreatedWebhook, MoveParticipantRequest,
            RecoverAccountRequest, RecoveryCodeResponse, RecoveryTicketResponse,
            RegisterAccountRequest, RotateRecoveryCodeRequest, SaveChatRequest, TokenRequest,
            TokenResponse, UnlockRoomRequest, UnlockRoomResponse, UpdateInviteRequest,
            UpdateRoomRequest,
        };

        use crate::net::token::TokenClient;

        struct GatedRoomsClient {
            inner: FakeTokenClient,
            started: Arc<Notify>,
            release: Arc<Notify>,
            in_flight_calls: Arc<AtomicUsize>,
        }

        #[async_trait]
        impl TokenClient for GatedRoomsClient {
            async fn register_account(
                &self,
                request: RegisterAccountRequest,
            ) -> Result<AccountResponse, SessionError> {
                self.inner.register_account(request).await
            }

            async fn recover_account(
                &self,
                request: RecoverAccountRequest,
            ) -> Result<AccountResponse, SessionError> {
                self.inner.recover_account(request).await
            }

            async fn rotate_recovery_code(
                &self,
                request: RotateRecoveryCodeRequest,
            ) -> Result<RecoveryCodeResponse, SessionError> {
                self.inner.rotate_recovery_code(request).await
            }

            async fn fetch_token(
                &self,
                request: TokenRequest,
            ) -> Result<TokenResponse, SessionError> {
                self.inner.fetch_token(request).await
            }

            async fn fetch_rooms(
                &self,
                invite_code: &str,
                room_keys: &BTreeMap<String, String>,
                admin_jwt: Option<&str>,
                device_secret: Option<&str>,
            ) -> Result<Vec<RoomSummary>, SessionError> {
                self.in_flight_calls.fetch_add(1, Ordering::SeqCst);
                self.started.notify_one();
                self.release.notified().await;
                self.inner
                    .fetch_rooms(invite_code, room_keys, admin_jwt, device_secret)
                    .await
            }

            async fn unlock_room(
                &self,
                room: &str,
                request: UnlockRoomRequest,
            ) -> Result<UnlockRoomResponse, SessionError> {
                self.inner.unlock_room(room, request).await
            }

            async fn save_chat(
                &self,
                jwt: &str,
                room: &str,
                request: SaveChatRequest,
            ) -> Result<ChatMessage, SessionError> {
                self.inner.save_chat(jwt, room, request).await
            }

            async fn fetch_chat_history(
                &self,
                jwt: &str,
                room: &str,
                before: Option<&str>,
            ) -> Result<ChatHistoryResponse, SessionError> {
                self.inner.fetch_chat_history(jwt, room, before).await
            }

            async fn delete_chat(
                &self,
                jwt: &str,
                room: &str,
                id: &str,
            ) -> Result<(), SessionError> {
                self.inner.delete_chat(jwt, room, id).await
            }

            async fn admin_login(
                &self,
                request: AdminLoginRequest,
            ) -> Result<AdminLoginResponse, SessionError> {
                self.inner.admin_login(request).await
            }

            async fn admin_create_room(
                &self,
                jwt: &str,
                request: CreateRoomRequest,
            ) -> Result<AdminRoom, SessionError> {
                self.inner.admin_create_room(jwt, request).await
            }

            async fn admin_update_room(
                &self,
                jwt: &str,
                id: &str,
                request: UpdateRoomRequest,
            ) -> Result<AdminRoom, SessionError> {
                self.inner.admin_update_room(jwt, id, request).await
            }

            async fn admin_delete_room(&self, jwt: &str, id: &str) -> Result<(), SessionError> {
                self.inner.admin_delete_room(jwt, id).await
            }

            async fn admin_mute_participant(
                &self,
                jwt: &str,
                room: &str,
                identity: &str,
            ) -> Result<(), SessionError> {
                self.inner.admin_mute_participant(jwt, room, identity).await
            }

            async fn admin_stop_share_participant(
                &self,
                jwt: &str,
                room: &str,
                identity: &str,
            ) -> Result<(), SessionError> {
                self.inner
                    .admin_stop_share_participant(jwt, room, identity)
                    .await
            }

            async fn admin_kick_participant(
                &self,
                jwt: &str,
                room: &str,
                identity: &str,
            ) -> Result<(), SessionError> {
                self.inner.admin_kick_participant(jwt, room, identity).await
            }

            async fn admin_move_participant(
                &self,
                jwt: &str,
                room: &str,
                identity: &str,
                request: MoveParticipantRequest,
            ) -> Result<(), SessionError> {
                self.inner
                    .admin_move_participant(jwt, room, identity, request)
                    .await
            }

            async fn admin_delete_chat(
                &self,
                jwt: &str,
                room: &str,
                id: &str,
            ) -> Result<(), SessionError> {
                self.inner.admin_delete_chat(jwt, room, id).await
            }

            async fn admin_rotate_invite(
                &self,
                jwt: &str,
                request: UpdateInviteRequest,
            ) -> Result<(), SessionError> {
                self.inner.admin_rotate_invite(jwt, request).await
            }

            async fn admin_list_webhooks(
                &self,
                jwt: &str,
            ) -> Result<Vec<AdminWebhook>, SessionError> {
                self.inner.admin_list_webhooks(jwt).await
            }

            async fn admin_create_webhook(
                &self,
                jwt: &str,
                request: &CreateWebhookRequest,
            ) -> Result<CreatedWebhook, SessionError> {
                self.inner.admin_create_webhook(jwt, request).await
            }

            async fn admin_delete_webhook(&self, jwt: &str, id: &str) -> Result<(), SessionError> {
                self.inner.admin_delete_webhook(jwt, id).await
            }

            async fn admin_list_users(&self, jwt: &str) -> Result<Vec<AdminUser>, SessionError> {
                self.inner.admin_list_users(jwt).await
            }

            async fn admin_list_room_moderators(
                &self,
                jwt: &str,
                room: &str,
            ) -> Result<Vec<String>, SessionError> {
                self.inner.admin_list_room_moderators(jwt, room).await
            }

            async fn admin_add_room_moderator(
                &self,
                jwt: &str,
                room: &str,
                user_id: &str,
            ) -> Result<(), SessionError> {
                self.inner
                    .admin_add_room_moderator(jwt, room, user_id)
                    .await
            }

            async fn admin_remove_room_moderator(
                &self,
                jwt: &str,
                room: &str,
                user_id: &str,
            ) -> Result<(), SessionError> {
                self.inner
                    .admin_remove_room_moderator(jwt, room, user_id)
                    .await
            }

            async fn admin_list_room_members(
                &self,
                jwt: &str,
                room: &str,
            ) -> Result<Vec<String>, SessionError> {
                self.inner.admin_list_room_members(jwt, room).await
            }

            async fn admin_add_room_member(
                &self,
                jwt: &str,
                room: &str,
                user_id: &str,
            ) -> Result<(), SessionError> {
                self.inner.admin_add_room_member(jwt, room, user_id).await
            }

            async fn admin_remove_room_member(
                &self,
                jwt: &str,
                room: &str,
                user_id: &str,
            ) -> Result<(), SessionError> {
                self.inner
                    .admin_remove_room_member(jwt, room, user_id)
                    .await
            }

            async fn admin_create_recovery_ticket(
                &self,
                jwt: &str,
                user_id: &str,
            ) -> Result<RecoveryTicketResponse, SessionError> {
                self.inner.admin_create_recovery_ticket(jwt, user_id).await
            }

            async fn admin_unlink_user_devices(
                &self,
                jwt: &str,
                user_id: &str,
            ) -> Result<(), SessionError> {
                self.inner.admin_unlink_user_devices(jwt, user_id).await
            }

            async fn upload_avatar(
                &self,
                jwt: &str,
                bytes: Vec<u8>,
            ) -> Result<AvatarUploadResponse, SessionError> {
                self.inner.upload_avatar(jwt, bytes).await
            }

            async fn delete_avatar(&self, jwt: &str) -> Result<(), SessionError> {
                self.inner.delete_avatar(jwt).await
            }

            async fn download_avatar(
                &self,
                jwt: &str,
                identity: &str,
                version: Option<&str>,
            ) -> Result<Option<Vec<u8>>, SessionError> {
                self.inner.download_avatar(jwt, identity, version).await
            }
        }

        let backend = FakeBackend::new();
        let inner = FakeTokenClient::new();
        let started = Arc::new(Notify::new());
        let release = Arc::new(Notify::new());
        let in_flight_calls = Arc::new(AtomicUsize::new(0));
        let tokens = Arc::new(GatedRoomsClient {
            inner: inner.clone(),
            started: Arc::clone(&started),
            release: Arc::clone(&release),
            in_flight_calls: Arc::clone(&in_flight_calls),
        });
        let (command_tx, command_rx) = mpsc::unbounded_channel();
        let (event_tx, mut event_rx) = mpsc::unbounded_channel();
        tokio::spawn(run(
            config(),
            Arc::new(backend.clone()),
            tokens,
            command_rx,
            EventSink::new(event_tx),
            ReconnectPolicy::default(),
        ));

        // Join a room so we can also test `ROOMS_CHANGED` arriving mid-flight.
        command_tx
            .send(Command::Join {
                room: "geral".to_owned(),
            })
            .unwrap();
        assert_eq!(event_rx.recv().await.unwrap(), Event::Connecting);
        assert!(matches!(
            event_rx.recv().await.unwrap(),
            Event::Joined { .. }
        ));
        assert!(matches!(
            event_rx.recv().await.unwrap(),
            Event::ChatHistory { before: None, .. }
        ));

        // Fire several RefreshRooms commands while the first call is blocked.
        command_tx.send(Command::RefreshRooms).unwrap();
        started.notified().await;
        command_tx.send(Command::RefreshRooms).unwrap();
        command_tx.send(Command::RefreshRooms).unwrap();
        tokio::task::yield_now().await;
        assert_eq!(in_flight_calls.load(Ordering::SeqCst), 1);

        // Releasing the first call yields exactly one RoomsUpdated and no stacked requests.
        release.notify_one();
        assert!(matches!(
            event_rx.recv().await.unwrap(),
            Event::RoomsUpdated(_)
        ));
        tokio::task::yield_now().await;
        assert_eq!(inner.rooms_calls(), 1);
        assert_eq!(in_flight_calls.load(Ordering::SeqCst), 1);

        // Start another refresh, and let a debounced ROOMS_CHANGED fire while it is in flight.
        command_tx.send(Command::RefreshRooms).unwrap();
        started.notified().await;
        assert!(backend.emit_server_data(ROOMS_CHANGED_TOPIC, b"{}".to_vec()));
        tokio::time::advance(ROOMS_CHANGED_DEBOUNCE).await;
        tokio::task::yield_now().await;
        assert_eq!(in_flight_calls.load(Ordering::SeqCst), 2);

        // Completing the in-flight refresh automatically triggers one follow-up refresh.
        release.notify_one();
        assert!(matches!(
            event_rx.recv().await.unwrap(),
            Event::RoomsUpdated(_)
        ));
        started.notified().await;
        assert_eq!(in_flight_calls.load(Ordering::SeqCst), 3);
        release.notify_one();
        assert!(matches!(
            event_rx.recv().await.unwrap(),
            Event::RoomsUpdated(_)
        ));
        assert_eq!(inner.rooms_calls(), 3);
    }

    #[tokio::test(start_paused = true)]
    async fn refresh_rooms_sends_admin_token_only_when_session_is_active_and_unexpired() {
        let mut h = harness();
        h.send(Command::RefreshRooms);
        assert!(matches!(h.next().await, Event::RoomsUpdated(_)));

        h.send(Command::AdminLogin {
            password: "admin".to_owned(),
        });
        assert_eq!(
            h.next().await,
            Event::AdminChanged {
                active: true,
                is_admin: true,
                moderated_rooms: Vec::new(),
            }
        );
        h.send(Command::RefreshRooms);
        assert!(matches!(h.next().await, Event::RoomsUpdated(_)));

        h.send(Command::AdminLogout);
        assert_eq!(
            h.next().await,
            Event::AdminChanged {
                active: false,
                is_admin: false,
                moderated_rooms: Vec::new(),
            }
        );
        h.send(Command::RefreshRooms);
        assert!(matches!(h.next().await, Event::RoomsUpdated(_)));

        h.tokens
            .push_admin_login_result(Ok(zenha_protocol::AdminLoginResponse {
                token: "expired-jwt".to_owned(),
                expires_at: 1,
                is_admin: true,
                moderated_rooms: Vec::new(),
            }));
        h.send(Command::AdminLogin {
            password: "admin".to_owned(),
        });
        assert_eq!(
            h.next().await,
            Event::AdminChanged {
                active: true,
                is_admin: true,
                moderated_rooms: Vec::new(),
            }
        );
        h.send(Command::RefreshRooms);
        assert!(matches!(h.next().await, Event::RoomsUpdated(_)));

        assert_eq!(
            h.tokens.rooms_admin_tokens(),
            vec![None, Some("admin-jwt-1".to_owned()), None, None]
        );
    }
}
