//! Microphone publishing (platform, enhanced or test tone) and local speech detection.

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex as StdMutex, PoisonError};
use std::time::{Duration, Instant};

use livekit::options::{AudioEncoding, TrackPublishOptions};
use livekit::prelude::{LocalAudioTrack, LocalTrack, PlatformAudio, Room, TrackSource};
use livekit::webrtc::audio_frame::AudioFrame;
use livekit::webrtc::audio_source::native::NativeAudioSource;
use livekit::webrtc::audio_source::{AudioSourceOptions, RtcAudioSource};
use livekit::webrtc::native::apm::AudioProcessingModule;
use livekit::webrtc::stats::RtcStats;
use tokio::sync::mpsc::{self, UnboundedSender};
use tokio::time::MissedTickBehavior;

use super::devices::set_engine_capture;
use super::{EnhancedMic, Microphone, Selection};
use crate::api::NoiseSuppression;
use crate::audio::dpdfnet::{BudgetGuard, DpdfnetDenoiser};
use crate::audio::mic_capture::{CAPTURE_SAMPLE_RATE, MicCapture};
use crate::audio::noise::{
    Denoiser, GateProfile, GateReading, NoiseGate, QuietWatch, RnnoiseDenoiser, level_db,
};
use crate::audio::share_audio::{
    AudioScope, SHARE_AUDIO_CHANNELS, SHARE_AUDIO_SAMPLE_RATE, ShareAudioCapture,
};
use crate::backend::BackendEvent;
use crate::backend::options::{TONE_FRAME_SAMPLES, TONE_SAMPLE_RATE, ToneGenerator};
use crate::backend::support::{
    LevelMeter, LocalSpeech, SPEAKING_AUDIO_LEVEL, enhanced_voice, gate_threshold,
};
use crate::livekit_backend::room::blocking;
use crate::livekit_backend::{Flags, TaskGuard};

const MICROPHONE_TRACK_NAME: &str = "microphone";
const TONE_QUEUE_MS: u32 = 100;
const ENHANCED_QUEUE_MS: u32 = 20;
const ENHANCED_BACKLOG_FRAMES: usize = 4;
const MIC_ENCODING: AudioEncoding = AudioEncoding {
    max_bitrate: 32_000,
};
const SPEECH_POLL: Duration = Duration::from_millis(100);

pub(in crate::livekit_backend) async fn publish_selected_microphone(
    room: &Room,
    audio: &PlatformAudio,
    selection: &Selection,
    events: &UnboundedSender<BackendEvent>,
    flags: &Arc<Flags>,
) -> Microphone {
    tracing::info!(mode = ?selection.noise, "publishing the microphone");
    if selection.noise.uses_own_capture() {
        if let Some(mic) = publish_enhanced(
            room,
            selection.input.clone(),
            selection.noise,
            LocalSpeaker::new(room, events, flags),
        )
        .await
        {
            set_engine_capture(false).await;
            return Microphone::Enhanced { _mic: mic };
        }
        tracing::warn!("enhanced microphone unavailable, falling back to the platform one");
    }
    set_engine_capture(true).await;
    match publish_microphone(room, audio).await {
        Some(track) => Microphone::Platform {
            _speech: watch_speech(track, LocalSpeaker::new(room, events, flags)),
        },
        None => Microphone::None,
    }
}

/// Reports the local participant's speaking state from local audio, ahead of the server.
pub(in crate::livekit_backend) struct LocalSpeaker {
    speech: LocalSpeech,
    identity: String,
    events: UnboundedSender<BackendEvent>,
    flags: Arc<Flags>,
}

impl LocalSpeaker {
    pub(in crate::livekit_backend) fn new(
        room: &Room,
        events: &UnboundedSender<BackendEvent>,
        flags: &Arc<Flags>,
    ) -> Self {
        Self {
            speech: LocalSpeech::default(),
            identity: String::from(room.local_participant().identity()),
            events: events.clone(),
            flags: flags.clone(),
        }
    }

    fn silenced(&self) -> bool {
        self.flags.silenced()
    }

