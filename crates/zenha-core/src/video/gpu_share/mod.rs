//! Screen share kept on the GPU: Windows Graphics Capture, the D3D11 video processor for
//! scaling and color conversion, and a hardware H.264 encoder from Media Foundation.
#![expect(
    unsafe_code,
    reason = "Direct3D 11, Windows Graphics Capture and Media Foundation are COM APIs without safe wrappers"
)]

mod capture;
mod convert;
mod encode;
mod fan_out;

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use livekit::webrtc::video_frame::{EncodedFrameType, EncodedVideoCodec, EncodedVideoFrame};
use livekit::webrtc::video_source::VideoResolution;
use tokio::sync::oneshot;
use windows::Win32::Foundation::{CloseHandle, HANDLE, HMODULE};
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BIND_RENDER_TARGET, D3D11_BIND_SHADER_RESOURCE, D3D11_CREATE_DEVICE_BGRA_SUPPORT,
    D3D11_CREATE_DEVICE_VIDEO_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
    ID3D11DeviceContext, ID3D11Multithread, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::IDXGIAdapter;
use windows::Win32::Media::MediaFoundation::{MFSTARTUP_LITE, MFShutdown, MFStartup};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Threading::{
    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateWaitableTimerExW, INFINITE, SetWaitableTimer,
    TIMER_ALL_ACCESS, WaitForSingleObject,
};
use windows::core::{Interface, PCWSTR};

use crate::api::SessionError;
use crate::video::capture::{CaptureEnd, FrameSource, Pacer};
use crate::video::{
    CaptureKind, CaptureTarget, FrameSlot, PreviewGate, SHARE_PREVIEW_INTERVAL,
    SHARE_PREVIEW_MAX_SIDE, VideoFrame, fit_within,
};

pub(crate) use fan_out::{SFU_SINK_ID, VideoFanOut};

const MF_VERSION: u32 = 0x0002_0070;
const KEEPALIVE: Duration = Duration::from_secs(1);
const STATS_WINDOW: Duration = Duration::from_secs(5);
const SOURCE_WAIT_STEP: Duration = Duration::from_millis(10);
const RESIZE_SETTLE: Duration = Duration::from_millis(250);
const MIN_SIDE: u32 = 64;
const ENCODER_RING: usize = 4;
const LATENCY_CAPACITY: usize = 320;
const MAX_IN_FLIGHT_TIMESTAMPS: usize = 16;
const ADAPTED_LOW_FPS: u32 = 30;
const GOVERNOR_EVAL_WINDOW: Duration = Duration::from_secs(1);
const GOVERNOR_MAX_IDLE_GAP: Duration = Duration::from_millis(500);
const GOVERNOR_MIN_SAMPLES: usize = 3;
const GOVERNOR_DOWN_STREAK: Duration = Duration::from_secs(3);
const GOVERNOR_UP_STREAK: Duration = Duration::from_secs(10);
const GOVERNOR_UP_BUDGET_RATIO: f64 = 0.60;
const RATE_GUARD_TOLERANCE: f64 = 1.2;
const RATE_GUARD_CAPACITY_SECS: f64 = 0.75;

