//! Account state: per-server device secret, one-time recovery code dialog and recovery prompts.

use std::fmt;

use zenha_core::AccountRecoveryReason;
use zenha_protocol::normalize_recovery_code;

use super::room_lock::SecretText;
use super::{AppState, CredentialOp, Screen, SettingsConfirm};
use crate::ui_model::UiCommand;

/// One-time modal showing a newly generated recovery code; never persisted anywhere.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecoveryCodeDialog {
    pub code: SecretText,
    pub copied: bool,
    pub confirmed: bool,
    pub rotated: bool,
}

#[derive(Clone, PartialEq, Eq, Default)]
pub struct AccountState {
    pub user_id: Option<String>,
    pub recovery_prompt: Option<AccountRecoveryReason>,
    pub recovery_input: String,
    pub busy: bool,
    pub error: Option<String>,
    pub notice: Option<String>,
    pub code_dialog: Option<RecoveryCodeDialog>,
}

impl AccountState {
    pub(super) fn reset_session(&mut self) {
        self.user_id = None;
        self.recovery_prompt = None;
        self.recovery_input.clear();
        self.busy = false;
        self.error = None;
        self.notice = None;
        self.code_dialog = None;
    }
}

impl fmt::Debug for AccountState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AccountState")
            .field("user_id", &self.user_id)
            .field("recovery_prompt", &self.recovery_prompt)
            .field("recovery_input", &"<redacted>")
            .field("busy", &self.busy)
            .field("error", &self.error)
            .field("notice", &self.notice)
            .field("code_dialog", &self.code_dialog)
            .finish()
    }
}

pub fn recovery_prompt_message(reason: AccountRecoveryReason) -> &'static str {
    match reason {
        AccountRecoveryReason::AlreadyClaimed => {
            "Esta conta já está vinculada a outro PC. Digite seu código de recuperação para vincular este PC."
        }
        AccountRecoveryReason::DeviceSecretRejected => {
            "Este PC foi desvinculado da sua conta. Digite seu código de recuperação para entrar novamente."
        }
        AccountRecoveryReason::AccountRequired => {
            "Este servidor exige uma conta vinculada. Digite seu código de recuperação ou peça um código de acesso ao admin."
        }
    }
}

impl AppState {
    pub fn load_device_secret_with(&mut self, load: impl FnOnce(&str) -> Option<String>) {
        // A newly issued secret may still be waiting for its background vault write.
        let server = self.form.server_url.trim();
        if !server.is_empty()
            && !self.has_device_secret()
            && let Some(secret) = load(server).filter(|s| !s.is_empty())
        {
            self.device_secrets.insert(server.to_owned(), secret);
        }
    }

    pub fn has_device_secret(&self) -> bool {
        self.device_secrets
            .contains_key(self.form.server_url.trim())
    }

    pub(super) fn current_device_secret(&self) -> Option<String> {
        self.device_secrets
            .get(self.form.server_url.trim())
            .cloned()
    }

    pub(super) fn on_account_ready(
        &mut self,
        user_id: String,
        device_secret: String,
        recovery_code: String,
    ) {
        // The form may already point to another server while the old session winds down.
        if matches!(self.screen, Screen::Onboarding) {
            return;
        }
        let server = self.form.server_url.trim().to_owned();
        if !server.is_empty() && !device_secret.is_empty() {
            self.device_secrets
                .insert(server.clone(), device_secret.clone());
            self.pending_credential_ops
                .push(CredentialOp::StoreDeviceSecret {
                    server,
                    secret: device_secret,
                });
        }
        self.account.user_id = Some(user_id);
        self.account.recovery_prompt = None;
        self.account.recovery_input.clear();
        self.account.busy = false;
        self.account.error = None;
        self.account.notice = None;
        self.account.code_dialog = Some(RecoveryCodeDialog {
            code: SecretText(recovery_code),
            copied: false,
            confirmed: false,
            rotated: false,
        });
    }

    pub(super) fn on_recovery_code_rotated(&mut self, recovery_code: String) {
        self.account.busy = false;
        self.account.error = None;
        self.account.notice = None;
        self.account.code_dialog = Some(RecoveryCodeDialog {
            code: SecretText(recovery_code),
            copied: false,
            confirmed: false,
            rotated: true,
        });
    }

    pub(super) fn on_account_recovery_required(&mut self, reason: AccountRecoveryReason) {
        if matches!(self.screen, Screen::Onboarding) {
            return;
        }
        self.account.busy = false;
        self.account.recovery_prompt = Some(reason);
    }

