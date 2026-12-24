//! Sonda de loopback e geração de tom lateral no Windows, sem tipos COM na API pública.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crate::audio::wasapi_sys::{
    ComGuard, Device, DeviceEnumerator, Direction, SampleType, StreamMode, WaveFormat,
};

const POLL_INTERVAL: Duration = Duration::from_millis(10);
const LOOPBACK_BUFFER_DURATION_HNS: i64 = 2_000_000;
const SIDE_TONE_BUFFER_DURATION_HNS: i64 = 1_000_000;
const SIDE_TONE_SAMPLE_RATE: u32 = 48_000;
const BYTES_PER_F32: usize = 4;

/// Active Windows render device as seen by the loopback probe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoopbackDevice {
    pub id: String,
    pub name: String,
    pub is_target: bool,
}

/// Captured mix of a Windows render endpoint in interleaved `f32` samples.
#[derive(Debug, Clone)]
pub struct LoopbackCapture {
    pub samples: Vec<f32>,
    pub sample_rate: u32,
    pub channels: usize,
    pub lead: Duration,
    pub elapsed: Duration,
}

#[derive(Debug, thiserror::Error)]
#[error("{0}")]
pub struct LoopbackError(String);

impl LoopbackError {
    fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }

    fn context(step: &str, err: impl std::fmt::Display) -> Self {
        Self(format!("{step}: {err}"))
    }
}

/// Lists active render devices, marking the pinned `target` (or Windows default) as `is_target`.
pub fn list_render_devices(target: Option<&str>) -> Result<Vec<LoopbackDevice>, LoopbackError> {
    on_com_thread(move || list_render_devices_in_apartment(target))
}

/// Captures the mix of the target (or default) Windows render endpoint for `duration`.
pub fn capture_render(
    target: Option<&str>,
    duration: Duration,
) -> Result<LoopbackCapture, LoopbackError> {
    on_com_thread(move || capture_render_in_apartment(target, duration))
}

/// Plays a stereo 48 kHz sine tone on a third render device (neither `target` nor the default)
/// until `stop` becomes true, calling `on_ready` with the device name once streaming starts.
pub fn play_side_tone(
    target: Option<&str>,
    hz: f64,
    amplitude: f64,
    stop: &AtomicBool,
    on_ready: impl FnOnce(&str) + Send,
) -> Result<(), LoopbackError> {
    on_com_thread(move || play_side_tone_in_apartment(target, hz, amplitude, stop, on_ready))
}

/// COM is initialised on a fresh thread so no apartment state leaks into the caller.
fn on_com_thread<T: Send>(
    work: impl FnOnce() -> Result<T, LoopbackError> + Send,
) -> Result<T, LoopbackError> {
    thread::scope(|scope| {
        scope
            .spawn(|| {
                let _com = ComGuard::enter_mta()
                    .map_err(|err| LoopbackError::context("could not initialise COM", err))?;
                work()
            })
            .join()
            .map_err(|_| LoopbackError::new("the probe thread panicked"))?
    })
}

fn find_target_index(names: &[String], target: &str) -> Option<usize> {
    let needle = target.trim().to_lowercase();
    names
        .iter()
        .position(|name| name.to_lowercase().contains(&needle))
}

fn select_side_device_index(ids: &[String], test_id: &str, default_id: &str) -> Option<usize> {
    ids.iter().position(|id| id != test_id && id != default_id)
}

fn bytes_to_f32_le(bytes: &VecDeque<u8>) -> Vec<f32> {
    let raw: Vec<u8> = bytes.iter().copied().collect();
    raw.as_chunks::<BYTES_PER_F32>()
        .0
        .iter()
        .map(|chunk| f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]))
        .collect()
}

fn test_device(
    enumerator: &DeviceEnumerator,
    target: Option<&str>,
) -> Result<Device, LoopbackError> {
    let Some(target) = target else {
        return enumerator
            .default_device(Direction::Render)
            .map_err(|err| LoopbackError::context("getting the default render device", err));
    };
    let devices = enumerator
        .active_devices(Direction::Render)
        .map_err(|err| LoopbackError::context("listing render devices", err))?;
    let names: Vec<String> = devices
        .iter()
        .map(|device| device.friendly_name().unwrap_or_default())
        .collect();
    let Some(index) = find_target_index(&names, target) else {
        return Err(LoopbackError::new(format!(
            "no active render device has `{target}` in its name (ZENHA_E2E_OUTPUT)"
        )));
    };
    devices.into_iter().nth(index).ok_or_else(|| {
        LoopbackError::new(format!(
            "no active render device has `{target}` in its name (ZENHA_E2E_OUTPUT)"
        ))
    })
}

