use serde::{Deserialize, Serialize};
use std::collections::VecDeque;

use crate::dsp::{
    count_submovements, detect_clutch_resets, overshoot_magnitude_deg, path_efficiency, sparc,
    tracking_lag_and_gain, tremor_6_14hz_rms,
};

pub const TELEMETRY_CAPACITY: usize = 8192;
pub const KINEMATIC_SAMPLE_CAPACITY: usize = 512;

#[derive(Debug, Clone)]
struct FixedRing {
    buf: Box<[u64]>,
    head: usize,
    len: usize,
    total_count: u64,
}

impl FixedRing {
    fn new(capacity: usize) -> Self {
        Self {
            buf: vec![0_u64; capacity].into_boxed_slice(),
            head: 0,
            len: 0,
            total_count: 0,
        }
    }

    #[inline]
    fn push(&mut self, value: u64) {
        let cap = self.buf.len();
        self.buf[self.head] = value;
        self.head = (self.head + 1) % cap;
        if self.len < cap {
            self.len += 1;
        }
        self.total_count = self.total_count.saturating_add(1);
    }

    #[inline]
    fn clear(&mut self) {
        self.head = 0;
        self.len = 0;
        self.total_count = 0;
    }

    #[inline]
    fn active_slice(&self) -> &[u64] {
        &self.buf[..self.len]
    }
}

#[derive(Debug, Clone)]
pub struct TelemetryRing {
    frame_times_ns: FixedRing,
    render_submit_ns: FixedRing,
    input_proc_ns: FixedRing,
}

impl Default for TelemetryRing {
    fn default() -> Self {
        Self::new()
    }
}

impl TelemetryRing {
    pub fn new() -> Self {
        Self {
            frame_times_ns: FixedRing::new(TELEMETRY_CAPACITY),
            render_submit_ns: FixedRing::new(TELEMETRY_CAPACITY),
            input_proc_ns: FixedRing::new(TELEMETRY_CAPACITY),
        }
    }

    #[inline]
    pub fn record_frame(&mut self, frame_time_ns: u64, render_submit_ns: u64) {
        self.frame_times_ns.push(frame_time_ns);
        self.render_submit_ns.push(render_submit_ns);
    }

    #[inline]
    pub fn record_input_proc(&mut self, input_proc_ns: u64) {
        self.input_proc_ns.push(input_proc_ns);
    }

    #[inline]
    pub fn clear(&mut self) {
        self.frame_times_ns.clear();
        self.render_submit_ns.clear();
        self.input_proc_ns.clear();
    }

    pub fn frame_sample_count(&self) -> usize {
        self.frame_times_ns.len
    }

    pub fn total_frames(&self) -> u64 {
        self.frame_times_ns.total_count
    }

    pub fn summarize(&self) -> LatencySummary {
        let mut scratch = Vec::new();
        self.summarize_into(&mut scratch)
    }

    pub fn summarize_into(&self, scratch: &mut Vec<u64>) -> LatencySummary {
        let frame_slice = self.frame_times_ns.active_slice();
        let render_slice = self.render_submit_ns.active_slice();
        let input_slice = self.input_proc_ns.active_slice();

        let (fps, mean_frame_ms, p50_frame_ms, p95_frame_ms, p99_frame_ms, max_frame_ms) =
            if frame_slice.is_empty() {
                (0.0, 0.0, 0.0, 0.0, 0.0, 0.0)
            } else {
                let sum_ns: u128 = frame_slice.iter().map(|&x| x as u128).sum();
                let mean_ns = sum_ns as f64 / frame_slice.len() as f64;
                let fps = if mean_ns > 0.0 && mean_ns.is_finite() {
                    let v = 1_000_000_000.0 / mean_ns;
                    if v.is_finite() { v } else { 0.0 }
                } else {
                    0.0
                };
                scratch.clear();
                scratch.extend_from_slice(frame_slice);
                scratch.sort_unstable();
                let p50 = percentile_sorted(scratch, 50.0) as f64 / 1_000_000.0;
                let p95 = percentile_sorted(scratch, 95.0) as f64 / 1_000_000.0;
                let p99 = percentile_sorted(scratch, 99.0) as f64 / 1_000_000.0;
                let max = scratch[scratch.len() - 1] as f64 / 1_000_000.0;
                (fps, mean_ns / 1_000_000.0, p50, p95, p99, max)
            };

        let (mean_render_submit_ms, p99_render_submit_ms) = if render_slice.is_empty() {
            (0.0, 0.0)
        } else {
            let sum_ns: u128 = render_slice.iter().map(|&x| x as u128).sum();
            let mean_ms = (sum_ns as f64 / render_slice.len() as f64) / 1_000_000.0;
            scratch.clear();
            scratch.extend_from_slice(render_slice);
            scratch.sort_unstable();
            let p99_ms = percentile_sorted(scratch, 99.0) as f64 / 1_000_000.0;
            (mean_ms, p99_ms)
        };

        let (input_proc_mean_us, input_proc_p99_us, input_proc_max_us) = if input_slice.is_empty() {
            (0.0, 0.0, 0.0)
        } else {
            let sum_ns: u128 = input_slice.iter().map(|&x| x as u128).sum();
            let mean_us = (sum_ns as f64 / input_slice.len() as f64) / 1_000.0;
            scratch.clear();
            scratch.extend_from_slice(input_slice);
            scratch.sort_unstable();
            let p99_us = percentile_sorted(scratch, 99.0) as f64 / 1_000.0;
            let max_us = scratch[scratch.len() - 1] as f64 / 1_000.0;
            (mean_us, p99_us, max_us)
        };

        LatencySummary {
            sample_count: frame_slice.len(),
            total_frames: self.frame_times_ns.total_count,
            fps,
            mean_frame_ms,
            p50_frame_ms,
            p95_frame_ms,
            p99_frame_ms,
            max_frame_ms,
            mean_render_submit_ms,
            p99_render_submit_ms,
            input_proc_samples: input_slice.len(),
            input_proc_mean_us,
            input_proc_p99_us,
            input_proc_max_us,
        }
    }
}

