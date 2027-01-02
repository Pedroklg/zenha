//! Neural network noise suppression, behind its own interface so the engine can be swapped.

use std::ffi::{c_float, c_int, c_void};
use std::ptr::NonNull;

/// Samples per frame: 10 ms of mono audio at 48 kHz.
pub const DENOISE_FRAME: usize = 480;

const SILENCE_DB: f32 = -100.0;
const HYSTERESIS_DB: f32 = 6.0;
const SPEECH_OPEN: f32 = 0.55;
const SPEECH_KEEP: f32 = 0.30;
const HOLD_FRAMES: u32 = 25;
const MAX_LOOKAHEAD_FRAMES: usize = 2;
const ATTACK_SAMPLES: f32 = 240.0;
const RELEASE_SAMPLES: f32 = 3840.0;

#[repr(C, align(64))]
struct AlignedWeights<T: ?Sized>(T);

// Keep the static weights blob 64-byte aligned for RNNoise's SSE4.1/AVX2 tensor loads.
static ALIGNED_WEIGHTS: &AlignedWeights<[u8]> = &AlignedWeights(*include_bytes!(
    "../../third_party/rnnoise/rnnoise_little_0b50c45.bin"
));

#[repr(C)]
struct DenoiseState {
    _private: [u8; 0],
}

#[repr(C)]
struct RnnModel {
    _private: [u8; 0],
}

#[expect(
    unsafe_code,
    reason = "Xiph RNNoise v0.2 is linked as a C static library built by build.rs"
)]
// SAFETY: symbols and signatures match `third_party/rnnoise/include/rnnoise.h`.
unsafe extern "C" {
    fn rnnoise_get_frame_size() -> c_int;
    fn rnnoise_model_from_buffer(ptr: *const c_void, len: c_int) -> *mut RnnModel;
    fn rnnoise_model_free(model: *mut RnnModel);
    fn rnnoise_create(model: *mut RnnModel) -> *mut DenoiseState;
    fn rnnoise_destroy(st: *mut DenoiseState);
    fn rnnoise_process_frame(
        st: *mut DenoiseState,
        out: *mut c_float,
        input: *const c_float,
    ) -> c_float;
}

pub trait Denoiser {
    /// Cleans one frame of `DENOISE_FRAME` samples in place and returns the speech
    /// probability (0.0 to 1.0) when the engine computes one.
    fn process(&mut self, frame: &mut [i16]) -> Option<f32>;
}

struct RnnoiseInner {
    state: NonNull<DenoiseState>,
    model: NonNull<RnnModel>,
}

impl Drop for RnnoiseInner {
    #[expect(
        unsafe_code,
        reason = "destroys C-allocated RNNoise state and model handle in required order"
    )]
    fn drop(&mut self) {
        // SAFETY: `rnnoise.h` requires destroying all `DenoiseState` instances before freeing
        // the `RNNModel` they reference. Both pointers are uniquely owned by `self`.
        unsafe {
            rnnoise_destroy(self.state.as_ptr());
            rnnoise_model_free(self.model.as_ptr());
        }
    }
}

pub struct RnnoiseDenoiser {
    inner: Option<RnnoiseInner>,
    input: [f32; DENOISE_FRAME],
    output: [f32; DENOISE_FRAME],
}

#[expect(
    unsafe_code,
    reason = "DenoiseState is uniquely owned per denoiser and RNNModel references immutable static weights"
)]
// SAFETY: `DenoiseState` is not shared across threads and `ALIGNED_WEIGHTS` is `'static` read-only.
unsafe impl Send for RnnoiseDenoiser {}

