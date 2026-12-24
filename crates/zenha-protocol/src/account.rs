//! Account registration, device authentication, recovery codes and role administration types.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::{ValidationError, check_len};

/// Header of `GET /rooms` (and optionally `POST /rooms/{room}/unlock`) carrying the device secret.
pub const DEVICE_SECRET_HEADER: &str = "x-device-secret";
/// Error text of `POST /account/register` when `client_id` already has a registered account.
pub const ACCOUNT_ALREADY_CLAIMED_ERROR: &str = "account_already_claimed";
/// Error text when the server requires `device_secret` (`ZENHA_REQUIRE_ACCOUNT=1`).
pub const ACCOUNT_REQUIRED_ERROR: &str = "account_required";
/// Error text when the provided `device_secret` is unknown or revoked.
pub const INVALID_DEVICE_SECRET_ERROR: &str = "invalid device secret";
/// Error text when the provided recovery code or ticket is invalid or expired.
pub const INVALID_RECOVERY_CODE_ERROR: &str = "invalid recovery code";

pub const MAX_DEVICE_SECRET_LEN: usize = 128;
/// Number of Crockford Base32 characters in a recovery code (20 * 5 = 100 bits).
pub const RECOVERY_CODE_CHARS: usize = 20;
pub const RECOVERY_CODE_GROUP_LEN: usize = 5;
pub const MAX_RECOVERY_CODE_INPUT_LEN: usize = 64;
/// Lifetime of an administrator-issued single-use recovery ticket (24 hours).
pub const RECOVERY_TICKET_TTL_MS: u64 = 24 * 60 * 60 * 1000;

/// Lifetime of the single-use code that links a browser or another device (10 minutes).
pub const DEVICE_LINK_TTL_MS: u64 = 10 * 60 * 1000;

/// Error text when every room of a room invite expired or changed its password.
pub const INVALID_ROOM_INVITE_ERROR: &str = "invalid room invite";
/// Lifetime of the rooms included in an invite link (7 days).
pub const ROOM_INVITE_TTL_MS: u64 = 7 * 24 * 60 * 60 * 1000;

const CROCKFORD_ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisterAccountRequest {
    pub invite_code: String,
    pub client_id: String,
    pub display_name: String,
}

impl fmt::Debug for RegisterAccountRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RegisterAccountRequest")
            .field("invite_code", &"<redacted>")
            .field("client_id", &self.client_id)
            .field("display_name", &self.display_name)
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoverAccountRequest {
    pub invite_code: String,
    pub code: String,
    pub display_name: String,
}

impl fmt::Debug for RecoverAccountRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RecoverAccountRequest")
            .field("invite_code", &"<redacted>")
            .field("code", &"<redacted>")
            .field("display_name", &self.display_name)
            .finish()
    }
}

/// Response to `POST /account/register` and `POST /account/recover`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountResponse {
    pub user_id: String,
    pub device_secret: String,
    pub recovery_code: String,
}

impl fmt::Debug for AccountResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AccountResponse")
            .field("user_id", &self.user_id)
            .field("device_secret", &"<redacted>")
            .field("recovery_code", &"<redacted>")
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RotateRecoveryCodeRequest {
    pub device_secret: String,
}

impl fmt::Debug for RotateRecoveryCodeRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RotateRecoveryCodeRequest")
            .field("device_secret", &"<redacted>")
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoveryCodeResponse {
    pub recovery_code: String,
}

impl fmt::Debug for RecoveryCodeResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RecoveryCodeResponse")
            .field("recovery_code", &"<redacted>")
            .finish()
    }
}

/// Body of `POST /account/device-link`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceLinkRequest {
    pub device_secret: String,
}

impl fmt::Debug for DeviceLinkRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DeviceLinkRequest")
            .field("device_secret", &"<redacted>")
            .finish()
    }
}

/// Body of `POST /room-invites`: private rooms, of which the account is a member, to add to an invite.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomInviteRequest {
    pub device_secret: String,
    pub rooms: Vec<String>,
}

impl fmt::Debug for RoomInviteRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RoomInviteRequest")
            .field("device_secret", &"<redacted>")
            .field("rooms", &self.rooms)
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomInviteResponse {
    pub code: String,
}

impl fmt::Debug for RoomInviteResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RoomInviteResponse")
            .field("code", &"<redacted>")
            .finish()
    }
}

