//! Room listing and occupants via `GET /rooms` and unlocking a password-protected room.

use std::collections::{HashMap, HashSet};
use std::time::Instant;

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::HeaderMap;
use zenha_protocol::{
    DEVICE_SECRET_HEADER, ROOM_KEYS_HEADER, RoomSummary, RoomsResponse, UnlockRoomRequest,
    UnlockRoomResponse, VoiceState, parse_room_keys, validate_device_secret, validate_room_name,
};

use crate::directory::Occupant;
use crate::room_access::{key_matches, lock_owners, room_key};
use crate::store::RoomRecord;

use super::admin::{OptionalPeerIp, ip_rate_limit_key, resolved_client_ip};
use super::{
    ApiError, AppState, authenticate_device_secret, authenticate_moderation, room_records,
    verify_invite, verify_password_hash,
};

pub(super) const INVITE_HEADER: &str = "x-invite-code";

async fn fetch_rooms_occupants(
    state: &AppState,
    records: &[RoomRecord],
) -> Result<Vec<Vec<Occupant>>, ApiError> {
    if let Some(cache) = &state.occupants_cache {
        let room_ids: Vec<String> = records.iter().map(|r| r.id.clone()).collect();
        if let Some(cached) = cache.get_if_fresh(&room_ids, Instant::now()) {
            return Ok(cached);
        }
    }

    let mut join_set = tokio::task::JoinSet::new();
    for (idx, record) in records.iter().enumerate() {
        let directory = state.directory.clone();
        let room_id = record.id.clone();
        join_set.spawn(async move {
            let result = directory.participants(&room_id).await;
            (idx, room_id, result)
        });
    }

    let mut results: Vec<Option<Vec<Occupant>>> = vec![None; records.len()];
    while let Some(joined) = join_set.join_next().await {
        let (idx, room_id, res) = joined.map_err(|err| {
            tracing::warn!(%err, "room lookup task failed");
            ApiError::DirectoryFailure
        })?;
        let occupants = res.map_err(|err| {
            tracing::warn!(room = %room_id, %err, "room lookup failed");
            ApiError::DirectoryFailure
        })?;
        if let Some(slot) = results.get_mut(idx) {
            *slot = Some(occupants);
        }
    }

    let ordered: Vec<Vec<Occupant>> = results.into_iter().map(Option::unwrap_or_default).collect();

    if let Some(cache) = &state.occupants_cache {
        let entries = records
            .iter()
            .zip(ordered.iter())
            .map(|(record, occupants)| (record.id.clone(), occupants.clone()))
            .collect();
        cache.replace_all(entries, Instant::now());
    }

    Ok(ordered)
}

pub(super) async fn list_rooms(
    State(state): State<AppState>,
    OptionalPeerIp(peer_ip): OptionalPeerIp,
    headers: HeaderMap,
) -> Result<Json<RoomsResponse>, ApiError> {
    let provided = headers
        .get(INVITE_HEADER)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default();
    verify_invite(&state, &ip_rate_limit_key(peer_ip, &headers), provided).await?;
    let moderator = match authenticate_moderation(&state, &headers).await {
        Ok(actor) => Some(actor),
        Err(ApiError::ChatStoreFailure) => return Err(ApiError::ChatStoreFailure),
        Err(_) => None,
    };

    let member_rooms = match (
        state.chat.as_ref(),
        headers
            .get(DEVICE_SECRET_HEADER)
            .and_then(|value| value.to_str().ok())
            .filter(|secret| validate_device_secret(secret).is_ok()),
    ) {
        (Some(chat), Some(secret)) => {
            let hash = crate::secrets::hash_device_secret(secret);
            match chat.lookup_device_user(hash).await {
                Ok(Some(user_id)) => chat.user_member_rooms(user_id).await.map_err(|err| {
                    tracing::error!(%err, "loading room memberships failed");
                    ApiError::ChatStoreFailure
                })?,
                Ok(None) => HashSet::new(),
                Err(err) => {
                    tracing::error!(%err, "device lookup failed");
                    return Err(ApiError::ChatStoreFailure);
                }
            }
        }
        _ => HashSet::new(),
    };

    // Only legacy clients may use cached password keys. Account access is revocable.
    let legacy = !state.config.require_account && !headers.contains_key(DEVICE_SECRET_HEADER);
    let keys: HashMap<String, String> = headers
        .get(ROOM_KEYS_HEADER)
        .filter(|_| legacy)
        .and_then(|value| value.to_str().ok())
        .map(parse_room_keys)
        .unwrap_or_default()
        .into_iter()
        .collect();
    let secret = &state.config.livekit_api_secret;

    let records = room_records(&state).await?;
    let all_occupants = fetch_rooms_occupants(&state, &records).await?;
    let mut rooms = Vec::with_capacity(records.len());
    for (record, occupants) in records.iter().zip(all_occupants) {
        let owners = lock_owners(&records, record);
        let locked = !owners.is_empty();
        let unlocked = locked
            && owners.iter().any(|(owner, hash)| {
                member_rooms.contains(*owner)
                    || keys
                        .get(*owner)
                        .is_some_and(|key| key_matches(secret, owner, hash, key))
            });
        let can_see_identities = moderator
            .as_ref()
            .is_some_and(|actor| actor.can_moderate(&record.id));
        let participant_count = occupants.len();
        let (participants, voice, identities) = if locked && !unlocked && !can_see_identities {
            (Vec::new(), Vec::new(), Vec::new())
        } else {
            occupant_lists(occupants, can_see_identities)
        };
        rooms.push(RoomSummary {
            name: record.id.clone(),
            title: record.title.clone(),
            participants,
            participant_count,
            locked,
            unlocked,
            parent: record.parent.clone(),
            voice,
            identities,
        });
    }
    Ok(Json(RoomsResponse { rooms }))
}

