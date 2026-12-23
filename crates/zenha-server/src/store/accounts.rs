//! Accounts, linked devices, recovery tickets, administrators, room moderators and room members.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use zenha_protocol::{AdminUser, LinkedDevice};

use super::{ChatStore, ChatStoreError};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegisterOutcome {
    Registered,
    AlreadyClaimed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoomAccessOutcome {
    Updated,
    RoomNotFound,
    UserNotFound,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UserRoles {
    pub is_admin: bool,
    pub moderated_rooms: HashSet<String>,
}

impl UserRoles {
    pub fn has_any_moderation_role(&self) -> bool {
        self.is_admin || !self.moderated_rooms.is_empty()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoomRole {
    Moderator,
    Member,
}

impl ChatStore {
    pub async fn register_account(
        &self,
        user_id: String,
        device_id: String,
        secret_hash: String,
        recovery_hash: String,
        display_name: String,
        now_unix_ms: u64,
    ) -> Result<RegisterOutcome, ChatStoreError> {
        self.with_conn(move |conn| {
            register_account_sync(
                conn,
                &user_id,
                &device_id,
                &secret_hash,
                &recovery_hash,
                &display_name,
                now_unix_ms,
            )
        })
        .await
    }

    pub async fn recover_account(
        &self,
        code_hash: String,
        new_device_id: String,
        new_secret_hash: String,
        new_recovery_hash: String,
        display_name: String,
        now_unix_ms: u64,
    ) -> Result<Option<String>, ChatStoreError> {
        self.with_conn(move |conn| {
            recover_account_sync(
                conn,
                &code_hash,
                &new_device_id,
                &new_secret_hash,
                &new_recovery_hash,
                &display_name,
                now_unix_ms,
            )
        })
        .await
    }

    pub async fn rotate_recovery_code(
        &self,
        secret_hash: String,
        new_recovery_hash: String,
        now_unix_ms: u64,
    ) -> Result<Option<String>, ChatStoreError> {
        self.with_conn(move |conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let found: Option<(String, String)> = tx
                .query_row(
                    "SELECT device_id, user_id FROM devices WHERE secret_hash = ?1",
                    params![secret_hash],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            let Some((device_id, user_id)) = found else {
                return Ok(None);
            };
            tx.execute(
                "UPDATE devices SET last_used_unix_ms = ?1 WHERE device_id = ?2",
                params![to_sql_ms(now_unix_ms), device_id],
            )?;
            tx.execute(
                "DELETE FROM recovery_tickets WHERE user_id=?1",
                params![user_id],
            )?;
            tx.execute(
                "UPDATE users SET recovery_hash = ?1 WHERE user_id = ?2",
                params![new_recovery_hash, user_id],
            )?;
            tx.commit()?;
            Ok(Some(user_id))
        })
        .await
    }

    /// Resolves a device by its secret hash and updates `last_used_unix_ms` (and `last_name` when provided).
    pub async fn authenticate_device(
        &self,
        secret_hash: String,
        now_unix_ms: u64,
        display_name: Option<String>,
    ) -> Result<Option<String>, ChatStoreError> {
        self.with_conn(move |conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let found: Option<(String, String)> = tx
                .query_row(
                    "SELECT device_id, user_id FROM devices WHERE secret_hash = ?1",
                    params![secret_hash],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            let Some((device_id, user_id)) = found else {
                return Ok(None);
            };
            match display_name {
                Some(name) => {
                    tx.execute(
                        "UPDATE devices SET last_used_unix_ms = ?1, last_name = ?2 WHERE device_id = ?3",
                        params![to_sql_ms(now_unix_ms), name, device_id],
                    )?;
                }
                None => {
                    tx.execute(
                        "UPDATE devices SET last_used_unix_ms = ?1 WHERE device_id = ?2",
                        params![to_sql_ms(now_unix_ms), device_id],
                    )?;
                }
            }
            tx.commit()?;
            Ok(Some(user_id))
        })
        .await
    }

    /// Read-only device lookup used by `GET /rooms` so room polling avoids SQLite writes.
    pub async fn lookup_device_user(
        &self,
        secret_hash: String,
    ) -> Result<Option<String>, ChatStoreError> {
        self.with_conn(move |conn| {
            let found = conn
                .query_row(
                    "SELECT user_id FROM devices WHERE secret_hash = ?1",
                    params![secret_hash],
                    |row| row.get(0),
                )
                .optional()?;
            Ok(found)
        })
        .await
    }

    pub async fn add_admin(&self, user_id: String) -> Result<(), ChatStoreError> {
        self.with_conn(move |conn| {
            conn.execute(
                "INSERT OR IGNORE INTO admins (user_id) VALUES (?1)",
                params![user_id],
            )?;
            Ok(())
        })
        .await
    }

    pub async fn get_user_roles(&self, user_id: String) -> Result<UserRoles, ChatStoreError> {
        self.with_conn(move |conn| {
            let tx = conn.transaction()?;
            let is_admin: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM admins WHERE user_id = ?1)",
                params![user_id],
                |row| row.get(0),
            )?;
            if is_admin {
                return Ok(UserRoles {
                    is_admin: true,
                    moderated_rooms: HashSet::new(),
                });
            }
            let mut stmt = tx.prepare("SELECT room_id FROM room_moderators WHERE user_id = ?1")?;
            let rows = stmt.query_map(params![user_id], |row| row.get::<_, String>(0))?;
            let mut moderated_rooms = HashSet::new();
            for row in rows {
                moderated_rooms.insert(row?);
            }
            Ok(UserRoles {
                is_admin: false,
                moderated_rooms,
            })
        })
        .await
    }

    pub async fn user_member_rooms(
        &self,
        user_id: String,
    ) -> Result<HashSet<String>, ChatStoreError> {
        self.with_conn(move |conn| {
            let mut stmt = conn.prepare("SELECT room_id FROM room_members WHERE user_id = ?1")?;
            let rows = stmt.query_map(params![user_id], |row| row.get::<_, String>(0))?;
            let mut rooms = HashSet::new();
            for row in rows {
                rooms.insert(row?);
            }
            Ok(rooms)
        })
        .await
    }

    pub async fn is_member_of_any(
        &self,
        user_id: String,
        room_ids: Vec<String>,
    ) -> Result<bool, ChatStoreError> {
        self.with_conn(move |conn| {
            let mut stmt =
                conn.prepare("SELECT 1 FROM room_members WHERE room_id = ?1 AND user_id = ?2")?;
            for room_id in room_ids {
                let found: Option<i64> = stmt
                    .query_row(params![room_id, user_id], |row| row.get(0))
                    .optional()?;
                if found.is_some() {
                    return Ok(true);
                }
            }
            Ok(false)
        })
        .await
    }

    /// Persists room membership after a password unlock or a room invite.
    pub async fn record_room_member(
        &self,
        room_id: String,
        user_id: String,
    ) -> Result<(), ChatStoreError> {
        self.with_conn(move |conn| {
            conn.execute(
                "INSERT OR IGNORE INTO room_members (room_id, user_id) VALUES (?1, ?2)",
                params![room_id, user_id],
            )?;
            Ok(())
        })
        .await
    }

    pub async fn add_room_role(
        &self,
        role: RoomRole,
        room_id: String,
        user_id: String,
    ) -> Result<RoomAccessOutcome, ChatStoreError> {
        self.with_conn(move |conn| add_room_role_sync(conn, &room_id, &user_id, role))
            .await
    }

    pub async fn remove_room_role(
        &self,
        role: RoomRole,
        room_id: String,
        user_id: String,
    ) -> Result<Option<()>, ChatStoreError> {
        self.with_conn(move |conn| remove_room_role_sync(conn, &room_id, &user_id, role))
            .await
    }

    pub async fn list_room_role(
        &self,
        role: RoomRole,
        room_id: String,
    ) -> Result<Option<Vec<String>>, ChatStoreError> {
        self.with_conn(move |conn| list_room_role_sync(conn, &room_id, role))
            .await
    }

    pub async fn list_users(&self) -> Result<Vec<AdminUser>, ChatStoreError> {
        self.with_conn(list_users_sync).await
    }

    pub async fn create_recovery_ticket(
        &self,
        user_id: String,
        code_hash: String,
        expires_at_unix_ms: u64,
        now_unix_ms: u64,
    ) -> Result<bool, ChatStoreError> {
        self.with_conn(move |conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let exists: Option<i64> = tx
                .query_row(
                    "SELECT 1 FROM users WHERE user_id = ?1",
                    params![user_id],
                    |row| row.get(0),
                )
                .optional()?;
            if exists.is_none() {
                return Ok(false);
            }
            tx.execute(
                "DELETE FROM recovery_tickets WHERE expires_at_unix_ms <= ?1",
                params![to_sql_ms(now_unix_ms)],
            )?;
            tx.execute(
                "INSERT INTO recovery_tickets (code_hash, user_id, expires_at_unix_ms)
                 VALUES (?1, ?2, ?3)",
                params![code_hash, user_id, to_sql_ms(expires_at_unix_ms)],
            )?;
            tx.commit()?;
            Ok(true)
        })
        .await
    }

    /// Replaces the caller's pending device link. `None` for an unknown device secret.
    pub async fn create_device_link(
        &self,
        secret_hash: String,
        code_hash: String,
        expires_at_unix_ms: u64,
        now_unix_ms: u64,
    ) -> Result<Option<String>, ChatStoreError> {
        self.with_conn(move |conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let found: Option<(String, String)> = tx
                .query_row(
                    "SELECT user_id, last_name FROM devices WHERE secret_hash = ?1",
                    params![secret_hash],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            let Some((user_id, name)) = found else {
                return Ok(None);
            };
            tx.execute(
                "DELETE FROM recovery_tickets
                 WHERE expires_at_unix_ms <= ?1 OR (user_id = ?2 AND link_name IS NOT NULL)",
                params![to_sql_ms(now_unix_ms), user_id],
            )?;
            tx.execute(
                "INSERT INTO recovery_tickets (code_hash, user_id, expires_at_unix_ms, link_name)
                 VALUES (?1, ?2, ?3, ?4)",
                params![code_hash, user_id, to_sql_ms(expires_at_unix_ms), name],
            )?;
            tx.commit()?;
            Ok(Some(user_id))
        })
        .await
    }

    /// Consumes a device link and adds the device, keeping the recovery code.
    /// Returns `(user_id, display name)`, or `None` when the code is unknown, used or expired.
    pub async fn link_device(
        &self,
        code_hash: String,
        device_id: String,
        secret_hash: String,
        now_unix_ms: u64,
    ) -> Result<Option<(String, String)>, ChatStoreError> {
        self.with_conn(move |conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let now_sql = to_sql_ms(now_unix_ms);
            let linked: Option<(String, String)> = tx
                .query_row(
                    "DELETE FROM recovery_tickets
                     WHERE code_hash = ?1 AND expires_at_unix_ms > ?2 AND link_name IS NOT NULL
                     RETURNING user_id, link_name",
                    params![code_hash, now_sql],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            let Some((user_id, name)) = linked else {
                return Ok(None);
            };
            tx.execute(
                "INSERT INTO devices (device_id, user_id, secret_hash, created_at_unix_ms, last_used_unix_ms, last_name)
                 VALUES (?1, ?2, ?3, ?4, ?4, ?5)",
                params![device_id, user_id, secret_hash, now_sql, name],
            )?;
            tx.commit()?;
            Ok(Some((user_id, name)))
        })
        .await
    }

    /// Lists the caller's devices and optionally unlinks another one of them, which also
    /// replaces the recovery code the removed device may have saved.
    /// Returns `(devices, cached code still valid, removed)`, or `None` for an unknown secret.
    pub async fn manage_devices(
        &self,
        secret_hash: String,
        cached_code_hash: Option<String>,
        unlink: Option<(String, String)>,
    ) -> Result<Option<(Vec<LinkedDevice>, bool, bool)>, ChatStoreError> {
        self.with_conn(move |conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let found: Option<(String, String, Option<String>)> = tx
                .query_row(
                    "SELECT d.device_id, d.user_id, u.recovery_hash
                     FROM devices d JOIN users u ON u.user_id = d.user_id
                     WHERE d.secret_hash = ?1",
                    params![secret_hash],
                    |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                )
                .optional()?;
            let Some((own_device, user_id, recovery_hash)) = found else {
                return Ok(None);
            };
            let mut removed = false;
            if let Some((target, new_recovery_hash)) = unlink
                && target != own_device
            {
                removed = tx.execute(
                    "DELETE FROM devices WHERE device_id = ?1 AND user_id = ?2",
                    params![target, user_id],
                )? == 1;
                if removed {
                    tx.execute(
                        "UPDATE users SET recovery_hash = ?1 WHERE user_id = ?2",
                        params![new_recovery_hash, user_id],
                    )?;
                    tx.execute(
                        "DELETE FROM recovery_tickets WHERE user_id = ?1",
                        params![user_id],
                    )?;
                }
            }
            let devices = tx
                .prepare(
                    "SELECT device_id, last_name, last_used_unix_ms FROM devices
                     WHERE user_id = ?1
                     ORDER BY device_id = ?2 DESC, last_used_unix_ms DESC",
                )?
                .query_map(params![user_id, own_device], |row| {
                    let id: String = row.get(0)?;
                    Ok(LinkedDevice {
                        current: id == own_device,
                        id,
                        last_name: row.get(1)?,
                        last_used_unix_ms: from_sql_ms(row.get(2)?),
                    })
                })?
                .collect::<Result<Vec<_>, _>>()?;
            tx.commit()?;
            let code_valid =
                !removed && cached_code_hash.is_some() && cached_code_hash == recovery_hash;
            Ok(Some((devices, code_valid, removed)))
        })
        .await
    }

    pub async fn unlink_user_devices(
        &self,
        user_id: String,
    ) -> Result<Option<usize>, ChatStoreError> {
        self.with_conn(move |conn| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let exists: Option<i64> = tx
                .query_row(
                    "SELECT 1 FROM users WHERE user_id = ?1",
                    params![user_id],
                    |row| row.get(0),
                )
                .optional()?;
            if exists.is_none() {
                return Ok(None);
            }
            tx.execute(
                "DELETE FROM recovery_tickets WHERE user_id=?1",
                params![user_id],
            )?;
            // The removed PCs may have the recovery code saved; only a new admin ticket restores access.
            tx.execute(
                "UPDATE users SET recovery_hash = 'revoked:' || user_id WHERE user_id = ?1",
                params![user_id],
            )?;
            let removed = tx.execute("DELETE FROM devices WHERE user_id = ?1", params![user_id])?;
            tx.commit()?;
            Ok(Some(removed))
        })
        .await
    }
}