fn list_render_devices_in_apartment(
    target: Option<&str>,
) -> Result<Vec<LoopbackDevice>, LoopbackError> {
    let enumerator = DeviceEnumerator::new()
        .map_err(|err| LoopbackError::context("creating the device enumerator", err))?;
    let target_id = test_device(&enumerator, target)?
        .id()
        .map_err(|err| LoopbackError::context("reading the test device id", err))?;
    let active = enumerator
        .active_devices(Direction::Render)
        .map_err(|err| LoopbackError::context("listing render devices", err))?;
    let mut devices = Vec::with_capacity(active.len());
    for device in active {
        let id = device
            .id()
            .map_err(|err| LoopbackError::context("reading a device id", err))?;
        let name = device
            .friendly_name()
            .unwrap_or_else(|err| format!("<unnamed: {err}>"));
        let is_target = id == target_id;
        devices.push(LoopbackDevice {
            id,
            name,
            is_target,
        });
    }
    Ok(devices)
}

fn capture_render_in_apartment(
    target: Option<&str>,
    duration: Duration,
) -> Result<LoopbackCapture, LoopbackError> {
    let enumerator = DeviceEnumerator::new()
        .map_err(|err| LoopbackError::context("creating the device enumerator", err))?;
    let device = test_device(&enumerator, target)?;
    let mut client = device
        .audio_client()
        .map_err(|err| LoopbackError::context("activating the audio client", err))?;
    let format = client
        .mix_format()
        .map_err(|err| LoopbackError::context("reading the mix format", err))?;
    if !format.is_float32() {
        return Err(LoopbackError::new(format!(
            "unsupported mix format: {} bits, {:?}",
            format.bits_per_sample(),
            format.subformat()
        )));
    }
    let sample_rate = format.sample_rate();
    let channels = usize::from(format.channels());
    client
        .initialize(
            &format,
            Direction::Capture,
            StreamMode::PollingShared {
                autoconvert: true,
                buffer_duration_hns: LOOPBACK_BUFFER_DURATION_HNS,
            },
        )
        .map_err(|err| LoopbackError::context("initialising loopback capture", err))?;
    let capture = client
        .capture_client()
        .map_err(|err| LoopbackError::context("getting the capture client", err))?;
    client
        .start()
        .map_err(|err| LoopbackError::context("starting the stream", err))?;

    let started = Instant::now();
    let mut first_packet_at: Option<Instant> = None;
    let mut bytes: VecDeque<u8> = VecDeque::new();
    while started.elapsed() < duration {
        loop {
            let frames = capture
                .next_packet_frames()
                .map_err(|err| LoopbackError::context("reading the packet size", err))?;
            if frames == 0 {
                break;
            }
            first_packet_at.get_or_insert_with(Instant::now);
            capture
                .read_to_deque(&mut bytes)
                .map_err(|err| LoopbackError::context("reading a packet", err))?;
        }
        thread::sleep(POLL_INTERVAL);
    }
    let elapsed = started.elapsed();
    client
        .stop()
        .map_err(|err| LoopbackError::context("stopping the stream", err))?;

    let samples = bytes_to_f32_le(&bytes);
    let lead = first_packet_at
        .map(|at| at.saturating_duration_since(started))
        .unwrap_or(Duration::ZERO);
    Ok(LoopbackCapture {
        samples,
        sample_rate,
        channels,
        lead,
        elapsed,
    })
}

