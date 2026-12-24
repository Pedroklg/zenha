//! Supressão de ruído por rede neural DPDFNet-2 48 kHz em streaming via `tract-onnx`.

use std::f64::consts::{FRAC_PI_2, PI};
use std::io::Cursor;
use std::sync::{Arc, Mutex, PoisonError, Weak};
use std::time::Duration;

use realfft::num_complex::Complex;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use tract_onnx::prelude::*;

use crate::audio::noise::{DENOISE_FRAME, Denoiser};

const WINDOW: usize = 960;
const HOP: usize = DENOISE_FRAME;
const FREQ_BINS: usize = WINDOW / 2 + 1;
const SPEC_FLOATS: usize = FREQ_BINS * 2;
const STATE_LEN: usize = 56_436;
const PCM_SCALE: f32 = 32_768.0;

static MODEL_BYTES: &[u8] = include_bytes!("../../third_party/dpdfnet/dpdfnet2_48khz_hr.onnx");
static INIT_STATE_BYTES: &[u8] =
    include_bytes!("../../third_party/dpdfnet/dpdfnet2_48khz_hr.init_state.f32");

static SHARED_MODEL: Mutex<Weak<SharedDpdfnet>> = Mutex::new(Weak::new());

#[derive(Debug, thiserror::Error)]
pub enum DpdfnetError {
    #[error("could not load DPDFNet model: {0}")]
    ModelLoad(String),
    #[error("DPDFNet FFT failed: {0}")]
    Fft(String),
    #[error("DPDFNet inference failed: {0}")]
    Inference(String),
}

struct SharedDpdfnet {
    plan: Arc<TypedRunnableModel>,
    init_state: Arc<Tensor>,
    analysis_window: [f32; WINDOW],
    synthesis_window: [f32; WINDOW],
    rfft: Arc<dyn RealToComplex<f32>>,
    irfft: Arc<dyn ComplexToReal<f32>>,
}

impl SharedDpdfnet {
    fn get() -> Result<Arc<Self>, DpdfnetError> {
        Self::get_from(&SHARED_MODEL)
    }

    fn get_from(cache: &Mutex<Weak<Self>>) -> Result<Arc<Self>, DpdfnetError> {
        let mut slot = cache.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(shared) = slot.upgrade() {
            return Ok(shared);
        }
        let shared = Self::load().map_err(DpdfnetError::ModelLoad)?;
        *slot = Arc::downgrade(&shared);
        Ok(shared)
    }

