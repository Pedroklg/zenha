//! Audio scenarios: output, microphone, mute, deafen, volume and confirmation sounds.

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::bail;

use super::ctx::*;
use crate::controller::BotProcess;
use crate::detect::{MIN_TONE_RMS, TONE_AMPLITUDE, TONE_HZ};
use crate::dsp::ToneMeasurement;
use crate::protocol::{BotCommand, BotEvent, NoiseKind};

pub(super) fn playout_listener_first(ctx: &mut Ctx<'_>) -> anyhow::Result<()> {
    let room = ctx.room();
    let listener = ctx.spawn_listener(LISTENER_BOT)?;
    ctx.join(&listener, &room)?;
    let baseline = ctx.baseline()?;
    let tone = ctx.spawn_tone(TONE_BOT, false)?;
    let since = ctx.join(&tone, &room)?;
    ctx.wait_tone_present("playout", &baseline, since, TONE_WITHIN)?;
    Ok(())
}

pub(super) fn playout_tone_first(ctx: &mut Ctx<'_>) -> anyhow::Result<()> {
    let room = ctx.room();
    let baseline = ctx.baseline()?;
    let tone = ctx.spawn_tone(TONE_BOT, false)?;
    ctx.join(&tone, &room)?;
    let listener = ctx.spawn_listener(LISTENER_BOT)?;
    let since = ctx.join(&listener, &room)?;
    ctx.wait_tone_present("playout", &baseline, since, TONE_WITHIN)?;
    Ok(())
}

pub(super) fn playout_explicit_device(ctx: &mut Ctx<'_>) -> anyhow::Result<()> {
    let room = ctx.room();
    let baseline = ctx.baseline()?;
    let default = ctx.probe.default_render_device()?;
    ctx.rec.text("default_render_device", default.name.clone());
    let tone = ctx.spawn_tone(TONE_BOT, false)?;
    ctx.join(&tone, &room)?;

    let listener = ctx.spawn_listener(LISTENER_BOT)?;
    ctx.select_output(&listener, &default)?;
    let since = ctx.join(&listener, &room)?;
    ctx.wait_tone_present("playout", &baseline, since, TONE_WITHIN)?;
    Ok(())
}

/// Tone and listener joined, tone confirmed, ready for the toggling scenarios.
pub(super) struct AudibleRoom {
    baseline: ToneMeasurement,
    present: ToneMeasurement,
    tone: Arc<BotProcess>,
    listener: Arc<BotProcess>,
}

pub(super) fn audible_room(ctx: &mut Ctx<'_>) -> anyhow::Result<AudibleRoom> {
    let room = ctx.room();
    let baseline = ctx.baseline()?;
    let tone = ctx.spawn_tone(TONE_BOT, false)?;
    ctx.join(&tone, &room)?;
    let listener = ctx.spawn_listener(LISTENER_BOT)?;
    let since = ctx.join(&listener, &room)?;
    let present = ctx.wait_tone_present("initial", &baseline, since, TONE_WITHIN)?;
    Ok(AudibleRoom {
        baseline,
        present,
        tone,
        listener,
    })
}

/// Level and dominant frequency a bot logged for the audio received from `identity`.
pub(super) fn audio_taps(log: &[String], identity: &str, kind: &str) -> Vec<(f64, f64)> {
    let marker = format!("received audio tap identity={identity} kind=\"{kind}\" ");
    log.iter()
        .filter_map(|line| {
            let rest = line.split_once(marker.as_str())?.1;
            let field = |name: &str| -> Option<f64> {
                rest.split_whitespace()
                    .find_map(|part| part.strip_prefix(name))?
                    .parse()
                    .ok()
            };
            Some((field("rms=")?, field("hz=")?))
        })
        .collect()
}

