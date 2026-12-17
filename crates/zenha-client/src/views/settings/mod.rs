use std::time::{Duration, Instant};

use eframe::egui::{self, RichText};

use crate::icons;
use crate::platform::hotkeys::{
    HotkeyAction, binding_from_key, binding_from_mouse_button, binding_label, binding_warning,
};
use crate::platform::settings::{NoiseMode, VoiceMode};
use zenha_protocol::{MAX_RECOVERY_CODE_INPUT_LEN, RoomSummary};

use crate::state::{
    AccountState, AdminState, AudioState, DEFAULT_DEVICE_LABEL, HotkeyState, MicLevelView,
    PersonalHookState, SettingsConfirm, SettingsTab, UserAction,
};
use crate::theme;
use crate::ui_model::AudioDeviceView;

mod admin;
mod gamers_club;
mod hotkeys;
mod mic;
mod people;
mod webhooks;

use admin::admin_section;
use gamers_club::gamers_club_section;
use hotkeys::hotkeys_section;
use mic::{gate_toggle, sensitivity_control};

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
const FIELD_PAIR_MIN_WIDTH: f32 = 420.0;
const FIELD_PAIR_GAP: f32 = 12.0;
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
const AVATAR_PREVIEW_SIZE: f32 = 48.0;
const METER_FLOOR_DB: f32 = -70.0;
const REFRESH_FEEDBACK_DURATION: Duration = Duration::from_secs(2);
const REFRESH_TIMEOUT_DURATION: Duration = Duration::from_millis(1500);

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
    pub muted_on_join: bool,
    pub invite_copied: bool,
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
        SettingsTab::General => general_tab(ui, view, actions),
        SettingsTab::Integrations => {
            gamers_club_section(ui, view.can_admin, view.personal_hook, actions);
        }
        SettingsTab::Server => server_tab(ui, view, actions),
    }
}

#[derive(Clone, Copy)]
struct RefreshFeedback {
    baseline_seq: u64,
    clicked_at: Instant,
    completed_at: Option<Instant>,
}

fn audio_tab(
    ui: &mut egui::Ui,
    view: &SettingsView<'_>,
    content_w: f32,
    actions: &mut Vec<UserAction>,
) {
    let audio = view.audio;
    field_pair(
        ui,
        content_w,
        actions,
        |ui, width, actions| {
            ui.label("Microfone");
            ui.add_space(CONTROL_GAP);
            let missing = audio.is_input_missing();
            device_combo(
                ui,
                "input_device",
                &audio.input_label(),
                missing,
                width,
                &audio.inputs,
                audio.input.as_deref(),
                UserAction::SelectInputDevice,
                actions,
            );
            if missing {
                missing_device_text(
                    ui,
                    "Microfone salvo não encontrado; usando o padrão do sistema.",
                );
            }
        },
        |ui, width, actions| {
            ui.label("Saída de áudio");
            ui.add_space(CONTROL_GAP);
            let missing = audio.is_output_missing();
            device_combo(
                ui,
                "output_device",
                &audio.output_label(),
                missing,
                width,
                &audio.outputs,
                audio.output.as_deref(),
                UserAction::SelectOutputDevice,
                actions,
            );
            if missing {
                missing_device_text(
                    ui,
                    "Saída salva não encontrada; usando o padrão do sistema.",
                );
            }
        },
    );
    ui.add_space(ROW_GAP);
    refresh_devices_row(ui, audio, actions);
    ui.add_space(GROUP_GAP);

    let processing = audio.noise != NoiseMode::Off;
    if processing {
        sensitivity_control(ui, audio, view.in_room, view.mic_muted, actions);
        ui.add_space(GROUP_GAP);
    }

    field_pair(
        ui,
        content_w,
        actions,
        |ui, width, actions| {
            ui.label("Modo de voz");
            ui.add_space(CONTROL_GAP);
            egui::ComboBox::from_id_salt("voice_mode")
                .selected_text(audio.voice_mode.label())
                .width(width)
                .truncate()
                .show_ui(ui, |ui| {
                    for mode in VoiceMode::ALL {
                        if ui
                            .selectable_label(audio.voice_mode == mode, mode.label())
                            .clicked()
                        {
                            actions.push(UserAction::SelectVoiceMode(mode));
                        }
                    }
                });
        },
        |ui, width, actions| {
            ui.label("Supressão de ruído");
            ui.add_space(CONTROL_GAP);
            egui::ComboBox::from_id_salt("noise_mode")
                .selected_text(audio.noise.label())
                .width(width)
                .truncate()
                .show_ui(ui, |ui| {
                    for mode in NoiseMode::ALL {
                        if ui
                            .selectable_label(audio.noise == mode, mode.label())
                            .clicked()
                        {
                            actions.push(UserAction::SelectNoiseMode(mode));
                        }
                    }
                });
        },
    );
    ui.add_space(CONTROL_GAP);
    help_text(
        ui,
        match audio.noise {
            NoiseMode::Enhanced => {
                "Reforçada (padrão): remove teclado, ruído de fundo e parte de vozes distantes."
            }
            NoiseMode::Reduced => "Reduzida: supressão mais leve, usa menos processador.",
            NoiseMode::Off => "Desligada: envia o som do microfone sem supressão de ruído.",
        },
    );
    if !processing {
        return;
    }
    ui.add_space(GROUP_GAP);
    gate_toggle(ui, audio, actions);
    ui.add_space(ROW_GAP);
    let mut echo = audio.echo_cancellation;
    if checkbox_with_help(
        ui,
        &mut echo,
        "Cancelamento de eco",
        "Ligue se você usa caixa de som. Com fone não precisa.",
    ) {
        actions.push(UserAction::SetEchoCancellation(echo));
    }
}