    fn load() -> Result<Arc<Self>, String> {
        let mut cursor = Cursor::new(MODEL_BYTES);
        let plan = tract_onnx::onnx()
            .model_for_read(&mut cursor)
            .map_err(|err| format!("parse ONNX: {err}"))?
            .with_input_fact(0, f32::fact([1, 1, FREQ_BINS, 2]).into())
            .map_err(|err| format!("spec input fact: {err}"))?
            .with_input_fact(1, f32::fact([STATE_LEN]).into())
            .map_err(|err| format!("state input fact: {err}"))?
            .into_optimized()
            .map_err(|err| format!("optimize model: {err}"))?
            .into_runnable()
            .map_err(|err| format!("build runnable plan: {err}"))?;

        let expected_bytes = STATE_LEN * std::mem::size_of::<f32>();
        if INIT_STATE_BYTES.len() != expected_bytes {
            return Err(format!(
                "invalid init state size: expected {expected_bytes} bytes, got {}",
                INIT_STATE_BYTES.len()
            ));
        }
        let mut init_values = Vec::with_capacity(STATE_LEN);
        for chunk in INIT_STATE_BYTES.as_chunks::<4>().0 {
            init_values.push(f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
        }
        let init_state = Tensor::from_shape(&[STATE_LEN], &init_values)
            .map_err(|err| format!("init state tensor: {err}"))?
            .into_arc_tensor();

        let analysis_window = vorbis_window();
        let inv_window = 1.0 / WINDOW as f32;
        let mut synthesis_window = [0.0f32; WINDOW];
        for (dst, &w) in synthesis_window.iter_mut().zip(analysis_window.iter()) {
            *dst = w * inv_window;
        }

        let mut planner = RealFftPlanner::<f32>::new();
        let rfft = planner.plan_fft_forward(WINDOW);
        let irfft = planner.plan_fft_inverse(WINDOW);

        Ok(Arc::new(Self {
            plan,
            init_state,
            analysis_window,
            synthesis_window,
            rfft,
            irfft,
        }))
    }
}

fn vorbis_window() -> [f32; WINDOW] {
    let mut window = [0.0f32; WINDOW];
    for (n, slot) in window.iter_mut().enumerate() {
        let s = (PI * (n as f64 + 0.5) / WINDOW as f64).sin();
        *slot = (FRAC_PI_2 * s * s).sin() as f32;
    }
    window
}

pub struct DpdfnetDenoiser {
    shared: Arc<SharedDpdfnet>,
    state: Option<TValue>,
    spec_tensor: Arc<Tensor>,
    input_buf: [f32; WINDOW],
    windowed: [f32; WINDOW],
    ola: [f32; WINDOW],
    spectrum: Vec<Complex<f32>>,
    rfft_scratch: Vec<Complex<f32>>,
    irfft_scratch: Vec<Complex<f32>>,
    pcm_frame: [f32; HOP],
    primed: bool,
}

impl DpdfnetDenoiser {
    /// Loads the shared optimized model on first call and allocates per-stream state.
    pub fn new() -> Result<Self, DpdfnetError> {
        let shared = SharedDpdfnet::get()?;
        let spec_tensor = Tensor::zero::<f32>(&[1, 1, FREQ_BINS, 2])
            .map_err(|err| DpdfnetError::ModelLoad(format!("alloc spec tensor: {err}")))?
            .into_arc_tensor();
        let state = Some(shared.init_state.clone().into_tvalue());
        let spectrum = shared.rfft.make_output_vec();
        let rfft_scratch = shared.rfft.make_scratch_vec();
        let irfft_scratch = shared.irfft.make_scratch_vec();

        Ok(Self {
            shared,
            state,
            spec_tensor,
            input_buf: [0.0; WINDOW],
            windowed: [0.0; WINDOW],
            ola: [0.0; WINDOW],
            spectrum,
            rfft_scratch,
            irfft_scratch,
            pcm_frame: [0.0; HOP],
            primed: false,
        })
    }

