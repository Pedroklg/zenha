//! Room area while watching or previewing a screen share.

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Color32, CornerRadius, Layout, Margin, Pos2, RichText, Sense, Stroke, Vec2,
};
use zenha_protocol::RoomSummary;

use super::participant_menu::{
    ParticipantMenuCtx, VOLUME_MENU_TOOLTIP, VolumeMenuScope, is_volume_menu_open,
    menu_trigger_button, participant_volume_badge, participant_volume_menu,
};
use super::room::{
    HEADER_HEIGHT, chat_toggle_button, collapsed_chat_notice_banner, connection_status_banner,
    missing_device_banner, share_error_banner,
};
use super::share::VideoRenderer;
use crate::icons;
use crate::state::{
    LocalShare, RoomState, ShareState, UserAction, WatchState, participant_volume_for,
};
use crate::theme;
use crate::ui_model::FeedHandle;

pub(super) const FULLSCREEN_OVERLAY_TIMEOUT: Duration = Duration::from_secs(2);
const COMPACT_HEADER_BREAKPOINT: f32 = 480.0;
const COMPACT_HEADER_HEIGHT: f32 = 76.0;
const SPEAKER_HOVER_BG: Color32 = Color32::from_rgb(0x28, 0x2D, 0x3A);
const SPEAKER_ACTIVE_BG: Color32 = Color32::from_rgb(0x32, 0x38, 0x48);
const DANGER_HOVER_BG: Color32 = Color32::from_rgb(0x3B, 0x1E, 0x1E);
const DANGER_ACTIVE_BG: Color32 = Color32::from_rgb(0x4A, 0x24, 0x24);

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct FullscreenOverlayState {
    last_activity: Option<Instant>,
    last_pointer_pos: Option<(f32, f32)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct OverlayVisibility {
    pub(super) visible: bool,
    pub(super) repaint_after: Option<Duration>,
}

impl FullscreenOverlayState {
    pub(super) fn update(
        &mut self,
        now: Instant,
        pointer_pos: Option<Pos2>,
        pointer_active: bool,
        overlay_engaged: bool,
    ) -> OverlayVisibility {
        let current_pos = pointer_pos.map(|p| (p.x, p.y));
        let moved = match (self.last_pointer_pos, current_pos) {
            (Some((lx, ly)), Some((cx, cy))) => (cx - lx).abs() > 0.5 || (cy - ly).abs() > 0.5,
            (None, Some(_)) => self.last_activity.is_some(),
            _ => false,
        };
        self.last_pointer_pos = current_pos;

        let Some(last_activity) = self.last_activity else {
            self.last_activity = Some(now);
            return OverlayVisibility {
                visible: true,
                repaint_after: Some(FULLSCREEN_OVERLAY_TIMEOUT),
            };
        };

        if moved || pointer_active || overlay_engaged {
            self.last_activity = Some(now);
            return OverlayVisibility {
                visible: true,
                repaint_after: (!overlay_engaged).then_some(FULLSCREEN_OVERLAY_TIMEOUT),
            };
        }

        let elapsed = now.saturating_duration_since(last_activity);
        if elapsed >= FULLSCREEN_OVERLAY_TIMEOUT {
            OverlayVisibility {
                visible: false,
                repaint_after: None,
            }
        } else {
            OverlayVisibility {
                visible: true,
                repaint_after: Some(FULLSCREEN_OVERLAY_TIMEOUT - elapsed),
            }
        }
    }
}

pub(super) fn clear_fullscreen_overlay_state(ctx: &egui::Context) {
    ctx.data_mut(|d| {
        d.remove::<FullscreenOverlayState>(fullscreen_overlay_state_id());
        d.remove::<bool>(fullscreen_overlay_engaged_id());
    });
}

fn fullscreen_overlay_state_id() -> egui::Id {
    egui::Id::unique("fullscreen_overlay_state")
}

fn fullscreen_overlay_engaged_id() -> egui::Id {
    egui::Id::unique("fullscreen_overlay_engaged")
}

pub(super) fn fullscreen_watch(
    ui: &mut egui::Ui,
    state: &RoomState,
    watch: &WatchState,
    renderer: &mut VideoRenderer,
    stream_volume: u8,
    actions: &mut Vec<UserAction>,
) {
    let now = Instant::now();
    let (pointer_pos, pointer_active) = ui.ctx().input(|i| {
        (
            i.pointer.hover_pos(),
            i.pointer.any_pressed()
                || i.pointer.any_released()
                || i.pointer.any_click()
                || i.smooth_scroll_delta != Vec2::ZERO,
        )
    });
    let prev_engaged = ui.ctx().data(|d| {
        d.get_temp::<bool>(fullscreen_overlay_engaged_id())
            .unwrap_or(false)
    });
    let mut overlay_state = ui.ctx().data(|d| {
        d.get_temp::<FullscreenOverlayState>(fullscreen_overlay_state_id())
            .unwrap_or_default()
    });
    let visibility = overlay_state.update(now, pointer_pos, pointer_active, prev_engaged);
    ui.ctx()
        .data_mut(|d| d.insert_temp(fullscreen_overlay_state_id(), overlay_state));

    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(theme::VIDEO_BG))
        .show(ui, |ui| {
            let video_rect = ui.available_rect_before_wrap();
            renderer.show(ui, watch);
            let video_resp = ui.interact(
                video_rect,
                ui.make_persistent_id(("fullscreen_video_dblclick", watch.identity.as_str())),
                Sense::click(),
            );
            if video_resp.double_clicked() {
                actions.push(UserAction::ToggleFullscreen);
            }
        });

    if !visibility.visible {
        ui.ctx()
            .data_mut(|d| d.insert_temp(fullscreen_overlay_engaged_id(), false));
        return;
    }

    let overlay_frame = egui::Frame::new()
        .fill(Color32::from_rgba_unmultiplied(0x17, 0x1A, 0x21, 232))
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(Margin::symmetric(12, 8));

    let overlay_resp = egui::Area::new(egui::Id::unique("exit_fullscreen"))
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::RIGHT_TOP, [-16.0, 16.0])
        .show(ui.ctx(), |ui| {
            overlay_frame.show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;

                    let mute_tip = if state.muted {
                        "Ligar microfone"
                    } else {
                        "Desligar microfone"
                    };
                    let mute_resp = ui.add_enabled_ui(!state.deafened, |ui| {
                        icons::icon_button(ui, 28.0, icons::mic, state.muted, mute_tip)
                    });
                    if mute_resp
                        .inner
                        .on_disabled_hover_text("Ligue o áudio para mexer no microfone")
                        .clicked()
                    {
                        actions.push(UserAction::ToggleMute);
                    }

                    let deafen_tip = if state.deafened {
                        "Ligar áudio"
                    } else {
                        "Desligar áudio"
                    };
                    if icons::icon_button(ui, 28.0, icons::headphones, state.deafened, deafen_tip)
                        .clicked()
                    {
                        actions.push(UserAction::ToggleDeafen);
                    }

                    if state.deafened {
                        ui.label(
                            RichText::new("Áudio desligado")
                                .font(theme::semibold(12.0))
                                .color(theme::ERROR),
                        );
                    } else if state.muted {
                        ui.label(
                            RichText::new("Mic desligado")
                                .font(theme::semibold(12.0))
                                .color(theme::ERROR),
                        );
                    }

                    ui.separator();
                    stream_volume_controls(ui, stream_volume, actions);
                    ui.separator();

                    if ui.button("Sair da tela cheia (Esc)").clicked() {
                        actions.push(UserAction::ToggleFullscreen);
                    }
                });
            });
        });

    let engaged = overlay_resp.response.container_hovered() || ui.ctx().dragged_id().is_some();
    ui.ctx()
        .data_mut(|d| d.insert_temp(fullscreen_overlay_engaged_id(), engaged));
    if !engaged && let Some(wait) = visibility.repaint_after {
        ui.ctx().request_repaint_after(wait);
    }
}

