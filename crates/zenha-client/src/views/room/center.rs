//! Room center: stream lines, notices and then the watched screen or the chat.

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, Layout, Margin, RichText, Stroke, Vec2,
};

use crate::chat_images::ChatImages;
use crate::icons;
use crate::state::{AccountState, ConnectionStatus, RoomState, UserAction};
use crate::theme;
use crate::views::chat::{self, ChatPlacement};
use crate::views::room_watch::fullscreen_on_double_click;
use crate::views::share::VideoRenderer;

use super::banners::{account_recovery_banner, collapsed_chat_notice_banner, share_error_banner};
use super::streams::stream_lines;

const WARN_BG: Color32 = Color32::from_rgb(0x2B, 0x24, 0x12);

pub(super) fn connection_banner_text(status: ConnectionStatus) -> Option<&'static str> {
    match status {
        ConnectionStatus::Connected => None,
        ConnectionStatus::Reconnecting => Some("Conexão perdida. Reconectando…"),
        ConnectionStatus::Connecting => Some("Conectando à sala…"),
    }
}

fn connection_status_banner(ui: &mut egui::Ui, status: ConnectionStatus) {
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

fn missing_device_banner(ui: &mut egui::Ui, state: &RoomState, actions: &mut Vec<UserAction>) {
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
            let row = Vec2::new(ui.available_width(), ui.spacing().interact_size.y);
            ui.allocate_ui_with_layout(row, Layout::right_to_left(Align::Center), |ui| {
                if icons::icon_button(ui, 28.0, icons::close, false, "Dispensar").clicked() {
                    actions.push(UserAction::DismissMissingDeviceNotice);
                }
                if ui.button("Configurações").clicked() {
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

pub(super) struct Renderers<'a> {
    pub(super) watch: &'a mut VideoRenderer,
    pub(super) preview: &'a mut VideoRenderer,
    pub(super) images: &'a mut ChatImages,
}

#[expect(
    clippy::too_many_arguments,
    reason = "room renderers, account and chat controls share the center panel"
)]
pub(super) fn room_center(
    ui: &mut egui::Ui,
    state: &mut RoomState,
    renderers: Renderers<'_>,
    stream_volume: u8,
    side_chat_visible: bool,
    can_moderate: bool,
    account: &mut AccountState,
    actions: &mut Vec<UserAction>,
) {
    ui.painter()
        .rect_filled(ui.max_rect(), CornerRadius::ZERO, theme::BG);
    let item_spacing = ui.spacing().item_spacing;
    ui.spacing_mut().item_spacing.y = 0.0;
    stream_lines(
        ui,
        state,
        stream_volume,
        renderers.preview,
        side_chat_visible,
        actions,
    );
    let chat_visible = side_chat_visible || state.share.watching.is_none();
    notices(ui, state, chat_visible, account, actions);

    ui.spacing_mut().item_spacing = item_spacing;

    if let Some(watch) = &state.share.watching {
        let video = ui.available_rect_before_wrap();
        renderers.watch.show(ui, watch);
        fullscreen_on_double_click(ui, video, watch, actions);
    } else {
        actions.extend(chat::show(
            ui,
            &mut state.chat,
            &state.participants,
            &state.local_identity,
            can_moderate,
            renderers.images,
            ChatPlacement::Center,
        ));
    }
}

fn notices(
    ui: &mut egui::Ui,
    state: &RoomState,
    chat_visible: bool,
    account: &mut AccountState,
    actions: &mut Vec<UserAction>,
) {
    let any = account.recovery_prompt.is_some()
        || state.status != ConnectionStatus::Connected
        || (state.missing_device_notice.is_some() && !state.missing_device_dismissed)
        || state.share.error.is_some()
        || (!chat_visible && state.chat.notice.is_some());
    if !any {
        return;
    }
    egui::Frame::new()
        .inner_margin(Margin {
            left: 16,
            right: 16,
            top: 12,
            bottom: 0,
        })
        .show(ui, |ui| {
            connection_status_banner(ui, state.status);
            account_recovery_banner(ui, account, actions);
            missing_device_banner(ui, state, actions);
            share_error_banner(ui, state.share.error.as_deref(), actions);
            collapsed_chat_notice_banner(ui, state, chat_visible, actions);
        });
}

pub(super) fn unread_badge_text(unread: usize) -> Option<String> {
    if unread == 0 {
        None
    } else if unread > 9 {
        Some("9+".to_owned())
    } else {
        Some(unread.to_string())
    }
}

pub(super) fn chat_toggle_button(ui: &mut egui::Ui, chat_visible: bool, unread: usize) -> bool {
    if chat_visible {
        return false;
    }
    let response = icons::icon_button(ui, 32.0, icons::chat_bubble, false, "Abrir chat");
    if let Some(badge_text) = unread_badge_text(unread) {
        let font = theme::semibold(10.0);
        let text_width = ui.fonts_mut(|fonts| {
            fonts
                .layout_no_wrap(badge_text.clone(), font.clone(), theme::ON_ACCENT)
                .size()
                .x
        });
        let badge_h = 15.0;
        let badge_w = (text_width + 8.0).max(badge_h);
        let badge_rect = egui::Rect::from_min_size(
            egui::pos2(
                response.rect.right() + 2.0 - badge_w,
                response.rect.top() - 2.0,
            ),
            Vec2::new(badge_w, badge_h),
        );
        if ui.is_rect_visible(badge_rect) {
            let painter = ui.painter();
            let radius = CornerRadius::same(8);
            painter.rect_filled(badge_rect, radius, theme::ACCENT);
            painter.rect_stroke(
                badge_rect,
                radius,
                Stroke::new(1.5, theme::PANEL),
                egui::StrokeKind::Outside,
            );
            painter.text(
                badge_rect.center(),
                Align2::CENTER_CENTER,
                &badge_text,
                font,
                theme::ON_ACCENT,
            );
        }
        let badge_resp = ui.interact(
            badge_rect,
            response.id.with("unread_badge"),
            egui::Sense::empty(),
        );
        badge_resp
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, badge_text.clone()));
    }
    response.clicked()
}

#[cfg(test)]
mod tests {
    use super::unread_badge_text;

    #[test]
    fn unread_badge_text_caps_at_nine_plus() {
        assert_eq!(unread_badge_text(0), None);
        assert_eq!(unread_badge_text(1), Some("1".to_owned()));
        assert_eq!(unread_badge_text(9), Some("9".to_owned()));
        assert_eq!(unread_badge_text(10), Some("9+".to_owned()));
        assert_eq!(unread_badge_text(42), Some("9+".to_owned()));
    }
}
