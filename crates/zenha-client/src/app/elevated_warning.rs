//! Pure logic and Windows bridge for warning when the focused window is elevated.

use std::collections::HashSet;

#[cfg(windows)]
use eframe::egui;
#[cfg(windows)]
use zenha_core::win_platform::foreground::{ForegroundWatcher, current_process_is_elevated};

use crate::platform::tray::NotificationAction;

pub const ELEVATED_WARNING_TEXT: &str = "Esse programa roda como administrador e o Windows bloqueia os atalhos do Zenha nele. Abra o Steam normalmente, fora do anti-cheat, ou o Zenha como administrador.";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ElevatedWarning {
    pub pid: u32,
    pub exe_name: String,
    pub title: String,
    pub text: &'static str,
}

#[derive(Debug, Default)]
pub struct ElevatedWarningState {
    self_elevated: bool,
    warned_pids: HashSet<u32>,
}

impl ElevatedWarningState {
    pub fn new(self_elevated: bool) -> Self {
        Self {
            self_elevated,
            warned_pids: HashSet::new(),
        }
    }

    pub fn from_current_process() -> Self {
        #[cfg(windows)]
        let self_elevated = !cfg!(test) && current_process_is_elevated();
        #[cfg(not(windows))]
        let self_elevated = false;
        Self::new(self_elevated)
    }

    /// Returns a tray warning at most once per elevated PID when Zenha is unelevated, connected to a room, and has a hotkey.
    pub fn on_elevated_foreground(
        &mut self,
        pid: u32,
        exe_name: &str,
        in_room: bool,
        has_hotkey: bool,
    ) -> Option<ElevatedWarning> {
        if self.self_elevated || !in_room || !has_hotkey || pid == 0 || exe_name.is_empty() {
            return None;
        }
        if !self.warned_pids.insert(pid) {
            return None;
        }
        Some(ElevatedWarning {
            pid,
            exe_name: exe_name.to_owned(),
            title: format!("Atalhos bloqueados no {exe_name}"),
            text: ELEVATED_WARNING_TEXT,
        })
    }
}

/// Shows the elevation warning and clears any stale pending GC notification action.
pub fn dispatch_elevated_warning(
    warning: &ElevatedWarning,
    pending_gc_notification: &mut Option<NotificationAction>,
    notify: impl FnOnce(&str, &str),
) {
    notify(&warning.title, warning.text);
    *pending_gc_notification = None;
}

#[cfg(windows)]
pub(super) fn start_foreground_watcher(ctx: &egui::Context) -> Option<ForegroundWatcher> {
    let wake = ctx.clone();
    match ForegroundWatcher::new(move || wake.request_repaint()) {
        Ok(watcher) => Some(watcher),
        Err(err) => {
            tracing::warn!(error = %err, "failed to start foreground elevation watcher");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use eframe::egui;

    use crate::app::frame::click_pending_notification;
    use crate::platform::settings::Settings;
    use crate::platform::tray::NotificationAction;
    use crate::state::AppState;

    use super::{ELEVATED_WARNING_TEXT, ElevatedWarningState, dispatch_elevated_warning};

    #[test]
    fn hotkey_state_has_any_checks_mute_deafen_and_ptt() {
        let base = Settings::default();
        assert!(!AppState::new(&base, None).hotkeys.has_any());

        let empty_values = Settings {
            mute_hotkey: Some(String::new()),
            deafen_hotkey: Some(String::new()),
            ptt_hotkey: Some(String::new()),
            ..Settings::default()
        };
        assert!(!AppState::new(&empty_values, None).hotkeys.has_any());

        let with_mute = Settings {
            mute_hotkey: Some("F9".into()),
            ..Settings::default()
        };
        assert!(AppState::new(&with_mute, None).hotkeys.has_any());

        let with_deafen = Settings {
            deafen_hotkey: Some("F10".into()),
            ..Settings::default()
        };
        assert!(AppState::new(&with_deafen, None).hotkeys.has_any());

        let with_ptt = Settings {
            ptt_hotkey: Some("Mouse4".into()),
            ..Settings::default()
        };
        assert!(AppState::new(&with_ptt, None).hotkeys.has_any());
    }

    #[test]
    fn elevated_warning_requires_unelevated_zenha_in_room_and_hotkey() {
        let mut elevated_self = ElevatedWarningState::new(true);
        assert_eq!(
            elevated_self.on_elevated_foreground(100, "cs2", true, true),
            None
        );

        let mut tracker = ElevatedWarningState::new(false);
        assert_eq!(
            tracker.on_elevated_foreground(100, "cs2", false, true),
            None
        );
        assert_eq!(
            tracker.on_elevated_foreground(100, "cs2", true, false),
            None
        );

        // Suppressed attempts must not consume the PID before all conditions are met.
        let warning = tracker
            .on_elevated_foreground(100, "cs2", true, true)
            .expect("warns once all conditions hold");
        assert_eq!(warning.title, "Atalhos bloqueados no cs2");
        assert_eq!(warning.text, ELEVATED_WARNING_TEXT);
        assert!(warning.title.encode_utf16().count() <= 63);
        assert!(warning.text.encode_utf16().count() <= 255);
    }

    #[test]
    fn elevated_warning_deduplicates_per_pid_and_notifies_again_for_new_pid() {
        let mut tracker = ElevatedWarningState::new(false);

        let first = tracker
            .on_elevated_foreground(1234, "cs2", true, true)
            .expect("first PID warns");
        assert_eq!(first.pid, 1234);

        assert_eq!(
            tracker.on_elevated_foreground(1234, "cs2", true, true),
            None
        );

        let second = tracker
            .on_elevated_foreground(5678, "cs2", true, true)
            .expect("new PID warns again");
        assert_eq!(second.pid, 5678);
        assert_eq!(second.title, "Atalhos bloqueados no cs2");
    }

    #[test]
    fn dispatch_elevated_warning_clears_stale_pending_gc_action() {
        let mut tracker = ElevatedWarningState::new(false);
        let warning = tracker
            .on_elevated_foreground(42, "cs2", true, true)
            .expect("warning generated");

        let mut pending = Some(NotificationAction::OpenSteam {
            url: "steam://connect/1.2.3.4:27015/abc".into(),
            command: "connect 1.2.3.4:27015;password abc".into(),
        });
        let shown: RefCell<Option<(String, String)>> = RefCell::new(None);
        dispatch_elevated_warning(&warning, &mut pending, |title, text| {
            *shown.borrow_mut() = Some((title.to_owned(), text.to_owned()));
        });

        assert_eq!(pending, None);
        assert_eq!(
            shown.into_inner(),
            Some((
                "Atalhos bloqueados no cs2".to_owned(),
                ELEVATED_WARNING_TEXT.to_owned(),
            ))
        );

        let ctx = egui::Context::default();
        let mut click_out = ctx.run_ui(egui::RawInput::default(), |ui| {
            click_pending_notification(ui.ctx(), &mut pending);
        });
        click_out.textures_delta.clear();
        assert!(click_out.platform_output.commands.is_empty());

        let mut pending_lobby = Some(NotificationAction::OpenLobby {
            url: "https://gamersclub.com.br/j/1/xyz".into(),
        });
        dispatch_elevated_warning(&warning, &mut pending_lobby, |_, _| {});
        assert_eq!(pending_lobby, None);
    }
}