pub(super) struct ShareRenderers<'a> {
    pub(super) watch: &'a mut VideoRenderer,
    pub(super) preview: &'a mut VideoRenderer,
}

#[expect(
    clippy::too_many_arguments,
    reason = "egui view takes room state, admin context and actions directly"
)]
pub(super) fn watching_center(
    ui: &mut egui::Ui,
    state: &RoomState,
    rooms: &[RoomSummary],
    watch: &WatchState,
    renderers: ShareRenderers<'_>,
    stream_volume: u8,
    participant_volumes: &BTreeMap<String, u16>,
    is_admin: bool,
    chat_visible: bool,
    actions: &mut Vec<UserAction>,
) {
    let presenter_name = state
        .participants
        .iter()
        .find(|p| p.identity == watch.identity)
        .map_or(watch.identity.as_str(), |p| p.name.as_str());
    let center_width = ui.max_rect().width();
    let compact_header = center_width < COMPACT_HEADER_BREAKPOINT;
    let margin_x = if compact_header { 16 } else { 20 };
    let header_height = if compact_header {
        COMPACT_HEADER_HEIGHT
    } else {
        HEADER_HEIGHT
    };

    egui::Panel::top("watching_header")
        .exact_size(header_height)
        .show_separator_line(false)
        .frame(
            egui::Frame::new()
                .fill(theme::PANEL)
                .inner_margin(Margin::symmetric(margin_x, 0)),
        )
        .show(ui, |ui| {
            let rect = ui.max_rect();
            if compact_header {
                ui.allocate_ui_with_layout(rect.size(), Layout::top_down(Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.add_space(6.0);
                    let width = ui.available_width();
                    ui.allocate_ui_with_layout(
                        Vec2::new(width, 28.0),
                        Layout::left_to_right(Align::Center),
                        |ui| watching_header_title(ui, presenter_name),
                    );
                    ui.add_space(4.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(width, 32.0),
                        Layout::right_to_left(Align::Center),
                        |ui| watching_header_buttons(ui, chat_visible, state.chat.unread, actions),
                    );
                    ui.add_space(6.0);
                });
            } else {
                ui.allocate_ui_with_layout(
                    rect.size(),
                    Layout::right_to_left(Align::Center),
                    |ui| {
                        watching_header_buttons(ui, chat_visible, state.chat.unread, actions);
                        ui.add_space(8.0);
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            watching_header_title(ui, presenter_name);
                        });
                    },
                );
            }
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
                .inner_margin(Margin::same(16)),
        )
        .show(ui, |ui| {
            connection_status_banner(ui, state.status);
            missing_device_banner(ui, state, actions);
            share_error_banner(ui, state.share.error.as_deref(), actions);
            collapsed_chat_notice_banner(ui, state, chat_visible, actions);
            stream_volume_box(ui, stream_volume, actions);
            ui.add_space(8.0);
            local_share_preview(ui, &state.share, renderers.preview, true, actions);
            compact_participants_strip(ui, state, rooms, participant_volumes, is_admin, actions);
            ui.add_space(10.0);

            egui::Frame::new()
                .fill(theme::VIDEO_BG)
                .stroke(Stroke::new(1.0, theme::BORDER))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::same(4))
                .show(ui, |ui| {
                    let video_rect = ui.available_rect_before_wrap();
                    renderers.watch.show(ui, watch);
                    let video_resp = ui.interact(
                        video_rect,
                        ui.make_persistent_id(("watch_video_dblclick", watch.identity.as_str())),
                        Sense::click(),
                    );
                    if video_resp.double_clicked() {
                        actions.push(UserAction::ToggleFullscreen);
                    }
                });
        });
}