    fn report(&mut self, voice: bool) {
        let silenced = self.silenced();
        let change = self.speech.update(voice, silenced, Instant::now());
        self.send(change);
    }

    fn send(&self, change: Option<bool>) {
        if let Some(speaking) = change {
            let _ = self.events.send(BackendEvent::SpeakingChanged {
                identity: self.identity.clone(),
                speaking,
            });
        }
    }
}

impl Drop for LocalSpeaker {
    fn drop(&mut self) {
        let change = self.speech.update(false, true, Instant::now());
        self.send(change);
    }
}

/// The platform microphone hands no samples to the app, so its level comes from the sender stats.
pub(in crate::livekit_backend) fn watch_speech(
    track: LocalAudioTrack,
    mut speaker: LocalSpeaker,
) -> TaskGuard {
    TaskGuard(tokio::spawn(async move {
        let mut ticks = tokio::time::interval(SPEECH_POLL);
        ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            ticks.tick().await;
            let voice = !speaker.silenced()
                && track.get_stats().await.is_ok_and(|stats| {
                    stats.iter().any(|stat| {
                        matches!(stat, RtcStats::MediaSource(source)
                            if source.audio.audio_level >= SPEAKING_AUDIO_LEVEL)
                    })
                });
            speaker.report(voice);
        }
    }))
}

/// `ZENHA_ENHANCED_TEST_TONE=hz,amplitude` (diagnostic) replaces the cleaned audio with a tone.
fn enhanced_test_tone() -> Option<ToneGenerator> {
    let value = std::env::var("ZENHA_ENHANCED_TEST_TONE").ok()?;
    let (hz, amplitude) = value.split_once(',')?;
    Some(ToneGenerator::new(
        hz.trim().parse().ok()?,
        amplitude.trim().parse().ok()?,
        CAPTURE_SAMPLE_RATE,
    ))
}

enum MicDenoiser {
    Rnnoise(Box<RnnoiseDenoiser>),
    Dpdfnet {
        engine: Box<DpdfnetDenoiser>,
        budget: BudgetGuard,
    },
}

impl MicDenoiser {
    fn build(mode: NoiseSuppression) -> (Self, GateProfile) {
        if mode == NoiseSuppression::Enhanced {
            let started = Instant::now();
            match DpdfnetDenoiser::new() {
                Ok(engine) => {
                    tracing::info!(
                        engine = "dpdfnet2-48khz-hr",
                        load_ms = format!("{:.1}", started.elapsed().as_secs_f64() * 1000.0),
                        "noise suppression engine ready"
                    );
                    return (
                        Self::Dpdfnet {
                            engine: Box::new(engine),
                            budget: BudgetGuard::new(),
                        },
                        GateProfile::DPDFNET,
                    );
                }
                Err(err) => {
                    tracing::warn!(
                        reason = "model_load_failed",
                        measured_ms = format!("{:.2}", started.elapsed().as_secs_f64() * 1000.0),
                        %err,
                        "dpdfnet unavailable, falling back to rnnoise"
                    );
                }
            }
        }
        tracing::info!(
            engine = "rnnoise-v0.2-little",
            "noise suppression engine ready"
        );
        (Self::Rnnoise(Box::default()), GateProfile::RNNOISE)
    }

    fn process(&mut self, frame: &mut [i16], gate: &mut NoiseGate) -> Option<f32> {
        match self {
            Self::Rnnoise(rnnoise) => rnnoise.process(frame),
            Self::Dpdfnet { engine, budget } => {
                let started = Instant::now();
                let outcome = engine.process_i16(frame);
                let elapsed = started.elapsed();
                match outcome {
                    Ok(()) => {
                        if let Some(trigger) = budget.record(elapsed) {
                            tracing::warn!(
                                reason = trigger.reason(),
                                measured_ms = format!("{:.2}", trigger.measured_ms()),
                                "dpdfnet exceeded frame budget, falling back to rnnoise"
                            );
                            *self = Self::Rnnoise(Box::default());
                            gate.set_profile(GateProfile::RNNOISE);
                        }
                    }
                    Err(err) => {
                        tracing::warn!(
                            reason = "inference_error",
                            measured_ms = format!("{:.2}", elapsed.as_secs_f64() * 1000.0),
                            %err,
                            "dpdfnet inference failed, falling back to rnnoise"
                        );
                        *self = Self::Rnnoise(Box::default());
                        gate.set_profile(GateProfile::RNNOISE);
                    }
                }
                None
            }
        }
    }
}

