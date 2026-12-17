# zenha-server

`axum` HTTP server. It checks the invite code (Argon2), manages automatic per-device accounts and roles, issues short-lived LiveKit tokens for one room, lists rooms with their occupants, checks per-room passwords and memberships, stores saved chat messages, rooms and webhooks in SQLite, and serves the optional admin/moderation routes. See the [join flow](../../docs/architecture.md#joining-a-room).

| Module | Contents |
| --- | --- |
| `main` | Startup and the `hash-password` subcommand |
| `config` | `Config` from environment variables (secrets omitted from `Debug`) |
| `secrets` | CSPRNG generation (`rustls` ring `SystemRandom`) and SHA-256 hashing of device secrets and Crockford Base32 recovery codes |
| `routes/` | Router and auth (`mod`), `account`, `token`, `rooms`, `chat`, `hooks` (public `POST /hooks/{id}/{token}`), `admin/` (`mod`, `accounts`, `webhooks`), `rate_limit`; large handler tests live in `tests.rs` beside the handlers |
| `token` | LiveKit and admin/account-moderation JWT signing and verification |
| `directory` | LiveKit server API: participants, moderation, data packets |
| `store/` | SQLite store for saved messages, rooms (title, order, password hash, parent), accounts/devices/recovery tickets/roles/members, incoming webhooks (token stored as SHA-256) and the rotated invite hash |
| `room_access` | Room keys (HMAC-SHA256) and the rule that a parent's password opens its children |

Main routes: `GET /health`, `POST /account/register`, `POST /account/recover`, `POST /account/recovery-code`, `POST /account/devices`, `POST /token`, `POST /personal-hook`, `GET /rooms`, `POST /rooms/{room}/unlock`, `GET`/`POST /rooms/{room}/chat`, `DELETE /rooms/{room}/chat/{id}`, `PUT`/`DELETE /avatar`, `GET /avatar/{identity}` and `/admin/*`. `zenha-server grant-admin` lists accounts and makes one an admin.

Accounts, roles and private room membership:

- Clients register automatically with `POST /account/register` (`{invite_code, client_id, display_name}` -> `{user_id, device_secret, recovery_code}`). Existing `client_id`s from `avatars`, `chat_messages` and `client_reports` are migrated on database startup with no devices so they can be claimed once; already-claimed accounts return `409 account_already_claimed`.
- `POST /account/recover` links a new device with either the user's recovery code (Crockford Base32, case- and hyphen-insensitive) or a 24-hour single-use admin ticket (`POST /admin/users/{user_id}/recovery-ticket`), rotating the recovery code while keeping existing devices. `POST /account/recovery-code` rotates the recovery code for a linked device.
- Passing `device_secret` on `POST /token`, `POST /personal-hook` or `POST /admin/login` authenticates the device (`identity = user_id`, ignoring `client_id`) and updates `last_used`/`last_name`. Without `device_secret`, the legacy `client_id` flow stays active while `ZENHA_REQUIRE_ACCOUNT` is unset/false.
- `POST /admin/login` with `device_secret` + password promotes the user to global admin; with `device_secret` alone it succeeds for global admins and room moderators (`403` otherwise). Account-bound moderation JWTs check SQLite roles on every request: global admins manage rooms, invites, webhooks, users (`/admin/users`), recovery tickets, device unlinking (`DELETE /admin/users/{user_id}/devices`), room moderators (`/admin/rooms/{room}/moderators`) and room members (`/admin/rooms/{room}/members`); room moderators can mute, stop-share, kick, move (only to public rooms or locked rooms where the target is a member), delete saved chat and see participant `identities` in `GET /rooms` only for the rooms they moderate.

Room passwords and membership: an admin sets `password` and `parent` in `POST /admin/rooms` and `PATCH /admin/rooms/{id}` (an empty string removes them; a parent must be a top-level room). `POST /rooms/{room}/unlock` takes `{invite_code, password, device_secret?}` (or `x-device-secret` header) and returns `{room, room_key}`, where `room` is the room that owns the password (the room itself or its parent), and records the user as a member of `room` when `device_secret` is present. Cached password keys are ignored for authenticated accounts. Removing membership revokes future automatic access even when the device has a saved key. Members enter locked rooms (and their children) via `POST /token` and see occupants in `GET /rooms` (with `x-device-secret`) without sending `room_key`. Legacy clients during migration still send keys in `x-room-keys` / `room_key`; otherwise a locked room hides occupants and `/token` fails with `403 room_locked`. Global admin moves grant a five-minute reconnect window bound to the participant and destination. They never add a member.

Configuration comes from environment variables (`.env` in development; see [.env.example](../../.env.example)): `LIVEKIT_URL`, `LIVEKIT_API_KEY`, `LIVEKIT_API_SECRET`, `ZENHA_INVITE_CODE_HASH` (or plaintext `ZENHA_INVITE_CODE`, with a startup warning), `ZENHA_ADMIN_CODE_HASH`, `ZENHA_BIND_ADDR`, `ZENHA_CHAT_DB`, `ZENHA_ROOM_LIST`, `ZENHA_TOKEN_TTL_SECS`, `ZENHA_REQUIRE_ACCOUNT`.

```powershell
cargo server                                             # run with .env
"password" | cargo run -p zenha-server -- hash-password
cargo test --workspace
```

Handler tests call the router with `tower::ServiceExt::oneshot`, an in-memory SQLite store and a fake LiveKit directory; no port or `livekit-server` is needed. Production deployment: [docs/deploy.md](../../docs/deploy.md).