fn watching_header_buttons(
    ui: &mut egui::Ui,
    chat_visible: bool,
    unread: usize,
    actions: &mut Vec<UserAction>,
) {
    ui.spacing_mut().item_spacing.x = 6.0;
    if ui.button("Parar de assistir").clicked() {
        actions.push(UserAction::StopWatching);
    }
    if chat_toggle_button(ui, chat_visible, unread) {
        actions.push(UserAction::ToggleChat);
    }
    if ui.button("Tela cheia").clicked() {
        actions.push(UserAction::ToggleFullscreen);
    }
}

fn watching_header_title(ui: &mut egui::Ui, presenter_name: &str) {
    live_badge(ui);
    ui.add_space(6.0);
    ui.add(
        egui::Label::new(
            RichText::new(format!("Tela de {presenter_name}"))
                .font(theme::display(18.0))
                .color(theme::TEXT),
        )
        .truncate(),
    );
}

fn live_badge(ui: &mut egui::Ui) {
    egui::Frame::new()
        .fill(theme::LIVE_BG)
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.spacing_mut().interact_size.y = 0.0;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let (dot_rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
                ui.painter()
                    .circle_filled(dot_rect.center(), 4.0, theme::LIVE_DOT);
                ui.label(
                    RichText::new("AO VIVO")
                        .font(theme::semibold(11.0))
                        .color(theme::ERROR),
                );
            });
        });
}

