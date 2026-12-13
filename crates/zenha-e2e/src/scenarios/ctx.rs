//! Shared scenario context: environment, bots, probe and waits.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use zenha_core::{P2pTiming, ShareAudioSource, VideoCodec};

use super::{ScenarioDef, room_name, second_room_name};
use crate::controller::{BotProcess, BotSpec};
use crate::detect::{TONE_AMPLITUDE, TONE_HZ, baseline_is_noisy, tone_absent, tone_present};
use crate::dsp::ToneMeasurement;
use crate::probe::{AudioProbe, RenderDevice, match_sdk_output};
use crate::protocol::{BotCommand, BotEvent, DeviceInfo};
use crate::report::Environment;
use crate::scenario::{BotLog, Recorder, ScenarioResult};

pub(super) const JOIN_TIMEOUT: Duration = Duration::from_secs(25);
pub(super) const EVENT_TIMEOUT: Duration = Duration::from_secs(10);
const BASELINE_WINDOW: Duration = Duration::from_millis(1000);
pub(super) const POLL_WINDOW: Duration = Duration::from_millis(500);
const LOG_POLL: Duration = Duration::from_millis(200);
pub(super) const TONE_WITHIN: Duration = Duration::from_secs(13);
pub(super) const ABSENT_WITHIN: Duration = Duration::from_secs(8);
const LOG_TAIL_LINES: usize = 30;
const SILENT_AMPLITUDE: f64 = 0.0001;
pub(super) const TONE_BOT: &str = "tone";
pub(super) const LISTENER_BOT: &str = "listener";

pub(super) fn poll_log<T>(
    bot: &BotProcess,
    within: Duration,
    found: impl Fn(&[String]) -> Option<T>,
) -> Option<T> {
    let deadline = Instant::now() + within;
    loop {
        if let Some(value) = found(&bot.log_tail(usize::MAX)) {
            return Some(value);
        }
        if Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(LOG_POLL);
    }
}

pub(super) fn wait_log<T>(
    bot: &BotProcess,
    within: Duration,
    what: &str,
    found: impl Fn(&[String]) -> Option<T>,
) -> anyhow::Result<T> {
    poll_log(bot, within, found).ok_or_else(|| {
        anyhow::anyhow!(
            "{} did not log {what} within {:.0} s",
            bot.name(),
            within.as_secs_f64()
        )
    })
}

pub struct Setup {
    pub exe: PathBuf,
    pub work_dir: PathBuf,
    pub out_dir: PathBuf,
    pub token_addr: SocketAddr,
    pub invite: String,
}

impl Setup {
    pub fn token_url(&self) -> String {
        format!("http://{}", self.token_addr)
    }
}

pub(super) struct ListenerDevices {
    pub(super) inputs: Vec<DeviceInfo>,
    pub(super) outputs: Vec<DeviceInfo>,
    pub(super) selected_output: Option<String>,
}

pub struct Ctx<'a> {
    pub rec: Recorder,
    pub(super) setup: &'a Setup,
    pub(super) probe: &'a dyn AudioProbe,
    pub(super) env: &'a mut Environment,
    pub(super) bots: Vec<Arc<BotProcess>>,
    pub(super) name: &'static str,
}

impl<'a> Ctx<'a> {
    pub fn new(
        def: &ScenarioDef,
        setup: &'a Setup,
        probe: &'a dyn AudioProbe,
        env: &'a mut Environment,
    ) -> Self {
        Self {
            rec: Recorder::new(def.name, def.title),
            setup,
            probe,
            env,
            bots: Vec::new(),
            name: def.name,
        }
    }

    pub fn finish(self, outcome: anyhow::Result<()>) -> ScenarioResult {
        let Self { rec, bots, .. } = self;
        for bot in &bots {
            bot.quit();
        }
        let logs = bots
            .iter()
            .map(|bot| BotLog {
                bot: bot.name().to_owned(),
                tail: bot.log_tail(LOG_TAIL_LINES),
            })
            .collect();
        rec.finish(outcome, logs)
    }

    pub(super) fn room(&self) -> String {
        room_name(self.name)
    }

    pub(super) fn room_b(&self) -> String {
        second_room_name(self.name)
    }

    pub(super) fn spawn_with(&mut self, spec: BotSpec) -> anyhow::Result<Arc<BotProcess>> {
        let log = self
            .setup
            .out_dir
            .join(format!("bot-{}-{}.log", self.name, spec.name));
        let bot = BotProcess::spawn(&self.setup.exe, &spec, &self.setup.work_dir, &log)?;
        self.bots.push(bot.clone());
        self.rec.step(format!(
            "bot {} started ({})",
            spec.name,
            if spec.tone.is_some() {
                "tone"
            } else {
                "real audio device"
            }
        ));
        Ok(bot)
    }

