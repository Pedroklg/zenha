//! Sidebar footer: voice connection block, update notice and local user.

use eframe::egui::{
    self, Align, Color32, CornerRadius, Layout, Margin, RichText, Sense, Stroke, Vec2,
};

use super::SidebarUser;
use crate::format::format_size;
use crate::icons;
use crate::state::{ConnectionStatus, LocalShare, UpdateBanner, UpdatePhase, UserAction};
use crate::theme;

pub(super) const FOOTER_AVATAR_SIZE: f32 = 28.0;
pub(super) const VOICE_PANEL_HEIGHT: f32 = 52.0;
const VOICE_BUTTON_SIZE: f32 = 32.0;
const VOICE_BUTTON_GAP: f32 = 8.0;
const FOOTER_BUTTON_SIZE: f32 = 28.0;
const FOOTER_BUTTON_GAP: f32 = 4.0;
const ACCENT_HOVER_BG: Color32 = Color32::from_rgb(0x52, 0xE0, 0x9B);
const ACCENT_ACTIVE_BG: Color32 = Color32::from_rgb(0x2F, 0xBD, 0x77);

pub(super) fn update_footer(
    ui: &mut egui::Ui,
    banner: &UpdateBanner,
    actions: &mut Vec<UserAction>,
) {
    let failed = matches!(banner.phase, UpdatePhase::Failed(_));
    let (fill, border) = if failed {
        (theme::ERROR_BG, theme::ERROR_BORDER)
    } else {
        (theme::CONTROL, theme::BORDER)
    };

    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(1.0, border))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(8, 5))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            let show_dismiss = !matches!(banner.phase, UpdatePhase::Downloading { .. });
            ui.horizontal(|ui| {
                let link_text = RichText::new(format!("Nova versão {}", banner.version))
                    .size(12.0)
                    .color(theme::ACCENT_TEXT);
                if ui
                    .add(egui::Link::new(link_text))
                    .on_hover_text("Abrir página do release")
                    .clicked()
                {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(&banner.url));
                }

                if show_dismiss {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let close = egui::Button::new(
                            RichText::new("×").size(14.0).color(theme::TEXT_WEAK),
                        )
                        .frame_when_inactive(false)
                        .min_size(Vec2::splat(24.0));
                        if ui.add(close).on_hover_text("Dispensar").clicked() {
                            actions.push(UserAction::DismissUpdate);
                        }
                    });
                }
            });

            if !banner.can_install {
                return;
            }

            match &banner.phase {
                UpdatePhase::Available => {
                    ui.add_space(6.0);
                    let update_clicked = ui
                        .scope(|ui| {
                            let visuals = &mut ui.style_mut().visuals.widgets;
                            let radius = CornerRadius::same(6);

                            visuals.inactive.weak_bg_fill = theme::ACCENT;
                            visuals.inactive.bg_fill = theme::ACCENT;
                            visuals.inactive.bg_stroke = Stroke::NONE;
                            visuals.inactive.corner_radius = radius;

                            visuals.hovered.weak_bg_fill = ACCENT_HOVER_BG;
                            visuals.hovered.bg_fill = ACCENT_HOVER_BG;
                            visuals.hovered.bg_stroke = Stroke::NONE;
                            visuals.hovered.corner_radius = radius;

                            visuals.active.weak_bg_fill = ACCENT_ACTIVE_BG;
                            visuals.active.bg_fill = ACCENT_ACTIVE_BG;
                            visuals.active.bg_stroke = Stroke::NONE;
                            visuals.active.corner_radius = radius;

                            ui.add(egui::Button::new(
                                RichText::new("Atualizar")
                                    .font(theme::semibold(12.0))
                                    .color(theme::ON_ACCENT),
                            ))
                            .clicked()
                        })
                        .inner;
                    if update_clicked {
                        actions.push(UserAction::StartUpdate);
                    }
                }
                UpdatePhase::Confirming => {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Confirmando…")
                            .size(12.0)
                            .color(theme::TEXT_WEAK),
                    );
                }
                UpdatePhase::Downloading { downloaded, total } => {
                    let fraction = if *total == 0 {
                        0.0
                    } else {
                        (*downloaded as f32 / *total as f32).clamp(0.0, 1.0)
                    };
                    ui.add_space(6.0);
                    ui.add(
                        egui::ProgressBar::new(fraction)
                            .desired_height(8.0)
                            .fill(theme::ACCENT),
                    );
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        let pct = (fraction * 100.0).round();
                        let status = if *total > 0 {
                            format!("{pct:.0}% · {}", format_size(*downloaded))
                        } else {
                            "Baixando…".to_owned()
                        };
                        ui.label(RichText::new(status).size(11.0).color(theme::TEXT_WEAK));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.small_button("Cancelar").clicked() {
                                actions.push(UserAction::CancelUpdateDownload);
                            }
                        });
                    });
                }
                UpdatePhase::Ready(_) => {
                    ui.add_space(4.0);
                    ui.label(
                        RichText::new("Pronto para instalar")
                            .size(12.0)
                            .color(theme::ACCENT_TEXT),
                    );
                }
                UpdatePhase::Failed(message) => {
                    ui.add_space(4.0);
                    ui.add(
                        egui::Label::new(RichText::new(message).size(12.0).color(theme::ERROR))
                            .wrap(),
                    );
                    ui.add_space(6.0);
                    if ui.small_button("Tentar de novo").clicked() {
                        actions.push(UserAction::RetryUpdate);
                    }
                }
            }
        });
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct FooterStatus {
    color: Color32,
    tooltip: String,
}

