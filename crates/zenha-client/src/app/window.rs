//! Window visibility: hide to tray, minimize and bring to front.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use eframe::egui;

use crate::platform::settings::{MIN_WINDOW_HEIGHT, MIN_WINDOW_WIDTH, WindowGeometry, save};
use crate::state::{LocalShare, Screen};
use crate::ui_model::UiCommand;
use crate::views::share::ThumbnailCache;

use super::App;

const WINDOW_SAVE_DEBOUNCE: Duration = Duration::from_millis(500);

const TRAY_TRIM_DELAY: Duration = Duration::from_secs(2);

/// Runs one action after a delay unless it was re-armed or cancelled meanwhile.
#[derive(Default)]
pub(super) struct DeferredAction {
    epoch: Arc<AtomicU64>,
}

impl DeferredAction {
    pub(super) fn arm(&self, delay: Duration, action: impl FnOnce() + Send + 'static) {
        let armed = self.epoch.fetch_add(1, Ordering::SeqCst) + 1;
        let epoch = Arc::clone(&self.epoch);
        let spawned = std::thread::Builder::new()
            .name("tray-trim".to_owned())
            .spawn(move || {
                std::thread::sleep(delay);
                if epoch.load(Ordering::SeqCst) == armed {
                    action();
                }
            });
        if let Err(err) = spawned {
            tracing::debug!(%err, "could not start the deferred trim thread");
        }
    }

    pub(super) fn cancel(&self) {
        self.epoch.fetch_add(1, Ordering::SeqCst);
    }
}

#[cfg(windows)]
fn trim_working_set() {
    match zenha_core::win_platform::memory::trim_working_set() {
        Ok(()) => tracing::debug!("trimmed the working set after hiding to the tray"),
        Err(err) => tracing::warn!(%err, "could not trim the working set"),
    }
}

#[cfg(not(windows))]
fn trim_working_set() {}

impl App {
    pub(super) fn is_hidden(&self, ctx: &egui::Context) -> bool {
        let (minimized, visible) = ctx.input(|i| (i.viewport().minimized, i.viewport().visible()));
        window_is_hidden(self.hidden_to_tray, minimized, visible)
    }

    pub(super) fn is_unfocused(&self, ctx: &egui::Context) -> bool {
        let (minimized, visible, focused) = ctx.input(|i| {
            (
                i.viewport().minimized,
                i.viewport().visible(),
                i.viewport().focused,
            )
        });
        window_is_unfocused(self.hidden_to_tray, minimized, visible, focused)
    }

    pub(super) fn sync_ui_visible(&mut self, ctx: &egui::Context) {
        let visible = !self.is_hidden(ctx);
        if visible != self.ui_visible {
            self.ui_visible = visible;
            self.session.send(UiCommand::SetUiVisible(visible));
            if visible {
                self.cancel_memory_trim();
            } else {
                self.on_hidden(ctx);
            }
        }
    }

    pub(super) fn sync_share_preview_visible(&mut self, ctx: &egui::Context) {
        let visible = !self.is_hidden(ctx)
            && self.state.is_sharing_local()
            && !self.state.is_share_preview_collapsed();
        if visible != self.share_preview_visible {
            self.share_preview_visible = visible;
            self.session
                .send(UiCommand::SetSharePreviewVisible(visible));
        }
    }

    pub(super) fn sync_mic_meter(&mut self, ctx: &egui::Context) {
        let visible = !self.is_hidden(ctx);
        if let Some(command) = self.state.sync_mic_meter(visible) {
            self.session.send(command);
        }
    }

    pub(super) fn schedule_memory_trim(&self) {
        if !cfg!(test) {
            self.tray_trim.arm(TRAY_TRIM_DELAY, trim_working_set);
        }
    }

    pub(super) fn cancel_memory_trim(&self) {
        self.tray_trim.cancel();
    }

    pub(super) fn on_hidden(&mut self, ctx: &egui::Context) {
        self.release_hidden_textures();
        ctx.request_repaint();
        self.schedule_memory_trim();
    }

    pub(super) fn release_hidden_textures(&mut self) {
        self.renderer.reset();
        self.preview_renderer.reset();
        self.images.clear();
        self.viewer_image.retain_id(None);
        self.picker_thumbnails = ThumbnailCache::default();
    }