#[derive(Debug, thiserror::Error)]
pub(crate) enum GpuError {
    #[error("{step}: {source}")]
    Windows {
        step: &'static str,
        source: windows::core::Error,
    },
    #[error("{0}")]
    Unsupported(&'static str),
}

trait Step<T> {
    fn step(self, step: &'static str) -> Result<T, GpuError>;
}

impl<T> Step<T> for windows::core::Result<T> {
    fn step(self, step: &'static str) -> Result<T, GpuError> {
        self.map_err(|source| GpuError::Windows { step, source })
    }
}

/// On unless `ZENHA_GPU_SHARE=0`.
pub(crate) fn enabled() -> bool {
    std::env::var_os("ZENHA_GPU_SHARE").is_none_or(|value| value != "0")
}

/// GPU encoder backend requested via `ZENHA_GPU_ENCODER`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum GpuEncoderPreference {
    #[default]
    Auto,
    Mft,
    Amf,
    Nvenc,
}

impl GpuEncoderPreference {
    /// Parses a `ZENHA_GPU_ENCODER` value (trimmed, ASCII case-insensitive).
    /// Empty strings select `Auto`; unknown values return `None`.
    pub(crate) fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "" | "auto" => Some(Self::Auto),
            "mft" | "mf" => Some(Self::Mft),
            "amf" => Some(Self::Amf),
            "nvenc" => Some(Self::Nvenc),
            _ => None,
        }
    }

    pub(crate) fn from_env() -> Self {
        let Ok(raw) = std::env::var("ZENHA_GPU_ENCODER") else {
            return Self::Auto;
        };
        match Self::parse(&raw) {
            Some(choice) => choice,
            None => {
                tracing::warn!(
                    value = %raw,
                    "unknown ZENHA_GPU_ENCODER value, falling back to auto"
                );
                Self::Auto
            }
        }
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Mft => "mft",
            Self::Amf => "amf",
            Self::Nvenc => "nvenc",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum GpuTarget {
    /// libwebrtc screen id: the `EnumDisplayDevices` index.
    Monitor(u32),
    /// libwebrtc window id: the `HWND`.
    Window(isize),
}

impl GpuTarget {
    pub(crate) fn new(kind: CaptureKind, source_id: u64) -> Option<Self> {
        match kind {
            CaptureKind::Screen => u32::try_from(source_id).ok().map(Self::Monitor),
            CaptureKind::Window => isize::try_from(source_id).ok().map(Self::Window),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct GpuShareConfig {
    pub target: GpuTarget,
    pub max_size: (u32, u32),
    pub fps: u32,
    pub bitrate_bps: u64,
}

/// Where the share thread delivers its encoded frames and local preview.
pub(crate) struct ShareOutput {
    pub fan_out: Arc<VideoFanOut>,
    pub preview: FrameSlot,
    pub ui_visible: Arc<AtomicBool>,
    pub on_end: Box<dyn FnOnce(CaptureEnd) + Send>,
    pub on_fps_adapted: Box<dyn FnMut(u32) + Send>,
}

pub(crate) type SizeReport = Result<(u32, u32), String>;

/// Capture, conversion and encoding thread; stopping it ends the share.
pub(crate) struct GpuShare {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl GpuShare {
    pub(crate) fn start(
        config: GpuShareConfig,
        output: ShareOutput,
        size_tx: oneshot::Sender<SizeReport>,
    ) -> Result<Self, SessionError> {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = std::thread::Builder::new()
            .name("gpu-share".to_owned())
            .spawn(move || run(config, &flag, output, size_tx))
            .map_err(|err| SessionError::Video(format!("could not start the GPU share: {err}")))?;
        Ok(Self {
            stop,
            thread: Some(thread),
        })
    }

    fn halt(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::error!("gpu share thread panicked");
        }
    }
}

impl Drop for GpuShare {
    fn drop(&mut self) {
        self.halt();
    }
}

impl FrameSource for GpuShare {
    fn list_targets(&mut self) -> Result<Vec<CaptureTarget>, SessionError> {
        Ok(Vec::new())
    }

    fn start(
        &mut self,
        _target: &CaptureTarget,
        _fps: u32,
        _sink: Box<dyn crate::video::capture::FrameSink>,
    ) -> Result<(), SessionError> {
        Err(SessionError::Video(
            "the GPU share starts on its own".to_owned(),
        ))
    }

    fn stop(&mut self) {
        self.halt();
    }

    fn capture_thumbnail(
        &mut self,
        _target: &CaptureTarget,
        _max_side: u32,
        _timeout: Duration,
    ) -> Result<VideoFrame, SessionError> {
        Err(SessionError::Video(
            "the GPU share has no thumbnails".to_owned(),
        ))
    }
}

struct HighResTimer(Option<HANDLE>);

impl HighResTimer {
    fn new() -> Self {
        // SAFETY: unnamed high-resolution waitable timer without security attributes; closed in `Drop`.
        let handle = unsafe {
            CreateWaitableTimerExW(
                None,
                PCWSTR::null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS.0,
            )
        }
        .ok();
        Self(handle)
    }

    fn sleep(&self, duration: Duration) {
        if duration.is_zero() {
            return;
        }
        let Some(handle) = self.0 else {
            std::thread::sleep(duration);
            return;
        };
        let ticks = i64::try_from((duration.as_nanos() / 100).max(1)).unwrap_or(i64::MAX);
        let due_time = -ticks;
        // SAFETY: `handle` is a valid waitable timer owned by `self` and `due_time` is a live local.
        let armed = unsafe { SetWaitableTimer(handle, &due_time, 0, None, None, false) }.is_ok();
        if armed {
            // SAFETY: `handle` is a valid armed waitable timer; waiting blocks until it signals.
            unsafe {
                let _ = WaitForSingleObject(handle, INFINITE);
            }
        } else {
            std::thread::sleep(duration);
        }
    }
}

impl Drop for HighResTimer {
    fn drop(&mut self) {
        if let Some(handle) = self.0.take() {
            // SAFETY: `handle` was returned by `CreateWaitableTimerExW` and is closed once here.
            unsafe {
                let _ = CloseHandle(handle);
            }
        }
    }
}

struct Runtime;

impl Runtime {
    fn enter() -> Result<Self, GpuError> {
        // SAFETY: called once at the start of this thread, balanced by `CoUninitialize` in `Drop`.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }
            .ok()
            .step("CoInitializeEx")?;
        // SAFETY: Media Foundation startup with the SDK version, balanced by `MFShutdown` in `Drop`.
        if let Err(source) = unsafe { MFStartup(MF_VERSION, MFSTARTUP_LITE) } {
            // SAFETY: balances the successful `CoInitializeEx` above on this thread.
            unsafe { CoUninitialize() };
            return Err(GpuError::Windows {
                step: "MFStartup",
                source,
            });
        }
        Ok(Self)
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        // SAFETY: balances `MFStartup` and `CoInitializeEx` from `enter` on the same thread.
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}

fn create_device() -> Result<(ID3D11Device, ID3D11DeviceContext), GpuError> {
    let mut device = None;
    let mut context = None;
    // SAFETY: the out pointers refer to live locals; no adapter means the default hardware one.
    unsafe {
        D3D11CreateDevice(
            None::<&IDXGIAdapter>,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT,
            Some(&[D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_11_0]),
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            Some(&mut context),
        )
    }
    .step("D3D11CreateDevice")?;
    let (Some(device), Some(context)) = (device, context) else {
        return Err(GpuError::Unsupported(
            "D3D11CreateDevice returned no device",
        ));
    };
    let multithread: ID3D11Multithread = context.cast().step("ID3D11Multithread")?;
    // SAFETY: plain setter on a live interface; the encoder uses the device from its own threads.
    let _ = unsafe { multithread.SetMultithreadProtected(true) };
    Ok((device, context))
}

/// Published size for a source: within the preset, even, and not degenerate.
fn output_size(source: (u32, u32), max: (u32, u32)) -> (u32, u32) {
    let (width, height) = fit_within(source.0, source.1, max.0, max.1);
    ((width & !1).max(MIN_SIDE), (height & !1).max(MIN_SIDE))
}

/// Waits for a new capture size to settle before the pipeline is rebuilt for it.
#[derive(Default)]
struct ResizeWatch {
    pending: Option<((u32, u32), Instant)>,
}

impl ResizeWatch {
    fn observe(&mut self, current: (u32, u32), content: (u32, u32), now: Instant) {
        if content == current || content.0 < 2 || content.1 < 2 {
            self.pending = None;
        } else if self.pending.is_none_or(|(size, _)| size != content) {
            self.pending = Some((content, now));
        }
    }

    fn due(&mut self, now: Instant) -> bool {
        let due = self
            .pending
            .is_some_and(|(_, since)| now.saturating_duration_since(since) >= RESIZE_SETTLE);
        if due {
            self.pending = None;
        }
        due
    }
}

struct Pipeline {
    capture: capture::ScreenCapture,
    input: ID3D11Texture2D,
    converter: convert::Converter,
    encoder: encode::Encoder,
    preview: convert::Preview,
    out_size: (u32, u32),
}

impl Pipeline {
    fn new(
        device: &ID3D11Device,
        context: &ID3D11DeviceContext,
        config: &GpuShareConfig,
    ) -> Result<Self, GpuError> {
        let requested_encoder = GpuEncoderPreference::from_env();
        if matches!(
            requested_encoder,
            GpuEncoderPreference::Amf | GpuEncoderPreference::Nvenc
        ) {
            tracing::warn!(
                requested = requested_encoder.as_str(),
                "requested GPU encoder backend is not available yet, using Media Foundation MFT"
            );
        }
        let capture = capture::ScreenCapture::new(device, config.target, config.fps)?;
        let source = capture.size();
        let input = convert::texture(
            device,
            source,
            DXGI_FORMAT_B8G8R8A8_UNORM,
            (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32,
        )?;
        let out_size = output_size(source, config.max_size);
        let converter = convert::Converter::new(
            device,
            context,
            &input,
            (source, out_size),
            config.fps,
            (convert::Output::Nv12, ENCODER_RING),
        )?;
        let encoder = encode::Encoder::new(device, out_size, config.fps, config.bitrate_bps)?;
        let preview_size = fit_within(
            source.0,
            source.1,
            SHARE_PREVIEW_MAX_SIDE,
            SHARE_PREVIEW_MAX_SIDE,
        );
        let preview = convert::Preview::new(device, context, &input, source, preview_size)?;
        tracing::info!(
            source_width = source.0,
            source_height = source.1,
            published_width = out_size.0,
            published_height = out_size.1,
            encoder = %encoder.name(),
            codec = encoder.codec_label(),
            requested_encoder = requested_encoder.as_str(),
            rate_control = encoder.effective_rate_control(),
            mean_bitrate = encoder.effective_mean_bitrate(),
            "gpu share pipeline ready"
        );
        Ok(Self {
            capture,
            input,
            converter,
            encoder,
            preview,
            out_size,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct LatencyPercentiles {
    p50_ms: f64,
    p95_ms: f64,
    p99_ms: f64,
}

/// Reusable sample buffer for nearest-rank latency percentiles across a stats window.
struct LatencyRecorder {
    samples_us: Vec<u64>,
}

impl Default for LatencyRecorder {
    fn default() -> Self {
        Self {
            samples_us: Vec::with_capacity(LATENCY_CAPACITY),
        }
    }
}

impl LatencyRecorder {
    fn len(&self) -> usize {
        self.samples_us.len()
    }

    fn record(&mut self, duration: Duration) {
        self.samples_us
            .push(u64::try_from(duration.as_micros()).unwrap_or(u64::MAX));
    }

    fn record_ms(&mut self, ms: f64) {
        let us = (ms.max(0.0) * 1000.0).round() as u64;
        self.samples_us.push(us);
    }

    fn percentiles(&mut self) -> LatencyPercentiles {
        if self.samples_us.is_empty() {
            return LatencyPercentiles {
                p50_ms: 0.0,
                p95_ms: 0.0,
                p99_ms: 0.0,
            };
        }
        self.samples_us.sort_unstable();
        LatencyPercentiles {
            p50_ms: self.rank_ms(50),
            p95_ms: self.rank_ms(95),
            p99_ms: self.rank_ms(99),
        }
    }

    fn rank_ms(&self, pct: usize) -> f64 {
        let len = self.samples_us.len();
        let idx = (len.saturating_mul(pct))
            .div_ceil(100)
            .saturating_sub(1)
            .min(len - 1);
        self.samples_us[idx] as f64 / 1000.0
    }

    fn clear(&mut self) {
        self.samples_us.clear();
    }
}

/// Correlates submitted frame timestamps with completed encoded outputs to measure real encode time.
#[derive(Default)]
struct InFlightTimestamps {
    entries: VecDeque<(i64, Instant)>,
}

impl InFlightTimestamps {
    fn push(&mut self, time_us: i64, submitted_at: Instant) {
        if self.entries.len() >= MAX_IN_FLIGHT_TIMESTAMPS {
            self.entries.pop_front();
        }
        self.entries.push_back((time_us, submitted_at));
    }

    fn take(&mut self, output_time_us: i64) -> Option<Instant> {
        if let Some(pos) = self.entries.iter().position(|&(t, _)| t == output_time_us) {
            for _ in 0..pos {
                self.entries.pop_front();
            }
            return self.entries.pop_front().map(|(_, at)| at);
        }
        self.entries.pop_front().map(|(_, at)| at)
    }

    fn clear(&mut self) {
        self.entries.clear();
    }
}

/// Adapts the target send rate between `base_fps` and 30 fps with hysteresis based on p95 encode time.
struct FpsGovernor {
    base_fps: u32,
    current_fps: u32,
    down_threshold_ms: f64,
    up_threshold_ms: f64,
    window_start: Option<Instant>,
    last_sample_at: Option<Instant>,
    samples: LatencyRecorder,
    bad_since: Option<Instant>,
    good_since: Option<Instant>,
}

impl FpsGovernor {
    fn new(base_fps: u32) -> Self {
        let budget_ms = 1000.0 / f64::from(base_fps.max(1));
        Self {
            base_fps,
            current_fps: base_fps,
            down_threshold_ms: budget_ms,
            up_threshold_ms: budget_ms * GOVERNOR_UP_BUDGET_RATIO,
            window_start: None,
            last_sample_at: None,
            samples: LatencyRecorder::default(),
            bad_since: None,
            good_since: None,
        }
    }

    fn current_fps(&self) -> u32 {
        self.current_fps
    }

    /// Observes one frame's encode duration in ms and returns `Some(new_fps)` on a rate change.
    fn observe(&mut self, encode_ms: f64, now: Instant) -> Option<u32> {
        if self.base_fps <= ADAPTED_LOW_FPS || !encode_ms.is_finite() || encode_ms < 0.0 {
            return None;
        }
        let encode_dur = Duration::from_micros((encode_ms * 1000.0).round() as u64);
        if self.last_sample_at.is_some_and(|last| {
            now.saturating_duration_since(last)
                .saturating_sub(encode_dur)
                > GOVERNOR_MAX_IDLE_GAP
        }) {
            self.samples.clear();
            self.window_start = None;
            self.bad_since = None;
            self.good_since = None;
        }
        self.last_sample_at = Some(now);

        let Some(win_start) = self.window_start else {
            self.window_start = Some(now);
            self.samples.record_ms(encode_ms);
            return None;
        };

        if now.saturating_duration_since(win_start) < GOVERNOR_EVAL_WINDOW {
            self.samples.record_ms(encode_ms);
            return None;
        }

        if self.samples.len() < GOVERNOR_MIN_SAMPLES {
            self.samples.clear();
            self.window_start = Some(now);
            self.bad_since = None;
            self.good_since = None;
            self.samples.record_ms(encode_ms);
            return None;
        }

        let p95_ms = self.samples.percentiles().p95_ms;
        self.samples.clear();

        if let Some(next_fps) = self.evaluate_window(p95_ms, win_start, now) {
            self.current_fps = next_fps;
            self.bad_since = None;
            self.good_since = None;
            // Start the next window on the first post-transition frame so the trigger sample
            // from the previous cadence does not bias the new cadence's initial window.
            self.window_start = None;
            return Some(next_fps);
        }

        self.window_start = Some(now);
        self.samples.record_ms(encode_ms);
        None
    }

    fn evaluate_window(&mut self, p95_ms: f64, win_start: Instant, now: Instant) -> Option<u32> {
        if self.current_fps > ADAPTED_LOW_FPS {
            self.good_since = None;
            if p95_ms > self.down_threshold_ms {
                let since = *self.bad_since.get_or_insert(win_start);
                if now.saturating_duration_since(since) >= GOVERNOR_DOWN_STREAK {
                    return Some(ADAPTED_LOW_FPS);
                }
            } else {
                self.bad_since = None;
            }
        } else {
            self.bad_since = None;
            if p95_ms < self.up_threshold_ms {
                let since = *self.good_since.get_or_insert(win_start);
                if now.saturating_duration_since(since) >= GOVERNOR_UP_STREAK {
                    return Some(self.base_fps);
                }
            } else {
                self.good_since = None;
            }
        }
        None
    }
}

/// Decides which pacer slots are submitted to the encoder when the send rate is throttled.
struct SubmitThrottle {
    base_fps: u32,
    base_interval: Duration,
    last_submitted_slot: Option<Instant>,
}

impl SubmitThrottle {
    fn new(base_fps: u32, base_interval: Duration) -> Self {
        Self {
            base_fps,
            base_interval,
            last_submitted_slot: None,
        }
    }

    fn should_submit(
        &self,
        target_fps: u32,
        slot_time: Instant,
        fresh: bool,
        force_key: bool,
        due: bool,
    ) -> bool {
        if force_key || due {
            return true;
        }
        if !fresh {
            return false;
        }
        if target_fps >= self.base_fps {
            return true;
        }
        let stride = (self.base_fps / target_fps.max(1)).max(1);
        let min_gap = self.base_interval * stride;
        self.last_submitted_slot
            .is_none_or(|prev| slot_time.saturating_duration_since(prev) >= min_gap)
    }

    fn mark_submitted(&mut self, slot_time: Instant) {
        self.last_submitted_slot = Some(slot_time);
    }

    fn reset(&mut self) {
        self.last_submitted_slot = None;
    }
}

/// Token-bucket bitrate guard that skips non-essential submits when an encoder overshoots target.
struct RateGuard {
    target_bitrate_bps: u64,
    tokens_bytes: f64,
    last_refill: Option<Instant>,
}

impl RateGuard {
    fn new(target_bitrate_bps: u64) -> Self {
        let mut guard = Self {
            target_bitrate_bps,
            tokens_bytes: 0.0,
            last_refill: None,
        };
        guard.tokens_bytes = guard.capacity_bytes();
        guard
    }

    fn capacity_bytes(&self) -> f64 {
        (self.target_bitrate_bps as f64 / 8.0) * RATE_GUARD_CAPACITY_SECS
    }

    fn fill_rate_bytes_per_sec(&self) -> f64 {
        (self.target_bitrate_bps as f64 / 8.0) * RATE_GUARD_TOLERANCE
    }

    fn refill(&mut self, now: Instant) {
        if self.target_bitrate_bps == 0 {
            self.last_refill = Some(now);
            return;
        }
        let cap = self.capacity_bytes();
        if let Some(prev) = self.last_refill {
            let dt = now.saturating_duration_since(prev).as_secs_f64();
            if dt > 0.0 {
                self.tokens_bytes =
                    (self.tokens_bytes + dt * self.fill_rate_bytes_per_sec()).min(cap);
            }
        }
        self.last_refill = Some(now);
    }

    /// Keeps the debt: the target drops exactly when the link is congested.
    fn set_target(&mut self, target_bitrate_bps: u64) {
        self.target_bitrate_bps = target_bitrate_bps;
        self.tokens_bytes = self.tokens_bytes.min(self.capacity_bytes());
    }

    fn reset(&mut self) {
        self.tokens_bytes = self.capacity_bytes();
        self.last_refill = None;
    }

    fn allow_submit(&mut self, now: Instant, force_key: bool, due: bool) -> bool {
        self.refill(now);
        if force_key || due || self.target_bitrate_bps == 0 {
            return true;
        }
        self.tokens_bytes >= 0.0
    }

    fn record_output(&mut self, bytes: usize, now: Instant) {
        self.refill(now);
        if self.target_bitrate_bps == 0 {
            return;
        }
        let floor = -self.fill_rate_bytes_per_sec();
        self.tokens_bytes = (self.tokens_bytes - bytes as f64).max(floor);
    }
}

#[derive(Default)]
struct Stats {
    captured: u64,
    submitted: u64,
    skipped: u64,
    rate_skipped: u64,
    encoded: u64,
    keyframes: u64,
    bytes: u64,
    target_bitrate_bps: u64,
    active_sinks: usize,
    busy: Duration,
    last_output: Option<Instant>,
    max_gap: Duration,
    encode_latency: LatencyRecorder,
}

impl Stats {
    fn log(&mut self, window: Duration, encoder: &str, codec: &str, target_fps: u32) {
        let secs = window.as_secs_f64().max(0.001);
        let busy_ms = self.busy.as_secs_f64() * 1000.0 / self.submitted.max(1) as f64;
        let pct = self.encode_latency.percentiles();
        tracing::info!(
            encoder,
            codec,
            target_fps,
            captured = self.captured,
            submitted = self.submitted,
            skipped = self.skipped,
            rate_skipped = self.rate_skipped,
            encoded = self.encoded,
            keyframes = self.keyframes,
            kbps = (self.bytes as f64 * 8.0 / secs / 1000.0).round(),
            target_kbps = (self.target_bitrate_bps as f64 / 1000.0).round(),
            active_sinks = self.active_sinks,
            avg_submit_ms = format_args!("{busy_ms:.2}"),
            encode_p50_ms = format_args!("{:.2}", pct.p50_ms),
            encode_p95_ms = format_args!("{:.2}", pct.p95_ms),
            encode_p99_ms = format_args!("{:.2}", pct.p99_ms),
            max_gap_ms = self.max_gap.as_millis(),
            window_secs = format_args!("{secs:.1}"),
            "gpu share stats"
        );
        self.reset();
    }

    fn reset(&mut self) {
        self.captured = 0;
        self.submitted = 0;
        self.skipped = 0;
        self.rate_skipped = 0;
        self.encoded = 0;
        self.keyframes = 0;
        self.bytes = 0;
        self.busy = Duration::ZERO;
        self.last_output = None;
        self.max_gap = Duration::ZERO;
        self.encode_latency.clear();
    }
}

fn run(
    config: GpuShareConfig,
    stop: &AtomicBool,
    output: ShareOutput,
    size_tx: oneshot::Sender<SizeReport>,
) {
    let _runtime = match Runtime::enter() {
        Ok(runtime) => runtime,
        Err(err) => {
            let _ = size_tx.send(Err(err.to_string()));
            return;
        }
    };
    let started = create_device().and_then(|(device, context)| {
        let pipeline = Pipeline::new(&device, &context, &config)?;
        Ok((device, context, pipeline))
    });
    let (device, context, pipeline) = match started {
        Ok(started) => started,
        Err(err) => {
            let _ = size_tx.send(Err(err.to_string()));
            return;
        }
    };
    if size_tx.send(Ok(pipeline.out_size)).is_err() {
        return;
    }
    while !output.fan_out.has_active_sinks() {
        if stop.load(Ordering::SeqCst) {
            return;
        }
        std::thread::sleep(SOURCE_WAIT_STEP);
    }
    let mut share = Share {
        config,
        device,
        context,
        pipeline: Some(pipeline),
        fan_out: output.fan_out,
        preview: output.preview,
        preview_gate: PreviewGate::new(SHARE_PREVIEW_INTERVAL),
        ui_visible: output.ui_visible,
        on_fps_adapted: output.on_fps_adapted,
    };
    let end = match share.run(stop) {
        Ok(None) => return,
        Ok(Some(end)) => end,
        Err(err) => CaptureEnd::Failed(err.to_string()),
    };
    if !stop.load(Ordering::SeqCst) {
        tracing::warn!(reason = %end, "gpu share ended by itself");
        (output.on_end)(end);
    }
}

struct Share {
    config: GpuShareConfig,
    device: ID3D11Device,
    context: ID3D11DeviceContext,
    pipeline: Option<Pipeline>,
    fan_out: Arc<VideoFanOut>,
    preview: FrameSlot,
    preview_gate: PreviewGate,
    ui_visible: Arc<AtomicBool>,
    on_fps_adapted: Box<dyn FnMut(u32) + Send>,
}

impl Share {
    /// Runs until stopped (`None`) or until the target goes away.
    fn run(&mut self, stop: &AtomicBool) -> Result<Option<CaptureEnd>, GpuError> {
        let start = Instant::now();
        let mut pacer = Pacer::new(self.config.fps, start);
        let timer = HighResTimer::new();
        let mut stats = Stats {
            target_bitrate_bps: self.config.bitrate_bps,
            ..Stats::default()
        };
        let mut in_flight = InFlightTimestamps::default();
        let mut governor = FpsGovernor::new(self.config.fps);
        let mut submit_throttle = SubmitThrottle::new(self.config.fps, pacer.interval());
        let mut rate_guard = RateGuard::new(self.config.bitrate_bps);
        let mut rate_guard_logged = false;
        let mut window_start = start;
        let mut last_submit: Option<Instant> = None;
        let mut force_key = true;
        let mut resize = ResizeWatch::default();
        while !stop.load(Ordering::SeqCst) {
            let slot_time = pacer.slot_time();
            timer.sleep(pacer.until_next(Instant::now()));
            let Some(pipeline) = self.pipeline.as_mut() else {
                return Err(GpuError::Unsupported("gpu share pipeline missing"));
            };
            if pipeline.capture.closed() {
                return Ok(Some(CaptureEnd::TargetClosed));
            }
            let controls = self.fan_out.poll_controls(self.config.bitrate_bps);
            force_key |= controls.force_keyframe;
            stats.active_sinks = controls.active_sinks;
            if let Some(target_bps) = controls.target_bitrate_bps {
                stats.target_bitrate_bps = target_bps;
                pipeline.encoder.set_bitrate(target_bps);
                rate_guard.set_target(target_bps);
            }
            let captured = pipeline
                .capture
                .copy_latest(&self.context, &pipeline.input)?;
            let now = Instant::now();
            if let Some(content) = captured {
                stats.captured += 1;
                resize.observe(pipeline.capture.size(), content, now);
            }
            if resize.due(now) {
                self.pipeline = None;
                self.pipeline = Some(Pipeline::new(&self.device, &self.context, &self.config)?);
                force_key = true;
                last_submit = None;
                submit_throttle.reset();
                rate_guard.reset();
                in_flight.clear();
                continue;
            }
            let fresh = captured.is_some();
            if fresh {
                self.push_preview(now);
            }
            let Some(pipeline) = self.pipeline.as_mut() else {
                return Err(GpuError::Unsupported("gpu share pipeline missing"));
            };
            let due = last_submit.is_none_or(|at| at.elapsed() >= KEEPALIVE);
            let began = Instant::now();
            let outputs = if controls.active_sinks == 0 {
                force_key = true;
                rate_guard.reset();
                pipeline.encoder.poll()?
            } else if submit_throttle.should_submit(
                governor.current_fps(),
                slot_time,
                fresh,
                force_key,
                due,
            ) {
                if rate_guard.allow_submit(began, force_key, due) {
                    let texture = pipeline.converter.convert()?;
                    let timestamp =
                        i64::try_from(start.elapsed().as_nanos() / 100).unwrap_or(i64::MAX);
                    let encode_start = Instant::now();
                    let (outputs, accepted) =
                        pipeline.encoder.encode(&texture, timestamp, force_key)?;
                    if accepted {
                        in_flight.push(timestamp / 10, encode_start);
                        stats.submitted += 1;
                        stats.busy += began.elapsed();
                        force_key = false;
                        last_submit = Some(Instant::now());
                        submit_throttle.mark_submitted(slot_time);
                    } else {
                        stats.skipped += 1;
                    }
                    outputs
                } else {
                    stats.rate_skipped += 1;
                    if !rate_guard_logged {
                        rate_guard_logged = true;
                        tracing::info!(
                            encoder = %pipeline.encoder.name(),
                            target_kbps = (stats.target_bitrate_bps as f64 / 1000.0).round(),
                            "gpu share rate guard active"
                        );
                    }
                    pipeline.encoder.poll()?
                }
            } else {
                pipeline.encoder.poll()?
            };
            let (width, height) = pipeline.out_size;
            for output in outputs {
                stats.encoded += 1;
                let sent = Instant::now();
                if let Some(submitted_at) = in_flight.take(output.time_us) {
                    let encode_time = sent.saturating_duration_since(submitted_at);
                    stats.encode_latency.record(encode_time);
                    let prev_fps = governor.current_fps();
                    if let Some(next_fps) =
                        governor.observe(encode_time.as_secs_f64() * 1000.0, sent)
                    {
                        tracing::info!(
                            from_fps = prev_fps,
                            to_fps = next_fps,
                            "gpu share fps adapted"
                        );
                        (self.on_fps_adapted)(next_fps);
                    }
                }
                if let Some(previous) = stats.last_output.replace(sent) {
                    stats.max_gap = stats.max_gap.max(sent - previous);
                }
                stats.keyframes += u64::from(output.keyframe);
                stats.bytes += output.data.len() as u64;
                if controls.active_sinks > 0 {
                    rate_guard.record_output(output.data.len(), sent);
                }
                self.fan_out.send_frame(&EncodedVideoFrame {
                    codec: EncodedVideoCodec::H264,
                    payload: &output.data,
                    timestamp_us: output.time_us,
                    frame_type: if output.keyframe {
                        EncodedFrameType::Key
                    } else {
                        EncodedFrameType::Delta
                    },
                    resolution: VideoResolution { width, height },
                    frame_metadata: None,
                });
            }
            let now = Instant::now();
            pacer.finish_slot(now);
            if now.duration_since(window_start) >= STATS_WINDOW {
                stats.log(
                    now.duration_since(window_start),
                    pipeline.encoder.name(),
                    pipeline.encoder.codec_label(),
                    governor.current_fps(),
                );
                window_start = now;
            }
        }
        Ok(None)
    }

    fn push_preview(&mut self, now: Instant) {
        if !self.ui_visible.load(Ordering::Relaxed) || !self.preview_gate.take(now) {
            return;
        }
        let Some(pipeline) = self.pipeline.as_mut() else {
            return;
        };
        let (width, height) = pipeline.preview.size();
        let mut result = Ok(());
        let (preview, context) = (&mut pipeline.preview, &self.context);
        self.preview
            .push_with(width, height, |dst| result = preview.read(context, dst));
        if let Err(err) = result {
            tracing::debug!(%err, "gpu share preview failed");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn high_res_timer_sleeps_short_duration() {
        let timer = HighResTimer::new();
        timer.sleep(Duration::ZERO);
        timer.sleep(Duration::from_millis(1));
    }

    #[test]
    fn output_size_fits_the_preset_and_stays_even() {
        assert_eq!(output_size((2560, 1440), (1920, 1080)), (1920, 1080));
        assert_eq!(output_size((1001, 701), (1920, 1080)), (1000, 700));
        assert_eq!(output_size((20, 10), (1920, 1080)), (MIN_SIDE, MIN_SIDE));
    }

    #[test]
    fn resize_waits_for_the_size_to_settle() {
        let t0 = Instant::now();
        let mut watch = ResizeWatch::default();
        watch.observe((800, 600), (900, 600), t0);
        assert!(!watch.due(t0 + RESIZE_SETTLE / 2));
        watch.observe((800, 600), (950, 600), t0 + RESIZE_SETTLE / 2);
        assert!(!watch.due(t0 + RESIZE_SETTLE));
        assert!(watch.due(t0 + RESIZE_SETTLE / 2 + RESIZE_SETTLE));
        assert!(!watch.due(t0 + RESIZE_SETTLE * 3));
    }

    #[test]
    fn resize_is_dropped_when_the_size_comes_back() {
        let t0 = Instant::now();
        let mut watch = ResizeWatch::default();
        watch.observe((800, 600), (900, 600), t0);
        watch.observe((800, 600), (800, 600), t0 + RESIZE_SETTLE / 2);
        assert!(!watch.due(t0 + RESIZE_SETTLE * 2));
    }

    #[test]
    fn gpu_target_maps_kinds() {
        assert_eq!(
            GpuTarget::new(CaptureKind::Screen, 1),
            Some(GpuTarget::Monitor(1))
        );
        assert_eq!(
            GpuTarget::new(CaptureKind::Window, 0x1234),
            Some(GpuTarget::Window(0x1234))
        );
        assert_eq!(GpuTarget::new(CaptureKind::Screen, u64::MAX), None);
    }

    #[test]
    fn gpu_encoder_preference_parses_known_values_and_rejects_unknown() {
        assert_eq!(
            GpuEncoderPreference::parse(""),
            Some(GpuEncoderPreference::Auto)
        );
        assert_eq!(
            GpuEncoderPreference::parse("   "),
            Some(GpuEncoderPreference::Auto)
        );
        assert_eq!(
            GpuEncoderPreference::parse("auto"),
            Some(GpuEncoderPreference::Auto)
        );
        assert_eq!(
            GpuEncoderPreference::parse(" AUTO "),
            Some(GpuEncoderPreference::Auto)
        );
        assert_eq!(
            GpuEncoderPreference::parse("mft"),
            Some(GpuEncoderPreference::Mft)
        );
        assert_eq!(
            GpuEncoderPreference::parse("MF"),
            Some(GpuEncoderPreference::Mft)
        );
        assert_eq!(
            GpuEncoderPreference::parse("Amf"),
            Some(GpuEncoderPreference::Amf)
        );
        assert_eq!(
            GpuEncoderPreference::parse("nvenc"),
            Some(GpuEncoderPreference::Nvenc)
        );
        assert_eq!(GpuEncoderPreference::parse("qsv"), None);
        assert_eq!(GpuEncoderPreference::parse("bogus"), None);
    }

    #[test]
    fn latency_recorder_computes_percentiles_and_reuses_buffer() {
        let mut recorder = LatencyRecorder::default();
        assert_eq!(
            recorder.percentiles(),
            LatencyPercentiles {
                p50_ms: 0.0,
                p95_ms: 0.0,
                p99_ms: 0.0,
            }
        );

        recorder.record(Duration::from_micros(2_500));
        assert_eq!(
            recorder.percentiles(),
            LatencyPercentiles {
                p50_ms: 2.5,
                p95_ms: 2.5,
                p99_ms: 2.5,
            }
        );

        recorder.clear();
        // Record 100 samples (1.0 ms..=100.0 ms) in reverse order to verify sorting.
        for ms in (1..=100u64).rev() {
            recorder.record(Duration::from_millis(ms));
        }
        assert_eq!(
            recorder.percentiles(),
            LatencyPercentiles {
                p50_ms: 50.0,
                p95_ms: 95.0,
                p99_ms: 99.0,
            }
        );

        let capacity_before = recorder.samples_us.capacity();
        recorder.clear();
        assert!(recorder.samples_us.is_empty());
        assert_eq!(recorder.samples_us.capacity(), capacity_before);
    }

    #[test]
    fn in_flight_timestamps_match_ordered_pipelined_and_dropped_frames() {
        let t0 = Instant::now();
        let t1 = t0 + Duration::from_millis(16);
        let t2 = t0 + Duration::from_millis(32);
        let mut in_flight = InFlightTimestamps::default();

        // Pipelined 1-frame delay: frame 1 submitted before frame 0 output arrives.
        in_flight.push(1000, t0);
        in_flight.push(2000, t1);
        assert_eq!(in_flight.take(1000), Some(t0));
        assert_eq!(in_flight.take(2000), Some(t1));
        assert_eq!(in_flight.take(3000), None);

        // Dropped frame 0: output for frame 1 evicts stale frame 0.
        in_flight.push(3000, t0);
        in_flight.push(4000, t1);
        assert_eq!(in_flight.take(4000), Some(t1));
        assert_eq!(in_flight.take(4000), None);

        // MFT that rewrites timestamps still pops oldest entry in FIFO order.
        in_flight.push(5000, t1);
        in_flight.push(6000, t2);
        assert_eq!(in_flight.take(0), Some(t1));
        assert_eq!(in_flight.take(0), Some(t2));
    }

    fn feed_stream(
        governor: &mut FpsGovernor,
        start: Instant,
        duration: Duration,
        step: Duration,
        encode_ms: f64,
    ) -> Vec<(Duration, u32)> {
        let mut transitions = Vec::new();
        let mut offset = Duration::ZERO;
        while offset <= duration {
            if let Some(fps) = governor.observe(encode_ms, start + offset) {
                transitions.push((offset, fps));
            }
            offset += step;
        }
        transitions
    }

    #[test]
    fn fps_governor_drops_after_sustained_high_p95_and_ignores_short_spikes() {
        let t0 = Instant::now();
        let mut gov = FpsGovernor::new(60);
        let step60 = Duration::from_millis(16);

        // Short 2s burst of 25 ms encodes followed by healthy 8 ms must not drop.
        assert!(feed_stream(&mut gov, t0, Duration::from_secs(2), step60, 25.0).is_empty());
        assert!(
            feed_stream(
                &mut gov,
                t0 + Duration::from_secs(2) + step60,
                Duration::from_secs(2),
                step60,
                8.0
            )
            .is_empty()
        );
        assert_eq!(gov.current_fps(), 60);

        // Occasional single-frame spikes (1 in 60) leave p95 within budget and do not drop.
        let t_outliers = t0 + Duration::from_secs(5);
        for i in 0..300u64 {
            let ms = if i % 60 == 0 { 45.0 } else { 8.0 };
            assert_eq!(gov.observe(ms, t_outliers + step60 * i as u32), None);
        }
        assert_eq!(gov.current_fps(), 60);

        // Sustained > 16.67 ms p95 for ~3s drops to 30 fps once.
        let t_bad = t0 + Duration::from_secs(11);
        let transitions = feed_stream(&mut gov, t_bad, Duration::from_secs(5), step60, 25.0);
        assert_eq!(transitions.len(), 1);
        assert_eq!(transitions[0].1, 30);
        assert!(transitions[0].0 >= Duration::from_secs(3));
        assert!(transitions[0].0 < Duration::from_secs(4));
        assert_eq!(gov.current_fps(), 30);
    }

    #[test]
    fn fps_governor_recovers_after_good_window_and_does_not_oscillate() {
        let t0 = Instant::now();
        let mut gov = FpsGovernor::new(60);
        let step60 = Duration::from_millis(16);
        let step30 = Duration::from_millis(33);

        // Drop to 30 fps.
        let down = feed_stream(&mut gov, t0, Duration::from_secs(4), step60, 25.0);
        assert_eq!(down.last().map(|&(_, fps)| fps), Some(30));

        // 12.0 ms is below 16.67 ms (60 fps budget) but above 10.0 ms (60% threshold): stay at 30 fps.
        let t_band = t0 + Duration::from_secs(5);
        assert!(feed_stream(&mut gov, t_band, Duration::from_secs(20), step30, 12.0).is_empty());
        assert_eq!(gov.current_fps(), 30);

        // 8s below 10.0 ms interrupted by one 14.0 ms window resets the recovery streak.
        let t_partial = t0 + Duration::from_secs(26);
        assert!(feed_stream(&mut gov, t_partial, Duration::from_secs(8), step30, 8.0).is_empty());
        assert!(
            feed_stream(
                &mut gov,
                t0 + Duration::from_secs(34) + step30,
                Duration::from_millis(1500),
                step30,
                14.0
            )
            .is_empty()
        );
        assert!(
            feed_stream(
                &mut gov,
                t0 + Duration::from_secs(36),
                Duration::from_secs(8),
                step30,
                8.0
            )
            .is_empty()
        );
        assert_eq!(gov.current_fps(), 30);

        // Full 10s below 10.0 ms recovers back to 60 fps.
        let t_good = t0 + Duration::from_secs(45);
        let up = feed_stream(&mut gov, t_good, Duration::from_secs(12), step30, 8.0);
        assert_eq!(up.len(), 1);
        assert_eq!(up[0].1, 60);
        assert!(up[0].0 >= Duration::from_secs(10));
        assert!(up[0].0 < Duration::from_secs(11));
        assert_eq!(gov.current_fps(), 60);
    }

    #[test]
    fn fps_governor_ignores_30fps_presets_and_idle_gaps() {
        let t0 = Instant::now();
        let mut gov30 = FpsGovernor::new(30);
        assert!(
            feed_stream(
                &mut gov30,
                t0,
                Duration::from_secs(10),
                Duration::from_millis(33),
                40.0
            )
            .is_empty()
        );
        assert_eq!(gov30.current_fps(), 30);

        // Idle gap (1 Hz keepalive for 3s) between two 2s high-latency bursts must not bridge them.
        let mut gov60 = FpsGovernor::new(60);
        let step60 = Duration::from_millis(16);
        assert!(feed_stream(&mut gov60, t0, Duration::from_secs(2), step60, 25.0).is_empty());
        for sec in 3..=5u64 {
            assert_eq!(gov60.observe(25.0, t0 + Duration::from_secs(sec)), None);
        }
        assert!(
            feed_stream(
                &mut gov60,
                t0 + Duration::from_secs(6),
                Duration::from_secs(2),
                step60,
                25.0
            )
            .is_empty()
        );
        assert_eq!(gov60.current_fps(), 60);

        // A genuinely slow frame taking 700 ms keeps the streak alive instead of counting as idle.
        let t_stall = t0 + Duration::from_secs(10);
        assert!(
            feed_stream(
                &mut gov60,
                t_stall,
                Duration::from_millis(2500),
                step60,
                25.0
            )
            .is_empty()
        );
        assert_eq!(
            gov60.observe(700.0, t_stall + Duration::from_millis(3200)),
            Some(30)
        );
    }

    #[test]
    fn submit_throttle_skips_half_at_30fps_and_preserves_30fps_sources_and_keyframes() {
        let t0 = Instant::now();
        let interval = Duration::from_secs(1) / 60;
        let mut throttle = SubmitThrottle::new(60, interval);

        // At 60 fps target, every fresh frame submits.
        for slot in 0..4u32 {
            let st = t0 + interval * slot;
            assert!(throttle.should_submit(60, st, true, false, false));
            throttle.mark_submitted(st);
        }

        // Switching to 30 fps skips the immediate next 16.7 ms slot and submits at 33.3 ms.
        throttle.reset();
        let mut submitted_slots = Vec::new();
        for slot in 0..6u32 {
            let st = t0 + interval * slot;
            if throttle.should_submit(30, st, true, false, false) {
                throttle.mark_submitted(st);
                submitted_slots.push(slot);
            }
        }
        assert_eq!(submitted_slots, vec![0, 2, 4]);

        // A 30 fps source arriving only on odd slots (1, 3, 5) still submits every frame.
        throttle.reset();
        let mut odd_submitted = Vec::new();
        for slot in 0..6u32 {
            let st = t0 + interval * slot;
            let fresh = slot % 2 == 1;
            if throttle.should_submit(30, st, fresh, false, false) {
                throttle.mark_submitted(st);
                odd_submitted.push(slot);
            }
        }
        assert_eq!(odd_submitted, vec![1, 3, 5]);

        // Force keyframe or keepalive bypasses skip; rejected encode does not advance throttle.
        throttle.reset();
        assert!(throttle.should_submit(30, t0, true, false, false));
        throttle.mark_submitted(t0);
        assert!(!throttle.should_submit(30, t0 + interval, true, false, false));
        assert!(throttle.should_submit(30, t0 + interval, false, true, false));
        // If encoder rejected slot 2 (mark_submitted not called), slot 3 can retry immediately.
        assert!(throttle.should_submit(30, t0 + interval * 2, true, false, false));
        assert!(throttle.should_submit(30, t0 + interval * 3, true, false, false));
    }

    #[test]
    fn rate_guard_never_skips_when_encoder_stays_within_target() {
        let t0 = Instant::now();
        let target_bps = 4_000_000;
        let step = Duration::from_secs(1) / 60;
        let frame_bytes = (target_bps as usize / 8) / 60;
        let mut guard = RateGuard::new(target_bps);

        let mut skipped = 0u32;
        for slot in 0..600u32 {
            let now = t0 + step * slot;
            if guard.allow_submit(now, false, false) {
                let size = if slot % 2 == 0 {
                    frame_bytes * 13 / 10
                } else {
                    frame_bytes * 7 / 10
                };
                guard.record_output(size, now + Duration::from_millis(3));
            } else {
                skipped += 1;
            }
        }
        assert_eq!(skipped, 0);
    }

    #[test]
    fn rate_guard_throttles_runaway_encoder_near_target_times_tolerance() {
        let t0 = Instant::now();
        let target_bps = 4_000_000;
        let step = Duration::from_secs(1) / 60;
        let runaway_frame_bytes = ((target_bps as usize / 8) * 3) / 60;
        let mut guard = RateGuard::new(target_bps);

        let mut steady_bytes = 0u64;
        let mut skipped = 0u32;
        let warmup_slots = 120u32;
        let total_slots = 720u32;
        for slot in 0..total_slots {
            let now = t0 + step * slot;
            if guard.allow_submit(now, false, false) {
                guard.record_output(runaway_frame_bytes, now + Duration::from_millis(3));
                if slot >= warmup_slots {
                    steady_bytes += runaway_frame_bytes as u64;
                }
            } else {
                skipped += 1;
            }
        }

        assert!(skipped > 0);
        let steady_secs = (step * (total_slots - warmup_slots)).as_secs_f64();
        let actual_bps = (steady_bytes as f64 * 8.0) / steady_secs;
        let expected_bps = target_bps as f64 * RATE_GUARD_TOLERANCE;
        assert!(
            (actual_bps - expected_bps).abs() <= expected_bps * 0.05,
            "actual_bps={actual_bps:.0} expected_bps={expected_bps:.0}"
        );
    }

    #[test]
    fn rate_guard_allows_keyframes_and_keepalive_even_when_negative() {
        let t0 = Instant::now();
        let target_bps = 4_000_000;
        let mut guard = RateGuard::new(target_bps);

        guard.record_output(600_000, t0);
        assert!(!guard.allow_submit(t0, false, false));
        assert!(guard.allow_submit(t0, true, false));
        assert!(guard.allow_submit(t0, false, true));
        assert!(!guard.allow_submit(t0, false, false));
    }

    #[test]
    fn rate_guard_keeps_debt_across_target_changes_until_reset() {
        let t0 = Instant::now();
        let mut guard = RateGuard::new(4_000_000);

        guard.record_output(600_000, t0);
        assert!(!guard.allow_submit(t0, false, false));
        guard.set_target(4_001_000);
        assert!(!guard.allow_submit(t0, false, false));
        guard.set_target(2_000_000);
        assert!(!guard.allow_submit(t0, false, false));
        guard.set_target(8_000_000);
        assert!(!guard.allow_submit(t0, false, false));
        guard.reset();
        assert!(guard.allow_submit(t0, false, false));
    }

    #[test]
    fn rate_guard_absorbs_large_keyframe_spike_without_sustained_skipping() {
        let t0 = Instant::now();
        let target_bps = 4_000_000;
        let step = Duration::from_secs(1) / 60;
        let frame_bytes = (target_bps as usize / 8) / 60;
        let mut guard = RateGuard::new(target_bps);

        guard.record_output(300_000, t0);
        assert!(guard.allow_submit(t0 + step, false, false));

        guard.reset();
        guard.record_output(450_000, t0);
        let mut early_skips = 0u32;
        let mut late_skips = 0u32;
        for slot in 1..300u32 {
            let now = t0 + step * slot;
            if guard.allow_submit(now, false, false) {
                guard.record_output(frame_bytes, now + Duration::from_millis(2));
            } else if slot < 30 {
                early_skips += 1;
            } else {
                late_skips += 1;
            }
        }
        assert!(early_skips <= 15, "early_skips={early_skips}");
        assert_eq!(late_skips, 0);
    }
}