/// The listener's microphone is replaced by its own sound at half level, 60 ms late, like
/// headphones leaking into the microphone; the canceller must remove almost all of it.
/// The tone is 440 Hz because a pure 1290 Hz tone defeats the canceller even offline.
pub(super) fn echo_cancel(ctx: &mut Ctx<'_>) -> anyhow::Result<()> {
    const ECHO_TONE_HZ: f64 = 440.0;
    const LISTEN_FOR: Duration = Duration::from_secs(14);
    const MIN_REDUCTION_DB: f64 = 20.0;
    let room = ctx.room();
    let invite = ctx.setup.invite.clone();
    let tone = ctx.spawn(TONE_BOT, Some(ECHO_TONE_HZ), false, &invite, None)?;
    ctx.join(&tone, &room)?;
    let listener = ctx.spawn_listener_with(LISTENER_BOT, Some(0.5))?;
    ctx.join(&listener, &room)?;
    std::thread::sleep(LISTEN_FOR);
    let reports: Vec<(f64, f64)> = listener
        .log_tail(usize::MAX)
        .iter()
        .filter(|line| line.contains("echo test"))
        .filter_map(|line| {
            let field = |name: &str| -> Option<f64> {
                line.split_whitespace()
                    .find_map(|part| part.strip_prefix(name))?
                    .trim_matches('"')
                    .parse()
                    .ok()
            };
            Some((field("before_rms=")?, field("reduction_db=")?))
        })
        .collect();
    let Some(recent) = reports.len().checked_sub(3).map(|start| &reports[start..]) else {
        bail!("the listener logged only {} echo reports", reports.len());
    };
    for (index, (before, reduction)) in recent.iter().enumerate() {
        ctx.rec
            .number(&format!("echo_{index}_before_rms"), *before, "");
        ctx.rec
            .number(&format!("echo_{index}_reduction"), *reduction, "dB");
        if *before < 20.0 {
            bail!("the simulated echo is too quiet to measure (rms {before:.1})");
        }
        if *reduction < MIN_REDUCTION_DB {
            bail!("the echo was reduced by only {reduction:.1} dB");
        }
    }
    Ok(())
}

pub(super) fn enhanced_mic(ctx: &mut Ctx<'_>) -> anyhow::Result<()> {
    const SPEAKER_BOT: &str = "speaker";
    let room = ctx.room();
    let baseline = ctx.baseline()?;
    let speaker = ctx.spawn_listener(SPEAKER_BOT)?;
    speaker.send(&BotCommand::SetNoiseSuppression {
        mode: NoiseKind::Enhanced,
    })?;
    speaker.send(&BotCommand::SetNoiseGate { db: Some(-40) })?;
    ctx.join(&speaker, &room)?;
    let listener = ctx.spawn_listener(LISTENER_BOT)?;
    // Enhanced is the default mode, so keep the listener on Standard and muted to avoid
    // publishing the diagnostic enhanced tone back to the speaker.
    listener.send(&BotCommand::SetNoiseSuppression {
        mode: NoiseKind::Standard,
    })?;
    listener.send(&BotCommand::SetMuted { muted: true })?;
    let since = ctx.join(&listener, &room)?;
    let present = ctx.wait_tone_present("enhanced", &baseline, since, TONE_WITHIN)?;

    let since = Instant::now();
    speaker.send(&BotCommand::SetNoiseSuppression {
        mode: NoiseKind::Standard,
    })?;
    ctx.wait_tone_absent("standard", &baseline, &present, since, ABSENT_WITHIN)?;

    let since = Instant::now();
    speaker.send(&BotCommand::SetNoiseSuppression {
        mode: NoiseKind::Enhanced,
    })?;
    ctx.wait_tone_present("enhanced_again", &baseline, since, TONE_WITHIN)?;

    std::thread::sleep(Duration::from_secs(4));
    let taps = audio_taps(&listener.log_tail(usize::MAX), SPEAKER_BOT, "voice");
    let Some(recent) = taps.len().checked_sub(3).map(|start| &taps[start..]) else {
        bail!("the listener logged only {} audio taps", taps.len());
    };
    let expected_rms = TONE_AMPLITUDE / std::f64::consts::SQRT_2;
    for (index, (rms, hz)) in recent.iter().enumerate() {
        ctx.rec.number(&format!("tap_{index}_rms"), *rms, "");
        ctx.rec.number(&format!("tap_{index}_hz"), *hz, "Hz");
        if (hz - TONE_HZ).abs() > 25.0 || (rms / expected_rms - 1.0).abs() > 0.25 {
            bail!(
                "the received audio is not the clean tone (rms {rms:.4}, {hz:.0} Hz; expected rms {expected_rms:.4}, {TONE_HZ} Hz): the raw microphone is probably mixed in"
            );
        }
    }
    Ok(())
}

