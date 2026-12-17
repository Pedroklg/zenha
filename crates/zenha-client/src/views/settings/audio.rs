//! Audio device selection, voice modes and refresh feedback.

use std::time::{Duration, Instant};

use super::mic::{gate_toggle, sensitivity_control};
use super::*;
use crate::platform::settings::NoiseMode;
use crate::state::DEFAULT_DEVICE_LABEL;
use crate::ui_model::AudioDeviceView;

const FIELD_PAIR_MIN_WIDTH: f32 = 420.0;
const FIELD_PAIR_GAP: f32 = 12.0;
const REFRESH_FEEDBACK_DURATION: Duration = Duration::from_secs(2);
const REFRESH_TIMEOUT_DURATION: Duration = Duration::from_millis(1500);

#[derive(Clone, Copy)]
struct RefreshFeedback {
    baseline_seq: u64,
    clicked_at: Instant,
    completed_at: Option<Instant>,
}

pub(super) fn audio_tab(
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
