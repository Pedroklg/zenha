//! Private rooms added to a server invite: whoever joins with it becomes a member of them.

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::HeaderMap;
use zenha_protocol::{
    AcceptRoomInviteRequest, AcceptRoomInviteResponse, MAX_ROOMS_COUNT, ROOM_INVITE_TTL_MS,
    RoomInviteRequest, RoomInviteResponse,
};

use crate::room_access::{granted_rooms, lock_owners, room_grant};
use crate::store::now_unix_ms;

use super::admin::{OptionalPeerIp, ip_rate_limit_key};
use super::{ApiError, AppState, authenticate_device_secret, room_records, verify_invite};

pub(super) async fn create_room_invite(
    State(state): State<AppState>,
    OptionalPeerIp(peer_ip): OptionalPeerIp,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<RoomInviteResponse>, ApiError> {
    let limit_key = ip_rate_limit_key(peer_ip, &headers);
    if !state.room_invite_limiter.check(&limit_key) {
        return Err(ApiError::RateLimited);
    }
    let request: RoomInviteRequest =
        serde_json::from_slice(&body).map_err(|_| ApiError::MalformedBody)?;
    if request.rooms.is_empty() || request.rooms.len() > MAX_ROOMS_COUNT {
        return Err(ApiError::Invalid("invalid room list"));
    }
    let user_id = authenticate_device_secret(&state, &request.device_secret, None).await?;
    let chat = state.chat.as_ref().ok_or(ApiError::ChatUnavailable)?;
    let member_of = chat
        .user_member_rooms(user_id.clone())
        .await
        .map_err(|err| {
            tracing::error!(%err, "loading room memberships failed");
            ApiError::ChatStoreFailure
        })?;

    let records = room_records(&state).await?;
    let expires = now_unix_ms().saturating_add(ROOM_INVITE_TTL_MS);
    let mut grants: Vec<String> = Vec::with_capacity(request.rooms.len());
    for id in &request.rooms {
        let room = records
            .iter()
            .find(|room| room.id == *id)
            .ok_or(ApiError::RoomNotFound)?;
        let (owner, hash) = lock_owners(&records, room)
            .into_iter()
            .find(|(owner, _)| member_of.contains(*owner))
            .ok_or(ApiError::RoomLocked)?;
        let grant = room_grant(&state.config.livekit_api_secret, owner, hash, expires);
        if !grants.contains(&grant) {
            grants.push(grant);
        }
    }
    tracing::info!(%user_id, rooms = grants.len(), "room invite created");
    Ok(Json(RoomInviteResponse {
        code: grants.join(","),
    }))
}

pub(super) async fn accept_room_invite(
    State(state): State<AppState>,
    OptionalPeerIp(peer_ip): OptionalPeerIp,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<AcceptRoomInviteResponse>, ApiError> {
    let request: AcceptRoomInviteRequest =
        serde_json::from_slice(&body).map_err(|_| ApiError::MalformedBody)?;
    let limit_key = ip_rate_limit_key(peer_ip, &headers);
    verify_invite(&state, &limit_key, &request.invite_code).await?;
    if !state.room_invite_limiter.check(&limit_key) {
        return Err(ApiError::RateLimited);
    }
    let user_id = authenticate_device_secret(&state, &request.device_secret, None).await?;
    let chat = state.chat.as_ref().ok_or(ApiError::ChatUnavailable)?;

    let records = room_records(&state).await?;
    let rooms = granted_rooms(
        &state.config.livekit_api_secret,
        &records,
        &request.code,
        now_unix_ms(),
    );
    if rooms.is_empty() {
        return Err(ApiError::InvalidRoomInvite);
    }
    for room in &rooms {
        chat.record_room_member(room.clone(), user_id.clone())
            .await
            .map_err(|err| {
                tracing::error!(%err, "recording room membership failed");
                ApiError::ChatStoreFailure
            })?;
    }
    tracing::info!(%user_id, rooms = rooms.len(), "room invite accepted");
    Ok(Json(AcceptRoomInviteResponse { rooms }))
}

#[cfg(test)]
mod tests {
    use axum::Router;
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use serde::Serialize;
    use tower::ServiceExt;
    use zenha_protocol::{
        AccountResponse, DEVICE_SECRET_HEADER, INVALID_DEVICE_SECRET_ERROR,
        INVALID_ROOM_INVITE_ERROR, ROOM_LOCKED_ERROR, RegisterAccountRequest, RoomsResponse,
        UnlockRoomRequest,
    };

    use crate::store::RoomUpdate;

    use super::super::rate_limit::ROOM_INVITE_RATE_LIMIT;
    use super::super::test_support::{
        INVITE, body_bytes, error_message, locked_app, locked_store, rooms_request,
    };
    use super::*;

    async fn post(app: &Router, uri: &str, body: &impl Serialize) -> axum::response::Response {
        let request = Request::builder()
            .method("POST")
            .uri(uri)
            .header("content-type", "application/json")
            .body(Body::from(serde_json::to_string(body).unwrap()))
            .unwrap();
        app.clone().oneshot(request).await.unwrap()
    }

    async fn register(app: &Router, client_id: &str) -> String {
        let request = RegisterAccountRequest {
            invite_code: INVITE.to_owned(),
            client_id: client_id.to_owned(),
            display_name: client_id.to_owned(),
        };
        let response = post(app, "/account/register", &request).await;
        assert_eq!(response.status(), StatusCode::OK);
        serde_json::from_slice::<AccountResponse>(&body_bytes(response).await)
            .unwrap()
            .device_secret
    }

    async fn create(app: &Router, secret: &str, rooms: &[&str]) -> axum::response::Response {
        let request = RoomInviteRequest {
            device_secret: secret.to_owned(),
            rooms: rooms.iter().map(|room| (*room).to_owned()).collect(),
        };
        post(app, "/room-invites", &request).await
    }

    async fn accept(
        app: &Router,
        secret: &str,
        invite: &str,
        code: &str,
    ) -> axum::response::Response {
        let request = AcceptRoomInviteRequest {
            invite_code: invite.to_owned(),
            device_secret: secret.to_owned(),
            code: code.to_owned(),
        };
        post(app, "/room-invites/accept", &request).await
    }

    async fn unlocked(app: &Router, secret: &str) -> Vec<String> {
        let mut request = rooms_request(Some(INVITE));
        request
            .headers_mut()
            .insert(DEVICE_SECRET_HEADER, secret.parse().unwrap());
        let response = app.clone().oneshot(request).await.unwrap();
        serde_json::from_slice::<RoomsResponse>(&body_bytes(response).await)
            .unwrap()
            .rooms
            .into_iter()
            .filter(|room| room.unlocked)
            .map(|room| room.name)
            .collect()
    }

    #[tokio::test]
    async fn a_member_adds_rooms_to_the_invite_and_the_guest_becomes_a_member() {
        let store = locked_store().await;
        let app = locked_app(&store);
        let member = register(&app, "ana").await;
        let guest = register(&app, "bia").await;

        let response = create(&app, &member, &["geral"]).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert_eq!(error_message(response).await, ROOM_LOCKED_ERROR);

        let unlock = UnlockRoomRequest {
            invite_code: INVITE.to_owned(),
            password: "senha-vip".to_owned(),
            device_secret: Some(member.clone()),
        };
        let response = post(&app, "/rooms/geral/unlock", &unlock).await;
        assert_eq!(response.status(), StatusCode::OK);

        // "filha" inherits the lock of "geral", so both ask for the same membership.
        let response = create(&app, &member, &["filha", "geral"]).await;
        assert_eq!(response.status(), StatusCode::OK);
        let code = serde_json::from_slice::<RoomInviteResponse>(&body_bytes(response).await)
            .unwrap()
            .code;
        assert_eq!(code.matches(',').count(), 0);

        assert!(unlocked(&app, &guest).await.is_empty());
        let response = accept(&app, &guest, "convite-errado", &code).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        let response = accept(&app, &guest, INVITE, &code).await;
        assert_eq!(response.status(), StatusCode::OK);
        assert_eq!(unlocked(&app, &guest).await, ["geral", "filha"]);

        let late = register(&app, "caio").await;
        let update = RoomUpdate {
            password_hash: Some(Some(crate::config::hash_secret("senha-nova").unwrap())),
            ..RoomUpdate::default()
        };
        store.update_room("geral".to_owned(), update).await.unwrap();
        let response = accept(&app, &late, INVITE, &code).await;
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert_eq!(error_message(response).await, INVALID_ROOM_INVITE_ERROR);
        assert!(unlocked(&app, &late).await.is_empty());
    }

    #[tokio::test]
    async fn room_invites_need_a_linked_device_and_an_existing_private_room() {
        let store = locked_store().await;
        let app = locked_app(&store);
        for response in [
            create(&app, "desconhecido", &["geral"]).await,
            accept(&app, "desconhecido", INVITE, "geral.1.abc").await,
        ] {
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
            assert_eq!(error_message(response).await, INVALID_DEVICE_SECRET_ERROR);
        }
        let member = register(&app, "ana").await;
        for (rooms, status) in [
            (&[][..], StatusCode::BAD_REQUEST),
            (&["sumiu"][..], StatusCode::NOT_FOUND),
            (&["jogos"][..], StatusCode::FORBIDDEN),
        ] {
            assert_eq!(create(&app, &member, rooms).await.status(), status);
        }
    }

    #[tokio::test]
    async fn room_invites_are_limited_without_blocking_new_accounts() {
        let store = locked_store().await;
        let app = locked_app(&store);
        for _ in 0..ROOM_INVITE_RATE_LIMIT {
            let response = create(&app, "desconhecido", &["geral"]).await;
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
        }
        for response in [
            create(&app, "desconhecido", &["geral"]).await,
            accept(&app, "desconhecido", INVITE, "geral.1.abc").await,
        ] {
            assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
        }
        register(&app, "ana").await;
    }
}