/// Names, voice state and (when `include_identities`) participant identities in the same order.
/// The voice list stays empty when nobody has anything off.
fn occupant_lists(
    occupants: Vec<Occupant>,
    include_identities: bool,
) -> (Vec<String>, Vec<VoiceState>, Vec<String>) {
    let mut names = Vec::with_capacity(occupants.len());
    let mut voice = Vec::with_capacity(occupants.len());
    let mut identities = if include_identities {
        Vec::with_capacity(occupants.len())
    } else {
        Vec::new()
    };
    for occupant in occupants {
        names.push(occupant.name);
        voice.push(occupant.voice);
        if include_identities {
            identities.push(occupant.identity);
        }
    }
    if voice.iter().all(|state| *state == VoiceState::default()) {
        voice.clear();
    }
    (names, voice, identities)
}

pub(super) async fn unlock_room(
    State(state): State<AppState>,
    Path(room): Path<String>,
    OptionalPeerIp(peer_ip): OptionalPeerIp,
    headers: HeaderMap,
    body: Bytes,
) -> Result<Json<UnlockRoomResponse>, ApiError> {
    let request: UnlockRoomRequest =
        serde_json::from_slice(&body).map_err(|_| ApiError::MalformedBody)?;
    verify_invite(
        &state,
        &ip_rate_limit_key(peer_ip, &headers),
        &request.invite_code,
    )
    .await?;
    validate_room_name(&room).map_err(|_| ApiError::Invalid("invalid room name"))?;
    let device_secret = request.device_secret.as_deref().or_else(|| {
        headers
            .get(DEVICE_SECRET_HEADER)
            .and_then(|value| value.to_str().ok())
    });
    let user_id = match device_secret {
        Some(secret) => Some(authenticate_device_secret(&state, secret, None).await?),
        None if state.config.require_account => return Err(ApiError::AccountRequired),
        None => None,
    };

    let records = room_records(&state).await?;
    let record = records
        .iter()
        .find(|r| r.id == room)
        .ok_or(ApiError::RoomNotFound)?;
    let owners: Vec<(String, String)> = lock_owners(&records, record)
        .into_iter()
        .map(|(owner, hash)| (owner.to_owned(), hash.to_owned()))
        .collect();
    if owners.is_empty() {
        return Err(ApiError::Invalid("room has no password"));
    }

    let limit_keys = vec![match resolved_client_ip(peer_ip, &headers) {
        Some(ip) => format!("ip:{ip}"),
        None => format!("room:{room}"),
    }];
    if !state.unlock_limiter.is_allowed(&limit_keys) {
        tracing::warn!(%room, "room unlock rate limited");
        return Err(ApiError::RateLimited);
    }

    for (owner, hash) in owners {
        if verify_password_hash(hash.clone(), request.password.clone()).await {
            if let (Some(user_id), Some(chat)) = (&user_id, &state.chat) {
                chat.record_room_member(owner.clone(), user_id.clone())
                    .await
                    .map_err(|err| {
                        tracing::error!(%err, "recording room membership failed");
                        ApiError::ChatStoreFailure
                    })?;
            }
            let room_key = room_key(&state.config.livekit_api_secret, &owner, &hash);
            return Ok(Json(UnlockRoomResponse {
                room: owner,
                room_key,
            }));
        }
    }
    state.unlock_limiter.record(&limit_keys);
    tracing::warn!(%room, "room unlock failed");
    if !state.admin_failure_delay.is_zero() {
        tokio::time::sleep(state.admin_failure_delay).await;
    }
    Err(ApiError::WrongRoomPassword)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use axum::Router;
    use axum::http::StatusCode;
    use tower::ServiceExt;
    use zenha_protocol::{
        ROOM_KEYS_HEADER, RoomSummary, RoomsResponse, VoiceState, encode_room_keys,
    };

    use crate::directory::FakeDirectory;
    use crate::store::RoomUpdate;

    use super::super::test_support::{locked_app, locked_store, unlock, unlock_request};

    use super::super::router;
    use super::super::test_support::{
        INVITE, app, body_bytes, error_message, rooms_request, seeded_store, state_with,
        test_config,
    };

    fn app_with(directory: FakeDirectory) -> Router {
        let config = test_config();
        let chat = Some(seeded_store(&config.rooms));
        router(state_with(
            config,
            Arc::new(directory),
            chat,
            Duration::ZERO,
        ))
    }

    #[tokio::test]
    async fn rooms_require_invite_header() {
        for invite in [None, Some("wrong"), Some("")] {
            let response = app().oneshot(rooms_request(invite)).await.unwrap();
            assert_eq!(response.status(), StatusCode::UNAUTHORIZED, "{invite:?}");
        }
    }

    #[tokio::test]
    async fn rooms_list_configured_rooms_in_order() {
        let response = app().oneshot(rooms_request(Some(INVITE))).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let parsed: RoomsResponse = serde_json::from_slice(&body_bytes(response).await).unwrap();
        let summary = |name: &str, people: &[&str]| RoomSummary {
            name: name.to_owned(),
            title: name.to_owned(),
            participants: people.iter().map(|p| (*p).to_owned()).collect(),
            participant_count: people.len(),
            ..RoomSummary::default()
        };
        assert_eq!(
            parsed.rooms,
            vec![
                summary("geral", &["ana", "bia"]),
                summary("jogos", &[]),
                summary("afk", &["caio"]),
            ]
        );
    }

    #[tokio::test]
    async fn rooms_report_who_has_the_microphone_or_headphones_off() {
        let deafened = VoiceState {
            muted: true,
            deafened: true,
        };
        let app = app_with(
            FakeDirectory::default()
                .with_participants("geral", &["ana", "bia"])
                .with_participants("jogos", &["caio"])
                .with_voice("geral", "bia", deafened),
        );
        let response = app.oneshot(rooms_request(Some(INVITE))).await.unwrap();
        let parsed: RoomsResponse = serde_json::from_slice(&body_bytes(response).await).unwrap();
        let voice = |name: &str| {
            parsed
                .rooms
                .iter()
                .find(|room| room.name == name)
                .map(|room| room.voice.clone())
                .unwrap()
        };
        assert_eq!(voice("geral"), vec![VoiceState::default(), deafened]);
        assert!(voice("jogos").is_empty());
    }

    #[tokio::test]
    async fn rooms_return_bad_gateway_when_directory_fails() {
        let app = app_with(FakeDirectory::default().failing_on("jogos"));
        let response = app.oneshot(rooms_request(Some(INVITE))).await.unwrap();
        assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
        let message = error_message(response).await;
        assert!(!message.contains("fake failure"));
    }

    async fn rooms_with_keys(app: &Router, keys: &[(&str, &str)]) -> Vec<RoomSummary> {
        let mut request = rooms_request(Some(INVITE));
        request.headers_mut().insert(
            ROOM_KEYS_HEADER,
            encode_room_keys(keys.iter().copied()).parse().unwrap(),
        );
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let parsed: RoomsResponse = serde_json::from_slice(&body_bytes(response).await).unwrap();
        parsed.rooms
    }

    #[tokio::test]
    async fn unlock_checks_invite_and_password_and_returns_the_owner_key() {
        let store = locked_store().await;
        let app = locked_app(&store);

        let response = app
            .clone()
            .oneshot(unlock_request("geral", "wrong", "senha-vip"))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);

        let response = app
            .clone()
            .oneshot(unlock_request("geral", INVITE, "errada"))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert!(!error_message(response).await.contains("senha-vip"));

        for (room, status) in [
            ("jogos", StatusCode::BAD_REQUEST),
            ("nada", StatusCode::NOT_FOUND),
        ] {
            let response = app
                .clone()
                .oneshot(unlock_request(room, INVITE, "senha-vip"))
                .await
                .unwrap();
            assert_eq!(response.status(), status, "{room}");
        }

        let parent = unlock(&app, "geral", "senha-vip").await;
        assert_eq!(parent.room, "geral");
        let via_child = unlock(&app, "filha", "senha-vip").await;
        assert_eq!(via_child, parent);
    }

    #[tokio::test]
    async fn unlock_is_rate_limited_after_repeated_failures() {
        let store = locked_store().await;
        let app = locked_app(&store);
        let mut last = StatusCode::OK;
        for _ in 0..6 {
            last = app
                .clone()
                .oneshot(unlock_request("geral", INVITE, "errada"))
                .await
                .unwrap()
                .status();
        }
        assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
    }

    #[tokio::test]
    async fn rooms_hide_occupants_of_locked_rooms_until_a_valid_key_is_sent() {
        let store = locked_store().await;
        let app = locked_app(&store);

        let rooms = rooms_with_keys(&app, &[]).await;
        let geral = &rooms[0];
        assert!(geral.locked && !geral.unlocked);
        assert!(geral.participants.is_empty());
        assert_eq!(geral.occupant_count(), 2);
        let filha = rooms.iter().find(|r| r.name == "filha").unwrap();
        assert!(filha.locked);
        assert_eq!(filha.parent.as_deref(), Some("geral"));
        let afk = rooms.iter().find(|r| r.name == "afk").unwrap();
        assert!(!afk.locked);
        assert_eq!(afk.participants, vec!["caio".to_owned()]);

        let key = unlock(&app, "geral", "senha-vip").await.room_key;
        for keys in [vec![("geral", "bad")], vec![("jogos", key.as_str())]] {
            let rooms = rooms_with_keys(&app, &keys).await;
            assert!(rooms[0].participants.is_empty(), "{keys:?}");
        }

        let rooms = rooms_with_keys(&app, &[("geral", &key)]).await;
        assert!(rooms[0].unlocked);
        assert_eq!(
            rooms[0].participants,
            vec!["ana".to_owned(), "bia".to_owned()]
        );
        assert!(rooms.iter().find(|r| r.name == "filha").unwrap().unlocked);
    }

    #[tokio::test]
    async fn changing_the_password_invalidates_old_keys() {
        let store = locked_store().await;
        let app = locked_app(&store);
        let key = unlock(&app, "geral", "senha-vip").await.room_key;

        let hash = crate::config::hash_secret("senha-nova").unwrap();
        store
            .update_room(
                "geral".to_owned(),
                RoomUpdate {
                    password_hash: Some(Some(hash)),
                    ..RoomUpdate::default()
                },
            )
            .await
            .unwrap();

        let rooms = rooms_with_keys(&app, &[("geral", &key)]).await;
        assert!(!rooms[0].unlocked);
        let fresh = unlock(&app, "geral", "senha-nova").await.room_key;
        assert_ne!(fresh, key);
    }

    async fn rooms_with_auth(app: &Router, auth: Option<&str>) -> (StatusCode, Vec<u8>) {
        let mut request = rooms_request(Some(INVITE));
        if let Some(auth) = auth {
            request
                .headers_mut()
                .insert(axum::http::header::AUTHORIZATION, auth.parse().unwrap());
        }
        let response = app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        (status, body_bytes(response).await)
    }

    #[tokio::test]
    async fn rooms_include_identities_and_locked_occupants_only_for_valid_admin_token() {
        let config = super::super::test_support::test_admin_config();
        let store = seeded_store(&config.rooms);
        let vip_hash = crate::config::hash_secret("senha-vip").unwrap();
        store
            .update_room(
                "jogos".to_owned(),
                RoomUpdate {
                    password_hash: Some(Some(vip_hash)),
                    ..RoomUpdate::default()
                },
            )
            .await
            .unwrap();
        let deafened = VoiceState {
            muted: true,
            deafened: true,
        };
        let dir = Arc::new(
            FakeDirectory::default()
                .with_named_participants("geral", &[("id-ana", "Ana"), ("id-bia", "Bia")])
                .with_named_participants("jogos", &[("id-duda", "Duda")])
                .with_voice("jogos", "id-duda", deafened),
        );
        let admin_jwt = crate::token::mint_admin(&config, "admin-client").unwrap().0;
        let room_jwt = super::super::test_support::mint_room_jwt("id-ana", "Ana", "geral", true);
        let app = router(state_with(
            config,
            dir.clone(),
            Some(store.clone()),
            Duration::ZERO,
        ));

        // 1. Without token: no identities, locked room hides participants/voice/identities.
        let (status, bytes) = rooms_with_auth(&app, None).await;
        assert_eq!(status, StatusCode::OK);
        let raw_json = std::str::from_utf8(&bytes).unwrap();
        assert!(!raw_json.contains("identities"));
        let parsed: RoomsResponse = serde_json::from_slice(&bytes).unwrap();
        let geral = parsed.rooms.iter().find(|r| r.name == "geral").unwrap();
        assert_eq!(geral.participants, vec!["Ana", "Bia"]);
        assert!(geral.identities.is_empty());
        let jogos = parsed.rooms.iter().find(|r| r.name == "jogos").unwrap();
        assert!(jogos.locked && !jogos.unlocked);
        assert_eq!(jogos.participant_count, 1);
        assert!(jogos.participants.is_empty());
        assert!(jogos.voice.is_empty());
        assert!(jogos.identities.is_empty());

        // 2. With regular room token or invalid token: still 200 OK, no identities, locked stays hidden.
        for auth in [
            format!("Bearer {room_jwt}"),
            "Bearer invalid-token".to_owned(),
        ] {
            let (status, bytes) = rooms_with_auth(&app, Some(&auth)).await;
            assert_eq!(status, StatusCode::OK, "{auth}");
            let parsed: RoomsResponse = serde_json::from_slice(&bytes).unwrap();
            let geral = parsed.rooms.iter().find(|r| r.name == "geral").unwrap();
            assert!(geral.identities.is_empty());
            let jogos = parsed.rooms.iter().find(|r| r.name == "jogos").unwrap();
            assert!(jogos.participants.is_empty());
            assert!(jogos.identities.is_empty());
        }

        // 3. With valid admin token: identities match participants order, locked room exposes occupants.
        let admin_auth = format!("Bearer {admin_jwt}");
        let (status, bytes) = rooms_with_auth(&app, Some(&admin_auth)).await;
        assert_eq!(status, StatusCode::OK);
        let parsed: RoomsResponse = serde_json::from_slice(&bytes).unwrap();
        let geral = parsed.rooms.iter().find(|r| r.name == "geral").unwrap();
        assert_eq!(geral.participants, vec!["Ana", "Bia"]);
        assert_eq!(geral.identities, vec!["id-ana", "id-bia"]);
        let jogos = parsed.rooms.iter().find(|r| r.name == "jogos").unwrap();
        assert!(jogos.locked && !jogos.unlocked);
        assert_eq!(jogos.participants, vec!["Duda"]);
        assert_eq!(jogos.voice, vec![deafened]);
        assert_eq!(jogos.identities, vec!["id-duda"]);

        // 4. Even an admin-shaped JWT is ignored when admin_code_hash is unset on the server.
        let unconfigured_app = router(state_with(test_config(), dir, Some(store), Duration::ZERO));
        let (status, bytes) = rooms_with_auth(&unconfigured_app, Some(&admin_auth)).await;
        assert_eq!(status, StatusCode::OK);
        let parsed: RoomsResponse = serde_json::from_slice(&bytes).unwrap();
        assert!(parsed.rooms.iter().all(|r| r.identities.is_empty()));
        assert!(
            parsed
                .rooms
                .iter()
                .find(|r| r.name == "jogos")
                .unwrap()
                .participants
                .is_empty()
        );
    }
}
