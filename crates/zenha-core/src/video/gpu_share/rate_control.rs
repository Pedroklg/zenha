//! Encode latency adaptation, submit pacing and bitrate limits.

use std::time::{Duration, Instant};

use super::metrics::LatencyRecorder;

const ADAPTED_LOW_FPS: u32 = 30;
const GOVERNOR_EVAL_WINDOW: Duration = Duration::from_secs(1);
const GOVERNOR_MAX_IDLE_GAP: Duration = Duration::from_millis(500);
const GOVERNOR_MIN_SAMPLES: usize = 3;
const GOVERNOR_DOWN_STREAK: Duration = Duration::from_secs(3);
const GOVERNOR_UP_STREAK: Duration = Duration::from_secs(10);
const GOVERNOR_UP_BUDGET_RATIO: f64 = 0.60;
const RATE_GUARD_TOLERANCE: f64 = 1.2;
const RATE_GUARD_CAPACITY_SECS: f64 = 0.75;

/// Adapts the target send rate between `base_fps` and 30 fps with hysteresis based on p95 encode time.
pub(super) struct FpsGovernor {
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
    pub(super) fn new(base_fps: u32) -> Self {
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

    pub(super) fn current_fps(&self) -> u32 {
        self.current_fps
    }

    /// Observes one frame's encode duration in ms and returns `Some(new_fps)` on a rate change.
    pub(super) fn observe(&mut self, encode_ms: f64, now: Instant) -> Option<u32> {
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
pub(super) struct SubmitThrottle {
    base_fps: u32,
    base_interval: Duration,
    last_submitted_slot: Option<Instant>,
}

impl SubmitThrottle {
    pub(super) fn new(base_fps: u32, base_interval: Duration) -> Self {
        Self {
            base_fps,
            base_interval,
            last_submitted_slot: None,
        }
    }

    pub(super) fn should_submit(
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

    pub(super) fn mark_submitted(&mut self, slot_time: Instant) {
        self.last_submitted_slot = Some(slot_time);
    }

    pub(super) fn reset(&mut self) {
        self.last_submitted_slot = None;
    }
}

/// The AMD encoder overshoots after every bitrate update, so noise in the estimate is not worth one.
pub(super) fn bitrate_change_matters(applied_bps: u32, target_bps: u32) -> bool {
    !(0.95..=1.1).contains(&(f64::from(target_bps) / f64::from(applied_bps)))
}

/// Token-bucket bitrate guard that skips non-essential submits when an encoder overshoots target.
pub(super) struct RateGuard {
    target_bitrate_bps: u64,
    tokens_bytes: f64,
    last_refill: Option<Instant>,
}

impl RateGuard {
    pub(super) fn new(target_bitrate_bps: u64) -> Self {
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
    pub(super) fn set_target(&mut self, target_bitrate_bps: u64) {
        self.target_bitrate_bps = target_bitrate_bps;
        self.tokens_bytes = self.tokens_bytes.min(self.capacity_bytes());
    }

    pub(super) fn reset(&mut self) {
        self.tokens_bytes = self.capacity_bytes();
        self.last_refill = None;
    }

    pub(super) fn allow_submit(&mut self, now: Instant, force_key: bool, due: bool) -> bool {
        self.refill(now);
        if force_key || due || self.target_bitrate_bps == 0 {
            return true;
        }
        self.tokens_bytes >= 0.0
    }

    pub(super) fn record_output(&mut self, bytes: usize, now: Instant) {
        self.refill(now);
        if self.target_bitrate_bps == 0 {
            return;
        }
        let floor = -self.fill_rate_bytes_per_sec();
        self.tokens_bytes = (self.tokens_bytes - bytes as f64).max(floor);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn encoder_bitrate_ignores_estimate_noise_and_follows_real_changes() {
        for noise in [6_000_000, 5_800_000, 6_300_000, 6_600_000] {
            assert!(!bitrate_change_matters(6_000_000, noise), "{noise}");
        }
        for change in [300_000, 5_600_000, 6_700_000, 8_000_000] {
            assert!(bitrate_change_matters(6_000_000, change), "{change}");
        }
        assert!(bitrate_change_matters(u32::MAX, 300_000));
        assert!(!bitrate_change_matters(u32::MAX, u32::MAX));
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
