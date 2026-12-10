//! Clean-room DSP primitives and kinematic trajectory metrics.

use std::f64::consts::{PI, TAU};

pub const BUTTERWORTH_4_Q1: f64 = 0.5411961;
pub const BUTTERWORTH_4_Q2: f64 = 1.3065630;
pub const SPARC_AMP_THRESHOLD: f64 = 0.05;
pub const SPARC_MAX_FREQ_HZ: f64 = 20.0;
pub const SUBMOVEMENT_CUTOFF_HZ: f64 = 7.0;
pub const SUBMOVEMENT_V_START_DEG_S: f64 = 8.0;
pub const SUBMOVEMENT_V_END_DEG_S: f64 = 4.0;
pub const SUBMOVEMENT_MIN_DURATION_S: f64 = 0.080;
pub const TREMOR_LOW_HZ: f64 = 6.0;
pub const TREMOR_HIGH_HZ: f64 = 14.0;
pub const TRACKING_MAX_LAG_S: f64 = 0.400;
pub const CLUTCH_SPEED_THRESHOLD_DEG_S: f64 = 4.0;
pub const CLUTCH_ERROR_THRESHOLD_DEG: f64 = 15.0;
pub const CLUTCH_MIN_DURATION_S: f64 = 0.120;
pub const CLUTCH_MAX_DURATION_S: f64 = 0.350;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Complex {
    pub re: f64,
    pub im: f64,
}

impl Complex {
    #[inline]
    pub const fn new(re: f64, im: f64) -> Self {
        Self { re, im }
    }

    #[inline]
    pub fn norm_sq(self) -> f64 {
        self.re * self.re + self.im * self.im
    }

    #[inline]
    pub fn norm(self) -> f64 {
        self.re.hypot(self.im)
    }
}

/// In-place iterative radix-2 Cooley-Tukey FFT.
///
/// No-op if `buf.len() <= 1` or `!buf.len().is_power_of_two()`.
pub fn fft_radix2_inplace(buf: &mut [Complex]) {
    let n = buf.len();
    if n <= 1 || !n.is_power_of_two() {
        return;
    }

    let mut j = 0_usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while (j & bit) != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            buf.swap(i, j);
        }
    }

    let mut len = 2_usize;
    while len <= n {
        let half = len >> 1;
        let angle_step = -TAU / (len as f64);
        let (w_sin, w_cos) = angle_step.sin_cos();

        for start in (0..n).step_by(len) {
            let mut wr = 1.0_f64;
            let mut wi = 0.0_f64;
            for k in 0..half {
                let even = buf[start + k];
                let odd = buf[start + k + half];
                let tr = wr * odd.re - wi * odd.im;
                let ti = wr * odd.im + wi * odd.re;
                buf[start + k] = Complex::new(even.re + tr, even.im + ti);
                buf[start + k + half] = Complex::new(even.re - tr, even.im - ti);

                let next_wr = wr * w_cos - wi * w_sin;
                wi = wr * w_sin + wi * w_cos;
                wr = next_wr;
            }
        }
        len <<= 1;
    }
}

/// Zero-pads real samples to the next power of two (optionally applying a Hann window)
/// and runs an in-place FFT into `scratch`, returning `n_fft`.
pub fn fft_real_into(
    samples: &[f64],
    apply_hann: bool,
    min_fft_len: usize,
    scratch: &mut Vec<Complex>,
) -> usize {
    if samples.is_empty() {
        scratch.clear();
        return 0;
    }
    let n = samples.len();
    let n_fft = n.max(min_fft_len.max(2)).next_power_of_two();
    scratch.clear();
    scratch.resize(n_fft, Complex::default());

    for (i, &s) in samples.iter().enumerate() {
        let v = if s.is_finite() { s } else { 0.0 };
        let w = if apply_hann && n > 1 {
            0.5 * (1.0 - (TAU * (i as f64) / ((n - 1) as f64)).cos())
        } else {
            1.0
        };
        scratch[i] = Complex::new(v * w, 0.0);
    }

    fft_radix2_inplace(scratch);
    n_fft
}