fn stream_volume_box(ui: &mut egui::Ui, stream_volume: u8, actions: &mut Vec<UserAction>) {
    egui::Frame::new()
        .fill(theme::PANEL)
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::symmetric(10, 4))
        .show(ui, |ui| {
            stream_volume_controls(ui, stream_volume, actions);
        });
}

fn stream_volume_controls(ui: &mut egui::Ui, stream_volume: u8, actions: &mut Vec<UserAction>) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let muted = stream_volume == 0;
        let tip = if muted {
            "Ativar som da transmissão"
        } else {
            "Silenciar transmissão"
        };
        if speaker_mute_button(ui, 24.0, muted, tip).clicked() {
            actions.push(UserAction::ToggleStreamMute);
        }
        ui.label(
            RichText::new("Som da transmissão")
                .size(12.0)
                .color(theme::TEXT_WEAK),
        );
        ui.spacing_mut().slider_width = if ui.available_width() < 260.0 {
            96.0
        } else {
            140.0
        };
        let mut volume = stream_volume;
        let slider = ui.add(egui::Slider::new(&mut volume, 0..=100).suffix("%"));
        if volume != stream_volume {
            actions.push(UserAction::SetStreamVolume(volume));
        }
        if slider.drag_stopped() || (slider.changed() && !slider.dragged()) {
            actions.push(UserAction::SaveAudioSettings);
        }
        if muted {
            ui.label(
                RichText::new("Mutado")
                    .font(theme::semibold(11.5))
                    .color(theme::ERROR),
            );
        }
    });
}

fn speaker_mute_button(ui: &mut egui::Ui, size: f32, muted: bool, tooltip: &str) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::click());
    if ui.is_rect_visible(rect) {
        let hovered = ui.is_enabled() && response.hovered();
        let pressed = ui.is_enabled() && response.is_pointer_button_down_on();
        let (bg, border, fg) = if muted {
            let bg = if pressed {
                DANGER_ACTIVE_BG
            } else if hovered {
                DANGER_HOVER_BG
            } else {
                theme::ERROR_BG
            };
            let border = if hovered || pressed {
                theme::ERROR
            } else {
                theme::ERROR_BORDER
            };
            (bg, border, theme::ERROR)
        } else {
            let bg = if pressed {
                SPEAKER_ACTIVE_BG
            } else if hovered {
                SPEAKER_HOVER_BG
            } else {
                theme::CONTROL
            };
            (bg, theme::BORDER, theme::TEXT)
        };
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(6), bg);
        painter.rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(1.0, border),
            egui::StrokeKind::Inside,
        );
        let icon_rect = rect.shrink(size * 0.24);
        paint_speaker(painter, icon_rect, fg, muted);
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip)
}

fn paint_speaker(painter: &egui::Painter, rect: egui::Rect, color: Color32, muted: bool) {
    let c = rect.center();
    let w = rect.width();
    let h = rect.height();
    let body = egui::Rect::from_min_max(
        egui::pos2(rect.left() + w * 0.08, c.y - h * 0.18),
        egui::pos2(rect.left() + w * 0.34, c.y + h * 0.18),
    );
    painter.rect_filled(body, CornerRadius::same(1), color);
    let cone = vec![
        egui::pos2(rect.left() + w * 0.30, c.y - h * 0.18),
        egui::pos2(rect.left() + w * 0.58, rect.top() + h * 0.14),
        egui::pos2(rect.left() + w * 0.58, rect.bottom() - h * 0.14),
        egui::pos2(rect.left() + w * 0.30, c.y + h * 0.18),
    ];
    painter.add(egui::Shape::convex_polygon(cone, color, Stroke::NONE));

    let stroke = Stroke::new(1.6, color);
    if muted {
        let x0 = rect.left() + w * 0.68;
        let x1 = rect.right() - w * 0.06;
        let y0 = c.y - h * 0.18;
        let y1 = c.y + h * 0.18;
        painter.line_segment([egui::pos2(x0, y0), egui::pos2(x1, y1)], stroke);
        painter.line_segment([egui::pos2(x0, y1), egui::pos2(x1, y0)], stroke);
    } else {
        let wave_x = rect.left() + w * 0.72;
        painter.line_segment(
            [
                egui::pos2(wave_x, c.y - h * 0.16),
                egui::pos2(wave_x + w * 0.08, c.y),
            ],
            stroke,
        );
        painter.line_segment(
            [
                egui::pos2(wave_x + w * 0.08, c.y),
                egui::pos2(wave_x, c.y + h * 0.16),
            ],
            stroke,
        );
    }
}

