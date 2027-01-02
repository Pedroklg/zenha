# Benchmark

What the Windows app costs on a gaming PC, measured on 2027-01-02 with the code of v0.4.9.

| Scenario | CPU, whole PC | CPU, one core | Memory | Committed memory | GPU |
| --- | --- | --- | --- | --- | --- |
| Lobby, window open | 0% | 0% | 43 MB | 113 MB | 0% |
| Voice call, 4 friends talking, you listening | 0.3% | 5% | 68 MB | 138 MB | 0% |
| Same call, you talking all the time | 1.7% | 28% | 68 MB | 140 MB | 0% |
| Same call, you listening, app in the tray | 0.5% | 8% | 7 MB | 167 MB | 0% |
| Watching a 1080p stream, 60 fps received, you listening | 2.6% | 41% | 132 MB | 238 MB | 2% |
| Sharing a 1080p window, 60 fps delivered, you listening | 1.3% | 21% | 61 MB | 245 MB | 14% |
| Idle in the tray | 0% | 0% | 1 MB | 112 MB | 0% |

`zenha.exe` is 96 MB. The v0.4.8 installer is 35 MB.

## Hardware

AMD Ryzen 7 5700X3D (8 cores, 16 threads), AMD Radeon RX 9060 XT, 32 GB of RAM, Windows 11 Pro.

## How to read it

- **CPU** is the share of all 16 threads, the way Task Manager shows it. The next column is the same time as a share of a single thread.
- **Memory** is the private working set, the "Memory" column of Task Manager. In the tray the app hands its idle pages back to Windows, so that number drops a lot. **Committed memory** does not have that effect and is the fairer number for the two tray rows.
- **GPU** is the busiest engine of the process. Windows reports whole percentages, so 0% means less than 1%.
- Reinforced noise suppression, the default, is on in every call. With the noise gate on, also the default, it rests after 5 seconds without a sound loud enough to open the gate. That is the "you listening" case. In a noisy room, with a very quiet voice or with the gate off it keeps working, and the call costs the same as in the "you talking" row.
- The "you talking" row has the noise gate off instead of a person talking, so the noise suppression works the whole time. Add about 1.4% of the CPU to the other call rows for the time you talk.
- The calls also include Zenha's own microphone, open for the whole run.

## Limits

- This is one PC, in normal use during the test, and one 12 second sample for each row. Earlier runs put the call with noise suppression working at up to 2.2% of the CPU.
- The friends are bots on the same PC, sending a tone. The network is local. The CPU time of the bots and of the server is not counted.
- The shared window shows a dense test pattern, measured 25 seconds after the start. In the first seconds, while the connection estimate climbs, the frame rate is lower.

## Repeat it

Start a [local server](../README.md#building-from-source), put `ffplay` in the `PATH`, and run:

```powershell
cargo build --release -p zenha-client -p zenha-e2e
pwsh docs\benchmark\benchmark.ps1 -Server http://127.0.0.1:8787 -Invite YOUR_INVITE
```

The script opens windows for about four minutes. Add `-Talking` to measure only the "you talking" row. It uses its own settings folder, refuses to run when the PC already has an account on that server, and deletes the account it created from the PC at the end.
