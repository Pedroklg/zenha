//! Frame loop: `eframe::App` with the per-frame logic and the interface drawing.

use std::time::{Duration, Instant};

use eframe::egui;

use crate::format::server_host;
#[cfg(windows)]
use crate::platform::hotkeys::HotkeyAction;
#[cfg(windows)]
use crate::platform::settings::VoiceMode;
#[cfg(any(windows, test))]
use crate::platform::tray::{NotificationAction, TrayNotification, gc_notification};
#[cfg(windows)]
use crate::platform::tray::{Tray, TrayAction};
use crate::state::{
    AppState, Screen, UpdatePhase, UserAction, display_name_error, room_display_title,
};
use crate::views;
#[cfg(any(windows, test))]
use crate::views::webhook_summary::Summary;

use super::App;
#[cfg(windows)]
use super::elevated_warning;

const VIDEO_REPAINT_INTERVAL: Duration = Duration::from_millis(33);

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.state.set_window_focused(!self.is_unfocused(ctx));
        self.pump_session(ctx);
        self.sync_renderers();
        self.prune_avatars(ctx);
        self.pump_update(ctx);
        self.pump_update_download(ctx);
        self.pump_demo_update(ctx);
        self.pump_personal_hook();
        self.pump_file_dialogs(ctx);
        #[cfg(windows)]
        self.pump_forwarded_links(ctx);
        let now = Instant::now();
        #[cfg(windows)]
        if let Some(keys) = &mut self.global_keys {
            let ptt = self.state.audio.voice_mode == VoiceMode::PushToTalk;
            if let Some(failed) = keys.sync(&self.state.hotkeys.registrations(ptt)) {
                self.state.set_hotkey_failures(failed);
            }
            for (action, pressed) in keys.events() {
                match action {
                    HotkeyAction::ToggleMute | HotkeyAction::ToggleDeafen => {
                        if pressed {
                            self.dispatch(ctx, vec![UserAction::HotkeyPressed(action)]);
                        }
                    }
                    HotkeyAction::PushToTalk => {
                        for command in self.state.push_to_talk(pressed, now) {
                            self.session.send(command);
                        }
                    }
                }
            }
        }
        let (commands, wait) = self.state.poll_push_to_talk(now);
        for command in commands {
            self.session.send(command);
        }
        if let Some(wait) = wait {
            ctx.request_repaint_after(wait);
        }
        #[cfg(windows)]
        if let Some(actions) = self.tray.as_mut().map(Tray::actions) {
            for action in actions {
                match action {
                    TrayAction::Open => self.bring_to_front(ctx),
                    TrayAction::ToggleMute => {
                        self.dispatch(ctx, vec![UserAction::ToggleMute]);
                    }
                    TrayAction::ToggleDeafen => {
                        self.dispatch(ctx, vec![UserAction::ToggleDeafen]);
                    }
                    TrayAction::NotificationClicked => {
                        click_pending_notification(ctx, &mut self.pending_gc_notification);
                    }
                    TrayAction::Quit => {
                        self.quitting = true;
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
            }
            if let Some(tray) = &mut self.tray {
                tray.sync_state(self.state.tray_state());
            }
        }
        #[cfg(windows)]
        self.pump_gc_notifications(ctx);
        #[cfg(not(windows))]
        let _ = self.state.take_pending_gc_notifications();
        #[cfg(windows)]
        self.pump_elevated_warnings();
        self.sync_ui_visible(ctx);
        self.sync_share_preview_visible(ctx);
        self.sync_mic_meter(ctx);
        for url in take_steam_urls(ctx) {
            crate::dialogs::open_with_shell(&url);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let hidden = self.is_hidden(ui.ctx());
        self.renderer.set_paused(hidden);
        self.preview_renderer
            .set_paused(hidden || self.state.is_share_preview_collapsed());
        self.sync_renderers();
        self.pump_saves();
        self.pump_image_opens();
        self.pump_pasted_images(ui.ctx());
        if let Some(label) = self.banner {
            views::screens::demo_banner(ui, label);
        }

        let blocked_before =
            self.blocking_overlay(ui.ctx()) || self.state.hotkeys.capturing.is_some();
        let prev_text_edit_focused = ui.ctx().data(|d| {
            d.get_temp::<bool>(prev_text_edit_focus_id())
                .unwrap_or(false)
        });

        let show_password = self.state.show_password_field();
        let ptt_hint = self.state.push_to_talk_hint();
        let update_banner = self.state.visible_update_banner();
        let update_check = self.state.update_check().clone();
        let had_update_dialog = self.state.is_update_confirming();
        let can_save_name = self.state.can_save_name();
        let has_device_secret = self.state.has_device_secret();
        let name_error = display_name_error(&self.state.name_draft);
        let AppState {
            client_id,
            screen,
            form,
            name_draft,
            onboarding,
            lobby_voice,
            lobby_error,
            lobby_notice,
            rooms,
            expanded_rooms,
            audio,
            settings_tab,
            settings_confirm,
            hotkeys,
            close_to_tray,
            room_sounds,
            muted_on_join,
            invite_copied,
            invite_rooms,
            picker,
            personal_hook,
            account,
            admin,
            avatar_version,
            avatar_notice,
            room_password,
            ..
        } = &mut self.state;
        let can_admin = !matches!(screen, Screen::Onboarding);
        let (in_room, mic_muted) = match &*screen {
            Screen::InRoom(room) => (true, room.muted),
            _ => (false, lobby_voice.muted),
        };
        let renderer = &mut self.renderer;
        let preview_renderer = &mut self.preview_renderer;
        let images = &mut self.images;
        let mut actions = match screen {
            Screen::Onboarding => views::onboarding::show(ui, form, onboarding, show_password),
            Screen::Lobby => views::room::show_lobby(
                ui,
                &form.display_name,
                (client_id, avatar_version.as_deref()),
                *lobby_voice,
                rooms,
                expanded_rooms,
                server_host(&form.server_url),
                lobby_error.as_deref(),
                lobby_notice.as_deref(),
                update_banner.as_ref(),
                admin,
                account,
            ),
            Screen::Connecting { room } => {
                views::screens::connecting(ui, room_display_title(rooms, room))
            }
            Screen::InRoom(room) => views::room::show(
                ui,
                room,
                rooms,
                expanded_rooms,
                server_host(&form.server_url),
                renderer,
                preview_renderer,
                images,
                audio.stream_volume,
                &audio.participant_volumes,
                ptt_hint.as_deref(),
                update_banner.as_ref(),
                admin,
                account,
            ),
        };
        actions.extend(views::settings::show(
            ui.ctx(),
            views::settings::SettingsView {
                tab: *settings_tab,
                settings_confirm: *settings_confirm,
                server_url: &form.server_url,
                name_draft,
                name_error,
                can_save_name,
                in_room,
                mic_muted,
                audio,
                hotkeys,
                close_to_tray: *close_to_tray,
                room_sounds: *room_sounds,
                update_check: &update_check,
                can_start_update: update_banner
                    .as_ref()
                    .is_some_and(|b| b.can_install && b.phase == UpdatePhase::Available),
                muted_on_join: *muted_on_join,
                invite_copied: *invite_copied,
                invite_rooms,
                can_admin,
                has_device_secret,
                personal_hook,
                account,
                admin,
                rooms,
                avatar_identity: client_id,
                avatar_version: avatar_version.as_deref(),
                avatar_notice: avatar_notice.as_deref(),
            },
        ));
        actions.extend(views::room::admin_dialog(
            ui.ctx(),
            &mut admin.dialog,
            rooms,
        ));
        actions.extend(views::room::recovery_code_dialog(
            ui.ctx(),
            &mut account.code_dialog,
        ));
        actions.extend(views::room::room_password_dialog(ui.ctx(), room_password));
        actions.extend(views::room::update_confirm_dialog(
            ui.ctx(),
            had_update_dialog,
        ));
        actions.extend(views::share::picker(
            ui.ctx(),
            picker,
            &mut self.picker_thumbnails,
        ));
        let open_viewer = match screen {
            Screen::InRoom(room) => room.chat.viewer.as_ref(),
            _ => None,
        };
        actions.extend(views::chat::viewer(
            ui.ctx(),
            open_viewer,
            &mut self.viewer_image,
        ));
        self.frame_shortcuts(ui, &mut actions, blocked_before, prev_text_edit_focused);
        self.finish_frame(ui.ctx(), actions);
    }
}

impl App {
    fn blocking_overlay(&self, ctx: &egui::Context) -> bool {
        self.state.audio.open
            || self.state.settings_confirm.is_some()
            || self.state.picker.open
            || self.state.room_password.is_some()
            || self.state.admin.dialog.is_some()
            || self.state.account.code_dialog.is_some()
            || self.state.is_update_confirming()
            || ctx.any_popup_open()
            || egui::Popup::is_any_open(ctx)
    }

    fn frame_shortcuts(
        &self,
        ui: &egui::Ui,
        actions: &mut Vec<UserAction>,
        blocked_before: bool,
        prev_text_edit_focused: bool,
    ) {
        let already_toggled_fullscreen = actions
            .iter()
            .any(|action| matches!(action, UserAction::ToggleFullscreen));
        let blocking_overlay_open = blocked_before || self.blocking_overlay(ui.ctx());
        let text_input_focused = ui.ctx().text_edit_focused() || prev_text_edit_focused;
        let paste_action_triggered = actions.iter().any(|action| {
            matches!(
                action,
                UserAction::SendPastedImage | UserAction::CancelPastedImage | UserAction::SendChat
            )
        });
        if self.state.has_pending_paste()
            && self.state.can_paste_chat_image()
            && !blocking_overlay_open
            && !paste_action_triggered
        {
            if ui
                .ctx()
                .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
            {
                actions.push(UserAction::CancelPastedImage);
            } else if self.state.chat_draft_is_empty()
                && ui.ctx().memory(|m| m.focused()).is_none()
                && ui
                    .ctx()
                    .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter))
            {
                actions.push(UserAction::SendPastedImage);
            }
        }
        let fullscreen = self.state.is_fullscreen();
        if fullscreen
            && !already_toggled_fullscreen
            && !blocking_overlay_open
            && !text_input_focused
            && ui
                .ctx()
                .input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            actions.push(UserAction::ToggleFullscreen);
        }
        let text_edit_focused = ui.ctx().text_edit_focused();
        ui.ctx()
            .data_mut(|d| d.insert_temp(prev_text_edit_focus_id(), text_edit_focused));
    }

    fn finish_frame(&mut self, ctx: &egui::Context, actions: Vec<UserAction>) {
        let actions = self.resolve_effects(ctx, actions);
        self.dispatch(ctx, actions);
        for url in take_steam_urls(ctx) {
            crate::dialogs::open_with_shell(&url);
        }
        self.prune_images();
        self.prune_avatars(ctx);
        self.sync_renderers();
        self.sync_share_preview_visible(ctx);
        self.sync_mic_meter(ctx);

        self.sync_window_geometry(ctx);
        self.flush_window_save();

        if ctx.input(|i| i.viewport().close_requested())
            && self.state.close_to_tray
            && self.has_tray()
            && !self.quitting
        {
            self.flush_pending_settings_sync();
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            self.hidden_to_tray = true;
            self.renderer.set_paused(true);
            self.preview_renderer.set_paused(true);
            self.sync_ui_visible(ctx);
            self.sync_share_preview_visible(ctx);
            self.sync_mic_meter(ctx);
        } else if ctx.input(|i| i.viewport().close_requested()) {
            self.flush_pending_settings_sync();
        }

        let fullscreen = self.state.is_fullscreen();
        if fullscreen != self.fullscreen {
            self.fullscreen = fullscreen;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(fullscreen));
        }
        if !self.is_hidden(ctx) {
            let now = Instant::now();
            // Real sessions wake via FrameSlot's waker; only the demo feed needs a timer.
            let mut wait = if self.is_demo
                && (self.state.is_watching()
                    || (self.state.is_sharing_local() && !self.state.is_share_preview_collapsed()))
            {
                Some(VIDEO_REPAINT_INTERVAL)
            } else {
                self.state.next_refresh_wait(now)
            };
            if let Some(due) = self.window_save_due {
                let save_wait = due.saturating_duration_since(now);
                wait = Some(wait.map_or(save_wait, |current| current.min(save_wait)));
            }
            if let Some(wait) = wait {
                ctx.request_repaint_after(wait);
            }
        }
    }
}

