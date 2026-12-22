//! Account recovery, recovery code rotation and passwordless moderation login.

use zenha_protocol::{
    AdminLoginRequest, RecoverAccountRequest, RotateRecoveryCodeRequest, normalize_recovery_code,
    validate_display_name,
};

use crate::api::{AccountRecoveryReason, DeviceSecret, Event, RecoveryCode, SessionError};

use super::Session;
use super::admin::AdminSession;

impl Session {
    pub(super) async fn recover_account(&mut self, code: String) {
        // Someone recovering an account must not get a new one from the lobby if the code is wrong.
        self.lobby_registration_tried = true;
        let Some(canonical) = normalize_recovery_code(&code) else {
            self.emit(Event::CommandFailed(SessionError::InvalidRecoveryCode));
            return;
        };
        if let Err(err) = validate_display_name(&self.config.display_name) {
            self.emit(Event::CommandFailed(SessionError::InvalidInput(
                err.to_string(),
            )));
            return;
        }
        let request = RecoverAccountRequest {
            invite_code: self.config.invite_code.clone(),
            code: canonical,
            display_name: self.config.display_name.clone(),
        };
        match self.tokens.recover_account(request).await {
            Ok(account) => {
                let had_admin = self.admin.take().is_some();
                self.config.client_id.clone_from(&account.user_id);
                self.config.device_secret = Some(account.device_secret.clone());
                self.account_already_claimed = false;
                self.accounts_unsupported = false;
                self.auto_admin_checked = false;
                self.emit(Event::AccountReady {
                    user_id: account.user_id,
                    device_secret: DeviceSecret(account.device_secret),
                    recovery_code: RecoveryCode(account.recovery_code),
                });
                self.try_auto_admin_login().await;
                if had_admin && self.admin.is_none() {
                    self.emit(Event::AdminChanged {
                        active: false,
                        is_admin: false,
                        moderated_rooms: Vec::new(),
                    });
                }
            }
            Err(err) => self.emit(Event::CommandFailed(err)),
        }
    }

    pub(super) async fn manage_devices(
        &mut self,
        cached: Option<RecoveryCode>,
        unlink: Option<String>,
    ) {
        let Some(device_secret) = self.config.device_secret.clone() else {
            self.emit(Event::CommandFailed(SessionError::AccountRequired));
            return;
        };
        let request = zenha_protocol::DevicesRequest {
            device_secret,
            cached_code: cached.map(|c| c.0),
            unlink,
        };
        match self.tokens.manage_devices(request).await {
            Ok(r) => self.emit(Event::DevicesUpdated {
                devices: r.devices,
                code_valid: r.code_valid,
                new_code: r.new_code.map(RecoveryCode),
            }),
            Err(err) => self.emit_device_error(err),
        }
    }

    pub(super) async fn create_device_link(&mut self) {
        let Some(device_secret) = self.config.device_secret.clone() else {
            self.emit(Event::CommandFailed(SessionError::AccountRequired));
            return;
        };
        let request = zenha_protocol::DeviceLinkRequest { device_secret };
        match self.tokens.create_device_link(request).await {
            Ok(link) => self.emit(Event::DeviceLinkCreated {
                code: RecoveryCode(link.code),
                expires_at_unix_ms: link.expires_at_unix_ms,
            }),
            Err(err) => self.emit_device_error(err),
        }
    }

    fn emit_device_error(&mut self, err: SessionError) {
        if matches!(err, SessionError::DeviceSecretRejected) {
            self.emit(Event::AccountRecoveryRequired {
                reason: AccountRecoveryReason::DeviceSecretRejected,
            });
        }
        self.emit(Event::CommandFailed(err));
    }

    pub(super) async fn rotate_recovery_code(&mut self) {
        let Some(device_secret) = self.config.device_secret.clone() else {
            self.emit(Event::CommandFailed(SessionError::AccountRequired));
            return;
        };
        let request = RotateRecoveryCodeRequest { device_secret };
        match self.tokens.rotate_recovery_code(request).await {
            Ok(resp) => {
                self.emit(Event::RecoveryCodeRotated {
                    recovery_code: RecoveryCode(resp.recovery_code),
                });
            }
            Err(err) => self.emit_device_error(err),
        }
    }