/// Computes Spectral Arc Length (SPARC) of a velocity/speed profile.
pub fn sparc(vel_deg_per_sec: &[f64], sample_rate_hz: f64) -> f64 {
    let mut scratch = Vec::new();
    sparc_with_scratch(vel_deg_per_sec, sample_rate_hz, &mut scratch)
}

/// Computes SPARC using caller-supplied `scratch` to avoid hot-path allocations.
pub fn sparc_with_scratch(
    vel_deg_per_sec: &[f64],
    sample_rate_hz: f64,
    scratch: &mut Vec<Complex>,
) -> f64 {
    if vel_deg_per_sec.len() < 2 || !sample_rate_hz.is_finite() || sample_rate_hz <= 0.0 {
        return 0.0;
    }

    let mut min_v = f64::INFINITY;
    let mut max_v = 0.0_f64;
    let mut sum_abs = 0.0_f64;
    for &v in vel_deg_per_sec {
        let a = if v.is_finite() { v.abs() } else { 0.0 };
        min_v = min_v.min(a);
        max_v = max_v.max(a);
        sum_abs += a;
    }
    if sum_abs <= 1e-12 || (max_v - min_v) <= 1e-12 {
        return 0.0;
    }

    let n = vel_deg_per_sec.len();
    let n_fft = (n.next_power_of_two() * 4).max(256);
    scratch.clear();
    scratch.resize(n_fft, Complex::default());
    for (i, &v) in vel_deg_per_sec.iter().enumerate() {
        scratch[i] = Complex::new(if v.is_finite() { v.abs() } else { 0.0 }, 0.0);
    }
    fft_radix2_inplace(scratch);

    let v0 = scratch[0].norm();
    if !v0.is_finite() || v0 <= 1e-12 {
        return 0.0;
    }

    let df = sample_rate_hz / (n_fft as f64);
    let f_max = SPARC_MAX_FREQ_HZ.min(sample_rate_hz * 0.5);
    let k_max = ((f_max / df).floor() as usize).min(n_fft / 2);
    if k_max == 0 {
        return 0.0;
    }

    let mut k_c = 0_usize;
    for (k, bin) in scratch.iter().enumerate().take(k_max + 1) {
        if (bin.norm() / v0) >= SPARC_AMP_THRESHOLD {
            k_c = k;
        }
    }
    if k_c == 0 {
        return 0.0;
    }

    let dw = 1.0 / (k_c as f64);
    let mut arc = 0.0_f64;
    let mut prev_norm = 1.0_f64;
    for bin in scratch.iter().take(k_c + 1).skip(1) {
        let cur_norm = bin.norm() / v0;
        let dv = cur_norm - prev_norm;
        arc += (dw * dw + dv * dv).sqrt();
        prev_norm = cur_norm;
    }
    -arc
}

/// Normalized biquad section (`a0 = 1.0`) in Direct Form II Transposed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BiquadSos {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z1: f64,
    z2: f64,
}

impl BiquadSos {
    pub fn identity() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    pub fn lowpass(fc_hz: f64, fs_hz: f64, q: f64) -> Self {
        if !fc_hz.is_finite()
            || !fs_hz.is_finite()
            || !q.is_finite()
            || fc_hz <= 0.0
            || fs_hz <= 0.0
            || q <= 0.0
            || fc_hz >= 0.495 * fs_hz
        {
            return Self::identity();
        }
        let k = (PI * fc_hz / fs_hz).tan();
        let k2 = k * k;
        let norm = 1.0 / (1.0 + k / q + k2);
        let b0 = k2 * norm;
        Self {
            b0,
            b1: 2.0 * b0,
            b2: b0,
            a1: 2.0 * (k2 - 1.0) * norm,
            a2: (1.0 - k / q + k2) * norm,
            z1: 0.0,
            z2: 0.0,
        }
    }