/// egui hands every URL to the default web browser, which does not know `steam://`.
fn take_steam_urls(ctx: &egui::Context) -> Vec<String> {
    ctx.output_mut(|output| {
        let mut taken = Vec::new();
        output.commands.retain(|command| match command {
            egui::OutputCommand::OpenUrl(open) if open.url.starts_with("steam://") => {
                taken.push(open.url.clone());
                false
            }
            _ => true,
        });
        taken
    })
}

#[cfg(windows)]
impl App {
    fn pump_gc_notifications(&mut self, ctx: &egui::Context) {
        let notifications = self.state.take_pending_gc_notifications();
        let unfocused = self.is_unfocused(ctx);
        let Some(tray) = &self.tray else {
            return;
        };
        let Some(notification) = next_gc_notification(&notifications, unfocused) else {
            return;
        };
        tray.notify(&notification.title, &notification.text);
        self.pending_gc_notification = Some(notification.action);
    }

    fn pump_elevated_warnings(&mut self) {
        let Some(watcher) = &self.foreground_watcher else {
            return;
        };
        let events = watcher.drain_events();
        if events.is_empty() {
            return;
        }
        let Some(tray) = &self.tray else {
            return;
        };
        let in_room = self.state.is_connected_to_room();
        let has_hotkey = self.state.hotkeys.has_any();
        for event in events {
            if let Some(warning) = self.elevated_warnings.on_elevated_foreground(
                event.pid,
                &event.exe_name,
                in_room,
                has_hotkey,
            ) {
                tracing::info!(
                    pid = warning.pid,
                    exe = %warning.exe_name,
                    "focused process is elevated; global hotkeys blocked"
                );
                elevated_warning::dispatch_elevated_warning(
                    &warning,
                    &mut self.pending_gc_notification,
                    |title, text| tray.notify(title, text),
                );
            }
        }
    }
}

