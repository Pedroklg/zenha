//! Generation of the short confirmation sounds (mute, deafen, room, share, chat and connection).

use std::f64::consts::TAU;

const ATTACK_SECONDS: f64 = 0.005;
const NOTE_RELEASE_SECONDS: f64 = 0.010;
const TAIL_SECONDS: f64 = 0.030;
const END_FADE_SECONDS: f64 = 0.010;
const FIXED_LOWPASS_HZ: f64 = 3200.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cue {
    Muted,
    Unmuted,
    Deafened,
    Undeafened,
    SelfJoined,
    SelfLeft,
    PeerJoined,
    PeerLeft,
    IntegrationPost,
    ShareStarted,
    ShareStopped,
    ChatMessage,
    ConnectionLost,
    ConnectionRestored,
}

impl Cue {
    pub const ALL: [Self; 14] = [
        Self::Muted,
        Self::Unmuted,
        Self::Deafened,
        Self::Undeafened,
        Self::SelfJoined,
        Self::SelfLeft,
        Self::PeerJoined,
        Self::PeerLeft,
        Self::IntegrationPost,
        Self::ShareStarted,
        Self::ShareStopped,
        Self::ChatMessage,
        Self::ConnectionLost,
        Self::ConnectionRestored,
    ];

    fn spec(self) -> CueSpec {
        match self {
            Self::Muted => CueSpec {
                timbre: Timbre::Felt,
                notes: const {
                    &[
                        note(0.0, 392.0, 0.09, 1.0),
                        note(0.09, 293.66, 0.09, 1.0),
                        note(0.18, 196.0, 0.2, 1.0),
                    ]
                },
                sweep: Some((5000.0, 800.0)),
                peak: 0.22,
            },
            Self::Unmuted => CueSpec {
                timbre: Timbre::Felt,
                notes: const {
                    &[
                        note(0.0, 196.0, 0.09, 0.8),
                        note(0.09, 293.66, 0.09, 0.9),
                        note(0.18, 392.0, 0.2, 1.0),
                    ]
                },
                sweep: None,
                peak: 0.22,
            },
            Self::Deafened => CueSpec {
                timbre: Timbre::Felt,
                notes: const { &[note(0.0, 196.0, 0.35, 1.0), note(0.0, 98.0, 0.3, 0.6)] },
                sweep: Some((2400.0, 220.0)),
                peak: 0.24,
            },
            Self::Undeafened => CueSpec {
                timbre: Timbre::Felt,
                notes: const {
                    &[
                        note(0.0, 196.0, 0.3, 0.7),
                        note(0.02, 293.66, 0.3, 0.7),
                        note(0.04, 392.0, 0.35, 0.8),
                    ]
                },
                sweep: Some((250.0, 5000.0)),
                peak: 0.22,
            },
            Self::SelfJoined => CueSpec {
                timbre: Timbre::Felt,
                notes: const {
                    &[
                        note(0.0, 523.25, 0.1, 0.8),
                        note(0.06, 659.25, 0.1, 0.85),
                        note(0.12, 783.99, 0.1, 0.9),
                        note(0.18, 1046.5, 0.22, 1.0),
                    ]
                },
                sweep: None,
                peak: 0.22,
            },
            Self::SelfLeft => CueSpec {
                timbre: Timbre::Felt,
                notes: const {
                    &[
                        note(0.0, 1046.5, 0.1, 1.0),
                        note(0.07, 783.99, 0.1, 0.9),
                        note(0.14, 659.25, 0.1, 0.85),
                        note(0.21, 523.25, 0.2, 0.8),
                    ]
                },
                sweep: None,
                peak: 0.22,
            },
            Self::PeerJoined => CueSpec {
                timbre: Timbre::Light,
                notes: const { &[note(0.0, 659.25, 0.08, 0.8), note(0.08, 880.0, 0.14, 1.0)] },
                sweep: None,
                peak: 0.13,
            },
            Self::PeerLeft => CueSpec {
                timbre: Timbre::Light,
                notes: const { &[note(0.0, 880.0, 0.08, 1.0), note(0.08, 659.25, 0.14, 0.8)] },
                sweep: None,
                peak: 0.13,
            },
            Self::IntegrationPost => CueSpec {
                timbre: Timbre::Light,
                notes: const { &[note(0.0, 987.77, 0.08, 0.8), note(0.08, 1318.51, 0.14, 1.0)] },
                sweep: None,
                peak: 0.13,
            },
            Self::ShareStarted => CueSpec {
                timbre: Timbre::Light,
                notes: const { &[note(0.0, 783.99, 0.1, 0.7), note(0.07, 1174.66, 0.18, 1.0)] },
                sweep: None,
                peak: 0.11,
            },
            Self::ShareStopped => CueSpec {
                timbre: Timbre::Light,
                notes: const { &[note(0.0, 1174.66, 0.08, 1.0), note(0.08, 783.99, 0.16, 0.8)] },
                sweep: None,
                peak: 0.09,
            },
            Self::ChatMessage => CueSpec {
                timbre: Timbre::Light,
                notes: const {
                    &[
                        note(0.0, 1318.51, 0.05, 0.5),
                        note(0.05, 1975.53, 0.09, 1.0),
                    ]
                },
                sweep: None,
                peak: 0.11,
            },
            Self::ConnectionLost => CueSpec {
                timbre: Timbre::Felt,
                notes: const {
                    &[
                        note(0.0, 329.63, 0.06, 1.0),
                        note(0.06, 311.13, 0.06, 1.0),
                        note(0.12, 329.63, 0.06, 1.0),
                        note(0.18, 311.13, 0.06, 1.0),
                        note(0.24, 329.63, 0.06, 1.0),
                        note(0.30, 311.13, 0.06, 1.0),
                    ]
                },
                sweep: None,
                peak: 0.18,
            },
            Self::ConnectionRestored => CueSpec {
                timbre: Timbre::Felt,
                notes: const { &[note(0.0, 392.0, 0.08, 0.8), note(0.08, 783.99, 0.18, 1.0)] },
                sweep: None,
                peak: 0.18,
            },
        }
    }
}

