//! HTTP router, invite/JWT authentication, API errors and shared state.

mod account;
mod admin;
mod avatar;
mod chat;
mod hooks;
mod livekit_webhook;
mod rate_limit;
mod reports;
mod room_invites;
mod rooms;
#[cfg(test)]
mod test_support;
mod token;
mod web;

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use argon2::{Argon2, PasswordHash, PasswordVerifier};
use axum::Json;
use axum::Router;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, patch, post, put};
use subtle::ConstantTimeEq;
use zenha_protocol::{
    ErrorResponse, MAX_AVATAR_UPLOAD_BYTES, MAX_CLIENT_REPORT_BODY_BYTES, MAX_WEBHOOK_BODY_BYTES,
    validate_client_id, validate_device_secret, validate_room_name,
};

use crate::config::Config;
use crate::directory::{OccupantsCache, RoomDirectory, RoomModerator};
use crate::store::{ChatStore, RoomRecord, RoomRole};
use crate::token::{Claims, verify_token};

const MAX_LIVEKIT_WEBHOOK_BODY_BYTES: usize = 256 * 1024;

pub use self::admin::DEFAULT_ADMIN_FAILURE_DELAY;
#[cfg(test)]
use self::rate_limit::{ACCOUNT_REGISTER_RATE_LIMIT, AVATAR_RATE_LIMIT, INVITE_FAILURE_RATE_LIMIT};
pub use self::rate_limit::{
    AccountRecoverLimiter, AccountRegisterLimiter, AdminLoginLimiter, AvatarRateLimiter,
    ChatRateLimiter, InviteLimiter, RoomInviteLimiter, RoomUnlockLimiter,
};

pub struct InviteCache {
    key: [u8; 32],
    entry: Mutex<Option<(String, [u8; 32])>>,
    #[cfg(test)]
    hits: std::sync::atomic::AtomicUsize,
}

impl Default for InviteCache {
    fn default() -> Self {
        let mut key = [0_u8; 32];
        key[..16].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
        key[16..].copy_from_slice(uuid::Uuid::new_v4().as_bytes());
        Self {
            key,
            entry: Mutex::new(None),
            #[cfg(test)]
            hits: std::sync::atomic::AtomicUsize::new(0),
        }
    }
}

impl InviteCache {
    fn lock_entry(&self) -> std::sync::MutexGuard<'_, Option<(String, [u8; 32])>> {
        match self.entry.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    fn compute_mac(&self, candidate: &str) -> [u8; 32] {
        crate::room_access::hmac_sha256(&self.key, candidate.as_bytes())
    }

    fn matches(&self, current_hash: &str, mac: &[u8; 32]) -> bool {
        let guard = self.lock_entry();
        let matched = guard.as_ref().is_some_and(|(cached_hash, cached_mac)| {
            cached_hash == current_hash && bool::from(cached_mac.ct_eq(mac))
        });
        #[cfg(test)]
        if matched {
            self.hits.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        matched
    }

    fn store(&self, current_hash: String, mac: [u8; 32]) {
        let mut guard = self.lock_entry();
        *guard = Some((current_hash, mac));
    }

    pub(super) fn clear(&self) {
        let mut guard = self.lock_entry();
        *guard = None;
    }

    #[cfg(test)]
    pub(super) fn hits(&self) -> usize {
        self.hits.load(std::sync::atomic::Ordering::Relaxed)
    }
}

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub directory: Arc<dyn RoomDirectory>,
    pub moderator: Arc<dyn RoomModerator>,
    pub occupants_cache: Option<Arc<OccupantsCache>>,
    pub chat: Option<Arc<ChatStore>>,
    pub invite_cache: Arc<InviteCache>,
    pub chat_limiter: Arc<ChatRateLimiter>,
    pub avatar_limiter: Arc<AvatarRateLimiter>,
    pub admin_login_limiter: Arc<AdminLoginLimiter>,
    pub unlock_limiter: Arc<RoomUnlockLimiter>,
    pub invite_limiter: Arc<InviteLimiter>,
    pub account_register_limiter: Arc<AccountRegisterLimiter>,
    pub room_invite_limiter: Arc<RoomInviteLimiter>,
    pub account_recover_limiter: Arc<AccountRecoverLimiter>,
    pub admin_failure_delay: Duration,
}

