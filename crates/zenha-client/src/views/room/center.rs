//! Room center: header and main area.

use std::collections::BTreeMap;

use eframe::egui::{
    self, Align, Color32, CornerRadius, FontId, Layout, Margin, RichText, Stroke, Vec2,
};
use zenha_protocol::RoomSummary;

use crate::state::{ConnectionStatus, RoomState, UserAction, room_display_title};
use crate::theme;
use crate::views::room_watch::local_share_preview;
use crate::views::share::VideoRenderer;

use super::HEADER_HEIGHT;
use super::banners::{collapsed_chat_notice_banner, share_error_banner};
use super::participants::participants_grid;

const NARROW_CENTER_BREAKPOINT: f32 = 420.0;
const WARN_BG: Color32 = Color32::from_rgb(0x2B, 0x24, 0x12);

pub(crate) fn connection_banner_text(status: ConnectionStatus) -> Option<&'static str> {
    match status {
        ConnectionStatus::Connected => None,
        ConnectionStatus::Reconnecting => Some("Conexão perdida. Reconectando…"),
        ConnectionStatus::Connecting => Some("Conectando à sala…"),
    }
}

pub(crate) fn connection_status_banner(ui: &mut egui::Ui, status: ConnectionStatus) {
    let Some(text) = connection_banner_text(status) else {
        return;
    };
    egui::Frame::new()
        .fill(WARN_BG)
        .stroke(Stroke::new(1.0, theme::STATUS_PENDING))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.add(egui::Spinner::new().size(14.0).color(theme::STATUS_PENDING));
                ui.add(
                    egui::Label::new(
                        RichText::new(text)
                            .font(theme::semibold(13.0))
                            .color(theme::STATUS_PENDING),
                    )
                    .wrap(),
                );
            });
        });
    ui.add_space(10.0);
}

pub(crate) fn missing_device_banner(
    ui: &mut egui::Ui,
    state: &RoomState,
    actions: &mut Vec<UserAction>,
) {
    if state.missing_device_dismissed {
        return;
    }
    let Some(message) = state.missing_device_notice else {
        return;
    };
    egui::Frame::new()
        .fill(theme::PANEL_DARK)
        .stroke(Stroke::new(1.0, theme::STATUS_PENDING))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(10, 6))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let dismiss =
                    egui::Button::new(RichText::new("×").size(14.0).color(theme::TEXT_WEAK))
                        .frame_when_inactive(false)
                        .min_size(Vec2::splat(24.0));
                if ui.add(dismiss).on_hover_text("Dispensar").clicked() {
                    actions.push(UserAction::DismissMissingDeviceNotice);
                }
                if ui.small_button("Configurações").clicked() {
                    actions.push(UserAction::OpenSettings);
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.add(
                        egui::Label::new(
                            RichText::new(message)
                                .size(12.5)
                                .color(theme::STATUS_PENDING),
                        )
                        .wrap(),
                    );
                });
            });
        });
    ui.add_space(10.0);
}

pub(super) fn main_center(
    ui: &mut egui::Ui,
    state: &RoomState,
    rooms: &[RoomSummary],
    preview_renderer: &mut VideoRenderer,
    participant_volumes: &BTreeMap<String, u16>,
    is_admin: bool,
    actions: &mut Vec<UserAction>,
) {
    let title = room_display_title(rooms, &state.room);
    let margin_x = if ui.max_rect().width() < NARROW_CENTER_BREAKPOINT {
        16
    } else {
        24
    };
    egui::Panel::top("room_header")
        .exact_size(HEADER_HEIGHT)
        .show_separator_line(false)
        .frame(
            egui::Frame::new()
                .fill(theme::PANEL)
                .inner_margin(Margin::symmetric(margin_x, 0)),
        )
        .show(ui, |ui| {
            let rect = ui.max_rect();
            ui.allocate_ui_with_layout(rect.size(), Layout::right_to_left(Align::Center), |ui| {
                if chat_toggle_button(ui, state.chat.open, state.chat.unread) {
                    actions.push(UserAction::ToggleChat);
                }
                ui.add_space(8.0);
                let count_text = people_count_label(state.participants.len());
                let count_width = ui.fonts_mut(|fonts| {
                    fonts
                        .layout_no_wrap(
                            count_text.clone(),
                            FontId::proportional(13.0),
                            theme::TEXT_WEAK,
                        )
                        .size()
                        .x
                });
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let max_title_w = (ui.available_width() - count_width - 12.0).max(40.0);
                    ui.scope(|ui| {
                        ui.set_max_width(max_title_w);
                        ui.add(
                            egui::Label::new(
                                RichText::new(title)
                                    .font(theme::display(20.0))
                                    .color(theme::TEXT),
                            )
                            .truncate(),
                        );
                    });
                    ui.add_space(8.0);
                    ui.label(RichText::new(count_text).size(13.0).color(theme::TEXT_WEAK));
                });
            });
            let full = ui.clip_rect();
            ui.painter().hline(
                full.x_range(),
                rect.bottom(),
                Stroke::new(1.0, theme::BORDER),
            );
        });

    egui::CentralPanel::default()
        .frame(
            egui::Frame::new()
                .fill(theme::BG)
                .inner_margin(Margin::same(margin_x)),
        )
        .show(ui, |ui| {
            connection_status_banner(ui, state.status);
            missing_device_banner(ui, state, actions);
            share_error_banner(ui, state.share.error.as_deref(), actions);
            collapsed_chat_notice_banner(ui, state, actions);
            local_share_preview(ui, &state.share, preview_renderer, false, actions);
            participants_grid(ui, state, rooms, participant_volumes, is_admin, actions);
        });
}

pub(crate) fn chat_toggle_button(ui: &mut egui::Ui, open: bool, unread: usize) -> bool {
    let border = if open { theme::ACCENT } else { theme::BORDER };
    let mut text = egui::text::LayoutJob::default();
    RichText::new("Chat")
        .font(theme::semibold(13.0))
        .color(theme::TEXT)
        .append_to(
            &mut text,
            ui.style(),
            egui::FontSelection::Default,
            Align::Center,
        );
    if unread > 0 {
        RichText::new(format!("  {unread}"))
            .font(theme::semibold(13.0))
            .color(theme::ACCENT)
            .append_to(
                &mut text,
                ui.style(),
                egui::FontSelection::Default,
                Align::Center,
            );
    }
    ui.scope(|ui| {
        let visuals = &mut ui.style_mut().visuals.widgets;
        visuals.inactive.bg_stroke = Stroke::new(1.0, border);
        visuals.hovered.bg_stroke = Stroke::new(
            1.0,
            if open {
                theme::ACCENT
            } else {
                theme::TEXT_WEAK
            },
        );
        visuals.active.bg_stroke = Stroke::new(1.0, theme::ACCENT);
        ui.add(egui::Button::new(text)).clicked()
    })
    .inner
}

pub(super) fn people_count_label(count: usize) -> String {
    if count == 1 {
        "1 pessoa na sala".to_owned()
    } else {
        format!("{count} pessoas na sala")
    }
}