    pub fn first_order_lowpass(fc_hz: f64, fs_hz: f64) -> Self {
        if !fc_hz.is_finite()
            || !fs_hz.is_finite()
            || fc_hz <= 0.0
            || fs_hz <= 0.0
            || fc_hz >= 0.495 * fs_hz
        {
            return Self::identity();
        }
        let k = (PI * fc_hz / fs_hz).tan();
        let b0 = k / (1.0 + k);
        Self {
            b0,
            b1: b0,
            b2: 0.0,
            a1: (k - 1.0) / (1.0 + k),
            a2: 0.0,
            z1: 0.0,
            z2: 0.0,
        }
    }

    #[inline]
    pub fn reset(&mut self) {
        self.z1 = 0.0;
        self.z2 = 0.0;
    }

    /// Initializes delay state for steady-state DC input `x0` to avoid startup step transients.
    #[inline]
    pub fn reset_steady_state(&mut self, x0: f64) {
        let x = if x0.is_finite() { x0 } else { 0.0 };
        self.z2 = (self.b2 - self.a2) * x;
        self.z1 = (self.b1 - self.a1) * x + self.z2;
    }

    #[inline]
    pub fn process_sample(&mut self, x: f64) -> f64 {
        let xn = if x.is_finite() { x } else { 0.0 };
        let y = self.b0 * xn + self.z1;
        self.z1 = self.b1 * xn - self.a1 * y + self.z2;
        self.z2 = self.b2 * xn - self.a2 * y;
        y
    }
}

/// 4th-order Butterworth low-pass SOS cascade (`Q1 = 0.5411961`, `Q2 = 1.3065630`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Butterworth4LowPass {
    stages: [BiquadSos; 2],
}

impl Butterworth4LowPass {
    pub fn new(fc_hz: f64, fs_hz: f64) -> Self {
        Self {
            stages: [
                BiquadSos::lowpass(fc_hz, fs_hz, BUTTERWORTH_4_Q1),
                BiquadSos::lowpass(fc_hz, fs_hz, BUTTERWORTH_4_Q2),
            ],
        }
    }

    pub fn reset(&mut self) {
        for s in &mut self.stages {
            s.reset();
        }
    }

    #[inline]
    pub fn process_sample(&mut self, x: f64) -> f64 {
        let y1 = self.stages[0].process_sample(x);
        self.stages[1].process_sample(y1)
    }

    pub fn filter_into(&mut self, input: &[f64], output: &mut Vec<f64>) {
        output.clear();
        if input.is_empty() {
            return;
        }
        output.reserve(input.len());
        let x0 = if input[0].is_finite() { input[0] } else { 0.0 };
        for s in &mut self.stages {
            s.reset_steady_state(x0);
        }
        for &x in input {
            output.push(self.process_sample(x));
        }
    }
}

/// 5th-order Butterworth low-pass SOS cascade (1st-order + 2 complex-conjugate biquads).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Butterworth5LowPass {
    stages: [BiquadSos; 3],
}

impl Butterworth5LowPass {
    pub fn new(fc_hz: f64, fs_hz: f64) -> Self {
        let q1 = 1.0 / (2.0 * (PI / 5.0).cos());
        let q2 = 1.0 / (2.0 * (2.0 * PI / 5.0).cos());
        Self {
            stages: [
                BiquadSos::first_order_lowpass(fc_hz, fs_hz),
                BiquadSos::lowpass(fc_hz, fs_hz, q1),
                BiquadSos::lowpass(fc_hz, fs_hz, q2),
            ],
        }
    }

    pub fn filter_into(&mut self, input: &[f64], output: &mut Vec<f64>) {
        output.clear();
        if input.is_empty() {
            return;
        }
        output.reserve(input.len());
        let x0 = if input[0].is_finite() { input[0] } else { 0.0 };
        for s in &mut self.stages {
            s.reset_steady_state(x0);
        }
        for &x in input {
            let mut y = x;
            for s in &mut self.stages {
                y = s.process_sample(y);
            }
            output.push(y);
        }
    }
}

/// Counts discrete submovements via 5th-order 7 Hz Butterworth low-pass + hysteresis
/// (`V_start = 8 deg/s`, `V_end = 4 deg/s`, `T_min = 80 ms`).
pub fn count_submovements(vel_deg_per_sec: &[f64], sample_rate_hz: f64) -> usize {
    let mut scratch = Vec::new();
    count_submovements_with_scratch(vel_deg_per_sec, sample_rate_hz, &mut scratch)
}