pub fn router(state: AppState) -> Router {
    let web = state
        .config
        .web_dir
        .as_ref()
        .map(|dir| web::files(dir, &state.config.livekit_url));
    let routes = Router::new()
        .route("/health", get(health))
        .route("/account/register", post(account::register_account))
        .route("/account/recover", post(account::recover_account))
        .route(
            "/account/recovery-code",
            post(account::rotate_recovery_code),
        )
        .route("/account/devices", post(account::devices))
        .route("/account/device-link", post(account::create_device_link))
        .route("/account/link", post(account::link_device))
        .route("/token", post(token::issue_token))
        .route("/personal-hook", post(hooks::issue_personal_hook))
        .route("/rooms", get(rooms::list_rooms))
        .route("/rooms/{room}/unlock", post(rooms::unlock_room))
        .route("/room-invites", post(room_invites::create_room_invite))
        .route(
            "/room-invites/accept",
            post(room_invites::accept_room_invite),
        )
        .route(
            "/client-reports",
            post(reports::post_client_report)
                .layer(DefaultBodyLimit::max(MAX_CLIENT_REPORT_BODY_BYTES)),
        )
        .route(
            "/avatar",
            put(avatar::put_avatar)
                .delete(avatar::delete_avatar)
                .layer(DefaultBodyLimit::max(MAX_AVATAR_UPLOAD_BYTES)),
        )
        .route("/avatar/{identity}", get(avatar::get_avatar))
        .route(
            "/rooms/{room}/chat",
            get(chat::list_chat).post(chat::post_chat),
        )
        .route("/rooms/{room}/chat/{id}", delete(chat::delete_chat))
        .route("/admin/login", post(admin::admin_login))
        .route("/admin/rooms", post(admin::admin_create_room))
        .route(
            "/admin/rooms/{id}",
            patch(admin::admin_update_room).delete(admin::admin_delete_room),
        )
        .route(
            "/admin/rooms/{room}/participants/{identity}/mute",
            post(admin::admin_mute_participant),
        )
        .route(
            "/admin/rooms/{room}/participants/{identity}/stop-share",
            post(admin::admin_stop_share_participant),
        )
        .route(
            "/admin/rooms/{room}/participants/{identity}/kick",
            post(admin::admin_kick_participant),
        )
        .route(
            "/admin/rooms/{room}/participants/{identity}/move",
            post(admin::admin_move_participant),
        )
        .route(
            "/admin/rooms/{room}/chat/{id}",
            delete(admin::admin_delete_chat),
        )
        .route("/admin/invite", post(admin::admin_rotate_invite))
        .route(
            "/admin/webhooks",
            get(admin::admin_list_webhooks).post(admin::admin_create_webhook),
        )
        .route("/admin/webhooks/{id}", delete(admin::admin_delete_webhook))
        .route("/admin/users", get(admin::admin_list_users))
        .route(
            "/admin/users/{user_id}/recovery-ticket",
            post(admin::admin_create_recovery_ticket),
        )
        .route(
            "/admin/users/{user_id}/devices",
            delete(admin::admin_unlink_user_devices),
        )
        .route(
            "/admin/rooms/{room}/moderators",
            get(admin::admin_list_room_role).layer(axum::Extension(RoomRole::Moderator)),
        )
        .route(
            "/admin/rooms/{room}/moderators/{user_id}",
            put(admin::admin_add_room_role)
                .delete(admin::admin_remove_room_role)
                .layer(axum::Extension(RoomRole::Moderator)),
        )
        .route(
            "/admin/rooms/{room}/members",
            get(admin::admin_list_room_role).layer(axum::Extension(RoomRole::Member)),
        )
        .route(
            "/admin/rooms/{room}/members/{user_id}",
            put(admin::admin_add_room_role)
                .delete(admin::admin_remove_room_role)
                .layer(axum::Extension(RoomRole::Member)),
        )
        .route(
            "/hooks/{id}/{token}",
            post(hooks::post_hook)
                .options(hooks::hook_preflight)
                .layer(DefaultBodyLimit::max(MAX_WEBHOOK_BODY_BYTES))
                .layer(axum::middleware::map_response(hooks::allow_any_origin)),
        )
        .route(
            "/hooks/u/{identity}/{sig}",
            post(hooks::post_personal_hook)
                .options(hooks::hook_preflight)
                .layer(DefaultBodyLimit::max(MAX_WEBHOOK_BODY_BYTES))
                .layer(axum::middleware::map_response(hooks::allow_any_origin)),
        )
        .route(
            "/internal/livekit-webhook",
            post(livekit_webhook::handle_livekit_webhook)
                .layer(DefaultBodyLimit::max(MAX_LIVEKIT_WEBHOOK_BODY_BYTES)),
        );
    match web {
        Some(web) => routes.fallback_service(web),
        None => routes,
    }
    .layer(axum::middleware::map_response(
        |mut response: axum::response::Response| async move {
            response
                .headers_mut()
                .entry(header::CACHE_CONTROL)
                .or_insert(axum::http::HeaderValue::from_static("no-store"));
            response
        },
    ))
    .with_state(state)
}

