//! SQLite schema and migrations.

use rusqlite::{Connection, params};

use super::messages::now_unix_ms;
use super::{BUSY_TIMEOUT, ChatStoreError};

pub(super) fn init_schema(conn: &Connection) -> Result<(), ChatStoreError> {
    conn.busy_timeout(BUSY_TIMEOUT)?;
    conn.pragma_update(None, "auto_vacuum", "INCREMENTAL")?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS chat_messages (
                room TEXT NOT NULL,
                id TEXT NOT NULL,
                sender_id TEXT NOT NULL,
                sender_name TEXT NOT NULL,
                text TEXT NOT NULL,
                sent_at_unix_ms INTEGER NOT NULL,
                saved_at_unix_ms INTEGER NOT NULL,
                PRIMARY KEY (room, id)
            );
            CREATE INDEX IF NOT EXISTS idx_chat_messages_room_order
                ON chat_messages (room, saved_at_unix_ms DESC, id DESC);
            CREATE TABLE IF NOT EXISTS rooms (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                position INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_rooms_position
                ON rooms (position ASC, id ASC);
            CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS avatars (
                identity TEXT PRIMARY KEY,
                png BLOB NOT NULL,
                version TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS webhooks (
                id TEXT PRIMARY KEY,
                room TEXT NOT NULL,
                name TEXT NOT NULL,
                token_hash TEXT NOT NULL,
                created_at_unix_ms INTEGER NOT NULL
            );
            CREATE TABLE IF NOT EXISTS webhook_posts (
                id TEXT PRIMARY KEY,
                room TEXT NOT NULL,
                webhook_id TEXT NOT NULL,
                post_json TEXT NOT NULL,
                created_at_unix_ms INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_webhook_posts_room_order
                ON webhook_posts (room, created_at_unix_ms DESC);
            CREATE TABLE IF NOT EXISTS client_reports (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                client_id TEXT NOT NULL,
                display_name TEXT NOT NULL,
                version TEXT NOT NULL,
                os TEXT NOT NULL,
                received_at_unix_ms INTEGER NOT NULL,
                events_json TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_client_reports_client
                ON client_reports (client_id, id DESC);
            CREATE TABLE IF NOT EXISTS users (
                user_id TEXT PRIMARY KEY,
                recovery_hash TEXT,
                created_at_unix_ms INTEGER NOT NULL
            );
            CREATE UNIQUE INDEX IF NOT EXISTS idx_users_recovery_hash
                ON users (recovery_hash) WHERE recovery_hash IS NOT NULL;
            CREATE TABLE IF NOT EXISTS devices (
                device_id TEXT PRIMARY KEY,
                user_id TEXT NOT NULL,
                secret_hash TEXT NOT NULL UNIQUE,
                created_at_unix_ms INTEGER NOT NULL,
                last_used_unix_ms INTEGER NOT NULL,
                last_name TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_devices_user_id
                ON devices (user_id);
            CREATE TABLE IF NOT EXISTS recovery_tickets (
                code_hash TEXT PRIMARY KEY,
                user_id TEXT NOT NULL,
                expires_at_unix_ms INTEGER NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_recovery_tickets_user_id
                ON recovery_tickets (user_id);
            CREATE TABLE IF NOT EXISTS admins (
                user_id TEXT PRIMARY KEY
            );
            CREATE TABLE IF NOT EXISTS room_moderators (
                room_id TEXT NOT NULL,
                user_id TEXT NOT NULL,
                PRIMARY KEY (room_id, user_id)
            );
            CREATE INDEX IF NOT EXISTS idx_room_moderators_user
                ON room_moderators (user_id);
            CREATE TABLE IF NOT EXISTS room_members (
                room_id TEXT NOT NULL,
                user_id TEXT NOT NULL,
                PRIMARY KEY (room_id, user_id)
            );
            CREATE INDEX IF NOT EXISTS idx_room_members_user
                ON room_members (user_id);",
    )?;
    add_missing_columns(
        conn,
        "rooms",
        &[("password_hash", "TEXT"), ("parent", "TEXT")],
    )?;
    // Set only on tickets created to link a device; holds the name that device starts with.
    add_missing_columns(conn, "recovery_tickets", &[("link_name", "TEXT")])?;
    migrate_known_users(conn)?;
    Ok(())
}

fn add_missing_columns(
    conn: &Connection,
    table: &'static str,
    wanted: &[(&'static str, &'static str)],
) -> Result<(), ChatStoreError> {
    let mut stmt = conn.prepare("SELECT name FROM pragma_table_info(?1)")?;
    let columns = stmt
        .query_map([table], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    for (column, kind) in wanted {
        if !columns.iter().any(|c| c == column) {
            conn.execute(
                &format!("ALTER TABLE {table} ADD COLUMN {column} {kind}"),
                [],
            )?;
        }
    }
    Ok(())
}

fn migrate_known_users(conn: &Connection) -> Result<(), ChatStoreError> {
    let now = i64::try_from(now_unix_ms()).unwrap_or(i64::MAX);
    conn.execute(
        "INSERT OR IGNORE INTO users (user_id, recovery_hash, created_at_unix_ms)
         SELECT DISTINCT id, NULL, ?1 FROM (
             SELECT identity AS id FROM avatars
             UNION
             SELECT sender_id AS id FROM chat_messages
             UNION
             SELECT client_id AS id FROM client_reports
         )
         WHERE id != ''",
        params![now],
    )?;
    Ok(())
}