    /// Finds out once whether the account moderates, then renews the hourly token on expiry.
    pub(super) async fn try_auto_admin_login(&mut self) {
        let expired = self.admin.is_some() && self.active_admin_token().is_none();
        if !expired && (self.auto_admin_checked || self.admin.is_some()) {
            return;
        }
        let Some(device_secret) = self.config.device_secret.clone() else {
            return;
        };
        let request = AdminLoginRequest {
            password: String::new(),
            client_id: self.config.client_id.clone(),
            device_secret: Some(device_secret),
        };
        match self.tokens.admin_login(request).await {
            Ok(response) => {
                self.auto_admin_checked = true;
                self.admin = Some(AdminSession::new(response.token, response.expires_at));
                self.emit(Event::AdminChanged {
                    active: true,
                    is_admin: response.is_admin,
                    moderated_rooms: response.moderated_rooms,
                });
            }
            Err(SessionError::AdminForbidden | SessionError::AdminDisabled) => {
                self.auto_admin_checked = true;
                self.admin_logout();
            }
            Err(SessionError::DeviceSecretRejected) => {
                self.auto_admin_checked = true;
                self.emit(Event::AccountRecoveryRequired {
                    reason: AccountRecoveryReason::DeviceSecretRejected,
                });
            }
            Err(err) => {
                tracing::debug!(%err, "passwordless moderation login skipped");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use zenha_protocol::{
        AccountResponse, AdminLoginResponse, AdminUser, RecoveryTicketResponse, RoomSummary,
    };

    use crate::api::{
        AccountRecoveryReason, AdminAction, Command, DeviceSecret, Event, RecoveryCode,
        SessionError,
    };
    use crate::testing::AdminTokenCall;

    use super::super::test_support::{config, harness, harness_with};

    #[tokio::test(start_paused = true)]
    async fn opening_the_lobby_links_the_pc_and_reloads_rooms_as_a_member() {
        let mut h = harness();
        h.tokens.enable_accounts();
        h.send(Command::RefreshRooms);
        assert!(matches!(h.next().await, Event::RoomsUpdated(_)));
        assert!(matches!(h.next().await, Event::AccountReady { .. }));
        assert!(matches!(h.next().await, Event::RoomsUpdated(_)));
        assert_eq!(
            h.tokens.rooms_device_secrets(),
            vec![None, Some("fake-device-secret-1".to_owned())]
        );
        assert_eq!(h.tokens.register_calls().len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn a_rejected_recovery_code_does_not_create_another_account() {
        let mut h = harness();
        h.tokens.enable_accounts();
        h.tokens
            .push_recover_result(Err(SessionError::InvalidRecoveryCode));
        h.send(Command::RecoverAccount {
            code: "ABCD2-EFGH3-JKMN4-PQRST".to_owned(),
        });
        assert_eq!(
            h.next().await,
            Event::CommandFailed(SessionError::InvalidRecoveryCode)
        );
        h.send(Command::RefreshRooms);
        assert!(matches!(h.next().await, Event::RoomsUpdated(_)));
        h.send(Command::RefreshRooms);
        assert!(matches!(h.next().await, Event::RoomsUpdated(_)));
        assert!(h.tokens.register_calls().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn expired_moderation_token_is_renewed_until_the_role_is_revoked() {
        let mut cfg = config();
        cfg.device_secret = Some("saved-secret".to_owned());
        let mut h = harness_with(cfg);
        for _ in 0..2 {
            h.tokens.push_admin_login_result(Ok(AdminLoginResponse {
                token: "expired".to_owned(),
                expires_at: 1,
                is_admin: true,
                moderated_rooms: Vec::new(),
            }));
        }
        h.tokens
            .push_admin_login_result(Err(SessionError::AdminForbidden));
        for active in [true, true, false] {
            h.send(Command::RefreshRooms);
            assert!(matches!(h.next().await, Event::RoomsUpdated(_)));
            assert!(matches!(
                h.next().await,
                Event::AdminChanged { active: now, .. } if now == active
            ));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn first_private_room_unlock_uses_the_new_device() {
        let mut h = harness();
        h.tokens.enable_accounts();
        h.tokens.lock_room("vip", "vip", "senha", "chave-vip");
        h.send(Command::UnlockRoom {
            room: "vip".into(),
            password: "senha".into(),
        });
        assert!(matches!(h.next().await, Event::AccountReady { .. }));
        assert!(matches!(h.next().await, Event::RoomUnlocked { .. }));
        assert_eq!(
            h.tokens.unlock_calls()[0].1.device_secret.as_deref(),
            Some("fake-device-secret-1")
        );
    }

    #[tokio::test(start_paused = true)]
    async fn first_connection_registers_emits_account_ready_and_sends_secret_everywhere() {
        let mut h = harness();
        h.tokens.enable_accounts();
        h.tokens.lock_room("vip", "vip", "senha", "chave-vip");
        h.tokens.set_rooms(vec![RoomSummary {
            name: "geral".to_owned(),
            ..RoomSummary::default()
        }]);

        h.send(Command::Join {
            room: "geral".to_owned(),
        });
        assert_eq!(h.next().await, Event::Connecting);
        assert_eq!(
            h.next().await,
            Event::AccountReady {
                user_id: "client-pedro".to_owned(),
                device_secret: DeviceSecret("fake-device-secret-1".to_owned()),
                recovery_code: RecoveryCode("FAKE1-11111-22222-33333".to_owned()),
            }
        );
        assert!(matches!(h.next().await, Event::Joined { .. }));
        assert!(matches!(
            h.next().await,
            Event::ChatHistory { before: None, .. }
        ));

        assert_eq!(h.tokens.register_calls().len(), 1);
        assert_eq!(
            h.tokens.requests()[0].device_secret.as_deref(),
            Some("fake-device-secret-1")
        );

        // Subsequent join does not register again and keeps sending the secret.
        h.send(Command::Join {
            room: "jogos".to_owned(),
        });
        assert_eq!(h.next().await, Event::Left);
        assert_eq!(h.next().await, Event::Connecting);
        assert!(matches!(h.next().await, Event::Joined { .. }));
        assert!(matches!(
            h.next().await,
            Event::ChatHistory { before: None, .. }
        ));
        assert_eq!(h.tokens.register_calls().len(), 1);
        assert_eq!(
            h.tokens.requests()[1].device_secret.as_deref(),
            Some("fake-device-secret-1")
        );

        // /rooms, /unlock and /admin/login all include device_secret.
        h.send(Command::RefreshRooms);
        assert!(matches!(h.next().await, Event::RoomsUpdated(_)));
        assert_eq!(
            h.tokens.rooms_device_secrets(),
            vec![Some("fake-device-secret-1".to_owned())]
        );

        h.send(Command::UnlockRoom {
            room: "vip".to_owned(),
            password: "senha".to_owned(),
        });
        assert!(matches!(h.next().await, Event::RoomUnlocked { .. }));
        assert!(matches!(h.next().await, Event::RoomsUpdated(_)));
        assert_eq!(
            h.tokens.unlock_calls()[0].1.device_secret.as_deref(),
            Some("fake-device-secret-1")
        );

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
        assert!(matches!(
            h.tokens.admin_calls().last(),
            Some(AdminTokenCall::Login(req))
                if req.password == "admin"
                    && req.device_secret.as_deref() == Some("fake-device-secret-1")
        ));
    }

    #[tokio::test(start_paused = true)]
    async fn saved_device_secret_skips_registration_and_probes_passwordless_moderation() {
        let mut cfg = config();
        cfg.device_secret = Some("saved-secret".to_owned());
        let mut h = harness_with(cfg);
        h.tokens.enable_accounts();
        h.tokens.push_admin_login_result(Ok(AdminLoginResponse {
            token: "mod-jwt".to_owned(),
            expires_at: 9_999_999_999,
            is_admin: false,
            moderated_rooms: vec!["geral".to_owned()],
        }));

        h.join("geral").await;
        assert_eq!(
            h.next().await,
            Event::AdminChanged {
                active: true,
                is_admin: false,
                moderated_rooms: vec!["geral".to_owned()],
            }
        );
        assert!(h.tokens.register_calls().is_empty());
        assert_eq!(
            h.tokens.requests()[0].device_secret.as_deref(),
            Some("saved-secret")
        );
        assert!(matches!(
            h.tokens.admin_calls().as_slice(),
            [AdminTokenCall::Login(req)]
                if req.password.is_empty() && req.device_secret.as_deref() == Some("saved-secret")
        ));
    }

    #[tokio::test(start_paused = true)]
    async fn passwordless_moderation_403_emits_nothing() {
        let mut cfg = config();
        cfg.device_secret = Some("regular-secret".to_owned());
        let mut h = harness_with(cfg);

        h.join("geral").await;
        assert!(h.events.try_recv().is_err());
        assert_eq!(h.tokens.admin_calls().len(), 1);

        // Second join does not probe again.
        h.send(Command::Join {
            room: "jogos".to_owned(),
        });
        assert_eq!(h.next().await, Event::Left);
        assert_eq!(h.next().await, Event::Connecting);
        assert!(matches!(h.next().await, Event::Joined { .. }));
        assert!(matches!(h.next().await, Event::ChatHistory { .. }));
        assert_eq!(h.tokens.admin_calls().len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn already_claimed_409_prompts_recovery_and_continues_legacy_or_fails_if_required() {
        // 1. Server without ZENHA_REQUIRE_ACCOUNT: emits recovery prompt, still joins via legacy flow.
        let mut h = harness();
        h.tokens
            .push_register_result(Err(SessionError::AccountAlreadyClaimed));
        h.send(Command::Join {
            room: "geral".to_owned(),
        });
        assert_eq!(h.next().await, Event::Connecting);
        assert_eq!(
            h.next().await,
            Event::AccountRecoveryRequired {
                reason: AccountRecoveryReason::AlreadyClaimed,
            }
        );
        assert!(matches!(h.next().await, Event::Joined { .. }));
        assert!(matches!(h.next().await, Event::ChatHistory { .. }));
        assert_eq!(h.tokens.requests()[0].device_secret, None);

        // 2. Server with ZENHA_REQUIRE_ACCOUNT: emits recovery prompt then fails with AccountRequired.
        let mut h_req = harness();
        h_req.tokens.set_require_account(true);
        h_req
            .tokens
            .push_register_result(Err(SessionError::AccountAlreadyClaimed));
        h_req.send(Command::Join {
            room: "geral".to_owned(),
        });
        assert_eq!(h_req.next().await, Event::Connecting);
        assert_eq!(
            h_req.next().await,
            Event::AccountRecoveryRequired {
                reason: AccountRecoveryReason::AlreadyClaimed,
            }
        );
        assert_eq!(
            h_req.next().await,
            Event::AccountRecoveryRequired {
                reason: AccountRecoveryReason::AccountRequired,
            }
        );
        assert_eq!(
            h_req.next().await,
            Event::Failed(SessionError::AccountRequired)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn failed_registration_joins_without_account_and_retries_next_join() {
        let mut h = harness();
        h.tokens.enable_accounts();
        h.tokens
            .push_register_result(Err(SessionError::AccountRateLimited));
        h.send(Command::Join {
            room: "geral".to_owned(),
        });
        assert_eq!(h.next().await, Event::Connecting);
        assert!(matches!(h.next().await, Event::Joined { .. }));
        assert!(matches!(h.next().await, Event::ChatHistory { .. }));
        assert_eq!(h.tokens.requests()[0].device_secret, None);

        h.send(Command::Leave);
        assert_eq!(h.next().await, Event::Left);
        h.send(Command::Join {
            room: "geral".to_owned(),
        });
        assert_eq!(h.next().await, Event::Connecting);
        assert!(matches!(h.next().await, Event::AccountReady { .. }));
        assert_eq!(h.tokens.register_calls().len(), 2);
    }

    #[tokio::test(start_paused = true)]
    async fn rejected_device_secret_emits_recovery_prompt_and_preserves_secret() {
        let mut cfg = config();
        cfg.device_secret = Some("revoked-secret".to_owned());
        let mut h = harness_with(cfg);
        h.tokens.set_reject_device_secret(true);

        h.send(Command::Join {
            room: "geral".to_owned(),
        });
        assert_eq!(h.next().await, Event::Connecting);
        assert_eq!(
            h.next().await,
            Event::AccountRecoveryRequired {
                reason: AccountRecoveryReason::DeviceSecretRejected,
            }
        );
        assert_eq!(
            h.next().await,
            Event::Failed(SessionError::DeviceSecretRejected)
        );

        // Does not wipe the secret on its own: subsequent /rooms still sends it until user recovers.
        h.send(Command::RefreshRooms);
        assert_eq!(
            h.next().await,
            Event::AccountRecoveryRequired {
                reason: AccountRecoveryReason::DeviceSecretRejected,
            }
        );
        assert_eq!(
            h.next().await,
            Event::CommandFailed(SessionError::DeviceSecretRejected)
        );
        assert_eq!(
            h.tokens.rooms_device_secrets(),
            vec![Some("revoked-secret".to_owned())]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn old_server_404_falls_back_silently_and_remembers_until_restart() {
        let mut h = harness();
        // Default FakeTokenClient returns AccountUnsupported (404/503).
        h.join("geral").await;
        assert_eq!(h.tokens.register_calls().len(), 1);
        assert_eq!(h.tokens.requests()[0].device_secret, None);

        h.send(Command::Join {
            room: "jogos".to_owned(),
        });
        assert_eq!(h.next().await, Event::Left);
        assert_eq!(h.next().await, Event::Connecting);
        assert!(matches!(h.next().await, Event::Joined { .. }));
        assert!(matches!(h.next().await, Event::ChatHistory { .. }));
        // Remembered unsupported: did not call /account/register a second time.
        assert_eq!(h.tokens.register_calls().len(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn recover_and_rotate_recovery_code_commands_update_state_and_emit_events() {
        let mut h = harness();
        h.tokens.push_recover_result(Ok(AccountResponse {
            user_id: "ana-original".to_owned(),
            device_secret: "new-dev-secret".to_owned(),
            recovery_code: "NEW11-22222-33333-44444".to_owned(),
        }));
        h.tokens.push_admin_login_result(Ok(AdminLoginResponse {
            token: "admin-jwt".to_owned(),
            expires_at: 9_999_999_999,
            is_admin: true,
            moderated_rooms: Vec::new(),
        }));

        // Bad format rejected locally without hitting the server.
        h.send(Command::RecoverAccount {
            code: "short".to_owned(),
        });
        assert_eq!(
            h.next().await,
            Event::CommandFailed(SessionError::InvalidRecoveryCode)
        );
        assert!(h.tokens.recover_calls().is_empty());

        // Valid code recovers account, emits AccountReady and auto-activates admin.
        h.send(Command::RecoverAccount {
            code: "abcde-fghjk-mnpqr-stvwx".to_owned(),
        });
        assert_eq!(
            h.next().await,
            Event::AccountReady {
                user_id: "ana-original".to_owned(),
                device_secret: DeviceSecret("new-dev-secret".to_owned()),
                recovery_code: RecoveryCode("NEW11-22222-33333-44444".to_owned()),
            }
        );
        assert_eq!(
            h.next().await,
            Event::AdminChanged {
                active: true,
                is_admin: true,
                moderated_rooms: Vec::new(),
            }
        );
        assert_eq!(h.tokens.recover_calls()[0].code, "ABCDEFGHJKMNPQRSTVWX");

        // Rotating recovery code sends the new device_secret and emits RecoveryCodeRotated.
        h.send(Command::RotateRecoveryCode);
        assert_eq!(
            h.next().await,
            Event::RecoveryCodeRotated {
                recovery_code: RecoveryCode("ROT01-AAAAA-BBBBB-CCCCC".to_owned()),
            }
        );
        assert_eq!(
            h.tokens.rotate_recovery_calls()[0].device_secret,
            "new-dev-secret"
        );

        h.send(Command::CreateDeviceLink);
        assert_eq!(
            h.next().await,
            Event::DeviceLinkCreated {
                code: RecoveryCode("LINK-new-dev-secret".to_owned()),
                expires_at_unix_ms: 600_000,
            }
        );
    }

    #[tokio::test(start_paused = true)]
    async fn global_admin_account_and_role_actions_round_trip_and_validate() {
        let mut h = harness();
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

        let user = AdminUser {
            user_id: "ana".to_owned(),
            last_name: "Ana".to_owned(),
            last_used_unix_ms: Some(1_700_000_000_000),
            device_count: 2,
            is_admin: false,
            moderated_rooms: vec!["geral".to_owned()],
            member_rooms: vec!["vip".to_owned()],
        };
        h.tokens.push_admin_users_result(Ok(vec![user.clone()]));
        h.send(Command::Admin(AdminAction::ListUsers));
        assert_eq!(h.next().await, Event::AdminUsers(vec![user]));

        h.send(Command::Admin(AdminAction::AddRoomModerator {
            room: "geral".to_owned(),
            user_id: "ana".to_owned(),
        }));
        assert_eq!(
            h.next().await,
            Event::AdminRoomModeratorAdded {
                room: "geral".to_owned(),
                user_id: "ana".to_owned(),
            }
        );

        h.tokens
            .push_admin_room_users_result(Ok(vec!["ana".to_owned()]));
        h.send(Command::Admin(AdminAction::ListRoomModerators {
            room: "geral".to_owned(),
        }));
        assert_eq!(
            h.next().await,
            Event::AdminRoomModerators {
                room: "geral".to_owned(),
                user_ids: vec!["ana".to_owned()],
            }
        );

        h.send(Command::Admin(AdminAction::RemoveRoomModerator {
            room: "geral".to_owned(),
            user_id: "ana".to_owned(),
        }));
        assert_eq!(
            h.next().await,
            Event::AdminRoomModeratorRemoved {
                room: "geral".to_owned(),
                user_id: "ana".to_owned(),
            }
        );

        h.send(Command::Admin(AdminAction::AddRoomMember {
            room: "vip".to_owned(),
            user_id: "ana".to_owned(),
        }));
        assert_eq!(
            h.next().await,
            Event::AdminRoomMemberAdded {
                room: "vip".to_owned(),
                user_id: "ana".to_owned(),
            }
        );

        h.tokens
            .push_admin_room_users_result(Ok(vec!["ana".to_owned()]));
        h.send(Command::Admin(AdminAction::ListRoomMembers {
            room: "vip".to_owned(),
        }));
        assert_eq!(
            h.next().await,
            Event::AdminRoomMembers {
                room: "vip".to_owned(),
                user_ids: vec!["ana".to_owned()],
            }
        );

        h.send(Command::Admin(AdminAction::RemoveRoomMember {
            room: "vip".to_owned(),
            user_id: "ana".to_owned(),
        }));
        assert_eq!(
            h.next().await,
            Event::AdminRoomMemberRemoved {
                room: "vip".to_owned(),
                user_id: "ana".to_owned(),
            }
        );

        let ticket = RecoveryTicketResponse {
            code: "TICK1-22222-33333-44444".to_owned(),
            expires_at_unix_ms: 9_999_999_999_000,
        };
        h.tokens
            .push_admin_recovery_ticket_result(Ok(ticket.clone()));
        h.send(Command::Admin(AdminAction::CreateRecoveryTicket {
            user_id: "ana".to_owned(),
        }));
        assert_eq!(
            h.next().await,
            Event::AdminRecoveryTicketCreated {
                user_id: "ana".to_owned(),
                ticket,
            }
        );

        h.send(Command::Admin(AdminAction::UnlinkUserDevices {
            user_id: "ana".to_owned(),
        }));
        assert_eq!(
            h.next().await,
            Event::AdminUserDevicesUnlinked {
                user_id: "ana".to_owned(),
            }
        );

        // Invalid user_id / room rejected before reaching TokenClient.
        let before = h.tokens.admin_calls().len();
        h.send(Command::Admin(AdminAction::CreateRecoveryTicket {
            user_id: "../bad".to_owned(),
        }));
        assert!(matches!(
            h.next().await,
            Event::CommandFailed(SessionError::InvalidInput(_))
        ));
        h.send(Command::Admin(AdminAction::ListRoomModerators {
            room: "Bad Room".to_owned(),
        }));
        assert!(matches!(
            h.next().await,
            Event::CommandFailed(SessionError::InvalidInput(_))
        ));
        assert_eq!(h.tokens.admin_calls().len(), before);
    }
}