#[derive(Debug, thiserror::Error)]
enum ApiError {
    #[error("malformed request body")]
    MalformedBody,
    #[error("invalid invite code")]
    Unauthorized,
    #[error("invalid admin password")]
    InvalidAdminPassword,
    #[error("invalid device secret")]
    InvalidDeviceSecret,
    #[error("invalid recovery code")]
    InvalidRecoveryCode,
    #[error("account_required")]
    AccountRequired,
    #[error("invalid or missing token")]
    InvalidToken,
    #[error("admin privileges required")]
    ForbiddenAdmin,
    #[error("token does not grant access to this room")]
    ForbiddenRoom,
    #[error("room_locked")]
    RoomLocked,
    #[error("invalid room password")]
    WrongRoomPassword,
    #[error("cannot delete another user's message")]
    ForbiddenMessage,
    #[error("not found")]
    AdminNotConfigured,
    #[error("room not found")]
    RoomNotFound,
    #[error("user not found")]
    UserNotFound,
    #[error("room or participant not found")]
    TargetNotFound,
    #[error("message not found")]
    MessageNotFound,
    #[error("avatar not found")]
    AvatarNotFound,
    #[error("webhook not found")]
    WebhookNotFound,
    #[error("maximum webhook limit reached")]
    WebhookLimitReached,
    #[error("message id already exists")]
    MessageConflict,
    #[error("account_already_claimed")]
    AccountAlreadyClaimed,
    #[error("maximum room limit reached")]
    RoomLimitReached,
    #[error("cannot delete the last room")]
    CannotDeleteLastRoom,
    #[error("image exceeds upload limit")]
    PayloadTooLarge,
    #[error("invalid room invite")]
    InvalidRoomInvite,
    #[error("rate limit exceeded")]
    RateLimited,
    #[error("{0}")]
    Invalid(&'static str),
    #[error("{0}")]
    InvalidAvatar(String),
    #[error("could not issue token")]
    TokenFailure,
    #[error("could not generate credentials")]
    SecretGenerationFailure,
    #[error("room directory unavailable")]
    DirectoryFailure,
    #[error("livekit moderation failed")]
    ModerationFailure,
    #[error("storage unavailable")]
    ChatUnavailable,
    #[error("storage failure")]
    ChatStoreFailure,
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = match self {
            Self::MalformedBody | Self::Invalid(_) | Self::InvalidAvatar(_) => {
                StatusCode::BAD_REQUEST
            }
            Self::Unauthorized
            | Self::InvalidAdminPassword
            | Self::InvalidDeviceSecret
            | Self::InvalidRecoveryCode
            | Self::AccountRequired
            | Self::InvalidToken => StatusCode::UNAUTHORIZED,
            Self::ForbiddenAdmin
            | Self::ForbiddenRoom
            | Self::ForbiddenMessage
            | Self::RoomLocked
            | Self::WrongRoomPassword
            | Self::InvalidRoomInvite => StatusCode::FORBIDDEN,
            Self::AdminNotConfigured
            | Self::RoomNotFound
            | Self::UserNotFound
            | Self::TargetNotFound
            | Self::MessageNotFound
            | Self::AvatarNotFound
            | Self::WebhookNotFound => StatusCode::NOT_FOUND,
            Self::MessageConflict
            | Self::AccountAlreadyClaimed
            | Self::RoomLimitReached
            | Self::WebhookLimitReached
            | Self::CannotDeleteLastRoom => StatusCode::CONFLICT,
            Self::PayloadTooLarge => StatusCode::PAYLOAD_TOO_LARGE,
            Self::RateLimited => StatusCode::TOO_MANY_REQUESTS,
            Self::TokenFailure | Self::SecretGenerationFailure | Self::ChatStoreFailure => {
                StatusCode::INTERNAL_SERVER_ERROR
            }
            Self::DirectoryFailure | Self::ModerationFailure => StatusCode::BAD_GATEWAY,
            Self::ChatUnavailable => StatusCode::SERVICE_UNAVAILABLE,
        };
        let body = ErrorResponse {
            error: self.to_string(),
        };
        (status, Json(body)).into_response()
    }
}