/// Two fields side by side, or stacked when the content is too narrow for both.
fn field_pair(
    ui: &mut egui::Ui,
    content_w: f32,
    actions: &mut Vec<UserAction>,
    left: impl FnOnce(&mut egui::Ui, f32, &mut Vec<UserAction>),
    right: impl FnOnce(&mut egui::Ui, f32, &mut Vec<UserAction>),
) {
    if content_w < FIELD_PAIR_MIN_WIDTH {
        left(ui, content_w, actions);
        ui.add_space(GROUP_GAP);
        right(ui, content_w, actions);
        return;
    }
    let width = (content_w - FIELD_PAIR_GAP) / 2.0;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = FIELD_PAIR_GAP;
        ui.vertical(|ui| {
            ui.set_width(width);
            left(ui, width, actions);
        });
        ui.vertical(|ui| {
            ui.set_width(width);
            right(ui, width, actions);
        });
    });
}

fn missing_device_text(ui: &mut egui::Ui, text: &str) {
    ui.add_space(CONTROL_GAP);
    ui.small(RichText::new(text).color(theme::STATUS_PENDING));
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

fn refresh_devices_row(ui: &mut egui::Ui, audio: &AudioState, actions: &mut Vec<UserAction>) {
    let feedback_id = ui.make_persistent_id("audio_refresh_feedback");
    let mut feedback = ui
        .ctx()
        .data(|d| d.get_temp::<RefreshFeedback>(feedback_id));
    if let Some(fb) = &mut feedback {
        let finished_refresh =
            !audio.devices_refreshing && audio.devices_refresh_seq != fb.baseline_seq;
        let timed_out =
            audio.devices_refreshing && fb.clicked_at.elapsed() >= REFRESH_TIMEOUT_DURATION;
        if (finished_refresh || timed_out) && fb.completed_at.is_none() {
            fb.completed_at = Some(Instant::now());
        }
        ui.ctx().data_mut(|d| d.insert_temp(feedback_id, *fb));
    }
    let waiting = audio.devices_refreshing
        && feedback.is_none_or(|fb| fb.clicked_at.elapsed() < REFRESH_TIMEOUT_DURATION);

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = ROW_GAP;
        if ui
            .add_enabled(!waiting, egui::Button::new("Atualizar lista"))
            .clicked()
        {
            actions.push(UserAction::RefreshAudioDevices);
            ui.ctx().data_mut(|d| {
                d.insert_temp(
                    feedback_id,
                    RefreshFeedback {
                        baseline_seq: audio.devices_refresh_seq,
                        clicked_at: Instant::now(),
                        completed_at: None,
                    },
                );
            });
            ui.ctx().request_repaint_after(REFRESH_TIMEOUT_DURATION);
        }
        if waiting {
            ui.spinner();
            ui.small("Atualizando…");
            ui.ctx().request_repaint_after(Duration::from_millis(100));
        } else if let Some(done_at) = feedback.and_then(|fb| fb.completed_at) {
            let elapsed = done_at.elapsed();
            if elapsed < REFRESH_FEEDBACK_DURATION {
                ui.small(RichText::new("Lista atualizada.").color(theme::ACCENT_TEXT));
                ui.ctx()
                    .request_repaint_after(REFRESH_FEEDBACK_DURATION - elapsed);
            }
        }
    });
}

