use eframe::egui::{self, RichText};

use crate::icons;
use crate::platform::hotkeys::{
    HotkeyAction, binding_from_key, binding_from_mouse_button, binding_label, binding_warning,
};
use crate::platform::settings::VoiceMode;
use zenha_protocol::RoomSummary;

use crate::state::{
    AccountState, AdminState, AudioState, HotkeyState, InviteRooms, MicLevelView,
    PersonalHookState, SettingsConfirm, SettingsTab, UpdateCheck, UserAction, invitable_rooms,
};
use crate::theme;

mod admin;
mod audio;
mod devices;
mod gamers_club;
mod hotkeys;
mod mic;
mod people;
mod profile;
#[cfg(test)]
mod tests;
mod webhooks;

use admin::admin_section;
use audio::audio_tab;
use devices::devices_tab;
use gamers_club::gamers_club_section;
use hotkeys::hotkeys_section;
use profile::profile_tab;

const SETTINGS_MODAL_ID: &str = "settings_modal";
const SETTINGS_CONFIRM_MODAL_ID: &str = "settings_confirm_modal";
const WINDOW_MARGIN_X: f32 = 48.0;
const SCROLLBAR_RESERVE: f32 = 24.0;
const MIN_WINDOW_WIDTH: f32 = 320.0;
const MODAL_MAX_WIDTH: f32 = 740.0;
const SIDEBAR_TAB_WIDTH: f32 = 136.0;
const BODY_MIN_HEIGHT: f32 = 220.0;
const BODY_MAX_HEIGHT: f32 = 560.0;
const COMBO_WIDTH: f32 = 340.0;
const INVITE_INPUT_WIDTH: f32 = 220.0;
const SECTION_TOP_GAP: f32 = 14.0;
const SECTION_AFTER_SEP_GAP: f32 = 6.0;
const SECTION_TITLE_GAP: f32 = 10.0;
const GROUP_GAP: f32 = 14.0;
const ROW_GAP: f32 = 8.0;
const CONTROL_GAP: f32 = 4.0;
const HOTKEY_LABEL_WIDTH: f32 = 176.0;
const HOTKEY_BINDING_WIDTH: f32 = 96.0;
const GATE_MIN_DB: i8 = -70;
const GATE_MAX_DB: i8 = -20;
const GATE_DEFAULT_DB: i8 = crate::platform::settings::DEFAULT_NOISE_GATE_DB;
const METER_FLOOR_DB: f32 = -70.0;

pub struct SettingsView<'a> {
    pub tab: SettingsTab,
    pub settings_confirm: Option<SettingsConfirm>,
    pub server_url: &'a str,
    pub name_draft: &'a mut String,
    pub name_error: Option<String>,
    pub can_save_name: bool,
    pub in_room: bool,
    pub mic_muted: bool,
    pub audio: &'a AudioState,
    pub hotkeys: &'a HotkeyState,
    pub close_to_tray: bool,
    pub room_sounds: bool,
    pub update_check: &'a UpdateCheck,
    pub can_start_update: bool,
    pub muted_on_join: bool,
    pub invite_copied: bool,
    pub invite_rooms: &'a InviteRooms,
    pub can_admin: bool,
    pub has_device_secret: bool,
    pub personal_hook: &'a PersonalHookState,
    pub account: &'a mut AccountState,
    pub admin: &'a mut AdminState,
    pub rooms: &'a [RoomSummary],
    pub avatar_identity: &'a str,
    pub avatar_version: Option<&'a str>,
    pub avatar_notice: Option<&'a str>,
}