fn compact_participants_strip(
    ui: &mut egui::Ui,
    state: &RoomState,
    rooms: &[RoomSummary],
    participant_volumes: &BTreeMap<String, u16>,
    is_admin: bool,
    actions: &mut Vec<UserAction>,
) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
        for participant in &state.participants {
            let is_self =
                !state.local_identity.is_empty() && participant.identity == state.local_identity;
            let volume = participant_volume_for(participant_volumes, &participant.identity);
            let menu_open = !is_self
                && is_volume_menu_open(ui.ctx(), VolumeMenuScope::Strip, &participant.identity);
            let text_color = if participant.speaking {
                theme::SPEAKING
            } else {
                theme::TEXT_SECONDARY
            };

            let mut frame = egui::Frame::new()
                .fill(theme::PANEL)
                .stroke(if participant.speaking {
                    Stroke::new(1.5, theme::SPEAKING)
                } else {
                    Stroke::new(1.0, theme::BORDER)
                })
                .corner_radius(CornerRadius::same(18))
                .inner_margin(Margin::symmetric(10, 4))
                .begin(ui);

            let mut trigger_resp = None;
            {
                let ui = &mut frame.content_ui;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    theme::avatar(
                        ui,
                        24.0,
                        &participant.identity,
                        &participant.name,
                        participant.avatar_version.as_deref(),
                        is_self,
                    );
                    ui.scope(|ui| {
                        ui.set_max_width(160.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(&participant.name)
                                    .font(theme::semibold(13.0))
                                    .color(text_color),
                            )
                            .truncate()
                            .selectable(false),
                        );
                    });
                    if let Some(badge) = participant_volume_badge(volume, is_self) {
                        ui.label(RichText::new(badge).size(11.5).color(theme::TEXT_WEAK));
                    }
                    if participant.muted {
                        let (icon_rect, response) =
                            ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                        icons::mic(ui.painter(), icon_rect, theme::TEXT_WEAK, true);
                        response.on_hover_text("Microfone desligado");
                    }
                    if participant.deafened {
                        let (icon_rect, response) =
                            ui.allocate_exact_size(Vec2::splat(14.0), Sense::hover());
                        icons::headphones(ui.painter(), icon_rect, theme::TEXT_WEAK, true);
                        response.on_hover_text("Fone desligado");
                    }
                    if !is_self {
                        trigger_resp = Some(menu_trigger_button(
                            ui,
                            Vec2::new(18.0, 20.0),
                            menu_open,
                            false,
                            "Ajustar volume",
                        ));
                    }
                });
            }

            let chip_response = frame.allocate_space(ui);
            let hovered = !is_self && (menu_open || chip_response.container_hovered());
            if hovered {
                frame.frame.fill = theme::CONTROL;
                if !participant.speaking {
                    frame.frame.stroke = Stroke::new(1.0, theme::TEXT_WEAK);
                }
            }
            frame.paint(ui);

            if !is_self {
                participant_volume_menu(
                    &chip_response,
                    ParticipantMenuCtx {
                        scope: VolumeMenuScope::Strip,
                        identity: &participant.identity,
                        current_volume: Some(volume),
                        is_admin,
                        is_sharing: state.share.is_sharing_remote(&participant.identity),
                        current_room: &state.room,
                        rooms,
                        trigger_response: trigger_resp.as_ref(),
                    },
                    actions,
                );
                chip_response.on_hover_text(VOLUME_MENU_TOOLTIP);
            }
        }
    });
}