fn profile_tab(ui: &mut egui::Ui, view: &mut SettingsView<'_>, actions: &mut Vec<UserAction>) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("Nome:").color(theme::TEXT_SECONDARY));
        let response = ui.add(egui::TextEdit::singleline(view.name_draft).desired_width(200.0));
        let enter = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let save = ui.add_enabled(view.can_save_name, egui::Button::new("Salvar nome"));
        if view.can_save_name && (save.clicked() || enter) {
            actions.push(UserAction::SaveDisplayName);
        }
    });
    if let Some(error) = &view.name_error {
        ui.small(RichText::new(error).color(theme::ERROR));
    }
    ui.add_space(ROW_GAP);
    avatar_row(ui, view, actions);
    account_section(
        ui,
        view.can_admin,
        view.has_device_secret,
        view.account,
        actions,
    );
}

fn account_section(
    ui: &mut egui::Ui,
    can_use: bool,
    has_device_secret: bool,
    account: &mut AccountState,
    actions: &mut Vec<UserAction>,
) {
    section_heading(ui, "Conta", true);
    if !can_use {
        ui.weak("Entre em um servidor para gerenciar sua conta.");
        return;
    }
    let status = if has_device_secret {
        "Este PC está vinculado à sua conta."
    } else {
        "Este PC ainda não está vinculado a uma conta."
    };
    ui.label(RichText::new(status).color(theme::TEXT_SECONDARY));
    ui.add_space(ROW_GAP);

    ui.label("Usar código de recuperação");
    ui.add_space(CONTROL_GAP);
    let rec_resp = ui.add_enabled(
        !account.busy,
        egui::TextEdit::singleline(&mut account.recovery_input)
            .char_limit(MAX_RECOVERY_CODE_INPUT_LEN)
            .desired_width(COMBO_WIDTH)
            .hint_text("XXXXX-XXXXX-XXXXX-XXXXX"),
    );
    let enter = rec_resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    ui.add_space(CONTROL_GAP);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = ROW_GAP;
        let can_submit = !account.busy && !account.recovery_input.trim().is_empty();
        if ui
            .add_enabled(can_submit, egui::Button::new("Usar código de recuperação"))
            .clicked()
            || (can_submit && enter)
        {
            actions.push(UserAction::SubmitRecoveryCode);
        }
        if account.busy {
            ui.spinner();
        }
    });

    ui.add_space(GROUP_GAP);
    let rotate_btn = ui.add_enabled(
        has_device_secret && !account.busy,
        egui::Button::new("Gerar novo código"),
    );
    if rotate_btn.clicked() {
        actions.push(UserAction::RequestRotateRecoveryCode);
    }
    ui.add_space(CONTROL_GAP);
    ui.small(
        RichText::new("Ao gerar um novo código, o anterior deixa de valer imediatamente.")
            .color(theme::TEXT_WEAK),
    );

    let message = match (&account.error, &account.notice) {
        (Some(error), _) => Some((theme::ERROR, error)),
        (None, Some(notice)) => Some((theme::ACCENT_TEXT, notice)),
        (None, None) => None,
    };
    if let Some((color, text)) = message {
        ui.add_space(ROW_GAP);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = ROW_GAP;
            if ui.small_button("Fechar").clicked() {
                actions.push(UserAction::DismissAccountNotice);
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add(egui::Label::new(RichText::new(text).color(color)).wrap());
            });
        });
    }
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
}

