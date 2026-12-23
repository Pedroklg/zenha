//! Account registration, recovery and recovery-code rotation routes (`/account/*`).

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::HeaderMap;
use uuid::Uuid;
use zenha_protocol::{
    AccountResponse, DEVICE_LINK_TTL_MS, DeviceLinkRequest, LinkDeviceRequest, LinkDeviceResponse,
    RecoverAccountRequest, RecoveryCodeResponse, RecoveryTicketResponse, RegisterAccountRequest,
    RotateRecoveryCodeRequest, validate_client_id, validate_device_secret, validate_display_name,
};

use crate::secrets::{
    generate_device_secret, generate_recovery_code, hash_device_secret, hash_recovery_code,
};
use crate::store::{RegisterOutcome, now_unix_ms};

use super::admin::{OptionalPeerIp, ip_rate_limit_key};
use super::{ApiError, AppState, verify_invite};

fn generate_credentials() -> Result<(String, String, String, String, String), ApiError> {
    let device_id = Uuid::new_v4().simple().to_string();
    let device_secret = generate_device_secret().map_err(|err| {
        tracing::error!(%err, "generating device secret failed");
        ApiError::SecretGenerationFailure
    })?;
    let recovery_code = generate_recovery_code().map_err(|err| {
        tracing::error!(%err, "generating recovery code failed");
        ApiError::SecretGenerationFailure
    })?;
    let secret_hash = hash_device_secret(&device_secret);
    let recovery_hash = hash_recovery_code(&recovery_code).ok_or_else(|| {
        tracing::error!("generated recovery code failed normalization");
        ApiError::SecretGenerationFailure
    })?;
    Ok((
        device_id,
        device_secret,
        secret_hash,
        recovery_code,
        recovery_hash,
    ))
}

async fn reject_code(state: &AppState, limit_keys: &[String], operation: &str) -> ApiError {
    state.account_recover_limiter.record(limit_keys);
    tracing::warn!(operation, "account code rejected");
    if !state.admin_failure_delay.is_zero() {
        tokio::time::sleep(state.admin_failure_delay).await;
    }
    ApiError::InvalidRecoveryCode
}