fn footer_status(connection: Option<ConnectionStatus>, ptt_hint: Option<&str>) -> FooterStatus {
    match connection {
        None => FooterStatus {
            color: theme::INACTIVE_DOT,
            tooltip: "Fora de sala".to_owned(),
        },
        Some(ConnectionStatus::Connected) => {
            let tooltip = match ptt_hint {
                Some(hint) => format!("{} · {hint}", ConnectionStatus::Connected.label()),
                None => ConnectionStatus::Connected.label().to_owned(),
            };
            FooterStatus {
                color: theme::ACCENT,
                tooltip,
            }
        }
        Some(status @ (ConnectionStatus::Connecting | ConnectionStatus::Reconnecting)) => {
            FooterStatus {
                color: theme::STATUS_PENDING,
                tooltip: status.label().to_owned(),
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PttIndicator {
    color: Color32,
    text_color: Color32,
    label: String,
    tooltip: String,
    active: bool,
}

fn ptt_indicator(ptt_hint: Option<&str>) -> Option<PttIndicator> {
    let hint = ptt_hint?;
    if hint == "Falando (push-to-talk)" {
        Some(PttIndicator {
            color: theme::SPEAKING,
            text_color: theme::SPEAKING,
            label: "PTT · Falando".to_owned(),
            tooltip: hint.to_owned(),
            active: true,
        })
    } else if hint.starts_with("Defina") {
        Some(PttIndicator {
            color: theme::STATUS_PENDING,
            text_color: theme::STATUS_PENDING,
            label: "PTT sem tecla definida".to_owned(),
            tooltip: hint.to_owned(),
            active: false,
        })
    } else {
        Some(PttIndicator {
            color: theme::INACTIVE_DOT,
            text_color: theme::TEXT_WEAK,
            label: hint.to_owned(),
            tooltip: hint.to_owned(),
            active: false,
        })
    }
}

fn footer_identity_tooltip(name: &str, status_tooltip: &str) -> String {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        status_tooltip.to_owned()
    } else {
        format!("{trimmed}\n{status_tooltip}")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct VoiceShareView {
    status_label: &'static str,
    tooltip: &'static str,
    enabled: bool,
    active: bool,
    click_action: Option<UserAction>,
}

fn voice_share_view(local_share: LocalShare) -> VoiceShareView {
    match local_share {
        LocalShare::Idle => VoiceShareView {
            status_label: "Voz conectada",
            tooltip: "Transmitir tela",
            enabled: true,
            active: false,
            click_action: Some(UserAction::OpenSharePicker),
        },
        LocalShare::Starting => VoiceShareView {
            status_label: "Iniciando…",
            tooltip: "Iniciando transmissão...",
            enabled: false,
            active: false,
            click_action: None,
        },
        LocalShare::Active => VoiceShareView {
            status_label: "Transmitindo",
            tooltip: "Parar transmissão",
            enabled: true,
            active: true,
            click_action: Some(UserAction::StopShare),
        },
    }
}

pub(super) fn voice_panel(
    ui: &mut egui::Ui,
    room_title: &str,
    local_share: LocalShare,
    actions: &mut Vec<UserAction>,
) {
    let share_view = voice_share_view(local_share);
    let row_width = ui.available_width();
    let row_height = ui.available_height().max(VOICE_BUTTON_SIZE);

    ui.allocate_ui_with_layout(
        Vec2::new(row_width, row_height),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = VOICE_BUTTON_GAP;
            let share_resp = ui.add_enabled_ui(share_view.enabled, |ui| {
                icons::accent_icon_button(
                    ui,
                    VOICE_BUTTON_SIZE,
                    icons::monitor,
                    share_view.active,
                    share_view.tooltip,
                )
            });
            let share_resp = share_resp.inner.on_disabled_hover_text(share_view.tooltip);
            if let Some(action) = share_view.click_action
                && share_resp.clicked()
            {
                actions.push(action);
            }

            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), row_height),
                Layout::right_to_left(Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = VOICE_BUTTON_GAP;
                    if icons::icon_button(
                        ui,
                        VOICE_BUTTON_SIZE,
                        icons::phone_off,
                        true,
                        "Sair da sala",
                    )
                    .clicked()
                    {
                        actions.push(UserAction::Leave);
                    }

                    let text_width = ui.available_width().max(24.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(text_width, VOICE_BUTTON_SIZE),
                        Layout::top_down(Align::Min),
                        |ui| {
                            ui.set_max_width(text_width);
                            let mut clip = ui.clip_rect();
                            clip.min.x = clip.min.x.max(ui.max_rect().left());
                            clip.max.x = clip.max.x.min(ui.max_rect().right());
                            ui.set_clip_rect(clip);
                            ui.spacing_mut().interact_size.y = 0.0;
                            ui.spacing_mut().item_spacing.y = 1.0;

                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 5.0;
                                let (dot_rect, _) =
                                    ui.allocate_exact_size(Vec2::new(8.0, 14.0), Sense::hover());
                                if ui.is_rect_visible(dot_rect) {
                                    ui.painter().circle_filled(
                                        dot_rect.center(),
                                        3.5,
                                        theme::ACCENT,
                                    );
                                }
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(share_view.status_label)
                                            .font(theme::semibold(12.5))
                                            .color(theme::ACCENT),
                                    )
                                    .truncate()
                                    .selectable(false),
                                );
                            });
                            ui.add(
                                egui::Label::new(
                                    RichText::new(room_title).size(12.0).color(theme::TEXT_WEAK),
                                )
                                .truncate()
                                .selectable(false),
                            );
                        },
                    );
                },
            );
        },
    );
}

