//! System tray icon and menu on Windows via `zenha_core::win_platform::tray`.

use std::fmt;
#[cfg(windows)]
use std::sync::Arc;

#[cfg(windows)]
use eframe::egui;
#[cfg(windows)]
use zenha_core::win_platform::tray::{WinTray, WinTrayEvent, WinTrayVoiceState};

use crate::state::TrayVoiceState;
use crate::views::webhook_summary::Summary;

#[cfg(any(windows, test))]
const ICON_SIZE: u32 = 32;

#[derive(Clone, PartialEq, Eq)]
pub enum NotificationAction {
    OpenSteam { url: String, command: String },
    OpenLobby { url: String },
}

impl fmt::Debug for NotificationAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OpenSteam { .. } => f.write_str("OpenSteam { .. }"),
            Self::OpenLobby { .. } => f.write_str("OpenLobby { .. }"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayNotification {
    pub title: String,
    pub text: String,
    pub action: NotificationAction,
}

pub fn gc_notification(summary: &Summary) -> TrayNotification {
    match summary {
        Summary::Match {
            teams,
            map,
            connect,
        } => {
            let title = match map.as_deref().map(str::trim).filter(|m| !m.is_empty()) {
                Some(map) => format!("Partida pronta: {map}"),
                None => "Partida pronta".to_owned(),
            };
            let text = format!(
                "{} vs {}. Clique para conectar; o comando connect também é copiado.",
                teams[0], teams[1]
            );
            TrayNotification {
                title,
                text,
                action: NotificationAction::OpenSteam {
                    url: connect.url.clone(),
                    command: connect.command.clone(),
                },
            }
        }
        Summary::Lobby { nick, url } => {
            let text = match nick.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
                Some(nick) => format!("{nick} abriu uma lobby. Clique para abrir no navegador."),
                None => "Nova lobby. Clique para abrir no navegador.".to_owned(),
            };
            TrayNotification {
                title: "Lobby da Gamers Club".to_owned(),
                text,
                action: NotificationAction::OpenLobby { url: url.clone() },
            }
        }
    }
}

pub fn tray_tooltip(state: Option<&TrayVoiceState>) -> String {
    let Some(state) = state else {
        return crate::APP_NAME.to_owned();
    };
    let room = state.room_title.trim();
    let base = if room.is_empty() {
        crate::APP_NAME.to_owned()
    } else {
        format!("{} — {room}", crate::APP_NAME)
    };
    if state.deafened {
        format!("{base} (fone desligado)")
    } else if state.muted {
        format!("{base} (microfone desligado)")
    } else {
        base
    }
}

#[cfg(windows)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    Open,
    ToggleMute,
    ToggleDeafen,
    NotificationClicked,
    Quit,
}

#[cfg(windows)]
pub struct Tray {
    inner: WinTray,
    applied_voice: Option<Option<TrayVoiceState>>,
}

#[cfg(windows)]
impl Tray {
    pub fn new(ctx: &egui::Context) -> Option<Self> {
        let rgba = match icon_rgba(ICON_SIZE) {
            Ok(rgba) => rgba,
            Err(err) => {
                tracing::warn!(%err, "could not decode tray icon image");
                return None;
            }
        };
        let muted_rgba = with_muted_badge(&rgba, ICON_SIZE);
        let ctx = ctx.clone();
        let wake = Arc::new(move || ctx.request_repaint());
        let inner = match WinTray::new(rgba, muted_rgba, ICON_SIZE, crate::APP_NAME, wake) {
            Ok(tray) => tray,
            Err(err) => {
                tracing::warn!(%err, "could not create tray icon");
                return None;
            }
        };
        Some(Self {
            inner,
            applied_voice: Some(None),
        })
    }

    pub fn actions(&mut self) -> Vec<TrayAction> {
        let mut out = Vec::new();
        for event in self.inner.drain_events() {
            let action = match event {
                WinTrayEvent::Open => TrayAction::Open,
                WinTrayEvent::ToggleMute => {
                    self.applied_voice = None;
                    TrayAction::ToggleMute
                }
                WinTrayEvent::ToggleDeafen => {
                    self.applied_voice = None;
                    TrayAction::ToggleDeafen
                }
                WinTrayEvent::NotificationClicked => TrayAction::NotificationClicked,
                WinTrayEvent::Quit => TrayAction::Quit,
            };
            out.push(action);
        }
        out
    }

