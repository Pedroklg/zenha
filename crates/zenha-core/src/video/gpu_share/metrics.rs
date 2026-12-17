//! Frame timing and metrics for the GPU share pipeline.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

const LATENCY_CAPACITY: usize = 320;
const MAX_IN_FLIGHT_TIMESTAMPS: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct LatencyPercentiles {
    p50_ms: f64,
    pub(super) p95_ms: f64,
    p99_ms: f64,
}

/// Reusable sample buffer for nearest-rank latency percentiles across a stats window.
pub(super) struct LatencyRecorder {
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
    pub(super) fn len(&self) -> usize {
        self.samples_us.len()
    }

    pub(super) fn record(&mut self, duration: Duration) {
        self.samples_us
            .push(u64::try_from(duration.as_micros()).unwrap_or(u64::MAX));
    }

    pub(super) fn record_ms(&mut self, ms: f64) {
        let us = (ms.max(0.0) * 1000.0).round() as u64;
        self.samples_us.push(us);
    }

    pub(super) fn percentiles(&mut self) -> LatencyPercentiles {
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

    pub(super) fn clear(&mut self) {
        self.samples_us.clear();
    }
}

/// Correlates submitted frame timestamps with completed encoded outputs to measure real encode time.
#[derive(Default)]
pub(super) struct InFlightTimestamps {
    entries: VecDeque<(i64, Instant)>,
}

impl InFlightTimestamps {
    pub(super) fn push(&mut self, time_us: i64, submitted_at: Instant) {
        if self.entries.len() >= MAX_IN_FLIGHT_TIMESTAMPS {
            self.entries.pop_front();
        }
        self.entries.push_back((time_us, submitted_at));
    }

    pub(super) fn take(&mut self, output_time_us: i64) -> Option<Instant> {
        if let Some(pos) = self.entries.iter().position(|&(t, _)| t == output_time_us) {
            for _ in 0..pos {
                self.entries.pop_front();
            }
            return self.entries.pop_front().map(|(_, at)| at);
        }
        self.entries.pop_front().map(|(_, at)| at)
    }

    pub(super) fn clear(&mut self) {
        self.entries.clear();
    }
}

#[derive(Default)]
pub(super) struct Stats {
    pub(super) captured: u64,
    pub(super) submitted: u64,
    pub(super) skipped: u64,
    pub(super) rate_skipped: u64,
    pub(super) encoded: u64,
    pub(super) keyframes: u64,
    pub(super) bytes: u64,
    pub(super) target_bitrate_bps: u64,
    pub(super) active_sinks: usize,
    pub(super) busy: Duration,
    pub(super) last_output: Option<Instant>,
    pub(super) max_gap: Duration,
    pub(super) encode_latency: LatencyRecorder,
}

impl Stats {
    pub(super) fn log(&mut self, window: Duration, encoder: &str, codec: &str, target_fps: u32) {
        let secs = window.as_secs_f64().max(0.001);
        let busy_ms = self.busy.as_secs_f64() * 1000.0 / self.submitted.max(1) as f64;
        let pct = self.encode_latency.percentiles();
        tracing::info!(
            target: super::LOG_TARGET,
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
