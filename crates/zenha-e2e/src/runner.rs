//! Orchestrator: starts the missing servers, runs the scenarios and writes the report.

use std::env::consts::EXE_SUFFIX;
use std::fs;
use std::net::SocketAddr;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, anyhow, bail};

use crate::cli::RunArgs;
use crate::detect::{TONE_AMPLITUDE, TONE_HZ};
use crate::probe::{AudioProbe, UnavailableProbe};
use crate::proc::{ManagedProcess, free_port, http_request, port_open, wait_until};
use crate::report::{Environment, Report, now_utc};
use crate::scenario::{Recorder, ScenarioResult, Status};
use crate::scenarios::{ALL, Ctx, ScenarioDef, Setup, all_room_names};

pub const SDK_VERSIONS: &str = "livekit 0.10.1, libwebrtc 0.4.0, windows 0.101.0";
const LIVEKIT_ADDR: ([u8; 4], u16) = ([127, 0, 0, 1], 7880);
const LIVEKIT_KEY: &str = "devkey";
const LIVEKIT_SECRET: &str = "secret";
const LIVEKIT_START_TIMEOUT: Duration = Duration::from_secs(30);
const DEV_CONFIG: &str =
    "rtc:\n  flexfec:\n    upstream_enabled: true\n    downstream_enabled: true\n";
const TOKEN_SERVER_START_TIMEOUT: Duration = Duration::from_secs(20);

pub fn select(filters: &[String]) -> Vec<&'static ScenarioDef> {
    ALL.iter()
        .filter(|def| {
            if filters.is_empty() {
                !def.opt_in
            } else {
                filters.iter().any(|f| def.name.contains(f.as_str()))
            }
        })
        .collect()
}

#[cfg(windows)]
fn platform_probe() -> Box<dyn AudioProbe> {
    Box::new(crate::loopback::WasapiProbe::from_env())
}

#[cfg(not(windows))]
fn platform_probe() -> Box<dyn AudioProbe> {
    Box::new(crate::probe::UnavailableProbe)
}

struct Servers {
    _livekit: Option<ManagedProcess>,
    _token: ManagedProcess,
    token_addr: SocketAddr,
    invite: String,
}

fn livekit_version(exe: &Path) -> Option<String> {
    let output = Command::new(exe).arg("--version").output().ok()?;
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_owned)
}

fn start_livekit(
    repo_root: &Path,
    out_dir: &Path,
    work_dir: &Path,
    env: &mut Environment,
) -> anyhow::Result<Option<ManagedProcess>> {
    let exe = repo_root
        .join("tools")
        .join("livekit")
        .join(format!("livekit-server{EXE_SUFFIX}"));
    if exe.exists() {
        env.livekit_server = livekit_version(&exe);
    }
    let addr = SocketAddr::from(LIVEKIT_ADDR);
    if port_open(addr) {
        env.notes.push(
            "livekit-server já respondia na porta 7880 e foi reaproveitado (chave devkey/secret assumida)"
                .to_owned(),
        );
        return Ok(None);
    }
    if !exe.exists() {
        bail!(
            "{} not found and nothing answers on port 7880",
            exe.display()
        );
    }
    let mut command = Command::new(&exe);
    command
        .arg("--dev")
        .arg("--config-body")
        .arg(DEV_CONFIG)
        .current_dir(work_dir);
    let process = ManagedProcess::spawn(
        "livekit-server",
        &mut command,
        &out_dir.join("livekit-server.log"),
    )?;
    let mut process = process;
    let up = wait_until(LIVEKIT_START_TIMEOUT, Duration::from_millis(250), || {
        process.is_running() && port_open(addr)
    });
    if !up {
        bail!("livekit-server did not open port 7880 (see livekit-server.log)");
    }
    env.notes
        .push("livekit-server iniciado pelo harness com --dev e encerrado ao final".to_owned());
    Ok(Some(process))
}