#[derive(Clone, Copy)]
enum Timbre {
    Felt,
    Light,
}

#[derive(Clone, Copy)]
struct Note {
    start_s: f64,
    hz: f64,
    tau_s: f64,
    gain: f64,
}

const fn note(start_s: f64, hz: f64, tau_s: f64, gain: f64) -> Note {
    Note {
        start_s,
        hz,
        tau_s,
        gain,
    }
}

struct CueSpec {
    timbre: Timbre,
    notes: &'static [Note],
    sweep: Option<(f64, f64)>,
    peak: f64,
}

/// Mono samples in -1..1 at the requested rate.
pub fn cue_samples(cue: Cue, sample_rate: u32) -> Vec<f32> {
    if sample_rate == 0 {
        return Vec::new();
    }
    let spec = cue.spec();
    let rate = f64::from(sample_rate);
    let max_end = spec
        .notes
        .iter()
        .map(|n| (n.start_s * rate).round() as usize + (6.0 * n.tau_s * rate).round() as usize)
        .max()
        .unwrap_or(0);
    let tail_len = (TAIL_SECONDS * rate).round() as usize;
    let total_len = max_end + tail_len;
    if total_len == 0 {
        return Vec::new();
    }

    let mut buf = vec![0.0f64; total_len];
    for &n in spec.notes {
        add_note(&mut buf, n, spec.timbre, rate);
    }

    if let Some((from_hz, to_hz)) = spec.sweep {
        apply_sweep_lowpass(&mut buf, from_hz, to_hz, rate);
    }
    apply_two_pole_lowpass(&mut buf, FIXED_LOWPASS_HZ, rate);
    normalize_and_fade_end(&mut buf, spec.peak, rate);

    buf.into_iter().map(|s| s as f32).collect()
}