pub(super) fn local_share_preview(
    ui: &mut egui::Ui,
    share: &ShareState,
    preview_renderer: &mut VideoRenderer,
    compact: bool,
    actions: &mut Vec<UserAction>,
) {
    let Some(preview) = share
        .preview
        .as_ref()
        .filter(|_| share.local == LocalShare::Active)
    else {
        return;
    };
    if share.preview_collapsed {
        collapsed_share_bar(ui, share, compact, actions);
        ui.add_space(if compact { 8.0 } else { 16.0 });
        return;
    }
    let box_size = if compact {
        Vec2::new(144.0, 81.0)
    } else {
        let max_w = (ui.available_width() - 28.0).clamp(160.0, 304.0);
        Vec2::new(max_w, (max_w * 9.0 / 16.0).round())
    };
    egui::Frame::new()
        .fill(theme::PANEL)
        .stroke(Stroke::new(1.5, theme::ACCENT))
        .corner_radius(CornerRadius::same(12))
        .inner_margin(Margin::same(12))
        .show(ui, |ui| {
            if compact {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    preview_box(
                        ui,
                        box_size,
                        preview.serial,
                        &preview.feed,
                        preview_renderer,
                    );
                    ui.vertical(|ui| {
                        ui.label(
                            RichText::new("Você está transmitindo")
                                .font(theme::semibold(13.5))
                                .color(theme::TEXT),
                        );
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if ui.button("Recolher").clicked() {
                                actions.push(UserAction::ToggleSharePreviewCollapsed);
                            }
                            if ui.button("Parar transmissão").clicked() {
                                actions.push(UserAction::StopShare);
                            }
                        });
                        fps_adaptation_notice_label(ui, share, 6.0);
                    });
                });
            } else {
                ui.set_width(box_size.x);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    live_badge(ui);
                    ui.label(
                        RichText::new("Você está transmitindo")
                            .font(theme::semibold(14.0))
                            .color(theme::TEXT),
                    );
                });
                ui.add_space(8.0);
                preview_box(
                    ui,
                    box_size,
                    preview.serial,
                    &preview.feed,
                    preview_renderer,
                );
                ui.add_space(8.0);
                if ui.button("Recolher").clicked() {
                    actions.push(UserAction::ToggleSharePreviewCollapsed);
                }
                fps_adaptation_notice_label(ui, share, 6.0);
            }
        });
    ui.add_space(if compact { 8.0 } else { 16.0 });
}

fn collapsed_share_bar(
    ui: &mut egui::Ui,
    share: &ShareState,
    compact: bool,
    actions: &mut Vec<UserAction>,
) {
    let padding = if compact {
        Margin::symmetric(12, 8)
    } else {
        Margin::symmetric(12, 10)
    };
    egui::Frame::new()
        .fill(theme::PANEL)
        .stroke(Stroke::new(1.5, theme::ACCENT))
        .corner_radius(CornerRadius::same(10))
        .inner_margin(padding)
        .show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                live_badge(ui);
                ui.label(
                    RichText::new("Você está transmitindo")
                        .font(theme::semibold(13.5))
                        .color(theme::TEXT),
                );
                if ui.button("Expandir").clicked() {
                    actions.push(UserAction::ToggleSharePreviewCollapsed);
                }
                if ui.button("Parar transmissão").clicked() {
                    actions.push(UserAction::StopShare);
                }
            });
            fps_adaptation_notice_label(ui, share, 4.0);
        });
}

fn fps_adaptation_notice_label(ui: &mut egui::Ui, share: &ShareState, top_space: f32) {
    if let Some(notice) = share.fps_adaptation_notice() {
        ui.add_space(top_space);
        ui.add(
            egui::Label::new(
                RichText::new(notice)
                    .size(12.0)
                    .color(theme::STATUS_PENDING),
            )
            .wrap(),
        );
    }
}

