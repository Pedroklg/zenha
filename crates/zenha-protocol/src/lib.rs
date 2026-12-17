//! Types exchanged between `zenha-client` and `zenha-server`.
//!
//! This crate does no I/O and does not depend on an async runtime.

use std::fmt;

use serde::{Deserialize, Serialize};

mod account;
mod p2p;
mod report;
mod webhook;

pub use account::*;
pub use p2p::*;
pub use report::*;
pub use webhook::*;

pub(crate) fn deserialize_null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    T: Default + Deserialize<'de>,
    D: serde::Deserializer<'de>,
{
    Ok(Option::deserialize(deserializer)?.unwrap_or_default())
}

pub const MAX_DISPLAY_NAME_LEN: usize = 32;
pub const MAX_ROOM_NAME_LEN: usize = 32;
pub const MAX_ROOM_TITLE_LEN: usize = 64;
pub const MAX_ROOMS_COUNT: usize = 50;
pub const MAX_CLIENT_ID_LEN: usize = 64;
pub const MAX_CHAT_MESSAGE_LEN: usize = 2000;
pub const MAX_FILE_BYTES: u64 = 50 * 1024 * 1024;
pub const MAX_FILE_NAME_LEN: usize = 120;
pub const MAX_CHAT_ID_LEN: usize = 64;
pub const CHAT_HISTORY_PAGE: usize = 100;
pub const MIN_INVITE_CODE_LEN: usize = 8;
pub const MAX_INVITE_CODE_LEN: usize = 128;
pub const MAX_ROOM_PASSWORD_LEN: usize = 128;
/// Header of `GET /rooms` with the keys of locked rooms: `room=key,room=key`.
pub const ROOM_KEYS_HEADER: &str = "x-room-keys";
/// Error text of `POST /token` when the room has a password and the key is missing or invalid.
pub const ROOM_LOCKED_ERROR: &str = "room_locked";

pub const ADMIN_STOP_SHARE_TOPIC: &str = "admin.stop_share";
pub const ADMIN_MOVE_TOPIC: &str = "admin.move";
pub const ADMIN_CHAT_DELETE_TOPIC: &str = "admin.chat_delete";
pub const ROOMS_CHANGED_TOPIC: &str = "rooms.changed";
pub const AVATAR_ATTR: &str = "zenha.avatar";
/// `"1"` while the participant has the headphones off; any other value means on.
pub const DEAFENED_ATTR: &str = "zenha.deafened";
pub const AVATAR_SIZE_PX: u32 = 128;
pub const MAX_AVATAR_UPLOAD_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_AVATAR_VERSION_LEN: usize = 32;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenRequest {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub client_id: String,
    pub display_name: String,
    pub room: String,
    pub invite_code: String,
    /// Access key of the room or its parent room, required when the room has a password.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room_key: Option<String>,
    /// Secret proving ownership of a registered device; overrides `client_id` when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_secret: Option<String>,
}

impl fmt::Debug for TokenRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TokenRequest")
            .field("client_id", &self.client_id)
            .field("display_name", &self.display_name)
            .field("room", &self.room)
            .field("invite_code", &"<redacted>")
            .field("room_key", &self.room_key.as_ref().map(|_| "<redacted>"))
            .field(
                "device_secret",
                &self.device_secret.as_ref().map(|_| "<redacted>"),
            )
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenResponse {
    pub token: String,
    pub livekit_url: String,
}

impl fmt::Debug for TokenResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TokenResponse")
            .field("token", &"<redacted>")
            .field("livekit_url", &self.livekit_url)
            .finish()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomSummary {
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub title: String,
    /// Empty in a locked room without a valid key; the count stays in `participant_count`.
    pub participants: Vec<String>,
    #[serde(default)]
    pub participant_count: usize,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unlocked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// Microphone and headphones of each entry of `participants`, same order.
    /// Empty when nobody has either off, and from servers older than 0.1.20.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub voice: Vec<VoiceState>,
    /// Participant identities matching `participants`, same order.
    /// Populated only for authenticated admins; empty for regular users and older servers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub identities: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoiceState {
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub muted: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deafened: bool,
}

pub fn deafened_attribute(deafened: bool) -> &'static str {
    if deafened { "1" } else { "0" }
}

pub fn parse_deafened_attribute(raw: &str) -> bool {
    raw.trim() == "1"
}