fn start_token_server(
    out_dir: &Path,
    work_dir: &Path,
    env: &mut Environment,
) -> anyhow::Result<(ManagedProcess, SocketAddr, String)> {
    let exe = std::env::current_exe()
        .context("locating this executable")?
        .with_file_name(format!("zenha-server{EXE_SUFFIX}"));
    if !exe.exists() {
        bail!(
            "{} not found; run `cargo build -p zenha-server` first",
            exe.display()
        );
    }
    let port = free_port()?;
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let invite = uuid::Uuid::new_v4().simple().to_string();
    for file in ["chat.db", "chat.db-wal", "chat.db-shm"] {
        let _ = fs::remove_file(work_dir.join(file));
    }
    let mut command = Command::new(&exe);
    command
        .current_dir(work_dir)
        .env("ZENHA_BIND_ADDR", addr.to_string())
        .env("ZENHA_INVITE_CODE", &invite)
        .env("ZENHA_TOKEN_TTL_SECS", "3600")
        .env("ZENHA_ROOM_LIST", all_room_names().join(","))
        .env("LIVEKIT_URL", format!("ws://127.0.0.1:{}", LIVEKIT_ADDR.1))
        .env("LIVEKIT_API_KEY", LIVEKIT_KEY)
        .env("LIVEKIT_API_SECRET", LIVEKIT_SECRET)
        .env("RUST_LOG", "info");
    let mut process = ManagedProcess::spawn(
        "zenha-server",
        &mut command,
        &out_dir.join("token-server.log"),
    )?;
    let up = wait_until(
        TOKEN_SERVER_START_TIMEOUT,
        Duration::from_millis(100),
        || {
            process.is_running()
                && http_request(addr, "GET", "/health", None).is_ok_and(|r| r.status == 200)
        },
    );
    if !up {
        bail!("the token server did not become healthy (see token-server.log)");
    }
    env.notes.push(format!(
        "zenha-server iniciado em {addr} com variáveis de ambiente explícitas, em diretório fora do repositório (nenhum .env é lido)"
    ));
    Ok((process, addr, invite))
}

fn start_servers(
    repo_root: &Path,
    out_dir: &Path,
    work_dir: &Path,
    with_livekit: bool,
    env: &mut Environment,
) -> anyhow::Result<Servers> {
    let livekit = if with_livekit {
        start_livekit(repo_root, out_dir, work_dir, env)?
    } else {
        None
    };
    let (token, token_addr, invite) = start_token_server(out_dir, work_dir, env)?;
    Ok(Servers {
        _livekit: livekit,
        _token: token,
        token_addr,
        invite,
    })
}

fn describe_outcome(result: &ScenarioResult) -> String {
    match result.status {
        Status::Pass => format!("PASS ({} ms)", result.duration_ms),
        Status::Fail => format!(
            "FAIL ({} ms): {}",
            result.duration_ms,
            result.failure.as_deref().unwrap_or("unknown")
        ),
        Status::Skipped => "SKIPPED".to_owned(),
    }
}

fn run_one(
    def: &ScenarioDef,
    setup: &Setup,
    probe: &dyn AudioProbe,
    env: &mut Environment,
) -> ScenarioResult {
    if def.needs_media && !cfg!(windows) {
        Recorder::new(def.name, def.title)
            .skipped("needs the LiveKit server and the Windows audio probe")
    } else {
        let mut ctx = Ctx::new(def, setup, probe, env);
        let outcome = catch_unwind(AssertUnwindSafe(|| (def.run)(&mut ctx)))
            .unwrap_or_else(|_| Err(anyhow!("the scenario panicked")));
        ctx.finish(outcome)
    }
}

fn report_progress(done: &AtomicUsize, total: usize, result: &ScenarioResult) {
    let finished = done.fetch_add(1, Ordering::Relaxed) + 1;
    println!(
        "[{finished}/{total}] {} ... {}",
        result.name,
        describe_outcome(result)
    );
}

