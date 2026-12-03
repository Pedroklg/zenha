//! Test options for the LiveKit backend. Defaults reproduce the client's behavior.

use std::f64::consts::TAU;
use std::fmt;
use std::str::FromStr;
use std::time::Duration;

use crate::api::SessionError;
use crate::video::{CaptureKind, CaptureTarget};

pub const TEST_PATTERN_TARGET_ID: &str = "test:pattern";
pub const TEST_PATTERN_TARGET_NAME: &str = "Padrão de teste";
pub const TEST_PATTERN_SIZE: (u32, u32) = (640, 360);
pub const TONE_SAMPLE_RATE: u32 = 48_000;
pub const TONE_FRAME_SAMPLES: usize = 480;

const MIN_TONE_HZ: f64 = 50.0;
const MAX_TONE_HZ: f64 = 20_000.0;

/// Where the audio published as the microphone comes from.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum MicrophoneSource {
    /// Real microphone through the platform audio (client behavior).
    #[default]
    Device,
    /// Synthetic sine; no platform audio is created, so it neither records nor plays.
    Tone { hz: f64, amplitude: f64 },
}

/// Video codec used by the CPU screen-share capture path (`publish.rs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum VideoCodec {
    #[default]
    Vp9,
    H264,
    Av1,
}

impl VideoCodec {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Vp9 => "vp9",
            Self::H264 => "h264",
            Self::Av1 => "av1",
        }
    }
}

impl fmt::Display for VideoCodec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for VideoCodec {
    type Err = SessionError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value.trim().to_ascii_lowercase().as_str() {
            "vp9" => Ok(Self::Vp9),
            "h264" | "h.264" => Ok(Self::H264),
            "av1" => Ok(Self::Av1),
            other => Err(SessionError::InvalidInput(format!(
                "unsupported video codec {other:?}; expected vp9, h264 or av1"
            ))),
        }
    }
}

/// Timing parameters for the P2P share state machine. Defaults match the client constants.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct P2pTiming {
    pub request_cooldown: Duration,
    pub retry_backoff_initial: Duration,
    pub retry_backoff_max: Duration,
}

impl P2pTiming {
    pub const DEFAULT: Self = Self {
        request_cooldown: Duration::from_secs(5),
        retry_backoff_initial: Duration::from_secs(30),
        retry_backoff_max: Duration::from_secs(300),
    };
}

impl Default for P2pTiming {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Where the audio published along with a local screen share comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ShareAudioSource {
    /// Captures the target's sound (`AllButSelf` for screens, owning process for windows).
    #[default]
    Target,
    /// Captures only the given process tree.
    Process(u32),
    /// Disables screen-share audio capture and publication.
    Off,
}

impl fmt::Display for ShareAudioSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Target => f.write_str("target"),
            Self::Process(pid) => write!(f, "{pid}"),
            Self::Off => f.write_str("off"),
        }
    }
}