    /// Processes one 480-sample frame in `[-1.0, 1.0]` in place.
    /// Returns `Ok(false)` on the first priming frame (which outputs silence) and `Ok(true)` once
    /// the first full 960-sample window has been processed.
    pub fn process_f32(&mut self, frame: &mut [f32]) -> Result<bool, DpdfnetError> {
        if frame.len() != HOP {
            return Ok(false);
        }
        if !self.primed {
            self.input_buf[..HOP].copy_from_slice(frame);
            self.primed = true;
            frame.fill(0.0);
            return Ok(false);
        }

        self.input_buf[HOP..].copy_from_slice(frame);
        for ((dst, &sample), &w) in self
            .windowed
            .iter_mut()
            .zip(self.input_buf.iter())
            .zip(self.shared.analysis_window.iter())
        {
            *dst = sample * w;
        }
        self.shared
            .rfft
            .process_with_scratch(
                &mut self.windowed,
                &mut self.spectrum,
                &mut self.rfft_scratch,
            )
            .map_err(|err| DpdfnetError::Fft(err.to_string()))?;

        // Reuse the input spec tensor without allocating once `SimpleState::reset_turn` dropped it.
        {
            let tensor = Arc::make_mut(&mut self.spec_tensor);
            let mut plain = tensor
                .try_as_plain_ram_mut()
                .map_err(|err| DpdfnetError::Inference(err.to_string()))?;
            let spec_slice = plain
                .as_slice_mut::<f32>()
                .map_err(|err| DpdfnetError::Inference(err.to_string()))?;
            for (dst, c) in spec_slice
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .zip(self.spectrum.iter())
            {
                dst[0] = c.re;
                dst[1] = c.im;
            }
        }

        let state_in = self
            .state
            .take()
            .unwrap_or_else(|| self.shared.init_state.clone().into_tvalue());
        let spec_in = TValue::from_const(Arc::clone(&self.spec_tensor));
        // Fresh plan state per frame: tract's `Scan` ops keep inner op state across calls on a
        // reused `SimpleState`, whereas DPDFNet carries all recurrent state explicitly in `state`.
        let run_result = self.shared.plan.run(tvec![spec_in, state_in]);
        let mut outputs = match run_result {
            Ok(outputs) => outputs,
            Err(err) => {
                self.state = Some(self.shared.init_state.clone().into_tvalue());
                return Err(DpdfnetError::Inference(err.to_string()));
            }
        };
        if outputs.len() < 2 {
            self.state = Some(self.shared.init_state.clone().into_tvalue());
            return Err(DpdfnetError::Inference(format!(
                "expected 2 outputs, got {}",
                outputs.len()
            )));
        }
        let next_state = outputs.remove(1);
        let spec_out = outputs.remove(0);
        self.state = Some(next_state);

        let plain_out = spec_out
            .try_as_plain_ram()
            .map_err(|err| DpdfnetError::Inference(err.to_string()))?;
        let out_slice = plain_out
            .as_slice::<f32>()
            .map_err(|err| DpdfnetError::Inference(err.to_string()))?;
        if out_slice.len() != SPEC_FLOATS {
            return Err(DpdfnetError::Inference(format!(
                "unexpected spec output length: expected {SPEC_FLOATS}, got {}",
                out_slice.len()
            )));
        }
        for (bin, pair) in self
            .spectrum
            .iter_mut()
            .zip(out_slice.as_chunks::<2>().0.iter())
        {
            *bin = Complex::new(pair[0], pair[1]);
        }
        // `realfft` validates that DC and Nyquist imaginary parts are strictly zero.
        self.spectrum[0].im = 0.0;
        self.spectrum[FREQ_BINS - 1].im = 0.0;

        self.shared
            .irfft
            .process_with_scratch(
                &mut self.spectrum,
                &mut self.windowed,
                &mut self.irfft_scratch,
            )
            .map_err(|err| DpdfnetError::Fft(err.to_string()))?;

        for ((acc, &sample), &w) in self
            .ola
            .iter_mut()
            .zip(self.windowed.iter())
            .zip(self.shared.synthesis_window.iter())
        {
            *acc += sample * w;
        }
        frame.copy_from_slice(&self.ola[..HOP]);
        self.ola.copy_within(HOP.., 0);
        self.ola[HOP..].fill(0.0);
        self.input_buf.copy_within(HOP.., 0);
        Ok(true)
    }

    pub fn process_i16(&mut self, frame: &mut [i16]) -> Result<(), DpdfnetError> {
        if frame.len() != HOP {
            return Ok(());
        }
        for (dst, &sample) in self.pcm_frame.iter_mut().zip(frame.iter()) {
            *dst = f32::from(sample) / PCM_SCALE;
        }
        let mut buf = self.pcm_frame;
        self.process_f32(&mut buf)?;
        for (dst, &sample) in frame.iter_mut().zip(buf.iter()) {
            *dst = (sample * PCM_SCALE).round().clamp(-32_768.0, 32_767.0) as i16;
        }
        Ok(())
    }
}

impl Denoiser for DpdfnetDenoiser {
    fn process(&mut self, frame: &mut [i16]) -> Option<f32> {
        if let Err(err) = self.process_i16(frame) {
            tracing::warn!(%err, "DPDFNet frame processing failed");
        }
        None
    }
}

const BUDGET_WARMUP_FRAMES: u32 = 5;
const BUDGET_WINDOW_FRAMES: usize = 20;
const BUDGET_MAX_AVG_MS: f64 = 6.0;
const BUDGET_SPIKE_MS: f64 = 9.0;
const BUDGET_MAX_SPIKE_STREAK: u32 = 5;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum FallbackTrigger {
    AverageExceeded { avg_ms: f64 },
    ConsecutiveSpikes { streak: u32, last_ms: f64 },
}

impl FallbackTrigger {
    pub fn reason(self) -> &'static str {
        match self {
            Self::AverageExceeded { .. } => "moving_average_exceeded",
            Self::ConsecutiveSpikes { .. } => "consecutive_frame_overruns",
        }
    }