fn run_grouped<T: Sync, R: Send>(
    items: &[&T],
    is_parallel: impl Fn(&T) -> bool,
    run_parallel: impl Fn(&T) -> R + Sync,
    mut run_sequential: impl FnMut(&T) -> R,
    on_worker_panic: impl Fn(&T) -> R,
) -> Vec<R> {
    let mut parallel = Vec::new();
    let mut sequential = Vec::new();
    for (index, &item) in items.iter().enumerate() {
        if is_parallel(item) {
            parallel.push((index, item));
        } else {
            sequential.push((index, item));
        }
    }
    let mut combined: Vec<(usize, R)> = if parallel.is_empty() || sequential.is_empty() {
        let mut out = Vec::with_capacity(items.len());
        for (index, item) in parallel {
            out.push((index, run_parallel(item)));
        }
        for (index, item) in sequential {
            out.push((index, run_sequential(item)));
        }
        out
    } else {
        let parallel_ref = &parallel;
        std::thread::scope(|scope| {
            let worker = scope.spawn(|| {
                let mut out = Vec::with_capacity(parallel_ref.len());
                for &(index, item) in parallel_ref {
                    out.push((index, run_parallel(item)));
                }
                out
            });
            let mut out = Vec::with_capacity(items.len());
            for (index, item) in sequential {
                out.push((index, run_sequential(item)));
            }
            match worker.join() {
                Ok(done) => out.extend(done),
                Err(_) => {
                    for &(index, item) in parallel_ref {
                        out.push((index, on_worker_panic(item)));
                    }
                }
            }
            out
        })
    };
    combined.sort_by_key(|(index, _)| *index);
    combined.into_iter().map(|(_, result)| result).collect()
}

fn run_scenarios(
    selected: &[&ScenarioDef],
    setup: &Setup,
    probe: &dyn AudioProbe,
    env: &mut Environment,
) -> Vec<ScenarioResult> {
    let total = selected.len();
    let done = AtomicUsize::new(0);
    let no_probe = UnavailableProbe;
    run_grouped(
        selected,
        |def| def.parallel,
        |def| {
            let mut local_env = Environment::default();
            let result = run_one(def, setup, &no_probe, &mut local_env);
            report_progress(&done, total, &result);
            result
        },
        |def| {
            let result = run_one(def, setup, probe, env);
            report_progress(&done, total, &result);
            result
        },
        |def| {
            let result = Recorder::new(def.name, def.title).finish(
                Err(anyhow!("the parallel runner thread panicked")),
                Vec::new(),
            );
            report_progress(&done, total, &result);
            result
        },
    )
}