impl FromStr for ShareAudioSource {
    type Err = SessionError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let trimmed = value.trim();
        if trimmed.eq_ignore_ascii_case("target") {
            return Ok(Self::Target);
        }
        if trimmed.eq_ignore_ascii_case("off") {
            return Ok(Self::Off);
        }
        let pid = trimmed.parse::<u32>().map_err(|_| {
            SessionError::InvalidInput(format!(
                "unsupported share audio source {trimmed:?}; expected target, off or a nonzero process id"
            ))
        })?;
        if pid == 0 {
            return Err(SessionError::InvalidInput(
                "share audio process id must be nonzero".to_owned(),
            ));
        }
        Ok(Self::Process(pid))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LiveKitBackendOptions {
    pub microphone: MicrophoneSource,
    /// Lists and accepts the "Test pattern" capture target (bars generated in Rust).
    pub test_pattern_target: bool,
    /// Resolution of the "Test pattern" target; `None` uses [`TEST_PATTERN_SIZE`].
    pub test_pattern_size: Option<(u32, u32)>,
    /// Video codec used by the CPU capture path. Defaults to VP9 to match the client.
    pub video_codec: VideoCodec,
    /// Forces the P2P share on or off; `None` reads `ZENHA_P2P` (on unless it is `0`).
    pub p2p_enabled: Option<bool>,
    /// Overrides P2P cooldown and retry backoff; `None` uses [`P2pTiming::DEFAULT`].
    pub p2p_timing: Option<P2pTiming>,
    /// Overrides where screen-share audio is captured from; defaults to [`ShareAudioSource::Target`].
    pub share_audio: ShareAudioSource,
}

impl LiveKitBackendOptions {
    pub fn validate(&self) -> Result<(), SessionError> {
        if let MicrophoneSource::Tone { hz, amplitude } = self.microphone {
            let nyquist = f64::from(TONE_SAMPLE_RATE) / 2.0;
            if !hz.is_finite() || !(MIN_TONE_HZ..=MAX_TONE_HZ.min(nyquist)).contains(&hz) {
                return Err(SessionError::InvalidInput(format!(
                    "tone frequency must be between {MIN_TONE_HZ} and {MAX_TONE_HZ} Hz"
                )));
            }
            if !amplitude.is_finite() || amplitude <= 0.0 || amplitude > 1.0 {
                return Err(SessionError::InvalidInput(
                    "tone amplitude must be in (0, 1]".to_owned(),
                ));
            }
        }
        if let Some((width, height)) = self.test_pattern_size
            && (width < 16 || height < 16 || !width.is_multiple_of(2) || !height.is_multiple_of(2))
        {
            return Err(SessionError::InvalidInput(format!(
                "test pattern size {width}x{height} must have even dimensions of at least 16"
            )));
        }
        if let Some(timing) = self.p2p_timing {
            if timing.retry_backoff_initial.is_zero() {
                return Err(SessionError::InvalidInput(
                    "p2p retry_backoff_initial must be greater than zero".to_owned(),
                ));
            }
            if timing.retry_backoff_max < timing.retry_backoff_initial {
                return Err(SessionError::InvalidInput(
                    "p2p retry_backoff_max must be at least retry_backoff_initial".to_owned(),
                ));
            }
        }
        if matches!(self.share_audio, ShareAudioSource::Process(0)) {
            return Err(SessionError::InvalidInput(
                "share audio process id must be nonzero".to_owned(),
            ));
        }
        Ok(())
    }

    pub fn is_tone(&self) -> bool {
        matches!(self.microphone, MicrophoneSource::Tone { .. })
    }
}

pub fn test_pattern_target() -> CaptureTarget {
    CaptureTarget {
        id: TEST_PATTERN_TARGET_ID.to_owned(),
        name: TEST_PATTERN_TARGET_NAME.to_owned(),
        kind: CaptureKind::Screen,
    }
}

/// 16-bit PCM sine generator, continuous across calls.
#[derive(Debug, Clone)]
pub struct ToneGenerator {
    phase: f64,
    step: f64,
    amplitude: f64,
}

impl ToneGenerator {
    pub fn new(hz: f64, amplitude: f64, sample_rate: u32) -> Self {
        Self {
            phase: 0.0,
            step: TAU * hz / f64::from(sample_rate.max(1)),
            amplitude,
        }
    }

