use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode, header};
use tower::ServiceExt;
use zenha_protocol::{
    ACCOUNT_ALREADY_CLAIMED_ERROR, ACCOUNT_REQUIRED_ERROR, ADMIN_MOVE_TOPIC, AccountResponse,
    AdminLoginRequest, AdminLoginResponse, AdminMove, AdminUsersResponse, DEVICE_SECRET_HEADER,
    PersonalHookRequest, PersonalHookResponse, ROOM_LOCKED_ERROR, RecoverAccountRequest,
    RecoveryCodeResponse, RecoveryTicketResponse, RegisterAccountRequest, RoomUsersResponse,
    RoomsResponse, RotateRecoveryCodeRequest, TokenRequest, TokenResponse, UnlockRoomRequest,
    UnlockRoomResponse,
};

use crate::directory::{
    FakeDirectory, ModerationCall, TRACK_SOURCE_MICROPHONE, TRACK_SOURCE_SCREEN_SHARE,
};
use crate::secrets::hash_recovery_code;
use crate::store::{ChatStore, RoomUpdate, now_unix_ms};
use crate::token::{is_account_admin_claims, is_admin_claims, verify_token};

use super::super::test_support::{
    ADMIN_PASSWORD, API_KEY, API_SECRET, INVITE, body_bytes, default_fake_dir, error_message,
    mint_room_jwt, rooms_request, seeded_store, state_with, test_admin_config, test_config,
    token_request,
};
use super::super::{ACCOUNT_REGISTER_RATE_LIMIT, router};

fn json_req(method: &str, uri: &str, auth: Option<&str>, body: &str) -> Request<Body> {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::CONTENT_TYPE, "application/json");
    if let Some(auth) = auth {
        builder = builder.header(header::AUTHORIZATION, auth);
    }
    builder.body(Body::from(body.to_owned())).unwrap()
}

fn empty_req(method: &str, uri: &str, auth: Option<&str>) -> Request<Body> {
    let mut builder = Request::builder().method(method).uri(uri);
    if let Some(auth) = auth {
        builder = builder.header(header::AUTHORIZATION, auth);
    }
    builder.body(Body::empty()).unwrap()
}

async fn register_user(app: &Router, client_id: &str, display_name: &str) -> AccountResponse {
    let body = serde_json::to_string(&RegisterAccountRequest {
        invite_code: INVITE.to_owned(),
        client_id: client_id.to_owned(),
        display_name: display_name.to_owned(),
    })
    .unwrap();
    let res = app
        .clone()
        .oneshot(json_req("POST", "/account/register", None, &body))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK, "register {client_id}");
    serde_json::from_slice(&body_bytes(res).await).unwrap()
}

async fn login_with_device(
    app: &Router,
    device_secret: &str,
    password: &str,
) -> (StatusCode, Vec<u8>) {
    let body = serde_json::to_string(&AdminLoginRequest {
        password: password.to_owned(),
        client_id: "ignored-client".to_owned(),
        device_secret: Some(device_secret.to_owned()),
    })
    .unwrap();
    let res = app
        .clone()
        .oneshot(json_req("POST", "/admin/login", None, &body))
        .await
        .unwrap();
    let status = res.status();
    (status, body_bytes(res).await)
}

async fn bearer_for_device(app: &Router, device_secret: &str, password: &str) -> String {
    let (status, bytes) = login_with_device(app, device_secret, password).await;
    assert_eq!(status, StatusCode::OK);
    let parsed: AdminLoginResponse = serde_json::from_slice(&bytes).unwrap();
    format!("Bearer {}", parsed.token)
}

#[tokio::test]
async fn register_handles_new_migrated_claimed_bad_invite_and_rate_limit() {
    let config = test_admin_config();
    let store = seeded_store(&config.rooms);
    // Insert a pre-existing avatar then reopen-equivalent migration row via direct SQL.
    store
        .upsert_avatar("legacy-user".to_owned(), vec![1, 2], "v1".to_owned())
        .await
        .unwrap();
    // Simulate a migrated user row (no device, no recovery hash).
    let temp_path = std::env::temp_dir().join(format!(
        "zenha-register-migration-{}.db",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&temp_path);
    {
        let file_store = ChatStore::open(&temp_path).unwrap();
        file_store
            .upsert_avatar("migrated-ana".to_owned(), vec![1, 2], "v1".to_owned())
            .await
            .unwrap();
    }
    let migrated_store = Arc::new(ChatStore::open(&temp_path).unwrap());
    migrated_store
        .seed_rooms_if_empty_sync(&config.rooms)
        .unwrap();
    let app = router(state_with(
        config.clone(),
        default_fake_dir(),
        Some(migrated_store.clone()),
        Duration::ZERO,
    ));

    // 1. New account succeeds.
    let created = register_user(&app, "user-pedro", "  Pedro  ").await;
    assert_eq!(created.user_id, "user-pedro");
    assert_eq!(created.device_secret.len(), 43);
    assert_eq!(created.recovery_code.len(), 23);

    // 2. Migrated account (no devices, no recovery code) can be claimed once.
    let claimed = register_user(&app, "migrated-ana", "Ana").await;
    assert_eq!(claimed.user_id, "migrated-ana");

    // 3. Already claimed account returns 409 with protocol error code and leaks no secrets.
    let dup_body = serde_json::to_string(&RegisterAccountRequest {
        invite_code: INVITE.to_owned(),
        client_id: "user-pedro".to_owned(),
        display_name: "Intruder".to_owned(),
    })
    .unwrap();
    let dup_res = app
        .clone()
        .oneshot(json_req("POST", "/account/register", None, &dup_body))
        .await
        .unwrap();
    assert_eq!(dup_res.status(), StatusCode::CONFLICT);
    let msg = error_message(dup_res).await;
    assert_eq!(msg, ACCOUNT_ALREADY_CLAIMED_ERROR);
    assert!(!msg.contains(&created.device_secret));
    assert!(!msg.contains(&created.recovery_code));

    // 4. Wrong invite returns 401.
    let bad_invite = serde_json::to_string(&RegisterAccountRequest {
        invite_code: "wrong-invite".to_owned(),
        client_id: "user-x".to_owned(),
        display_name: "X".to_owned(),
    })
    .unwrap();
    let res = app
        .clone()
        .oneshot(json_req("POST", "/account/register", None, &bad_invite))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);

    // 5. Rate limit per IP caps attempts while a different IP still passes.
    let ip_a: SocketAddr = "198.51.100.10:5000".parse().unwrap();
    let ip_b: SocketAddr = "198.51.100.11:5000".parse().unwrap();
    for i in 0..ACCOUNT_REGISTER_RATE_LIMIT {
        let body = serde_json::to_string(&RegisterAccountRequest {
            invite_code: INVITE.to_owned(),
            client_id: format!("rate-user-{i}"),
            display_name: "User".to_owned(),
        })
        .unwrap();
        let mut req = json_req("POST", "/account/register", None, &body);
        req.extensions_mut().insert(ConnectInfo(ip_a));
        let res = app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK, "attempt {i}");
    }
    let over_body = serde_json::to_string(&RegisterAccountRequest {
        invite_code: INVITE.to_owned(),
        client_id: "rate-over".to_owned(),
        display_name: "User".to_owned(),
    })
    .unwrap();
    let mut limited_req = json_req("POST", "/account/register", None, &over_body);
    limited_req.extensions_mut().insert(ConnectInfo(ip_a));
    assert_eq!(
        app.clone().oneshot(limited_req).await.unwrap().status(),
        StatusCode::TOO_MANY_REQUESTS
    );
    let mut other_ip_req = json_req("POST", "/account/register", None, &over_body);
    other_ip_req.extensions_mut().insert(ConnectInfo(ip_b));
    assert_eq!(
        app.clone().oneshot(other_ip_req).await.unwrap().status(),
        StatusCode::OK
    );

    // 6. Without DB, /account/register returns 503.
    let no_db = router(state_with(config, default_fake_dir(), None, Duration::ZERO));
    let res = no_db
        .oneshot(json_req("POST", "/account/register", None, &over_body))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);

    drop(migrated_store);
    let _ = std::fs::remove_file(&temp_path);
    let _ = std::fs::remove_file(format!("{}-wal", temp_path.display()));
    let _ = std::fs::remove_file(format!("{}-shm", temp_path.display()));
}