fn to_sql_ms(ms: u64) -> i64 {
    i64::try_from(ms).unwrap_or(i64::MAX)
}

fn from_sql_ms(ms: i64) -> u64 {
    u64::try_from(ms).unwrap_or(0)
}

fn register_account_sync(
    conn: &mut Connection,
    user_id: &str,
    device_id: &str,
    secret_hash: &str,
    recovery_hash: &str,
    display_name: &str,
    now_unix_ms: u64,
) -> Result<RegisterOutcome, ChatStoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let existing: Option<Option<String>> = tx
        .query_row(
            "SELECT recovery_hash FROM users WHERE user_id = ?1",
            params![user_id],
            |row| row.get(0),
        )
        .optional()?;
    let now_sql = to_sql_ms(now_unix_ms);
    match existing {
        None => {
            tx.execute(
                "INSERT INTO users (user_id, recovery_hash, created_at_unix_ms)
                 VALUES (?1, ?2, ?3)",
                params![user_id, recovery_hash, now_sql],
            )?;
        }
        Some(existing_recovery) => {
            let device_count: i64 = tx.query_row(
                "SELECT COUNT(*) FROM devices WHERE user_id = ?1",
                params![user_id],
                |row| row.get(0),
            )?;
            // Only unclaimed migration rows (no device and no recovery code) may register directly.
            if device_count > 0 || existing_recovery.is_some() {
                return Ok(RegisterOutcome::AlreadyClaimed);
            }
            tx.execute(
                "UPDATE users SET recovery_hash = ?1 WHERE user_id = ?2",
                params![recovery_hash, user_id],
            )?;
        }
    }
    tx.execute(
        "INSERT INTO devices (device_id, user_id, secret_hash, created_at_unix_ms, last_used_unix_ms, last_name)
         VALUES (?1, ?2, ?3, ?4, ?4, ?5)",
        params![device_id, user_id, secret_hash, now_sql, display_name],
    )?;
    tx.commit()?;
    Ok(RegisterOutcome::Registered)
}

