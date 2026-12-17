//! Sidebar with room list, occupants and user footer.

mod footer;
mod rooms;

use std::collections::BTreeMap;

use eframe::egui::{self, Margin, RichText, Stroke};
use zenha_protocol::RoomSummary;

use super::room::{FOOTER_HEIGHT, HEADER_HEIGHT};
use crate::state::{
    ConnectionStatus, LocalShare, ModerationScope, ShareState, UpdateBanner, UserAction,
    room_display_title,
};
use crate::theme;
use crate::ui_model::ParticipantView;
use footer::{VOICE_PANEL_HEIGHT, update_footer, user_footer, voice_panel};
use rooms::{RoomsListView, rooms_list};

const SIDEBAR_WIDTH: f32 = 256.0;
const COMPACT_SIDEBAR_WIDTH: f32 = 216.0;
const COMPACT_SIDEBAR_BREAKPOINT: f32 = 860.0;

pub(crate) fn sidebar_width_for_window(window_width: f32) -> f32 {
    if window_width < COMPACT_SIDEBAR_BREAKPOINT {
        COMPACT_SIDEBAR_WIDTH
    } else {
        SIDEBAR_WIDTH
    }
}

pub(super) struct SidebarUser<'a> {
    pub(super) identity: &'a str,
    pub(super) avatar_version: Option<&'a str>,
    pub(super) name: &'a str,
    pub(super) connection: Option<ConnectionStatus>,
    pub(super) ptt_hint: Option<&'a str>,
    pub(super) muted: bool,
    pub(super) deafened: bool,
}

pub(super) struct SidebarArgs<'a> {
    pub(super) user: SidebarUser<'a>,
    pub(super) current_room: Option<&'a str>,
    pub(super) local_identity: &'a str,
    pub(super) participants: &'a [ParticipantView],
    pub(super) share: Option<&'a ShareState>,
    pub(super) participant_volumes: &'a BTreeMap<String, u16>,
    pub(super) rooms: &'a [RoomSummary],
    pub(super) rooms_error: Option<&'a str>,
    pub(super) server_host: &'a str,
    pub(super) update_banner: Option<&'a UpdateBanner>,
    pub(super) moderation: &'a ModerationScope,
}
pub(super) fn sidebar(ui: &mut egui::Ui, args: SidebarArgs<'_>, actions: &mut Vec<UserAction>) {
    let sidebar_width = sidebar_width_for_window(ui.max_rect().width());
    let compact = sidebar_width < SIDEBAR_WIDTH;
    egui::Panel::left("rooms_panel")
        .exact_size(sidebar_width)
        .resizable(false)
        .frame(
            egui::Frame::new()
                .fill(theme::PANEL)
                .inner_margin(Margin::ZERO),
        )
        .show(ui, |ui| {
            egui::Panel::top("sidebar_brand")
                .exact_size(HEADER_HEIGHT)
                .show_separator_line(false)
                .frame(
                    egui::Frame::new()
                        .fill(theme::PANEL)
                        .inner_margin(Margin::symmetric(16, 0)),
                )
                .show(ui, |ui| {
                    let rect = ui.max_rect();
                    let brand_font = theme::display(20.0);
                    let host_font = egui::FontId::proportional(12.0);
                    let line_gap = 1.0;
                    let (brand_h, host_h) = ui.fonts_mut(|fonts| {
                        (fonts.row_height(&brand_font), fonts.row_height(&host_font))
                    });
                    let content_h = if args.server_host.is_empty() {
                        brand_h
                    } else {
                        brand_h + line_gap + host_h
                    };
                    let top_pad = ((rect.height() - content_h) * 0.5).max(0.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.add_space(top_pad);
                        ui.label(RichText::new("Zenha").font(brand_font).color(theme::TEXT));
                        if !args.server_host.is_empty() {
                            ui.add_space(line_gap);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(args.server_host)
                                        .font(host_font)
                                        .color(theme::TEXT_WEAK),
                                )
                                .truncate(),
                            );
                        }
                    });
                    let full = ui.clip_rect();
                    ui.painter().hline(
                        full.x_range(),
                        rect.bottom(),
                        Stroke::new(1.0, theme::BORDER),
                    );
                });

            let footer_pad_y = ((FOOTER_HEIGHT - footer::FOOTER_AVATAR_SIZE) / 2.0) as i8;
            let footer_margin = if compact {
                Margin::symmetric(10, footer_pad_y)
            } else {
                Margin::symmetric(12, footer_pad_y)
            };
            egui::Panel::bottom("sidebar_user_footer")
                .show_separator_line(false)
                .frame(
                    egui::Frame::new()
                        .fill(theme::PANEL_DARK)
                        .inner_margin(footer_margin),
                )
                .show(ui, |ui| {
                    let full = ui.clip_rect();
                    let top = ui.max_rect().top() - f32::from(footer_margin.top);
                    ui.painter()
                        .hline(full.x_range(), top, Stroke::new(1.0, theme::BORDER));
                    user_footer(ui, args.user, actions);
                    if let Some(banner) = args.update_banner {
                        ui.add_space(8.0);
                        update_footer(ui, banner, actions);
                    }
                });

            if let Some(room_id) = args.current_room {
                let room_title = room_display_title(args.rooms, room_id);
                let local_share = args.share.map_or(LocalShare::Idle, |s| s.local);
                let voice_margin = if compact {
                    Margin::symmetric(10, 8)
                } else {
                    Margin::symmetric(12, 8)
                };
                egui::Panel::bottom("sidebar_voice_panel")
                    .exact_size(VOICE_PANEL_HEIGHT)
                    .show_separator_line(false)
                    .frame(
                        egui::Frame::new()
                            .fill(theme::PANEL_DARK)
                            .inner_margin(voice_margin),
                    )
                    .show(ui, |ui| {
                        let full = ui.clip_rect();
                        let top = ui.max_rect().top() - f32::from(voice_margin.top);
                        ui.painter()
                            .hline(full.x_range(), top, Stroke::new(1.0, theme::BORDER));
                        voice_panel(ui, room_title, local_share, actions);
                    });
            }

            egui::CentralPanel::default()
                .frame(
                    egui::Frame::new()
                        .fill(theme::PANEL)
                        .inner_margin(Margin::same(12)),
                )
                .show(ui, |ui| {
                    rooms_list(
                        ui,
                        RoomsListView {
                            current_room: args.current_room,
                            local_identity: args.local_identity,
                            participants: args.participants,
                            share: args.share,
                            participant_volumes: args.participant_volumes,
                            rooms: args.rooms,
                            rooms_error: args.rooms_error,
                            moderation: args.moderation,
                        },
                        actions,
                    );
                });
        });
}
