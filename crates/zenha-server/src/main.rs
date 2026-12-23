mod avatar;
mod config;
mod directory;
mod room_access;
mod routes;
mod secrets;
mod store;
mod token;

use std::net::SocketAddr;
use std::sync::Arc;

use anyhow::Context;
use tokio::net::TcpListener;

use crate::config::Config;
use crate::directory::{LiveKitDirectory, OccupantsCache};
use crate::routes::{
    AccountRecoverLimiter, AccountRegisterLimiter, AdminLoginLimiter, AppState, AvatarRateLimiter,
    ChatRateLimiter, DEFAULT_ADMIN_FAILURE_DELAY, InviteCache, InviteLimiter, RoomInviteLimiter,
    RoomUnlockLimiter, router,
};
use crate::store::ChatStore;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    if std::env::args().nth(1).as_deref() == Some("hash-password") {
        let mut line = String::new();
        std::io::stdin()
            .read_line(&mut line)
            .context("reading password from stdin")?;
        let hash = config::hash_password(&line)?;
        println!("{hash}");
        return Ok(());
    }

    // A missing .env is fine: production reads real environment variables.
    let _ = dotenvy::dotenv();

    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    let config = Config::from_env().context("loading configuration")?;

    if std::env::args().nth(1).as_deref() == Some("grant-admin") {
        let store = ChatStore::open(&config.chat_db_path).context("opening database")?;
        return grant_admin(&store, std::env::args().nth(2)).await;
    }
    tracing::info!(?config, "starting");
    if let Some(dir) = &config.web_dir {
        anyhow::ensure!(
            dir.join("index.html").is_file(),
            "ZENHA_WEB_DIR has no index.html: {}",
            dir.display()
        );
    }

    let db_path = config.chat_db_path.clone();
    let seed_rooms = config.rooms.clone();
    let store = tokio::task::spawn_blocking(move || -> anyhow::Result<ChatStore> {
        let store = ChatStore::open(&db_path)?;
        store.seed_rooms_if_empty_sync(&seed_rooms)?;
        Ok(store)
    })
    .await
    .context("database init task failed")?
    .context("opening account and room database")?;
    let chat = Some(Arc::new(store));

    let listener = TcpListener::bind(config.bind_addr)
        .await
        .with_context(|| format!("binding {}", config.bind_addr))?;

    #[expect(
        deprecated,
        reason = "aws-lc aborts on a bad OPENSSL_ia32cap; ring has no post-quantum key exchange yet"
    )]
    let _ = rustls::crypto::ring::default_provider().install_default();

    let directory =
        Arc::new(LiveKitDirectory::new(&config).context("initializing livekit client")?);
    let state = AppState {
        config: Arc::new(config),
        directory: directory.clone(),
        moderator: directory,
        occupants_cache: Some(Arc::new(OccupantsCache::default())),
        chat,
        invite_cache: Arc::new(InviteCache::default()),
        chat_limiter: Arc::new(ChatRateLimiter::default()),
        avatar_limiter: Arc::new(AvatarRateLimiter::default()),
        admin_login_limiter: Arc::new(AdminLoginLimiter::default()),
        unlock_limiter: Arc::new(RoomUnlockLimiter::default()),
        invite_limiter: Arc::new(InviteLimiter::default()),
        account_register_limiter: Arc::new(AccountRegisterLimiter::default()),
        room_invite_limiter: Arc::new(RoomInviteLimiter::default()),
        account_recover_limiter: Arc::new(AccountRecoverLimiter::default()),
        admin_failure_delay: DEFAULT_ADMIN_FAILURE_DELAY,
    };

    axum::serve(
        listener,
        router(state).into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(shutdown_signal())
    .await
    .context("serving")
}

/// Without an id, lists the accounts so the owner can pick theirs.
async fn grant_admin(store: &ChatStore, user_id: Option<String>) -> anyhow::Result<()> {
    let users = store.list_users().await?;
    let Some(user_id) = user_id else {
        for user in users {
            let role = if user.is_admin { "admin" } else { "" };
            println!("{}\t{}\t{role}", user.user_id, user.last_name);
        }
        return Ok(());
    };
    let user = users
        .iter()
        .find(|user| user.user_id == user_id)
        .context("no account with this id; open the app on this server first")?;
    anyhow::ensure!(
        user.device_count > 0,
        "this account has no linked PC yet; open the app on this server first"
    );
    store.add_admin(user_id).await?;
    println!("admin granted to {}", user.last_name);
    Ok(())
}

async fn shutdown_signal() {
    if let Err(err) = tokio::signal::ctrl_c().await {
        tracing::error!(%err, "could not listen for ctrl-c");
    }
}