    pub fn measured_ms(self) -> f64 {
        match self {
            Self::AverageExceeded { avg_ms } => avg_ms,
            Self::ConsecutiveSpikes { last_ms, .. } => last_ms,
        }
    }
}

/// Pure frame-time budget monitor that decides when DPDFNet must yield to RNNoise.
#[derive(Debug, Clone)]
pub struct BudgetGuard {
    seen: u32,
    spike_streak: u32,
    window: [f64; BUDGET_WINDOW_FRAMES],
    window_len: usize,
    window_head: usize,
}

impl BudgetGuard {
    pub fn new() -> Self {
        Self {
            seen: 0,
            spike_streak: 0,
            window: [0.0; BUDGET_WINDOW_FRAMES],
            window_len: 0,
            window_head: 0,
        }
    }

    pub fn record(&mut self, elapsed: Duration) -> Option<FallbackTrigger> {
        let ms = elapsed.as_secs_f64() * 1000.0;
        self.seen = self.seen.saturating_add(1);

        if ms > BUDGET_SPIKE_MS {
            self.spike_streak += 1;
            if self.spike_streak >= BUDGET_MAX_SPIKE_STREAK {
                return Some(FallbackTrigger::ConsecutiveSpikes {
                    streak: self.spike_streak,
                    last_ms: ms,
                });
            }
        } else {
            self.spike_streak = 0;
        }

        if self.seen <= BUDGET_WARMUP_FRAMES {
            return None;
        }

        self.window[self.window_head] = ms;
        self.window_head = (self.window_head + 1) % BUDGET_WINDOW_FRAMES;
        if self.window_len < BUDGET_WINDOW_FRAMES {
            self.window_len += 1;
        }
        if self.window_len == BUDGET_WINDOW_FRAMES {
            let avg_ms = self.window.iter().sum::<f64>() / BUDGET_WINDOW_FRAMES as f64;
            if avg_ms > BUDGET_MAX_AVG_MS {
                return Some(FallbackTrigger::AverageExceeded { avg_ms });
            }
        }
        None
    }
}

impl Default for BudgetGuard {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INPUT_1S_BYTES: &[u8] = include_bytes!("../../third_party/dpdfnet/testdata/input_1s.f32");
    const EXPECTED_1S_BYTES: &[u8] =
        include_bytes!("../../third_party/dpdfnet/testdata/expected_1s.f32");

    fn decode_f32_le(bytes: &[u8]) -> Vec<f32> {
        assert_eq!(bytes.len() % 4, 0);
        bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
            .collect()
    }