fn add_note(buf: &mut [f64], n: Note, timbre: Timbre, rate: f64) {
    let start = (n.start_s * rate).round() as usize;
    let len = (6.0 * n.tau_s * rate).round() as usize;
    if len == 0 || start >= buf.len() {
        return;
    }
    let release_len = ((NOTE_RELEASE_SECONDS * rate).round() as usize).min(len);
    for j in 0..len {
        let t = j as f64 / rate;
        let attack = 1.0 - (-t / ATTACK_SECONDS).exp();
        let remaining = len - 1 - j;
        let release = if release_len > 0 && remaining < release_len {
            remaining as f64 / release_len as f64
        } else {
            1.0
        };
        let v = match timbre {
            Timbre::Felt => {
                (TAU * n.hz * t).sin() * (-t / n.tau_s).exp()
                    + 0.08 * (TAU * 3.99 * n.hz * t).sin() * (-t / 0.03).exp()
                    + 0.25 * (TAU * 130.0 * t).sin() * (-65.0 * t).exp()
            }
            Timbre::Light => {
                (TAU * n.hz * t).sin() * (-t / n.tau_s).exp()
                    + 0.12 * (TAU * 3.99 * n.hz * t).sin() * (-t / (0.3 * n.tau_s)).exp()
            }
        };
        buf[start + j] += v * attack * release * n.gain;
    }
}

fn apply_sweep_lowpass(buf: &mut [f64], from_hz: f64, to_hz: f64, rate: f64) {
    let len_f = buf.len() as f64;
    let ratio = to_hz / from_hz;
    let mut y = 0.0f64;
    for (i, sample) in buf.iter_mut().enumerate() {
        let fc = from_hz * ratio.powf(i as f64 / len_f);
        let k = 1.0 - (-TAU * fc / rate).exp();
        y += k * (*sample - y);
        *sample = y;
    }
}

fn apply_two_pole_lowpass(buf: &mut [f64], cutoff_hz: f64, rate: f64) {
    let k = 1.0 - (-TAU * cutoff_hz / rate).exp();
    let mut y1 = 0.0f64;
    let mut y2 = 0.0f64;
    for sample in buf {
        y1 += k * (*sample - y1);
        y2 += k * (y1 - y2);
        *sample = y2;
    }
}