    pub(super) fn spawn(
        &mut self,
        name: &str,
        tone_hz: Option<f64>,
        pattern: bool,
        invite: &str,
        echo_test: Option<f32>,
    ) -> anyhow::Result<Arc<BotProcess>> {
        let spec = self.spec(name, tone_hz, pattern, invite, echo_test);
        self.spawn_with(spec)
    }

    pub(super) fn spec(
        &self,
        name: &str,
        tone_hz: Option<f64>,
        pattern: bool,
        invite: &str,
        echo_test: Option<f32>,
    ) -> BotSpec {
        BotSpec {
            name: name.to_owned(),
            token_url: self.setup.token_url(),
            invite: invite.to_owned(),
            tone: tone_hz.map(|hz| (hz, TONE_AMPLITUDE)),
            test_pattern: pattern,
            test_pattern_size: None,
            video_codec: VideoCodec::default(),
            echo_test,
            p2p: false,
            p2p_timing: None,
            share_audio: ShareAudioSource::Off,
            full_reconnect_after: None,
        }
    }

    /// Tone bot (so no real microphone is needed) with the P2P share forced on or off.
    pub(super) fn spawn_p2p(
        &mut self,
        name: &str,
        pattern: bool,
        p2p: bool,
        p2p_timing: Option<P2pTiming>,
    ) -> anyhow::Result<Arc<BotProcess>> {
        self.spawn_with(BotSpec {
            name: name.to_owned(),
            token_url: self.setup.token_url(),
            invite: self.setup.invite.clone(),
            tone: Some((TONE_HZ, TONE_AMPLITUDE)),
            test_pattern: pattern,
            test_pattern_size: None,
            video_codec: VideoCodec::default(),
            echo_test: None,
            p2p,
            p2p_timing,
            share_audio: ShareAudioSource::Off,
            full_reconnect_after: None,
        })
    }

    pub(super) fn spawn_tone(
        &mut self,
        name: &str,
        pattern: bool,
    ) -> anyhow::Result<Arc<BotProcess>> {
        let invite = self.setup.invite.clone();
        self.spawn(name, Some(TONE_HZ), pattern, &invite, None)
    }

    /// Bot for parallel network-only scenarios: uses synthetic audio at negligible amplitude
    /// and starts muted and deafened so it cannot leak sound into concurrent audio probes.
    pub(super) fn spawn_silent(&mut self, name: &str) -> anyhow::Result<Arc<BotProcess>> {
        let invite = self.setup.invite.clone();
        self.spawn_silent_with_invite(name, &invite)
    }

    pub(super) fn spawn_silent_with_invite(
        &mut self,
        name: &str,
        invite: &str,
    ) -> anyhow::Result<Arc<BotProcess>> {
        let bot = self.spawn_with(BotSpec {
            name: name.to_owned(),
            token_url: self.setup.token_url(),
            invite: invite.to_owned(),
            tone: Some((TONE_HZ, SILENT_AMPLITUDE)),
            test_pattern: false,
            test_pattern_size: None,
            video_codec: VideoCodec::default(),
            echo_test: None,
            p2p: false,
            p2p_timing: None,
            share_audio: ShareAudioSource::Off,
            full_reconnect_after: None,
        })?;
        bot.send(&BotCommand::SetMuted { muted: true })?;
        bot.send(&BotCommand::SetDeafened { deafened: true })?;
        Ok(bot)
    }

    pub(super) fn spawn_listener(&mut self, name: &str) -> anyhow::Result<Arc<BotProcess>> {
        self.spawn_listener_with(name, None)
    }

    pub(super) fn spawn_listener_with(
        &mut self,
        name: &str,
        echo_test: Option<f32>,
    ) -> anyhow::Result<Arc<BotProcess>> {
        let invite = self.setup.invite.clone();
        let bot = self.spawn(name, None, false, &invite, echo_test)?;
        self.setup_listener(bot)
    }

    /// Picks the listener's output like `spawn_listener` does, for a bot spawned by hand.
    pub(super) fn setup_listener(
        &mut self,
        bot: Arc<BotProcess>,
    ) -> anyhow::Result<Arc<BotProcess>> {
        let devices = self.refresh_devices(&bot)?;
        if self.env.listener_outputs.is_empty() {
            self.env.listener_inputs = devices.inputs;
            self.env.listener_outputs = devices.outputs;
            self.env.listener_selected_output = devices.selected_output;
        }
        if self.probe.pinned() {
            let device = self.probe.default_render_device()?;
            self.select_output(&bot, &device)?;
        }
        Ok(bot)
    }