#[tokio::test]
async fn recover_and_rotate_handle_codes_tickets_expiry_delay_and_rate_limit() {
    let config = test_admin_config();
    let store = seeded_store(&config.rooms);
    let app = router(state_with(
        config.clone(),
        default_fake_dir(),
        Some(store.clone()),
        Duration::ZERO,
    ));

    let first = register_user(&app, "ana", "Ana PC").await;

    // 1. Recover using lowercase code without hyphens: succeeds, rotates code, keeps first device.
    let plain_lower = first.recovery_code.replace('-', "").to_ascii_lowercase();
    let recover_body = serde_json::to_string(&RecoverAccountRequest {
        invite_code: INVITE.to_owned(),
        code: plain_lower,
        display_name: "Ana Notebook".to_owned(),
    })
    .unwrap();
    let res = app
        .clone()
        .oneshot(json_req("POST", "/account/recover", None, &recover_body))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let second: AccountResponse = serde_json::from_slice(&body_bytes(res).await).unwrap();
    assert_eq!(second.user_id, "ana");
    assert_ne!(second.device_secret, first.device_secret);
    assert_ne!(second.recovery_code, first.recovery_code);

    // 2. Old recovery code stops working immediately.
    let old_code_body = serde_json::to_string(&RecoverAccountRequest {
        invite_code: INVITE.to_owned(),
        code: first.recovery_code.clone(),
        display_name: "Ana 3".to_owned(),
    })
    .unwrap();
    let res = app
        .clone()
        .oneshot(json_req("POST", "/account/recover", None, &old_code_body))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    assert!(!error_message(res).await.contains(&first.recovery_code));

    // 3. Both old and new device secrets continue working on /token.
    for secret in [&first.device_secret, &second.device_secret] {
        let body = serde_json::to_string(&TokenRequest {
            client_id: String::new(),
            display_name: "Ana".to_owned(),
            room: "geral".to_owned(),
            invite_code: INVITE.to_owned(),
            room_key: None,
            device_secret: Some(secret.clone()),
        })
        .unwrap();
        let res = app.clone().oneshot(token_request(&body)).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let parsed: TokenResponse = serde_json::from_slice(&body_bytes(res).await).unwrap();
        let claims = verify_token(API_KEY, API_SECRET, &parsed.token).unwrap();
        assert_eq!(claims.sub, "ana");
    }

    // 4. POST /account/recovery-code rotates recovery code; old stops working, new works.
    let rot_body = serde_json::to_string(&RotateRecoveryCodeRequest {
        device_secret: first.device_secret.clone(),
    })
    .unwrap();
    let res = app
        .clone()
        .oneshot(json_req("POST", "/account/recovery-code", None, &rot_body))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let rotated: RecoveryCodeResponse = serde_json::from_slice(&body_bytes(res).await).unwrap();
    assert_ne!(rotated.recovery_code, second.recovery_code);

    let bad_rot = serde_json::to_string(&RotateRecoveryCodeRequest {
        device_secret: "wrong-secret".to_owned(),
    })
    .unwrap();
    assert_eq!(
        app.clone()
            .oneshot(json_req("POST", "/account/recovery-code", None, &bad_rot))
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );

    let stale_after_rot = serde_json::to_string(&RecoverAccountRequest {
        invite_code: INVITE.to_owned(),
        code: second.recovery_code.clone(),
        display_name: "Ana".to_owned(),
    })
    .unwrap();
    assert_eq!(
        app.clone()
            .oneshot(json_req("POST", "/account/recover", None, &stale_after_rot))
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );

    let fresh_after_rot = serde_json::to_string(&RecoverAccountRequest {
        invite_code: INVITE.to_owned(),
        code: rotated.recovery_code.clone(),
        display_name: "Ana 3".to_owned(),
    })
    .unwrap();
    assert_eq!(
        app.clone()
            .oneshot(json_req("POST", "/account/recover", None, &fresh_after_rot))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );

    // 5. Admin recovery ticket works once and fails on second use.
    let admin = register_user(&app, "root-admin", "Admin").await;
    let admin_auth = bearer_for_device(&app, &admin.device_secret, ADMIN_PASSWORD).await;
    let ticket_res = app
        .clone()
        .oneshot(empty_req(
            "POST",
            "/admin/users/ana/recovery-ticket",
            Some(&admin_auth),
        ))
        .await
        .unwrap();
    assert_eq!(ticket_res.status(), StatusCode::CREATED);
    let ticket: RecoveryTicketResponse =
        serde_json::from_slice(&body_bytes(ticket_res).await).unwrap();
    assert!(ticket.expires_at_unix_ms > now_unix_ms());

    let use_ticket = serde_json::to_string(&RecoverAccountRequest {
        invite_code: INVITE.to_owned(),
        code: ticket.code.clone(),
        display_name: "Ana Ticket".to_owned(),
    })
    .unwrap();
    let ok_res = app
        .clone()
        .oneshot(json_req("POST", "/account/recover", None, &use_ticket))
        .await
        .unwrap();
    assert_eq!(ok_res.status(), StatusCode::OK);
    let second_use = app
        .clone()
        .oneshot(json_req("POST", "/account/recover", None, &use_ticket))
        .await
        .unwrap();
    assert_eq!(second_use.status(), StatusCode::UNAUTHORIZED);

    // 6. Expired ticket is rejected.
    let expired_code = "AAAAA-BBBBB-CCCCC-DDDDD";
    store
        .create_recovery_ticket(
            "ana".to_owned(),
            hash_recovery_code(expired_code).unwrap(),
            now_unix_ms().saturating_sub(1_000),
            0,
        )
        .await
        .unwrap();
    let use_expired = serde_json::to_string(&RecoverAccountRequest {
        invite_code: INVITE.to_owned(),
        code: expired_code.to_owned(),
        display_name: "Ana".to_owned(),
    })
    .unwrap();
    assert_eq!(
        app.clone()
            .oneshot(json_req("POST", "/account/recover", None, &use_expired))
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );

    // 7. Wrong code applies failure delay and rate-limits after 5 failures per IP.
    let delayed_app = router(state_with(
        config,
        default_fake_dir(),
        Some(store),
        Duration::from_millis(60),
    ));
    let ip: SocketAddr = "203.0.113.55:4444".parse().unwrap();
    let wrong_body = serde_json::to_string(&RecoverAccountRequest {
        invite_code: INVITE.to_owned(),
        code: "ZZZZZ-YYYYY-XXXXX-WWWWW".to_owned(),
        display_name: "Ana".to_owned(),
    })
    .unwrap();
    let start = Instant::now();
    for attempt in 0..5 {
        let mut req = json_req("POST", "/account/recover", None, &wrong_body);
        req.extensions_mut().insert(ConnectInfo(ip));
        let res = delayed_app.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "attempt {attempt}");
    }
    assert!(start.elapsed() >= Duration::from_millis(200));
    let mut blocked = json_req("POST", "/account/recover", None, &wrong_body);
    blocked.extensions_mut().insert(ConnectInfo(ip));
    assert_eq!(
        delayed_app.oneshot(blocked).await.unwrap().status(),
        StatusCode::TOO_MANY_REQUESTS
    );
}

