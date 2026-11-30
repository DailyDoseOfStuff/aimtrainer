use serde::{Deserialize, Serialize};

pub const TELEMETRY_CAPACITY: usize = 8192;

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
}