pub(super) fn user_footer(ui: &mut egui::Ui, user: SidebarUser<'_>, actions: &mut Vec<UserAction>) {
    let status = footer_status(user.connection, user.ptt_hint);
    let identity_tooltip = footer_identity_tooltip(user.name, &status.tooltip);
    let row_width = ui.available_width();

    ui.allocate_ui_with_layout(
        Vec2::new(row_width, FOOTER_AVATAR_SIZE),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            theme::avatar(
                ui,
                FOOTER_AVATAR_SIZE,
                user.identity,
                user.name,
                user.avatar_version,
                true,
            );

            ui.allocate_ui_with_layout(
                Vec2::new(ui.available_width(), FOOTER_AVATAR_SIZE),
                Layout::right_to_left(Align::Center),
                |ui| {
                    ui.spacing_mut().item_spacing.x = FOOTER_BUTTON_GAP;
                    if icons::icon_button(
                        ui,
                        FOOTER_BUTTON_SIZE,
                        icons::gear,
                        false,
                        "Configurações",
                    )
                    .clicked()
                    {
                        actions.push(UserAction::OpenSettings);
                    }

                    let deafen_tip = if user.deafened {
                        "Ligar áudio"
                    } else {
                        "Desligar áudio"
                    };
                    if icons::icon_button(
                        ui,
                        FOOTER_BUTTON_SIZE,
                        icons::headphones,
                        user.deafened,
                        deafen_tip,
                    )
                    .clicked()
                    {
                        actions.push(UserAction::ToggleDeafen);
                    }

                    let mute_tip = if user.muted {
                        "Ligar microfone"
                    } else {
                        "Desligar microfone"
                    };
                    let mute_resp = ui.add_enabled_ui(!user.deafened, |ui| {
                        icons::icon_button(ui, FOOTER_BUTTON_SIZE, icons::mic, user.muted, mute_tip)
                    });
                    if mute_resp
                        .inner
                        .on_disabled_hover_text("Ligue o áudio para mexer no microfone")
                        .clicked()
                    {
                        actions.push(UserAction::ToggleMute);
                    }

                    let identity_width = ui.available_width().max(24.0);
                    ui.allocate_ui_with_layout(
                        Vec2::new(identity_width, FOOTER_AVATAR_SIZE),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.set_max_width(identity_width);
                            ui.set_clip_rect(ui.max_rect().intersect(ui.clip_rect()));
                            ui.spacing_mut().item_spacing.x = 4.0;
                            let (dot_rect, dot_resp) =
                                ui.allocate_exact_size(Vec2::new(10.0, 20.0), Sense::hover());
                            if ui.is_rect_visible(dot_rect) {
                                ui.painter()
                                    .circle_filled(dot_rect.center(), 4.0, status.color);
                            }
                            dot_resp.widget_info(|| {
                                egui::WidgetInfo::labeled(
                                    egui::Role::Label,
                                    true,
                                    status.tooltip.clone(),
                                )
                            });
                            dot_resp.on_hover_text(identity_tooltip.clone());
                            ui.add(
                                egui::Label::new(
                                    RichText::new(user.name)
                                        .font(theme::semibold(13.0))
                                        .color(theme::TEXT),
                                )
                                .truncate()
                                .show_tooltip_when_elided(false),
                            )
                            .on_hover_text(identity_tooltip);
                        },
                    );
                },
            );
        },
    );

    if let Some(ptt) = ptt_indicator(user.ptt_hint) {
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            let (dot_rect, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
            if ui.is_rect_visible(dot_rect) {
                ui.painter()
                    .circle_filled(dot_rect.center(), 3.5, ptt.color);
            }
            let font = if ptt.active {
                theme::semibold(11.5)
            } else {
                egui::FontId::proportional(11.5)
            };
            ui.add(
                egui::Label::new(RichText::new(ptt.label).font(font).color(ptt.text_color))
                    .truncate()
                    .show_tooltip_when_elided(false),
            )
            .on_hover_text(ptt.tooltip);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn footer_status_maps_connection_states_to_dot_color_and_tooltip() {
        assert_eq!(
            footer_status(None, None),
            FooterStatus {
                color: theme::INACTIVE_DOT,
                tooltip: "Fora de sala".to_owned(),
            }
        );
        assert_eq!(
            footer_status(Some(ConnectionStatus::Connected), None),
            FooterStatus {
                color: theme::ACCENT,
                tooltip: "Conectado".to_owned(),
            }
        );
        assert_eq!(
            footer_status(
                Some(ConnectionStatus::Connected),
                Some("Segure F9 para falar"),
            ),
            FooterStatus {
                color: theme::ACCENT,
                tooltip: "Conectado · Segure F9 para falar".to_owned(),
            }
        );
        assert_eq!(
            footer_status(Some(ConnectionStatus::Connecting), None),
            FooterStatus {
                color: theme::STATUS_PENDING,
                tooltip: "Conectando…".to_owned(),
            }
        );
        assert_eq!(
            footer_status(Some(ConnectionStatus::Reconnecting), Some("ignored")),
            FooterStatus {
                color: theme::STATUS_PENDING,
                tooltip: "Reconectando…".to_owned(),
            }
        );
    }

    #[test]
    fn ptt_indicator_reflects_idle_speaking_and_missing_binding() {
        assert_eq!(ptt_indicator(None), None);
        assert_eq!(
            ptt_indicator(Some("Falando (push-to-talk)")),
            Some(PttIndicator {
                color: theme::SPEAKING,
                text_color: theme::SPEAKING,
                label: "PTT · Falando".to_owned(),
                tooltip: "Falando (push-to-talk)".to_owned(),
                active: true,
            })
        );
        assert_eq!(
            ptt_indicator(Some("Segure F9 para falar")),
            Some(PttIndicator {
                color: theme::INACTIVE_DOT,
                text_color: theme::TEXT_WEAK,
                label: "Segure F9 para falar".to_owned(),
                tooltip: "Segure F9 para falar".to_owned(),
                active: false,
            })
        );
        assert_eq!(
            ptt_indicator(Some("Defina a tecla de push-to-talk nas Configurações")),
            Some(PttIndicator {
                color: theme::STATUS_PENDING,
                text_color: theme::STATUS_PENDING,
                label: "PTT sem tecla definida".to_owned(),
                tooltip: "Defina a tecla de push-to-talk nas Configurações".to_owned(),
                active: false,
            })
        );
    }

    #[test]
    fn footer_identity_tooltip_combines_name_and_status() {
        assert_eq!(
            footer_identity_tooltip("Pedro", "Conectado · Segure F9 para falar"),
            "Pedro\nConectado · Segure F9 para falar"
        );
        assert_eq!(
            footer_identity_tooltip("  ", "Fora de sala"),
            "Fora de sala"
        );
    }

    #[test]
    fn voice_share_view_maps_all_local_share_states() {
        assert_eq!(
            voice_share_view(LocalShare::Idle),
            VoiceShareView {
                status_label: "Voz conectada",
                tooltip: "Transmitir tela",
                enabled: true,
                active: false,
                click_action: Some(UserAction::OpenSharePicker),
            }
        );
        assert_eq!(
            voice_share_view(LocalShare::Starting),
            VoiceShareView {
                status_label: "Iniciando…",
                tooltip: "Iniciando transmissão...",
                enabled: false,
                active: false,
                click_action: None,
            }
        );
        assert_eq!(
            voice_share_view(LocalShare::Active),
            VoiceShareView {
                status_label: "Transmitindo",
                tooltip: "Parar transmissão",
                enabled: true,
                active: true,
                click_action: Some(UserAction::StopShare),
            }
        );
    }
}