pub fn run(args: &RunArgs) -> anyhow::Result<i32> {
    if args.list {
        for def in ALL {
            let tag = if def.opt_in { " [opt-in]" } else { "" };
            println!("{:<26} {}{tag}", def.name, def.title);
        }
        return Ok(0);
    }
    let selected = select(&args.filters);
    if selected.is_empty() {
        bail!("no scenario matches the filter {:?}", args.filters);
    }
    let repo_root = match &args.repo_root {
        Some(path) => path.clone(),
        None => std::env::current_dir().context("reading the current directory")?,
    };
    let out_dir = repo_root.join("dev-logs").join("e2e");
    fs::create_dir_all(&out_dir).with_context(|| format!("creating {}", out_dir.display()))?;
    let work_dir: PathBuf = std::env::temp_dir().join("zenha-e2e-work");
    fs::create_dir_all(&work_dir).context("creating the work directory")?;

    let started = Instant::now();
    let mut env = Environment {
        started_at_utc: now_utc(),
        harness_version: env!("CARGO_PKG_VERSION").to_owned(),
        sdk_versions: SDK_VERSIONS.to_owned(),
        os: format!("{} {}", std::env::consts::OS, std::env::consts::ARCH),
        ..Environment::default()
    };
    env.notes.push(format!(
        "tom de teste de {TONE_HZ} Hz com amplitude {TONE_AMPLITUDE}, tocado de verdade no dispositivo de saída"
    ));

    let probe = platform_probe();
    match probe.render_devices() {
        Ok(devices) => {
            env.default_render_device = devices.iter().find(|d| d.is_default).cloned();
            env.render_devices = devices;
        }
        Err(err) => env
            .notes
            .push(format!("sonda de áudio indisponível: {err:#}")),
    }

    let pinned_note = match (probe.pinned(), &env.default_render_device) {
        (true, Some(device)) => format!(
            "saída de teste fixada em `{}` (ZENHA_E2E_OUTPUT): os ouvintes escolhem esse aparelho e o caminho do padrão do sistema não é exercitado",
            device.name
        ),
        _ => {
            "sem ZENHA_E2E_OUTPUT: o tom toca no dispositivo de saída padrão do Windows".to_owned()
        }
    };
    println!("{pinned_note}");
    env.notes.push(pinned_note);

    println!("starting servers ...");
    let servers = start_servers(&repo_root, &out_dir, &work_dir, cfg!(windows), &mut env)?;
    let setup = Setup {
        exe: std::env::current_exe().context("locating this executable")?,
        work_dir,
        out_dir: out_dir.clone(),
        token_addr: servers.token_addr,
        invite: servers.invite.clone(),
    };
    let scenarios = run_scenarios(&selected, &setup, probe.as_ref(), &mut env);

    let report = Report {
        environment: env,
        scenarios,
        total_duration_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
    };
    fs::write(out_dir.join("report.md"), report.to_markdown()).context("writing report.md")?;
    fs::write(out_dir.join("report.json"), report.to_json()).context("writing report.json")?;
    println!(
        "{} passed, {} failed, {} skipped. Report: {}",
        report.count(Status::Pass),
        report.count(Status::Fail),
        report.count(Status::Skipped),
        out_dir.join("report.md").display()
    );
    drop(servers);
    Ok(if report.success(!cfg!(windows)) { 0 } else { 1 })
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use super::*;

    #[test]
    fn no_filter_skips_opt_in_and_filters_match_by_substring() {
        let default = select(&[]);
        assert_eq!(default.len(), ALL.iter().filter(|d| !d.opt_in).count());
        assert!(!default.iter().any(|d| d.name == "av1-decode"));

        let opt_in: Vec<_> = select(&["av1-decode".to_owned()])
            .iter()
            .map(|d| d.name)
            .collect();
        assert_eq!(opt_in, ["av1-decode"]);
        let by_prefix: Vec<_> = select(&["av1".to_owned()]).iter().map(|d| d.name).collect();
        assert_eq!(by_prefix, ["av1-decode"]);

        let playout: Vec<_> = select(&["playout".to_owned()])
            .iter()
            .map(|d| d.name)
            .collect();
        assert_eq!(
            playout,
            [
                "playout-listener-first",
                "playout-tone-first",
                "playout-explicit-device"
            ]
        );
        assert_eq!(select(&["chat".to_owned(), "mute".to_owned()]).len(), 2);
        assert!(select(&["nope".to_owned()]).is_empty());
    }

    #[test]
    fn parallel_group_runs_concurrently_with_sequential_and_keeps_order() {
        struct Item {
            name: &'static str,
            parallel: bool,
        }
        let items = [
            Item {
                name: "p0",
                parallel: true,
            },
            Item {
                name: "s1",
                parallel: false,
            },
            Item {
                name: "p2",
                parallel: true,
            },
            Item {
                name: "s3",
                parallel: false,
            },
        ];
        let refs: Vec<&Item> = items.iter().collect();
        let (p_tx, p_rx) = mpsc::channel();
        let (s_tx, s_rx) = mpsc::channel();
        let p_rx = std::sync::Mutex::new(p_rx);
        let s_rx = std::sync::Mutex::new(s_rx);

        let results = run_grouped(
            &refs,
            |item| item.parallel,
            |item| {
                if item.name == "p0" {
                    let _ = p_tx.send(());
                    assert!(
                        s_rx.lock()
                            .unwrap()
                            .recv_timeout(Duration::from_secs(2))
                            .is_ok(),
                        "sequential group did not run concurrently with parallel group"
                    );
                }
                item.name
            },
            |item| {
                if item.name == "s1" {
                    let _ = s_tx.send(());
                    assert!(
                        p_rx.lock()
                            .unwrap()
                            .recv_timeout(Duration::from_secs(2))
                            .is_ok(),
                        "parallel group did not run concurrently with sequential group"
                    );
                }
                item.name
            },
            |item| item.name,
        );
        assert_eq!(results, ["p0", "s1", "p2", "s3"]);
    }
}