impl RnnoiseDenoiser {
    #[expect(
        unsafe_code,
        reason = "initializes Xiph RNNoise v0.2 from the static aligned binary weights buffer"
    )]
    pub fn new() -> Self {
        // SAFETY: `rnnoise_get_frame_size` returns a compile-time constant with no preconditions.
        let frame_ok = unsafe { rnnoise_get_frame_size() } as usize == DENOISE_FRAME;
        let inner = frame_ok
            .then(|| c_int::try_from(ALIGNED_WEIGHTS.0.len()).ok())
            .flatten()
            .and_then(|len| {
                // SAFETY: `ALIGNED_WEIGHTS` lives for `'static`, is 64-byte aligned, and matches `len`.
                let model = NonNull::new(unsafe {
                    rnnoise_model_from_buffer(ALIGNED_WEIGHTS.0.as_ptr().cast(), len)
                })?;
                // SAFETY: `model` is a valid non-null handle returned by `rnnoise_model_from_buffer`.
                let state = NonNull::new(unsafe { rnnoise_create(model.as_ptr()) });
                match state {
                    Some(state) => Some(RnnoiseInner { state, model }),
                    None => {
                        // SAFETY: `rnnoise_create` failed so no state references `model`; free it now.
                        unsafe { rnnoise_model_free(model.as_ptr()) };
                        None
                    }
                }
            });
        if inner.is_none() {
            tracing::warn!("could not initialize RNNoise v0.2 model");
        }
        Self {
            inner,
            input: [0.0; DENOISE_FRAME],
            output: [0.0; DENOISE_FRAME],
        }
    }
}

impl Default for RnnoiseDenoiser {
    fn default() -> Self {
        Self::new()
    }
}