/// In a room of two, a microphone switch must publish the new track before dropping the old
/// one, and the listener's audio must survive the last remote voice leaving and coming back.
pub(super) fn mic_switch(ctx: &mut Ctx<'_>) -> anyhow::Result<()> {
    const SPEAKER_BOT: &str = "speaker";
    const SETTLE: Duration = Duration::from_secs(6);
    const SUBSCRIBED: &str = "remote audio track subscribed";
    const UNSUBSCRIBED: &str = "remote audio track unsubscribed";
    const ADM_FAILURES: [&str; 2] = ["when using the built-in AEC", "ended prematurely"];
    let room = ctx.room();
    let baseline = ctx.baseline()?;
    let speaker = ctx.spawn_listener(SPEAKER_BOT)?;
    speaker.send(&BotCommand::SetNoiseSuppression {
        mode: NoiseKind::Enhanced,
    })?;
    speaker.send(&BotCommand::SetNoiseGate { db: Some(-40) })?;
    ctx.join(&speaker, &room)?;
    let listener = ctx.spawn_listener(LISTENER_BOT)?;
    listener.send(&BotCommand::SetNoiseSuppression {
        mode: NoiseKind::Standard,
    })?;
    listener.send(&BotCommand::SetMuted { muted: true })?;
    let since = ctx.join(&listener, &room)?;
    ctx.wait_tone_present("before", &baseline, since, TONE_WITHIN)?;

    for mode in [NoiseKind::Standard, NoiseKind::Enhanced] {
        let mark = listener.log_tail(usize::MAX).len();
        speaker.send(&BotCommand::SetNoiseSuppression { mode })?;
        std::thread::sleep(SETTLE);
        let lines = listener.log_tail(usize::MAX);
        let fresh = lines.get(mark..).unwrap_or_default();
        let first = |needle: &str| fresh.iter().position(|line| line.contains(needle));
        match (first(SUBSCRIBED), first(UNSUBSCRIBED)) {
            (Some(new), Some(old)) if new < old => {}
            (new, old) => bail!(
                "switch to {mode:?}: the listener was left without the speaker's voice (subscribed at {new:?}, unsubscribed at {old:?})"
            ),
        }
    }
    ctx.wait_tone_present("after", &baseline, Instant::now(), TONE_WITHIN)?;

    let mark = speaker.send(&BotCommand::Leave)?;
    speaker.wait(mark, EVENT_TIMEOUT, "the speaker to leave", |e| {
        matches!(e, BotEvent::Left)
    })?;
    std::thread::sleep(SETTLE);
    let since = ctx.join(&speaker, &room)?;
    ctx.wait_tone_present("rejoined", &baseline, since, TONE_WITHIN)?;
    let failures: Vec<_> = listener
        .log_tail(usize::MAX)
        .into_iter()
        .filter(|line| ADM_FAILURES.iter().any(|needle| line.contains(needle)))
        .collect();
    if let Some(first) = failures.first() {
        bail!(
            "the listener's audio device logged {} failure(s), first: {first}",
            failures.len()
        );
    }
    Ok(())
}