#[cfg(any(windows, test))]
pub(super) fn next_gc_notification(
    notifications: &[Summary],
    unfocused: bool,
) -> Option<TrayNotification> {
    unfocused
        .then(|| notifications.last().map(gc_notification))
        .flatten()
}

#[cfg(any(windows, test))]
pub(super) fn execute_gc_notification(ctx: &egui::Context, action: NotificationAction) {
    match action {
        NotificationAction::OpenSteam { url, command } => {
            ctx.copy_text(command);
            ctx.open_url(egui::OpenUrl::same_tab(url));
        }
        NotificationAction::OpenLobby { url } => {
            ctx.open_url(egui::OpenUrl::new_tab(url));
        }
    }
}

#[cfg(any(windows, test))]
pub(super) fn click_pending_notification(
    ctx: &egui::Context,
    pending: &mut Option<NotificationAction>,
) {
    if let Some(action) = pending.take() {
        execute_gc_notification(ctx, action);
    }
}

fn prev_text_edit_focus_id() -> egui::Id {
    egui::Id::unique("prev_text_edit_focused")
}

#[cfg(test)]
mod steam_link_tests {
    use eframe::egui;

    #[test]
    fn steam_urls_are_taken_and_web_urls_stay() {
        let ctx = egui::Context::default();
        ctx.open_url(egui::OpenUrl::same_tab("steam://connect/1.2.3.4:27015/xyz"));
        ctx.open_url(egui::OpenUrl::new_tab("https://gamersclub.com.br/j/1/a"));
        assert_eq!(
            super::take_steam_urls(&ctx),
            vec!["steam://connect/1.2.3.4:27015/xyz".to_owned()]
        );
        let left = ctx.output(|o| o.commands.clone());
        assert!(
            matches!(left.as_slice(), [egui::OutputCommand::OpenUrl(open)] if open.url.starts_with("https://"))
        );
    }
}