async fn health(State(state): State<AppState>) -> Result<&'static str, ApiError> {
    let chat = state.chat.as_ref().ok_or(ApiError::ChatUnavailable)?;
    chat.room_records().await.map_err(|err| {
        tracing::error!(%err, "health check database read failed");
        ApiError::ChatUnavailable
    })?;
    Ok("ok")
}

struct RoomClaims {
    sender_id: String,
    sender_name: String,
}

fn verify_bearer_claims(config: &Config, headers: &HeaderMap) -> Result<Claims, ApiError> {
    let header = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .ok_or(ApiError::InvalidToken)?;
    let (scheme, token) = header.split_once(' ').ok_or(ApiError::InvalidToken)?;
    let token = token.trim();
    if !scheme.eq_ignore_ascii_case("bearer") || token.is_empty() {
        return Err(ApiError::InvalidToken);
    }
    let claims = verify_token(&config.livekit_api_key, &config.livekit_api_secret, token)
        .map_err(|_| ApiError::InvalidToken)?;
    if claims.sub.trim().is_empty() {
        return Err(ApiError::InvalidToken);
    }
    Ok(claims)
}

fn authenticate_room(
    config: &Config,
    headers: &HeaderMap,
    room: &str,
) -> Result<RoomClaims, ApiError> {
    let claims = verify_bearer_claims(config, headers)?;

    validate_room_name(room).map_err(|_| ApiError::Invalid("invalid room name"))?;
    if !claims.video.room_join || claims.video.room != room {
        return Err(ApiError::ForbiddenRoom);
    }

    Ok(RoomClaims {
        sender_id: claims.sub,
        sender_name: claims.name,
    })
}

struct ModerationActor {
    actor_id: String,
    role: ModerationRole,
}

enum ModerationRole {
    GlobalAdmin,
    RoomModerator(HashSet<String>),
}

impl ModerationActor {
    fn is_global_admin(&self) -> bool {
        matches!(self.role, ModerationRole::GlobalAdmin)
    }

    fn can_moderate(&self, room: &str) -> bool {
        match &self.role {
            ModerationRole::GlobalAdmin => true,
            ModerationRole::RoomModerator(rooms) => rooms.contains(room),
        }
    }
}

