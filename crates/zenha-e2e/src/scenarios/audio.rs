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

fn echo_reports(log: &[String]) -> Vec<(f64, f64)> {
    log.iter()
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
        .collect()
}

/// The listener's microphone is replaced by its own sound at half level, 60 ms late, like
/// headphones leaking into the microphone; the canceller must remove almost all of it.
/// The tone is 440 Hz because a pure 1290 Hz tone defeats the canceller even offline.
pub(super) fn echo_cancel(ctx: &mut Ctx<'_>) -> anyhow::Result<()> {
    const ECHO_TONE_HZ: f64 = 440.0;
    const ECHO_TIMEOUT: Duration = Duration::from_secs(16);
    const MIN_BEFORE_RMS: f64 = 20.0;
    const MIN_REDUCTION_DB: f64 = 20.0;
    const REQUIRED_REPORTS: usize = 3;
    let room = ctx.room();
    let invite = ctx.setup.invite.clone();
    let tone = ctx.spawn(TONE_BOT, Some(ECHO_TONE_HZ), false, &invite, None)?;
    ctx.join(&tone, &room)?;
    let listener = ctx.spawn_listener_with(LISTENER_BOT, Some(0.5))?;
    ctx.join(&listener, &room)?;
    // Wait until three consecutive 2 s echo reports show convergence (6 s of steady cancellation).
    let _ = poll_log(&listener, ECHO_TIMEOUT, |log| {
        let reports = echo_reports(log);
        let recent = reports
            .len()
            .checked_sub(REQUIRED_REPORTS)
            .map(|start| &reports[start..])?;
        recent
            .iter()
            .all(|(before, reduction)| *before >= MIN_BEFORE_RMS && *reduction >= MIN_REDUCTION_DB)
            .then_some(())
    });
    let reports = echo_reports(&listener.log_tail(usize::MAX));
    let Some(recent) = reports
        .len()
        .checked_sub(REQUIRED_REPORTS)
        .map(|start| &reports[start..])
    else {
        bail!("the listener logged only {} echo reports", reports.len());
    };
    for (index, (before, reduction)) in recent.iter().enumerate() {
        ctx.rec
            .number(&format!("echo_{index}_before_rms"), *before, "");
        ctx.rec
            .number(&format!("echo_{index}_reduction"), *reduction, "dB");
        if *before < MIN_BEFORE_RMS {
            bail!("the simulated echo is too quiet to measure (rms {before:.1})");
        }
        if *reduction < MIN_REDUCTION_DB {
            bail!("the echo was reduced by only {reduction:.1} dB");
        }
    }
    Ok(())
}