fn play_side_tone_in_apartment(
    target: Option<&str>,
    hz: f64,
    amplitude: f64,
    stop: &AtomicBool,
    on_ready: impl FnOnce(&str),
) -> Result<(), LoopbackError> {
    let enumerator = DeviceEnumerator::new()
        .map_err(|err| LoopbackError::context("creating the device enumerator", err))?;
    let test_id = test_device(&enumerator, target)?
        .id()
        .map_err(|err| LoopbackError::context("reading the test device id", err))?;
    let default_id = enumerator
        .default_device(Direction::Render)
        .and_then(|device| device.id())
        .map_err(|err| LoopbackError::context("getting the default render device", err))?;
    let active = enumerator
        .active_devices(Direction::Render)
        .map_err(|err| LoopbackError::context("listing render devices", err))?;
    let mut ids = Vec::with_capacity(active.len());
    for device in &active {
        ids.push(
            device
                .id()
                .map_err(|err| LoopbackError::context("reading a render device id", err))?,
        );
    }
    let Some(index) = select_side_device_index(&ids, &test_id, &default_id) else {
        return Err(LoopbackError::new(
            "no third output device to play the side tone on",
        ));
    };
    let device = active
        .into_iter()
        .nth(index)
        .ok_or_else(|| LoopbackError::new("no third output device to play the side tone on"))?;
    let name = device.friendly_name().unwrap_or_default();
    let mut client = device
        .audio_client()
        .map_err(|err| LoopbackError::context("activating the audio client", err))?;
    let format = WaveFormat::new(32, 32, SampleType::Float, SIDE_TONE_SAMPLE_RATE, 2);
    client
        .initialize(
            &format,
            Direction::Render,
            StreamMode::PollingShared {
                autoconvert: true,
                buffer_duration_hns: SIDE_TONE_BUFFER_DURATION_HNS,
            },
        )
        .map_err(|err| LoopbackError::context("initialising the side tone", err))?;
    let writer = client
        .render_client()
        .map_err(|err| LoopbackError::context("getting the render client", err))?;
    client
        .start()
        .map_err(|err| LoopbackError::context("starting the side tone", err))?;
    on_ready(&name);

    let step = std::f64::consts::TAU * hz / f64::from(SIDE_TONE_SAMPLE_RATE);
    let mut phase = 0.0f64;
    let mut bytes: Vec<u8> = Vec::new();
    while !stop.load(Ordering::SeqCst) {
        let frames = client
            .available_frames()
            .map_err(|err| LoopbackError::context("querying available render frames", err))?;
        bytes.clear();
        for _ in 0..frames {
            let sample = ((amplitude * phase.sin()) as f32).to_le_bytes();
            bytes.extend_from_slice(&sample);
            bytes.extend_from_slice(&sample);
            phase = (phase + step) % std::f64::consts::TAU;
        }
        if !bytes.is_empty() {
            writer
                .write_bytes(&bytes)
                .map_err(|err| LoopbackError::context("writing side tone samples", err))?;
        }
        thread::sleep(POLL_INTERVAL);
    }
    client
        .stop()
        .map_err(|err| LoopbackError::context("stopping the side tone", err))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_target_index_matches_case_insensitively() {
        let names = vec![
            "Speakers (Realtek Audio)".to_owned(),
            "CABLE Input (VB-Audio Virtual Cable)".to_owned(),
        ];
        assert_eq!(find_target_index(&names, "cable input"), Some(1));
        assert_eq!(find_target_index(&names, "  REALTEK "), Some(0));
        assert_eq!(find_target_index(&names, "bluetooth"), None);
    }

    #[test]
    fn select_side_device_index_skips_test_and_default_devices() {
        let ids = vec!["a".to_owned(), "b".to_owned(), "c".to_owned()];
        assert_eq!(select_side_device_index(&ids, "a", "b"), Some(2));
        assert_eq!(select_side_device_index(&ids, "a", "a"), Some(1));
        let only_two = vec!["a".to_owned(), "b".to_owned()];
        assert_eq!(select_side_device_index(&only_two, "a", "b"), None);
    }

    #[test]
    fn bytes_to_f32_le_decodes_complete_samples_and_ignores_trailing_bytes() {
        let mut deque = VecDeque::new();
        deque.extend(0.5f32.to_le_bytes());
        deque.extend((-0.25f32).to_le_bytes());
        deque.extend([0xAA, 0xBB]);
        assert_eq!(bytes_to_f32_le(&deque), vec![0.5, -0.25]);
    }
}