fn server_tab(ui: &mut egui::Ui, view: &mut SettingsView<'_>, actions: &mut Vec<UserAction>) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("Servidor:").color(theme::TEXT_SECONDARY));
        ui.label(view.server_url.trim());
    });
    ui.add_space(ROW_GAP);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = ROW_GAP;
        if ui.button("Copiar link de convite").clicked() {
            actions.push(UserAction::CopyInviteLink);
        }
        if ui.button("Trocar servidor").clicked() {
            actions.push(UserAction::RequestChangeServer);
        }
    });
    if view.invite_copied {
        ui.add_space(CONTROL_GAP);
        ui.small(RichText::new("Link copiado.").color(theme::ACCENT_TEXT));
    }

    admin_section(ui, view.can_admin, view.admin, view.rooms, actions);
}

fn can_remove_avatar(version: Option<&str>) -> bool {
    version.is_some()
}

fn avatar_row(ui: &mut egui::Ui, view: &SettingsView<'_>, actions: &mut Vec<UserAction>) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = ROW_GAP;
        ui.label(RichText::new("Foto:").color(theme::TEXT_SECONDARY));
        theme::avatar(
            ui,
            AVATAR_PREVIEW_SIZE,
            view.avatar_identity,
            view.name_draft.as_str(),
            view.avatar_version,
        );
        if ui.button("Escolher foto").clicked() {
            actions.push(UserAction::PickAvatar);
        }
        let remove = ui.add_enabled(
            can_remove_avatar(view.avatar_version),
            egui::Button::new("Remover foto"),
        );
        if remove.clicked() {
            actions.push(UserAction::RemoveAvatar);
        }
    });
    if let Some(notice) = view.avatar_notice {
        ui.small(RichText::new(notice).color(theme::ERROR));
    }
}

#[expect(
    clippy::too_many_arguments,
    reason = "egui view helper needs combo metadata, device slice, and action sink"
)]
fn device_combo(
    ui: &mut egui::Ui,
    id_salt: &str,
    selected_text: &str,
    missing: bool,
    width: f32,
    devices: &[AudioDeviceView],
    selected: Option<&str>,
    choose: fn(Option<String>) -> UserAction,
    actions: &mut Vec<UserAction>,
) {
    let selected_rich = if missing {
        RichText::new(selected_text).color(theme::STATUS_PENDING)
    } else {
        RichText::new(selected_text)
    };
    egui::ComboBox::from_id_salt(id_salt)
        .selected_text(selected_rich)
        .width(width)
        .truncate()
        .show_ui(ui, |ui| {
            if ui
                .selectable_label(selected.is_none(), DEFAULT_DEVICE_LABEL)
                .clicked()
            {
                actions.push(choose(None));
            }
            for device in devices {
                let is_selected = selected == Some(device.id.as_str());
                if ui
                    .selectable_label(is_selected, device.name.as_str())
                    .clicked()
                {
                    actions.push(choose(Some(device.id.clone())));
                }
            }
        });
}

#[cfg(test)]
mod tests {
    use super::mic::{
        MicMeterView, gate_db_at, meter_fraction, mic_meter_view, step_gate_db, threshold_marker_x,
    };
    use super::*;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    #[test]
    fn remove_avatar_is_enabled_only_with_a_photo() {
        assert!(!can_remove_avatar(None));
        assert!(can_remove_avatar(Some("0123456789abcdef")));
    }

    #[test]
    fn meter_maps_minus_70_to_0_db_onto_the_bar() {
        assert_eq!(meter_fraction(-100), 0.0);
        assert_eq!(meter_fraction(-70), 0.0);
        assert!((meter_fraction(-35) - 0.5).abs() < 1e-6);
        assert_eq!(meter_fraction(0), 1.0);
    }