    pub(super) fn on_account_failed(&mut self, message: String) {
        self.account.busy = false;
        self.account.error = Some(message);
        self.account.notice = None;
    }

    pub(super) fn submit_recovery_code(&mut self) -> Vec<UiCommand> {
        if matches!(self.screen, Screen::Onboarding) || self.account.busy {
            return Vec::new();
        }
        let Some(canonical) = normalize_recovery_code(&self.account.recovery_input) else {
            self.account.error =
                Some("Código de recuperação inválido. Confira os 20 caracteres.".to_owned());
            self.account.notice = None;
            return Vec::new();
        };
        self.account.busy = true;
        self.account.error = None;
        self.account.notice = None;
        vec![UiCommand::RecoverAccount { code: canonical }]
    }

    pub(super) fn request_rotate_recovery_code(&mut self) -> Vec<UiCommand> {
        if matches!(self.screen, Screen::Onboarding) || !self.has_device_secret() {
            return Vec::new();
        }
        self.account.error = None;
        self.account.notice = None;
        self.settings_confirm = Some(SettingsConfirm::RotateRecoveryCode);
        Vec::new()
    }

    pub(super) fn rotate_recovery_code(&mut self) -> Vec<UiCommand> {
        if matches!(self.screen, Screen::Onboarding)
            || !self.has_device_secret()
            || self.account.busy
        {
            return Vec::new();
        }
        self.account.busy = true;
        self.account.error = None;
        self.account.notice = None;
        vec![UiCommand::RotateRecoveryCode]
    }