    pub fn fill(&mut self, out: &mut [i16]) {
        for sample in out {
            let value = (self.amplitude * self.phase.sin() * 32767.0).round();
            *sample = value.clamp(-32768.0, 32767.0) as i16;
            self.phase += self.step;
            if self.phase >= TAU {
                self.phase -= TAU;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_match_the_normal_client() {
        let options = LiveKitBackendOptions::default();
        assert_eq!(options.microphone, MicrophoneSource::Device);
        assert!(!options.test_pattern_target);
        assert_eq!(options.test_pattern_size, None);
        assert_eq!(options.video_codec, VideoCodec::Vp9);
        assert_eq!(options.p2p_enabled, None);
        assert_eq!(options.p2p_timing, None);
        assert_eq!(options.share_audio, ShareAudioSource::Target);
        assert!(!options.is_tone());
        assert!(options.validate().is_ok());
    }

    #[test]
    fn tone_parameters_are_validated() {
        let tone = |hz, amplitude| LiveKitBackendOptions {
            microphone: MicrophoneSource::Tone { hz, amplitude },
            ..LiveKitBackendOptions::default()
        };
        assert!(tone(1290.0, 0.03).validate().is_ok());
        assert!(tone(1290.0, 0.03).is_tone());
        for (hz, amplitude) in [
            (0.0, 0.1),
            (10.0, 0.1),
            (30_000.0, 0.1),
            (f64::NAN, 0.1),
            (1000.0, 0.0),
            (1000.0, 1.5),
            (1000.0, f64::NAN),
        ] {
            assert!(tone(hz, amplitude).validate().is_err(), "{hz} {amplitude}");
        }
    }

    #[test]
    fn generator_has_the_requested_amplitude_and_period() {
        let mut generator = ToneGenerator::new(1000.0, 0.5, 48_000);
        let mut samples = vec![0i16; 4800];
        generator.fill(&mut samples);
        let peak = samples.iter().map(|s| s.unsigned_abs()).max().unwrap_or(0);
        assert!((16_000..=16_500).contains(&peak), "peak {peak}");
        let crossings = samples
            .windows(2)
            .filter(|pair| pair[0] < 0 && pair[1] >= 0)
            .count();
        assert!((99..=101).contains(&crossings), "crossings {crossings}");
    }

    #[test]
    fn generator_is_continuous_across_calls() {
        let mut split = ToneGenerator::new(1290.0, 0.1, 48_000);
        let mut whole = ToneGenerator::new(1290.0, 0.1, 48_000);
        let mut a = vec![0i16; 480];
        let mut b = vec![0i16; 480];
        split.fill(&mut a[..200]);
        split.fill(&mut a[200..]);
        whole.fill(&mut b);
        assert_eq!(a, b);
    }

    #[test]
    fn test_pattern_target_is_a_screen() {
        let target = test_pattern_target();
        assert_eq!(target.id, TEST_PATTERN_TARGET_ID);
        assert_eq!(target.kind, CaptureKind::Screen);
    }

    #[test]
    fn video_codec_defaults_to_vp9_and_parses_expected_names() {
        assert_eq!(VideoCodec::default(), VideoCodec::Vp9);
        for (raw, expected) in [
            ("vp9", VideoCodec::Vp9),
            ("VP9", VideoCodec::Vp9),
            ("h264", VideoCodec::H264),
            ("H.264", VideoCodec::H264),
            ("av1", VideoCodec::Av1),
            (" AV1 ", VideoCodec::Av1),
        ] {
            assert_eq!(raw.parse::<VideoCodec>(), Ok(expected), "{raw}");
            assert_eq!(expected.to_string().parse::<VideoCodec>(), Ok(expected));
        }
        assert!("vp8".parse::<VideoCodec>().is_err());
        assert!("".parse::<VideoCodec>().is_err());
    }

    #[test]
    fn test_pattern_size_is_validated() {
        let with_size = |size| LiveKitBackendOptions {
            test_pattern_size: Some(size),
            ..LiveKitBackendOptions::default()
        };
        assert!(with_size((1920, 1080)).validate().is_ok());
        assert!(with_size((16, 16)).validate().is_ok());
        for bad in [(0, 1080), (1920, 0), (14, 16), (1921, 1080), (1920, 1081)] {
            assert!(with_size(bad).validate().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn p2p_timing_defaults_and_validation() {
        let timing = P2pTiming::default();
        assert_eq!(timing.request_cooldown, Duration::from_secs(5));
        assert_eq!(timing.retry_backoff_initial, Duration::from_secs(30));
        assert_eq!(timing.retry_backoff_max, Duration::from_secs(300));

        let with_timing = |p2p_timing| LiveKitBackendOptions {
            p2p_timing: Some(p2p_timing),
            ..LiveKitBackendOptions::default()
        };
        assert!(
            with_timing(P2pTiming {
                request_cooldown: Duration::ZERO,
                retry_backoff_initial: Duration::from_secs(3),
                retry_backoff_max: Duration::from_secs(12),
            })
            .validate()
            .is_ok()
        );
        assert!(
            with_timing(P2pTiming {
                request_cooldown: Duration::from_secs(1),
                retry_backoff_initial: Duration::ZERO,
                retry_backoff_max: Duration::from_secs(10),
            })
            .validate()
            .is_err()
        );
        assert!(
            with_timing(P2pTiming {
                request_cooldown: Duration::from_secs(1),
                retry_backoff_initial: Duration::from_secs(10),
                retry_backoff_max: Duration::from_secs(5),
            })
            .validate()
            .is_err()
        );
    }

    #[test]
    fn share_audio_source_parses_formats_and_validates() {
        assert_eq!(ShareAudioSource::default(), ShareAudioSource::Target);
        for (raw, expected) in [
            ("target", ShareAudioSource::Target),
            (" TARGET ", ShareAudioSource::Target),
            ("off", ShareAudioSource::Off),
            ("OFF", ShareAudioSource::Off),
            ("4242", ShareAudioSource::Process(4242)),
        ] {
            assert_eq!(raw.parse::<ShareAudioSource>(), Ok(expected), "{raw}");
            assert_eq!(
                expected.to_string().parse::<ShareAudioSource>(),
                Ok(expected)
            );
        }
        for bad in ["", "0", "-1", "all"] {
            assert!(bad.parse::<ShareAudioSource>().is_err(), "{bad:?}");
        }
        let bad_pid = LiveKitBackendOptions {
            share_audio: ShareAudioSource::Process(0),
            ..LiveKitBackendOptions::default()
        };
        assert!(bad_pid.validate().is_err());
    }
}