    pub(super) fn sync_window_geometry(&mut self, ctx: &egui::Context) {
        if self.startup_geometry_settle_frames > 0 {
            self.startup_geometry_settle_frames -= 1;
            return;
        }
        let (minimized, visible, fullscreen, maximized, inner_rect, outer_rect) = ctx.input(|i| {
            let vp = i.viewport();
            (
                vp.minimized,
                vp.visible(),
                vp.fullscreen,
                vp.maximized,
                vp.inner_rect,
                vp.outer_rect,
            )
        });
        if window_is_hidden(self.hidden_to_tray, minimized, visible) || fullscreen == Some(true) {
            return;
        }
        let is_maximized = maximized == Some(true);
        let next = if is_maximized {
            let mut base = self.state.window_geometry().unwrap_or_else(|| {
                let scale = ctx.pixels_per_point();
                let (x, y) = outer_rect
                    .map(|r| {
                        (
                            (r.min.x * scale).round() as i32,
                            (r.min.y * scale).round() as i32,
                        )
                    })
                    .unwrap_or((0, 0));
                WindowGeometry {
                    x,
                    y,
                    ..Default::default()
                }
            });
            base.maximized = true;
            base
        } else {
            let (Some(inner), Some(outer)) = (inner_rect, outer_rect) else {
                return;
            };
            let width = inner.width().round().max(0.0) as u32;
            let height = inner.height().round().max(0.0) as u32;
            if width < MIN_WINDOW_WIDTH / 2 || height < MIN_WINDOW_HEIGHT / 2 {
                return;
            }
            let scale = ctx.pixels_per_point();
            WindowGeometry {
                x: (outer.min.x * scale).round() as i32,
                y: (outer.min.y * scale).round() as i32,
                width,
                height,
                maximized: false,
            }
        };
        if self.state.window_geometry() != Some(next) {
            self.state.set_window_geometry(Some(next));
            if !self.is_demo && self.settings_path.is_some() {
                self.window_save_due = Some(Instant::now() + WINDOW_SAVE_DEBOUNCE);
            }
        }
    }

    pub(super) fn flush_pending_settings_sync(&mut self) {
        let dirty_window = self.window_save_due.take().is_some();
        let dirty_state = self.state.take_pending_save().is_some();
        if self.is_demo || (!dirty_window && !dirty_state) {
            return;
        }
        if let Some(path) = &self.settings_path
            && let Err(err) = save(path, &self.state.settings_snapshot())
        {
            tracing::warn!(%err, "could not save settings on exit");
        }
    }

    pub(super) fn sync_renderers(&mut self) {
        match &self.state.screen {
            Screen::InRoom(room) => {
                if room.share.watching.is_none() {
                    self.renderer.reset();
                }
                if room.share.local != LocalShare::Active || room.share.preview_collapsed {
                    self.preview_renderer.reset();
                }
            }
            _ => {
                self.renderer.reset();
                self.preview_renderer.reset();
            }
        }
    }

    pub(super) fn prune_avatars(&mut self, ctx: &egui::Context) {
        if matches!(self.state.screen, Screen::Onboarding) {
            let local_id = self.state.client_id();
            self.avatars.clear_unused(ctx, |id| id == local_id);
        }
    }

    #[cfg(windows)]
    pub(super) fn bring_to_front(&mut self, ctx: &egui::Context) {
        self.hidden_to_tray = false;
        self.tray_trim.cancel();
        ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        ctx.request_repaint();
    }

    pub(super) fn has_tray(&self) -> bool {
        #[cfg(windows)]
        {
            self.tray.is_some()
        }
        #[cfg(not(windows))]
        {
            false
        }
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.flush_pending_settings_sync();
    }
}

pub(super) fn window_is_hidden(
    hidden_to_tray: bool,
    minimized: Option<bool>,
    visible: Option<bool>,
) -> bool {
    hidden_to_tray || minimized == Some(true) || visible == Some(false)
}

pub(super) fn window_is_unfocused(
    hidden_to_tray: bool,
    minimized: Option<bool>,
    visible: Option<bool>,
    focused: Option<bool>,
) -> bool {
    window_is_hidden(hidden_to_tray, minimized, visible) || focused != Some(true)
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;

    fn counted(action: &DeferredAction, delay: Duration) -> Arc<AtomicUsize> {
        let runs = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&runs);
        action.arm(delay, move || {
            counter.fetch_add(1, Ordering::SeqCst);
        });
        runs
    }

    #[test]
    fn deferred_action_runs_once_after_the_delay() {
        let action = DeferredAction::default();
        let runs = counted(&action, Duration::from_millis(20));
        assert_eq!(runs.load(Ordering::SeqCst), 0);
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(runs.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn deferred_action_is_skipped_when_cancelled_before_the_delay() {
        let action = DeferredAction::default();
        let runs = counted(&action, Duration::from_millis(100));
        action.cancel();
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(runs.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn rearming_supersedes_the_previous_action() {
        let action = DeferredAction::default();
        let first = counted(&action, Duration::from_millis(100));
        let second = counted(&action, Duration::from_millis(100));
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(first.load(Ordering::SeqCst), 0);
        assert_eq!(second.load(Ordering::SeqCst), 1);
    }
}