    pub fn sync_state(&mut self, state: Option<TrayVoiceState>) {
        if self.applied_voice == Some(state.clone()) {
            return;
        }
        let tooltip = tray_tooltip(state.as_ref());
        let voice = state.as_ref().map(|s| WinTrayVoiceState {
            muted: s.muted,
            deafened: s.deafened,
        });
        self.inner.set_voice_state(voice, &tooltip);
        self.applied_voice = Some(state);
    }

    pub fn notify(&self, title: &str, text: &str) {
        self.inner.notify(title, text);
    }
}

#[cfg(any(windows, test))]
fn icon_rgba(size: u32) -> Result<Vec<u8>, image::ImageError> {
    let icon = image::load_from_memory(crate::theme::APP_ICON_PNG)?;
    Ok(icon
        .resize_exact(size, size, image::imageops::FilterType::Lanczos3)
        .into_rgba8()
        .into_raw())
}

#[cfg(any(windows, test))]
fn with_muted_badge(base: &[u8], size: u32) -> Vec<u8> {
    const RED: [f32; 3] = [235.0, 64.0, 64.0];
    let s = size as f32;
    let radius = s * 0.24;
    let gap = s * 0.06;
    let c = s - radius - 0.5;
    let half = radius * 0.55;
    let (ax, ay, bx, by) = (c - half, c - half, c + half, c + half);
    let width = (s * 0.06).max(1.0);
    let mut out = base.to_vec();
    for y in 0..size {
        for x in 0..size {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let d = ((px - c).powi(2) + (py - c).powi(2)).sqrt();
            let cut = (radius + gap + 0.5 - d).clamp(0.0, 1.0);
            if cut <= 0.0 {
                continue;
            }
            let i = ((y * size + x) * 4) as usize;
            let fill = (radius + 0.5 - d).clamp(0.0, 1.0);
            let t = (((px - ax) * (bx - ax) + (py - ay) * (by - ay))
                / ((bx - ax).powi(2) + (by - ay).powi(2)))
            .clamp(0.0, 1.0);
            let line_d =
                ((px - ax - t * (bx - ax)).powi(2) + (py - ay - t * (by - ay)).powi(2)).sqrt();
            let slash = (width / 2.0 + 0.5 - line_d).clamp(0.0, 1.0) * fill;
            let base_a = f32::from(out[i + 3]) * (1.0 - cut);
            let alpha = fill * 255.0 + base_a * (1.0 - fill);
            for k in 0..3 {
                let badge = RED[k] * (1.0 - slash) + 255.0 * slash;
                let mixed = if alpha > 0.0 {
                    (badge * fill * 255.0 + f32::from(out[i + k]) * base_a * (1.0 - fill)) / alpha
                } else {
                    0.0
                };
                out[i + k] = mixed.round().clamp(0.0, 255.0) as u8;
            }
            out[i + 3] = alpha.round().clamp(0.0, 255.0) as u8;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_rgba_decodes_app_icon_with_transparent_corners() {
        let rgba = icon_rgba(ICON_SIZE).expect("decode icon");
        assert_eq!(rgba.len(), (ICON_SIZE * ICON_SIZE * 4) as usize);
        assert_eq!(rgba[3], 0);
        assert!(rgba.as_chunks::<4>().0.iter().any(|px| px[3] == 255));
    }

    #[test]
    fn muted_badge_paints_a_red_dot_in_the_corner_and_keeps_the_rest() {
        let base = icon_rgba(ICON_SIZE).expect("decode icon");
        let muted = with_muted_badge(&base, ICON_SIZE);
        let px = |rgba: &[u8], x: u32, y: u32| {
            let i = ((y * ICON_SIZE + x) * 4) as usize;
            [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
        };
        let edge = px(&muted, 29, 24);
        assert_eq!(edge[3], 255);
        assert!(edge[0] > 200 && edge[1] < 100 && edge[2] < 100, "{edge:?}");
        let middle = px(&muted, 24, 24);
        assert!(
            middle[0] > 200 && middle[1] > 200 && middle[2] > 200,
            "{middle:?}"
        );
        assert_eq!(px(&muted, 8, 8), px(&base, 8, 8));
        assert_eq!(px(&muted, 0, 0), px(&base, 0, 0));
    }

    #[test]
    fn gc_notification_formats_match_with_and_without_map() {
        use crate::views::links::ConnectCommand;

        let base_connect = ConnectCommand {
            command: "connect 203.159.80.65:27059;password GC5053".to_owned(),
            url: "steam://connect/203.159.80.65:27059/GC5053".to_owned(),
        };

        let with_map = Summary::Match {
            teams: ["Time Alpha".to_owned(), "Time Beta".to_owned()],
            map: Some("de_mirage".to_owned()),
            connect: base_connect.clone(),
        };
        assert_eq!(
            gc_notification(&with_map),
            TrayNotification {
                title: "Partida pronta: de_mirage".to_owned(),
                text: "Time Alpha vs Time Beta. Clique para conectar; o comando connect também é copiado."
                    .to_owned(),
                action: NotificationAction::OpenSteam {
                    url: base_connect.url.clone(),
                    command: base_connect.command.clone(),
                },
            }
        );

        let without_map = Summary::Match {
            teams: ["Time Alpha".to_owned(), "Time Beta".to_owned()],
            map: None,
            connect: base_connect.clone(),
        };
        assert_eq!(
            gc_notification(&without_map),
            TrayNotification {
                title: "Partida pronta".to_owned(),
                text: "Time Alpha vs Time Beta. Clique para conectar; o comando connect também é copiado."
                    .to_owned(),
                action: NotificationAction::OpenSteam {
                    url: base_connect.url,
                    command: base_connect.command,
                },
            }
        );
    }

    #[test]
    fn gc_notification_formats_lobby_with_and_without_nick() {
        let with_nick = Summary::Lobby {
            nick: Some("KLG".to_owned()),
            url: "https://gamersclub.com.br/j/89323704/bc3d".to_owned(),
        };
        assert_eq!(
            gc_notification(&with_nick),
            TrayNotification {
                title: "Lobby da Gamers Club".to_owned(),
                text: "KLG abriu uma lobby. Clique para abrir no navegador.".to_owned(),
                action: NotificationAction::OpenLobby {
                    url: "https://gamersclub.com.br/j/89323704/bc3d".to_owned(),
                },
            }
        );

        let without_nick = Summary::Lobby {
            nick: None,
            url: "https://gamersclub.com.br/j/89323704/bc3d".to_owned(),
        };
        assert_eq!(
            gc_notification(&without_nick),
            TrayNotification {
                title: "Lobby da Gamers Club".to_owned(),
                text: "Nova lobby. Clique para abrir no navegador.".to_owned(),
                action: NotificationAction::OpenLobby {
                    url: "https://gamersclub.com.br/j/89323704/bc3d".to_owned(),
                },
            }
        );
    }

    #[test]
    fn notification_action_debug_redacts_secrets() {
        let steam = format!(
            "{:?}",
            NotificationAction::OpenSteam {
                url: "steam://connect/1.2.3.4:27015/secretpw".to_owned(),
                command: "connect 1.2.3.4:27015;password secretpw".to_owned(),
            }
        );
        assert!(!steam.contains("secretpw"));

        let lobby = format!(
            "{:?}",
            NotificationAction::OpenLobby {
                url: "https://gamersclub.com.br/j/123/secret".to_owned(),
            }
        );
        assert!(!lobby.contains("secret"));
    }

    #[test]
    fn tray_tooltip_formats_room_and_voice_states() {
        assert_eq!(tray_tooltip(None), "Zenha");
        assert_eq!(
            tray_tooltip(Some(&TrayVoiceState {
                muted: false,
                deafened: false,
                room_title: "Geral".to_owned(),
            })),
            "Zenha — Geral"
        );
        assert_eq!(
            tray_tooltip(Some(&TrayVoiceState {
                muted: true,
                deafened: false,
                room_title: "Geral".to_owned(),
            })),
            "Zenha — Geral (microfone desligado)"
        );
        assert_eq!(
            tray_tooltip(Some(&TrayVoiceState {
                muted: true,
                deafened: true,
                room_title: "Geral".to_owned(),
            })),
            "Zenha — Geral (fone desligado)"
        );
        assert_eq!(
            tray_tooltip(Some(&TrayVoiceState {
                muted: true,
                deafened: true,
                room_title: "   ".to_owned(),
            })),
            "Zenha (fone desligado)"
        );
    }
}