/// `ZENHA_ECHO_TEST=gain` (diagnostic) turns echo cancellation on and replaces the microphone with
/// this app's own sound times `gain`, 60 ms late, as headphones leaking into the microphone would.
fn echo_test_gain() -> Option<f32> {
    std::env::var("ZENHA_ECHO_TEST").ok()?.trim().parse().ok()
}

struct EchoTest {
    leaked: Arc<StdMutex<std::collections::VecDeque<i16>>>,
    _capture: ShareAudioCapture,
    before: f64,
    after: f64,
    frames: u32,
}

impl EchoTest {
    const DELAY_SAMPLES: usize = 60 * CAPTURE_SAMPLE_RATE as usize / 1000;
    const REPORT_FRAMES: u32 = 200;

    fn start(gain: f32) -> Self {
        let leaked = Arc::new(StdMutex::new(std::collections::VecDeque::from(vec![
            0i16;
            Self::DELAY_SAMPLES
        ])));
        let sink = leaked.clone();
        let capture =
            ShareAudioCapture::start(AudioScope::Process(std::process::id()), move |frame| {
                let mut queue = sink.lock().unwrap_or_else(PoisonError::into_inner);
                for pair in frame.chunks(SHARE_AUDIO_CHANNELS as usize) {
                    let mono = pair.iter().map(|&s| f32::from(s)).sum::<f32>() / pair.len() as f32;
                    queue.push_back((mono * gain) as i16);
                }
                let excess = queue.len().saturating_sub(Self::DELAY_SAMPLES * 4);
                queue.drain(..excess);
            });
        tracing::info!(
            gain,
            "echo test: microphone replaced by the app's own sound"
        );
        Self {
            leaked,
            _capture: capture,
            before: 0.0,
            after: 0.0,
            frames: 0,
        }
    }

    fn replace_microphone(&mut self, frame: &mut [i16]) {
        let mut queue = self.leaked.lock().unwrap_or_else(PoisonError::into_inner);
        for sample in frame.iter_mut() {
            *sample = queue.pop_front().unwrap_or(0);
        }
        drop(queue);
        self.before += energy(frame);
    }

    fn measure(&mut self, frame: &[i16]) {
        self.after += energy(frame);
        self.frames += 1;
        if self.frames == Self::REPORT_FRAMES {
            let samples = f64::from(self.frames) * frame.len() as f64;
            let before = (self.before / samples).sqrt();
            let after = (self.after / samples).sqrt();
            tracing::info!(
                before_rms = format!("{before:.1}"),
                after_rms = format!("{after:.1}"),
                reduction_db = format!("{:.1}", 20.0 * (before / after.max(1.0)).log10()),
                queued = self
                    .leaked
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .len(),
                "echo test"
            );
            (self.before, self.after, self.frames) = (0.0, 0.0, 0);
        }
    }
}

fn energy(frame: &[i16]) -> f64 {
    frame.iter().map(|&s| f64::from(s) * f64::from(s)).sum()
}

/// Removes from the own capture what this app plays (voices, stream sound, cues),
/// taken from the loopback of its own process as the echo reference.
struct EchoCanceller {
    apm: Arc<StdMutex<AudioProcessingModule>>,
    _reference: ShareAudioCapture,
}

