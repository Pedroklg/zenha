//! Audio state, devices, per-participant volumes, hotkeys and push-to-talk.

mod devices;
mod hotkeys;
mod noise;
mod ptt;
mod voice;
mod volumes;

use std::collections::BTreeMap;

use crate::platform::settings::{NoiseMode, Settings, VoiceMode};
use crate::ui_model::AudioDeviceView;

use devices::{missing_device_notice, selected_label};

pub use devices::DEFAULT_DEVICE_LABEL;
pub use hotkeys::HotkeyState;
pub use noise::MicLevelView;
pub use voice::LobbyVoiceState;
pub(super) use voice::{toggle_deafen_fields, toggle_mute_fields};
pub use volumes::{
    DEFAULT_PARTICIPANT_VOLUME, FULL_VOLUME, MAX_PARTICIPANT_VOLUME, normalize_participant_volumes,
    participant_volume_for, saved_volume_commands, update_participant_volume,
};

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AudioState {
    pub open: bool,
    pub inputs: Vec<AudioDeviceView>,
    pub outputs: Vec<AudioDeviceView>,
    pub input: Option<String>,
    pub output: Option<String>,
    pub noise: NoiseMode,
    pub voice_mode: VoiceMode,
    pub stream_volume: u8,
    pub(crate) stream_volume_before_mute: Option<u8>,
    pub participant_volumes: BTreeMap<String, u16>,
    pub noise_gate: Option<i8>,
    pub echo_cancellation: bool,
    pub mic_level: Option<MicLevelView>,
    pub devices_refreshing: bool,
    pub devices_refresh_seq: u64,
    pub(crate) loaded: bool,
    pub(crate) mic_meter_on: bool,
}

impl AudioState {
    pub(super) fn from_settings(settings: &Settings) -> Self {
        Self {
            input: settings.input_device.clone(),
            output: settings.output_device.clone(),
            noise: settings.noise_suppression,
            voice_mode: settings.voice_mode,
            stream_volume: settings
                .stream_volume
                .unwrap_or(FULL_VOLUME)
                .min(FULL_VOLUME),
            participant_volumes: normalize_participant_volumes(&settings.participant_volumes),
            noise_gate: settings.noise_gate_db,
            echo_cancellation: settings.echo_cancellation,
            ..Self::default()
        }
    }

    pub fn input_label(&self) -> String {
        selected_label(&self.inputs, self.input.as_deref(), self.loaded)
    }

    pub fn output_label(&self) -> String {
        selected_label(&self.outputs, self.output.as_deref(), self.loaded)
    }

    pub(in crate::state) fn missing_device_notice(&self) -> Option<&'static str> {
        missing_device_notice(
            self.loaded,
            self.input.as_deref(),
            &self.inputs,
            self.output.as_deref(),
            &self.outputs,
        )
    }

    pub fn is_input_missing(&self) -> bool {
        self.loaded
            && self
                .input
                .as_deref()
                .is_some_and(|id| !self.inputs.iter().any(|device| device.id == id))
    }

    pub fn is_output_missing(&self) -> bool {
        self.loaded
            && self
                .output
                .as_deref()
                .is_some_and(|id| !self.outputs.iter().any(|device| device.id == id))
    }
}