async fn authenticate_device_secret(
    state: &AppState,
    secret: &str,
    display_name: Option<&str>,
) -> Result<String, ApiError> {
    if validate_device_secret(secret).is_err() {
        return Err(ApiError::InvalidDeviceSecret);
    }
    let chat = state.chat.as_ref().ok_or(ApiError::ChatUnavailable)?;
    let secret_hash = crate::secrets::hash_device_secret(secret);
    let updated_name = display_name.map(|name| name.trim().to_owned());
    chat.authenticate_device(secret_hash, crate::store::now_unix_ms(), updated_name)
        .await
        .map_err(|err| {
            tracing::error!(%err, "device authentication lookup failed");
            ApiError::ChatStoreFailure
        })?
        .ok_or(ApiError::InvalidDeviceSecret)
}

/// Resolves caller identity: `device_secret` overrides `client_id` and refreshes device metadata;
/// without it, falls back to `client_id` only while `ZENHA_REQUIRE_ACCOUNT` is disabled.
async fn resolve_request_identity(
    state: &AppState,
    device_secret: Option<&str>,
    client_id: &str,
    display_name: Option<&str>,
) -> Result<(String, bool), ApiError> {
    if let Some(secret) = device_secret {
        let user_id = authenticate_device_secret(state, secret, display_name).await?;
        return Ok((user_id, true));
    }
    if state.config.require_account {
        return Err(ApiError::AccountRequired);
    }
    validate_client_id(client_id).map_err(|_| ApiError::Invalid("invalid client id"))?;
    Ok((client_id.to_owned(), false))
}