    #[test]
    fn mic_meter_view_selects_message_or_level_by_room_and_mute_state() {
        let level = MicLevelView {
            level_db: -35,
            gate_open: true,
        };
        assert_eq!(
            mic_meter_view(false, false, None),
            MicMeterView::Message("Entre em uma sala para ver o nível do microfone.")
        );
        assert_eq!(
            mic_meter_view(false, true, Some(level)),
            MicMeterView::Message("Entre em uma sala para ver o nível do microfone.")
        );
        assert_eq!(
            mic_meter_view(true, true, None),
            MicMeterView::Message("Microfone desligado.")
        );
        assert_eq!(
            mic_meter_view(true, true, Some(level)),
            MicMeterView::Message("Microfone desligado.")
        );
        assert_eq!(
            mic_meter_view(true, false, None),
            MicMeterView::Message("Aguardando sinal do microfone…")
        );
        assert_eq!(
            mic_meter_view(true, false, Some(level)),
            MicMeterView::Level(level)
        );
    }

    #[test]
    fn threshold_marker_x_maps_gate_db_onto_meter_bar() {
        let rect = egui::Rect::from_min_size(egui::pos2(100.0, 10.0), egui::vec2(240.0, 20.0));
        assert!((threshold_marker_x(rect, -70) - 102.0).abs() < 1e-3);
        assert!((threshold_marker_x(rect, -35) - 220.0).abs() < 1e-3);
        assert!((threshold_marker_x(rect, 0) - 338.0).abs() < 1e-3);
    }

    #[test]
    fn pointer_and_marker_share_one_scale_within_the_gate_limits() {
        let rect = egui::Rect::from_min_size(egui::pos2(100.0, 10.0), egui::vec2(240.0, 20.0));
        for db in GATE_MIN_DB + 1..=GATE_MAX_DB {
            assert_eq!(gate_db_at(rect, threshold_marker_x(rect, db)), db);
        }
        assert_eq!(gate_db_at(rect, 0.0), GATE_MIN_DB);
        assert_eq!(gate_db_at(rect, 1000.0), GATE_MAX_DB);
        assert_eq!(gate_db_at(egui::Rect::ZERO, 10.0), GATE_MIN_DB);
    }

    #[test]
    fn keyboard_steps_stay_within_the_gate_limits() {
        assert_eq!(step_gate_db(-45, 1), -44);
        assert_eq!(step_gate_db(-45, -2), -47);
        assert_eq!(step_gate_db(GATE_MAX_DB, 1), GATE_MAX_DB);
        assert_eq!(step_gate_db(GATE_MIN_DB, -1), GATE_MIN_DB);
    }

    struct AudioHarness {
        account: AccountState,
        audio: AudioState,
        hotkeys: HotkeyState,
        personal_hook: PersonalHookState,
        admin: AdminState,
        name_draft: String,
        actions: Vec<UserAction>,
    }