fn preview_box(
    ui: &mut egui::Ui,
    size: Vec2,
    serial: u64,
    feed: &FeedHandle,
    renderer: &mut VideoRenderer,
) {
    egui::Frame::new()
        .fill(theme::VIDEO_BG)
        .stroke(Stroke::new(1.0, theme::BORDER))
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(2))
        .show(ui, |ui| {
            ui.set_min_size(size);
            ui.set_max_size(size);
            renderer.show_feed(ui, serial, feed, "Iniciando prévia...");
        });
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use eframe::egui;

    use super::*;
    use crate::ui_model::{FrameFeed, UiFrame};

    struct CountingFeed(AtomicUsize);

    impl FrameFeed for CountingFeed {
        fn take_newer(&self, _last_seen: &mut u64) -> Option<UiFrame> {
            self.0.fetch_add(1, Ordering::Relaxed);
            None
        }
    }

    #[test]
    fn collapsed_preview_stops_pulling_frames_from_feed() {
        let counter = Arc::new(CountingFeed(AtomicUsize::new(0)));
        let feed = FeedHandle(Arc::clone(&counter) as Arc<dyn FrameFeed>);
        let mut share = ShareState::with_test_preview(feed, true);
        let mut renderer = VideoRenderer::default();
        let ctx = egui::Context::default();
        let mut actions = Vec::new();

        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            local_share_preview(ui, &share, &mut renderer, false, &mut actions);
            local_share_preview(ui, &share, &mut renderer, true, &mut actions);
        });
        out.textures_delta.clear();
        assert_eq!(counter.0.load(Ordering::Relaxed), 0);

        share.preview_collapsed = false;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            local_share_preview(ui, &share, &mut renderer, false, &mut actions);
        });
        out.textures_delta.clear();
        assert_eq!(counter.0.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn fullscreen_overlay_auto_hides_after_inactivity_and_wakes_on_pointer_move() {
        let t0 = Instant::now();
        let mut state = FullscreenOverlayState::default();

        // Starts visible with 2s timer.
        let v0 = state.update(t0, Some(Pos2::new(100.0, 100.0)), false, false);
        assert_eq!(
            v0,
            OverlayVisibility {
                visible: true,
                repaint_after: Some(FULLSCREEN_OVERLAY_TIMEOUT),
            }
        );

        // Before 2s without moving: stays visible with remaining wait.
        let v1 = state.update(
            t0 + Duration::from_millis(1200),
            Some(Pos2::new(100.0, 100.0)),
            false,
            false,
        );
        assert_eq!(
            v1,
            OverlayVisibility {
                visible: true,
                repaint_after: Some(Duration::from_millis(800)),
            }
        );

        // At 2s without moving: hides and requests no continuous repaints.
        let v2 = state.update(
            t0 + FULLSCREEN_OVERLAY_TIMEOUT,
            Some(Pos2::new(100.0, 100.0)),
            false,
            false,
        );
        assert_eq!(
            v2,
            OverlayVisibility {
                visible: false,
                repaint_after: None,
            }
        );

        // Moving pointer wakes overlay for another 2s.
        let t_move = t0 + Duration::from_secs(3);
        let v3 = state.update(t_move, Some(Pos2::new(140.0, 105.0)), false, false);
        assert_eq!(
            v3,
            OverlayVisibility {
                visible: true,
                repaint_after: Some(FULLSCREEN_OVERLAY_TIMEOUT),
            }
        );

        // Hovering/engaging overlay keeps it visible without scheduling hide timer.
        let t_hover = t_move + Duration::from_secs(5);
        let v4 = state.update(t_hover, Some(Pos2::new(140.0, 105.0)), false, true);
        assert_eq!(
            v4,
            OverlayVisibility {
                visible: true,
                repaint_after: None,
            }
        );

        // Leaving overlay starts a fresh 2s countdown from last engagement.
        let v5 = state.update(
            t_hover + Duration::from_millis(500),
            Some(Pos2::new(140.0, 105.0)),
            false,
            false,
        );
        assert_eq!(
            v5,
            OverlayVisibility {
                visible: true,
                repaint_after: Some(Duration::from_millis(1500)),
            }
        );
        let v6 = state.update(
            t_hover + FULLSCREEN_OVERLAY_TIMEOUT,
            Some(Pos2::new(140.0, 105.0)),
            false,
            false,
        );
        assert_eq!(
            v6,
            OverlayVisibility {
                visible: false,
                repaint_after: None,
            }
        );
    }
}
