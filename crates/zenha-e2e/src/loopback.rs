//! Sonda de loopback do dispositivo de saída de teste via API pública da `zenha-core`.
//! Compiles on Windows only.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use zenha_core::audio::loopback::{capture_render, list_render_devices, play_side_tone};

use crate::dsp::{ToneMeasurement, analyze_tone, downmix};
use crate::probe::{AudioProbe, RenderDevice};

/// `target` is a case-insensitive part of the name of the device to test on.
pub struct WasapiProbe {
    target: Option<String>,
}

impl WasapiProbe {
    pub fn from_env() -> Self {
        let target = std::env::var("ZENHA_E2E_OUTPUT")
            .or_else(|_| std::env::var("ROOMS_E2E_OUTPUT"))
            .ok()
            .map(|value| value.trim().to_lowercase())
            .filter(|value| !value.is_empty());
        Self { target }
    }
}

struct Captured {
    mono: Vec<f32>,
    captured_samples: usize,
    sample_rate: u32,
    elapsed: Duration,
}

/// Aligns loopback samples to the wall-clock capture window.
///
/// WASAPI loopback produces no packets while the render endpoint is idle, so a short
/// cue played after a lead delay would otherwise sit at sample 0 and be erased by the
/// Hann window edge.
fn align_to_window(mono: Vec<f32>, sample_rate: u32, lead: Duration, window: Duration) -> Vec<f32> {
    if mono.is_empty() || sample_rate == 0 {
        return mono;
    }
    let rate = f64::from(sample_rate);
    let target_len = (rate * window.as_secs_f64()).round() as usize;
    let lead_samples = (rate * lead.as_secs_f64()).round() as usize;
    // Only prepend silence that fits inside the window ahead of the captured audio.
    let max_lead = target_len.saturating_sub(mono.len());
    let actual_lead = lead_samples.min(max_lead);
    let total_len = (actual_lead + mono.len()).max(target_len);
    let mut aligned = Vec::with_capacity(total_len);
    aligned.resize(actual_lead, 0.0);
    aligned.extend_from_slice(&mono);
    if aligned.len() < target_len {
        aligned.resize(target_len, 0.0);
    }
    aligned
}

/// Body of the `side-tone` subcommand: plays until stdin closes, so the tone dies with the
/// harness. It runs as its own process so a bot can share the sound of exactly this process.
pub fn side_tone_main(hz: f64, amplitude: f64) -> anyhow::Result<()> {
    let target = std::env::var("ZENHA_E2E_OUTPUT")
        .or_else(|_| std::env::var("ROOMS_E2E_OUTPUT"))
        .ok()
        .map(|value| value.trim().to_lowercase())
        .filter(|value| !value.is_empty());
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    thread::spawn(move || {
        let mut sink = Vec::new();
        let _ = std::io::Read::read_to_end(&mut std::io::stdin(), &mut sink);
        flag.store(true, Ordering::SeqCst);
    });
    play_side_tone(target.as_deref(), hz, amplitude, &stop, |name| {
        println!("ready {name}");
    })?;
    Ok(())
}

/// Keeps the latest capture that had sound but not the tone, for offline inspection.
fn dump_capture(captured: &Captured) {
    let path = std::path::Path::new("dev-logs")
        .join("e2e")
        .join("capture-without-tone.wav");
    let data_len = (captured.mono.len() * 2) as u32;
    let mut out = Vec::with_capacity(44 + captured.mono.len() * 2);
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&captured.sample_rate.to_le_bytes());
    out.extend_from_slice(&(captured.sample_rate * 2).to_le_bytes());
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&16u16.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    for sample in &captured.mono {
        let value = (f64::from(*sample).clamp(-1.0, 1.0) * 32767.0) as i16;
        out.extend_from_slice(&value.to_le_bytes());
    }
    if let Err(err) = std::fs::write(&path, out) {
        tracing::warn!(%err, "could not save the capture");
    }
}

impl AudioProbe for WasapiProbe {
    fn measure_tone(&self, hz: f64, duration: Duration) -> anyhow::Result<ToneMeasurement> {
        let raw = capture_render(self.target.as_deref(), duration)?;
        let mono = downmix(&raw.samples, raw.channels);
        let captured_samples = mono.len();
        let mono = align_to_window(mono, raw.sample_rate, raw.lead, raw.elapsed);
        let captured = Captured {
            mono,
            captured_samples,
            sample_rate: raw.sample_rate,
            elapsed: raw.elapsed,
        };
        let mut measurement = analyze_tone(&captured.mono, captured.sample_rate, hz);
        if measurement.total_rms > 0.005 && measurement.tone_ratio < 0.5 {
            dump_capture(&captured);
        }
        let expected = f64::from(captured.sample_rate) * captured.elapsed.as_secs_f64();
        measurement.coverage = if expected > 0.0 {
            (captured.captured_samples as f64 / expected).min(1.0)
        } else {
            0.0
        };
        Ok(measurement)
    }

    fn render_devices(&self) -> anyhow::Result<Vec<RenderDevice>> {
        let devices = list_render_devices(self.target.as_deref())?;
        Ok(devices
            .into_iter()
            .map(|device| RenderDevice {
                id: device.id,
                name: device.name,
                is_default: device.is_target,
            })
            .collect())
    }

    fn pinned(&self) -> bool {
        self.target.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn align_to_window_preserves_empty_capture() {
        assert!(
            align_to_window(
                Vec::new(),
                48_000,
                Duration::from_millis(300),
                Duration::from_secs(1)
            )
            .is_empty()
        );
    }

    #[test]
    fn align_to_window_pads_leading_and_trailing_silence() {
        let aligned = align_to_window(
            vec![1.0; 100],
            1_000,
            Duration::from_millis(300),
            Duration::from_secs(1),
        );
        assert_eq!(aligned.len(), 1_000);
        assert!(aligned[..300].iter().all(|&s| s == 0.0));
        assert!(aligned[300..400].iter().all(|&s| s == 1.0));
        assert!(aligned[400..].iter().all(|&s| s == 0.0));
    }

    #[test]
    fn align_to_window_caps_lead_to_remaining_room() {
        let aligned = align_to_window(
            vec![1.0; 800],
            1_000,
            Duration::from_millis(300),
            Duration::from_secs(1),
        );
        assert_eq!(aligned.len(), 1_000);
        assert!(aligned[..200].iter().all(|&s| s == 0.0));
        assert!(aligned[200..].iter().all(|&s| s == 1.0));
    }
}
