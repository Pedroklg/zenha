//! Per-room password: access key (HMAC-SHA256) and parent room inheritance rule.

use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use zenha_protocol::MAX_ROOMS_COUNT;

use crate::store::RoomRecord;

const KEY_LABEL: &[u8] = b"zenha.room_key.v1";

/// Access key of `room` while its password has hash `password_hash`.
pub fn room_key(secret: &str, room: &str, password_hash: &str) -> String {
    let message = [
        KEY_LABEL,
        b"\0",
        room.as_bytes(),
        b"\0",
        password_hash.as_bytes(),
    ]
    .concat();
    hmac_sha256(secret.as_bytes(), &message)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn key_matches(secret: &str, room: &str, password_hash: &str, provided: &str) -> bool {
    room_key(secret, room, password_hash)
        .as_bytes()
        .ct_eq(provided.as_bytes())
        .into()
}

/// A move grants a short reconnect window, never a reusable room password.
pub fn move_key(
    secret: &str,
    identity: &str,
    destination: &str,
    hash: &str,
    issued: u64,
) -> String {
    let message = format!("zenha.move.v1\0{identity}\0{destination}\0{hash}\0{issued}");
    let mac: String = hmac_sha256(secret.as_bytes(), message.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("move.{issued}.{mac}")
}

pub fn move_key_matches(
    secret: &str,
    identity: &str,
    destination: &str,
    hash: &str,
    key: &str,
    now: u64,
) -> bool {
    const WINDOW_MS: u64 = 5 * 60 * 1000;
    let Some(issued) = key
        .strip_prefix("move.")
        .and_then(|s| s.split_once('.'))
        .and_then(|(time, _)| time.parse::<u64>().ok())
    else {
        return false;
    };
    issued <= now
        && now - issued < WINDOW_MS
        && bool::from(
            move_key(secret, identity, destination, hash, issued)
                .as_bytes()
                .ct_eq(key.as_bytes()),
        )
}

/// One room of an invite: whoever has it becomes a member until `expires_ms` or a password change.
/// Stateless, so a member removed from the room can use a link that is still valid.
pub fn room_grant(secret: &str, room: &str, hash: &str, expires_ms: u64) -> String {
    let message = format!("zenha.room_grant.v1\0{room}\0{hash}\0{expires_ms}");
    let mac: String = hmac_sha256(secret.as_bytes(), message.as_bytes())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("{room}.{expires_ms}.{mac}")
}

/// Rooms of `code` (grants joined by `,`) that are still valid.
pub fn granted_rooms(secret: &str, rooms: &[RoomRecord], code: &str, now: u64) -> Vec<String> {
    code.split(',')
        .take(MAX_ROOMS_COUNT)
        .filter_map(|grant| {
            let (id, rest) = grant.split_once('.')?;
            let expires = rest.split_once('.')?.0.parse::<u64>().ok()?;
            let room = rooms.iter().find(|room| room.id == id)?;
            let hash = room.password_hash.as_deref()?;
            let valid: bool = room_grant(secret, id, hash, expires)
                .as_bytes()
                .ct_eq(grant.as_bytes())
                .into();
            (valid && now < expires).then(|| id.to_owned())
        })
        .collect()
}

/// Rooms whose password applies to `room`: itself and the parent room, when they have a password.
pub fn lock_owners<'a>(rooms: &'a [RoomRecord], room: &'a RoomRecord) -> Vec<(&'a str, &'a str)> {
    let parent = room
        .parent
        .as_deref()
        .and_then(|id| rooms.iter().find(|r| r.id == id));
    [Some(room), parent]
        .into_iter()
        .flatten()
        .filter_map(|r| r.password_hash.as_deref().map(|hash| (r.id.as_str(), hash)))
        .collect()
}

pub(crate) fn hmac_sha256(key: &[u8], message: &[u8]) -> [u8; 32] {
    const BLOCK: usize = 64;
    let mut block = [0u8; BLOCK];
    if key.len() > BLOCK {
        block[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let pad = |byte: u8| block.map(|b| b ^ byte);
    let inner = Sha256::new()
        .chain_update(pad(0x36))
        .chain_update(message)
        .finalize();
    Sha256::new()
        .chain_update(pad(0x5c))
        .chain_update(inner)
        .finalize()
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(id: &str, parent: Option<&str>, hash: Option<&str>) -> RoomRecord {
        RoomRecord {
            id: id.to_owned(),
            title: id.to_owned(),
            position: 0,
            parent: parent.map(str::to_owned),
            password_hash: hash.map(str::to_owned),
        }
    }

    #[test]
    fn hmac_matches_rfc_4231_vector() {
        let mac = hmac_sha256(b"Jefe", b"what do ya want for nothing?");
        let hex: String = mac.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(
            hex,
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn room_grant_is_bound_to_room_password_and_time() {
        let rooms = [
            record("vip", None, Some("hash")),
            record("time", None, Some("outro")),
            record("aberta", None, None),
        ];
        let vip = room_grant("s", "vip", "hash", 1000);
        let time = room_grant("s", "time", "antigo", 1000);
        let open = room_grant("s", "aberta", "", 1000);
        let code = format!("{vip},{time},{open},lixo,a.b,a.1.c");
        assert_eq!(granted_rooms("s", &rooms, &code, 999), ["vip"]);
        assert!(granted_rooms("s", &rooms, &code, 1000).is_empty());
        assert!(granted_rooms("outra", &rooms, &code, 999).is_empty());
        assert!(granted_rooms("s", &rooms, &vip.replace("1000", "9999"), 999).is_empty());
        assert!(granted_rooms("s", &rooms, &vip.replace("vip", "time"), 999).is_empty());
    }

    #[test]
    fn move_key_is_bound_to_user_destination_password_and_time() {
        let key = super::move_key("s", "ana", "child", "hash", 100);
        let valid = |id, room, hash, now| super::move_key_matches("s", id, room, hash, &key, now);
        assert!(valid("ana", "child", "hash", 300099));
        assert!(!valid("ana", "child", "hash", 300100));
        assert!(!valid("ana", "child", "hash", 99));
        assert!(!valid("bob", "child", "hash", 100));
        assert!(!valid("ana", "parent", "hash", 100));
        assert!(!valid("ana", "child", "changed", 100));
    }

    #[test]
    fn keys_depend_on_room_hash_and_secret() {
        let key = room_key("secret", "vip", "hash-1");
        assert!(key_matches("secret", "vip", "hash-1", &key));
        assert!(!key_matches("secret", "outra", "hash-1", &key));
        assert!(!key_matches("secret", "vip", "hash-2", &key));
        assert!(!key_matches("other", "vip", "hash-1", &key));
        assert!(!key_matches("secret", "vip", "hash-1", ""));
    }

    #[test]
    fn lock_owners_include_own_and_parent_passwords() {
        let rooms = vec![
            record("mae", None, Some("h-mae")),
            record("filha", Some("mae"), None),
            record("trancada", Some("mae"), Some("h-filha")),
            record("livre", None, None),
        ];
        assert_eq!(lock_owners(&rooms, &rooms[0]), vec![("mae", "h-mae")]);
        assert_eq!(lock_owners(&rooms, &rooms[1]), vec![("mae", "h-mae")]);
        assert_eq!(
            lock_owners(&rooms, &rooms[2]),
            vec![("trancada", "h-filha"), ("mae", "h-mae")]
        );
        assert!(lock_owners(&rooms, &rooms[3]).is_empty());
    }
}