pub fn count_submovements_with_scratch(
    vel_deg_per_sec: &[f64],
    sample_rate_hz: f64,
    scratch: &mut Vec<f64>,
) -> usize {
    if vel_deg_per_sec.len() < 2 || !sample_rate_hz.is_finite() || sample_rate_hz <= 0.0 {
        return 0;
    }
    let mut lp = Butterworth5LowPass::new(SUBMOVEMENT_CUTOFF_HZ, sample_rate_hz);
    lp.filter_into(vel_deg_per_sec, scratch);

    let mut count = 0_usize;
    let mut active = false;
    let mut start_idx = 0_usize;
    let dt = 1.0 / sample_rate_hz;

    for (i, &v) in scratch.iter().enumerate() {
        let speed = v.abs();
        if !active {
            if speed >= SUBMOVEMENT_V_START_DEG_S {
                active = true;
                start_idx = i;
            }
        } else if speed < SUBMOVEMENT_V_END_DEG_S {
            if ((i - start_idx) as f64) * dt + 1e-9 >= SUBMOVEMENT_MIN_DURATION_S {
                count += 1;
            }
            active = false;
        }
    }
    if active && ((scratch.len() - start_idx) as f64) * dt + 1e-9 >= SUBMOVEMENT_MIN_DURATION_S {
        count += 1;
    }
    count
}

/// 6-14 Hz bandpass tremor RMS velocity (`deg/s`) via Parseval FFT energy integration.
pub fn tremor_6_14hz_rms(vel_deg_per_sec: &[f64], sample_rate_hz: f64) -> f64 {
    let mut scratch = Vec::new();
    tremor_6_14hz_rms_with_scratch(vel_deg_per_sec, sample_rate_hz, &mut scratch)
}

pub fn tremor_6_14hz_rms_with_scratch(
    vel_deg_per_sec: &[f64],
    sample_rate_hz: f64,
    scratch: &mut Vec<Complex>,
) -> f64 {
    let n = vel_deg_per_sec.len();
    if n < 2 || !sample_rate_hz.is_finite() || sample_rate_hz <= TREMOR_LOW_HZ * 2.0 {
        return 0.0;
    }

    let mean = vel_deg_per_sec
        .iter()
        .map(|&v| if v.is_finite() { v } else { 0.0 })
        .sum::<f64>()
        / (n as f64);

    let n_fft = n.next_power_of_two();
    scratch.clear();
    scratch.resize(n_fft, Complex::default());
    for (i, &v) in vel_deg_per_sec.iter().enumerate() {
        let x = if v.is_finite() { v - mean } else { 0.0 };
        scratch[i] = Complex::new(x, 0.0);
    }
    fft_radix2_inplace(scratch);

    let df = sample_rate_hz / (n_fft as f64);
    let nyq_bin = n_fft / 2;
    let mut band_power_sum = 0.0_f64;
    for (k, bin) in scratch.iter().enumerate().take(nyq_bin + 1).skip(1) {
        let f = (k as f64) * df;
        if (TREMOR_LOW_HZ..=TREMOR_HIGH_HZ).contains(&f) {
            let weight = if k == nyq_bin { 1.0 } else { 2.0 };
            band_power_sum += weight * bin.norm_sq();
        }
    }

    let mean_sq = band_power_sum / ((n_fft as f64) * (n as f64));
    if mean_sq > 0.0 && mean_sq.is_finite() {
        mean_sq.sqrt()
    } else {
        0.0
    }
}

