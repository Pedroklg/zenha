//! Renders every `Cue` variant as a 16-bit PCM mono 48 kHz WAV file into an output directory.

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};

use zenha_core::{Cue, cue_samples};

const SAMPLE_RATE: u32 = 48_000;
const CHANNELS: u16 = 1;
const BITS_PER_SAMPLE: u16 = 16;
const PCM_FORMAT: u16 = 1;
const USAGE: &str = "usage: cue_wavs <output_dir>";

fn parse_args() -> Result<PathBuf, Box<dyn Error>> {
    let mut args = std::env::args_os().skip(1);
    let Some(first) = args.next() else {
        return Err(USAGE.into());
    };
    if first == "-h" || first == "--help" || args.next().is_some() {
        return Err(USAGE.into());
    }
    Ok(PathBuf::from(first))
}

fn cue_name(cue: Cue) -> &'static str {
    match cue {
        Cue::Muted => "muted",
        Cue::Unmuted => "unmuted",
        Cue::Deafened => "deafened",
        Cue::Undeafened => "undeafened",
        Cue::SelfJoined => "self_joined",
        Cue::SelfLeft => "self_left",
        Cue::PeerJoined => "peer_joined",
        Cue::PeerLeft => "peer_left",
        Cue::IntegrationPost => "integration_post",
        Cue::ShareStarted => "share_started",
        Cue::ShareStopped => "share_stopped",
        Cue::ChatMessage => "chat_message",
        Cue::ConnectionLost => "connection_lost",
        Cue::ConnectionRestored => "connection_restored",
    }
}

fn to_pcm_i16(samples: &[f32]) -> Vec<i16> {
    samples
        .iter()
        .map(|&s| (s.clamp(-1.0, 1.0) * 32767.0).round() as i16)
        .collect()
}

fn write_wav(path: &Path, samples: &[i16]) -> Result<(), Box<dyn Error>> {
    let data_bytes = u32::try_from(samples.len().saturating_mul(2))
        .map_err(|_| "output audio exceeds WAV 4 GB limit")?;
    let riff_size = data_bytes
        .checked_add(36)
        .ok_or("output audio exceeds WAV 4 GB limit")?;
    let byte_rate = SAMPLE_RATE * u32::from(CHANNELS) * u32::from(BITS_PER_SAMPLE / 8);
    let block_align = CHANNELS * (BITS_PER_SAMPLE / 8);

    let mut out = Vec::with_capacity(44usize.saturating_add(data_bytes as usize));
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&riff_size.to_le_bytes());
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&PCM_FORMAT.to_le_bytes());
    out.extend_from_slice(&CHANNELS.to_le_bytes());
    out.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&BITS_PER_SAMPLE.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_bytes.to_le_bytes());
    for &sample in samples {
        out.extend_from_slice(&sample.to_le_bytes());
    }
    fs::write(path, out)?;
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let dir = parse_args()?;
    fs::create_dir_all(&dir)?;

    for cue in Cue::ALL {
        let name = cue_name(cue);
        let samples = cue_samples(cue, SAMPLE_RATE);
        let pcm = to_pcm_i16(&samples);
        let path = dir.join(format!("{name}.wav"));
        write_wav(&path, &pcm)?;
        let duration_ms = samples.len() as f64 / f64::from(SAMPLE_RATE) * 1000.0;
        println!("{name}.wav: {duration_ms:.0} ms ({} samples)", pcm.len());
    }
    Ok(())
}