fn recover_account_sync(
    conn: &mut Connection,
    code_hash: &str,
    new_device_id: &str,
    new_secret_hash: &str,
    new_recovery_hash: &str,
    display_name: &str,
    now_unix_ms: u64,
) -> Result<Option<String>, ChatStoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let now_sql = to_sql_ms(now_unix_ms);
    tx.execute(
        "DELETE FROM recovery_tickets WHERE expires_at_unix_ms <= ?1",
        params![now_sql],
    )?;

    let by_recovery: Option<String> = tx
        .query_row(
            "SELECT user_id FROM users WHERE recovery_hash = ?1",
            params![code_hash],
            |row| row.get(0),
        )
        .optional()?;

    let user_id = match by_recovery {
        Some(uid) => Some(uid),
        None => {
            let by_ticket: Option<String> = tx
                .query_row(
                    "SELECT user_id FROM recovery_tickets
                     WHERE code_hash = ?1 AND expires_at_unix_ms > ?2 AND link_name IS NULL",
                    params![code_hash, now_sql],
                    |row| row.get(0),
                )
                .optional()?;
            if by_ticket.is_some() {
                tx.execute(
                    "DELETE FROM recovery_tickets WHERE code_hash = ?1",
                    params![code_hash],
                )?;
            }
            by_ticket
        }
    };

    let Some(user_id) = user_id else {
        tx.commit()?;
        return Ok(None);
    };

    tx.execute(
        "DELETE FROM recovery_tickets WHERE user_id=?1",
        params![user_id],
    )?;
    tx.execute(
        "UPDATE users SET recovery_hash = ?1 WHERE user_id = ?2",
        params![new_recovery_hash, user_id],
    )?;
    tx.execute(
        "INSERT INTO devices (device_id, user_id, secret_hash, created_at_unix_ms, last_used_unix_ms, last_name)
         VALUES (?1, ?2, ?3, ?4, ?4, ?5)",
        params![new_device_id, user_id, new_secret_hash, now_sql, display_name],
    )?;
    tx.commit()?;
    Ok(Some(user_id))
}

