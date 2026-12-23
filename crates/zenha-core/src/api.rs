use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;

use zenha_protocol::{
    AdminRoom, AdminUser, AdminWebhook, ChatMessage, CreatedWebhook, RecoveryTicketResponse,
    RoomSummary, SavedChatMessage, WebhookPost,
};

use crate::audio::cue::Cue;
use crate::video::capture::CaptureEnd;
use crate::video::{CaptureTarget, FrameSlot, SharePreset};

#[derive(Clone, PartialEq, Eq)]
pub struct SessionConfig {
    pub token_server_url: String,
    pub client_id: String,
    pub display_name: String,
    pub invite_code: String,
    pub device_secret: Option<String>,
    pub avatar_version: Option<String>,
    pub avatar_cache_dir: Option<PathBuf>,
    /// Access keys of password-protected rooms, by the name of the room that owns the password.
    pub room_keys: BTreeMap<String, String>,
}

impl fmt::Debug for SessionConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionConfig")
            .field("token_server_url", &self.token_server_url)
            .field("client_id", &self.client_id)
            .field("display_name", &self.display_name)
            .field("invite_code", &"<redacted>")
            .field(
                "device_auth",
                &self.device_secret.as_ref().map(|_| "<redacted>"),
            )
            .field("avatar_version", &self.avatar_version)
            .field("avatar_cache_dir", &self.avatar_cache_dir)
            .field("room_keys", &self.room_keys.keys().collect::<Vec<_>>())
            .finish()
    }
}

/// Access key to a password-protected room; `Debug` does not show the value.
#[derive(Clone, PartialEq, Eq)]
pub struct RoomKey(pub String);

impl fmt::Debug for RoomKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RoomKey(<redacted>)")
    }
}

/// Per-server secret identifying this device; `Debug` does not show the value.
#[derive(Clone, PartialEq, Eq)]
pub struct DeviceSecret(pub String);

impl fmt::Debug for DeviceSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DeviceSecret(<redacted>)")
    }
}

/// One-time recovery code shown to the user; `Debug` does not show the value.
#[derive(Clone, PartialEq, Eq)]
pub struct RecoveryCode(pub String);

impl fmt::Debug for RecoveryCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RecoveryCode(<redacted>)")
    }
}

/// Why the server asked the user to supply a recovery code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AccountRecoveryReason {
    /// `client_id` already belongs to a registered account (`409 account_already_claimed`).
    AlreadyClaimed,
    /// Saved `device_secret` was rejected (e.g. an admin unlinked this device).
    DeviceSecretRejected,
    /// Server requires a registered account (`ZENHA_REQUIRE_ACCOUNT=1`).
    AccountRequired,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Participant {
    pub identity: String,
    pub name: String,
    pub muted: bool,
    /// Headphones off, from the participant's `zenha.deafened` attribute.
    pub deafened: bool,
    pub speaking: bool,
    pub avatar_version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioDevice {
    pub id: String,
    pub name: String,
}

/// Microphone noise handling.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum NoiseSuppression {
    Off,
    /// Neural network (RNNoise) on a dedicated capture path; lighter on CPU.
    Reduced,
    /// Neural network (DPDFNet) on a dedicated capture path, with RNNoise fallback.
    #[default]
    Enhanced,
}

