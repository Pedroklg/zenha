//! Lobby and active room screens; cards, notices and dialogs live in the child modules.

mod banners;
mod center;
mod dialogs;
mod lobby_rooms;
mod streams;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};

use eframe::egui::{self, CornerRadius, Layout, Margin, RichText, Stroke};
use zenha_protocol::RoomSummary;

use super::chat::{self, ChatPlacement};
use super::room_watch::{clear_fullscreen_overlay_state, fullscreen_watch};
use super::share::VideoRenderer;
use super::sidebar::{SidebarArgs, SidebarUser, sidebar};
use crate::chat_images::ChatImages;
use crate::state::{
    AccountState, AdminState, LobbyVoiceState, RoomState, UpdateBanner, UserAction,
};
use crate::theme;
use crate::ui_model::ParticipantView;
use banners::{account_recovery_banner, dismissible_banner};
use center::{Renderers, room_center};
use lobby_rooms::occupied_rooms;

pub use dialogs::{
    admin_dialog, recovery_code_dialog, room_password_dialog, update_confirm_dialog,
};

pub(super) const HEADER_HEIGHT: f32 = 48.0;
/// Shared by the sidebar and chat footers so their top borders line up.
pub(super) const FOOTER_HEIGHT: f32 = 64.0;
const MIN_CENTER_WIDTH: f32 = 340.0;
const CHAT_MIN_WIDTH: f32 = 240.0;
const CHAT_MAX_WIDTH: f32 = 480.0;
const AUTO_COLLAPSE_CHAT_WIDTH: f32 = 780.0;

pub(super) fn chat_max_width_for_remaining(remaining_width: f32) -> Option<f32> {
    if remaining_width >= MIN_CENTER_WIDTH + CHAT_MIN_WIDTH {
        Some((remaining_width - MIN_CENTER_WIDTH).clamp(CHAT_MIN_WIDTH, CHAT_MAX_WIDTH))
    } else if remaining_width >= CHAT_MIN_WIDTH + 240.0 {
        Some(CHAT_MIN_WIDTH)
    } else {
        None
    }
}

/// Remembers whether the chat was folded away only because the window is too narrow to watch beside it.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct ChatFit {
    width: f32,
    watching: bool,
    auto_collapsed: bool,
}

/// Folds the chat when watching starts in, or the window shrinks to, a narrow width.
/// It comes back when watching ends, unless the user closed it themselves.
fn fit_chat(prev: ChatFit, width: f32, watching: bool, open: bool) -> (ChatFit, bool) {
    let just_got_tight = !prev.watching || prev.width >= AUTO_COLLAPSE_CHAT_WIDTH;
    let collapse = watching && open && width < AUTO_COLLAPSE_CHAT_WIDTH && just_got_tight;
    let restore = !watching && prev.auto_collapsed;
    let next = ChatFit {
        width,
        watching,
        auto_collapsed: collapse || (watching && !open && prev.auto_collapsed),
    };
    (next, (open && !collapse) || restore)
}

#[expect(
    clippy::too_many_arguments,
    reason = "egui room view takes panel state and control handles directly"
)]
pub fn show(
    ui: &mut egui::Ui,
    state: &mut RoomState,
    rooms: &[RoomSummary],
    collapsed_rooms: &BTreeSet<String>,
    server_host: &str,
    renderer: &mut VideoRenderer,
    preview_renderer: &mut VideoRenderer,
    images: &mut ChatImages,
    stream_volume: u8,
    participant_volumes: &BTreeMap<String, u16>,
    ptt_hint: Option<&str>,
    update_banner: Option<&UpdateBanner>,
    moderation: &AdminState,
    account: &mut AccountState,
) -> Vec<UserAction> {
    let mut actions = Vec::new();
    if state.share.preview.is_none() {
        preview_renderer.reset();
    }
    if state.share.watching.is_none() {
        renderer.reset();
    }

    if let Some(watch) = state.share.watching.as_ref().filter(|w| w.fullscreen) {
        fullscreen_watch(ui, state, watch, renderer, stream_volume, &mut actions);
        return actions;
    }
    clear_fullscreen_overlay_state(ui.ctx());

    let window_width = ui.max_rect().width();
    let fit_id = egui::Id::unique("room_chat_fit");
    let prev_fit = ui.ctx().data(|d| d.get_temp::<ChatFit>(fit_id));
    let (fit, chat_open) = fit_chat(
        prev_fit.unwrap_or_default(),
        window_width,
        state.share.watching.is_some(),
        state.chat.open,
    );
    state.chat.open = chat_open;
    ui.ctx().data_mut(|d| d.insert_temp(fit_id, fit));

    let local_name = local_display_name(&state.participants, &state.local_identity);
    let local_avatar = state
        .participants
        .iter()
        .find(|p| p.identity == state.local_identity)
        .and_then(|p| p.avatar_version.as_deref());
    let user = SidebarUser {
        identity: &state.local_identity,
        avatar_version: local_avatar,
        name: local_name,
        connection: Some(state.status),
        ptt_hint,
        muted: state.muted,
        deafened: state.deafened,
    };
    sidebar(
        ui,
        SidebarArgs {
            user,
            current_room: Some(&state.room),
            local_identity: &state.local_identity,
            participants: &state.participants,
            share: Some(&state.share),
            stream_volume,
            participant_volumes,
            rooms,
            collapsed_rooms,
            rooms_error: None,
            server_host,
            update_banner,
            moderation,
        },
        &mut actions,
    );

    let can_moderate = moderation.can_moderate_room(&state.room);
    let avail = ui.available_rect_before_wrap();
    let chat_limit = if state.share.watching.is_some() && state.chat.open {
        chat_max_width_for_remaining(avail.width())
    } else {
        None
    };
    let chat_visible = chat_limit.is_some();
    let center_rect = if let Some(max_chat) = chat_limit {
        let chat_host_rect = avail.with_min_x((avail.right() - max_chat).max(avail.left()));
        let mut chat_host = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("room_chat_host")
                .max_rect(chat_host_rect),
        );
        actions.extend(chat::show(
            &mut chat_host,
            &mut state.chat,
            &state.participants,
            &state.local_identity,
            can_moderate,
            images,
            ChatPlacement::Side,
        ));
        let chat_left = chat_host
            .available_rect_before_wrap()
            .right()
            .clamp(avail.left(), avail.right());
        avail.with_max_x(chat_left)
    } else {
        avail
    };

    let mut center_host = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("room_center_host")
            .max_rect(center_rect),
    );
    room_center(
        &mut center_host,
        state,
        Renderers {
            watch: renderer,
            preview: preview_renderer,
            images,
        },
        stream_volume,
        chat_visible,
        can_moderate,
        account,
        &mut actions,
    );
    ui.expand_to_include_rect(avail);

    actions
}