impl EchoCanceller {
    fn start(flags: Arc<Flags>) -> Self {
        let apm = Arc::new(StdMutex::new(AudioProcessingModule::new(
            true, false, false, false,
        )));
        let render = apm.clone();
        let reference =
            ShareAudioCapture::start(AudioScope::Process(std::process::id()), move |frame| {
                if flags.silenced() && !flags.mic_meter.load(Ordering::Relaxed) {
                    return;
                }
                let mut frame = frame.to_vec();
                let result = render
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .process_reverse_stream(
                        &mut frame,
                        SHARE_AUDIO_SAMPLE_RATE as i32,
                        SHARE_AUDIO_CHANNELS as i32,
                    );
                if let Err(err) = result {
                    tracing::debug!(%err, "echo reference frame rejected");
                }
            });
        tracing::info!("echo cancellation on for the enhanced microphone");
        Self {
            apm,
            _reference: reference,
        }
    }

    fn process(&self, frame: &mut [i16]) {
        let result = self
            .apm
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .process_stream(frame, CAPTURE_SAMPLE_RATE as i32, 1);
        if let Err(err) = result {
            tracing::debug!(%err, "echo cancellation failed for a frame");
        }
    }
}

const INITIAL_GAIN_DB: f32 = 15.0;
const GAIN_MARGIN_DB: f32 = 2.0;
const GAIN_SMOOTHING: f32 = 0.1;
const GAIN_FLOOR_DB: f32 = -75.0;

/// Noise suppression, gain control and gate, in the order the published audio goes through them.
struct Cleaner {
    denoiser: MicDenoiser,
    apm: AudioProcessingModule,
    gate: NoiseGate,
    quiet: QuietWatch,
    gain_db: f32,
}

impl Cleaner {
    fn new(denoiser: MicDenoiser, gate_profile: GateProfile) -> Self {
        Self {
            denoiser,
            apm: AudioProcessingModule::new(false, true, true, false),
            gate: NoiseGate::with_profile(gate_profile),
            quiet: QuietWatch::default(),
            gain_db: INITIAL_GAIN_DB,
        }
    }

    /// `exact` keeps the denoiser running even when nothing would pass the gate.
    fn process(&mut self, frame: &mut [i16], threshold: Option<f32>, exact: bool) -> GateReading {
        let limit_db = self.rest_limit_db(threshold.filter(|_| !exact));
        if self.quiet.rest(frame, limit_db) {
            frame.fill(0);
            return GateReading::CLOSED;
        }
        if let Some(mut skipped) = self.quiet.take_skipped() {
            self.clean(&mut skipped, threshold);
        }
        self.clean(frame, threshold)
    }

    /// Captured level that could open the closed gate once the gain control raises it.
    fn rest_limit_db(&self, threshold: Option<f32>) -> Option<f32> {
        let may_rest = !self.gate.is_open() && matches!(self.denoiser, MicDenoiser::Dpdfnet { .. });
        threshold
            .filter(|_| may_rest)
            .map(|threshold| threshold - self.gain_db - GAIN_MARGIN_DB)
    }

    fn clean(&mut self, frame: &mut [i16], threshold: Option<f32>) -> GateReading {
        let speech = self.denoiser.process(frame, &mut self.gate);
        let before = level_db(frame);
        if let Err(err) = self
            .apm
            .process_stream(frame, CAPTURE_SAMPLE_RATE as i32, 1)
        {
            tracing::debug!(%err, "gain control failed for a frame");
        }
        if before > GAIN_FLOOR_DB {
            self.gain_db += (level_db(frame) - before - self.gain_db) * GAIN_SMOOTHING;
        }
        self.gate.process(frame, threshold, speech)
    }
}