    fn audio_harness(size: egui::Vec2, audio: AudioState) -> Harness<'static, AudioHarness> {
        let mut harness = Harness::builder()
            .with_size(size)
            .with_accessibility_check(false)
            .with_context_setup(theme::install)
            .build_ui_state(
                |ui, state: &mut AudioHarness| {
                    let actions = show(
                        ui.ctx(),
                        SettingsView {
                            tab: SettingsTab::Audio,
                            settings_confirm: None,
                            server_url: "https://voz.exemplo",
                            name_draft: &mut state.name_draft,
                            name_error: None,
                            can_save_name: false,
                            in_room: true,
                            mic_muted: false,
                            audio: &state.audio,
                            hotkeys: &state.hotkeys,
                            close_to_tray: true,
                            room_sounds: true,
                            muted_on_join: false,
                            invite_copied: false,
                            can_admin: true,
                            has_device_secret: false,
                            personal_hook: &state.personal_hook,
                            account: &mut state.account,
                            admin: &mut state.admin,
                            rooms: &[],
                            avatar_identity: "pedro",
                            avatar_version: None,
                            avatar_notice: None,
                        },
                    );
                    for action in &actions {
                        match action {
                            UserAction::RefreshAudioDevices => {
                                state.audio.devices_refreshing = true;
                            }
                            UserAction::SetNoiseGate(gate) => state.audio.noise_gate = *gate,
                            _ => {}
                        }
                    }
                    state.actions.extend(actions);
                },
                AudioHarness {
                    audio: AudioState {
                        open: true,
                        loaded: true,
                        ..audio
                    },
                    hotkeys: HotkeyState::default(),
                    personal_hook: PersonalHookState::default(),
                    account: AccountState::default(),
                    admin: AdminState::default(),
                    name_draft: "Pedro".to_owned(),
                    actions: Vec::new(),
                },
            );
        harness.run_steps(2);
        harness
    }

    const SENSITIVITY: &str = "Sensibilidade do microfone (dB)";

    fn gated_audio(gate: Option<i8>) -> AudioState {
        AudioState {
            noise: NoiseMode::Enhanced,
            noise_gate: gate,
            mic_level: Some(MicLevelView {
                level_db: -30,
                gate_open: true,
            }),
            ..AudioState::default()
        }
    }

    #[test]
    fn dragging_the_sensitivity_mark_changes_the_gate_and_saves_on_release() {
        let mut harness = audio_harness(egui::vec2(900.0, 698.0), gated_audio(Some(-45)));
        harness.get_by_label("Passando");
        let track = harness.get_by_label(SENSITIVITY).rect();

        harness.drag_at(egui::pos2(
            track.left() + track.width() * 0.5,
            track.center().y,
        ));
        harness.run_steps(1);
        assert_eq!(harness.state().audio.noise_gate, Some(-35));
        assert!(
            !harness
                .state()
                .actions
                .contains(&UserAction::SaveAudioSettings)
        );

        harness.drop_at(egui::pos2(track.right(), track.center().y));
        harness.run_steps(2);
        assert_eq!(harness.state().audio.noise_gate, Some(GATE_MAX_DB));
        assert_eq!(
            harness.state().actions.last(),
            Some(&UserAction::SaveAudioSettings)
        );
    }

    #[test]
    fn arrows_move_the_focused_sensitivity_mark_by_one_db() {
        let mut harness = audio_harness(egui::vec2(900.0, 698.0), gated_audio(Some(-45)));
        harness.get_by_label(SENSITIVITY).focus();
        harness.run_steps(2);
        harness.key_press(egui::Key::ArrowRight);
        harness.run_steps(2);
        assert_eq!(
            harness.state().actions,
            [
                UserAction::SetNoiseGate(Some(-44)),
                UserAction::SaveAudioSettings
            ]
        );
    }

    #[test]
    fn sensitivity_is_disabled_without_gate_and_hidden_without_suppression() {
        let mut harness = audio_harness(egui::vec2(900.0, 698.0), gated_audio(None));
        let track = harness.get_by_label(SENSITIVITY).rect();
        harness.drag_at(track.center());
        harness.run_steps(1);
        harness.drop_at(track.center());
        harness.run_steps(2);
        assert!(harness.state().actions.is_empty());

        harness.state_mut().audio.noise = NoiseMode::Off;
        harness.run_steps(2);
        for hidden in [SENSITIVITY, "Porta de ruído", "Cancelamento de eco"] {
            assert!(harness.query_by_label(hidden).is_none(), "{hidden}");
        }
        harness.get_by_label("Modo de voz");
    }

    #[test]
    fn audio_tab_fits_without_scrolling_and_stacks_fields_when_narrow() {
        let last = "Ligue se você usa caixa de som. Com fone não precisa.";
        let wide = audio_harness(egui::vec2(1280.0, 698.0), gated_audio(Some(-45)));
        let mic = wide.get_by_label("Microfone").rect();
        let output = wide.get_by_label("Saída de áudio").rect();
        assert_eq!(mic.top(), output.top());
        let body_bottom = (698.0 + BODY_MAX_HEIGHT) / 2.0;
        assert!(wide.get_by_label(last).rect().bottom() <= body_bottom);

        let narrow = audio_harness(egui::vec2(640.0, 698.0), gated_audio(Some(-45)));
        let mic = narrow.get_by_label("Microfone").rect();
        let output = narrow.get_by_label("Saída de áudio").rect();
        assert!(output.top() > mic.bottom());
        assert!(narrow.get_by_label(SENSITIVITY).rect().right() <= 640.0 - 24.0);
    }

    #[test]
    fn missing_devices_explain_fallback_and_refresh_shows_feedback() {
        let mut harness = audio_harness(
            egui::vec2(900.0, 620.0),
            AudioState {
                input: Some("old-mic".to_owned()),
                output: Some("old-out".to_owned()),
                ..AudioState::default()
            },
        );
        harness.get_by_label("Microfone salvo não encontrado; usando o padrão do sistema.");
        harness.get_by_label("Saída salva não encontrada; usando o padrão do sistema.");

        harness.get_by_label("Atualizar lista").click();
        harness.run_steps(2);
        harness.get_by_label("Atualizando…");
        assert!(
            harness
                .state()
                .actions
                .contains(&UserAction::RefreshAudioDevices)
        );

        let state = harness.state_mut();
        state.audio.devices_refreshing = false;
        state.audio.devices_refresh_seq = 1;
        harness.run_steps(2);
        harness.get_by_label("Lista atualizada.");
    }

    #[test]
    fn profile_account_section_supports_recovery_and_rotate_confirmation() {
        struct ProfileHarness {
            audio: AudioState,
            hotkeys: HotkeyState,
            personal_hook: PersonalHookState,
            account: AccountState,
            admin: AdminState,
            name_draft: String,
            settings_confirm: Option<SettingsConfirm>,
            actions: Vec<UserAction>,
        }

        let mut harness = Harness::builder()
            .with_size(egui::Vec2::new(820.0, 620.0))
            .with_accessibility_check(false)
            .with_context_setup(theme::install)
            .build_ui_state(
                |ui, state: &mut ProfileHarness| {
                    let actions = show(
                        ui.ctx(),
                        SettingsView {
                            tab: SettingsTab::Profile,
                            settings_confirm: state.settings_confirm,
                            server_url: "https://voz.exemplo",
                            name_draft: &mut state.name_draft,
                            name_error: None,
                            can_save_name: false,
                            in_room: false,
                            mic_muted: false,
                            audio: &state.audio,
                            hotkeys: &state.hotkeys,
                            close_to_tray: true,
                            room_sounds: true,
                            muted_on_join: false,
                            invite_copied: false,
                            can_admin: true,
                            has_device_secret: true,
                            personal_hook: &state.personal_hook,
                            account: &mut state.account,
                            admin: &mut state.admin,
                            rooms: &[],
                            avatar_identity: "pedro",
                            avatar_version: None,
                            avatar_notice: None,
                        },
                    );
                    for action in &actions {
                        if matches!(action, UserAction::RequestRotateRecoveryCode) {
                            state.settings_confirm = Some(SettingsConfirm::RotateRecoveryCode);
                        }
                    }
                    state.actions.extend(actions);
                },
                ProfileHarness {
                    audio: AudioState {
                        open: true,
                        ..AudioState::default()
                    },
                    hotkeys: HotkeyState::default(),
                    personal_hook: PersonalHookState::default(),
                    account: AccountState {
                        recovery_input: "ABCD2-EFGH3-JKMN4-PQRST".to_owned(),
                        ..AccountState::default()
                    },
                    admin: AdminState::default(),
                    name_draft: "Pedro".to_owned(),
                    settings_confirm: None,
                    actions: Vec::new(),
                },
            );
        harness.run_steps(2);

        harness
            .get_by_role_and_label(egui::accesskit::Role::Button, "Usar código de recuperação")
            .click();
        harness.run_steps(2);
        assert!(
            harness
                .state()
                .actions
                .contains(&UserAction::SubmitRecoveryCode)
        );

        harness.get_by_label("Gerar novo código").click();
        harness.run_steps(3);
        assert!(
            harness
                .state()
                .actions
                .contains(&UserAction::RequestRotateRecoveryCode)
        );
        assert!(
            harness
                .query_by_label("Gerar novo código de recuperação?")
                .is_some()
        );
        assert!(
            harness
                .query_by_label(
                    "O código antigo deixará de valer na hora. Guarde o novo código assim que ele aparecer."
                )
                .is_some()
        );

        harness
            .query_all_by_label("Gerar novo código")
            .last()
            .expect("confirm button")
            .click();
        harness.run_steps(2);
        assert!(
            harness
                .state()
                .actions
                .contains(&UserAction::ConfirmSettingsAction)
        );
    }
}