    #[test]
    fn reference_1s_matches_python_stream_enhancer_in_f32_and_i16() {
        let input = decode_f32_le(INPUT_1S_BYTES);
        let expected = decode_f32_le(EXPECTED_1S_BYTES);
        assert_eq!(input.len(), 48_000);
        assert_eq!(expected.len(), 47_520);

        let mut denoiser = DpdfnetDenoiser::new().expect("load DPDFNet model");
        let mut actual_f32 = Vec::with_capacity(expected.len());
        for chunk in input.as_chunks::<HOP>().0 {
            let mut frame = [0.0f32; HOP];
            frame.copy_from_slice(chunk);
            if denoiser.process_f32(&mut frame).expect("process f32 frame") {
                actual_f32.extend_from_slice(&frame);
            }
        }
        assert_eq!(actual_f32.len(), expected.len());
        let max_diff_f32 = actual_f32
            .iter()
            .zip(expected.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(
            max_diff_f32 < 1e-5,
            "f32 max diff against reference too high: {max_diff_f32}"
        );

        // Also verify the i16 Denoiser path: quantization error is bounded by i16 rounding
        // (1 LSB = 1/32768 ~= 3.05e-5) amplified modestly through the network.
        let mut denoiser_i16 = DpdfnetDenoiser::new().expect("load DPDFNet model");
        let mut actual_i16 = Vec::with_capacity(expected.len());
        for (idx, chunk) in input.as_chunks::<HOP>().0.iter().enumerate() {
            let mut frame = [0i16; HOP];
            for (dst, &s) in frame.iter_mut().zip(chunk.iter()) {
                *dst = (s * PCM_SCALE).round().clamp(-32_768.0, 32_767.0) as i16;
            }
            assert_eq!(denoiser_i16.process(&mut frame), None);
            if idx == 0 {
                assert!(frame.iter().all(|&s| s == 0));
            } else {
                actual_i16.extend(frame.iter().map(|&s| f32::from(s) / PCM_SCALE));
            }
        }
        assert_eq!(actual_i16.len(), expected.len());
        let max_diff_i16 = actual_i16
            .iter()
            .zip(expected.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(
            max_diff_i16 < 2e-3,
            "i16 max diff against reference too high: {max_diff_i16}"
        );
    }

    #[test]
    fn shared_model_is_reused_while_live_and_released_when_dropped() {
        let cache = Mutex::new(Weak::new());
        let first = SharedDpdfnet::get_from(&cache).expect("load first DPDFNet");
        let second = SharedDpdfnet::get_from(&cache).expect("reuse shared DPDFNet");
        assert!(Arc::ptr_eq(&first, &second));
        let weak = Arc::downgrade(&first);
        drop(first);
        assert!(weak.upgrade().is_some());
        drop(second);
        assert!(weak.upgrade().is_none());
    }

    #[test]
    fn wrong_size_frame_is_left_untouched() {
        let mut denoiser = DpdfnetDenoiser::new().expect("load DPDFNet model");
        let mut frame = vec![77i16; 100];
        assert_eq!(denoiser.process(&mut frame), None);
        assert!(frame.iter().all(|&s| s == 77));
    }

    fn ms(val: f64) -> Duration {
        Duration::from_secs_f64(val / 1000.0)
    }

    #[test]
    fn budget_guard_allows_normal_load_and_isolated_spikes() {
        let mut guard = BudgetGuard::new();
        // Cold-start spikes during warmup do not poison the average.
        assert_eq!(guard.record(ms(15.0)), None);
        assert_eq!(guard.record(ms(12.0)), None);
        for _ in 0..3 {
            assert_eq!(guard.record(ms(2.0)), None);
        }
        for _ in 0..100 {
            assert_eq!(guard.record(ms(2.2)), None);
        }
        // Up to 4 consecutive spikes stay below the 5-frame streak threshold.
        for _ in 0..4 {
            assert_eq!(guard.record(ms(9.5)), None);
        }
        assert_eq!(guard.record(ms(2.0)), None);
        // Sustained load right below the 6 ms average stays on DPDFNet.
        let mut steady = BudgetGuard::new();
        for _ in 0..50 {
            assert_eq!(steady.record(ms(5.8)), None);
        }
    }

    #[test]
    fn budget_guard_triggers_on_consecutive_overruns() {
        let mut guard = BudgetGuard::new();
        for _ in 0..4 {
            assert_eq!(guard.record(ms(9.2)), None);
        }
        let trigger = guard.record(ms(9.4));
        assert!(matches!(
            trigger,
            Some(FallbackTrigger::ConsecutiveSpikes { streak: 5, .. })
        ));
        assert_eq!(
            trigger.map(FallbackTrigger::reason),
            Some("consecutive_frame_overruns")
        );
    }

    #[test]
    fn budget_guard_triggers_when_moving_average_exceeds_limit() {
        let mut guard = BudgetGuard::new();
        for _ in 0..BUDGET_WARMUP_FRAMES {
            assert_eq!(guard.record(ms(6.5)), None);
        }
        for _ in 0..(BUDGET_WINDOW_FRAMES - 1) {
            assert_eq!(guard.record(ms(6.5)), None);
        }
        let trigger = guard.record(ms(6.5));
        assert!(matches!(
            trigger,
            Some(FallbackTrigger::AverageExceeded { avg_ms }) if (avg_ms - 6.5).abs() < 1e-6
        ));
        assert_eq!(
            trigger.map(FallbackTrigger::reason),
            Some("moving_average_exceeded")
        );
    }
}