    pub(super) fn select_output(
        &mut self,
        bot: &BotProcess,
        device: &RenderDevice,
    ) -> anyhow::Result<()> {
        let outputs = self.refresh_devices(bot)?.outputs;
        let Some(chosen) = match_sdk_output(device, &outputs) else {
            bail!(
                "no client output device matches `{}` (`{}`); the client lists: {}",
                device.name,
                device.id,
                outputs
                    .iter()
                    .map(|d| format!("{} `{}`", d.name, d.id))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
        };
        let chosen_id = chosen.id.clone();
        self.rec.text("selected_output_name", chosen.name.clone());
        self.rec.text("selected_output_id", chosen_id.clone());
        let select = bot.send(&BotCommand::SetOutputDevice {
            id: Some(chosen_id.clone()),
        })?;
        bot.wait(select, EVENT_TIMEOUT, "the output selection", move |e| {
            matches!(e, BotEvent::AudioDevicesUpdated { selected_output, .. } if selected_output.as_deref() == Some(chosen_id.as_str()))
        })?;
        Ok(())
    }

    pub(super) fn refresh_devices(&mut self, bot: &BotProcess) -> anyhow::Result<ListenerDevices> {
        let mark = bot.send(&BotCommand::RefreshDevices)?;
        let (_, found) = bot.wait(mark, EVENT_TIMEOUT, "the audio device list", |e| {
            matches!(e, BotEvent::AudioDevicesUpdated { .. })
        })?;
        let BotEvent::AudioDevicesUpdated {
            inputs,
            outputs,
            selected_output,
            ..
        } = found.event
        else {
            bail!("unexpected event while listing devices");
        };
        self.rec
            .number("listener_output_devices", outputs.len() as f64, "");
        Ok(ListenerDevices {
            inputs,
            outputs,
            selected_output,
        })
    }

    pub(super) fn join(&mut self, bot: &BotProcess, room: &str) -> anyhow::Result<Instant> {
        let started = Instant::now();
        let mark = bot.send(&BotCommand::Join {
            room: room.to_owned(),
        })?;
        bot.wait(
            mark,
            JOIN_TIMEOUT,
            &format!("{} to join {room}", bot.name()),
            |e| matches!(e, BotEvent::Joined { room: joined, .. } if joined == room),
        )?;
        let joined_at = Instant::now();
        self.rec.step(format!(
            "{} joined {room} in {} ms",
            bot.name(),
            started.elapsed().as_millis()
        ));
        Ok(joined_at)
    }

    pub(super) fn measure_ms(&mut self, name: &str, since: Instant) {
        self.rec
            .number(name, since.elapsed().as_secs_f64() * 1000.0, "ms");
    }

    pub(super) fn require_probe(&self) -> anyhow::Result<()> {
        self.probe
            .render_devices()
            .map(|_| ())
            .context("the audio probe is not working")
    }

    pub(super) fn baseline(&mut self) -> anyhow::Result<ToneMeasurement> {
        self.require_probe()?;
        let m = self.probe.measure_tone(TONE_HZ, BASELINE_WINDOW)?;
        self.rec.number("baseline_total_rms", m.total_rms, "");
        self.rec.number("baseline_tone_rms", m.tone_rms, "");
        self.rec.number("baseline_coverage", m.coverage, "");
        if baseline_is_noisy(&m) {
            self.rec.step(format!(
                "warning: sound was already playing before the test (total_rms {:.4}), results are less reliable",
                m.total_rms
            ));
        }
        Ok(m)
    }

    pub(super) fn wait_tone_present(
        &mut self,
        label: &str,
        baseline: &ToneMeasurement,
        since: Instant,
        within: Duration,
    ) -> anyhow::Result<ToneMeasurement> {
        let mut polls = 0u32;
        loop {
            let m = self.probe.measure_tone(TONE_HZ, POLL_WINDOW)?;
            polls += 1;
            let verdict = tone_present(baseline, &m);
            if verdict.ok {
                self.rec.number(
                    &format!("{label}_time_to_tone"),
                    since.elapsed().as_secs_f64(),
                    "s",
                );
                self.rec
                    .number(&format!("{label}_tone_rms"), m.tone_rms, "");
                self.rec
                    .number(&format!("{label}_tone_ratio"), m.tone_ratio, "");
                self.rec
                    .number(&format!("{label}_total_rms"), m.total_rms, "");
                self.rec.number(&format!("{label}_peak"), m.peak, "");
                self.rec
                    .step(format!("{label}: tone detected, {}", verdict.reason));
                return Ok(m);
            }
            if since.elapsed() >= within {
                self.rec
                    .number(&format!("{label}_polls"), f64::from(polls), "");
                self.rec
                    .number(&format!("{label}_last_tone_rms"), m.tone_rms, "");
                self.rec
                    .number(&format!("{label}_last_total_rms"), m.total_rms, "");
                self.rec
                    .number(&format!("{label}_last_coverage"), m.coverage, "");
                bail!(
                    "{label}: the {TONE_HZ} Hz tone did not reach the default output device within {:.0} s ({polls} measurements; last: {}; total_rms {:.5}, coverage {:.2})",
                    within.as_secs_f64(),
                    verdict.reason,
                    m.total_rms,
                    m.coverage
                );
            }
        }
    }

    pub(super) fn wait_tone_absent(
        &mut self,
        label: &str,
        baseline: &ToneMeasurement,
        when_present: &ToneMeasurement,
        since: Instant,
        within: Duration,
    ) -> anyhow::Result<()> {
        loop {
            let m = self.probe.measure_tone(TONE_HZ, POLL_WINDOW)?;
            let verdict = tone_absent(baseline, when_present, &m);
            if verdict.ok {
                self.rec.number(
                    &format!("{label}_time_to_silence"),
                    since.elapsed().as_secs_f64(),
                    "s",
                );
                self.rec
                    .number(&format!("{label}_tone_rms"), m.tone_rms, "");
                self.rec
                    .step(format!("{label}: tone gone, {}", verdict.reason));
                return Ok(());
            }
            if since.elapsed() >= within {
                self.rec
                    .number(&format!("{label}_last_tone_rms"), m.tone_rms, "");
                bail!(
                    "{label}: the tone was still audible {:.0} s after the change ({})",
                    within.as_secs_f64(),
                    verdict.reason
                );
            }
        }
    }

    /// Polls `hz` in `POLL_WINDOW` chunks until `matches` holds `confirm` times in a row,
    /// or `within` elapses. Returns `(matched, last_measurement)`.
    pub(super) fn poll_tone(
        &self,
        hz: f64,
        within: Duration,
        confirm: u32,
        matches: impl Fn(&ToneMeasurement) -> bool,
    ) -> anyhow::Result<(bool, ToneMeasurement)> {
        poll_tone_with(self.probe, hz, POLL_WINDOW, within, confirm, matches)
    }
}

fn poll_tone_with(
    probe: &dyn AudioProbe,
    hz: f64,
    window: Duration,
    within: Duration,
    confirm: u32,
    matches: impl Fn(&ToneMeasurement) -> bool,
) -> anyhow::Result<(bool, ToneMeasurement)> {
    let started = Instant::now();
    let needed = confirm.max(1);
    let mut streak = 0u32;
    loop {
        let m = probe.measure_tone(hz, window)?;
        if matches(&m) {
            streak += 1;
            if streak >= needed {
                return Ok((true, m));
            }
        } else {
            streak = 0;
        }
        if started.elapsed() >= within {
            return Ok((false, m));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::Mutex;

    use super::*;

    struct ScriptedProbe {
        readings: Mutex<VecDeque<ToneMeasurement>>,
    }

    impl ScriptedProbe {
        fn new(rms_values: &[f64]) -> Self {
            let readings = rms_values
                .iter()
                .map(|&rms| ToneMeasurement {
                    hz: TONE_HZ,
                    sample_rate: 48_000,
                    samples: 24_000,
                    total_rms: rms,
                    tone_rms: rms,
                    tone_ratio: if rms > 0.0 { 1.0 } else { 0.0 },
                    peak: rms * 1.4,
                    coverage: 1.0,
                })
                .collect();
            Self {
                readings: Mutex::new(readings),
            }
        }
    }

    impl AudioProbe for ScriptedProbe {
        fn measure_tone(&self, hz: f64, _duration: Duration) -> anyhow::Result<ToneMeasurement> {
            let mut guard = self.readings.lock().unwrap();
            Ok(guard
                .pop_front()
                .unwrap_or_else(|| ToneMeasurement::silent(hz, 48_000)))
        }

        fn render_devices(&self) -> anyhow::Result<Vec<RenderDevice>> {
            Ok(Vec::new())
        }
    }

    #[test]
    fn poll_tone_requires_consecutive_matches_and_ignores_transient_pass() {
        let probe = ScriptedProbe::new(&[0.005, 0.021, 0.004, 0.0042]);
        let (ok, last) = poll_tone_with(
            &probe,
            TONE_HZ,
            Duration::ZERO,
            Duration::from_secs(5),
            2,
            |m| (0.002..=0.007).contains(&m.tone_rms),
        )
        .unwrap();
        assert!(ok);
        assert!((last.tone_rms - 0.0042).abs() < 1e-9);
    }

    #[test]
    fn poll_tone_returns_false_with_last_reading_on_timeout() {
        let probe = ScriptedProbe::new(&[0.005, 0.021]);
        let (ok, last) = poll_tone_with(&probe, TONE_HZ, Duration::ZERO, Duration::ZERO, 2, |m| {
            (0.002..=0.007).contains(&m.tone_rms)
        })
        .unwrap();
        assert!(!ok);
        assert!((last.tone_rms - 0.005).abs() < 1e-9);
    }
}
