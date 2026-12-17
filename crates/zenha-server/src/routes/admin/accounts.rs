//! Global admin routes for users, room roles (moderators/members), recovery tickets and devices.

use axum::Json;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use zenha_protocol::{
    AdminUsersResponse, RECOVERY_TICKET_TTL_MS, RecoveryTicketResponse, RoomUsersResponse,
    validate_client_id, validate_room_name,
};

use crate::secrets::{generate_recovery_code, hash_recovery_code};
use crate::store::{RoomAccessOutcome, now_unix_ms};

use super::super::{ApiError, AppState, authenticate_global_admin};

pub(in super::super) async fn admin_list_users(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<AdminUsersResponse>, ApiError> {
    authenticate_global_admin(&state, &headers).await?;
    let chat = state.chat.as_ref().ok_or(ApiError::ChatUnavailable)?;
    let users = chat.list_users().await.map_err(|err| {
        tracing::error!(%err, "user list failed");
        ApiError::ChatStoreFailure
    })?;
    Ok(Json(AdminUsersResponse { users }))
}

pub(in super::super) async fn admin_create_recovery_ticket(
    State(state): State<AppState>,
    Path(user_id): Path<String>,
    headers: HeaderMap,
) -> Result<(StatusCode, Json<RecoveryTicketResponse>), ApiError> {
    let admin_id = authenticate_global_admin(&state, &headers).await?;
    validate_client_id(&user_id).map_err(|_| ApiError::Invalid("invalid user id"))?;
    let chat = state.chat.as_ref().ok_or(ApiError::ChatUnavailable)?;

    let code = generate_recovery_code().map_err(|err| {
        tracing::error!(%err, "generating recovery ticket failed");
        ApiError::SecretGenerationFailure
    })?;
    let code_hash = hash_recovery_code(&code).ok_or_else(|| {
        tracing::error!("generated recovery ticket failed normalization");
        ApiError::SecretGenerationFailure
    })?;
    let now = now_unix_ms();
    let expires_at_unix_ms = now.saturating_add(RECOVERY_TICKET_TTL_MS);

    let created = chat
        .create_recovery_ticket(user_id.clone(), code_hash, expires_at_unix_ms, now)
        .await
        .map_err(|err| {
            tracing::error!(%err, "creating recovery ticket failed");
            ApiError::ChatStoreFailure
        })?;
    if !created {
        return Err(ApiError::UserNotFound);
    }

    tracing::info!(%admin_id, target = %user_id, "admin created recovery ticket");
    Ok((
        StatusCode::CREATED,
        Json(RecoveryTicketResponse {
            code,
            expires_at_unix_ms,
        }),
    ))
}

pub(in super::super) async fn admin_unlink_user_devices(
    State(state): State<AppState>,
    Path(user_id): Path<String>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    let admin_id = authenticate_global_admin(&state, &headers).await?;
    validate_client_id(&user_id).map_err(|_| ApiError::Invalid("invalid user id"))?;
    let chat = state.chat.as_ref().ok_or(ApiError::ChatUnavailable)?;

    let Some(removed) = chat
        .unlink_user_devices(user_id.clone())
        .await
        .map_err(|err| {
            tracing::error!(%err, "unlinking user devices failed");
            ApiError::ChatStoreFailure
        })?
    else {
        return Err(ApiError::UserNotFound);
    };

    tracing::info!(%admin_id, target = %user_id, removed, "admin unlinked user devices");
    Ok(StatusCode::NO_CONTENT)
}

pub(in super::super) async fn admin_list_room_moderators(
    State(state): State<AppState>,
    Path(room): Path<String>,
    headers: HeaderMap,
) -> Result<Json<RoomUsersResponse>, ApiError> {
    authenticate_global_admin(&state, &headers).await?;
    validate_room_name(&room).map_err(|_| ApiError::Invalid("invalid room name"))?;
    let chat = state.chat.as_ref().ok_or(ApiError::ChatUnavailable)?;
    let user_ids = chat
        .list_room_moderators(room)
        .await
        .map_err(|err| {
            tracing::error!(%err, "listing room moderators failed");
            ApiError::ChatStoreFailure
        })?
        .ok_or(ApiError::RoomNotFound)?;
    Ok(Json(RoomUsersResponse { user_ids }))
}

pub(in super::super) async fn admin_add_room_moderator(
    State(state): State<AppState>,
    Path((room, user_id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    let admin_id = authenticate_global_admin(&state, &headers).await?;
    validate_room_name(&room).map_err(|_| ApiError::Invalid("invalid room name"))?;
    validate_client_id(&user_id).map_err(|_| ApiError::Invalid("invalid user id"))?;
    let chat = state.chat.as_ref().ok_or(ApiError::ChatUnavailable)?;
    match chat
        .add_room_moderator(room.clone(), user_id.clone())
        .await
        .map_err(|err| {
            tracing::error!(%err, "adding room moderator failed");
            ApiError::ChatStoreFailure
        })? {
        RoomAccessOutcome::Updated => {
            tracing::info!(%admin_id, %room, target = %user_id, "admin added room moderator");
            Ok(StatusCode::NO_CONTENT)
        }
        RoomAccessOutcome::RoomNotFound => Err(ApiError::RoomNotFound),
        RoomAccessOutcome::UserNotFound => Err(ApiError::UserNotFound),
    }
}

pub(in super::super) async fn admin_remove_room_moderator(
    State(state): State<AppState>,
    Path((room, user_id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    let admin_id = authenticate_global_admin(&state, &headers).await?;
    validate_room_name(&room).map_err(|_| ApiError::Invalid("invalid room name"))?;
    validate_client_id(&user_id).map_err(|_| ApiError::Invalid("invalid user id"))?;
    let chat = state.chat.as_ref().ok_or(ApiError::ChatUnavailable)?;
    chat.remove_room_moderator(room.clone(), user_id.clone())
        .await
        .map_err(|err| {
            tracing::error!(%err, "removing room moderator failed");
            ApiError::ChatStoreFailure
        })?
        .ok_or(ApiError::RoomNotFound)?;
    tracing::info!(%admin_id, %room, target = %user_id, "admin removed room moderator");
    Ok(StatusCode::NO_CONTENT)
}

pub(in super::super) async fn admin_list_room_members(
    State(state): State<AppState>,
    Path(room): Path<String>,
    headers: HeaderMap,
) -> Result<Json<RoomUsersResponse>, ApiError> {
    authenticate_global_admin(&state, &headers).await?;
    validate_room_name(&room).map_err(|_| ApiError::Invalid("invalid room name"))?;
    let chat = state.chat.as_ref().ok_or(ApiError::ChatUnavailable)?;
    let user_ids = chat
        .list_room_members(room)
        .await
        .map_err(|err| {
            tracing::error!(%err, "listing room members failed");
            ApiError::ChatStoreFailure
        })?
        .ok_or(ApiError::RoomNotFound)?;
    Ok(Json(RoomUsersResponse { user_ids }))
}

pub(in super::super) async fn admin_add_room_member(
    State(state): State<AppState>,
    Path((room, user_id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    let admin_id = authenticate_global_admin(&state, &headers).await?;
    validate_room_name(&room).map_err(|_| ApiError::Invalid("invalid room name"))?;
    validate_client_id(&user_id).map_err(|_| ApiError::Invalid("invalid user id"))?;
    let chat = state.chat.as_ref().ok_or(ApiError::ChatUnavailable)?;
    match chat
        .add_room_member(room.clone(), user_id.clone())
        .await
        .map_err(|err| {
            tracing::error!(%err, "adding room member failed");
            ApiError::ChatStoreFailure
        })? {
        RoomAccessOutcome::Updated => {
            tracing::info!(%admin_id, %room, target = %user_id, "admin added room member");
            Ok(StatusCode::NO_CONTENT)
        }
        RoomAccessOutcome::RoomNotFound => Err(ApiError::RoomNotFound),
        RoomAccessOutcome::UserNotFound => Err(ApiError::UserNotFound),
    }
}

pub(in super::super) async fn admin_remove_room_member(
    State(state): State<AppState>,
    Path((room, user_id)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    let admin_id = authenticate_global_admin(&state, &headers).await?;
    validate_room_name(&room).map_err(|_| ApiError::Invalid("invalid room name"))?;
    validate_client_id(&user_id).map_err(|_| ApiError::Invalid("invalid user id"))?;
    let chat = state.chat.as_ref().ok_or(ApiError::ChatUnavailable)?;
    chat.remove_room_member(room.clone(), user_id.clone())
        .await
        .map_err(|err| {
            tracing::error!(%err, "removing room member failed");
            ApiError::ChatStoreFailure
        })?
        .ok_or(ApiError::RoomNotFound)?;
    tracing::info!(%admin_id, %room, target = %user_id, "admin removed room member");
    Ok(StatusCode::NO_CONTENT)
}
