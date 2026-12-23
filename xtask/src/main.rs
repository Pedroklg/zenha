//! Repository automation: local verification and asset generation.

mod icon;
mod review_checks;

use std::env;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

const STEPS: &[(&str, &[&str])] = &[
    ("fmt", &["fmt", "--all", "--check"]),
    (
        "clippy",
        &[
            "clippy",
            "--workspace",
            "--all-targets",
            "--",
            "-D",
            "warnings",
        ],
    ),
    ("test", &["test", "--workspace"]),
];

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("ci") => ci(),
        Some("icon") => run_icon(),
        Some("review-checks") => review_checks::run(args.get(1).map_or("HEAD", String::as_str)),
        other => {
            eprintln!("unknown task: {other:?}\nusage: cargo xtask <ci|icon|review-checks>");
            ExitCode::FAILURE
        }
    }
}

fn ci() -> ExitCode {
    let tested_tree = clean_tree();
    eprintln!("==> boundaries");
    if !review_checks::boundaries() {
        return ExitCode::FAILURE;
    }
    let cargo = env::var("CARGO").unwrap_or_else(|_| "cargo".to_owned());
    for (name, args) in STEPS {
        eprintln!("==> {name}");
        match Command::new(&cargo).args(*args).status() {
            Ok(status) if status.success() => {}
            Ok(status) => {
                eprintln!("{name} failed: {status}");
                return ExitCode::FAILURE;
            }
            Err(err) => {
                eprintln!("could not run cargo {name}: {err}");
                return ExitCode::FAILURE;
            }
        }
    }
    if !web() {
        return ExitCode::FAILURE;
    }
    let result = deny(&cargo);
    if result == ExitCode::SUCCESS
        && let Some(tree) = tested_tree
        && clean_tree().as_ref() == Some(&tree)
    {
        write_ci_stamp(&tree);
    }
    result
}

/// Tree hash of HEAD when the working copy has no tracked changes.
fn clean_tree() -> Option<String> {
    let status = git(&["status", "--porcelain", "--untracked-files=no"])?;
    if !status.is_empty() {
        return None;
    }
    git(&["rev-parse", "HEAD^{tree}"])
}

fn git(args: &[&str]) -> Option<String> {
    let output = Command::new("git").args(args).output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// Lets `scripts/release.ps1` skip `cargo ci` for a tree that already passed it.
fn write_ci_stamp(tree: &str) {
    let target = env::var_os("CARGO_TARGET_DIR").map_or_else(
        || {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join("target")
        },
        PathBuf::from,
    );
    if let Err(err) = std::fs::write(target.join("ci-pass"), tree) {
        eprintln!("could not write the ci stamp: {err}");
    }
}

/// Types and tests of the web app.
fn web() -> bool {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../web");
    for args in [&["install", "--frozen-lockfile"][..], &["run", "check"]] {
        let name = args.join(" ");
        eprintln!("==> web: bun {name}");
        match Command::new("bun").args(args).current_dir(&dir).status() {
            Ok(status) if status.success() => {}
            Ok(status) => {
                eprintln!("bun {name} failed: {status}");
                return false;
            }
            Err(err) => {
                eprintln!("could not run bun: {err} (install it from https://bun.sh)");
                return false;
            }
        }
    }
    true
}

/// The whole workspace for Windows, then the server alone for Linux, where it runs.
const DENY_RUNS: &[(&str, &[&str])] = &[
    ("deny", &["deny", "check"]),
    (
        "deny (server on Linux)",
        &[
            "deny",
            "--log-level",
            "error",
            "--manifest-path",
            "crates/zenha-server/Cargo.toml",
            "--target",
            "x86_64-unknown-linux-gnu",
            "check",
        ],
    ),
];

fn deny(cargo: &str) -> ExitCode {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    for (name, args) in DENY_RUNS {
        eprintln!("==> {name}");
        match Command::new(cargo).args(*args).current_dir(&root).status() {
            Ok(status) if status.success() => {}
            Ok(status) => {
                eprintln!(
                    "{name} failed: {status} (if cargo-deny is missing: cargo install cargo-deny)"
                );
                return ExitCode::FAILURE;
            }
            Err(err) => {
                eprintln!("could not run cargo deny: {err}");
                return ExitCode::FAILURE;
            }
        }
    }
    ExitCode::SUCCESS
}

fn run_icon() -> ExitCode {
    let path = match icon::default_output_path() {
        Ok(path) => path,
        Err(err) => {
            eprintln!("could not resolve icon output path: {err}");
            return ExitCode::FAILURE;
        }
    };
    if let Err(err) = icon::generate(&path) {
        eprintln!("icon generation failed: {err}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