/// Cleans each captured frame and queues it for sending. While silenced nothing is queued, and
/// the frame is only processed if the interface is showing the level.
fn frame_handler(
    mut speaker: LocalSpeaker,
    mut cleaner: Cleaner,
    canceller: Option<EchoCanceller>,
    mut leak: Option<EchoTest>,
    mut tone: Option<ToneGenerator>,
    tx: mpsc::Sender<Vec<i16>>,
) -> impl FnMut(&mut [i16]) {
    let mut meter = LevelMeter::default();
    move |frame: &mut [i16]| {
        let silenced = speaker.silenced();
        let metering = speaker.flags.mic_meter.load(Ordering::Relaxed);
        if silenced && !metering {
            speaker.report(false);
            return;
        }
        if let Some(leak) = &mut leak {
            leak.replace_microphone(frame);
        }
        if let Some(canceller) = &canceller {
            canceller.process(frame);
        }
        if let Some(leak) = &mut leak {
            leak.measure(frame);
        }
        let threshold = gate_threshold(speaker.flags.noise_gate.load(Ordering::Relaxed));
        let reading = cleaner.process(frame, threshold, metering);
        speaker.report(enhanced_voice(reading, threshold));
        if let Some((level_db, gate_open)) = meter.push_if(reading, metering) {
            let _ = speaker.events.send(BackendEvent::MicLevel {
                level_db,
                gate_open,
            });
        }
        if silenced {
            return;
        }
        if let Some(tone) = &mut tone {
            tone.fill(frame);
        }
        // A full queue means the sender stalled; dropping keeps the delay bounded.
        let _ = tx.try_send(frame.to_vec());
    }
}

/// Own capture, gain control and neural noise suppression, pushed as a manual audio source.
async fn publish_enhanced(
    room: &Room,
    input: Option<String>,
    mode: NoiseSuppression,
    speaker: LocalSpeaker,
) -> Option<EnhancedMic> {
    let echo_test = echo_test_gain();
    let echo = echo_test.is_some() || speaker.flags.echo_cancellation.load(Ordering::SeqCst);
    let source = NativeAudioSource::new(
        AudioSourceOptions::default(),
        CAPTURE_SAMPLE_RATE,
        1,
        ENHANCED_QUEUE_MS,
    );
    let track = LocalAudioTrack::create_audio_track(
        MICROPHONE_TRACK_NAME,
        RtcAudioSource::Native(source.clone()),
    );
    let publish_options = TrackPublishOptions {
        source: TrackSource::Microphone,
        audio_encoding: Some(MIC_ENCODING),
        ..Default::default()
    };
    if let Err(err) = room
        .local_participant()
        .publish_track(LocalTrack::Audio(track), publish_options)
        .await
    {
        tracing::warn!(%err, "could not publish the enhanced microphone");
        return None;
    }

    // Build and optimize the neural model off the real-time capture thread.
    let (denoiser, gate_profile) = blocking(move || MicDenoiser::build(mode))
        .await
        .unwrap_or_else(|err| {
            tracing::warn!(
                reason = "engine_init_task_failed",
                measured_ms = "0.00",
                %err,
                "could not initialize noise engine on background worker, falling back to rnnoise"
            );
            (MicDenoiser::Rnnoise(Box::default()), GateProfile::RNNOISE)
        });

    let (tx, mut rx) = mpsc::channel::<Vec<i16>>(ENHANCED_BACKLOG_FRAMES);
    let tone = enhanced_test_tone();
    if tone.is_some() {
        tracing::info!("enhanced microphone replaced by the diagnostic tone");
    }
    let capture = MicCapture::start(input, move || {
        let canceller = echo.then(|| EchoCanceller::start(Arc::clone(&speaker.flags)));
        let leak = echo_test.map(EchoTest::start);
        let cleaner = Cleaner::new(denoiser, gate_profile);
        frame_handler(speaker, cleaner, canceller, leak, tone, tx)
    });
    let pump = tokio::spawn(async move {
        while let Some(samples) = rx.recv().await {
            let frame = AudioFrame {
                samples_per_channel: samples.len() as u32,
                data: samples.into(),
                sample_rate: CAPTURE_SAMPLE_RATE,
                num_channels: 1,
            };
            if let Err(err) = source.capture_frame(&frame).await {
                tracing::warn!(%err, "enhanced microphone stopped");
                return;
            }
        }
    });
    Some(EnhancedMic {
        _pump: TaskGuard(pump),
        _capture: capture,
    })
}