pub fn show(ctx: &egui::Context, mut view: SettingsView<'_>) -> Vec<UserAction> {
    let mut actions = Vec::new();
    if !view.audio.open {
        return actions;
    }
    let was_capturing = view.hotkeys.capturing.is_some();
    let had_confirm = view.settings_confirm.is_some();
    let screen = ctx.content_rect().size();
    let modal_inner_w =
        (screen.x - WINDOW_MARGIN_X - 32.0).clamp(MIN_WINDOW_WIDTH, MODAL_MAX_WIDTH);
    let sidebar_w = SIDEBAR_TAB_WIDTH.min((modal_inner_w * 0.28).max(112.0));
    let content_w = (modal_inner_w - sidebar_w - 25.0 - SCROLLBAR_RESERVE).max(180.0);
    let body_height = (screen.y - 120.0).clamp(BODY_MIN_HEIGHT, BODY_MAX_HEIGHT);
    let frame = egui::Frame::new()
        .fill(theme::PANEL)
        .stroke(egui::Stroke::new(1.0, theme::BORDER))
        .corner_radius(egui::CornerRadius::same(10))
        .inner_margin(egui::Margin::same(16));
    let modal = egui::Modal::new(egui::Id::unique(SETTINGS_MODAL_ID))
        .backdrop_color(egui::Color32::from_black_alpha(180))
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width(modal_inner_w);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new("Configurações")
                        .font(theme::semibold(16.0))
                        .color(theme::TEXT),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icons::icon_button(ui, 32.0, icons::close, false, "Fechar").clicked()
                        && !had_confirm
                    {
                        actions.push(UserAction::CloseSettings);
                    }
                });
            });
            ui.add_space(6.0);
            ui.separator();
            ui.add_space(8.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                ui.allocate_ui_with_layout(
                    egui::vec2(sidebar_w, body_height),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(sidebar_w);
                        ui.spacing_mut().item_spacing.y = 4.0;
                        for tab in SettingsTab::ALL {
                            if tab_button(ui, tab, view.tab == tab, sidebar_w).clicked()
                                && !had_confirm
                            {
                                actions.push(UserAction::SelectSettingsTab(tab));
                            }
                        }
                    },
                );
                let (sep_rect, _) =
                    ui.allocate_exact_size(egui::vec2(1.0, body_height), egui::Sense::hover());
                ui.painter().vline(
                    sep_rect.center().x,
                    sep_rect.y_range(),
                    ui.visuals().widgets.noninteractive.bg_stroke,
                );
                let right_w = content_w + SCROLLBAR_RESERVE;
                ui.allocate_ui_with_layout(
                    egui::vec2(right_w, body_height),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        ui.set_width(right_w);
                        egui::ScrollArea::vertical()
                            .id_salt(("settings_scroll", view.tab))
                            .max_width(right_w)
                            .max_height(body_height)
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.set_width(content_w);
                                tab_content(ui, &mut view, content_w, &mut actions);
                            });
                    },
                );
            });
        });
    if !had_confirm
        && (modal.backdrop_response.clicked() || (modal.should_close() && !was_capturing))
    {
        actions.push(UserAction::CloseSettings);
    }
    if let Some(confirm) = view.settings_confirm {
        confirm_modal(ctx, confirm, &mut actions);
    }
    actions
}

fn tab_button(ui: &mut egui::Ui, tab: SettingsTab, selected: bool, width: f32) -> egui::Response {
    let fill = if selected {
        theme::CONTROL_HOVER
    } else {
        egui::Color32::TRANSPARENT
    };
    let text_color = if selected {
        theme::TEXT
    } else {
        theme::TEXT_SECONDARY
    };
    ui.scope(|ui| {
        let widgets = &mut ui.visuals_mut().widgets;
        widgets.inactive.weak_bg_fill = fill;
        widgets.inactive.bg_fill = fill;
        widgets.inactive.bg_stroke = egui::Stroke::NONE;
        widgets.hovered.weak_bg_fill = theme::CONTROL_HOVER;
        widgets.hovered.bg_fill = theme::CONTROL_HOVER;
        widgets.hovered.bg_stroke = egui::Stroke::NONE;
        widgets.active.weak_bg_fill = theme::CONTROL_HOVER;
        widgets.active.bg_fill = theme::CONTROL_HOVER;
        let label = RichText::new(tab.label())
            .font(if selected {
                theme::semibold(13.5)
            } else {
                egui::FontId::proportional(13.5)
            })
            .color(text_color);
        ui.add(
            egui::Button::new(label)
                .corner_radius(egui::CornerRadius::same(6))
                .min_size(egui::vec2(width, 32.0)),
        )
        .on_hover_cursor(egui::CursorIcon::PointingHand)
    })
    .inner
}

