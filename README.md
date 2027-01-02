# Zenha

Voice rooms for friends who play together, on Windows or in the browser. See who's online, talk while you play and join a Gamers Club match from the room chat.

**[Download for Windows x64](https://github.com/Pedroklg/zenha/releases/latest)** · [Website](https://get-zenha.pgcs.dev) · [Open in the browser](https://zenha.pgcs.dev) · [Gamers Club setup](#gamers-club) · [Host a server](docs/deploy.md) · [Build from source](#building-from-source)

![A voice room with a live screen share available, Gamers Club lobby and match cards, and an image shared in chat](docs/images/chat.png)

<sub>Captured in demo mode with fictional data. The app is in Brazilian Portuguese.</sub>

## Get started

1. Pick the **setup.exe** installer or extract the **portable ZIP** from [GitHub Releases](https://github.com/Pedroklg/zenha/releases). The installer adds a Start Menu shortcut and opens `zenha://` invites without requiring administrator rights.
2. Open an invite from a friend, or enter the server address and invite code in Zenha. Choose a display name.
3. Select **Entrar** next to a room to join voice. You can close the window to the tray and stay in the call.

Want to explore on your own? Run `zenha.exe --demo` to try simulated rooms, messages and screen sharing without a server.

> Zenha creates an account automatically on each server. Save the recovery code shown on first connection to restore your account on another PC. Server admins can grant membership and assign moderators.

## Inside a room

| Find your friends | Watch a screen share |
| --- | --- |
| ![Lobby showing who is in each room and which rooms are locked](docs/images/room.png) | ![Demo video with a volume slider and room chat alongside the stream](docs/images/screen-share.png) |

- **Voice** — Use voice activation or push-to-talk. Tune noise suppression, echo cancellation and the noise gate with a live level meter. Voice reconnects automatically after a network drop.
- **In-game controls** — Mute, deafen or talk with global hotkeys. Audio cues tell you when friends join or leave. Windows may block shortcuts if the game runs as administrator.
- **Screen sharing** — Share a window or monitor at up to 1080p60 with app or system audio. Zenha uses GPU H.264 encoding and tries a direct connection to the first viewer, with server fallback.
- **Chat** — Save messages, send files up to 50 MB and open [images in the built-in viewer](docs/images/image-viewer.png). Collapse chat while watching a stream and check the unread badge later.

## In the browser

Every Zenha server also serves a web app for computers and phones, like [this one](https://zenha.pgcs.dev). Open the group's invite link in a browser and enter a room without installing anything. It has voice, chat, files and the screens your friends share.

![The web app with fictional data: rooms on the left, a shared screen in the middle and chat on the right](docs/images/web.png)

- **Same account** — In the Windows app, open **Configurações → Dispositivos** and select **Gerar link**. Scan the QR code with your phone or paste the link in the browser.
- **Windows app only** — Hotkeys that work inside a game need the Windows app. To share your screen from the browser, use a computer.

## Light on the PC

Listening to four friends in a voice call uses less than 1% of the CPU, 68 MB of memory and no measurable GPU time on a Ryzen 7 5700X3D with a Radeon RX 9060 XT. While you talk, noise suppression takes it to about 2% of the CPU. The [benchmark](docs/benchmark.md) has the other scenarios, the limits of the test and the script to repeat it.

## Gamers Club

Get lobby links and match details in whichever room you're in. Select **Copiar** to copy the connect command or **Conectar** to join through Steam.

1. In Zenha, open **Configurações → Integrações** and copy your personal webhook URL. Keep it private.
2. Open the **Discord** tab in the GamersClub Booster browser extension.
3. Paste the URL into the webhook field, enter `Zenha` under **Nome do servidor** and select **Testar**. Check the room chat for the test card.

When Zenha is in the background, click a Windows notification to open a lobby in your browser or copy the match command and join through Steam.

<details>
<summary>Show the integration settings</summary>

![Gamers Club settings with a fictional webhook URL and a copy button](docs/images/settings.png)

</details>

## Installation and troubleshooting

The installer uses `%LOCALAPPDATA%\Programs\Zenha`. Settings in `%APPDATA%\zenha` survive uninstall. Windows Credential Manager stores server passwords. The binaries are unsigned, so Windows SmartScreen may show a warning on first launch.

<details>
<summary>Zenha won't start or a device isn't working</summary>

- Logs of the last runs are in `%LOCALAPPDATA%\zenha\logs`, one file per run.
- **Zenha (diagnostico)** in the Start Menu (or `zenha.exe --diagnostico`) saves `zenha-diagnostico.txt` on the Desktop: app version, Windows, GPU and audio devices, running `zenha.exe` processes, recent crash entries from the Event Viewer and the tail of the last logs. No passwords.
- `zenha.exe --debug` logs in more detail. To watch it live in PowerShell: `& "$env:LOCALAPPDATA\Programs\Zenha\zenha.exe" --debug | Out-Host`.

</details>

## Self-hosting

One script installs [LiveKit](https://github.com/livekit/livekit), `zenha-server`, the web app and Caddy on a Linux server with a domain. Friends can join from the Windows app or the browser. Admins can manage rooms, move participants, stop shares and rotate the invite code. See the [quick start](docs/deploy.md#quick-start-any-linux-server).

## Building from source

You need the following tools to build on Windows.

- Windows 10 or 11 (x64); the target is `x86_64-pc-windows-msvc`
- [rustup](https://rustup.rs) (the toolchain in [rust-toolchain.toml](rust-toolchain.toml) installs itself)
- Visual Studio Build Tools with "Desktop development with C++"
- A `livekit-server` binary for local media tests

```powershell
cargo client -- --demo
```

The web app lives in [`web/`](web/) and needs [Bun](https://bun.sh). With `cargo server` running, use `bun install` and `bun run dev` there. `bun run check` runs its type check and tests.

For a local call, copy `.env.example` to `.env` on first setup. Run each command in a separate terminal from the repository root.

```powershell
livekit-server --dev
cargo server
cargo client
```

| Command | What it does |
| --- | --- |
| `cargo ci` | Boundary checks, `fmt --check`, clippy (`-D warnings`), workspace tests and `cargo deny` |
| `cargo lint` | Clippy on all workspace targets |
| `cargo server` | Runs `zenha-server` |
| `cargo client` | Runs the `zenha` desktop client |
| `cargo fmt --all` | Formats the workspace |

`cargo run -p zenha-server -- hash-password` reads a password from stdin and prints the Argon2 hash for `ZENHA_INVITE_CODE_HASH`.

`scripts\package.cmd` builds the release zip into `dist\`, and the installer too when Inno Setup 6 is installed. Releases are published from a PC with `scripts\release.cmd`; see [Releases and updates](docs/deploy.md#6-releases-and-updates).

## Architecture

The `egui` UI (`zenha-client`) talks to the media engine (`zenha-core`) only through `Command` and `Event` channels, so the UI thread never blocks. `zenha-core` is the only crate that uses the LiveKit SDK. `zenha-server` checks the invite code, issues short-lived room tokens and stores accounts, room memberships and saved messages in SQLite.

See [docs/architecture.md](docs/architecture.md) for diagrams and [docs/adr/](docs/adr/) for decision records.

| Path | Contents |
| --- | --- |
| [`crates/zenha-protocol`](crates/zenha-protocol/README.md) | Shared `serde` types and size limits |
| [`crates/zenha-core`](crates/zenha-core/README.md) | Session, audio, noise suppression, capture and video; the only LiveKit SDK user |
| [`crates/zenha-client`](crates/zenha-client/README.md) | Desktop UI (`zenha.exe`), `eframe`/`egui` |
| [`crates/zenha-server`](crates/zenha-server/README.md) | HTTP server: invite check, LiveKit tokens, rooms, saved chat, admin |
| [`crates/zenha-e2e`](crates/zenha-e2e/README.md) | End-to-end harness with scripted bots and a WASAPI loopback probe |
| `xtask` | `cargo ci`, review checks, icon generation |
| [`deploy`](deploy/README.md) | Server config and OpenTofu infrastructure |
| `installer` | Inno Setup script |
| `docs` | Architecture, deployment, standards and ADRs |

`CLAUDE.md` files at the root and in each crate are short guides for AI coding agents.

## Contributing and security

- [CONTRIBUTING.md](CONTRIBUTING.md): conventions, crate boundaries, commits, manual testing.
- [SECURITY.md](SECURITY.md): how to report a vulnerability.

## License

Choose either [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE).