fn percentile_sorted(sorted: &[u64], p: f64) -> u64 {
    debug_assert!(!sorted.is_empty());
    let rank = ((p / 100.0) * sorted.len() as f64).ceil() as usize;
    let idx = rank.saturating_sub(1).min(sorted.len() - 1);
    sorted[idx]
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MemoryTelemetry {
    pub gpu_vram_bytes: u64,
    pub working_set_bytes: u64,
    pub private_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct LatencySummary {
    pub sample_count: usize,
    pub total_frames: u64,
    pub fps: f64,
    pub mean_frame_ms: f64,
    pub p50_frame_ms: f64,
    pub p95_frame_ms: f64,
    pub p99_frame_ms: f64,
    pub max_frame_ms: f64,
    pub mean_render_submit_ms: f64,
    pub p99_render_submit_ms: f64,
    pub input_proc_samples: usize,
    pub input_proc_mean_us: f64,
    pub input_proc_p99_us: f64,
    pub input_proc_max_us: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct KinematicSample {
    pub delta_yaw_deg: f64,
    pub delta_pitch_deg: f64,
    pub is_hit: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct DirectionalBias {
    pub left_count: u64,
    pub right_count: u64,
    pub up_count: u64,
    pub down_count: u64,
    pub mean_yaw_deg: f64,
    pub mean_pitch_deg: f64,
    /// Normalized left/right bias in `[-1.0, +1.0]` (`-1` = all left, `+1` = all right).
    pub lr_bias: f64,
    /// Normalized up/down bias in `[-1.0, +1.0]` (`-1` = all down, `+1` = all up).
    pub ud_bias: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KinematicInsights {
    samples: VecDeque<KinematicSample>,
    pub directional_bias: DirectionalBias,
    pub overflick_count: u64,
    pub underflick_count: u64,
    /// `overflick_count / (overflick_count + underflick_count)` in `[0.0, 1.0]`.
    pub overflick_underflick_ratio: f64,
    pub trailing_count: u64,
    pub overcorrecting_count: u64,
    /// `trailing_count / (trailing_count + overcorrecting_count)` in `[0.0, 1.0]`.
    pub trailing_overcorrecting_ratio: f64,
    pub sparc: f64,
    pub path_efficiency: f64,
    pub overshoot_deg: f64,
    pub tracking_lag_ms: f64,
    pub tracking_gain: f64,
    pub tremor_rms: f64,
    pub submovements_per_flick: f64,
    pub clutch_resets: usize,
}

impl Default for KinematicInsights {
    fn default() -> Self {
        Self::new()
    }
}

impl KinematicInsights {
    pub fn new() -> Self {
        Self {
            samples: VecDeque::with_capacity(KINEMATIC_SAMPLE_CAPACITY),
            directional_bias: DirectionalBias::default(),
            overflick_count: 0,
            underflick_count: 0,
            overflick_underflick_ratio: 0.0,
            trailing_count: 0,
            overcorrecting_count: 0,
            trailing_overcorrecting_ratio: 0.0,
            sparc: 0.0,
            path_efficiency: 0.0,
            overshoot_deg: 0.0,
            tracking_lag_ms: 0.0,
            tracking_gain: 0.0,
            tremor_rms: 0.0,
            submovements_per_flick: 0.0,
            clutch_resets: 0,
        }
    }

    pub fn clear(&mut self) {
        self.samples.clear();
        self.directional_bias = DirectionalBias::default();
        self.overflick_count = 0;
        self.underflick_count = 0;
        self.overflick_underflick_ratio = 0.0;
        self.trailing_count = 0;
        self.overcorrecting_count = 0;
        self.trailing_overcorrecting_ratio = 0.0;
        self.sparc = 0.0;
        self.path_efficiency = 0.0;
        self.overshoot_deg = 0.0;
        self.tracking_lag_ms = 0.0;
        self.tracking_gain = 0.0;
        self.tremor_rms = 0.0;
        self.submovements_per_flick = 0.0;
        self.clutch_resets = 0;
    }

    pub fn sample_count(&self) -> usize {
        self.samples.len()
    }

    pub fn samples(&self) -> &VecDeque<KinematicSample> {
        &self.samples
    }

    pub fn record_sample(&mut self, delta_yaw_deg: f64, delta_pitch_deg: f64, is_hit: bool) {
        let yaw = if delta_yaw_deg.is_finite() {
            delta_yaw_deg
        } else {
            0.0
        };
        let pitch = if delta_pitch_deg.is_finite() {
            delta_pitch_deg
        } else {
            0.0
        };
        if self.samples.len() >= KINEMATIC_SAMPLE_CAPACITY {
            self.samples.pop_front();
        }
        self.samples.push_back(KinematicSample {
            delta_yaw_deg: yaw,
            delta_pitch_deg: pitch,
            is_hit,
        });
        self.recompute_directional_bias();
    }

    /// Records a flick hit/miss sample with signed radial flick error (`> 0` overflick, `< 0` underflick).
    pub fn record_flick_sample(
        &mut self,
        delta_yaw_deg: f64,
        delta_pitch_deg: f64,
        is_hit: bool,
        flick_error_deg: f64,
    ) {
        self.record_sample(delta_yaw_deg, delta_pitch_deg, is_hit);
        if flick_error_deg.is_finite() {
            if flick_error_deg > 1e-6 {
                self.overflick_count += 1;
            } else if flick_error_deg < -1e-6 {
                self.underflick_count += 1;
            }
        }
        let total = self.overflick_count + self.underflick_count;
        self.overflick_underflick_ratio = if total > 0 {
            self.overflick_count as f64 / total as f64
        } else {
            0.0
        };
    }

    /// Records a tracking sample with signed along-velocity error (`< 0` trailing, `> 0` over-correcting).
    pub fn record_tracking_sample(
        &mut self,
        delta_yaw_deg: f64,
        delta_pitch_deg: f64,
        is_hit: bool,
        along_track_error_deg: f64,
    ) {
        self.record_sample(delta_yaw_deg, delta_pitch_deg, is_hit);
        if along_track_error_deg.is_finite() {
            if along_track_error_deg < -1e-6 {
                self.trailing_count += 1;
            } else if along_track_error_deg > 1e-6 {
                self.overcorrecting_count += 1;
            }
        }
        let total = self.trailing_count + self.overcorrecting_count;
        self.trailing_overcorrecting_ratio = if total > 0 {
            self.trailing_count as f64 / total as f64
        } else {
            0.0
        };
    }

    pub fn evaluate_flick_trajectory(
        &mut self,
        path_angles_deg: &[[f64; 2]],
        speed_deg_s: &[f64],
        target_center_deg: [f64; 2],
        target_radius_deg: f64,
        sample_rate_hz: f64,
    ) {
        self.sparc = sparc(speed_deg_s, sample_rate_hz);
        self.path_efficiency = path_efficiency(path_angles_deg);
        self.overshoot_deg =
            overshoot_magnitude_deg(path_angles_deg, target_center_deg, target_radius_deg);
        self.tremor_rms = tremor_6_14hz_rms(speed_deg_s, sample_rate_hz);
        self.submovements_per_flick = count_submovements(speed_deg_s, sample_rate_hz) as f64;
    }

    pub fn evaluate_tracking_trace(
        &mut self,
        crosshair_vel: &[f64],
        target_vel: &[f64],
        speed_deg_s: &[f64],
        error_deg: &[f64],
        sample_rate_hz: f64,
    ) {
        let (lag_ms, gain) = tracking_lag_and_gain(crosshair_vel, target_vel, sample_rate_hz);
        self.tracking_lag_ms = lag_ms;
        self.tracking_gain = gain;
        self.tremor_rms = tremor_6_14hz_rms(speed_deg_s, sample_rate_hz);
        let dt_s = if sample_rate_hz.is_finite() && sample_rate_hz > 0.0 {
            1.0 / sample_rate_hz
        } else {
            0.0
        };
        self.clutch_resets = detect_clutch_resets(speed_deg_s, error_deg, dt_s);
    }

    fn recompute_directional_bias(&mut self) {
        if self.samples.is_empty() {
            self.directional_bias = DirectionalBias::default();
            return;
        }
        let mut left = 0_u64;
        let mut right = 0_u64;
        let mut up = 0_u64;
        let mut down = 0_u64;
        let mut sum_yaw = 0.0_f64;
        let mut sum_pitch = 0.0_f64;
        for s in &self.samples {
            if s.delta_yaw_deg < -1e-6 {
                left += 1;
            } else if s.delta_yaw_deg > 1e-6 {
                right += 1;
            }
            if s.delta_pitch_deg > 1e-6 {
                up += 1;
            } else if s.delta_pitch_deg < -1e-6 {
                down += 1;
            }
            sum_yaw += s.delta_yaw_deg;
            sum_pitch += s.delta_pitch_deg;
        }
        let n = self.samples.len() as f64;
        let lr_total = left + right;
        let ud_total = up + down;
        self.directional_bias = DirectionalBias {
            left_count: left,
            right_count: right,
            up_count: up,
            down_count: down,
            mean_yaw_deg: sum_yaw / n,
            mean_pitch_deg: sum_pitch / n,
            lr_bias: if lr_total > 0 {
                (right as f64 - left as f64) / lr_total as f64
            } else {
                0.0
            },
            ud_bias: if ud_total > 0 {
                (up as f64 - down as f64) / ud_total as f64
            } else {
                0.0
            },
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_and_single_and_zero_ns_edge_cases() {
        let empty = TelemetryRing::new();
        let s_empty = empty.summarize();
        assert_eq!(s_empty.sample_count, 0);
        assert_eq!(s_empty.fps, 0.0);
        assert_eq!(s_empty.mean_frame_ms, 0.0);
        assert_eq!(s_empty.input_proc_samples, 0);

        let mut single = TelemetryRing::new();
        single.record_frame(2_000_000, 400_000);
        single.record_input_proc(1_500);
        let s_single = single.summarize();
        assert_eq!(s_single.sample_count, 1);
        assert_eq!(s_single.total_frames, 1);
        assert!((s_single.fps - 500.0).abs() <= 1e-9);
        assert!((s_single.mean_frame_ms - 2.0).abs() <= 1e-9);
        assert!((s_single.p50_frame_ms - 2.0).abs() <= 1e-9);
        assert!((s_single.p95_frame_ms - 2.0).abs() <= 1e-9);
        assert!((s_single.p99_frame_ms - 2.0).abs() <= 1e-9);
        assert!((s_single.max_frame_ms - 2.0).abs() <= 1e-9);
        assert!((s_single.mean_render_submit_ms - 0.4).abs() <= 1e-9);
        assert!((s_single.p99_render_submit_ms - 0.4).abs() <= 1e-9);
        assert_eq!(s_single.input_proc_samples, 1);
        assert!((s_single.input_proc_mean_us - 1.5).abs() <= 1e-9);
        assert!((s_single.input_proc_p99_us - 1.5).abs() <= 1e-9);
        assert!((s_single.input_proc_max_us - 1.5).abs() <= 1e-9);

        let mut zero_ns = TelemetryRing::new();
        zero_ns.record_frame(0, 0);
        let s_zero = zero_ns.summarize();
        assert_eq!(s_zero.fps, 0.0);
        assert!(s_zero.fps.is_finite());
        let json = serde_json::to_string(&s_zero).unwrap();
        assert!(!json.contains("null"), "unexpected null in JSON: {json}");
    }

    #[test]
    fn percentile_math_1_to_100() {
        let mut ring = TelemetryRing::new();
        for ms in 1..=100_u64 {
            ring.record_frame(ms * 1_000_000, ms * 100_000);
        }
        let s = ring.summarize();
        assert_eq!(s.sample_count, 100);
        assert!((s.mean_frame_ms - 50.5).abs() <= 1e-9);
        assert!((s.p50_frame_ms - 50.0).abs() <= 1e-9);
        assert!((s.p95_frame_ms - 95.0).abs() <= 1e-9);
        assert!((s.p99_frame_ms - 99.0).abs() <= 1e-9);
        assert!((s.max_frame_ms - 100.0).abs() <= 1e-9);
    }

    #[test]
    fn ring_wraparound_over_8192_samples() {
        let mut ring = TelemetryRing::new();
        for _ in 0..TELEMETRY_CAPACITY {
            ring.record_frame(10_000_000, 1_000_000);
        }
        for _ in 0..TELEMETRY_CAPACITY {
            ring.record_frame(2_000_000, 200_000);
        }
        assert_eq!(ring.frame_sample_count(), TELEMETRY_CAPACITY);
        assert_eq!(ring.total_frames(), (TELEMETRY_CAPACITY * 2) as u64);

        let s = ring.summarize();
        assert_eq!(s.sample_count, TELEMETRY_CAPACITY);
        assert_eq!(s.total_frames, (TELEMETRY_CAPACITY * 2) as u64);
        assert!((s.mean_frame_ms - 2.0).abs() <= 1e-9);
        assert!((s.p50_frame_ms - 2.0).abs() <= 1e-9);
        assert!((s.p95_frame_ms - 2.0).abs() <= 1e-9);
        assert!((s.p99_frame_ms - 2.0).abs() <= 1e-9);
        assert!((s.max_frame_ms - 2.0).abs() <= 1e-9);
        assert!((s.fps - 500.0).abs() <= 1e-9);

        ring.clear();
        assert_eq!(ring.frame_sample_count(), 0);
        assert_eq!(ring.total_frames(), 0);
        assert_eq!(ring.summarize().sample_count, 0);
    }

    #[test]
    fn summarize_into_matches_summarize_and_reuses_scratch_capacity() {
        let mut ring = TelemetryRing::new();
        for i in 1..=256_u64 {
            ring.record_frame(i * 1_000_000, i * 250_000);
            ring.record_input_proc(i * 500);
        }

        let expected = ring.summarize();
        let mut scratch = Vec::new();
        let s1 = ring.summarize_into(&mut scratch);
        let cap_after_first = scratch.capacity();
        assert_eq!(s1, expected);
        assert!(cap_after_first >= 256);

        let s2 = ring.summarize_into(&mut scratch);
        assert_eq!(s2, expected);
        assert_eq!(scratch.capacity(), cap_after_first);

        let mem = MemoryTelemetry {
            gpu_vram_bytes: 1_048_576,
            working_set_bytes: 32_000_000,
            private_bytes: 24_000_000,
        };
        let json = serde_json::to_string(&mem).unwrap();
        let parsed: MemoryTelemetry = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, mem);
    }

    #[test]
    fn kinematic_insights_caps_at_512_and_computes_biases_and_metrics() {
        let mut ki = KinematicInsights::new();
        for i in 0..600 {
            let yaw = if i % 4 == 0 { -0.5 } else { 1.0 };
            let pitch = if i % 2 == 0 { 0.4 } else { -0.2 };
            let err = if i % 3 == 0 { -0.5 } else { 0.8 };
            ki.record_flick_sample(yaw, pitch, i % 2 == 0, err);
        }
        assert_eq!(ki.sample_count(), KINEMATIC_SAMPLE_CAPACITY);
        assert!(ki.directional_bias.lr_bias > 0.0);
        assert_eq!(ki.directional_bias.ud_bias, 0.0);
        assert!(ki.directional_bias.mean_pitch_deg > 0.0);
        assert!((ki.overflick_underflick_ratio - (400.0 / 600.0)).abs() < 1e-9);

        ki.record_tracking_sample(0.2, 0.0, false, -1.0);
        ki.record_tracking_sample(0.2, 0.0, false, -1.0);
        ki.record_tracking_sample(-0.1, 0.0, false, 0.5);
        assert!((ki.trailing_overcorrecting_ratio - (2.0 / 3.0)).abs() < 1e-9);

        let path = [[0.0, 0.0], [5.0, 0.0], [10.0, 0.0]];
        let speed: Vec<f64> = (0..200)
            .map(|i| 60.0 * (std::f64::consts::PI * (i as f64) / 199.0).sin())
            .collect();
        ki.evaluate_flick_trajectory(&path, &speed, [10.0, 0.0], 1.0, 1000.0);
        assert!(ki.sparc < -1.0);
        assert!((ki.path_efficiency - 1.0).abs() < 1e-12);
        assert_eq!(ki.overshoot_deg, 0.0);
        assert!(ki.submovements_per_flick >= 1.0);
    }
}