/// Path efficiency `||theta_N - theta_0|| / sum(||theta_i - theta_{i-1}||)` clamped to `[0.0, 1.0]`.
pub fn path_efficiency(path_angles_deg: &[[f64; 2]]) -> f64 {
    if path_angles_deg.len() < 2 {
        return 0.0;
    }
    let first = path_angles_deg[0];
    let last = path_angles_deg[path_angles_deg.len() - 1];
    if !first[0].is_finite()
        || !first[1].is_finite()
        || !last[0].is_finite()
        || !last[1].is_finite()
    {
        return 0.0;
    }
    let direct = (last[0] - first[0]).hypot(last[1] - first[1]);
    let mut total = 0.0_f64;
    for w in path_angles_deg.windows(2) {
        let dx = w[1][0] - w[0][0];
        let dy = w[1][1] - w[0][1];
        if !dx.is_finite() || !dy.is_finite() {
            return 0.0;
        }
        total += dx.hypot(dy);
    }
    if !total.is_finite() || total <= 1e-12 {
        return 0.0;
    }
    (direct / total).clamp(0.0, 1.0)
}

/// Overshoot past `D + target_radius_deg` along the start-to-target axis.
pub fn overshoot_magnitude_deg(
    path_angles_deg: &[[f64; 2]],
    target_center_deg: [f64; 2],
    target_radius_deg: f64,
) -> f64 {
    if path_angles_deg.is_empty()
        || !target_center_deg[0].is_finite()
        || !target_center_deg[1].is_finite()
    {
        return 0.0;
    }
    let theta0 = path_angles_deg[0];
    if !theta0[0].is_finite() || !theta0[1].is_finite() {
        return 0.0;
    }
    let dx = target_center_deg[0] - theta0[0];
    let dy = target_center_deg[1] - theta0[1];
    let dist = dx.hypot(dy);
    if !dist.is_finite() || dist <= 1e-12 {
        return 0.0;
    }
    let ux = dx / dist;
    let uy = dy / dist;
    let r = if target_radius_deg.is_finite() {
        target_radius_deg.max(0.0)
    } else {
        0.0
    };

    let max_proj = path_angles_deg
        .iter()
        .filter(|p| p[0].is_finite() && p[1].is_finite())
        .map(|p| (p[0] - theta0[0]) * ux + (p[1] - theta0[1]) * uy)
        .fold(0.0_f64, f64::max);

    (max_proj - (dist + r)).max(0.0)
}

/// Normalized cross-correlation argmax lag `tau*` in `[0, 400 ms]` and gain ratio `omega_C / omega_T`.
pub fn tracking_lag_and_gain(
    crosshair_vel: &[f64],
    target_vel: &[f64],
    sample_rate_hz: f64,
) -> (f64, f64) {
    let n = crosshair_vel.len().min(target_vel.len());
    if n < 2 || !sample_rate_hz.is_finite() || sample_rate_hz <= 0.0 {
        return (0.0, 0.0);
    }

    let max_lag = ((TRACKING_MAX_LAG_S * sample_rate_hz).round() as usize).min(n - 1);
    let mut best_lag = 0_usize;
    let mut best_ncc = f64::NEG_INFINITY;
    let mut best_c_sq = 0.0_f64;
    let mut best_t_sq = 0.0_f64;

    for lag in 0..=max_lag {
        let mut dot = 0.0_f64;
        let mut c_sq = 0.0_f64;
        let mut t_sq = 0.0_f64;
        for i in lag..n {
            let c = if crosshair_vel[i].is_finite() {
                crosshair_vel[i]
            } else {
                0.0
            };
            let t = if target_vel[i - lag].is_finite() {
                target_vel[i - lag]
            } else {
                0.0
            };
            dot += c * t;
            c_sq += c * c;
            t_sq += t * t;
        }
        let den = (c_sq * t_sq).sqrt();
        let ncc = if den > 1e-12 { dot / den } else { 0.0 };
        if ncc > best_ncc {
            best_ncc = ncc;
            best_lag = lag;
            best_c_sq = c_sq;
            best_t_sq = t_sq;
        }
    }

    let lag_ms = if best_ncc > 0.0 {
        (best_lag as f64 / sample_rate_hz) * 1000.0
    } else {
        0.0
    };
    let gain = if best_t_sq > 1e-12 {
        (best_c_sq / best_t_sq).sqrt()
    } else {
        0.0
    };
    (lag_ms, gain)
}