/// The speaker's enhanced pipeline is fed the diagnostic tone after the noise suppressor, so
/// a clean tone at the far end proves the path works and the raw microphone is not mixed in.
/// Switching modes must publish the new track before dropping the old one, and the listener's
/// audio must survive the last remote voice leaving and coming back.
pub(super) fn enhanced_mic(ctx: &mut Ctx<'_>) -> anyhow::Result<()> {
    const SPEAKER_BOT: &str = "speaker";
    const SUBSCRIBED: &str = "remote audio track subscribed";
    const UNSUBSCRIBED: &str = "remote audio track unsubscribed";
    const TAP_ENDED: &str = "received audio tap ended";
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
    // Enhanced is the default mode, so keep the listener on Standard and muted to avoid
    // publishing the diagnostic enhanced tone back to the speaker.
    listener.send(&BotCommand::SetNoiseSuppression {
        mode: NoiseKind::Standard,
    })?;
    listener.send(&BotCommand::SetMuted { muted: true })?;
    let since = ctx.join(&listener, &room)?;
    let present = ctx.wait_tone_present("enhanced", &baseline, since, TONE_WITHIN)?;

    let switch_mode = |mode: NoiseKind| -> anyhow::Result<(usize, usize)> {
        let mark = listener.log_tail(usize::MAX).len();
        speaker.send(&BotCommand::SetNoiseSuppression { mode })?;
        let _ = poll_log(&listener, EVENT_TIMEOUT, |lines| {
            let fresh = lines.get(mark..).unwrap_or_default();
            let has_sub = fresh.iter().any(|line| line.contains(SUBSCRIBED));
            let has_unsub = fresh.iter().any(|line| line.contains(UNSUBSCRIBED));
            (has_sub && has_unsub).then_some(())
        });
        let lines = listener.log_tail(usize::MAX);
        let fresh = lines.get(mark..).unwrap_or_default();
        let first = |needle: &str| fresh.iter().position(|line| line.contains(needle));
        match (first(SUBSCRIBED), first(UNSUBSCRIBED)) {
            (Some(new), Some(old)) if new < old => Ok((mark, mark + old + 1)),
            (new, old) => bail!(
                "switch to {mode:?}: the listener was left without the speaker's voice (subscribed at {new:?}, unsubscribed at {old:?})"
            ),
        }
    };

    let since = Instant::now();
    switch_mode(NoiseKind::Standard)?;
    ctx.wait_tone_absent("standard", &baseline, &present, since, ABSENT_WITHIN)?;

    let since = Instant::now();
    let (switch_mark, unsub_end) = switch_mode(NoiseKind::Enhanced)?;
    let present = ctx.wait_tone_present("enhanced_again", &baseline, since, TONE_WITHIN)?;

    let taps_after = |lines: &[String]| -> Vec<(f64, f64)> {
        let tap_start = lines
            .get(switch_mark..)
            .unwrap_or_default()
            .iter()
            .position(|line| {
                line.contains(TAP_ENDED) && line.contains(&format!("identity={SPEAKER_BOT}"))
            })
            .map_or(unsub_end, |pos| (switch_mark + pos + 1).max(unsub_end));
        audio_taps(
            lines.get(tap_start..).unwrap_or_default(),
            SPEAKER_BOT,
            "voice",
        )
    };
    // The new track's first tap starts before its audio settles, so it needs one more.
    let _ = poll_log(&listener, EVENT_TIMEOUT, |lines| {
        let taps = taps_after(lines);
        (taps.len() >= 4).then_some(())
    });
    let taps = taps_after(&listener.log_tail(usize::MAX));
    let Some(recent) = taps
        .len()
        .checked_sub(3)
        .filter(|&start| start >= 1)
        .map(|start| &taps[start..])
    else {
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

    let listener_mark = listener.mark();
    let listener_log_mark = listener.log_tail(usize::MAX).len();
    let left_at = Instant::now();
    let mark = speaker.send(&BotCommand::Leave)?;
    speaker.wait(mark, EVENT_TIMEOUT, "the speaker to leave", |e| {
        matches!(e, BotEvent::Left)
    })?;
    listener.wait(
        listener_mark,
        EVENT_TIMEOUT,
        "the listener to see the speaker leave",
        |e| matches!(e, BotEvent::ParticipantLeft { identity } if identity == SPEAKER_BOT),
    )?;
    wait_log(
        &listener,
        EVENT_TIMEOUT,
        "the speaker's audio track to unsubscribe",
        |lines| {
            lines
                .get(listener_log_mark..)
                .unwrap_or_default()
                .iter()
                .any(|line| line.contains(UNSUBSCRIBED))
                .then_some(())
        },
    )?;
    ctx.wait_tone_absent("left", &baseline, &present, left_at, ABSENT_WITHIN)?;
    // Alone in the room, a capture tied to the playout dies within a moment; give it time to log.
    std::thread::sleep(Duration::from_secs(2));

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

/// Checks per-participant volume scaling (100%, 50%, 200%, 0%) and verifies that a 20%
/// setting sticks across deafen, remote mute, rejoin and another participant joining.
pub(super) fn participant_volume(ctx: &mut Ctx<'_>) -> anyhow::Result<()> {
    const STICKY_PERCENT: u16 = 20;
    const SUBSCRIBED: &str = "remote audio track subscribed";
    let AudibleRoom {
        baseline,
        listener,
        tone,
        ..
    } = audible_room(ctx)?;
    let room = ctx.room();

    listener.send(&BotCommand::SetParticipantVolume {
        identity: TONE_BOT.to_owned(),
        percent: 100,
    })?;
    let (ok, m) = ctx.poll_tone(TONE_HZ, ABSENT_WITHIN, 2, |m| m.tone_rms >= MIN_TONE_RMS)?;
    ctx.rec.number("volume_100_tone_rms", m.tone_rms, "");
    if !ok {
        bail!("volume 100 plays no tone (tone_rms {:.5})", m.tone_rms);
    }
    let full = m.tone_rms;

    listener.send(&BotCommand::SetParticipantVolume {
        identity: TONE_BOT.to_owned(),
        percent: 50,
    })?;
    let (ok, m) = ctx.poll_tone(TONE_HZ, ABSENT_WITHIN, 2, |m| {
        (0.35..=0.70).contains(&(m.tone_rms / full))
    })?;
    ctx.rec.number("volume_50_tone_rms", m.tone_rms, "");
    let half = m.tone_rms / full;
    if !ok {
        bail!("volume 50 should play at half the level, got {half:.2}");
    }

    listener.send(&BotCommand::SetParticipantVolume {
        identity: TONE_BOT.to_owned(),
        percent: 200,
    })?;
    let (ok, m) = ctx.poll_tone(TONE_HZ, ABSENT_WITHIN, 2, |m| {
        (1.5..=2.6).contains(&(m.tone_rms / full))
    })?;
    ctx.rec.number("volume_200_tone_rms", m.tone_rms, "");
    let double = m.tone_rms / full;
    if !ok {
        bail!("volume 200 should play at twice the level, got {double:.2}");
    }

    listener.send(&BotCommand::SetParticipantVolume {
        identity: TONE_BOT.to_owned(),
        percent: 0,
    })?;
    let (ok, m) = ctx.poll_tone(TONE_HZ, ABSENT_WITHIN, 1, |m| m.tone_rms <= MIN_TONE_RMS)?;
    ctx.rec.number("volume_0_tone_rms", m.tone_rms, "");
    if !ok {
        bail!("volume 0 still plays the tone (tone_rms {:.5})", m.tone_rms);
    }

    let check_sticky = |ctx: &mut Ctx<'_>, label: &str, within: Duration| -> anyhow::Result<()> {
        let (ok, m) = ctx.poll_tone(TONE_HZ, within, 2, |m| {
            (0.1..=0.35).contains(&(m.tone_rms / full))
        })?;
        let ratio = m.tone_rms / full;
        ctx.rec.number(&format!("{label}_tone_rms"), m.tone_rms, "");
        ctx.rec.number(&format!("{label}_ratio"), ratio, "");
        if !ok {
            bail!("after {label} the participant plays at {ratio:.2} of full, expected about 0.2");
        }
        Ok(())
    };
    let wait_silent = |ctx: &Ctx<'_>, what: &str| -> anyhow::Result<()> {
        let limit = (0.08 * full).max(1.5 * baseline.tone_rms).max(MIN_TONE_RMS);
        let (ok, m) = ctx.poll_tone(TONE_HZ, ABSENT_WITHIN, 1, |m| m.tone_rms <= limit)?;
        if !ok {
            bail!(
                "the tone stayed audible during {what} (tone_rms {:.5}, limit {limit:.5})",
                m.tone_rms
            );
        }
        Ok(())
    };

    listener.send(&BotCommand::SetParticipantVolume {
        identity: TONE_BOT.to_owned(),
        percent: STICKY_PERCENT,
    })?;
    check_sticky(ctx, "set", ABSENT_WITHIN)?;

    listener.send(&BotCommand::SetDeafened { deafened: true })?;
    wait_silent(ctx, "deafen")?;
    listener.send(&BotCommand::SetDeafened { deafened: false })?;
    check_sticky(ctx, "undeafen", TONE_WITHIN)?;

    let mark = listener.mark();
    tone.send(&BotCommand::SetMuted { muted: true })?;
    listener.wait(mark, EVENT_TIMEOUT, "the remote mute event", |e| {
        matches!(e, BotEvent::ParticipantMuteChanged { identity, muted: true } if identity == TONE_BOT)
    })?;
    wait_silent(ctx, "remote mute")?;
    let mark = listener.mark();
    tone.send(&BotCommand::SetMuted { muted: false })?;
    listener.wait(mark, EVENT_TIMEOUT, "the remote unmute event", |e| {
        matches!(e, BotEvent::ParticipantMuteChanged { identity, muted: false } if identity == TONE_BOT)
    })?;
    check_sticky(ctx, "remote_unmute", TONE_WITHIN)?;

    let listener_mark = listener.mark();
    let mark = tone.send(&BotCommand::Leave)?;
    tone.wait(mark, EVENT_TIMEOUT, "the tone bot to leave", |e| {
        matches!(e, BotEvent::Left)
    })?;
    listener.wait(
        listener_mark,
        EVENT_TIMEOUT,
        "the listener to see the tone bot leave",
        |e| matches!(e, BotEvent::ParticipantLeft { identity } if identity == TONE_BOT),
    )?;
    let listener_log_mark = listener.log_tail(usize::MAX).len();
    ctx.join(&tone, &room)?;
    wait_log(
        &listener,
        EVENT_TIMEOUT,
        "the rejoined tone track to subscribe",
        |lines| {
            lines
                .get(listener_log_mark..)
                .unwrap_or_default()
                .iter()
                .any(|line| {
                    line.contains(SUBSCRIBED) && line.contains(&format!("identity={TONE_BOT}"))
                })
                .then_some(())
        },
    )?;
    check_sticky(ctx, "rejoin", TONE_WITHIN)?;

    let listener_mark = listener.mark();
    let listener_log_mark = listener.log_tail(usize::MAX).len();
    let newcomer = ctx.spawn_listener("newcomer")?;
    newcomer.send(&BotCommand::SetMuted { muted: true })?;
    newcomer.send(&BotCommand::SetDeafened { deafened: true })?;
    ctx.join(&newcomer, &room)?;
    listener.wait(
        listener_mark,
        EVENT_TIMEOUT,
        "the listener to see the newcomer",
        |e| matches!(e, BotEvent::ParticipantJoined { participant } if participant.identity == "newcomer"),
    )?;
    let _ = poll_log(&listener, Duration::from_secs(2), |lines| {
        lines
            .get(listener_log_mark..)
            .unwrap_or_default()
            .iter()
            .any(|line| line.contains(SUBSCRIBED) && line.contains("identity=newcomer"))
            .then_some(())
    });
    check_sticky(ctx, "newcomer", ABSENT_WITHIN)?;
    Ok(())
}