pub(super) fn mute(ctx: &mut Ctx<'_>) -> anyhow::Result<()> {
    let AudibleRoom {
        baseline,
        present,
        tone,
        listener,
    } = audible_room(ctx)?;

    for (muted, label) in [(true, "muted"), (false, "unmuted")] {
        let mark = listener.mark();
        let sent = Instant::now();
        tone.send(&BotCommand::SetMuted { muted })?;
        listener.wait(mark, EVENT_TIMEOUT, "the mute event", move |e| {
            matches!(e, BotEvent::ParticipantMuteChanged { identity, muted: m } if identity == TONE_BOT && *m == muted)
        })?;
        ctx.measure_ms(&format!("{label}_event_latency"), sent);
        if muted {
            ctx.wait_tone_absent(label, &baseline, &present, sent, ABSENT_WITHIN)?;
        } else {
            ctx.wait_tone_present(label, &baseline, sent, TONE_WITHIN)?;
        }
    }
    Ok(())
}

pub(super) fn participant_volume(ctx: &mut Ctx<'_>) -> anyhow::Result<()> {
    const SETTLE: Duration = Duration::from_millis(1500);
    const WINDOW: Duration = Duration::from_millis(1000);
    let AudibleRoom { listener, .. } = audible_room(ctx)?;

    let level = |ctx: &mut Ctx<'_>, percent: u16| -> anyhow::Result<f64> {
        listener.send(&BotCommand::SetParticipantVolume {
            identity: TONE_BOT.to_owned(),
            percent,
        })?;
        std::thread::sleep(SETTLE);
        let m = ctx.probe.measure_tone(TONE_HZ, WINDOW)?;
        ctx.rec
            .number(&format!("volume_{percent}_tone_rms"), m.tone_rms, "");
        Ok(m.tone_rms)
    };

    let full = level(ctx, 100)?;
    if full < MIN_TONE_RMS {
        bail!("volume 100 plays no tone (tone_rms {full:.5})");
    }
    let half = level(ctx, 50)? / full;
    if !(0.35..=0.70).contains(&half) {
        bail!("volume 50 should play at half the level, got {half:.2}");
    }
    let double = level(ctx, 200)? / full;
    if !(1.5..=2.6).contains(&double) {
        bail!("volume 200 should play at twice the level, got {double:.2}");
    }
    let silent = level(ctx, 0)?;
    if silent > MIN_TONE_RMS {
        bail!("volume 0 still plays the tone (tone_rms {silent:.5})");
    }
    Ok(())
}

/// A participant turned down to 20% must stay there whatever happens around the track.
pub(super) fn volume_sticks(ctx: &mut Ctx<'_>) -> anyhow::Result<()> {
    const PERCENT: u16 = 20;
    const SETTLE: Duration = Duration::from_millis(2000);
    const PAUSE: Duration = Duration::from_millis(1000);
    const WINDOW: Duration = Duration::from_millis(1000);
    let AudibleRoom { listener, tone, .. } = audible_room(ctx)?;
    let room = ctx.room();
    let measure = |ctx: &mut Ctx<'_>, label: &str| -> anyhow::Result<f64> {
        std::thread::sleep(SETTLE);
        let m = ctx.probe.measure_tone(TONE_HZ, WINDOW)?;
        ctx.rec.number(&format!("{label}_tone_rms"), m.tone_rms, "");
        Ok(m.tone_rms)
    };
    let full = measure(ctx, "full")?;
    if full < MIN_TONE_RMS {
        bail!("the tone is not playing (tone_rms {full:.5})");
    }
    let check = |ctx: &mut Ctx<'_>, label: &str| -> anyhow::Result<()> {
        let ratio = measure(ctx, label)? / full;
        ctx.rec.number(&format!("{label}_ratio"), ratio, "");
        if !(0.1..=0.35).contains(&ratio) {
            bail!("after {label} the participant plays at {ratio:.2} of full, expected about 0.2");
        }
        Ok(())
    };
    listener.send(&BotCommand::SetParticipantVolume {
        identity: TONE_BOT.to_owned(),
        percent: PERCENT,
    })?;
    check(ctx, "set")?;

    listener.send(&BotCommand::SetDeafened { deafened: true })?;
    std::thread::sleep(PAUSE);
    listener.send(&BotCommand::SetDeafened { deafened: false })?;
    check(ctx, "undeafen")?;

    tone.send(&BotCommand::SetMuted { muted: true })?;
    std::thread::sleep(PAUSE);
    tone.send(&BotCommand::SetMuted { muted: false })?;
    check(ctx, "remote_unmute")?;

    let mark = tone.send(&BotCommand::Leave)?;
    tone.wait(mark, EVENT_TIMEOUT, "the tone bot to leave", |e| {
        matches!(e, BotEvent::Left)
    })?;
    ctx.join(&tone, &room)?;
    check(ctx, "rejoin")?;

    let newcomer = ctx.spawn_listener("newcomer")?;
    newcomer.send(&BotCommand::SetMuted { muted: true })?;
    newcomer.send(&BotCommand::SetDeafened { deafened: true })?;
    ctx.join(&newcomer, &room)?;
    check(ctx, "newcomer")?;
    Ok(())
}