#[expect(
    clippy::too_many_arguments,
    reason = "egui view takes room state, admin context and actions directly"
)]
pub fn show_lobby(
    ui: &mut egui::Ui,
    display_name: &str,
    avatar: (&str, Option<&str>),
    voice: LobbyVoiceState,
    rooms: &[RoomSummary],
    collapsed_rooms: &BTreeSet<String>,
    server_host: &str,
    error: Option<&str>,
    notice: Option<&str>,
    update_banner: Option<&UpdateBanner>,
    moderation: &AdminState,
    account: &mut AccountState,
) -> Vec<UserAction> {
    let mut actions = Vec::new();
    let user = SidebarUser {
        identity: avatar.0,
        avatar_version: avatar.1,
        name: display_name.trim(),
        connection: None,
        ptt_hint: None,
        muted: voice.muted,
        deafened: voice.deafened,
    };
    let empty_volumes = BTreeMap::new();
    sidebar(
        ui,
        SidebarArgs {
            user,
            current_room: None,
            local_identity: avatar.0,
            participants: &[],
            share: None,
            stream_volume: 100,
            participant_volumes: &empty_volumes,
            rooms,
            collapsed_rooms,
            rooms_error: error,
            server_host,
            update_banner,
            moderation,
        },
        &mut actions,
    );

    egui::CentralPanel::default()
        .frame(
            egui::Frame::new()
                .fill(theme::BG)
                .inner_margin(Margin::same(24)),
        )
        .show(ui, |ui| {
            if let Some(message) = error {
                egui::Frame::new()
                    .fill(theme::ERROR_BG)
                    .stroke(Stroke::new(1.0, theme::ERROR_BORDER))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(14, 10))
                    .show(ui, |ui| {
                        ui.label(RichText::new(message).size(13.0).color(theme::ERROR));
                    });
                ui.add_space(16.0);
            }
            if let Some(message) = notice {
                dismissible_banner(
                    ui,
                    message,
                    theme::ERROR,
                    theme::ERROR_BG,
                    theme::ERROR_BORDER,
                    || UserAction::DismissLobbyNotice,
                    &mut actions,
                );
            }
            account_recovery_banner(ui, account, &mut actions);
            if occupied_rooms(ui, rooms, &mut actions) {
                return;
            }
            let empty_text = if rooms.is_empty() && error.is_some() {
                "Não foi possível carregar as salas."
            } else {
                "Escolha uma sala para entrar."
            };
            ui.allocate_ui_with_layout(
                ui.available_size(),
                Layout::centered_and_justified(egui::Direction::TopDown),
                |ui| {
                    ui.label(
                        RichText::new(empty_text)
                            .size(15.0)
                            .color(theme::TEXT_SECONDARY),
                    );
                },
            );
        });

    actions
}

fn local_display_name<'a>(participants: &'a [ParticipantView], local_identity: &'a str) -> &'a str {
    participants
        .iter()
        .find(|p| !local_identity.is_empty() && p.identity == local_identity)
        .map_or_else(
            || {
                if local_identity.is_empty() {
                    "Você"
                } else {
                    local_identity
                }
            },
            |p| p.name.as_str(),
        )
}