    pub(super) fn confirm_recovery_code_saved(&mut self) {
        if self
            .account
            .code_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.confirmed)
        {
            self.account.code_dialog = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use zenha_core::{AccountRecoveryReason, DeviceSecret, RecoveryCode};

    use super::*;
    use crate::platform::settings::Settings;
    use crate::state::UserAction;
    use crate::ui_model::UiEvent;

    fn lobby_state() -> AppState {
        let settings = Settings {
            client_id: "user-1".to_owned(),
            display_name: "Ana".to_owned(),
            token_server_url: "https://voz.exemplo".to_owned(),
            ..Settings::default()
        };
        AppState::new(&settings, Some("convite-123".to_owned()))
    }

    #[test]
    fn switching_servers_restores_only_the_matching_device_secret() {
        let mut state = lobby_state();
        state.load_device_secret_with(|server| {
            assert_eq!(server, "https://voz.exemplo");
            Some("first".into())
        });
        state.change_server();
        state.form.server_url = "https://outro.exemplo".into();
        state.apply_event(UiEvent::AccountReady {
            user_id: "late".into(),
            device_secret: DeviceSecret("late-secret".into()),
            recovery_code: RecoveryCode("late-code".into()),
        });
        assert!(state.take_credential_ops().is_empty());
        state.submit_onboarding();
        assert!(matches!(state.screen, super::Screen::Lobby));
        assert!(state.credentials().device_secret.is_none());
        state.load_device_secret_with(|server| {
            assert_eq!(server, "https://outro.exemplo");
            Some("second".into())
        });
        assert_eq!(state.credentials().device_secret.as_deref(), Some("second"));
        state.change_server();
        state.form.server_url = " https://voz.exemplo ".into();
        state.submit_onboarding();
        assert!(matches!(state.screen, super::Screen::Lobby));
        state.load_device_secret_with(|_| panic!("already cached"));
        assert_eq!(state.credentials().device_secret.as_deref(), Some("first"));
    }

    #[test]
    fn account_ready_saves_device_secret_opens_dialog_and_redacts_debug() {
        let mut state = lobby_state();
        assert!(!state.has_device_secret());

        state.apply_event(UiEvent::AccountReady {
            user_id: "user-1".to_owned(),
            device_secret: DeviceSecret("secret-device-xyz".to_owned()),
            recovery_code: RecoveryCode("ABCD2-EFGH3-JKMN4-PQRST".to_owned()),
        });

        assert!(state.has_device_secret());
        assert_eq!(
            state.take_credential_ops(),
            vec![CredentialOp::StoreDeviceSecret {
                server: "https://voz.exemplo".to_owned(),
                secret: "secret-device-xyz".to_owned(),
            }]
        );
        let dialog = state.account.code_dialog.as_ref().expect("recovery dialog");
        assert!(!dialog.confirmed);
        assert!(!dialog.rotated);
        assert_eq!(dialog.code.0, "ABCD2-EFGH3-JKMN4-PQRST");

        let dump = format!("{:?}", state.account);
        assert!(!dump.contains("ABCD2"));
        assert!(!dump.contains("secret-device-xyz"));

        // Cannot close without checking confirmation.
        state.handle_action(UserAction::ConfirmRecoveryCodeSaved);
        assert!(state.account.code_dialog.is_some());

        // Checking confirmation allows closing and drops the code from memory.
        if let Some(dialog) = &mut state.account.code_dialog {
            dialog.confirmed = true;
        }
        state.handle_action(UserAction::ConfirmRecoveryCodeSaved);
        assert!(state.account.code_dialog.is_none());
    }

    #[test]
    fn onboarding_recovery_validates_and_submits_canonical_code() {
        let mut state = AppState::new(&Settings::default(), None);
        state.form.server_url = "https://voz.exemplo".to_owned();
        state.form.display_name = "Ana".to_owned();
        state.form.invite_code = "convite-123".to_owned();

        state.handle_action(UserAction::ToggleOnboardingRecovery);
        assert!(state.onboarding.recovery_open);

        // Invalid code stays on onboarding with error.
        state.onboarding.recovery_input = "invalido".to_owned();
        assert!(state.handle_action(UserAction::SubmitOnboarding).is_empty());
        assert!(state.onboarding.recovery_error.is_some());
        assert!(matches!(state.screen, Screen::Onboarding));

        // Valid code transitions to lobby and emits RecoverAccount + RefreshRooms.
        state.onboarding.recovery_input = "abcd2-efgh3-jkmn4-pqrst".to_owned();
        let cmds = state.handle_action(UserAction::SubmitOnboarding);
        assert!(matches!(state.screen, Screen::Lobby));
        assert!(cmds.contains(&UiCommand::RecoverAccount {
            code: "ABCD2EFGH3JKMN4PQRST".to_owned(),
        }));
        assert!(state.onboarding.recovery_input.is_empty());
    }

    #[test]
    fn recovery_prompt_banner_and_settings_rotate_flow() {
        let mut state = lobby_state();
        state.apply_event(UiEvent::AccountRecoveryRequired {
            reason: AccountRecoveryReason::DeviceSecretRejected,
        });
        assert_eq!(
            state.account.recovery_prompt,
            Some(AccountRecoveryReason::DeviceSecretRejected)
        );
        assert!(
            recovery_prompt_message(AccountRecoveryReason::DeviceSecretRejected)
                .contains("desvinculado")
        );

        // Invalid code sets error and sends nothing.
        state.account.recovery_input = "curto".to_owned();
        assert!(
            state
                .handle_action(UserAction::SubmitRecoveryCode)
                .is_empty()
        );
        assert!(state.account.error.is_some());

        // Valid code emits RecoverAccount.
        state.account.recovery_input = "ABCD2-EFGH3-JKMN4-PQRST".to_owned();
        assert_eq!(
            state.handle_action(UserAction::SubmitRecoveryCode),
            vec![UiCommand::RecoverAccount {
                code: "ABCD2EFGH3JKMN4PQRST".to_owned(),
            }]
        );
        assert!(state.account.busy);

        // AccountReady clears recovery prompt and opens code dialog.
        state.apply_event(UiEvent::AccountReady {
            user_id: "user-1".to_owned(),
            device_secret: DeviceSecret("new-secret".to_owned()),
            recovery_code: RecoveryCode("WXYZ2-34567-89ABC-DEFGH".to_owned()),
        });
        assert_eq!(state.account.recovery_prompt, None);
        assert!(!state.account.busy);
        assert!(state.account.code_dialog.is_some());

        // Rotate recovery code requires confirmation modal first.
        assert!(
            state
                .handle_action(UserAction::RequestRotateRecoveryCode)
                .is_empty()
        );
        assert_eq!(
            state.settings_confirm,
            Some(SettingsConfirm::RotateRecoveryCode)
        );
        assert_eq!(
            state.handle_action(UserAction::ConfirmSettingsAction),
            vec![UiCommand::RotateRecoveryCode]
        );
        assert_eq!(state.settings_confirm, None);

        state.apply_event(UiEvent::RecoveryCodeRotated {
            recovery_code: RecoveryCode("99999-88888-77777-66666".to_owned()),
        });
        let dialog = state.account.code_dialog.as_ref().expect("rotated dialog");
        assert!(dialog.rotated);
        assert_eq!(dialog.code.0, "99999-88888-77777-66666");
    }
}