impl Denoiser for RnnoiseDenoiser {
    #[expect(
        unsafe_code,
        reason = "invokes rnnoise_process_frame on fixed-size 480-sample input/output buffers"
    )]
    fn process(&mut self, frame: &mut [i16]) -> Option<f32> {
        if frame.len() != DENOISE_FRAME {
            return None;
        }
        let inner = self.inner.as_ref()?;
        // RNNoise works on f32 samples in the i16 range.
        for (slot, sample) in self.input.iter_mut().zip(frame.iter()) {
            *slot = f32::from(*sample);
        }
        // SAFETY: `inner.state` is a valid `DenoiseState`, and both `output` and `input`
        // have exactly `DENOISE_FRAME` (480) elements matching `rnnoise_get_frame_size()`.
        let speech = unsafe {
            rnnoise_process_frame(
                inner.state.as_ptr(),
                self.output.as_mut_ptr(),
                self.input.as_ptr(),
            )
        };
        for (sample, value) in frame.iter_mut().zip(self.output.iter()) {
            *sample = value.round().clamp(-32768.0, 32767.0) as i16;
        }
        Some(speech.clamp(0.0, 1.0))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GateReading {
    pub level_db: f32,
    pub open: bool,
}

impl GateReading {
    pub const CLOSED: Self = Self {
        level_db: SILENCE_DB,
        open: false,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GateProfile {
    /// Consecutive frames meeting the open condition before a closed gate opens.
    pub open_frames: u32,
    /// Lookahead delay in frames (`1..=2`).
    pub lookahead_frames: usize,
    /// Whether the engine's speech probability must also meet the speech threshold.
    pub use_speech_prob: bool,
}

impl GateProfile {
    /// RNNoise profile (`Reduzida` and automatic fallback): rejects isolated clicks.
    pub const RNNOISE: Self = Self {
        open_frames: 3,
        lookahead_frames: 2,
        use_speech_prob: true,
    };

    /// DPDFNet profile (`Reforçada`): level-only with 1-frame lookahead to cut 10 ms of delay.
    pub const DPDFNET: Self = Self {
        open_frames: 1,
        lookahead_frames: 1,
        use_speech_prob: false,
    };
}

/// Noise gate with hysteresis, hold and configurable lookahead/open streak per engine.
pub struct NoiseGate {
    profile: GateProfile,
    open: bool,
    open_streak: u32,
    hold: u32,
    gain: f32,
    delay: [[i16; DENOISE_FRAME]; MAX_LOOKAHEAD_FRAMES],
    head: usize,
}

impl NoiseGate {
    pub fn new() -> Self {
        Self::with_profile(GateProfile::DPDFNET)
    }

    pub fn with_profile(profile: GateProfile) -> Self {
        Self {
            profile,
            open: false,
            open_streak: 0,
            hold: 0,
            gain: 0.0,
            delay: [[0; DENOISE_FRAME]; MAX_LOOKAHEAD_FRAMES],
            head: 0,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn profile(&self) -> GateProfile {
        self.profile
    }

    pub fn set_profile(&mut self, profile: GateProfile) {
        if self.profile != profile {
            self.profile = profile;
            self.reset();
        }
    }

    fn reset(&mut self) {
        self.open = false;
        self.open_streak = 0;
        self.hold = 0;
        self.gain = 0.0;
        self.delay = [[0; DENOISE_FRAME]; MAX_LOOKAHEAD_FRAMES];
        self.head = 0;
    }

    /// `threshold_db` of `None` turns the gate off: audio passes untouched and undelayed.
    pub fn process(
        &mut self,
        frame: &mut [i16],
        threshold_db: Option<f32>,
        speech: Option<f32>,
    ) -> GateReading {
        if frame.len() != DENOISE_FRAME {
            return GateReading {
                level_db: SILENCE_DB,
                open: true,
            };
        }
        let level_db = level_db(frame);
        let Some(threshold) = threshold_db else {
            self.reset();
            return GateReading {
                level_db,
                open: true,
            };
        };

        let (level_floor, speech_floor) = if self.open {
            (threshold - HYSTERESIS_DB, SPEECH_KEEP)
        } else {
            (threshold, SPEECH_OPEN)
        };
        let speech_ok = !self.profile.use_speech_prob || speech.is_none_or(|p| p >= speech_floor);
        let present = level_db >= level_floor && speech_ok;
        if self.open {
            if present {
                self.hold = HOLD_FRAMES;
            } else if self.hold > 0 {
                self.hold -= 1;
            } else {
                self.open = false;
                self.open_streak = 0;
            }
        } else if present {
            self.open_streak += 1;
            if self.open_streak >= self.profile.open_frames.max(1) {
                self.open = true;
                self.hold = HOLD_FRAMES;
                self.open_streak = 0;
            }
        } else {
            self.open_streak = 0;
        }

        let (target, step) = if self.open {
            (1.0, 1.0 / ATTACK_SAMPLES)
        } else {
            (0.0, -1.0 / RELEASE_SAMPLES)
        };
        let lookahead = self.profile.lookahead_frames.clamp(1, MAX_LOOKAHEAD_FRAMES);
        let slot = &mut self.delay[self.head];
        for (sample, old) in frame.iter_mut().zip(slot.iter_mut()) {
            std::mem::swap(sample, old);
            self.gain = if step > 0.0 {
                (self.gain + step).min(target)
            } else {
                (self.gain + step).max(target)
            };
            *sample = (f32::from(*sample) * self.gain).round() as i16;
        }
        self.head = (self.head + 1) % lookahead;

        GateReading {
            level_db,
            open: self.open,
        }
    }
}

/// Resting earlier leaves the denoiser's state unsettled, and it then cuts parts of a whisper.
const QUIET_AFTER_FRAMES: u32 = 500;

/// Tells when a costly denoiser can rest because no frame is loud enough to open the gate.
#[derive(Default)]
pub struct QuietWatch {
    quiet_frames: u32,
    skipped: Option<[i16; DENOISE_FRAME]>,
}

impl QuietWatch {
    /// True when the denoiser may skip this frame. A level of `limit_db` could open the gate;
    /// `None` never rests.
    pub fn rest(&mut self, frame: &[i16], limit_db: Option<f32>) -> bool {
        let Ok(frame) = <&[i16; DENOISE_FRAME]>::try_from(frame) else {
            return false;
        };
        if limit_db.is_none_or(|limit| level_db(frame) >= limit) {
            self.quiet_frames = 0;
            return false;
        }
        if self.quiet_frames < QUIET_AFTER_FRAMES {
            self.quiet_frames += 1;
            return false;
        }
        self.skipped = Some(*frame);
        true
    }

    /// The last frame skipped, which must go through the denoiser before the next one.
    pub fn take_skipped(&mut self) -> Option<[i16; DENOISE_FRAME]> {
        self.skipped.take()
    }
}

impl Default for NoiseGate {
    fn default() -> Self {
        Self::new()
    }
}

pub fn level_db(frame: &[i16]) -> f32 {
    let energy: f32 = frame.iter().map(|s| f32::from(*s).powi(2)).sum();
    let rms = (energy / frame.len() as f32).sqrt();
    if rms <= 0.0 {
        return SILENCE_DB;
    }
    (20.0 * (rms / 32768.0).log10()).max(SILENCE_DB)
}

#[cfg(test)]
mod tests {
    use std::f32::consts::PI;

    use super::*;

    fn rms(samples: &[i16]) -> f64 {
        let energy: f64 = samples.iter().map(|s| f64::from(*s).powi(2)).sum();
        (energy / samples.len() as f64).sqrt()
    }

    /// Deterministic white noise, about -30 dBFS.
    fn noise(len: usize) -> Vec<i16> {
        let mut seed = 0x2545_f491u32;
        (0..len)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                ((seed % 2001) as i16) - 1000
            })
            .collect()
    }

    #[test]
    #[expect(unsafe_code, reason = "queries the C library frame size constant")]
    fn rnnoise_v02_frame_size_and_alignment_match() {
        // SAFETY: `rnnoise_get_frame_size` returns a compile-time constant with no preconditions.
        let frame_size = unsafe { rnnoise_get_frame_size() };
        assert_eq!(frame_size as usize, DENOISE_FRAME);
        assert_eq!((ALIGNED_WEIGHTS.0.as_ptr() as usize) % 64, 0);
        assert!(RnnoiseDenoiser::new().inner.is_some());
    }

    #[test]
    fn steady_noise_is_strongly_reduced() {
        let mut denoiser = RnnoiseDenoiser::new();
        let mut audio = noise(DENOISE_FRAME * 200);
        let before = rms(&audio[DENOISE_FRAME * 100..]);
        for frame in audio.chunks_mut(DENOISE_FRAME) {
            denoiser.process(frame);
        }
        let after = rms(&audio[DENOISE_FRAME * 100..]);
        assert!(after < before / 4.0, "before {before:.1}, after {after:.1}");
    }

    #[test]
    fn a_frame_of_the_wrong_size_is_left_untouched() {
        let mut denoiser = RnnoiseDenoiser::new();
        let mut frame = vec![123i16; 100];
        assert_eq!(denoiser.process(&mut frame), None);
        assert!(frame.iter().all(|s| *s == 123));
    }

    #[test]
    fn a_full_frame_reports_a_speech_probability() {
        let mut denoiser = RnnoiseDenoiser::new();
        let mut frame = noise(DENOISE_FRAME);
        let speech = denoiser.process(&mut frame);
        assert!(matches!(speech, Some(p) if (0.0..=1.0).contains(&p)));
    }

    const N: usize = DENOISE_FRAME;
    const THRESHOLD: f32 = -30.0;

    fn sine(frames: usize, amplitude: f32) -> Vec<i16> {
        (0..frames * N)
            .map(|i| (amplitude * (2.0 * PI * 4.0 * i as f32 / N as f32).sin()).round() as i16)
            .collect()
    }

    fn run(
        gate: &mut NoiseGate,
        audio: &mut [i16],
        threshold: Option<f32>,
        speech: Option<f32>,
    ) -> Vec<GateReading> {
        audio
            .chunks_mut(N)
            .map(|frame| gate.process(frame, threshold, speech))
            .collect()
    }

    #[test]
    fn disabled_gate_passes_audio_unchanged_and_undelayed() {
        let mut gate = NoiseGate::new();
        let original = sine(5, 3000.0);
        let mut audio = original.clone();
        let readings = run(&mut gate, &mut audio, None, Some(0.0));
        assert_eq!(audio, original);
        assert!(readings.iter().all(|r| r.open));
    }

    #[test]
    fn noise_below_the_threshold_is_silenced() {
        let mut gate = NoiseGate::new();
        let mut audio = noise(N * 50);
        let readings = run(&mut gate, &mut audio, Some(-20.0), Some(0.9));
        assert!(audio.iter().all(|s| *s == 0));
        assert!(readings.iter().all(|r| !r.open));
    }

    #[test]
    fn loud_speech_opens_and_output_is_delayed_by_the_lookahead() {
        let mut gate = NoiseGate::with_profile(GateProfile::DPDFNET);
        let original = sine(20, 10_000.0);
        let mut audio = original.clone();
        let readings = run(&mut gate, &mut audio, Some(THRESHOLD), None);
        assert!(readings.iter().all(|r| r.open));
        let delay = GateProfile::DPDFNET.lookahead_frames * N;
        assert!(audio[..delay].iter().all(|s| *s == 0));
        assert_eq!(audio[delay..], original[..original.len() - delay]);
    }

    #[test]
    fn loud_non_speech_does_not_open() {
        let mut gate = NoiseGate::with_profile(GateProfile::RNNOISE);
        let mut audio = sine(30, 10_000.0);
        let readings = run(&mut gate, &mut audio, Some(THRESHOLD), Some(0.1));
        assert!(readings.iter().all(|r| !r.open));
        assert!(audio.iter().all(|s| *s == 0));
    }

    #[test]
    fn without_a_speech_probability_only_the_level_decides() {
        let mut gate = NoiseGate::with_profile(GateProfile::DPDFNET);
        let mut loud = sine(5, 10_000.0);
        assert!(run(&mut gate, &mut loud, Some(THRESHOLD), None)[0].open);

        let mut gate = NoiseGate::with_profile(GateProfile::DPDFNET);
        let mut quiet = sine(5, 20.0);
        assert!(!run(&mut gate, &mut quiet, Some(THRESHOLD), None)[0].open);

        // Even if a low speech probability is passed, DPDFNet profile ignores it.
        let mut gate = NoiseGate::with_profile(GateProfile::DPDFNET);
        let mut loud_ignoring_prob = sine(5, 10_000.0);
        assert!(
            run(
                &mut gate,
                &mut loud_ignoring_prob,
                Some(THRESHOLD),
                Some(0.0)
            )[0]
            .open
        );
    }

    #[test]
    fn rnnoise_profile_rejects_isolated_clicks_and_opens_on_sustained_speech() {
        let mut gate = NoiseGate::with_profile(GateProfile::RNNOISE);
        // 1-frame and 2-frame loud clicks surrounded by silence must not open the gate.
        let mut one_click = [sine(1, 10_000.0), vec![0i16; N * 5]].concat();
        let readings = run(&mut gate, &mut one_click, Some(THRESHOLD), Some(0.95));
        assert!(readings.iter().all(|r| !r.open));
        assert!(one_click.iter().all(|&s| s == 0));

        let mut two_clicks = [sine(2, 10_000.0), vec![0i16; N * 5]].concat();
        let readings = run(&mut gate, &mut two_clicks, Some(THRESHOLD), Some(0.95));
        assert!(readings.iter().all(|r| !r.open));
        assert!(two_clicks.iter().all(|&s| s == 0));

        // 3+ consecutive voiced frames open on frame index 2 (the 3rd frame) with 2-frame lookahead.
        let original = sine(10, 10_000.0);
        let mut speech = original.clone();
        let readings = run(&mut gate, &mut speech, Some(THRESHOLD), Some(0.9));
        assert!(!readings[0].open);
        assert!(!readings[1].open);
        assert!(readings[2..].iter().all(|r| r.open));
        let delay = GateProfile::RNNOISE.lookahead_frames * N;
        assert!(speech[..delay].iter().all(|&s| s == 0));
        // After attack completes (240 samples inside frame 2), delayed audio matches input.
        assert_eq!(speech[delay + N..], original[N..original.len() - delay]);
    }

    #[test]
    fn switching_profile_resets_state_and_applies_new_lookahead() {
        let mut gate = NoiseGate::with_profile(GateProfile::DPDFNET);
        let mut loud = sine(3, 10_000.0);
        assert!(run(&mut gate, &mut loud, Some(THRESHOLD), None)[0].open);

        gate.set_profile(GateProfile::RNNOISE);
        assert_eq!(gate.profile(), GateProfile::RNNOISE);
        let mut click = [sine(1, 10_000.0), vec![0i16; N * 3]].concat();
        let readings = run(&mut gate, &mut click, Some(THRESHOLD), Some(0.9));
        assert!(readings.iter().all(|r| !r.open));
        assert!(click.iter().all(|&s| s == 0));
    }

    #[test]
    fn gate_holds_then_closes_with_a_smooth_release() {
        let mut gate = NoiseGate::with_profile(GateProfile::RNNOISE);
        let mut audio = vec![8000i16; N * 80];
        let (voiced, rest) = audio.split_at_mut(N * 10);
        run(&mut gate, voiced, Some(THRESHOLD), Some(0.9));
        let readings = run(&mut gate, rest, Some(THRESHOLD), Some(0.0));
        let open_frames = readings.iter().take_while(|r| r.open).count();
        assert_eq!(open_frames, HOLD_FRAMES as usize);
        assert!(readings[open_frames..].iter().all(|r| !r.open));

        let gains: Vec<f32> = rest.iter().map(|s| f32::from(*s) / 8000.0).collect();
        let tail = &gains[(HOLD_FRAMES as usize + GateProfile::RNNOISE.lookahead_frames) * N - 1..];
        assert!(tail.windows(2).all(|w| w[1] <= w[0]));
        let max_step = tail.windows(2).map(|w| w[0] - w[1]).fold(0.0, f32::max);
        assert!(max_step <= 1.0 / RELEASE_SAMPLES + 0.001, "step {max_step}");
        assert_eq!(*gains.last().unwrap_or(&1.0), 0.0);
    }

    #[test]
    fn hysteresis_keeps_an_open_gate_open_but_does_not_open_a_closed_one() {
        let between = 732i16;
        let mut gate = NoiseGate::new();
        let mut closed = vec![between; N * 40];
        assert!(
            run(&mut gate, &mut closed, Some(THRESHOLD), None)
                .iter()
                .all(|r| !r.open)
        );

        let mut gate = NoiseGate::new();
        let mut loud = vec![8000i16; N * 2];
        run(&mut gate, &mut loud, Some(THRESHOLD), None);
        let mut held = vec![between; N * 80];
        assert!(
            run(&mut gate, &mut held, Some(THRESHOLD), None)
                .iter()
                .all(|r| r.open)
        );
    }

    #[test]
    fn level_is_reported_in_dbfs() {
        let mut gate = NoiseGate::new();
        let mut audio = sine(1, 10_000.0);
        let reading = gate.process(&mut audio, Some(THRESHOLD), None);
        let expected = 20.0 * (10_000.0f32 / 2f32.sqrt() / 32768.0).log10();
        assert!(
            (reading.level_db - expected).abs() < 0.5,
            "{}",
            reading.level_db
        );

        let mut zeros = vec![0i16; N];
        assert_eq!(
            gate.process(&mut zeros, Some(THRESHOLD), None).level_db,
            -100.0
        );
    }

    #[test]
    fn gate_ignores_frames_of_the_wrong_size() {
        let mut gate = NoiseGate::new();
        let mut frame = vec![5i16; 100];
        let reading = gate.process(&mut frame, Some(THRESHOLD), Some(0.0));
        assert_eq!(
            reading,
            GateReading {
                level_db: -100.0,
                open: true
            }
        );
        assert!(frame.iter().all(|s| *s == 5));
    }

    fn rested(watch: &mut QuietWatch, frame: &[i16], limit_db: Option<f32>, count: u32) -> u32 {
        (0..count)
            .map(|_| u32::from(watch.rest(frame, limit_db)))
            .sum()
    }

    #[test]
    fn quiet_watch_rests_after_a_long_silence_and_wakes_at_once() {
        let quiet = [30i16; DENOISE_FRAME];
        let voice = [300i16; DENOISE_FRAME];
        let limit = Some(-50.0);
        let mut watch = QuietWatch::default();
        assert_eq!(rested(&mut watch, &quiet, limit, QUIET_AFTER_FRAMES), 0);
        assert_eq!(rested(&mut watch, &quiet, limit, 50), 50);
        assert!(!watch.rest(&voice, limit));
        assert_eq!(watch.take_skipped(), Some(quiet));
        assert_eq!(watch.take_skipped(), None);
        assert_eq!(rested(&mut watch, &quiet, limit, QUIET_AFTER_FRAMES), 0);
        assert!(watch.rest(&quiet, limit));
        assert!(!watch.rest(&quiet, None));
    }

    #[test]
    fn quiet_watch_never_rests_while_a_frame_could_open_the_gate() {
        let quiet = [30i16; DENOISE_FRAME];
        let mut watch = QuietWatch::default();
        assert_eq!(rested(&mut watch, &quiet, None, 1200), 0);
        assert_eq!(rested(&mut watch, &quiet, Some(-70.0), 1200), 0);
        for _ in 0..10 {
            assert_eq!(rested(&mut watch, &quiet, Some(-50.0), 400), 0);
            assert!(!watch.rest(&[300; DENOISE_FRAME], Some(-50.0)));
        }
    }
}
