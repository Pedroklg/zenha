//! Fullscreen watching and the stream sound controls.

use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, CornerRadius, Margin, Pos2, RichText, Sense, Stroke, Vec2};

use super::share::VideoRenderer;
use crate::icons;
use crate::state::{RoomState, UserAction, WatchState};
use crate::theme;

pub(super) const FULLSCREEN_OVERLAY_TIMEOUT: Duration = Duration::from_secs(2);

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
            fullscreen_on_double_click(ui, video_rect, watch, actions);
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
                        .on_disabled_hover_text("Ligue o fone para mexer no microfone")
                        .clicked()
                    {
                        actions.push(UserAction::ToggleMute);
                    }

                    let deafen_tip = if state.deafened {
                        "Ligar fone"
                    } else {
                        "Desligar fone"
                    };
                    if icons::icon_button(ui, 28.0, icons::headphones, state.deafened, deafen_tip)
                        .clicked()
                    {
                        actions.push(UserAction::ToggleDeafen);
                    }

                    if state.deafened {
                        ui.label(
                            RichText::new("Fone desligado")
                                .font(theme::semibold(12.0))
                                .color(theme::ERROR),
                        );
                    } else if state.muted {
                        ui.label(
                            RichText::new("Microfone desligado")
                                .font(theme::semibold(12.0))
                                .color(theme::ERROR),
                        );
                    }

                    ui.separator();
                    stream_mute_button(ui, 28.0, stream_volume, actions);
                    ui.spacing_mut().slider_width = 120.0;
                    stream_volume_slider(ui, stream_volume, actions);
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

pub(super) fn fullscreen_on_double_click(
    ui: &egui::Ui,
    video: egui::Rect,
    watch: &WatchState,
    actions: &mut Vec<UserAction>,
) {
    let id = ui.make_persistent_id(("watch_video_dblclick", watch.identity.as_str()));
    if ui.interact(video, id, Sense::click()).double_clicked() {
        actions.push(UserAction::ToggleFullscreen);
    }
}

pub(super) fn stream_mute_button(
    ui: &mut egui::Ui,
    size: f32,
    stream_volume: u8,
    actions: &mut Vec<UserAction>,
) {
    let muted = stream_volume == 0;
    let tip = if muted {
        "Ativar som da transmissão"
    } else {
        "Silenciar transmissão"
    };
    if icons::icon_button(ui, size, icons::speaker, muted, tip).clicked() {
        actions.push(UserAction::ToggleStreamMute);
    }
}

pub(super) fn stream_volume_slider(
    ui: &mut egui::Ui,
    stream_volume: u8,
    actions: &mut Vec<UserAction>,
) {
    let mut volume = stream_volume;
    let slider = ui.add(egui::Slider::new(&mut volume, 0..=100).suffix("%"));
    if volume != stream_volume {
        actions.push(UserAction::SetStreamVolume(volume));
    }
    if slider.drag_stopped() || (slider.changed() && !slider.dragged()) {
        actions.push(UserAction::SaveAudioSettings);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