/// Body of `POST /room-invites/accept`: makes the account a member of the rooms in `code`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcceptRoomInviteRequest {
    pub invite_code: String,
    pub device_secret: String,
    pub code: String,
}

impl fmt::Debug for AcceptRoomInviteRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AcceptRoomInviteRequest")
            .field("invite_code", &"<redacted>")
            .field("device_secret", &"<redacted>")
            .field("code", &"<redacted>")
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AcceptRoomInviteResponse {
    pub rooms: Vec<String>,
}

/// Body of `POST /account/link`, sent by the device being linked.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkDeviceRequest {
    pub invite_code: String,
    pub code: String,
}

impl fmt::Debug for LinkDeviceRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LinkDeviceRequest")
            .field("invite_code", &"<redacted>")
            .field("code", &"<redacted>")
            .finish()
    }
}

/// Response to `POST /account/link`. The account keeps its recovery code.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkDeviceResponse {
    pub user_id: String,
    pub device_secret: String,
    pub display_name: String,
}

impl fmt::Debug for LinkDeviceResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LinkDeviceResponse")
            .field("user_id", &self.user_id)
            .field("device_secret", &"<redacted>")
            .field("display_name", &self.display_name)
            .finish()
    }
}

/// Response to `POST /admin/users/{user_id}/recovery-ticket` and `POST /account/device-link`;
/// `code` is shown only once.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoveryTicketResponse {
    pub code: String,
    pub expires_at_unix_ms: u64,
}

