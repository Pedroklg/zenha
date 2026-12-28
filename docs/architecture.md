# Architecture

Each friend runs `zenha.exe` on Windows. One small server runs `livekit-server` (the SFU that forwards audio, video and data) and `zenha-server` (invite check, tokens, rooms, saved chat).

## Crates and boundaries

```mermaid
flowchart TD
  subgraph PC["Client (zenha.exe)"]
    client["zenha-client<br/>egui UI, state, settings, hotkeys, tray"]
    core["zenha-core<br/>session, audio, capture, video"]
    client -- "Command (channel)" --> core
    core -- "Event (channel)" --> client
  end
  subgraph SRV["Server"]
    server["zenha-server<br/>axum + SQLite"]
  end
  proto["zenha-protocol<br/>serde types only"]
  e2e["zenha-e2e<br/>test harness"]
  sdk[["livekit + libwebrtc<br/>client SDK"]]
  api[["livekit-api<br/>server API, JWT"]]

  client --> proto
  core --> proto
  server --> proto
  e2e --> core
  e2e --> proto
  core --> sdk
  server --> api
```

- Only `zenha-core` depends on `livekit` and `libwebrtc`, and no SDK type appears in its public API. `cargo ci` checks this.
- `zenha-client` never imports `livekit`. It sends `Command`s and polls `Event`s through `SessionHandle`; the UI thread never blocks or does I/O.
- `zenha-protocol` holds the JSON types and `MAX_*` limits shared by client and server. No I/O, no async.
- `zenha-server` uses `livekit-api` only to sign tokens and call the LiveKit server API (list participants, moderation, data messages).
- Screen capture sits behind the `FrameSource` trait, so the capturer can change without touching the rest.

| Component | Does | Does not |
| --- | --- | --- |
| `zenha-client` | Window, screens, room list, chat, video display, settings, hotkeys, tray | Networking, LiveKit SDK |
| `zenha-core` | LiveKit session, token client, microphone, noise suppression, screen and game audio capture, file transfers | UI |
| `zenha-protocol` | Shared request/response types and validation | I/O |
| `zenha-server` | Invite check (Argon2), room JWTs, room list, saved chat, admin routes | Media |
| `livekit-server` | Receives each track once and forwards it to subscribers | App logic |

## Joining a room

```mermaid
sequenceDiagram
  participant C as Client (zenha-core)
  participant T as zenha-server
  participant DB as SQLite (chat.db)
  participant L as livekit-server

  C->>T: GET /rooms (x-invite-code and x-room-keys headers)
  T->>T: verify invite code (Argon2)
  T->>DB: read room list
  T->>L: list participants (server API)
  T-->>C: rooms with occupants (hidden for locked rooms without a key)
  C->>T: POST /rooms/{room}/unlock (invite_code, password), only for a locked room
  T-->>C: room_key
  C->>T: POST /token (client_id, display_name, room, invite_code, room_key)
  T->>T: verify invite, validate fields, check room exists and room key
  T-->>C: JWT for that room only (short TTL) + livekit_url
  C->>L: connect with the JWT (WebRTC)
  L-->>C: audio, video, chat and file data
  C->>T: POST /rooms/{room}/chat (Bearer JWT), only for saved messages
  T->>DB: store the message, author taken from the JWT
```