fn add_room_role_sync(
    conn: &mut Connection,
    room_id: &str,
    user_id: &str,
    role: RoomRole,
) -> Result<RoomAccessOutcome, ChatStoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let room_exists: Option<i64> = tx
        .query_row("SELECT 1 FROM rooms WHERE id = ?1", params![room_id], |r| {
            r.get(0)
        })
        .optional()?;
    if room_exists.is_none() {
        return Ok(RoomAccessOutcome::RoomNotFound);
    }
    let user_exists: Option<i64> = tx
        .query_row(
            "SELECT 1 FROM users WHERE user_id = ?1",
            params![user_id],
            |r| r.get(0),
        )
        .optional()?;
    if user_exists.is_none() {
        return Ok(RoomAccessOutcome::UserNotFound);
    }
    let sql = match role {
        RoomRole::Moderator => {
            "INSERT OR IGNORE INTO room_moderators (room_id, user_id) VALUES (?1, ?2)"
        }
        RoomRole::Member => "INSERT OR IGNORE INTO room_members (room_id, user_id) VALUES (?1, ?2)",
    };
    tx.execute(sql, params![room_id, user_id])?;
    tx.commit()?;
    Ok(RoomAccessOutcome::Updated)
}

fn remove_room_role_sync(
    conn: &mut Connection,
    room_id: &str,
    user_id: &str,
    role: RoomRole,
) -> Result<Option<()>, ChatStoreError> {
    let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let room_exists: Option<i64> = tx
        .query_row("SELECT 1 FROM rooms WHERE id = ?1", params![room_id], |r| {
            r.get(0)
        })
        .optional()?;
    if room_exists.is_none() {
        return Ok(None);
    }
    let sql = match role {
        RoomRole::Moderator => "DELETE FROM room_moderators WHERE room_id = ?1 AND user_id = ?2",
        RoomRole::Member => "DELETE FROM room_members WHERE room_id = ?1 AND user_id = ?2",
    };
    tx.execute(sql, params![room_id, user_id])?;
    tx.commit()?;
    Ok(Some(()))
}