impl RoomSummary {
    pub fn voice_of(&self, index: usize) -> VoiceState {
        self.voice.get(index).copied().unwrap_or_default()
    }

    pub fn identity_of(&self, index: usize) -> Option<&str> {
        self.identities
            .get(index)
            .map(String::as_str)
            .filter(|id| !id.is_empty())
    }

    pub fn occupant_count(&self) -> usize {
        self.participant_count.max(self.participants.len())
    }

    /// Room with a password that this client has not unlocked yet.
    pub fn needs_password(&self) -> bool {
        self.locked && !self.unlocked
    }

    /// Display name of the room, using the technical identifier as fallback for old payloads.
    pub fn display_title(&self) -> &str {
        if self.title.is_empty() {
            &self.name
        } else {
            &self.title
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomsResponse {
    pub rooms: Vec<RoomSummary>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorResponse {
    pub error: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub id: String,
    pub sender: String,
    pub sent_at_unix_ms: u64,
    pub text: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub saved: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SaveChatRequest {
    pub id: String,
    pub text: String,
    pub sent_at_unix_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedChatMessage {
    pub message: ChatMessage,
    pub sender_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatHistoryResponse {
    pub messages: Vec<SavedChatMessage>,
    pub has_more: bool,
    /// Integration posts of the last 12 hours, oldest first; only on the first page.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub webhook_posts: Vec<WebhookPost>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatDeleted {
    pub id: String,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminLoginRequest {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub password: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub client_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_secret: Option<String>,
}

impl fmt::Debug for AdminLoginRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AdminLoginRequest")
            .field("client_id", &self.client_id)
            .field("password", &"<redacted>")
            .field(
                "device_secret",
                &self.device_secret.as_ref().map(|_| "<redacted>"),
            )
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminLoginResponse {
    pub token: String,
    /// Token expiry in seconds since the Unix epoch (same as the JWT `exp` claim).
    pub expires_at: u64,
    /// True for global administrators; false for room-only moderators.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_admin: bool,
    /// Rooms this user moderates (empty for global admins or legacy servers).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub moderated_rooms: Vec<String>,
}

impl fmt::Debug for AdminLoginResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AdminLoginResponse")
            .field("expires_at", &self.expires_at)
            .field("is_admin", &self.is_admin)
            .field("moderated_rooms", &self.moderated_rooms)
            .field("token", &"<redacted>")
            .finish()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminRoom {
    pub id: String,
    pub title: String,
    pub position: usize,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateRoomRequest {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
}

impl fmt::Debug for CreateRoomRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CreateRoomRequest")
            .field("title", &self.title)
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .field("parent", &self.parent)
            .finish()
    }
}

/// Absent fields are left as they are. Empty `password` and `parent` (`""`) clear the password and the parent room.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateRoomRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub position: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
}

impl fmt::Debug for UpdateRoomRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UpdateRoomRequest")
            .field("title", &self.title)
            .field("position", &self.position)
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .field("parent", &self.parent)
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnlockRoomRequest {
    pub invite_code: String,
    pub password: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_secret: Option<String>,
}

impl fmt::Debug for UnlockRoomRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UnlockRoomRequest")
            .field("invite_code", &"<redacted>")
            .field("password", &"<redacted>")
            .field(
                "device_secret",
                &self.device_secret.as_ref().map(|_| "<redacted>"),
            )
            .finish()
    }
}

/// `room` is the room that owns the password that matched: the requested one or its parent.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnlockRoomResponse {
    pub room: String,
    pub room_key: String,
}

impl fmt::Debug for UnlockRoomResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UnlockRoomResponse")
            .field("room", &self.room)
            .field("room_key", &"<redacted>")
            .finish()
    }
}

/// Builds the value of the `x-room-keys` header.
pub fn encode_room_keys<'a>(keys: impl IntoIterator<Item = (&'a str, &'a str)>) -> String {
    keys.into_iter()
        .map(|(room, key)| format!("{room}={key}"))
        .collect::<Vec<_>>()
        .join(",")
}

/// Reads the `x-room-keys` header, ignoring malformed pairs.
pub fn parse_room_keys(raw: &str) -> Vec<(String, String)> {
    raw.split(',')
        .filter_map(|pair| pair.trim().split_once('='))
        .filter(|(room, key)| validate_room_name(room).is_ok() && !key.is_empty())
        .map(|(room, key)| (room.to_owned(), key.to_owned()))
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoveParticipantRequest {
    pub to_room: String,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateInviteRequest {
    pub new_code: String,
}

impl fmt::Debug for UpdateInviteRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UpdateInviteRequest")
            .field("new_code", &"<redacted>")
            .finish()
    }
}