- The invite code is checked against `ZENHA_INVITE_CODE_HASH`, or against a hash rotated by an admin and kept in SQLite.
- Accounts are automatic per device, with no email or account password: `POST /account/register` claims `client_id` as `user_id` and returns a 32-byte CSPRNG `device_secret` (base64url) and a 100-bit Crockford Base32 `recovery_code` (`XXXXX-XXXXX-XXXXX-XXXXX`). `POST /account/recover` links a new device using either the recovery code or a 24-hour single-use admin ticket (rotating the recovery code while keeping existing devices), and `POST /account/recovery-code` rotates the recovery code for a linked device. `POST /account/devices` lists the account's devices and can unlink another one, which also rotates the recovery code. The client keeps the current code in Windows Credential Manager and shows it only while the server still accepts it. Only SHA-256 hashes are stored in SQLite. On database startup, existing `client_id`s from `avatars`, `chat_messages` and `client_reports` are seeded into `users` without devices so their first registration claims their history.
- When `device_secret` is sent on `POST /token`, `POST /personal-hook` or `POST /admin/login`, the server resolves `identity = user_id` from the device hash (ignoring `client_id` in the body) and updates `last_used`/`last_name`. Without `device_secret`, the legacy `client_id` flow stays available unless `ZENHA_REQUIRE_ACCOUNT=true` is set.
- The token's identity is the authenticated `user_id` (or legacy `client_id`), its name is the trimmed display name, and it grants only the requested room.
- A room can have a password (Argon2 hash in SQLite) and one parent room; nesting is one level deep. `POST /rooms/{room}/unlock` checks the password (rate-limited) and returns a `room_key`: HMAC-SHA256 over the room name and its password hash, keyed with the LiveKit API secret. The parent's password and key also open its children. Changing a password changes the hash, so old keys stop working.
- Private rooms also support per-user membership (`room_members` in SQLite; membership in a parent room covers its children). Unlocking with the password and a valid `device_secret` records membership in the password-owning room. Removing that membership revokes automatic access on the next request. A cached key cannot restore it. Members enter via `POST /token` and see occupants in `GET /rooms` (via the optional `x-device-secret` header) without needing a `room_key`.
- A member can add private rooms to the server invite: `POST /room-invites` returns one grant per password-owning room (HMAC over room, password hash and expiry), sent in the link as `salas`. `POST /room-invites/accept` records membership for the linked device. Grants last 7 days or until the password changes. They are stateless, so a removed member can return with a link that is still valid.
- During migration only legacy clients may enter with a cached password key. A global admin move supplies a signed key for that user and destination only. The client keeps it in memory for reconnects for up to five minutes. The move does not grant membership or unlock other rooms.
- Without a valid key or membership, `GET /rooms` returns the room's name, count and `locked` flag but no occupants, and `POST /token` answers `403 room_locked`. The invite code is still required for every route.
- Chat messages go over LiveKit data. Only messages a user marks as saved reach the token server; history is read back with `GET /rooms/{room}/chat`.
- Files go over LiveKit byte streams, up to 50 MB, and never touch the token server.
- Profile photos go to `PUT /avatar` (Bearer JWT). The server re-encodes them as 128x128 PNG in the same database and serves them with `GET /avatar/{identity}?v=<version>`. The version travels in the `zenha.avatar` participant attribute, and clients cache each version on disk.
- The same database stores the rooms (seeded once from `ZENHA_ROOM_LIST`), accounts, devices, recovery tickets, roles (`admins`, `room_moderators`, `room_members`), Gamers Club posts (kept for 12 hours) and the rotated invite hash.
- Admin and moderation routes (`/admin/*`) need an account with a role. The first admin is set on the server with `zenha-server grant-admin`; `ZENHA_ADMIN_CODE_HASH` only serves the password login of clients up to v0.3.0. Account-bound moderation JWTs check `admins` and `room_moderators` in SQLite on every request: global admins manage rooms, invites, users, roles, memberships, recovery tickets and devices; room moderators can mute, stop-share, kick, move (to public rooms or locked rooms where the target is a member), delete saved messages, and see participant `identities` in `GET /rooms` only for the rooms they moderate. Legacy password-only admin JWTs (without `device_secret`) and no-database deployments remain global admins during transition.

## Audio

1. The microphone is captured by the SDK's platform audio (Off mode) or by WASAPI plus RNNoise (Reduced) or DPDFNet-2 with automatic RNNoise fallback (Enhanced, default), then encoded to Opus. The web app runs the same DPDFNet-2 model with ONNX Runtime Web in a worker and falls back to the browser's own suppression.
2. LiveKit forwards the track without transcoding.
3. Each receiver decodes, mixes and plays it.

Game audio for a share comes from a per-process or system WASAPI loopback and is published as a separate track.

## Video

1. On Windows the share stays on the GPU (`gpu_share`): Windows Graphics Capture grabs the monitor or window, the D3D11 video processor scales it and converts it to NV12, and a Media Foundation hardware H.264 encoder (AMD, NVIDIA or Intel) produces the stream, published as pre-encoded video. A small BGRA copy feeds the sharer's preview. A window resize rebuilds the pipeline on the same device.
2. If the GPU path fails to start, or `ZENHA_GPU_SHARE=0` is set, a `FrameSource` captures on the CPU, `zenha-core` converts the frame to I420 and the SDK encodes it with VP9.
3. LiveKit forwards the track only to participants watching that share.
4. The receiver keeps only the latest frame (`FrameSlot`) and the UI uploads it to an `egui` texture.

## Client threads

| Thread | Does | Rule |
| --- | --- | --- |
| UI | Draws frames and reads pending events every frame | Never blocks or does I/O |
| Tokio runtime | Session, networking, chat, file transfers | Talks to the UI only through channels |
| Capture | Produces video frames (GPU share: captures, converts and encodes) | Drops late frames |
| WASAPI capture | Microphone (Reduced/Enhanced) and share audio | Fixed 10 ms frames |
| SDK audio | Microphone and playout in the default modes | Managed by `libwebrtc` |

Server-side deployment is described in [deploy.md](deploy.md).