impl NoiseSuppression {
    pub fn uses_own_capture(self) -> bool {
        matches!(self, Self::Reduced | Self::Enhanced)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileTransfer {
    pub id: String,
    /// Identity of the sender (as in a received `ChatMessage::sender`).
    pub sender: String,
    pub name: String,
    pub size: u64,
    pub mime: String,
    pub outgoing: bool,
    pub sent_at_unix_ms: u64,
    pub state: TransferState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransferState {
    InProgress {
        bytes: u64,
    },
    /// Where the file is on this computer: the original (upload) or the received copy.
    Done {
        path: PathBuf,
    },
    Failed(String),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AudioDevices {
    pub inputs: Vec<AudioDevice>,
    pub outputs: Vec<AudioDevice>,
    pub selected_input: Option<String>,
    pub selected_output: Option<String>,
}

/// Reason the user was removed from a room by the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemovalReason {
    /// Removed by an administrator.
    Kicked,
    /// The room they were in was deleted.
    RoomDeleted,
    /// The same account joined the room on another device.
    JoinedElsewhere,
}

/// Administrative actions run on the token server.
#[derive(Clone, PartialEq, Eq)]
pub enum AdminAction {
    CreateRoom {
        title: String,
        password: Option<String>,
        parent: Option<String>,
    },
    /// For `password` and `parent`, `Some("")` removes the password or the parent room.
    UpdateRoom {
        id: String,
        title: Option<String>,
        position: Option<usize>,
        password: Option<String>,
        parent: Option<String>,
    },
    DeleteRoom {
        id: String,
    },
    MuteParticipant {
        room: String,
        identity: String,
    },
    StopShareParticipant {
        room: String,
        identity: String,
    },
    KickParticipant {
        room: String,
        identity: String,
    },
    MoveParticipant {
        room: String,
        identity: String,
        to_room: String,
    },
    DeleteChat {
        room: String,
        id: String,
    },
    RotateInvite {
        new_code: String,
    },
    ListWebhooks,
    CreateWebhook {
        room: String,
        name: String,
    },
    DeleteWebhook {
        id: String,
    },
    ListUsers,
    AddRoomModerator {
        room: String,
        user_id: String,
    },
    RemoveRoomModerator {
        room: String,
        user_id: String,
    },
    ListRoomModerators {
        room: String,
    },
    AddRoomMember {
        room: String,
        user_id: String,
    },
    RemoveRoomMember {
        room: String,
        user_id: String,
    },
    ListRoomMembers {
        room: String,
    },
    CreateRecoveryTicket {
        user_id: String,
    },
    UnlinkUserDevices {
        user_id: String,
    },
}

impl fmt::Debug for AdminAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::CreateRoom {
                title,
                password,
                parent,
            } => f
                .debug_struct("CreateRoom")
                .field("title", title)
                .field("password", &password.as_ref().map(|_| "<redacted>"))
                .field("parent", parent)
                .finish(),
            Self::UpdateRoom {
                id,
                title,
                position,
                password,
                parent,
            } => f
                .debug_struct("UpdateRoom")
                .field("id", id)
                .field("title", title)
                .field("position", position)
                .field("password", &password.as_ref().map(|_| "<redacted>"))
                .field("parent", parent)
                .finish(),
            Self::DeleteRoom { id } => f.debug_struct("DeleteRoom").field("id", id).finish(),
            Self::MuteParticipant { room, identity } => f
                .debug_struct("MuteParticipant")
                .field("room", room)
                .field("identity", identity)
                .finish(),
            Self::StopShareParticipant { room, identity } => f
                .debug_struct("StopShareParticipant")
                .field("room", room)
                .field("identity", identity)
                .finish(),
            Self::KickParticipant { room, identity } => f
                .debug_struct("KickParticipant")
                .field("room", room)
                .field("identity", identity)
                .finish(),
            Self::MoveParticipant {
                room,
                identity,
                to_room,
            } => f
                .debug_struct("MoveParticipant")
                .field("room", room)
                .field("identity", identity)
                .field("to_room", to_room)
                .finish(),
            Self::DeleteChat { room, id } => f
                .debug_struct("DeleteChat")
                .field("room", room)
                .field("id", id)
                .finish(),
            Self::RotateInvite { .. } => f
                .debug_struct("RotateInvite")
                .field("new_code", &"<redacted>")
                .finish(),
            Self::ListWebhooks => f.write_str("ListWebhooks"),
            Self::CreateWebhook { room, name } => f
                .debug_struct("CreateWebhook")
                .field("room", room)
                .field("name", name)
                .finish(),
            Self::DeleteWebhook { id } => f.debug_struct("DeleteWebhook").field("id", id).finish(),
            Self::ListUsers => f.write_str("ListUsers"),
            Self::AddRoomModerator { room, user_id } => f
                .debug_struct("AddRoomModerator")
                .field("room", room)
                .field("user_id", user_id)
                .finish(),
            Self::RemoveRoomModerator { room, user_id } => f
                .debug_struct("RemoveRoomModerator")
                .field("room", room)
                .field("user_id", user_id)
                .finish(),
            Self::ListRoomModerators { room } => f
                .debug_struct("ListRoomModerators")
                .field("room", room)
                .finish(),
            Self::AddRoomMember { room, user_id } => f
                .debug_struct("AddRoomMember")
                .field("room", room)
                .field("user_id", user_id)
                .finish(),
            Self::RemoveRoomMember { room, user_id } => f
                .debug_struct("RemoveRoomMember")
                .field("room", room)
                .field("user_id", user_id)
                .finish(),
            Self::ListRoomMembers { room } => f
                .debug_struct("ListRoomMembers")
                .field("room", room)
                .finish(),
            Self::CreateRecoveryTicket { user_id } => f
                .debug_struct("CreateRecoveryTicket")
                .field("user_id", user_id)
                .finish(),
            Self::UnlinkUserDevices { user_id } => f
                .debug_struct("UnlinkUserDevices")
                .field("user_id", user_id)
                .finish(),
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum Command {
    Join {
        room: String,
    },
    /// Exchanges a room password for an access key, kept in the session.
    UnlockRoom {
        room: String,
        password: String,
    },
    Leave,
    SetMuted(bool),
    SetDeafened(bool),
    /// Changes the display name: applies to the next tokens and, in a room, to others immediately.
    SetDisplayName {
        name: String,
    },
    /// Uploads a new profile picture to the server and propagates the version through the room.
    SetAvatar {
        path: PathBuf,
    },
    /// Removes the profile picture on the server and clears the attribute in the room.
    ClearAvatar,
    SendChat {
        text: String,
        save: bool,
    },
    LoadChatHistory {
        before: Option<String>,
    },
    DeleteChat {
        id: String,
    },
    SendFile {
        path: PathBuf,
    },
    RefreshRooms,
    RefreshAudioDevices,
    SetInputDevice(Option<String>),
    SetOutputDevice(Option<String>),
    SetNoiseSuppression(NoiseSuppression),
    /// Echo cancellation of the own capture modes (`Reduced` and `Enhanced`).
    SetEchoCancellation(bool),
    /// Volume of the watched stream's sound, from 0 to 100.
    SetStreamVolume(u8),
    /// Volume of a remote participant, from 0 to 200 (100 is the default).
    SetParticipantVolume {
        identity: String,
        percent: u16,
    },
    /// Noise gate threshold in dBFS, from -70 to -20; `None` turns it off.
    SetNoiseGate(Option<i8>),
    /// Turns the `MicLevel` events on or off; off by default, kept across rooms.
    SetMicMeter(bool),
    RefreshCaptureTargets,
    /// Stops any capture thumbnail generation in progress.
    CancelCaptureTargets,
    StartScreenShare {
        target_id: String,
        preset: SharePreset,
    },
    StopScreenShare,
    WatchScreenShare {
        identity: String,
    },
    StopWatching,
    /// Tells the core whether the window is visible, to skip hidden video conversions.
    SetUiVisible(bool),
    /// Tells the core whether the local share preview is expanded and visible.
    SetSharePreviewVisible(bool),
    /// Short confirmation sound, only for the app user.
    PlayCue(Cue),
    /// Authenticates as administrator on the token server (token kept in memory only).
    AdminLogin {
        password: String,
    },
    /// Ends the local administrative session without leaving the current room.
    AdminLogout,
    /// Runs an authenticated administrative action.
    Admin(AdminAction),
    /// Links this device to an existing account using a recovery code or admin ticket.
    RecoverAccount {
        code: String,
    },
    /// Creates a single-use code that links a browser or another device to this account.
    CreateDeviceLink,
    /// Creates a code that makes whoever joins with it a member of these private rooms.
    CreateRoomInvite {
        rooms: Vec<String>,
    },
    /// Becomes a member of the rooms in a code from `CreateRoomInvite`. Needs a linked device.
    AcceptRoomInvite {
        code: String,
    },
    /// Generates a new recovery code for this account (invalidates the previous one).
    ManageDevices {
        cached: Option<RecoveryCode>,
        unlink: Option<String>,
    },
    RotateRecoveryCode,
}

impl fmt::Debug for Command {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Join { room } => f.debug_struct("Join").field("room", room).finish(),
            Self::UnlockRoom { room, .. } => f
                .debug_struct("UnlockRoom")
                .field("room", room)
                .field("password", &"<redacted>")
                .finish(),
            Self::Leave => f.write_str("Leave"),
            Self::SetMuted(muted) => f.debug_tuple("SetMuted").field(muted).finish(),
            Self::SetDeafened(deafened) => f.debug_tuple("SetDeafened").field(deafened).finish(),
            Self::SetDisplayName { name } => f
                .debug_struct("SetDisplayName")
                .field("name", name)
                .finish(),
            Self::SetAvatar { path } => f.debug_struct("SetAvatar").field("path", path).finish(),
            Self::ClearAvatar => f.write_str("ClearAvatar"),
            Self::SendChat { text, save } => f
                .debug_struct("SendChat")
                .field("text", text)
                .field("save", save)
                .finish(),
            Self::LoadChatHistory { before } => f
                .debug_struct("LoadChatHistory")
                .field("before", before)
                .finish(),
            Self::DeleteChat { id } => f.debug_struct("DeleteChat").field("id", id).finish(),
            Self::SendFile { path } => f.debug_struct("SendFile").field("path", path).finish(),
            Self::RefreshRooms => f.write_str("RefreshRooms"),
            Self::RefreshAudioDevices => f.write_str("RefreshAudioDevices"),
            Self::SetInputDevice(id) => f.debug_tuple("SetInputDevice").field(id).finish(),
            Self::SetOutputDevice(id) => f.debug_tuple("SetOutputDevice").field(id).finish(),
            Self::SetNoiseSuppression(mode) => {
                f.debug_tuple("SetNoiseSuppression").field(mode).finish()
            }
            Self::SetEchoCancellation(enabled) => {
                f.debug_tuple("SetEchoCancellation").field(enabled).finish()
            }
            Self::SetStreamVolume(percent) => {
                f.debug_tuple("SetStreamVolume").field(percent).finish()
            }
            Self::SetParticipantVolume { identity, percent } => f
                .debug_struct("SetParticipantVolume")
                .field("identity", identity)
                .field("percent", percent)
                .finish(),
            Self::SetNoiseGate(db) => f.debug_tuple("SetNoiseGate").field(db).finish(),
            Self::SetMicMeter(on) => f.debug_tuple("SetMicMeter").field(on).finish(),
            Self::RefreshCaptureTargets => f.write_str("RefreshCaptureTargets"),
            Self::StartScreenShare { target_id, preset } => f
                .debug_struct("StartScreenShare")
                .field("target_id", target_id)
                .field("preset", preset)
                .finish(),
            Self::StopScreenShare => f.write_str("StopScreenShare"),
            Self::WatchScreenShare { identity } => f
                .debug_struct("WatchScreenShare")
                .field("identity", identity)
                .finish(),
            Self::StopWatching => f.write_str("StopWatching"),
            Self::PlayCue(cue) => f.debug_tuple("PlayCue").field(cue).finish(),
            Self::CancelCaptureTargets => f.write_str("CancelCaptureTargets"),
            Self::SetUiVisible(visible) => f.debug_tuple("SetUiVisible").field(visible).finish(),
            Self::SetSharePreviewVisible(visible) => f
                .debug_tuple("SetSharePreviewVisible")
                .field(visible)
                .finish(),
            Self::AdminLogin { .. } => f
                .debug_struct("AdminLogin")
                .field("password", &"<redacted>")
                .finish(),
            Self::AdminLogout => f.write_str("AdminLogout"),
            Self::Admin(action) => f.debug_tuple("Admin").field(action).finish(),
            Self::RecoverAccount { .. } => f
                .debug_struct("RecoverAccount")
                .field("code", &"<redacted>")
                .finish(),
            Self::CreateDeviceLink => f.write_str("CreateDeviceLink"),
            Self::CreateRoomInvite { rooms } => f
                .debug_struct("CreateRoomInvite")
                .field("rooms", rooms)
                .finish(),
            Self::AcceptRoomInvite { .. } => f.write_str("AcceptRoomInvite"),
            Self::ManageDevices { .. } => f.write_str("ManageDevices"),
            Self::RotateRecoveryCode => f.write_str("RotateRecoveryCode"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    Connecting,
    Joined {
        room: String,
        local_identity: String,
        participants: Vec<Participant>,
    },
    Reconnecting,
    Reconnected,
    Left,
    Failed(SessionError),
    ParticipantList(Vec<Participant>),
    ParticipantJoined(Participant),
    ParticipantLeft {
        identity: String,
    },
    ParticipantMuteChanged {
        identity: String,
        muted: bool,
    },
    ParticipantDeafenChanged {
        identity: String,
        deafened: bool,
    },
    ParticipantSpeakingChanged {
        identity: String,
        speaking: bool,
    },
    ParticipantNameChanged {
        identity: String,
        name: String,
    },
    ParticipantAvatarChanged {
        identity: String,
        version: Option<String>,
    },
    LocalAvatarChanged {
        version: Option<String>,
    },
    AvatarCached {
        identity: String,
        version: String,
        path: PathBuf,
    },
    ChatReceived(ChatMessage),
    /// Page of the saved message history returned by the server.
    ChatHistory {
        messages: Vec<SavedChatMessage>,
        has_more: bool,
        before: Option<String>,
        /// Integration posts of the last 12 hours; only with the first page.
        webhook_posts: Vec<WebhookPost>,
    },
    /// A saved message was removed.
    ///
    /// The UI (T31c) must check authorship by comparing `sender` with the
    /// `sender_id` or local identity it already has before removing the item.
    /// When `sender` is empty (`""`), the removal came from a server administrative command.
    ChatDeleted {
        id: String,
        sender: String,
    },
    FileTransfer(FileTransfer),
    RoomsUpdated(Vec<RoomSummary>),
    /// Password accepted; `room` is the room that owns the password, which may be the parent of the requested one.
    RoomUnlocked {
        room: String,
        key: RoomKey,
    },
    AudioDevicesUpdated(AudioDevices),
    CaptureTargetsUpdated(Vec<CaptureTarget>),
    /// RGBA thumbnail of a capture target, emitted as soon as it is ready.
    CaptureThumbnail {
        id: String,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
    /// Microphone level in Enhanced mode, about ten times per second.
    MicLevel {
        level_db: i8,
        gate_open: bool,
    },
    ScreenShareStarted {
        preview: FrameSlot,
    },
    ScreenShareStopped,
    /// Local GPU share send rate adapted when the hardware encoder could not keep up or recovered.
    ShareFpsAdapted {
        fps: u32,
    },
    RemoteScreenShareStarted {
        identity: String,
        /// Already sharing when the user joined.
        initial: bool,
    },
    RemoteScreenShareStopped {
        identity: String,
    },
    WatchingStarted {
        identity: String,
        frames: FrameSlot,
    },
    WatchingStopped,
    /// Account registered or recovered; client must persist `device_secret` and show `recovery_code` once.
    AccountReady {
        user_id: String,
        device_secret: DeviceSecret,
        recovery_code: RecoveryCode,
    },
    /// Single-use code for linking another device; shown once.
    DeviceLinkCreated {
        code: RecoveryCode,
        expires_at_unix_ms: u64,
    },
    RoomInviteCreated {
        code: RoomKey,
    },
    /// The account is now a member of the rooms in the invite.
    RoomInviteAccepted,
    /// Creating or accepting the rooms of an invite failed.
    RoomInviteFailed(SessionError),
    /// Recovery code rotated on user request; shown once.
    DevicesUpdated {
        devices: Vec<zenha_protocol::LinkedDevice>,
        code_valid: bool,
        new_code: Option<RecoveryCode>,
    },
    RecoveryCodeRotated {
        recovery_code: RecoveryCode,
    },
    /// Server asked for a recovery code (`409`, revoked device secret, or account required).
    AccountRecoveryRequired {
        reason: AccountRecoveryReason,
    },
    /// The in-memory administrative session state changed.
    AdminChanged {
        active: bool,
        is_admin: bool,
        moderated_rooms: Vec<String>,
    },
    /// Room created via administrative action.
    AdminRoomCreated(AdminRoom),
    /// Room updated via administrative action.
    AdminRoomUpdated(AdminRoom),
    /// Room removed via administrative action.
    AdminRoomDeleted {
        id: String,
    },
    /// Invite code updated via administrative action.
    AdminInviteRotated,
    /// Webhooks listed via administrative action.
    AdminWebhooks(Vec<AdminWebhook>),
    /// Webhook created; `url` is absolute and shown only this once.
    AdminWebhookCreated(CreatedWebhook),
    /// Webhook revoked via administrative action.
    AdminWebhookDeleted {
        id: String,
    },
    /// Registered accounts listed via administrative action.
    AdminUsers(Vec<AdminUser>),
    /// Room moderators listed via administrative action.
    AdminRoomModerators {
        room: String,
        user_ids: Vec<String>,
    },
    /// Room moderator added via administrative action.
    AdminRoomModeratorAdded {
        room: String,
        user_id: String,
    },
    /// Room moderator removed via administrative action.
    AdminRoomModeratorRemoved {
        room: String,
        user_id: String,
    },
    /// Room members listed via administrative action.
    AdminRoomMembers {
        room: String,
        user_ids: Vec<String>,
    },
    /// Room member added via administrative action.
    AdminRoomMemberAdded {
        room: String,
        user_id: String,
    },
    /// Room member removed via administrative action.
    AdminRoomMemberRemoved {
        room: String,
        user_id: String,
    },
    /// Single-use recovery ticket generated for a user; shown only this once.
    AdminRecoveryTicketCreated {
        user_id: String,
        ticket: RecoveryTicketResponse,
    },
    /// All devices of a user were unlinked via administrative action.
    AdminUserDevicesUnlinked {
        user_id: String,
    },
    /// Message from an integration, received from the server on topic `webhook`.
    WebhookPosted(WebhookPost),
    /// An administrator ended the local screen share.
    AdminStoppedScreenShare,
    /// An administrator moved the user to another room.
    MovedByAdmin {
        to_room: String,
    },
    /// The server removed the user from the room without allowing automatic reconnection.
    RemovedFromRoom {
        reason: RemovalReason,
    },
    CommandFailed(SessionError),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SessionError {
    #[error("could not reach the token server: {0}")]
    TokenServer(String),
    #[error("invite code rejected")]
    InviteRejected,
    #[error("account already claimed")]
    AccountAlreadyClaimed,
    #[error("server requires a registered account")]
    AccountRequired,
    #[error("device secret rejected")]
    DeviceSecretRejected,
    #[error("invalid recovery code")]
    InvalidRecoveryCode,
    #[error("too many account requests; try again later")]
    AccountRateLimited,
    #[error("accounts are not enabled on this server")]
    AccountUnsupported,
    #[error("room {0} requires a password")]
    RoomLocked(String),
    #[error("wrong room password")]
    RoomPasswordRejected,
    #[error("too many room password attempts; try again later")]
    RoomUnlockRateLimited,
    #[error("a room of the invite expired, changed its password or is not available")]
    RoomInviteRejected,
    #[error("the server does not support rooms in invites")]
    RoomInviteUnsupported,
    #[error("room token rejected")]
    Unauthorized,
    #[error("too many chat messages; try again in a few seconds")]
    RateLimited,
    #[error("saved chat request failed: {0}")]
    Chat(String),
    #[error("avatar request failed: {0}")]
    Avatar(String),
    #[error("invalid admin password")]
    AdminInvalidPassword,
    #[error("admin session expired")]
    AdminUnauthorized,
    #[error("admin access is not enabled on this server")]
    AdminDisabled,
    #[error("admin permission denied")]
    AdminForbidden,
    #[error("too many admin login attempts; try again later")]
    AdminRateLimited,
    #[error("admin target not found: {0}")]
    AdminTargetNotFound(String),
    #[error("admin request failed: {0}")]
    Admin(String),
    #[error("connection to the media server failed: {0}")]
    Connection(String),
    #[error("invalid input: {0}")]
    InvalidInput(String),
    #[error("not in a room")]
    NotInRoom,
    #[error("screen sharing is not available in this build")]
    ShareUnavailable,
    #[error("a screen share is already active")]
    ShareActive,
    #[error("capture target not found: {0}")]
    TargetNotFound(String),
    #[error("screen capture ended: {0}")]
    CaptureEnded(CaptureEnd),
    #[error("video error: {0}")]
    Video(String),
    #[error("internal error: {0}")]
    Internal(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reduced_and_enhanced_use_own_capture_and_enhanced_is_default() {
        assert_eq!(NoiseSuppression::default(), NoiseSuppression::Enhanced);
        assert!(!NoiseSuppression::Off.uses_own_capture());
        assert!(NoiseSuppression::Reduced.uses_own_capture());
        assert!(NoiseSuppression::Enhanced.uses_own_capture());
    }

    #[test]
    fn command_debug_redacts_secrets() {
        let login = Command::AdminLogin {
            password: "super-secret-admin-pw".to_owned(),
        };
        assert!(!format!("{login:?}").contains("super-secret-admin-pw"));

        let invite = Command::Admin(AdminAction::RotateInvite {
            new_code: "secret-invite-code-999".to_owned(),
        });
        assert!(!format!("{invite:?}").contains("secret-invite-code-999"));

        let unlock = Command::UnlockRoom {
            room: "vip".to_owned(),
            password: "senha-da-sala".to_owned(),
        };
        assert!(!format!("{unlock:?}").contains("senha-da-sala"));
        let create = Command::Admin(AdminAction::CreateRoom {
            title: "VIP".to_owned(),
            password: Some("senha-da-sala".to_owned()),
            parent: None,
        });
        assert!(!format!("{create:?}").contains("senha-da-sala"));
        let unlocked = Event::RoomUnlocked {
            room: "vip".to_owned(),
            key: RoomKey("chave-secreta".to_owned()),
        };
        assert!(!format!("{unlocked:?}").contains("chave-secreta"));
        let config = SessionConfig {
            token_server_url: String::new(),
            client_id: String::new(),
            display_name: String::new(),
            invite_code: String::new(),
            device_secret: Some("segredo-do-pc".to_owned()),
            avatar_version: None,
            avatar_cache_dir: None,
            room_keys: [("vip".to_owned(), "chave-secreta".to_owned())].into(),
        };
        let config_dbg = format!("{config:?}");
        assert!(!config_dbg.contains("chave-secreta"));
        assert!(!config_dbg.contains("segredo-do-pc"));

        let recover = Command::RecoverAccount {
            code: "ABCDE-FGHJK-MNPQR-STVWX".to_owned(),
        };
        assert!(!format!("{recover:?}").contains("ABCDE"));

        let ready = Event::AccountReady {
            user_id: "ana".to_owned(),
            device_secret: DeviceSecret("segredo-disp-xyz".to_owned()),
            recovery_code: RecoveryCode("ABCDE-FGHJK-MNPQR-STVWX".to_owned()),
        };
        let ready_dbg = format!("{ready:?}");
        assert!(!ready_dbg.contains("segredo-disp-xyz"));
        assert!(!ready_dbg.contains("ABCDE"));
        assert!(ready_dbg.contains("ana"));
    }
}