impl fmt::Debug for RecoveryTicketResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RecoveryTicketResponse")
            .field("code", &"<redacted>")
            .field("expires_at_unix_ms", &self.expires_at_unix_ms)
            .finish()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminUser {
    pub user_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub last_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used_unix_ms: Option<u64>,
    pub device_count: usize,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_admin: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moderated_rooms: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub member_rooms: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminUsersResponse {
    pub users: Vec<AdminUser>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomUsersResponse {
    pub user_ids: Vec<String>,
}

/// Device secret: 1 to 128 URL-safe base64 characters.
pub fn validate_device_secret(secret: &str) -> Result<(), ValidationError> {
    check_len(secret, MAX_DEVICE_SECRET_LEN)?;
    let allowed = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    if !secret.chars().all(allowed) {
        return Err(ValidationError::InvalidCharacter);
    }
    Ok(())
}

/// Normalizes a Crockford Base32 recovery code or ticket to 20 uppercase canonical characters.
///
/// Accepts hyphens, spaces and lowercase letters, and folds `O` to `0` and `I`/`L` to `1`.
pub fn normalize_recovery_code(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.len() > MAX_RECOVERY_CODE_INPUT_LEN {
        return None;
    }
    let mut out = String::with_capacity(RECOVERY_CODE_CHARS);
    for ch in trimmed.chars() {
        if ch == '-' || ch == ' ' {
            continue;
        }
        if !ch.is_ascii_alphanumeric() {
            return None;
        }
        let mapped = match ch.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            'U' => return None,
            other => other,
        };
        out.push(mapped);
        if out.len() > RECOVERY_CODE_CHARS {
            return None;
        }
    }
    (out.len() == RECOVERY_CODE_CHARS).then_some(out)
}

/// Formats a canonical 20-character Crockford Base32 code as `XXXXX-XXXXX-XXXXX-XXXXX`.
pub fn format_recovery_code(canonical: &str) -> Option<String> {
    let bytes = canonical.as_bytes();
    if bytes.len() != RECOVERY_CODE_CHARS || !bytes.iter().all(|b| CROCKFORD_ALPHABET.contains(b)) {
        return None;
    }
    let mut out = String::with_capacity(RECOVERY_CODE_CHARS + 3);
    for (idx, chunk) in bytes
        .as_chunks::<RECOVERY_CODE_GROUP_LEN>()
        .0
        .iter()
        .enumerate()
    {
        if idx > 0 {
            out.push('-');
        }
        for &b in chunk {
            out.push(char::from(b));
        }
    }
    Some(out)
}

#[derive(Serialize, Deserialize)]
pub struct DevicesRequest {
    pub device_secret: String,
    pub cached_code: Option<String>,
    pub unlink: Option<String>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkedDevice {
    pub id: String,
    pub current: bool,
    pub last_name: String,
    pub last_used_unix_ms: u64,
}
#[derive(Serialize, Deserialize)]
pub struct DevicesResponse {
    pub devices: Vec<LinkedDevice>,
    pub code_valid: bool,
    pub new_code: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_link_types_round_trip_and_redact_secrets() {
        let ask = DeviceLinkRequest {
            device_secret: "super-secret".to_owned(),
        };
        let link = LinkDeviceRequest {
            invite_code: "super-secret".to_owned(),
            code: "ABCDE-FGHJK-MNPQR-STVWX".to_owned(),
        };
        let done = LinkDeviceResponse {
            user_id: "user-ana".to_owned(),
            device_secret: "super-secret".to_owned(),
            display_name: "Ana".to_owned(),
        };
        let json = serde_json::to_string(&(&ask, &link, &done)).unwrap();
        let back: (DeviceLinkRequest, LinkDeviceRequest, LinkDeviceResponse) =
            serde_json::from_str(&json).unwrap();
        let dbg = format!("{back:?}");
        assert_eq!(back, (ask, link, done));
        assert!(!dbg.contains("super-secret"));
        assert!(!dbg.contains("ABCDE"));
    }

    #[test]
    fn account_types_round_trip_and_redact_secrets() {
        let reg = RegisterAccountRequest {
            invite_code: "secret-invite".to_owned(),
            client_id: "user-ana".to_owned(),
            display_name: "Ana".to_owned(),
        };
        let json = serde_json::to_string(&reg).unwrap();
        assert_eq!(
            serde_json::from_str::<RegisterAccountRequest>(&json).unwrap(),
            reg
        );
        let dbg = format!("{reg:?}");
        assert!(!dbg.contains("secret-invite"));
        assert!(dbg.contains("user-ana"));

        let rec = RecoverAccountRequest {
            invite_code: "secret-invite".to_owned(),
            code: "ABCDE-FGHJK-MNPQR-STVWX".to_owned(),
            display_name: "Ana".to_owned(),
        };
        let json = serde_json::to_string(&rec).unwrap();
        assert_eq!(
            serde_json::from_str::<RecoverAccountRequest>(&json).unwrap(),
            rec
        );
        let dbg = format!("{rec:?}");
        assert!(!dbg.contains("secret-invite"));
        assert!(!dbg.contains("ABCDE"));

        let resp = AccountResponse {
            user_id: "user-ana".to_owned(),
            device_secret: "super-secret-device-key".to_owned(),
            recovery_code: "ABCDE-FGHJK-MNPQR-STVWX".to_owned(),
        };
        let json = serde_json::to_string(&resp).unwrap();
        assert_eq!(
            serde_json::from_str::<AccountResponse>(&json).unwrap(),
            resp
        );
        let dbg = format!("{resp:?}");
        assert!(!dbg.contains("super-secret-device-key"));
        assert!(!dbg.contains("ABCDE"));
        assert!(dbg.contains("user-ana"));

        let rot = RotateRecoveryCodeRequest {
            device_secret: "super-secret-device-key".to_owned(),
        };
        let json = serde_json::to_string(&rot).unwrap();
        assert_eq!(
            serde_json::from_str::<RotateRecoveryCodeRequest>(&json).unwrap(),
            rot
        );
        assert!(!format!("{rot:?}").contains("super-secret-device-key"));

        let code_resp = RecoveryCodeResponse {
            recovery_code: "12345-67890-ABCDE-FGHJK".to_owned(),
        };
        let json = serde_json::to_string(&code_resp).unwrap();
        assert_eq!(
            serde_json::from_str::<RecoveryCodeResponse>(&json).unwrap(),
            code_resp
        );
        assert!(!format!("{code_resp:?}").contains("12345"));

        let ticket = RecoveryTicketResponse {
            code: "98765-43210-ZYXWV-TSRQP".to_owned(),
            expires_at_unix_ms: 1_800_000_000_000,
        };
        let json = serde_json::to_string(&ticket).unwrap();
        assert_eq!(
            serde_json::from_str::<RecoveryTicketResponse>(&json).unwrap(),
            ticket
        );
        let dbg = format!("{ticket:?}");
        assert!(!dbg.contains("98765"));
        assert!(dbg.contains("1800000000000"));
    }

    #[test]
    fn admin_user_and_room_users_round_trip_through_json() {
        let users = AdminUsersResponse {
            users: vec![
                AdminUser {
                    user_id: "ana".to_owned(),
                    last_name: "Ana".to_owned(),
                    last_used_unix_ms: Some(1_700_000_000_000),
                    device_count: 2,
                    is_admin: true,
                    moderated_rooms: vec!["geral".to_owned()],
                    member_rooms: vec!["vip".to_owned()],
                },
                AdminUser {
                    user_id: "migrated".to_owned(),
                    ..AdminUser::default()
                },
            ],
        };
        let json = serde_json::to_string(&users).unwrap();
        assert_eq!(
            serde_json::from_str::<AdminUsersResponse>(&json).unwrap(),
            users
        );

        let room_users = RoomUsersResponse {
            user_ids: vec!["ana".to_owned(), "bia".to_owned()],
        };
        let json = serde_json::to_string(&room_users).unwrap();
        assert_eq!(
            serde_json::from_str::<RoomUsersResponse>(&json).unwrap(),
            room_users
        );
    }

    #[test]
    fn room_invite_types_round_trip_and_hide_secrets() {
        let create = RoomInviteRequest {
            device_secret: "segredo-disp".to_owned(),
            rooms: vec!["vip".to_owned()],
        };
        let json = serde_json::to_string(&create).unwrap();
        assert_eq!(
            serde_json::from_str::<RoomInviteRequest>(&json).unwrap(),
            create
        );
        let created = RoomInviteResponse {
            code: "codigo-secreto".to_owned(),
        };
        let json = serde_json::to_string(&created).unwrap();
        assert_eq!(
            serde_json::from_str::<RoomInviteResponse>(&json).unwrap(),
            created
        );
        let accept = AcceptRoomInviteRequest {
            invite_code: "convite-secreto".to_owned(),
            device_secret: "segredo-disp".to_owned(),
            code: "codigo-secreto".to_owned(),
        };
        let json = serde_json::to_string(&accept).unwrap();
        assert_eq!(
            serde_json::from_str::<AcceptRoomInviteRequest>(&json).unwrap(),
            accept
        );
        let accepted = AcceptRoomInviteResponse {
            rooms: vec!["vip".to_owned()],
        };
        let json = serde_json::to_string(&accepted).unwrap();
        assert_eq!(
            serde_json::from_str::<AcceptRoomInviteResponse>(&json).unwrap(),
            accepted
        );
        let dbg = format!("{create:?}{created:?}{accept:?}");
        assert!(!dbg.contains("secreto") && !dbg.contains("segredo"));
    }

    #[test]
    fn recovery_code_normalization_and_formatting() {
        assert_eq!(
            normalize_recovery_code("ABCDE-FGHJK-MNPQR-STVWX").as_deref(),
            Some("ABCDEFGHJKMNPQRSTVWX")
        );
        assert_eq!(
            normalize_recovery_code("abcdefghjkmnpqrstvwx").as_deref(),
            Some("ABCDEFGHJKMNPQRSTVWX")
        );
        assert_eq!(
            normalize_recovery_code("  abcde fghjk-mnpqr-stvwx \n").as_deref(),
            Some("ABCDEFGHJKMNPQRSTVWX")
        );
        // Crockford folding: O -> 0, I/L -> 1.
        assert_eq!(
            normalize_recovery_code("oOiIl-00000-00000-00000").as_deref(),
            Some("00111000000000000000")
        );
        assert_eq!(
            format_recovery_code("ABCDEFGHJKMNPQRSTVWX").as_deref(),
            Some("ABCDE-FGHJK-MNPQR-STVWX")
        );
        assert_eq!(format_recovery_code("short"), None);
        assert_eq!(format_recovery_code("UUUUUUUUUUUUUUUUUUUU"), None);

        for bad in [
            "",
            "ABCDE-FGHJK-MNPQR-STVW",
            "ABCDE-FGHJK-MNPQR-STVWXY",
            "UBCDE-FGHJK-MNPQR-STVWX",
            "ABCDE-FGHJK-MNPQR-STVW!",
            "ABCDE\nFGHJK-MNPQR-STVWX",
            &"A".repeat(MAX_RECOVERY_CODE_INPUT_LEN + 1),
        ] {
            assert_eq!(normalize_recovery_code(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn device_secret_validation() {
        assert_eq!(validate_device_secret("abcXYZ012-_"), Ok(()));
        assert_eq!(validate_device_secret(""), Err(ValidationError::Empty));
        assert_eq!(
            validate_device_secret(&"a".repeat(MAX_DEVICE_SECRET_LEN + 1)),
            Err(ValidationError::TooLong {
                max: MAX_DEVICE_SECRET_LEN
            })
        );
        assert_eq!(
            validate_device_secret("bad secret"),
            Err(ValidationError::InvalidCharacter)
        );
    }
}