/// Counts contiguous mouse-clutch reset pauses (`speed < 4.0 deg/s` for `120..=350 ms` while `error > 15.0 deg`).
pub fn detect_clutch_resets(speed_deg_s: &[f64], error_deg: &[f64], dt_s: f64) -> usize {
    let n = speed_deg_s.len().min(error_deg.len());
    if n == 0 || !dt_s.is_finite() || dt_s <= 0.0 {
        return 0;
    }

    let mut count = 0_usize;
    let mut run_len = 0_usize;

    for i in 0..n {
        let sp = speed_deg_s[i];
        let er = error_deg[i];
        let in_pause = sp.is_finite()
            && er.is_finite()
            && sp.abs() < CLUTCH_SPEED_THRESHOLD_DEG_S
            && er.abs() > CLUTCH_ERROR_THRESHOLD_DEG;

        if in_pause {
            run_len += 1;
        } else if run_len > 0 {
            let dur = (run_len as f64) * dt_s;
            if dur + 1e-9 >= CLUTCH_MIN_DURATION_S && dur <= CLUTCH_MAX_DURATION_S + 1e-9 {
                count += 1;
            }
            run_len = 0;
        }
    }
    if run_len > 0 {
        let dur = (run_len as f64) * dt_s;
        if dur + 1e-9 >= CLUTCH_MIN_DURATION_S && dur <= CLUTCH_MAX_DURATION_S + 1e-9 {
            count += 1;
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fft_detects_tone_frequency_and_reuses_scratch() {
        let fs = 256.0;
        let samples: Vec<f64> = (0..256)
            .map(|i| (TAU * 16.0 * (i as f64) / fs).sin())
            .collect();
        let mut scratch = Vec::new();
        let n_fft = fft_real_into(&samples, false, 0, &mut scratch);
        assert_eq!(n_fft, 256);
        let cap = scratch.capacity();

        let (peak_bin, peak_mag) = scratch[..n_fft / 2]
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.norm().total_cmp(&b.1.norm()))
            .unwrap();
        assert_eq!(peak_bin, 16);
        assert!((peak_mag.norm() - 128.0).abs() < 1e-6);

        let _ = fft_real_into(&samples, true, 0, &mut scratch);
        assert_eq!(scratch.capacity(), cap);
    }

    #[test]
    fn sparc_guards_edge_cases_and_ranks_smooth_above_jerky() {
        assert_eq!(sparc(&[], 1000.0), 0.0);
        assert_eq!(sparc(&[0.0; 64], 1000.0), 0.0);
        assert_eq!(sparc(&[12.5; 64], 1000.0), 0.0);
        assert_eq!(sparc(&[1.0, 2.0, 3.0], 0.0), 0.0);

        let fs = 1000.0;
        let smooth: Vec<f64> = (0..250)
            .map(|i| {
                let t = (i as f64) / 249.0;
                100.0 * (PI * t).sin().powi(2)
            })
            .collect();
        let jerky: Vec<f64> = (0..250)
            .map(|i| {
                let t = (i as f64) / 249.0;
                let base = 100.0 * (PI * t).sin().powi(2);
                let ripple = 35.0 * (TAU * 12.0 * (i as f64) / fs).sin().abs();
                base + ripple
            })
            .collect();

        let s_smooth = sparc(&smooth, fs);
        let s_jerky = sparc(&jerky, fs);
        assert!(s_smooth < -1.0 && s_smooth.is_finite());
        assert!(s_jerky.is_finite());
        assert!(
            s_smooth > s_jerky,
            "expected smooth SPARC ({s_smooth}) > jerky ({s_jerky})"
        );
    }

    #[test]
    fn butterworth_4_and_5_attenuate_high_freq_and_count_submovements() {
        let fs = 1000.0;
        let mut bw4 = Butterworth4LowPass::new(10.0, fs);
        let mut out = Vec::new();
        let dc = vec![5.0; 500];
        bw4.filter_into(&dc, &mut out);
        assert!((out[499] - 5.0).abs() < 1e-6);

        let hf: Vec<f64> = (0..1000)
            .map(|i| (TAU * 100.0 * (i as f64) / fs).sin())
            .collect();
        bw4.filter_into(&hf, &mut out);
        let rms_hf = (out[500..].iter().map(|v| v * v).sum::<f64>() / 500.0).sqrt();
        assert!(
            rms_hf < 0.01,
            "expected 100Hz heavily attenuated, got {rms_hf}"
        );

        // Two distinct 150 ms flick pulses separated by 150 ms rest.
        let mut vel = vec![0.0_f64; 700];
        for (i, slot) in vel[50..200].iter_mut().enumerate() {
            *slot = 40.0 * (PI * (i as f64) / 149.0).sin();
        }
        for (i, slot) in vel[350..500].iter_mut().enumerate() {
            *slot = 25.0 * (PI * (i as f64) / 149.0).sin();
        }
        // Plus one tiny 20 ms blip that must be ignored (< 80 ms).
        vel[560..580].fill(20.0);
        assert_eq!(count_submovements(&vel, fs), 2);
    }

    #[test]
    fn tremor_6_14hz_rms_isolates_tremor_band() {
        let fs = 1000.0;
        let tremor: Vec<f64> = (0..1000)
            .map(|i| 4.0 * (TAU * 10.0 * (i as f64) / fs).sin())
            .collect();
        let slow: Vec<f64> = (0..1000)
            .map(|i| 10.0 * (TAU * 2.0 * (i as f64) / fs).sin())
            .collect();
        let rms_t = tremor_6_14hz_rms(&tremor, fs);
        let rms_s = tremor_6_14hz_rms(&slow, fs);
        let expected = 4.0 / 2.0_f64.sqrt();
        assert!((rms_t - expected).abs() < 0.25, "got {rms_t} vs {expected}");
        assert!(rms_s < 0.35, "expected 2 Hz rejected, got {rms_s}");
    }

    #[test]
    fn kinematic_metrics_lag_gain_overshoot_efficiency_and_clutch() {
        let straight = [[0.0, 0.0], [2.5, 0.0], [5.0, 0.0]];
        assert!((path_efficiency(&straight) - 1.0).abs() < 1e-12);
        let detour = [[0.0, 0.0], [0.0, 3.0], [4.0, 3.0], [4.0, 0.0]];
        assert!((path_efficiency(&detour) - 0.4).abs() < 1e-12);

        let flick = [[0.0, 0.0], [5.0, 0.0], [12.5, 0.0], [10.0, 0.0]];
        let over = overshoot_magnitude_deg(&flick, [10.0, 0.0], 1.0);
        assert!((over - 1.5).abs() < 1e-9);
        assert_eq!(overshoot_magnitude_deg(&straight, [10.0, 0.0], 1.0), 0.0);

        let fs = 1000.0;
        let target_v: Vec<f64> = (0..1000)
            .map(|i| 20.0 * (TAU * 1.5 * (i as f64) / fs).sin())
            .collect();
        let lag_samples = 120_usize;
        let cross_v: Vec<f64> = (0..1000)
            .map(|i| {
                if i < lag_samples {
                    0.0
                } else {
                    0.85 * target_v[i - lag_samples]
                }
            })
            .collect();
        let (lag_ms, gain) = tracking_lag_and_gain(&cross_v, &target_v, fs);
        assert!((lag_ms - 120.0).abs() <= 2.0, "lag_ms={lag_ms}");
        assert!((gain - 0.85).abs() <= 0.02, "gain={gain}");

        // One 200ms clutch reset, one too-short 50ms pause, one too-long 500ms pause.
        let mut speed = vec![15.0; 100];
        let mut err = vec![5.0; 100];
        for i in 10..30 {
            speed[i] = 1.0;
            err[i] = 20.0; // 200 ms -> counts
        }
        for i in 40..45 {
            speed[i] = 1.0;
            err[i] = 20.0; // 50 ms -> ignored
        }
        for i in 50..100 {
            speed[i] = 1.0;
            err[i] = 20.0; // 500 ms -> outside 120..=350ms
        }
        assert_eq!(detect_clutch_resets(&speed, &err, 0.01), 1);
    }
}