fn confirm_modal(ctx: &egui::Context, confirm: SettingsConfirm, actions: &mut Vec<UserAction>) {
    let (title, body, confirm_label, danger) = match confirm {
        SettingsConfirm::ChangeServer => (
            "Trocar de servidor?",
            "Você vai sair da sala atual para conectar em outro servidor.",
            "Trocar servidor",
            true,
        ),
        SettingsConfirm::RotateInvite => (
            "Trocar código de convite?",
            "O código atual deixará de funcionar para novos convites. Quem já estiver conectado continua no servidor.",
            "Trocar convite",
            false,
        ),
        SettingsConfirm::RotateRecoveryCode => (
            "Gerar novo código de recuperação?",
            "O código antigo deixará de valer na hora. Guarde o novo código assim que ele aparecer.",
            "Gerar novo código",
            true,
        ),
    };
    let frame = egui::Frame::new()
        .fill(theme::PANEL)
        .stroke(egui::Stroke::new(1.0, theme::BORDER))
        .corner_radius(egui::CornerRadius::same(10))
        .inner_margin(egui::Margin::same(18));
    let modal = egui::Modal::new(egui::Id::unique(SETTINGS_CONFIRM_MODAL_ID))
        .backdrop_color(egui::Color32::from_black_alpha(180))
        .frame(frame)
        .show(ctx, |ui| {
            ui.set_width(360.0);
            ui.label(
                RichText::new(title)
                    .font(theme::semibold(15.0))
                    .color(theme::TEXT),
            );
            ui.add_space(6.0);
            ui.add(egui::Label::new(RichText::new(body).color(theme::TEXT_SECONDARY)).wrap());
            ui.add_space(16.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let confirmed = if danger {
                    theme::danger_button(ui, confirm_label)
                } else {
                    theme::accent_button_ui(ui, confirm_label)
                };
                if confirmed.clicked() {
                    actions.push(UserAction::ConfirmSettingsAction);
                }
                if ui.button("Cancelar").clicked() {
                    actions.push(UserAction::CancelSettingsConfirm);
                }
            });
        });
    if modal.should_close() {
        actions.push(UserAction::CancelSettingsConfirm);
    }
}

fn section_heading(ui: &mut egui::Ui, title: &str, with_separator: bool) {
    if with_separator {
        ui.add_space(SECTION_TOP_GAP);
        ui.separator();
        ui.add_space(SECTION_AFTER_SEP_GAP);
    }
    ui.heading(title);
    ui.add_space(SECTION_TITLE_GAP);
}

fn tab_content(
    ui: &mut egui::Ui,
    view: &mut SettingsView<'_>,
    content_w: f32,
    actions: &mut Vec<UserAction>,
) {
    match view.tab {
        SettingsTab::Audio => audio_tab(ui, view, content_w, actions),
        SettingsTab::Hotkeys => {
            section_heading(ui, "Atalhos globais", false);
            ui.small("Funcionam com o app minimizado e com um jogo em foco.");
            ui.add_space(ROW_GAP);
            hotkeys_section(ui, view.audio.voice_mode, view.hotkeys, actions);
        }
        SettingsTab::Profile => profile_tab(ui, view, actions),
        SettingsTab::Devices => devices_tab(ui, view, actions),
        SettingsTab::General => general_tab(ui, view, actions),
        SettingsTab::Integrations => {
            gamers_club_section(ui, view.can_admin, view.personal_hook, actions);
        }
        SettingsTab::Server => server_tab(ui, view, actions),
    }
}

fn help_text(ui: &mut egui::Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).size(12.0).color(theme::TEXT_WEAK)).wrap());
}

fn checkbox_with_help(ui: &mut egui::Ui, value: &mut bool, label: &str, help: &str) -> bool {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let changed = ui.checkbox(value, label).changed();
        let indent = ui.spacing().icon_width + ui.spacing().icon_spacing;
        egui::Frame::new()
            .inner_margin(egui::Margin {
                left: indent as i8,
                ..egui::Margin::ZERO
            })
            .show(ui, |ui| help_text(ui, help));
        changed
    })
    .inner
}