fn list_room_role_sync(
    conn: &mut Connection,
    room_id: &str,
    role: RoomRole,
) -> Result<Option<Vec<String>>, ChatStoreError> {
    let tx = conn.transaction()?;
    let room_exists: Option<i64> = tx
        .query_row("SELECT 1 FROM rooms WHERE id = ?1", params![room_id], |r| {
            r.get(0)
        })
        .optional()?;
    if room_exists.is_none() {
        return Ok(None);
    }
    let sql = match role {
        RoomRole::Moderator => {
            "SELECT user_id FROM room_moderators WHERE room_id = ?1 ORDER BY user_id ASC"
        }
        RoomRole::Member => {
            "SELECT user_id FROM room_members WHERE room_id = ?1 ORDER BY user_id ASC"
        }
    };
    let mut stmt = tx.prepare(sql)?;
    let rows = stmt.query_map(params![room_id], |row| row.get::<_, String>(0))?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(Some(out))
}

fn rooms_by_user(
    conn: &Connection,
    role: RoomRole,
) -> Result<HashMap<String, Vec<String>>, ChatStoreError> {
    let sql = match role {
        RoomRole::Moderator => "SELECT user_id, room_id FROM room_moderators ORDER BY room_id ASC",
        RoomRole::Member => "SELECT user_id, room_id FROM room_members ORDER BY room_id ASC",
    };
    let mut stmt = conn.prepare(sql)?;
    let rows = stmt.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    let mut rooms: HashMap<String, Vec<String>> = HashMap::new();
    for row in rows {
        let (user_id, room_id) = row?;
        rooms.entry(user_id).or_default().push(room_id);
    }
    Ok(rooms)
}