pub(super) fn deafen(ctx: &mut Ctx<'_>) -> anyhow::Result<()> {
    let AudibleRoom {
        baseline,
        present,
        listener,
        ..
    } = audible_room(ctx)?;

    let sent = Instant::now();
    listener.send(&BotCommand::SetDeafened { deafened: true })?;
    ctx.wait_tone_absent("deafened", &baseline, &present, sent, ABSENT_WITHIN)?;

    let sent = Instant::now();
    listener.send(&BotCommand::SetDeafened { deafened: false })?;
    ctx.wait_tone_present("undeafened", &baseline, sent, TONE_WITHIN)?;
    Ok(())
}

pub(super) fn cue(ctx: &mut Ctx<'_>) -> anyhow::Result<()> {
    const MUTED_HZ: f64 = 880.0;
    const DEAFENED_HZ: f64 = 440.0;
    const WINDOW: Duration = Duration::from_millis(1000);
    const CUE_LEAD: Duration = Duration::from_millis(300);
    const AFTER_WAIT: Duration = Duration::from_millis(500);

    ctx.require_probe()?;
    let room = ctx.room();
    let listener = ctx.spawn_listener(LISTENER_BOT)?;
    ctx.join(&listener, &room)?;

    let baseline = ctx.probe.measure_tone(MUTED_HZ, WINDOW)?;
    ctx.rec.number("baseline_tone_rms", baseline.tone_rms, "");
    ctx.rec.number("baseline_total_rms", baseline.total_rms, "");

    for (cue_name, hz) in [("muted", MUTED_HZ), ("deafened", DEAFENED_HZ)] {
        let probe = ctx.probe;
        // The cue is sent after capture starts so it lands mid-window, away from the Hann edges.
        let m = std::thread::scope(|scope| {
            let measuring = scope.spawn(|| probe.measure_tone(hz, WINDOW));
            std::thread::sleep(CUE_LEAD);
            listener.send(&BotCommand::PlayCue {
                cue: cue_name.to_owned(),
            })?;
            measuring
                .join()
                .map_err(|_| anyhow::anyhow!("the measuring thread panicked"))?
        })?;
        ctx.rec
            .number(&format!("{cue_name}_tone_rms"), m.tone_rms, "");
        ctx.rec
            .number(&format!("{cue_name}_total_rms"), m.total_rms, "");
        ctx.rec.number(&format!("{cue_name}_peak"), m.peak, "");
        ctx.rec
            .number(&format!("{cue_name}_tone_ratio"), m.tone_ratio, "");
        if m.tone_rms < MIN_TONE_RMS || m.tone_rms < 5.0 * baseline.tone_rms {
            bail!(
                "cue {cue_name} at {hz} Hz not heard (tone_rms {:.5}, tone_ratio {:.2}, baseline {:.5})",
                m.tone_rms,
                m.tone_ratio,
                baseline.tone_rms
            );
        }
    }

    std::thread::sleep(AFTER_WAIT);
    let after = ctx.probe.measure_tone(MUTED_HZ, WINDOW)?;
    ctx.rec.number("after_tone_rms", after.tone_rms, "");
    if after.tone_rms >= MIN_TONE_RMS {
        bail!(
            "the cue is still audible after stopping (tone_rms {:.5})",
            after.tone_rms
        );
    }
    Ok(())
}
