//! Automatic update via GitHub Releases: version check, verified download and installer execution.

mod download;
mod install;
mod release;
#[cfg(test)]
mod tests;
mod version;

pub use download::{DownloadHandle, UpdateDownloadEvent, spawn_download};
pub use install::{
    cleanup_update_dir, installer_paths, is_installed_exe, launch_installer, update_temp_dir,
};
pub use release::{demo_available_update, spawn_check};
pub use version::should_show_update;

pub const DEFAULT_RELEASES_REPO: &str = "Pedroklg/zenha";
pub const MAX_INSTALLER_BYTES: u64 = 200 * 1024 * 1024;
pub const INSTALLER_ARGS: &[&str] = &[
    "/VERYSILENT",
    "/SUPPRESSMSGBOXES",
    "/NORESTART",
    "/CLOSEAPPLICATIONS",
];

const USER_AGENT: &str = "Zenha";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallerAsset {
    pub url: String,
    pub size: u64,
    pub sha256: [u8; 32],
}

/// The latest release could not be read: no network, GitHub's hourly limit or an invalid answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CheckFailed;

/// `Ok(None)` means the running version is the latest one.
pub type CheckResult = Result<Option<AvailableUpdate>, CheckFailed>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AvailableUpdate {
    pub version: String,
    pub url: String,
    pub installer: Option<InstallerAsset>,
}