fn list_users_sync(conn: &mut Connection) -> Result<Vec<AdminUser>, ChatStoreError> {
    let tx = conn.transaction()?;
    let mut moderators = rooms_by_user(&tx, RoomRole::Moderator)?;
    let mut members = rooms_by_user(&tx, RoomRole::Member)?;
    let mut stmt = tx.prepare(
        "SELECT
             u.user_id,
             COALESCE(
                 (SELECT d.last_name FROM devices d
                  WHERE d.user_id = u.user_id
                  ORDER BY d.last_used_unix_ms DESC, d.device_id ASC
                  LIMIT 1),
                 ''
             ) AS last_name,
             (SELECT MAX(d.last_used_unix_ms) FROM devices d WHERE d.user_id = u.user_id) AS last_used_unix_ms,
             (SELECT COUNT(*) FROM devices d WHERE d.user_id = u.user_id) AS device_count,
             EXISTS(SELECT 1 FROM admins a WHERE a.user_id = u.user_id) AS is_admin
         FROM users u
         ORDER BY COALESCE(last_used_unix_ms, u.created_at_unix_ms) DESC, u.user_id ASC",
    )?;
    let rows = stmt.query_map([], |row| {
        let user_id: String = row.get(0)?;
        let last_name: String = row.get(1)?;
        let last_used: Option<i64> = row.get(2)?;
        let device_count: i64 = row.get(3)?;
        let is_admin: bool = row.get(4)?;
        Ok((user_id, last_name, last_used, device_count, is_admin))
    })?;
    let mut out = Vec::new();
    for row in rows {
        let (user_id, last_name, last_used, device_count, is_admin) = row?;
        let moderated_rooms = moderators.remove(&user_id).unwrap_or_default();
        let member_rooms = members.remove(&user_id).unwrap_or_default();
        out.push(AdminUser {
            user_id,
            last_name,
            last_used_unix_ms: last_used.map(from_sql_ms),
            device_count: usize::try_from(device_count).unwrap_or(0),
            is_admin,
            moderated_rooms,
            member_rooms,
        });
    }
    Ok(out)
}

pub(super) fn delete_room_roles(conn: &Connection, room_id: &str) -> Result<(), ChatStoreError> {
    conn.execute(
        "DELETE FROM room_moderators WHERE room_id = ?1",
        params![room_id],
    )?;
    conn.execute(
        "DELETE FROM room_members WHERE room_id = ?1",
        params![room_id],
    )?;
    Ok(())
}