async fn publish_microphone(room: &Room, audio: &PlatformAudio) -> Option<LocalAudioTrack> {
    if audio.recording_devices().next().is_none() {
        tracing::warn!("no microphone found, staying in listen-only mode");
        return None;
    }
    let track = LocalAudioTrack::create_audio_track(MICROPHONE_TRACK_NAME, audio.rtc_source());
    let publish_options = TrackPublishOptions {
        source: TrackSource::Microphone,
        audio_encoding: Some(MIC_ENCODING),
        ..Default::default()
    };
    match room
        .local_participant()
        .publish_track(LocalTrack::Audio(track.clone()), publish_options)
        .await
    {
        Ok(_) => Some(track),
        Err(err) => {
            tracing::warn!(%err, "could not publish the microphone, staying in listen-only mode");
            None
        }
    }
}

pub(in crate::livekit_backend) async fn publish_tone(
    room: &Room,
    hz: f64,
    amplitude: f64,
    speaker: LocalSpeaker,
) -> Option<Microphone> {
    let source = NativeAudioSource::new(
        AudioSourceOptions::default(),
        TONE_SAMPLE_RATE,
        1,
        TONE_QUEUE_MS,
    );
    let track = LocalAudioTrack::create_audio_track(
        MICROPHONE_TRACK_NAME,
        RtcAudioSource::Native(source.clone()),
    );
    let publish_options = TrackPublishOptions {
        source: TrackSource::Microphone,
        audio_encoding: Some(MIC_ENCODING),
        // Opus treats a steady tone as background noise and stops sending under DTX.
        dtx: false,
        red: false,
        ..Default::default()
    };
    if let Err(err) = room
        .local_participant()
        .publish_track(LocalTrack::Audio(track.clone()), publish_options)
        .await
    {
        tracing::warn!(%err, "could not publish the test tone");
        return None;
    }
    tracing::info!(
        hz,
        amplitude,
        "publishing a synthetic test tone as the microphone"
    );
    Some(Microphone::Tone {
        _task: TaskGuard(tokio::spawn(tone_loop(source, hz, amplitude))),
        _speech: watch_speech(track, speaker),
    })
}