#[tokio::test]
async fn device_secret_auth_and_require_account_flag_on_token_hook_and_admin_login() {
    let mut cfg_off = test_admin_config();
    cfg_off.require_account = false;
    let store = seeded_store(&cfg_off.rooms);
    let app_off = router(state_with(
        cfg_off.clone(),
        default_fake_dir(),
        Some(store.clone()),
        Duration::ZERO,
    ));

    let ana = register_user(&app_off, "user-ana", "Ana Inicial").await;

    // 1. With device_secret, body client_id is ignored on /token, /personal-hook and /admin/login.
    let tok_body = serde_json::to_string(&TokenRequest {
        client_id: "spoofed-other".to_owned(),
        display_name: "  Ana Atualizada  ".to_owned(),
        room: "geral".to_owned(),
        invite_code: INVITE.to_owned(),
        room_key: None,
        device_secret: Some(ana.device_secret.clone()),
    })
    .unwrap();
    let tok_res = app_off
        .clone()
        .oneshot(token_request(&tok_body))
        .await
        .unwrap();
    assert_eq!(tok_res.status(), StatusCode::OK);
    let tok: TokenResponse = serde_json::from_slice(&body_bytes(tok_res).await).unwrap();
    let claims = verify_token(API_KEY, API_SECRET, &tok.token).unwrap();
    assert_eq!(claims.sub, "user-ana");
    assert_eq!(claims.name, "Ana Atualizada");

    let hook_body = serde_json::to_string(&PersonalHookRequest {
        invite_code: INVITE.to_owned(),
        client_id: "spoofed-other".to_owned(),
        device_secret: Some(ana.device_secret.clone()),
    })
    .unwrap();
    let hook_res = app_off
        .clone()
        .oneshot(json_req("POST", "/personal-hook", None, &hook_body))
        .await
        .unwrap();
    assert_eq!(hook_res.status(), StatusCode::OK);
    let hook: PersonalHookResponse = serde_json::from_slice(&body_bytes(hook_res).await).unwrap();
    assert!(hook.path.starts_with("/hooks/u/user-ana/"));

    // Regular user without password -> 403 on /admin/login.
    let (status, _) = login_with_device(&app_off, &ana.device_secret, "").await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Wrong password with device_secret -> 401.
    let (status, _) = login_with_device(&app_off, &ana.device_secret, "wrong").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // Right password + device_secret promotes to global admin and sets sub = user_id.
    let (status, bytes) = login_with_device(&app_off, &ana.device_secret, ADMIN_PASSWORD).await;
    assert_eq!(status, StatusCode::OK);
    let login: AdminLoginResponse = serde_json::from_slice(&bytes).unwrap();
    assert!(login.is_admin);
    assert!(login.moderated_rooms.is_empty());
    let admin_claims = verify_token(API_KEY, API_SECRET, &login.token).unwrap();
    assert_eq!(admin_claims.sub, "user-ana");
    assert!(is_admin_claims(&admin_claims));
    assert!(is_account_admin_claims(&admin_claims));

    // After promotion, login with device_secret and NO password succeeds and reports is_admin.
    let (status, bytes) = login_with_device(&app_off, &ana.device_secret, "").await;
    assert_eq!(status, StatusCode::OK);
    let passwordless: AdminLoginResponse = serde_json::from_slice(&bytes).unwrap();
    assert!(passwordless.is_admin);

    // Verify last_name & is_admin updated in GET /admin/users.
    let admin_auth = format!("Bearer {}", login.token);
    let users_res = app_off
        .clone()
        .oneshot(empty_req("GET", "/admin/users", Some(&admin_auth)))
        .await
        .unwrap();
    assert_eq!(users_res.status(), StatusCode::OK);
    let users: AdminUsersResponse = serde_json::from_slice(&body_bytes(users_res).await).unwrap();
    let ana_row = users
        .users
        .iter()
        .find(|u| u.user_id == "user-ana")
        .unwrap();
    assert_eq!(ana_row.last_name, "Ana Atualizada");
    assert_eq!(ana_row.device_count, 1);
    assert!(ana_row.is_admin);
    assert!(ana_row.last_used_unix_ms.is_some());

    // 2. Invalid device_secret always returns 401 (never falls back to client_id).
    let bad_tok = serde_json::to_string(&TokenRequest {
        client_id: "user-ana".to_owned(),
        display_name: "Ana".to_owned(),
        room: "geral".to_owned(),
        invite_code: INVITE.to_owned(),
        room_key: None,
        device_secret: Some("invalid-secret".to_owned()),
    })
    .unwrap();
    assert_eq!(
        app_off
            .clone()
            .oneshot(token_request(&bad_tok))
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );
    let (bad_admin, _) = login_with_device(&app_off, "invalid-secret", ADMIN_PASSWORD).await;
    assert_eq!(bad_admin, StatusCode::UNAUTHORIZED);

    // 3. Legacy flow (no device_secret): works when require_account = false.
    let legacy_tok = serde_json::to_string(&TokenRequest {
        client_id: "legacy-id".to_owned(),
        display_name: "Legacy".to_owned(),
        room: "geral".to_owned(),
        invite_code: INVITE.to_owned(),
        room_key: None,
        device_secret: None,
    })
    .unwrap();
    let legacy_hook = serde_json::to_string(&PersonalHookRequest {
        invite_code: INVITE.to_owned(),
        client_id: "legacy-id".to_owned(),
        device_secret: None,
    })
    .unwrap();
    let legacy_admin = serde_json::to_string(&AdminLoginRequest {
        password: ADMIN_PASSWORD.to_owned(),
        client_id: "legacy-id".to_owned(),
        device_secret: None,
    })
    .unwrap();
    assert_eq!(
        app_off
            .clone()
            .oneshot(token_request(&legacy_tok))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        app_off
            .clone()
            .oneshot(json_req("POST", "/personal-hook", None, &legacy_hook))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        app_off
            .clone()
            .oneshot(json_req("POST", "/admin/login", None, &legacy_admin))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );

    // 4. With ZENHA_REQUIRE_ACCOUNT = true, legacy requests without device_secret return 401 account_required,
    //    while device_secret requests keep working.
    let mut cfg_on = cfg_off;
    cfg_on.require_account = true;
    let app_on = router(state_with(
        cfg_on,
        default_fake_dir(),
        Some(store),
        Duration::ZERO,
    ));
    for req in [
        token_request(&legacy_tok),
        json_req("POST", "/personal-hook", None, &legacy_hook),
        json_req("POST", "/admin/login", None, &legacy_admin),
    ] {
        let uri = req.uri().to_string();
        let res = app_on.clone().oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "{uri}");
        assert_eq!(error_message(res).await, ACCOUNT_REQUIRED_ERROR, "{uri}");
    }
    assert_eq!(
        app_on
            .clone()
            .oneshot(token_request(&tok_body))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        app_on
            .clone()
            .oneshot(json_req("POST", "/personal-hook", None, &hook_body))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    let (status, _) = login_with_device(&app_on, &ana.device_secret, "").await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn role_authorization_matrix_live_updates_mod_moves_and_rooms_identities() {
    let config = test_admin_config();
    let store = seeded_store(&config.rooms);
    let vip_hash = crate::config::hash_secret("vip-pass").unwrap();
    store
        .create_room("VIP".to_owned(), Some(vip_hash), None)
        .await
        .unwrap();
    store
        .create_room("VIP Sub".to_owned(), None, Some("vip".to_owned()))
        .await
        .unwrap();

    let dir = Arc::new(
        FakeDirectory::default()
            .with_named_participants("geral", &[("target", "Target"), ("member-u", "Member")])
            .with_named_participants("jogos", &[("other-p", "Other")])
            .with_named_participants("vip", &[("vip-p", "Vip")])
            .with_track("geral", "target", "TR_mic", TRACK_SOURCE_MICROPHONE)
            .with_track("geral", "target", "TR_scr", TRACK_SOURCE_SCREEN_SHARE)
            .with_track("jogos", "other-p", "TR_mic2", TRACK_SOURCE_MICROPHONE),
    );
    let app = router(state_with(
        config,
        dir.clone(),
        Some(store.clone()),
        Duration::ZERO,
    ));

    // Register actors: global admin, mod of geral, mod of jogos, member of vip, regular user.
    let admin = register_user(&app, "u-admin", "Admin").await;
    let mod_geral = register_user(&app, "u-mod-geral", "ModGeral").await;
    let mod_jogos = register_user(&app, "u-mod-jogos", "ModJogos").await;
    let member_u = register_user(&app, "member-u", "Member").await;
    let target = register_user(&app, "target", "Target").await;
    let nobody = register_user(&app, "u-nobody", "Nobody").await;

    let admin_auth = bearer_for_device(&app, &admin.device_secret, ADMIN_PASSWORD).await;

    // Assign mods and member via the new admin routes.
    assert_eq!(
        app.clone()
            .oneshot(empty_req(
                "PUT",
                "/admin/rooms/geral/moderators/u-mod-geral",
                Some(&admin_auth),
            ))
            .await
            .unwrap()
            .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        app.clone()
            .oneshot(empty_req(
                "PUT",
                "/admin/rooms/jogos/moderators/u-mod-jogos",
                Some(&admin_auth),
            ))
            .await
            .unwrap()
            .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        app.clone()
            .oneshot(empty_req(
                "PUT",
                "/admin/rooms/vip/members/member-u",
                Some(&admin_auth),
            ))
            .await
            .unwrap()
            .status(),
        StatusCode::NO_CONTENT
    );

    // List moderators & members for rooms.
    let mods_res = app
        .clone()
        .oneshot(empty_req(
            "GET",
            "/admin/rooms/geral/moderators",
            Some(&admin_auth),
        ))
        .await
        .unwrap();
    assert_eq!(mods_res.status(), StatusCode::OK);
    let mods: RoomUsersResponse = serde_json::from_slice(&body_bytes(mods_res).await).unwrap();
    assert_eq!(mods.user_ids, vec!["u-mod-geral"]);

    let members_res = app
        .clone()
        .oneshot(empty_req(
            "GET",
            "/admin/rooms/vip/members",
            Some(&admin_auth),
        ))
        .await
        .unwrap();
    assert_eq!(members_res.status(), StatusCode::OK);
    let members: RoomUsersResponse =
        serde_json::from_slice(&body_bytes(members_res).await).unwrap();
    assert_eq!(members.user_ids, vec!["member-u"]);

    // Mods log in with device_secret and NO password; member and nobody get 403.
    let (status, bytes) = login_with_device(&app, &mod_geral.device_secret, "").await;
    assert_eq!(status, StatusCode::OK);
    let mod_geral_login: AdminLoginResponse = serde_json::from_slice(&bytes).unwrap();
    assert!(!mod_geral_login.is_admin);
    assert_eq!(mod_geral_login.moderated_rooms, vec!["geral".to_owned()]);
    let mod_geral_auth = format!("Bearer {}", mod_geral_login.token);
    let mod_jogos_auth = bearer_for_device(&app, &mod_jogos.device_secret, "").await;
    assert_eq!(
        login_with_device(&app, &member_u.device_secret, "").await.0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        login_with_device(&app, &nobody.device_secret, "").await.0,
        StatusCode::FORBIDDEN
    );
    let member_room_auth = format!(
        "Bearer {}",
        mint_room_jwt("member-u", "Member", "geral", true)
    );
    let nobody_room_auth = format!(
        "Bearer {}",
        mint_room_jwt("u-nobody", "Nobody", "geral", true)
    );

    // Global-only routes: allowed ONLY for global admin; 403 for mods/member/nobody-jwt, 401 for unauth.
    let global_routes = [
        ("POST", "/admin/rooms", r#"{"title":"Nova"}"#),
        ("PATCH", "/admin/rooms/geral", r#"{"title":"Geral 2"}"#),
        ("DELETE", "/admin/rooms/afk", ""),
        ("POST", "/admin/invite", r#"{"new_code":"new-invite-1234"}"#),
        ("GET", "/admin/webhooks", ""),
        ("POST", "/admin/webhooks", r#"{"room":"geral","name":"GC"}"#),
        ("GET", "/admin/users", ""),
        ("POST", "/admin/users/target/recovery-ticket", ""),
        ("DELETE", "/admin/users/target/devices", ""),
        ("GET", "/admin/rooms/geral/moderators", ""),
        ("PUT", "/admin/rooms/geral/moderators/u-nobody", ""),
        ("DELETE", "/admin/rooms/geral/moderators/u-nobody", ""),
        ("GET", "/admin/rooms/geral/members", ""),
        ("PUT", "/admin/rooms/geral/members/u-nobody", ""),
        ("DELETE", "/admin/rooms/geral/members/u-nobody", ""),
    ];
    for (method, uri, body) in global_routes {
        for (label, auth, expected) in [
            (
                "mod-geral",
                Some(mod_geral_auth.as_str()),
                StatusCode::FORBIDDEN,
            ),
            (
                "mod-jogos",
                Some(mod_jogos_auth.as_str()),
                StatusCode::FORBIDDEN,
            ),
            (
                "member",
                Some(member_room_auth.as_str()),
                StatusCode::FORBIDDEN,
            ),
            (
                "nobody-jwt",
                Some(nobody_room_auth.as_str()),
                StatusCode::FORBIDDEN,
            ),
            ("unauth", None, StatusCode::UNAUTHORIZED),
        ] {
            let res = app
                .clone()
                .oneshot(json_req(method, uri, auth, body))
                .await
                .unwrap();
            assert_eq!(res.status(), expected, "{method} {uri} as {label}");
        }
    }

    // Global admin succeeds on global routes with an account-based admin JWT.
    let created_room = app
        .clone()
        .oneshot(json_req(
            "POST",
            "/admin/rooms",
            Some(&admin_auth),
            r#"{"title":"Temporaria"}"#,
        ))
        .await
        .unwrap();
    assert_eq!(created_room.status(), StatusCode::CREATED);
    assert_eq!(
        app.clone()
            .oneshot(empty_req(
                "DELETE",
                "/admin/rooms/temporaria",
                Some(&admin_auth),
            ))
            .await
            .unwrap()
            .status(),
        StatusCode::NO_CONTENT
    );
    let created_hook = app
        .clone()
        .oneshot(json_req(
            "POST",
            "/admin/webhooks",
            Some(&admin_auth),
            r#"{"room":"geral","name":"GC"}"#,
        ))
        .await
        .unwrap();
    assert_eq!(created_hook.status(), StatusCode::CREATED);

    // 404 cases on missing room or missing user for admin account routes.
    for (method, uri) in [
        ("POST", "/admin/users/ghost/recovery-ticket"),
        ("DELETE", "/admin/users/ghost/devices"),
        ("GET", "/admin/rooms/ghost/moderators"),
        ("PUT", "/admin/rooms/ghost/moderators/u-admin"),
        ("PUT", "/admin/rooms/geral/moderators/ghost"),
        ("DELETE", "/admin/rooms/ghost/moderators/u-admin"),
        ("GET", "/admin/rooms/ghost/members"),
        ("PUT", "/admin/rooms/ghost/members/u-admin"),
        ("PUT", "/admin/rooms/geral/members/ghost"),
        ("DELETE", "/admin/rooms/ghost/members/u-admin"),
    ] {
        let res = app
            .clone()
            .oneshot(empty_req(method, uri, Some(&admin_auth)))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::NOT_FOUND, "{method} {uri}");
    }

    // Seed saved messages in geral so admin and mod_geral can each delete one.
    for msg_id in ["m-admin", "m-mod"] {
        store
            .insert(
                "geral".to_owned(),
                msg_id.to_owned(),
                "target".to_owned(),
                "Target".to_owned(),
                "oi".to_owned(),
                1_000,
            )
            .await
            .unwrap();
    }

    // Room-moderation routes on geral: allowed for global admin & mod_geral; 403 for mod_jogos, member, nobody-jwt; 401 unauth.
    for (method, uri, body) in [
        ("POST", "/admin/rooms/geral/participants/target/mute", ""),
        (
            "POST",
            "/admin/rooms/geral/participants/target/stop-share",
            "",
        ),
        (
            "POST",
            "/admin/rooms/geral/participants/target/move",
            r#"{"to_room":"afk"}"#,
        ),
        ("POST", "/admin/rooms/geral/participants/target/kick", ""),
        ("DELETE", "/admin/rooms/geral/chat/m-mod", ""),
    ] {
        for (label, auth, expected) in [
            (
                "mod-jogos",
                Some(mod_jogos_auth.as_str()),
                StatusCode::FORBIDDEN,
            ),
            (
                "member",
                Some(member_room_auth.as_str()),
                StatusCode::FORBIDDEN,
            ),
            (
                "nobody-jwt",
                Some(nobody_room_auth.as_str()),
                StatusCode::FORBIDDEN,
            ),
            ("unauth", None, StatusCode::UNAUTHORIZED),
        ] {
            let res = app
                .clone()
                .oneshot(json_req(method, uri, auth, body))
                .await
                .unwrap();
            assert_eq!(res.status(), expected, "{method} {uri} as {label}");
        }
        let res = app
            .clone()
            .oneshot(json_req(method, uri, Some(&mod_geral_auth), body))
            .await
            .unwrap();
        assert_eq!(
            res.status(),
            StatusCode::NO_CONTENT,
            "{method} {uri} as mod-geral"
        );
    }
    // Restore kicked participant for the move, rooms-identities and live-role checks below.
    dir.set_participants("geral", &["target", "member-u"]);

    // Global admin can also delete chat and moderate geral.
    assert_eq!(
        app.clone()
            .oneshot(empty_req(
                "DELETE",
                "/admin/rooms/geral/chat/m-admin",
                Some(&admin_auth),
            ))
            .await
            .unwrap()
            .status(),
        StatusCode::NO_CONTENT
    );

    // Mod move destination rules:
    // - mod_geral -> non-member `target` to locked `vip` or `vip-sub`: 403.
    for dest in ["vip", "vip-sub"] {
        let res = app
            .clone()
            .oneshot(json_req(
                "POST",
                "/admin/rooms/geral/participants/target/move",
                Some(&mod_geral_auth),
                &format!(r#"{{"to_room":"{dest}"}}"#),
            ))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::FORBIDDEN, "non-member -> {dest}");
    }
    // - mod_geral -> `member-u` (member of `vip`) to `vip` and child `vip-sub`: 204 without unlock key.
    for dest in ["vip", "vip-sub"] {
        let res = app
            .clone()
            .oneshot(json_req(
                "POST",
                "/admin/rooms/geral/participants/member-u/move",
                Some(&mod_geral_auth),
                &format!(r#"{{"to_room":"{dest}"}}"#),
            ))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::NO_CONTENT, "member -> {dest}");
        let last_move = dir.calls().into_iter().rev().find_map(|c| match c {
            ModerationCall::SendData { topic, payload, .. } if topic == ADMIN_MOVE_TOPIC => {
                serde_json::from_slice::<AdminMove>(&payload).ok()
            }
            _ => None,
        });
        assert_eq!(
            last_move,
            Some(AdminMove {
                to_room: dest.to_owned(),
                unlock: None,
            })
        );
    }
    // - Global admin -> non-member `target` to `vip`: 204 WITH unlock key.
    let admin_move = app
        .clone()
        .oneshot(json_req(
            "POST",
            "/admin/rooms/geral/participants/target/move",
            Some(&admin_auth),
            r#"{"to_room":"vip"}"#,
        ))
        .await
        .unwrap();
    assert_eq!(admin_move.status(), StatusCode::NO_CONTENT);
    let last_move = dir.calls().into_iter().rev().find_map(|c| match c {
        ModerationCall::SendData { topic, payload, .. } if topic == ADMIN_MOVE_TOPIC => {
            serde_json::from_slice::<AdminMove>(&payload).ok()
        }
        _ => None,
    });
    assert!(last_move.and_then(|m| m.unlock).is_some());

    // GET /rooms identities:
    // - mod_geral sees identities ONLY in geral (not jogos, not locked vip).
    let mut mod_rooms_req = rooms_request(Some(INVITE));
    mod_rooms_req
        .headers_mut()
        .insert(header::AUTHORIZATION, mod_geral_auth.parse().unwrap());
    let mod_rooms: RoomsResponse = serde_json::from_slice(
        &body_bytes(app.clone().oneshot(mod_rooms_req).await.unwrap()).await,
    )
    .unwrap();
    let geral_for_mod = mod_rooms.rooms.iter().find(|r| r.name == "geral").unwrap();
    assert_eq!(geral_for_mod.identities, vec!["target", "member-u"]);
    let jogos_for_mod = mod_rooms.rooms.iter().find(|r| r.name == "jogos").unwrap();
    assert!(jogos_for_mod.identities.is_empty());
    let vip_for_mod = mod_rooms.rooms.iter().find(|r| r.name == "vip").unwrap();
    assert!(vip_for_mod.participants.is_empty());
    assert!(vip_for_mod.identities.is_empty());

    // - Mod of locked room `vip` sees occupants and identities of `vip` only.
    assert_eq!(
        app.clone()
            .oneshot(empty_req(
                "PUT",
                "/admin/rooms/vip/moderators/u-mod-jogos",
                Some(&admin_auth),
            ))
            .await
            .unwrap()
            .status(),
        StatusCode::NO_CONTENT
    );
    let mut mod_vip_rooms_req = rooms_request(Some(INVITE));
    mod_vip_rooms_req
        .headers_mut()
        .insert(header::AUTHORIZATION, mod_jogos_auth.parse().unwrap());
    let mod_vip_rooms: RoomsResponse = serde_json::from_slice(
        &body_bytes(app.clone().oneshot(mod_vip_rooms_req).await.unwrap()).await,
    )
    .unwrap();
    let vip_for_vip_mod = mod_vip_rooms
        .rooms
        .iter()
        .find(|r| r.name == "vip")
        .unwrap();
    assert!(vip_for_vip_mod.locked && !vip_for_vip_mod.unlocked);
    assert_eq!(vip_for_vip_mod.participants, vec!["Vip"]);
    assert_eq!(vip_for_vip_mod.identities, vec!["vip-p"]);
    assert!(
        mod_vip_rooms
            .rooms
            .iter()
            .find(|r| r.name == "geral")
            .unwrap()
            .identities
            .is_empty()
    );

    // - Global admin sees identities everywhere including locked vip.
    let mut admin_rooms_req = rooms_request(Some(INVITE));
    admin_rooms_req
        .headers_mut()
        .insert(header::AUTHORIZATION, admin_auth.parse().unwrap());
    let admin_rooms: RoomsResponse = serde_json::from_slice(
        &body_bytes(app.clone().oneshot(admin_rooms_req).await.unwrap()).await,
    )
    .unwrap();
    assert_eq!(
        admin_rooms
            .rooms
            .iter()
            .find(|r| r.name == "vip")
            .unwrap()
            .identities,
        vec!["vip-p"]
    );

    // Live role change takes effect WITHOUT re-login:
    // Remove mod_geral from geral -> existing JWT immediately gets 403 on geral!
    assert_eq!(
        app.clone()
            .oneshot(empty_req(
                "DELETE",
                "/admin/rooms/geral/moderators/u-mod-geral",
                Some(&admin_auth),
            ))
            .await
            .unwrap()
            .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        app.clone()
            .oneshot(empty_req(
                "POST",
                "/admin/rooms/geral/participants/target/mute",
                Some(&mod_geral_auth),
            ))
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );

    // Grant mod_jogos on geral -> existing JWT immediately works on geral!
    assert_eq!(
        app.clone()
            .oneshot(empty_req(
                "PUT",
                "/admin/rooms/geral/moderators/u-mod-jogos",
                Some(&admin_auth),
            ))
            .await
            .unwrap()
            .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        app.clone()
            .oneshot(empty_req(
                "POST",
                "/admin/rooms/geral/participants/target/mute",
                Some(&mod_jogos_auth),
            ))
            .await
            .unwrap()
            .status(),
        StatusCode::NO_CONTENT
    );

    // Unlinking all devices of `target` revokes its device secret immediately.
    assert_eq!(
        app.clone()
            .oneshot(empty_req(
                "DELETE",
                "/admin/users/target/devices",
                Some(&admin_auth),
            ))
            .await
            .unwrap()
            .status(),
        StatusCode::NO_CONTENT
    );
    let target_tok = serde_json::to_string(&TokenRequest {
        client_id: String::new(),
        display_name: "Target".to_owned(),
        room: "geral".to_owned(),
        invite_code: INVITE.to_owned(),
        room_key: None,
        device_secret: Some(target.device_secret),
    })
    .unwrap();
    assert_eq!(
        app.clone()
            .oneshot(token_request(&target_tok))
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn private_room_membership_requires_password_or_role_not_cached_keys() {
    let config = test_admin_config();
    let store = seeded_store(&config.rooms);
    let vip_hash = crate::config::hash_secret("segredo-vip").unwrap();
    store
        .update_room(
            "geral".to_owned(),
            RoomUpdate {
                password_hash: Some(Some(vip_hash.clone())),
                ..RoomUpdate::default()
            },
        )
        .await
        .unwrap();
    store
        .create_room("Filha".to_owned(), None, Some("geral".to_owned()))
        .await
        .unwrap();

    let dir = Arc::new(
        FakeDirectory::default()
            .with_participants("geral", &["ana", "bia"])
            .with_participants("filha", &["caio"]),
    );
    let grant = crate::room_access::move_key(
        &config.livekit_api_secret,
        "u-token-key",
        "filha",
        &vip_hash,
        crate::store::now_unix_ms(),
    );
    let app = router(state_with(config, dir, Some(store), Duration::ZERO));

    let u1 = register_user(&app, "u-unlock", "UnlockUser").await;
    let u2 = register_user(&app, "u-token-key", "KeyUser").await;
    let admin = register_user(&app, "u-admin", "Admin").await;
    let admin_auth = bearer_for_device(&app, &admin.device_secret, ADMIN_PASSWORD).await;

    let token_no_key = |room: &str, secret: &str| {
        serde_json::to_string(&TokenRequest {
            client_id: String::new(),
            display_name: "User".to_owned(),
            room: room.to_owned(),
            invite_code: INVITE.to_owned(),
            room_key: None,
            device_secret: Some(secret.to_owned()),
        })
        .unwrap()
    };

    // 1. Non-member without room_key is blocked on /token and hidden on /rooms.
    for room in ["geral", "filha"] {
        let res = app
            .clone()
            .oneshot(token_request(&token_no_key(room, &u1.device_secret)))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::FORBIDDEN);
        assert_eq!(error_message(res).await, ROOM_LOCKED_ERROR);
    }
    let mut rooms_req = rooms_request(Some(INVITE));
    rooms_req
        .headers_mut()
        .insert(DEVICE_SECRET_HEADER, u1.device_secret.parse().unwrap());
    let before_rooms: RoomsResponse =
        serde_json::from_slice(&body_bytes(app.clone().oneshot(rooms_req).await.unwrap()).await)
            .unwrap();
    assert!(!before_rooms.rooms[0].unlocked);
    assert!(before_rooms.rooms[0].participants.is_empty());

    // 2. Unlocking child room `filha` with `device_secret` records u1 as member of parent `geral`.
    let unlock_body = serde_json::to_string(&UnlockRoomRequest {
        invite_code: INVITE.to_owned(),
        password: "segredo-vip".to_owned(),
        device_secret: Some(u1.device_secret.clone()),
    })
    .unwrap();
    let unlock_res = app
        .clone()
        .oneshot(json_req("POST", "/rooms/filha/unlock", None, &unlock_body))
        .await
        .unwrap();
    assert_eq!(unlock_res.status(), StatusCode::OK);
    let unlocked: UnlockRoomResponse =
        serde_json::from_slice(&body_bytes(unlock_res).await).unwrap();
    assert_eq!(unlocked.room, "geral");

    // u1 now enters BOTH `geral` and `filha` without room_key, and sees occupants in GET /rooms.
    for room in ["geral", "filha"] {
        let res = app
            .clone()
            .oneshot(token_request(&token_no_key(room, &u1.device_secret)))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::OK, "{room}");
    }
    let mut rooms_req = rooms_request(Some(INVITE));
    rooms_req
        .headers_mut()
        .insert(DEVICE_SECRET_HEADER, u1.device_secret.parse().unwrap());
    let after_rooms: RoomsResponse =
        serde_json::from_slice(&body_bytes(app.clone().oneshot(rooms_req).await.unwrap()).await)
            .unwrap();
    let geral = after_rooms
        .rooms
        .iter()
        .find(|r| r.name == "geral")
        .unwrap();
    assert!(geral.locked && geral.unlocked);
    assert_eq!(geral.participants, vec!["ana", "bia"]);
    assert!(geral.identities.is_empty());
    let filha = after_rooms
        .rooms
        .iter()
        .find(|r| r.name == "filha")
        .unwrap();
    assert!(filha.locked && filha.unlocked);
    assert_eq!(filha.participants, vec!["caio"]);

    // A cached password key must not enroll another account.
    let with_key = |secret: &str, key: String| {
        serde_json::to_string(&TokenRequest {
            client_id: String::new(),
            display_name: "KeyUser".to_owned(),
            room: "filha".to_owned(),
            invite_code: INVITE.to_owned(),
            room_key: Some(key),
            device_secret: Some(secret.to_owned()),
        })
        .unwrap()
    };
    assert_eq!(
        app.clone()
            .oneshot(token_request(&with_key(
                &u2.device_secret,
                unlocked.room_key.clone()
            )))
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );

    // A temporary move into a child never enrolls the target in the child or parent.
    assert_eq!(
        app.clone()
            .oneshot(token_request(&with_key(&u2.device_secret, grant)))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    for room in ["geral", "filha"] {
        assert_eq!(
            app.clone()
                .oneshot(token_request(&token_no_key(room, &u2.device_secret)))
                .await
                .unwrap()
                .status(),
            StatusCode::FORBIDDEN
        );
    }

    // 3b. Unlocking via `x-device-secret` header also persists membership.
    let u3 = register_user(&app, "u-header-unlock", "HeaderUser").await;
    let unlock_no_body_secret = serde_json::to_string(&UnlockRoomRequest {
        invite_code: INVITE.to_owned(),
        password: "segredo-vip".to_owned(),
        device_secret: None,
    })
    .unwrap();
    let mut header_unlock = json_req("POST", "/rooms/geral/unlock", None, &unlock_no_body_secret);
    header_unlock
        .headers_mut()
        .insert(DEVICE_SECRET_HEADER, u3.device_secret.parse().unwrap());
    assert_eq!(
        app.clone().oneshot(header_unlock).await.unwrap().status(),
        StatusCode::OK
    );
    assert_eq!(
        app.clone()
            .oneshot(token_request(&token_no_key("filha", &u3.device_secret)))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );

    // Removing the parent membership also revokes the child's cached access.
    assert_eq!(
        app.clone()
            .oneshot(empty_req(
                "DELETE",
                "/admin/rooms/geral/members/u-unlock",
                Some(&admin_auth),
            ))
            .await
            .unwrap()
            .status(),
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        app.clone()
            .oneshot(token_request(&with_key(
                &u1.device_secret,
                unlocked.room_key.clone()
            )))
            .await
            .unwrap()
            .status(),
        StatusCode::FORBIDDEN
    );
    let mut req = rooms_request(Some(INVITE));
    req.headers_mut()
        .insert(DEVICE_SECRET_HEADER, u1.device_secret.parse().unwrap());
    req.headers_mut().insert(
        zenha_protocol::ROOM_KEYS_HEADER,
        format!("geral={}", unlocked.room_key).parse().unwrap(),
    );
    let rooms: RoomsResponse =
        serde_json::from_slice(&body_bytes(app.clone().oneshot(req).await.unwrap()).await).unwrap();
    assert!(
        rooms
            .rooms
            .iter()
            .filter(|r| r.name == "geral" || r.name == "filha")
            .all(|r| !r.unlocked && r.participants.is_empty())
    );
    assert_eq!(
        app.clone()
            .oneshot(json_req("POST", "/rooms/filha/unlock", None, &unlock_body))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        app.oneshot(token_request(&token_no_key("geral", &u1.device_secret)))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
}

#[tokio::test]
async fn account_moderation_works_without_the_admin_password() {
    let config = test_config();
    let store = seeded_store(&config.rooms);
    let app = router(state_with(
        config,
        default_fake_dir(),
        Some(store.clone()),
        Duration::ZERO,
    ));
    let pedro = register_user(&app, "pedro", "Pedro").await;
    let (status, _) = login_with_device(&app, &pedro.device_secret, "").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let (status, _) = login_with_device(&app, &pedro.device_secret, ADMIN_PASSWORD).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    store.add_admin("pedro".to_owned()).await.unwrap();
    let admin_auth = bearer_for_device(&app, &pedro.device_secret, "").await;
    let res = app
        .clone()
        .oneshot(empty_req("GET", "/admin/users", Some(&admin_auth)))
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);

    let auth = format!("Bearer {}", mint_room_jwt("ana", "Ana", "geral", true));
    for (method, uri) in [
        ("GET", "/admin/users"),
        ("POST", "/admin/users/ana/recovery-ticket"),
        ("DELETE", "/admin/users/ana/devices"),
        ("GET", "/admin/rooms/geral/moderators"),
        ("PUT", "/admin/rooms/geral/moderators/ana"),
        ("DELETE", "/admin/rooms/geral/moderators/ana"),
        ("GET", "/admin/rooms/geral/members"),
        ("PUT", "/admin/rooms/geral/members/ana"),
        ("DELETE", "/admin/rooms/geral/members/ana"),
    ] {
        let res = app
            .clone()
            .oneshot(empty_req(method, uri, Some(&auth)))
            .await
            .unwrap();
        assert_eq!(res.status(), StatusCode::FORBIDDEN, "{method} {uri}");
    }
}

#[tokio::test]
async fn device_link_is_single_use_expires_and_keeps_the_recovery_code() {
    let config = test_admin_config();
    let store = seeded_store(&config.rooms);
    let app = router(state_with(
        config,
        default_fake_dir(),
        Some(store.clone()),
        Duration::ZERO,
    ));
    let ana = register_user(&app, "ana", "Ana").await;
    let post = async |uri: &str, body: serde_json::Value| {
        let res = app
            .clone()
            .oneshot(json_req("POST", uri, None, &body.to_string()))
            .await
            .unwrap();
        (res.status(), body_bytes(res).await)
    };
    let create = async |secret: &str| {
        let (status, bytes) = post(
            "/account/device-link",
            serde_json::json!({ "device_secret": secret }),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        serde_json::from_slice::<RecoveryTicketResponse>(&bytes).unwrap()
    };
    let link = async |code: &str| {
        post(
            "/account/link",
            serde_json::json!({ "invite_code": INVITE, "code": code }),
        )
        .await
    };
    let recover = async |code: &str| {
        post(
            "/account/recover",
            serde_json::json!({ "invite_code": INVITE, "code": code, "display_name": "Ana" }),
        )
        .await
    };

    let (status, _) = post(
        "/account/device-link",
        serde_json::json!({ "device_secret": "unknown" }),
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let replaced = create(&ana.device_secret).await;
    let ticket = create(&ana.device_secret).await;
    assert!(ticket.expires_at_unix_ms <= now_unix_ms() + zenha_protocol::DEVICE_LINK_TTL_MS);
    assert_eq!(link(&replaced.code).await.0, StatusCode::UNAUTHORIZED);
    // A link code must not work as a recovery code, which would rotate the saved one.
    assert_eq!(recover(&ticket.code).await.0, StatusCode::UNAUTHORIZED);

    let (status, bytes) = link(&ticket.code).await;
    assert_eq!(status, StatusCode::OK);
    let linked: zenha_protocol::LinkDeviceResponse = serde_json::from_slice(&bytes).unwrap();
    assert_eq!((&*linked.user_id, &*linked.display_name), ("ana", "Ana"));
    assert_ne!(linked.device_secret, ana.device_secret);
    assert_eq!(link(&ticket.code).await.0, StatusCode::UNAUTHORIZED);

    let hash = |secret: &str| crate::secrets::hash_device_secret(secret);
    for secret in [&ana.device_secret, &linked.device_secret] {
        assert_eq!(
            store.lookup_device_user(hash(secret)).await.unwrap(),
            Some("ana".to_owned())
        );
    }

    let code_hash = hash_recovery_code("ABCDE-FGHJK-MNPQR-STVWX").unwrap();
    let now = now_unix_ms();
    store
        .create_device_link(hash(&ana.device_secret), code_hash.clone(), now, now - 1)
        .await
        .unwrap();
    assert_eq!(
        store
            .link_device(code_hash, "late".to_owned(), "late".to_owned(), now)
            .await
            .unwrap(),
        None
    );

    // Unlinking a device also cancels the link it may have created.
    let pending = create(&linked.device_secret).await;
    let (_, bytes) = post(
        "/account/devices",
        serde_json::json!({ "device_secret": ana.device_secret }),
    )
    .await;
    let list: zenha_protocol::DevicesResponse = serde_json::from_slice(&bytes).unwrap();
    let other = list.devices.iter().find(|d| !d.current).unwrap();
    post(
        "/account/devices",
        serde_json::json!({ "device_secret": ana.device_secret, "unlink": other.id }),
    )
    .await;
    assert_eq!(link(&pending.code).await.0, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn device_link_needs_the_invite_and_limits_wrong_codes() {
    let config = test_admin_config();
    let store = seeded_store(&config.rooms);
    let app = router(state_with(
        config,
        default_fake_dir(),
        Some(store),
        Duration::ZERO,
    ));
    let ana = register_user(&app, "ana", "Ana").await;
    let body = serde_json::json!({ "device_secret": ana.device_secret }).to_string();
    let res = app
        .clone()
        .oneshot(json_req("POST", "/account/device-link", None, &body))
        .await
        .unwrap();
    let ticket: RecoveryTicketResponse = serde_json::from_slice(&body_bytes(res).await).unwrap();
    let link = async |ip: &str, invite: &str, code: &str| {
        let body = serde_json::json!({ "invite_code": invite, "code": code }).to_string();
        let mut req = json_req("POST", "/account/link", None, &body);
        let ip: SocketAddr = ip.parse().unwrap();
        req.extensions_mut().insert(ConnectInfo(ip));
        app.clone().oneshot(req).await.unwrap().status()
    };
    let (attacker, friend) = ("198.51.100.10:5000", "198.51.100.11:5000");

    assert_eq!(
        link(friend, "wrong-invite", &ticket.code).await,
        StatusCode::UNAUTHORIZED
    );
    for code in ["ABCDE-FGHJK-MNPQR-STVWX", "short"].iter().cycle().take(5) {
        assert_eq!(link(attacker, INVITE, code).await, StatusCode::UNAUTHORIZED);
    }
    assert_eq!(
        link(attacker, INVITE, &ticket.code).await,
        StatusCode::TOO_MANY_REQUESTS
    );
    assert_eq!(link(friend, INVITE, &ticket.code).await, StatusCode::OK);
}

#[tokio::test]
async fn devices_are_scoped_to_the_account_and_unlink_rotates_recovery() {
    let config = test_admin_config();
    let store = seeded_store(&config.rooms);
    let app = router(state_with(
        config,
        default_fake_dir(),
        Some(store.clone()),
        Duration::ZERO,
    ));
    let first = register_user(&app, "ana", "Ana PC").await;
    let other = register_user(&app, "bia", "Bia").await;
    let req = serde_json::to_string(&RecoverAccountRequest {
        invite_code: INVITE.into(),
        code: first.recovery_code.clone(),
        display_name: "Notebook".into(),
    })
    .unwrap();
    let res = app
        .clone()
        .oneshot(json_req("POST", "/account/recover", None, &req))
        .await
        .unwrap();
    let second: AccountResponse = serde_json::from_slice(&body_bytes(res).await).unwrap();
    let request = |device: &AccountResponse, unlink: Option<String>| {
        let body = serde_json::to_string(&zenha_protocol::DevicesRequest {
            device_secret: device.device_secret.clone(),
            cached_code: Some(device.recovery_code.clone()),
            unlink,
        })
        .unwrap();
        app.clone()
            .oneshot(json_req("POST", "/account/devices", None, &body))
    };
    let decode = async |res| -> zenha_protocol::DevicesResponse {
        serde_json::from_slice(&body_bytes(res).await).unwrap()
    };
    let list = decode(request(&first, None).await.unwrap()).await;
    assert!(!list.code_valid);
    assert_eq!(list.devices.len(), 2);
    assert!(list.devices[0].current);
    let target = list.devices[1].id.clone();
    let foreign = decode(request(&other, Some(target.clone())).await.unwrap()).await;
    assert_eq!(foreign.devices.len(), 1);
    assert!(foreign.new_code.is_none());
    let unchanged = decode(request(&second, Some(target.clone())).await.unwrap()).await;
    assert!(unchanged.code_valid);
    assert_eq!(unchanged.devices.len(), 2);
    let updated = decode(request(&first, Some(target)).await.unwrap()).await;
    assert_eq!(updated.devices.len(), 1);
    assert!(updated.new_code.is_some());
    assert_eq!(
        request(&second, None).await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn moderators_cannot_act_on_the_admin_and_unlinking_revokes_moderation_tokens() {
    let config = test_admin_config();
    let store = seeded_store(&config.rooms);
    let dir = Arc::new(FakeDirectory::default().with_participants("geral", &["u-admin", "bia"]));
    let app = router(state_with(config, dir, Some(store), Duration::ZERO));
    let admin = register_user(&app, "u-admin", "Admin").await;
    let moderator = register_user(&app, "u-mod", "Mod").await;
    let admin_auth = bearer_for_device(&app, &admin.device_secret, ADMIN_PASSWORD).await;
    let send = |method: &'static str, uri: String, auth: String| {
        app.clone().oneshot(empty_req(method, &uri, Some(&auth)))
    };
    let added = send(
        "PUT",
        "/admin/rooms/geral/moderators/u-mod".to_owned(),
        admin_auth.clone(),
    )
    .await
    .unwrap();
    assert_eq!(added.status(), StatusCode::NO_CONTENT);
    let mod_auth = bearer_for_device(&app, &moderator.device_secret, "").await;

    for action in ["mute", "stop-share", "kick", "move"] {
        let uri = format!("/admin/rooms/geral/participants/u-admin/{action}");
        let res = send("POST", uri, mod_auth.clone()).await.unwrap();
        assert_eq!(res.status(), StatusCode::FORBIDDEN, "{action}");
    }
    let kick_other = "/admin/rooms/geral/participants/bia/kick".to_owned();
    let res = send("POST", kick_other.clone(), mod_auth.clone())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);

    let unlinked = send(
        "DELETE",
        "/admin/users/u-mod/devices".to_owned(),
        admin_auth,
    )
    .await
    .unwrap();
    assert_eq!(unlinked.status(), StatusCode::NO_CONTENT);
    let res = send("POST", kick_other, mod_auth).await.unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
}