/// Server command on topic `admin.stop_share` for the client to end screen capture and sharing.
///
/// Security: the client must only accept messages on this topic when they come from the server (no
/// sender participant), never from another participant.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminStopShare {}

/// Server command on topic `admin.move` for the client to switch rooms.
///
/// Security: the client must only accept messages on this topic when they come from the server (no
/// sender participant), never from another participant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminMove {
    pub to_room: String,
    /// Key of the destination room when it has a password, so the moved user joins without typing it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unlock: Option<UnlockRoomResponse>,
}

/// Server command on topic `admin.chat_delete` telling the room that a saved message was removed.
///
/// Security: the client must only accept messages on this topic when they come from the server (no
/// sender participant), never from another participant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdminChatDelete {
    pub id: String,
}

/// Server notice on topic `rooms.changed` that the room list or order changed.
///
/// Security: the client must only accept messages on this topic when they come from the server (no
/// sender participant), never from another participant.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoomsChanged {}

/// Server response to uploading a profile picture with `PUT /avatar`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AvatarUploadResponse {
    pub version: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ValidationError {
    #[error("value is empty")]
    Empty,
    #[error("value is longer than {max} characters")]
    TooLong { max: usize },
    #[error("value contains a character that is not allowed")]
    InvalidCharacter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum InviteCodeError {
    #[error("invite code is empty")]
    Empty,
    #[error("invite code must be at least {min} characters")]
    TooShort { min: usize },
    #[error("invite code is longer than {max} characters")]
    TooLong { max: usize },
    #[error("invite code contains a character that is not allowed")]
    InvalidCharacter,
}

/// Display name: 1 to 32 characters after trimming, no control characters.
pub fn validate_display_name(name: &str) -> Result<(), ValidationError> {
    validate_trimmed_text(name, MAX_DISPLAY_NAME_LEN)
}

/// Room display title: 1 to 64 characters after trimming, no control characters.
pub fn validate_room_title(title: &str) -> Result<(), ValidationError> {
    validate_trimmed_text(title, MAX_ROOM_TITLE_LEN)
}

fn validate_trimmed_text(value: &str, max: usize) -> Result<(), ValidationError> {
    let trimmed = value.trim();
    check_len(trimmed, max)?;
    if trimmed.chars().any(char::is_control) {
        return Err(ValidationError::InvalidCharacter);
    }
    Ok(())
}

/// Room password: 1 to 128 characters, not only whitespace, no control characters.
pub fn validate_room_password(password: &str) -> Result<(), ValidationError> {
    check_len(password, MAX_ROOM_PASSWORD_LEN)?;
    if password.trim().is_empty() {
        return Err(ValidationError::Empty);
    }
    if password.chars().any(char::is_control) {
        return Err(ValidationError::InvalidCharacter);
    }
    Ok(())
}

/// Invite code: 8 to 128 characters, non-empty after trimming, no control characters.
pub fn validate_invite_code(code: &str) -> Result<(), InviteCodeError> {
    if code.trim().is_empty() {
        return Err(InviteCodeError::Empty);
    }
    if code.chars().any(char::is_control) {
        return Err(InviteCodeError::InvalidCharacter);
    }
    let len = code.chars().count();
    if len < MIN_INVITE_CODE_LEN {
        return Err(InviteCodeError::TooShort {
            min: MIN_INVITE_CODE_LEN,
        });
    }
    if len > MAX_INVITE_CODE_LEN {
        return Err(InviteCodeError::TooLong {
            max: MAX_INVITE_CODE_LEN,
        });
    }
    Ok(())
}

/// Room name: 1 to 32 characters among `a-z`, `0-9`, `-` and `_`.
pub fn validate_room_name(room: &str) -> Result<(), ValidationError> {
    check_len(room, MAX_ROOM_NAME_LEN)?;
    let allowed = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_';
    if !room.chars().all(allowed) {
        return Err(ValidationError::InvalidCharacter);
    }
    Ok(())
}

/// Client identifier: 1 to 64 characters among `a-z`, `0-9` and `-`.
pub fn validate_client_id(id: &str) -> Result<(), ValidationError> {
    check_len(id, MAX_CLIENT_ID_LEN)?;
    let allowed = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    if !id.chars().all(allowed) {
        return Err(ValidationError::InvalidCharacter);
    }
    Ok(())
}

/// Chat text: non-empty after trimming and up to 2000 characters.
pub fn validate_chat_text(text: &str) -> Result<(), ValidationError> {
    check_len(text.trim(), MAX_CHAT_MESSAGE_LEN)
}

/// Profile picture version: 1 to 32 ASCII characters safe for URLs and file names.
pub fn validate_avatar_version(version: &str) -> Result<(), ValidationError> {
    check_len(version, MAX_AVATAR_VERSION_LEN)?;
    let allowed = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_';
    if !version.chars().all(allowed) {
        return Err(ValidationError::InvalidCharacter);
    }
    Ok(())
}

/// Parses the `zenha.avatar` attribute, treating empty or invalid as no picture.
pub fn parse_avatar_attribute(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    validate_avatar_version(trimmed)
        .ok()
        .map(|()| trimmed.to_owned())
}

fn check_len(value: &str, max: usize) -> Result<(), ValidationError> {
    match value.chars().count() {
        0 => Err(ValidationError::Empty),
        len if len > max => Err(ValidationError::TooLong { max }),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_request_round_trips_through_json() {
        let request = TokenRequest {
            client_id: "0123456789abcdef0123456789abcdef".to_owned(),
            display_name: "pedro".to_owned(),
            room: "geral".to_owned(),
            invite_code: "codigo".to_owned(),
            room_key: Some("abc".to_owned()),
            device_secret: Some("dev-secret-1".to_owned()),
        };
        let json = serde_json::to_string(&request).unwrap();
        let parsed: TokenRequest = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, request);

        let without_client = r#"{"display_name":"pedro","room":"geral","invite_code":"codigo","device_secret":"dev"}"#;
        let parsed: TokenRequest = serde_json::from_str(without_client).unwrap();
        assert_eq!(parsed.client_id, "");
        assert_eq!(parsed.device_secret.as_deref(), Some("dev"));
    }

    #[test]
    fn chat_message_round_trips_through_json() {
        let message = ChatMessage {
            id: "1".to_owned(),
            sender: "pedro".to_owned(),
            sent_at_unix_ms: 1_700_000_000_000,
            text: "olá".to_owned(),
            saved: false,
        };
        let json = serde_json::to_string(&message).unwrap();
        let parsed: ChatMessage = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, message);
    }

    #[test]
    fn unsaved_chat_message_omits_the_flag_and_old_payloads_still_parse() {
        let json = r#"{"id":"1","sender":"ana","sent_at_unix_ms":5,"text":"oi"}"#;
        let parsed: ChatMessage = serde_json::from_str(json).unwrap();
        assert!(!parsed.saved);
        assert!(!serde_json::to_string(&parsed).unwrap().contains("saved"));
    }

    #[test]
    fn chat_history_types_round_trip_through_json() {
        let history = ChatHistoryResponse {
            messages: vec![SavedChatMessage {
                message: ChatMessage {
                    id: "a-1".to_owned(),
                    sender: "Ana".to_owned(),
                    sent_at_unix_ms: 7,
                    text: "fica salvo".to_owned(),
                    saved: true,
                },
                sender_id: "0123".to_owned(),
            }],
            has_more: true,
            webhook_posts: Vec::new(),
        };
        let json = serde_json::to_string(&history).unwrap();
        assert!(!json.contains("webhook_posts"));
        assert_eq!(
            serde_json::from_str::<ChatHistoryResponse>(&json).unwrap(),
            history
        );

        let request = SaveChatRequest {
            id: "a-1".to_owned(),
            text: "fica salvo".to_owned(),
            sent_at_unix_ms: 7,
        };
        let json = serde_json::to_string(&request).unwrap();
        assert_eq!(
            serde_json::from_str::<SaveChatRequest>(&json).unwrap(),
            request
        );

        let deleted = ChatDeleted {
            id: "a-1".to_owned(),
        };
        let json = serde_json::to_string(&deleted).unwrap();
        assert_eq!(serde_json::from_str::<ChatDeleted>(&json).unwrap(), deleted);
    }

    #[test]
    fn display_name_rules() {
        assert_eq!(validate_display_name("Pedro"), Ok(()));
        assert_eq!(validate_display_name("   "), Err(ValidationError::Empty));
        assert_eq!(
            validate_display_name(&"a".repeat(33)),
            Err(ValidationError::TooLong {
                max: MAX_DISPLAY_NAME_LEN
            })
        );
        assert_eq!(
            validate_display_name("a\nb"),
            Err(ValidationError::InvalidCharacter)
        );
    }

    #[test]
    fn room_name_rules() {
        assert_eq!(validate_room_name("geral-2"), Ok(()));
        assert_eq!(validate_room_name(""), Err(ValidationError::Empty));
        assert_eq!(
            validate_room_name("Geral"),
            Err(ValidationError::InvalidCharacter)
        );
        assert_eq!(
            validate_room_name("a b"),
            Err(ValidationError::InvalidCharacter)
        );
    }

    #[test]
    fn client_id_rules() {
        assert_eq!(validate_client_id("a"), Ok(()));
        assert_eq!(validate_client_id("bot-1-abc09"), Ok(()));
        assert_eq!(validate_client_id(&"a".repeat(64)), Ok(()));
        assert_eq!(validate_client_id(""), Err(ValidationError::Empty));
        assert_eq!(
            validate_client_id(&"a".repeat(65)),
            Err(ValidationError::TooLong {
                max: MAX_CLIENT_ID_LEN
            })
        );
        for bad in ["Bot", "bot_1", "bot 1", "bot\n", "hé"] {
            assert_eq!(
                validate_client_id(bad),
                Err(ValidationError::InvalidCharacter),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn file_limits() {
        assert_eq!(MAX_FILE_BYTES, 52_428_800);
        assert_eq!(MAX_FILE_NAME_LEN, 120);
    }

    #[test]
    fn chat_text_rules() {
        assert_eq!(validate_chat_text("oi"), Ok(()));
        assert_eq!(validate_chat_text("  \n "), Err(ValidationError::Empty));
        assert_eq!(
            validate_chat_text(&"é".repeat(2001)),
            Err(ValidationError::TooLong {
                max: MAX_CHAT_MESSAGE_LEN
            })
        );
    }

    #[test]
    fn room_summary_voice_round_trips_and_defaults_per_occupant() {
        let summary = RoomSummary {
            name: "geral".to_owned(),
            participants: vec!["ana".to_owned(), "bia".to_owned()],
            voice: vec![
                VoiceState::default(),
                VoiceState {
                    muted: true,
                    deafened: true,
                },
            ],
            ..RoomSummary::default()
        };
        let json = serde_json::to_string(&summary).unwrap();
        assert!(json.contains(r#""voice":[{},{"muted":true,"deafened":true}]"#));
        assert_eq!(serde_json::from_str::<RoomSummary>(&json).unwrap(), summary);
        assert_eq!(summary.voice_of(0), VoiceState::default());
        assert!(summary.voice_of(1).deafened);
        assert_eq!(summary.voice_of(5), VoiceState::default());
        assert!(parse_deafened_attribute(deafened_attribute(true)));
        assert!(!parse_deafened_attribute(deafened_attribute(false)));
        assert!(!parse_deafened_attribute(""));
    }

    #[test]
    fn room_summary_identities_round_trip_and_stay_backward_compatible() {
        let legacy = r#"{"name":"geral","participants":["ana"]}"#;
        let parsed_legacy: RoomSummary = serde_json::from_str(legacy).unwrap();
        assert!(parsed_legacy.identities.is_empty());
        assert!(
            !serde_json::to_string(&parsed_legacy)
                .unwrap()
                .contains("identities")
        );

        let with_ids = RoomSummary {
            name: "geral".to_owned(),
            participants: vec!["Ana".to_owned(), "Bia".to_owned()],
            identities: vec!["id-ana".to_owned(), "id-bia".to_owned()],
            ..RoomSummary::default()
        };
        let json = serde_json::to_string(&with_ids).unwrap();
        assert!(json.contains(r#""identities":["id-ana","id-bia"]"#));
        assert_eq!(
            serde_json::from_str::<RoomSummary>(&json).unwrap(),
            with_ids
        );
        assert_eq!(with_ids.identity_of(0), Some("id-ana"));
        assert_eq!(with_ids.identity_of(1), Some("id-bia"));
        assert_eq!(with_ids.identity_of(2), None);

        let without_ids = RoomSummary {
            identities: Vec::new(),
            ..with_ids
        };
        let plain_json = serde_json::to_string(&without_ids).unwrap();
        assert!(!plain_json.contains("identities"));
        assert_eq!(
            serde_json::from_str::<RoomSummary>(&plain_json).unwrap(),
            without_ids
        );
        assert_eq!(without_ids.identity_of(0), None);
    }

    #[test]
    fn room_summary_is_backward_compatible_with_missing_title() {
        let legacy = r#"{"name":"geral","participants":["ana"]}"#;
        let parsed: RoomSummary = serde_json::from_str(legacy).unwrap();
        assert_eq!(
            parsed,
            RoomSummary {
                name: "geral".to_owned(),
                participants: vec!["ana".to_owned()],
                ..RoomSummary::default()
            }
        );
        assert_eq!(parsed.occupant_count(), 1);
        assert!(!parsed.needs_password());
        assert_eq!(parsed.display_title(), "geral");
        assert!(!serde_json::to_string(&parsed).unwrap().contains("title"));

        let with_title = RoomSummary {
            name: "geral".to_owned(),
            title: "Sala Geral".to_owned(),
            participants: vec!["ana".to_owned()],
            ..RoomSummary::default()
        };
        assert_eq!(with_title.display_title(), "Sala Geral");
        let json = serde_json::to_string(&with_title).unwrap();
        assert_eq!(
            serde_json::from_str::<RoomSummary>(&json).unwrap(),
            with_title
        );
    }

    #[test]
    fn admin_http_types_round_trip_through_json_and_redact_secrets() {
        let login = AdminLoginRequest {
            password: "secret-password".to_owned(),
            client_id: "client-admin".to_owned(),
            device_secret: Some("secret-device-token".to_owned()),
        };
        let login_json = serde_json::to_string(&login).unwrap();
        assert_eq!(
            serde_json::from_str::<AdminLoginRequest>(&login_json).unwrap(),
            login
        );
        let login_dbg = format!("{login:?}");
        assert!(!login_dbg.contains("secret-password"));
        assert!(!login_dbg.contains("secret-device-token"));

        let mod_login: AdminLoginRequest =
            serde_json::from_str(r#"{"device_secret":"mod-dev"}"#).unwrap();
        assert!(mod_login.password.is_empty());
        assert!(mod_login.client_id.is_empty());
        assert_eq!(mod_login.device_secret.as_deref(), Some("mod-dev"));

        let login_res = AdminLoginResponse {
            token: "jwt-token-secret".to_owned(),
            expires_at: 1_800_000_000,
            is_admin: true,
            moderated_rooms: vec!["geral".to_owned()],
        };
        let login_res_json = serde_json::to_string(&login_res).unwrap();
        assert_eq!(
            serde_json::from_str::<AdminLoginResponse>(&login_res_json).unwrap(),
            login_res
        );
        let login_res_dbg = format!("{login_res:?}");
        assert!(!login_res_dbg.contains("jwt-token-secret"));
        assert!(login_res_dbg.contains("is_admin: true"));
        assert!(login_res_dbg.contains("geral"));

        let legacy_login_res: AdminLoginResponse =
            serde_json::from_str(r#"{"token":"old-jwt","expires_at":123}"#).unwrap();
        assert!(!legacy_login_res.is_admin);
        assert!(legacy_login_res.moderated_rooms.is_empty());

        let admin_room = AdminRoom {
            id: "geral".to_owned(),
            title: "Sala Geral".to_owned(),
            position: 0,
            locked: true,
            parent: Some("base".to_owned()),
        };
        let room_json = serde_json::to_string(&admin_room).unwrap();
        assert_eq!(
            serde_json::from_str::<AdminRoom>(&room_json).unwrap(),
            admin_room
        );

        let create = CreateRoomRequest {
            title: "Nova Sala".to_owned(),
            password: Some("senha-da-sala".to_owned()),
            parent: Some("geral".to_owned()),
        };
        assert!(!format!("{create:?}").contains("senha-da-sala"));
        let create_json = serde_json::to_string(&create).unwrap();
        assert_eq!(
            serde_json::from_str::<CreateRoomRequest>(&create_json).unwrap(),
            create
        );

        let patch_empty: UpdateRoomRequest = serde_json::from_str("{}").unwrap();
        assert_eq!(patch_empty, UpdateRoomRequest::default());
        let patch_full = UpdateRoomRequest {
            title: Some("Renomeada".to_owned()),
            position: Some(2),
            password: Some("outra-senha".to_owned()),
            parent: Some(String::new()),
        };
        assert!(!format!("{patch_full:?}").contains("outra-senha"));
        let patch_json = serde_json::to_string(&patch_full).unwrap();
        assert_eq!(
            serde_json::from_str::<UpdateRoomRequest>(&patch_json).unwrap(),
            patch_full
        );

        let mv = MoveParticipantRequest {
            to_room: "jogos".to_owned(),
        };
        let mv_json = serde_json::to_string(&mv).unwrap();
        assert_eq!(
            serde_json::from_str::<MoveParticipantRequest>(&mv_json).unwrap(),
            mv
        );

        let invite = UpdateInviteRequest {
            new_code: "novo-convite-seguro".to_owned(),
        };
        let invite_json = serde_json::to_string(&invite).unwrap();
        assert_eq!(
            serde_json::from_str::<UpdateInviteRequest>(&invite_json).unwrap(),
            invite
        );
        assert!(!format!("{invite:?}").contains("novo-convite-seguro"));
    }

    #[test]
    fn admin_data_topics_round_trip_through_json() {
        let stop = AdminStopShare {};
        let stop_json = serde_json::to_string(&stop).unwrap();
        assert_eq!(
            serde_json::from_str::<AdminStopShare>(&stop_json).unwrap(),
            stop
        );

        let mv = AdminMove {
            to_room: "afk".to_owned(),
            unlock: None,
        };
        let mv_json = serde_json::to_string(&mv).unwrap();
        assert_eq!(serde_json::from_str::<AdminMove>(&mv_json).unwrap(), mv);

        let del = AdminChatDelete {
            id: "msg-1".to_owned(),
        };
        let del_json = serde_json::to_string(&del).unwrap();
        assert_eq!(
            serde_json::from_str::<AdminChatDelete>(&del_json).unwrap(),
            del
        );

        let changed = RoomsChanged {};
        let changed_json = serde_json::to_string(&changed).unwrap();
        assert_eq!(
            serde_json::from_str::<RoomsChanged>(&changed_json).unwrap(),
            changed
        );
    }

    #[test]
    fn room_title_rules() {
        assert_eq!(validate_room_title("  Sala dos Amigos  "), Ok(()));
        assert_eq!(validate_room_title("   "), Err(ValidationError::Empty));
        assert_eq!(
            validate_room_title(&"a".repeat(MAX_ROOM_TITLE_LEN + 1)),
            Err(ValidationError::TooLong {
                max: MAX_ROOM_TITLE_LEN
            })
        );
        assert_eq!(
            validate_room_title("sala\nnova"),
            Err(ValidationError::InvalidCharacter)
        );
    }

    #[test]
    fn invite_code_rules() {
        assert_eq!(validate_invite_code("12345678"), Ok(()));
        assert_eq!(validate_invite_code(&"a".repeat(128)), Ok(()));
        assert_eq!(
            validate_invite_code("        "),
            Err(InviteCodeError::Empty)
        );
        assert_eq!(
            validate_invite_code("1234567"),
            Err(InviteCodeError::TooShort {
                min: MIN_INVITE_CODE_LEN
            })
        );
        assert_eq!(
            validate_invite_code(&"a".repeat(129)),
            Err(InviteCodeError::TooLong {
                max: MAX_INVITE_CODE_LEN
            })
        );
        assert_eq!(
            validate_invite_code("convite\n123"),
            Err(InviteCodeError::InvalidCharacter)
        );
    }

    #[test]
    fn token_types_debug_redacts_secrets() {
        let req = TokenRequest {
            client_id: "c1".to_owned(),
            display_name: "Ana".to_owned(),
            room: "geral".to_owned(),
            invite_code: "secret-invite-123".to_owned(),
            room_key: Some("secret-room-key".to_owned()),
            device_secret: Some("secret-device-xyz".to_owned()),
        };
        let req_dbg = format!("{req:?}");
        assert!(!req_dbg.contains("secret-invite-123"));
        assert!(!req_dbg.contains("secret-room-key"));
        assert!(!req_dbg.contains("secret-device-xyz"));
        assert!(req_dbg.contains("Ana"));
        assert!(req_dbg.contains("<redacted>"));

        let resp = TokenResponse {
            token: "jwt-secret-token-xyz".to_owned(),
            livekit_url: "wss://lk.example".to_owned(),
        };
        let resp_dbg = format!("{resp:?}");
        assert!(!resp_dbg.contains("jwt-secret-token-xyz"));
        assert!(resp_dbg.contains("wss://lk.example"));
        assert!(resp_dbg.contains("<redacted>"));
    }

    #[test]
    fn avatar_upload_response_and_version_validation() {
        let resp = AvatarUploadResponse {
            version: "0123456789abcdef".to_owned(),
        };
        let json = serde_json::to_string(&resp).unwrap();
        assert_eq!(
            serde_json::from_str::<AvatarUploadResponse>(&json).unwrap(),
            resp
        );

        assert_eq!(validate_avatar_version("0123456789abcdef"), Ok(()));
        assert_eq!(validate_avatar_version(""), Err(ValidationError::Empty));
        assert_eq!(
            validate_avatar_version(&"a".repeat(MAX_AVATAR_VERSION_LEN + 1)),
            Err(ValidationError::TooLong {
                max: MAX_AVATAR_VERSION_LEN,
            })
        );
        assert_eq!(
            validate_avatar_version("../bad"),
            Err(ValidationError::InvalidCharacter)
        );
        assert_eq!(parse_avatar_attribute(""), None);
        assert_eq!(parse_avatar_attribute("   "), None);
        assert_eq!(parse_avatar_attribute("../escape"), None);
        assert_eq!(
            parse_avatar_attribute("0123456789abcdef"),
            Some("0123456789abcdef".to_owned())
        );
    }

    #[test]
    fn room_lock_types_round_trip_redact_and_stay_backward_compatible() {
        let locked = RoomSummary {
            name: "vip".to_owned(),
            participant_count: 3,
            locked: true,
            parent: Some("geral".to_owned()),
            ..RoomSummary::default()
        };
        let json = serde_json::to_string(&locked).unwrap();
        assert_eq!(serde_json::from_str::<RoomSummary>(&json).unwrap(), locked);
        assert_eq!(locked.occupant_count(), 3);
        assert!(locked.needs_password());

        let old_token = r#"{"client_id":"a","display_name":"b","room":"c","invite_code":"d"}"#;
        assert_eq!(
            serde_json::from_str::<TokenRequest>(old_token)
                .unwrap()
                .room_key,
            None
        );

        let unlock = UnlockRoomRequest {
            invite_code: "convite-secreto".to_owned(),
            password: "senha-secreta".to_owned(),
            device_secret: Some("segredo-disp".to_owned()),
        };
        let json = serde_json::to_string(&unlock).unwrap();
        assert_eq!(
            serde_json::from_str::<UnlockRoomRequest>(&json).unwrap(),
            unlock
        );
        let dbg = format!("{unlock:?}");
        assert!(
            !dbg.contains("convite-secreto")
                && !dbg.contains("senha-secreta")
                && !dbg.contains("segredo-disp")
        );

        let unlocked = UnlockRoomResponse {
            room: "geral".to_owned(),
            room_key: "chave-secreta".to_owned(),
        };
        let json = serde_json::to_string(&unlocked).unwrap();
        assert_eq!(
            serde_json::from_str::<UnlockRoomResponse>(&json).unwrap(),
            unlocked
        );
        assert!(!format!("{unlocked:?}").contains("chave-secreta"));
    }

    #[test]
    fn room_keys_header_round_trips_and_skips_garbage() {
        let header = encode_room_keys([("geral", "aa11"), ("vip_2", "bb22")]);
        assert_eq!(header, "geral=aa11,vip_2=bb22");
        assert_eq!(
            parse_room_keys(&format!("{header}, ,Bad=1,semchave=,x")),
            vec![
                ("geral".to_owned(), "aa11".to_owned()),
                ("vip_2".to_owned(), "bb22".to_owned()),
            ]
        );
    }

    #[test]
    fn room_password_rules() {
        assert_eq!(validate_room_password("1"), Ok(()));
        assert_eq!(validate_room_password(""), Err(ValidationError::Empty));
        assert_eq!(
            validate_room_password(&"a".repeat(MAX_ROOM_PASSWORD_LEN + 1)),
            Err(ValidationError::TooLong {
                max: MAX_ROOM_PASSWORD_LEN
            })
        );
        assert_eq!(
            validate_room_password("a\tb"),
            Err(ValidationError::InvalidCharacter)
        );
    }
}