fn general_tab(ui: &mut egui::Ui, view: &SettingsView<'_>, actions: &mut Vec<UserAction>) {
    let mut close = view.close_to_tray;
    if ui
        .checkbox(
            &mut close,
            "Fechar para a bandeja (o app continua na chamada)",
        )
        .changed()
    {
        actions.push(UserAction::SetCloseToTray(close));
    }
    ui.add_space(CONTROL_GAP);
    let mut muted_on_join = view.muted_on_join;
    if ui
        .checkbox(&mut muted_on_join, "Entrar com o microfone desligado")
        .changed()
    {
        actions.push(UserAction::SetMutedOnJoin(muted_on_join));
    }
    ui.add_space(CONTROL_GAP);
    let mut room_sounds = view.room_sounds;
    if ui
        .checkbox(&mut room_sounds, "Sons de entrada e saída")
        .changed()
    {
        actions.push(UserAction::SetRoomSounds(room_sounds));
    }
    update_section(ui, view, actions);
}

fn update_section(ui: &mut egui::Ui, view: &SettingsView<'_>, actions: &mut Vec<UserAction>) {
    section_heading(ui, "Atualizações", true);
    ui.label(concat!("Versão instalada: ", env!("CARGO_PKG_VERSION")));
    ui.add_space(ROW_GAP);
    let checking = *view.update_check == UpdateCheck::Checking;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = ROW_GAP;
        let check = egui::Button::new("Verificar atualizações");
        if ui.add_enabled(!checking, check).clicked() {
            actions.push(UserAction::CheckForUpdates);
        }
        if view.can_start_update && theme::accent_button_ui(ui, "Atualizar").clicked() {
            actions.extend([UserAction::CloseSettings, UserAction::StartUpdate]);
        }
    });
    let (text, color) = match view.update_check {
        UpdateCheck::Idle => return,
        UpdateCheck::Checking => ("Verificando…".to_owned(), theme::TEXT_SECONDARY),
        UpdateCheck::UpToDate => (
            "Você já está na versão mais recente.".to_owned(),
            theme::TEXT_SECONDARY,
        ),
        UpdateCheck::Found(version) => (
            format!("Nova versão {version} disponível."),
            theme::ACCENT_TEXT,
        ),
        UpdateCheck::Failed => (
            "Não foi possível verificar agora. Tente de novo daqui a alguns minutos.".to_owned(),
            theme::ERROR,
        ),
    };
    ui.add_space(CONTROL_GAP);
    ui.add(egui::Label::new(RichText::new(text).small().color(color)).wrap());
}

fn server_tab(ui: &mut egui::Ui, view: &mut SettingsView<'_>, actions: &mut Vec<UserAction>) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("Servidor:").color(theme::TEXT_SECONDARY));
        ui.label(view.server_url.trim());
    });
    ui.add_space(ROW_GAP);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = ROW_GAP;
        let copy = egui::Button::new("Copiar link de convite");
        if ui.add_enabled(!view.invite_rooms.creating, copy).clicked() {
            actions.push(UserAction::CopyInviteLink);
        }
        if ui.button("Trocar servidor").clicked() {
            actions.push(UserAction::RequestChangeServer);
        }
    });
    invite_rooms_controls(ui, view.invite_rooms, view.rooms, actions);
    if view.invite_copied {
        ui.add_space(CONTROL_GAP);
        ui.small(RichText::new("Link copiado.").color(theme::ACCENT_TEXT));
    }

    admin_section(ui, view.admin, view.rooms, actions);
}

fn invite_rooms_controls(
    ui: &mut egui::Ui,
    invite: &InviteRooms,
    rooms: &[RoomSummary],
    actions: &mut Vec<UserAction>,
) {
    let rooms = invitable_rooms(rooms);
    if rooms.is_empty() {
        return;
    }
    ui.add_space(ROW_GAP);
    ui.label(RichText::new("Incluir salas privadas no convite").color(theme::TEXT_SECONDARY));
    for room in rooms {
        let mut selected = invite.selected.contains(&room.name);
        let toggle = egui::Checkbox::new(&mut selected, room.display_title());
        if ui.add_enabled(!invite.creating, toggle).changed() {
            actions.push(UserAction::ToggleInviteRoom(room.name.clone()));
        }
    }
    ui.small(
        RichText::new(
            "Quem entrar com o link vira membro das salas marcadas, sem precisar da senha. \
             Vale por 7 dias ou até a senha da sala mudar.",
        )
        .color(theme::TEXT_SECONDARY),
    );
    if let Some(error) = &invite.error {
        ui.add_space(CONTROL_GAP);
        ui.small(RichText::new(error).color(theme::ERROR));
    }
}