pub(super) async fn register_account(
    State(state): State<AppState>,
    OptionalPeerIp(peer_ip): OptionalPeerIp,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<AccountResponse>, ApiError> {
    let request: RegisterAccountRequest =
        serde_json::from_slice(&body).map_err(|_| ApiError::MalformedBody)?;
    let limit_key = ip_rate_limit_key(peer_ip, &headers);
    if !state.account_register_limiter.check(&limit_key) {
        tracing::warn!("account register rate limited");
        return Err(ApiError::RateLimited);
    }
    verify_invite(
        &state,
        &ip_rate_limit_key(peer_ip, &headers),
        &request.invite_code,
    )
    .await?;
    validate_client_id(&request.client_id).map_err(|_| ApiError::Invalid("invalid client id"))?;
    validate_display_name(&request.display_name)
        .map_err(|_| ApiError::Invalid("invalid display name"))?;
    let chat = state.chat.as_ref().ok_or(ApiError::ChatUnavailable)?;

    let (device_id, device_secret, secret_hash, recovery_code, recovery_hash) =
        generate_credentials()?;
    let user_id = request.client_id;
    let outcome = chat
        .register_account(
            user_id.clone(),
            device_id,
            secret_hash,
            recovery_hash,
            request.display_name.trim().to_owned(),
            now_unix_ms(),
        )
        .await
        .map_err(|err| {
            tracing::error!(%err, "account registration failed");
            ApiError::ChatStoreFailure
        })?;

    match outcome {
        RegisterOutcome::Registered => {
            tracing::info!(%user_id, "account registered");
            Ok(Json(AccountResponse {
                user_id,
                device_secret,
                recovery_code,
            }))
        }
        RegisterOutcome::AlreadyClaimed => Err(ApiError::AccountAlreadyClaimed),
    }
}

pub(super) async fn recover_account(
    State(state): State<AppState>,
    OptionalPeerIp(peer_ip): OptionalPeerIp,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<AccountResponse>, ApiError> {
    let request: RecoverAccountRequest =
        serde_json::from_slice(&body).map_err(|_| ApiError::MalformedBody)?;
    verify_invite(
        &state,
        &ip_rate_limit_key(peer_ip, &headers),
        &request.invite_code,
    )
    .await?;
    validate_display_name(&request.display_name)
        .map_err(|_| ApiError::Invalid("invalid display name"))?;
    let chat = state.chat.as_ref().ok_or(ApiError::ChatUnavailable)?;

    let limit_keys = vec![ip_rate_limit_key(peer_ip, &headers)];
    if !state.account_recover_limiter.is_allowed(&limit_keys) {
        tracing::warn!("account recovery rate limited");
        return Err(ApiError::RateLimited);
    }

    let Some(code_hash) = hash_recovery_code(&request.code) else {
        return Err(reject_code(&state, &limit_keys, "recover").await);
    };

    let (device_id, device_secret, secret_hash, recovery_code, recovery_hash) =
        generate_credentials()?;
    let recovered = chat
        .recover_account(
            code_hash,
            device_id,
            secret_hash,
            recovery_hash,
            request.display_name.trim().to_owned(),
            now_unix_ms(),
        )
        .await
        .map_err(|err| {
            tracing::error!(%err, "account recovery failed");
            ApiError::ChatStoreFailure
        })?;

    let Some(user_id) = recovered else {
        return Err(reject_code(&state, &limit_keys, "recover").await);
    };

    tracing::info!(%user_id, "account recovered");
    Ok(Json(AccountResponse {
        user_id,
        device_secret,
        recovery_code,
    }))
}

pub(super) async fn rotate_recovery_code(
    State(state): State<AppState>,
    OptionalPeerIp(peer_ip): OptionalPeerIp,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<RecoveryCodeResponse>, ApiError> {
    if !state
        .account_register_limiter
        .check(&ip_rate_limit_key(peer_ip, &headers))
    {
        return Err(ApiError::RateLimited);
    }
    let request: RotateRecoveryCodeRequest =
        serde_json::from_slice(&body).map_err(|_| ApiError::MalformedBody)?;
    if validate_device_secret(&request.device_secret).is_err() {
        return Err(ApiError::InvalidDeviceSecret);
    }
    let chat = state.chat.as_ref().ok_or(ApiError::ChatUnavailable)?;

    let recovery_code = generate_recovery_code().map_err(|err| {
        tracing::error!(%err, "generating recovery code failed");
        ApiError::SecretGenerationFailure
    })?;
    let recovery_hash = hash_recovery_code(&recovery_code).ok_or_else(|| {
        tracing::error!("generated recovery code failed normalization");
        ApiError::SecretGenerationFailure
    })?;
    let secret_hash = hash_device_secret(&request.device_secret);

    let Some(user_id) = chat
        .rotate_recovery_code(secret_hash, recovery_hash, now_unix_ms())
        .await
        .map_err(|err| {
            tracing::error!(%err, "recovery code rotation failed");
            ApiError::ChatStoreFailure
        })?
    else {
        return Err(ApiError::InvalidDeviceSecret);
    };

    tracing::info!(%user_id, "recovery code rotated");
    Ok(Json(RecoveryCodeResponse { recovery_code }))
}

pub(super) async fn create_device_link(
    State(state): State<AppState>,
    OptionalPeerIp(peer_ip): OptionalPeerIp,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<RecoveryTicketResponse>, ApiError> {
    if !state
        .account_register_limiter
        .check(&ip_rate_limit_key(peer_ip, &headers))
    {
        return Err(ApiError::RateLimited);
    }
    let request: DeviceLinkRequest =
        serde_json::from_slice(&body).map_err(|_| ApiError::MalformedBody)?;
    validate_device_secret(&request.device_secret).map_err(|_| ApiError::InvalidDeviceSecret)?;
    let chat = state.chat.as_ref().ok_or(ApiError::ChatUnavailable)?;

    let code = generate_recovery_code().map_err(|_| ApiError::SecretGenerationFailure)?;
    let code_hash = hash_recovery_code(&code).ok_or(ApiError::SecretGenerationFailure)?;
    let now = now_unix_ms();
    let expires_at_unix_ms = now.saturating_add(DEVICE_LINK_TTL_MS);
    let user_id = chat
        .create_device_link(
            hash_device_secret(&request.device_secret),
            code_hash,
            expires_at_unix_ms,
            now,
        )
        .await
        .map_err(|err| {
            tracing::error!(%err, "creating device link failed");
            ApiError::ChatStoreFailure
        })?
        .ok_or(ApiError::InvalidDeviceSecret)?;

    tracing::info!(%user_id, "device link created");
    Ok(Json(RecoveryTicketResponse {
        code,
        expires_at_unix_ms,
    }))
}

pub(super) async fn link_device(
    State(state): State<AppState>,
    OptionalPeerIp(peer_ip): OptionalPeerIp,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<LinkDeviceResponse>, ApiError> {
    let request: LinkDeviceRequest =
        serde_json::from_slice(&body).map_err(|_| ApiError::MalformedBody)?;
    let limit_key = ip_rate_limit_key(peer_ip, &headers);
    verify_invite(&state, &limit_key, &request.invite_code).await?;
    let chat = state.chat.as_ref().ok_or(ApiError::ChatUnavailable)?;
    let limit_keys = vec![limit_key];
    if !state.account_recover_limiter.is_allowed(&limit_keys) {
        tracing::warn!("device link rate limited");
        return Err(ApiError::RateLimited);
    }
    let Some(code_hash) = hash_recovery_code(&request.code) else {
        return Err(reject_code(&state, &limit_keys, "link").await);
    };
    let device_secret = generate_device_secret().map_err(|_| ApiError::SecretGenerationFailure)?;
    let linked = chat
        .link_device(
            code_hash,
            Uuid::new_v4().simple().to_string(),
            hash_device_secret(&device_secret),
            now_unix_ms(),
        )
        .await
        .map_err(|err| {
            tracing::error!(%err, "linking device failed");
            ApiError::ChatStoreFailure
        })?;
    let Some((user_id, display_name)) = linked else {
        return Err(reject_code(&state, &limit_keys, "link").await);
    };

    tracing::info!(%user_id, "device linked");
    Ok(Json(LinkDeviceResponse {
        user_id,
        device_secret,
        display_name,
    }))
}

pub(super) async fn devices(
    State(state): State<AppState>,
    OptionalPeerIp(peer_ip): OptionalPeerIp,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<zenha_protocol::DevicesResponse>, ApiError> {
    if !state
        .account_register_limiter
        .check(&ip_rate_limit_key(peer_ip, &headers))
    {
        return Err(ApiError::RateLimited);
    }
    let req: zenha_protocol::DevicesRequest =
        serde_json::from_slice(&body).map_err(|_| ApiError::MalformedBody)?;
    validate_device_secret(&req.device_secret).map_err(|_| ApiError::InvalidDeviceSecret)?;
    let chat = state.chat.as_ref().ok_or(ApiError::ChatUnavailable)?;
    let mut new_code = None;
    let unlink = if let Some(id) = req.unlink {
        let code = generate_recovery_code().map_err(|_| ApiError::SecretGenerationFailure)?;
        let hash = hash_recovery_code(&code).ok_or(ApiError::SecretGenerationFailure)?;
        new_code = Some(code);
        Some((id, hash))
    } else {
        None
    };
    let (devices, code_valid, removed) = chat
        .manage_devices(
            hash_device_secret(&req.device_secret),
            req.cached_code.as_deref().and_then(hash_recovery_code),
            unlink,
        )
        .await
        .map_err(|_| ApiError::ChatStoreFailure)?
        .ok_or(ApiError::InvalidDeviceSecret)?;
    if !removed {
        new_code = None;
    }
    Ok(Json(zenha_protocol::DevicesResponse {
        devices,
        code_valid,
        new_code,
    }))
}

#[cfg(test)]
mod tests;