async fn authenticate_moderation(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<ModerationActor, ApiError> {
    if state.config.admin_code_hash.is_none() && state.chat.is_none() {
        return Err(ApiError::AdminNotConfigured);
    }
    let claims = verify_bearer_claims(&state.config, headers)?;
    if !crate::token::is_admin_claims(&claims) {
        return Err(ApiError::ForbiddenAdmin);
    }
    let account_chat = state
        .chat
        .as_ref()
        .filter(|_| crate::token::is_account_admin_claims(&claims));
    let Some(chat) = account_chat else {
        // Password-only admin JWTs stay global admins while the admin password is configured.
        if state.config.admin_code_hash.is_none() {
            return Err(ApiError::AdminNotConfigured);
        }
        return Ok(ModerationActor {
            actor_id: claims.sub,
            role: ModerationRole::GlobalAdmin,
        });
    };
    let device_user = match claims.attributes.get(crate::token::ADMIN_DEVICE_ATTR) {
        Some(hash) => chat.lookup_device_user(hash.clone()).await.map_err(|err| {
            tracing::error!(%err, "moderator device lookup failed");
            ApiError::ChatStoreFailure
        })?,
        None => None,
    };
    if device_user.as_ref() != Some(&claims.sub) {
        return Err(ApiError::InvalidToken);
    }
    let roles = chat
        .get_user_roles(claims.sub.clone())
        .await
        .map_err(|err| {
            tracing::error!(%err, "loading moderator roles failed");
            ApiError::ChatStoreFailure
        })?;
    if roles.is_admin {
        Ok(ModerationActor {
            actor_id: claims.sub,
            role: ModerationRole::GlobalAdmin,
        })
    } else if !roles.moderated_rooms.is_empty() {
        Ok(ModerationActor {
            actor_id: claims.sub,
            role: ModerationRole::RoomModerator(roles.moderated_rooms),
        })
    } else {
        Err(ApiError::ForbiddenAdmin)
    }
}

async fn authenticate_global_admin(
    state: &AppState,
    headers: &HeaderMap,
) -> Result<String, ApiError> {
    let actor = authenticate_moderation(state, headers).await?;
    if !actor.is_global_admin() {
        return Err(ApiError::ForbiddenAdmin);
    }
    Ok(actor.actor_id)
}

/// Rooms in list order; without a database, they come from `ZENHA_ROOM_LIST`, with no password or parent room.
async fn room_records(state: &AppState) -> Result<Vec<RoomRecord>, ApiError> {
    match &state.chat {
        Some(chat) => chat.room_records().await.map_err(|err| {
            tracing::error!(%err, "room list lookup failed");
            ApiError::ChatStoreFailure
        }),
        None => Ok(state
            .config
            .rooms
            .iter()
            .enumerate()
            .map(|(position, name)| RoomRecord {
                id: name.clone(),
                title: name.clone(),
                position,
                parent: None,
                password_hash: None,
            })
            .collect()),
    }
}

/// Only failures count, and a known-good code skips the limit, so one wrong
/// client does not lock out others behind the same IP.
async fn verify_invite(state: &AppState, limit_key: &str, provided: &str) -> Result<(), ApiError> {
    let runtime_hash = if let Some(chat) = &state.chat {
        chat.get_invite_code_hash().await.map_err(|err| {
            tracing::error!(%err, "reading runtime invite hash failed");
            ApiError::ChatStoreFailure
        })?
    } else {
        None
    };

    let Some(current_hash) = runtime_hash.or_else(|| state.config.invite_code_hash.clone()) else {
        if invite_matches(&state.config.invite_code, provided) {
            return Ok(());
        }
        return Err(invite_failure(state, limit_key));
    };

    let mac = state.invite_cache.compute_mac(provided);
    if state.invite_cache.matches(&current_hash, &mac) {
        return Ok(());
    }
    if !state.invite_limiter.is_allowed(&[limit_key.to_owned()]) {
        return Err(ApiError::RateLimited);
    }

    if !verify_password_hash(current_hash.clone(), provided.to_owned()).await {
        return Err(invite_failure(state, limit_key));
    }
    state.invite_cache.store(current_hash, mac);
    Ok(())
}

fn invite_failure(state: &AppState, limit_key: &str) -> ApiError {
    let keys = [limit_key.to_owned()];
    if !state.invite_limiter.is_allowed(&keys) {
        return ApiError::RateLimited;
    }
    state.invite_limiter.record(&keys);
    ApiError::Unauthorized
}

async fn verify_password_hash(hash: String, candidate: String) -> bool {
    tokio::task::spawn_blocking(move || verify_password_hash_sync(&hash, &candidate))
        .await
        .unwrap_or(false)
}

fn verify_password_hash_sync(hash: &str, candidate: &str) -> bool {
    PasswordHash::new(hash).is_ok_and(|parsed| {
        Argon2::default()
            .verify_password(candidate.as_bytes(), &parsed)
            .is_ok()
    })
}

fn invite_matches(expected: &str, provided: &str) -> bool {
    let expected = expected.as_bytes();
    let provided = provided.as_bytes();
    let mut diff = expected.len() ^ provided.len();
    // Loop length follows the attacker-supplied input only, never the secret.
    for i in 0..expected.len().max(provided.len()) {
        let a = expected.get(i).copied().unwrap_or(0);
        let b = provided.get(i).copied().unwrap_or(0);
        diff |= usize::from(a ^ b);
    }
    diff.ct_eq(&0).into()
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;

    use zenha_protocol::{
        ACCOUNT_ALREADY_CLAIMED_ERROR, ACCOUNT_REQUIRED_ERROR, INVALID_DEVICE_SECRET_ERROR,
        INVALID_RECOVERY_CODE_ERROR, ROOM_LOCKED_ERROR,
    };

    use super::test_support::app;
    use super::{ApiError, invite_matches};

    #[test]
    fn protocol_error_codes_match_api_errors() {
        assert_eq!(ApiError::RoomLocked.to_string(), ROOM_LOCKED_ERROR);
        assert_eq!(
            ApiError::AccountAlreadyClaimed.to_string(),
            ACCOUNT_ALREADY_CLAIMED_ERROR
        );
        assert_eq!(
            ApiError::AccountRequired.to_string(),
            ACCOUNT_REQUIRED_ERROR
        );
        assert_eq!(
            ApiError::InvalidDeviceSecret.to_string(),
            INVALID_DEVICE_SECRET_ERROR
        );
        assert_eq!(
            ApiError::InvalidRecoveryCode.to_string(),
            INVALID_RECOVERY_CODE_ERROR
        );
        assert_eq!(
            ApiError::InvalidRoomInvite.to_string(),
            zenha_protocol::INVALID_ROOM_INVITE_ERROR
        );
    }

    #[tokio::test]
    async fn health_returns_ok() {
        let request = Request::builder()
            .uri("/health")
            .body(Body::empty())
            .unwrap();
        let response = app().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn health_fails_without_database() {
        let state = super::test_support::state_with(
            super::test_support::test_config(),
            super::test_support::default_fake_dir(),
            None,
            std::time::Duration::ZERO,
        );
        let request = Request::builder()
            .uri("/health")
            .body(Body::empty())
            .unwrap();
        let response = super::router(state).oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
    }

    #[tokio::test]
    async fn repeated_wrong_invites_are_limited_per_ip_but_known_code_still_works() {
        let mut config = super::test_support::test_config();
        config.invite_code_hash = Some(crate::config::hash_secret("convite-2026").unwrap());
        let state = super::test_support::state_with(
            config,
            super::test_support::default_fake_dir(),
            None,
            std::time::Duration::ZERO,
        );
        let check = |ip: &'static str, code: &'static str| super::verify_invite(&state, ip, code);
        assert!(check("ip:a", "convite-2026").await.is_ok());
        state
            .invite_limiter
            .record(&vec!["ip:a".to_owned(); super::INVITE_FAILURE_RATE_LIMIT]);
        assert!(matches!(
            check("ip:a", "errado").await,
            Err(ApiError::RateLimited)
        ));
        assert!(matches!(
            check("ip:b", "errado").await,
            Err(ApiError::Unauthorized)
        ));
        assert!(check("ip:a", "convite-2026").await.is_ok());
    }

    #[test]
    fn invite_comparison() {
        assert!(invite_matches("abc", "abc"));
        assert!(!invite_matches("abc", "abd"));
        assert!(!invite_matches("abc", "ab"));
        assert!(!invite_matches("abc", "abc\0"));
        assert!(!invite_matches("abc", ""));
    }

    #[tokio::test]
    async fn invite_cache_hits_on_repeat_rejects_wrong_and_clears_on_rotation() {
        let hash1 = crate::config::hash_secret("invite-one-2026").unwrap();
        let hash2 = crate::config::hash_secret("invite-two-2026").unwrap();

        let mut config = super::test_support::test_config();
        config.invite_code = String::new();
        config.invite_code_hash = Some(hash1);
        let store = super::test_support::seeded_store(&config.rooms);
        let state = super::test_support::state_with(
            config,
            super::test_support::default_fake_dir(),
            Some(store.clone()),
            std::time::Duration::ZERO,
        );

        assert!(super::verify_invite(&state, "ip:t", "wrong").await.is_err());
        assert_eq!(state.invite_cache.hits(), 0);

        // First valid check verifies Argon2 and populates the cache.
        assert!(
            super::verify_invite(&state, "ip:t", "invite-one-2026")
                .await
                .is_ok()
        );
        assert_eq!(state.invite_cache.hits(), 0);

        // Second valid check hits the cache without running Argon2.
        assert!(
            super::verify_invite(&state, "ip:t", "invite-one-2026")
                .await
                .is_ok()
        );
        assert_eq!(state.invite_cache.hits(), 1);

        // Wrong invite still fails when cache is populated.
        assert!(super::verify_invite(&state, "ip:t", "wrong").await.is_err());
        assert_eq!(state.invite_cache.hits(), 1);

        // Rotating runtime hash invalidates the old invite even before clear, and clear drops it.
        store.set_invite_code_hash(hash2).await.unwrap();
        state.invite_cache.clear();
        assert!(
            super::verify_invite(&state, "ip:t", "invite-one-2026")
                .await
                .is_err()
        );
        assert!(
            super::verify_invite(&state, "ip:t", "invite-two-2026")
                .await
                .is_ok()
        );
        assert_eq!(state.invite_cache.hits(), 1);
        assert!(
            super::verify_invite(&state, "ip:t", "invite-two-2026")
                .await
                .is_ok()
        );
        assert_eq!(state.invite_cache.hits(), 2);
    }
}