fn normalize_and_fade_end(buf: &mut [f64], target_peak: f64, rate: f64) {
    let max_abs = buf.iter().fold(0.0f64, |m, &s| m.max(s.abs()));
    if max_abs > 0.0 {
        let scale = target_peak / max_abs;
        for sample in buf.iter_mut() {
            *sample *= scale;
        }
    }
    let end_fade = ((END_FADE_SECONDS * rate).round() as usize).min(buf.len());
    if end_fade > 0 {
        let fade_start = buf.len() - end_fade;
        for (offset, sample) in buf[fade_start..].iter_mut().enumerate() {
            let remaining = end_fade - 1 - offset;
            *sample *= remaining as f64 / end_fade as f64;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_RATE: u32 = 48_000;

    fn peak(samples: &[f32]) -> f32 {
        samples.iter().map(|s| s.abs()).fold(0.0f32, f32::max)
    }

    fn goertzel_power(samples: &[f32], stride: usize, hz: f64, sample_rate: u32) -> f64 {
        let eff_rate = f64::from(sample_rate) / stride as f64;
        let omega = TAU * hz / eff_rate;
        let coeff = 2.0 * omega.cos();
        let count = samples.len().div_ceil(stride);
        let denom = (count.saturating_sub(1)).max(1) as f64;
        let mut s1 = 0.0f64;
        let mut s2 = 0.0f64;
        for (idx, &sample) in samples.iter().step_by(stride).enumerate() {
            let hann = 0.5 * (1.0 - (TAU * idx as f64 / denom).cos());
            let x = f64::from(sample) * hann;
            let s0 = x + coeff * s1 - s2;
            s2 = s1;
            s1 = s0;
        }
        s1 * s1 + s2 * s2 - coeff * s1 * s2
    }

    fn dominant_hz(samples: &[f32], sample_rate: u32) -> f64 {
        const STRIDE: usize = 4;
        let mut best_hz = 50.0;
        let mut best_power = -1.0f64;
        let mut f = 50.0;
        while f <= 2500.0 {
            let p = goertzel_power(samples, STRIDE, f, sample_rate);
            if p > best_power {
                best_power = p;
                best_hz = f;
            }
            f += 2.0;
        }
        let mut refined_hz = best_hz;
        let mut refined_power = best_power;
        let low = (best_hz - 4.0).max(20.0);
        let high = best_hz + 4.0;
        let mut f = low;
        while f <= high {
            let p = goertzel_power(samples, STRIDE, f, sample_rate);
            if p > refined_power {
                refined_power = p;
                refined_hz = f;
            }
            f += 0.2;
        }
        refined_hz
    }

    #[test]
    fn edges_are_click_free_for_all_cues() {
        for cue in Cue::ALL {
            let samples = cue_samples(cue, SAMPLE_RATE);
            assert!(!samples.is_empty(), "{cue:?}");
            assert!(samples.iter().all(|s| s.is_finite()), "{cue:?}");
            assert!(samples[0].abs() < 0.001, "{cue:?} first {}", samples[0]);
            assert!(
                samples[samples.len() - 1].abs() < 0.001,
                "{cue:?} last {}",
                samples[samples.len() - 1]
            );
        }
    }

    #[test]
    fn peak_matches_table_and_other_cues_are_quieter_than_self() {
        let mut self_min = f32::MAX;
        let mut other_max = 0.0f32;
        for cue in Cue::ALL {
            let samples = cue_samples(cue, SAMPLE_RATE);
            let p = peak(&samples);
            let target = cue.spec().peak as f32;
            assert!(
                (p - target).abs() <= 0.005,
                "{cue:?} peak {p} vs target {target}"
            );
            match cue {
                Cue::PeerJoined
                | Cue::PeerLeft
                | Cue::IntegrationPost
                | Cue::ShareStarted
                | Cue::ShareStopped
                | Cue::ChatMessage => {
                    assert!(p <= 0.135, "{cue:?} peak {p}");
                    other_max = other_max.max(p);
                }
                Cue::Muted
                | Cue::Unmuted
                | Cue::Deafened
                | Cue::Undeafened
                | Cue::SelfJoined
                | Cue::SelfLeft
                | Cue::ConnectionLost
                | Cue::ConnectionRestored => {
                    assert!(p >= 0.175, "{cue:?} peak {p}");
                    self_min = self_min.min(p);
                }
            }
        }
        assert!(
            other_max < self_min,
            "other_max {other_max} vs self_min {self_min}"
        );
    }

    #[test]
    fn longest_note_frequency_matches_table_within_three_percent() {
        for cue in Cue::ALL {
            let spec = cue.spec();
            let longest = spec
                .notes
                .iter()
                .copied()
                .max_by(|a, b| a.tau_s.total_cmp(&b.tau_s))
                .expect("every cue has at least one note");
            let samples = cue_samples(cue, SAMPLE_RATE);
            let rate = f64::from(SAMPLE_RATE);
            let start = ((longest.start_s + 3.0 * longest.tau_s) * rate).round() as usize;
            let end = ((longest.start_s + 5.5 * longest.tau_s) * rate).round() as usize;
            let measured = dominant_hz(&samples[start..end], SAMPLE_RATE);
            assert!(
                (measured - longest.hz).abs() / longest.hz <= 0.03,
                "{cue:?}: measured {measured} Hz vs expected {} Hz",
                longest.hz
            );
        }
    }

    #[test]
    fn all_cues_produce_distinct_waveforms() {
        let rendered: Vec<(Cue, Vec<f32>)> = Cue::ALL
            .iter()
            .map(|&cue| (cue, cue_samples(cue, SAMPLE_RATE)))
            .collect();
        for (i, (cue_a, a)) in rendered.iter().enumerate() {
            for (cue_b, b) in &rendered[i + 1..] {
                assert_ne!(a, b, "{cue_a:?} and {cue_b:?} produced identical samples");
            }
        }
    }

    #[test]
    fn zero_sample_rate_returns_empty() {
        for cue in Cue::ALL {
            assert!(cue_samples(cue, 0).is_empty());
        }
    }
}
