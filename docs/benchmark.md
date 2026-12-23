# Benchmark

What the Windows app costs on a gaming PC, measured on 2026-12-23 with the v0.4 development build.

| Scenario | CPU, whole PC | CPU, one core | Memory | Committed memory | GPU |
| --- | --- | --- | --- | --- | --- |
| Lobby, window open | 0.01% | 0.1% | 41 MB | 113 MB | 0% |
| Voice call, 4 friends talking | 2.2% | 35% | 67 MB | 139 MB | 0% |
| Same call, app in the tray | 2.3% | 37% | 25 MB | 199 MB | 0% |
| Watching a 1080p stream, 59 fps received | 5.2% | 83% | 118 MB | 224 MB | 2% |
| Sharing a 1080p window, 42 fps delivered | 2.1% | 34% | 75 MB | 278 MB | 10% |
| Idle in the tray | 0% | 0% | 1 MB | 111 MB | 0% |

`zenha.exe` is 89 MB. The v0.3.3 installer is 34 MB.

## Hardware

AMD Ryzen 7 5700X3D (8 cores, 16 threads), AMD Radeon RX 9060 XT, 32 GB of RAM, Windows 11 Pro.

## How to read it

- **CPU** is the share of all 16 threads, the way Task Manager shows it. The next column is the same time as a share of a single thread.
- **Memory** is the private working set, the "Memory" column of Task Manager. In the tray the app hands its idle pages back to Windows, so that number drops a lot. **Committed memory** does not have that effect and is the fairer number for the two tray rows.
- **GPU** is the busiest engine of the process. Windows reports whole percentages, so 0% means less than 1%.
- Reinforced noise suppression, the default, is on in every call.
- The calls also include Zenha's own microphone, open for the whole run.

## Limits

- This is one PC, in normal use during the test, and one 12 second sample for each row. Earlier runs put the voice call between 1.8% and 2.2%.
- The friends are bots on the same PC, sending a tone. The network is local. The CPU time of the bots and of the server is not counted.
- The shared window asked for 60 fps and got 42. The source is a dense test pattern. The AMD encoder does not change its bitrate while it runs and went over the 6.2 Mbps that the connection allowed, so Zenha skipped frames to stay inside it. Delivering 60 fps would cost more than this row shows.

## Repeat it

Start a [local server](../README.md#building-from-source), put `ffplay` in the `PATH`, and run:

```powershell
cargo build --release -p zenha-client -p zenha-e2e
pwsh docs\benchmark\benchmark.ps1 -Server http://127.0.0.1:8787 -Invite YOUR_INVITE
```

The script opens windows for about three minutes. It uses its own settings folder, refuses to run when the PC already has an account on that server, and deletes the account it created from the PC at the end.