/// The SDK's full reconnect (after a short network drop) rebuilds the peer connections; voice
/// must keep flowing afterwards, first when the listener reconnects, then when the speaker does.
pub(super) fn full_reconnect(ctx: &mut Ctx<'_>) -> anyhow::Result<()> {
    const LISTENER_AFTER: Duration = Duration::from_secs(10);
    const TONE_AFTER: Duration = Duration::from_secs(30);
    const SETTLE: Duration = Duration::from_secs(2);
    let room = ctx.room();
    let baseline = ctx.baseline()?;
    let invite = ctx.setup.invite.clone();
    let mut spec = ctx.spec(TONE_BOT, Some(TONE_HZ), false, &invite, None);
    spec.full_reconnect_after = Some(TONE_AFTER);
    let tone = ctx.spawn_with(spec)?;
    let tone_mark = tone.mark();
    ctx.join(&tone, &room)?;
    let mut spec = ctx.spec(LISTENER_BOT, None, false, &invite, None);
    spec.full_reconnect_after = Some(LISTENER_AFTER);
    let listener = ctx.spawn_with(spec)?;
    let listener = ctx.setup_listener(listener)?;
    let listener_mark = listener.mark();
    let since = ctx.join(&listener, &room)?;
    ctx.wait_tone_present("initial", &baseline, since, TONE_WITHIN)?;

    for (bot, mark, label) in [
        (&listener, listener_mark, "listener_reconnected"),
        (&tone, tone_mark, "speaker_reconnected"),
    ] {
        bot.wait(
            mark,
            TONE_AFTER + EVENT_TIMEOUT,
            "the full reconnect",
            |e| matches!(e, BotEvent::Reconnected),
        )?;
        std::thread::sleep(SETTLE);
        ctx.wait_tone_present(label, &baseline, Instant::now(), TONE_WITHIN)?;
    }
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
    const MUTED_HZ: f64 = 392.0;
    const DEAFENED_HZ: f64 = 196.0;
    const WINDOW: Duration = Duration::from_millis(1000);
    const CUE_LEAD: Duration = Duration::from_millis(300);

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

    let (ok, after) = ctx.poll_tone(MUTED_HZ, ABSENT_WITHIN, 1, |m| m.tone_rms < MIN_TONE_RMS)?;
    ctx.rec.number("after_tone_rms", after.tone_rms, "");
    if !ok {
        bail!(
            "the cue is still audible after stopping (tone_rms {:.5})",
            after.tone_rms
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn echo_reports_parses_before_rms_and_reduction_db() {
        let log = [
            "2026-12-01T10:00:00Z INFO zenha_core: unrelated line",
            "2026-12-01T10:00:02Z INFO zenha_core: echo test before_rms=\"350.2\" after_rms=\"12.1\" reduction_db=\"29.2\" queued=2880",
            "2026-12-01T10:00:04Z INFO zenha_core: echo test before_rms=340.0 after_rms=10.0 reduction_db=30.6 queued=2880",
        ]
        .map(str::to_owned);
        assert_eq!(echo_reports(&log), vec![(350.2, 29.2), (340.0, 30.6)]);
    }
}