/// `capture_frame` waits for room in the 100 ms queue, which paces the loop in real time.
async fn tone_loop(source: NativeAudioSource, hz: f64, amplitude: f64) {
    let mut generator = ToneGenerator::new(hz, amplitude, TONE_SAMPLE_RATE);
    let mut samples = vec![0i16; TONE_FRAME_SAMPLES];
    loop {
        generator.fill(&mut samples);
        let frame = AudioFrame {
            data: samples.as_slice().into(),
            sample_rate: TONE_SAMPLE_RATE,
            num_channels: 1,
            samples_per_channel: TONE_FRAME_SAMPLES as u32,
        };
        if let Err(err) = source.capture_frame(&frame).await {
            tracing::warn!(%err, "test tone stopped");
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: usize = 480;

    fn rms(samples: &[i16]) -> f64 {
        let sum: f64 = samples.iter().map(|&s| f64::from(s) * f64::from(s)).sum();
        (sum / samples.len().max(1) as f64).sqrt()
    }

    /// Feeds one second of a loud tone and returns the frames sent and the levels reported.
    fn run_microphone(flags: Flags) -> (usize, Vec<i8>) {
        let (events, mut reported) = mpsc::unbounded_channel();
        let (tx, mut sent) = mpsc::channel(100);
        let speaker = LocalSpeaker {
            speech: LocalSpeech::default(),
            identity: "me".to_owned(),
            events,
            flags: Arc::new(flags),
        };
        let mut handle = frame_handler(
            speaker,
            Cleaner::new(MicDenoiser::Rnnoise(Box::default()), GateProfile::RNNOISE),
            None,
            None,
            None,
            tx,
        );
        let mut voice = ToneGenerator::new(300.0, 0.5, CAPTURE_SAMPLE_RATE);
        for _ in 0..100 {
            let mut frame = vec![0i16; FRAME];
            voice.fill(&mut frame);
            handle(&mut frame);
        }
        let frames = std::iter::from_fn(|| sent.try_recv().ok()).count();
        let levels = std::iter::from_fn(|| reported.try_recv().ok())
            .filter_map(|event| match event {
                BackendEvent::MicLevel { level_db, .. } => Some(level_db),
                BackendEvent::SpeakingChanged { speaking, .. } => {
                    assert!(!speaking || frames > 0, "a silenced microphone spoke");
                    None
                }
                _ => None,
            })
            .collect();
        (frames, levels)
    }

    #[test]
    fn a_silenced_microphone_reports_its_level_but_sends_nothing() {
        for (muted, deafened) in [(true, false), (false, true), (true, true)] {
            let (frames, levels) = run_microphone(Flags {
                microphone_muted: muted.into(),
                output_muted: deafened.into(),
                mic_meter: Arc::new(true.into()),
                ..Flags::default()
            });
            assert_eq!(frames, 0, "muted {muted}, deafened {deafened}");
            assert!(
                levels.iter().any(|&db| db > -60),
                "muted {muted}, deafened {deafened}: {levels:?}"
            );
        }
    }

    #[test]
    fn a_silenced_microphone_stays_idle_while_the_meter_is_off() {
        let (frames, levels) = run_microphone(Flags {
            microphone_muted: true.into(),
            ..Flags::default()
        });
        assert_eq!((frames, levels.len()), (0, 0));
    }

    #[test]
    fn an_open_microphone_sends_every_frame_and_reports_its_level() {
        let (frames, levels) = run_microphone(Flags {
            mic_meter: Arc::new(true.into()),
            ..Flags::default()
        });
        assert_eq!(frames, 100);
        assert!(!levels.is_empty());
    }

    /// Simulated room: the microphone hears the played sound 40 ms later at a third of its level.
    #[test]
    fn echo_canceller_removes_a_delayed_copy_of_the_reference() {
        let mut apm = AudioProcessingModule::new(true, false, false, false);
        let mut seed = 12345u32;
        let mut played: Vec<Vec<i16>> = Vec::new();
        let (mut before, mut after) = (Vec::new(), Vec::new());
        for index in 0usize..800 {
            let mut reverse = vec![0i16; FRAME * 2];
            for pair in reverse.chunks_mut(2) {
                seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
                let value = ((seed >> 16) as i16) / 4;
                pair.fill(value);
            }
            played.push(reverse.iter().step_by(2).copied().collect());
            apm.process_reverse_stream(&mut reverse, 48_000, 2).unwrap();
            let mut capture: Vec<i16> = match index.checked_sub(4) {
                Some(old) => played[old].iter().map(|&s| s / 3).collect(),
                None => vec![0; FRAME],
            };
            if index >= 600 {
                before.extend_from_slice(&capture);
            }
            apm.process_stream(&mut capture, 48_000, 1).unwrap();
            if index >= 600 {
                after.extend_from_slice(&capture);
            }
        }
        let reduction_db = 20.0 * (rms(&before) / rms(&after).max(1.0)).log10();
        println!("echo reduction {reduction_db:.1} dB");
        assert!(
            reduction_db > 20.0,
            "echo only reduced by {reduction_db:.1} dB"
        );
    }

    #[test]
    fn the_denoiser_only_rests_below_what_the_gain_could_lift_over_the_gate() {
        let build = |mode| {
            let (denoiser, profile) = MicDenoiser::build(mode);
            Cleaner::new(denoiser, profile)
        };
        let mut cleaner = build(NoiseSuppression::Enhanced);
        cleaner.gain_db = 30.0;
        assert_eq!(cleaner.rest_limit_db(Some(-45.0)), Some(-77.0));
        assert_eq!(cleaner.rest_limit_db(None), None);

        cleaner.gate.process(&mut [3000; 480], Some(-45.0), None);
        assert!(cleaner.gate.is_open());
        assert_eq!(cleaner.rest_limit_db(Some(-45.0)), None);

        let light = build(NoiseSuppression::Reduced);
        assert_eq!(light.rest_limit_db(Some(-45.0)), None);
    }
}
