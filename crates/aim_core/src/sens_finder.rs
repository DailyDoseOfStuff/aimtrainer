//! Adaptive two-phase AI sensitivity calibration engine using multi-mode
//! rotation, flick/tracking kinematics, and a Bayesian log-multiplier grid posterior.

use crate::scenario::{ScenarioKind, ScorecardMetrics, SessionStats};
use crate::sensitivity::{GameId, SensitivityConfig};
use crate::telemetry::KinematicInsights;
use serde::{Deserialize, Serialize};

const MIN_MULT: f64 = 0.25;
const MAX_MULT: f64 = 4.0;
const MIN_CM_PER_360: f64 = 5.0;
const MAX_CM_PER_360: f64 = 160.0;
const GRID_N: usize = 81;
const MAX_N: usize = 24;
const SIGMA_0_SQ: f64 = 0.08 * 0.08;
const ALPHA_JUMP: f64 = 0.35;
const MAX_LOG_STEP: f64 = 0.30;

pub const FINDER_MODE_CYCLE: [ScenarioKind; 4] = [
    ScenarioKind::OneWallOneTarget,
    ScenarioKind::Microshot,
    ScenarioKind::Spheretrack,
    ScenarioKind::Switchtrack,
];

const VALORANT_MODE_CYCLE: [ScenarioKind; 20] = {
    use ScenarioKind::{
        Controlstrafes as C, FarMicroWall as F, Microshot as M, OneWallOneTarget as O,
        Turn180Flick as T, WideWall as W,
    };
    [M, W, C, F, O, T, M, C, F, W, M, C, F, O, M, W, C, F, M, T]
};

const OVERWATCH_MODE_CYCLE: [ScenarioKind; 20] = {
    use ScenarioKind::{
        CloseSpinTracking as K, DashBlinkTarget as D, Microshot as m, Turn180Flick as T,
        VerticalArcFlyer as V, WideSwingFlick as s,
    };
    [s, V, T, m, D, K, s, T, V, s, D, m, T, s, V, D, K, s, m, T]
};

/// Round list the finder plays for `game`.
pub fn mode_cycle(game: GameId) -> &'static [ScenarioKind] {
    match game {
        GameId::Valorant => &VALORANT_MODE_CYCLE,
        GameId::Overwatch => &OVERWATCH_MODE_CYCLE,
        _ => &FINDER_MODE_CYCLE,
    }
}

/// Each different map in `game`'s round list once, in first-seen order.
pub fn distinct_modes(game: GameId) -> Vec<ScenarioKind> {
    let mut out = Vec::new();
    for &kind in mode_cycle(game) {
        if !out.contains(&kind) {
            out.push(kind);
        }
    }
    out
}

pub const PHASE1_CONFIDENCE_THRESHOLD: f64 = 90.0;
pub const PHASE2_CONFIDENCE_TARGET_MIN: f64 = 96.0;
pub const PHASE2_CONFIDENCE_TARGET_MAX: f64 = 97.0;
pub const PHASE1_MIN_ROUNDS: usize = 4;
pub const PHASE1_SAFETY_MAX_ROUNDS: usize = 12;
pub const TOTAL_SAFETY_MAX_ROUNDS: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SensFinderPhase {
    Phase1Discovery,
    Phase1Prompt,
    Phase2Refinement,
    Complete,
}

impl SensFinderPhase {
    pub fn label(self) -> &'static str {
        match self {
            Self::Phase1Discovery => "Phase 1",
            Self::Phase1Prompt => "Phase 1 Complete",
            Self::Phase2Refinement => "Phase 2",
            Self::Complete => "Complete",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SensFinderConfig {
    pub round_duration_secs: f64,
    /// Usable mousepad width in cm; 0.0 means unknown.
    #[serde(default)]
    pub mousepad_cm: f64,
}

impl Default for SensFinderConfig {
    fn default() -> Self {
        Self {
            round_duration_secs: 12.0,
            mousepad_cm: 0.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SensTrialResult {
    pub round_index: usize,
    pub scenario_kind: ScenarioKind,
    pub multiplier: f64,
    pub in_game_sens: f64,
    pub cm_per_360: f64,
    pub accuracy_pct: f64,
    pub hits: u64,
    pub shots: u64,
    pub kills_per_sec: f64,
    pub mean_abs_error_deg: f64,
    pub mean_error_deg: f64,
    pub overshoot_ratio: f64,
    pub undershoot_ratio: f64,
    pub tracking_otr: f64,
    pub tracking_smoothness: f64,
    /// Directional bias in `[-1.0, +1.0]`: positive = too fast (overshoot/jitter), negative = too slow.
    pub bias: f64,
    /// Composite fitness score in `[0.0, 100.0]`.
    pub fitness_score: f64,
    /// Observation reliability weight used by the Bayesian posterior update.
    pub weight: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SensFinderRecommendation {
    pub phase: SensFinderPhase,
    pub distinct_modes_tested: usize,
    pub recommended_sens: f64,
    pub recommended_multiplier: f64,
    pub recommended_cm_per_360: f64,
    pub range_low_sens: f64,
    pub range_high_sens: f64,
    pub confidence_pct: f64,
    pub aim_profile: String,
    pub diagnosis: String,
}

#[derive(Debug, Clone, Copy)]
struct PosteriorSummary {
    rec_mult: f64,
    sigma_post: f64,
    confidence_pct: f64,
    distinct_modes: usize,
    consistent: bool,
}

#[derive(Debug, Clone)]
pub struct SensFinderSession {
    pub config: SensFinderConfig,
    pub base_sens_cfg: SensitivityConfig,
    pub trials: Vec<SensTrialResult>,
    pub current_round: usize,
    pub current_multiplier: f64,
    pub last_rationale: String,
    phase: SensFinderPhase,
}

impl SensFinderSession {
    pub fn new(mut config: SensFinderConfig, base_sens_cfg: SensitivityConfig) -> Self {
        config.round_duration_secs = if config.round_duration_secs.is_finite() {
            config.round_duration_secs.clamp(8.0, 30.0)
        } else {
            12.0
        };
        let initial_mult = clamp_multiplier(&base_sens_cfg, 1.0);
        let first_kind = mode_cycle(base_sens_cfg.game)[0];
        Self {
            config,
            base_sens_cfg,
            trials: Vec::with_capacity(TOTAL_SAFETY_MAX_ROUNDS),
            current_round: 0,
            current_multiplier: initial_mult,
            last_rationale: format!(
                "Phase 1 baseline ({}) at your current sensitivity ({initial_mult:.2}x).",
                first_kind.display_name()
            ),
            phase: SensFinderPhase::Phase1Discovery,
        }
    }

    pub fn phase(&self) -> SensFinderPhase {
        self.phase
    }

    pub fn is_awaiting_phase1_decision(&self) -> bool {
        self.phase == SensFinderPhase::Phase1Prompt
    }

    pub fn is_complete(&self) -> bool {
        self.phase == SensFinderPhase::Complete
    }

    pub fn continue_phase2(&mut self) {
        if self.phase != SensFinderPhase::Phase1Prompt {
            return;
        }
        self.phase = SensFinderPhase::Phase2Refinement;
        let posterior = self.compute_posterior();
        let (next_mult, rationale) = self.choose_next_multiplier(posterior);
        self.current_multiplier = next_mult;
        self.last_rationale = rationale;
    }

    pub fn finish_at_phase1(&mut self) {
        if self.phase != SensFinderPhase::Phase1Prompt {
            return;
        }
        self.phase = SensFinderPhase::Complete;
        let conf = self.confidence_pct();
        self.last_rationale = format!(
            "Calibration locked in after Phase 1 ({conf:.1}% confidence across {} modes).",
            self.distinct_modes_tested()
        );
    }

    pub fn current_scenario_kind(&self) -> ScenarioKind {
        let cycle = self.mode_cycle();
        cycle[self.current_round % cycle.len()]
    }

    pub fn mode_cycle(&self) -> &'static [ScenarioKind] {
        mode_cycle(self.base_sens_cfg.game)
    }

    /// Number of different maps in this session's round list.
    pub fn mode_count(&self) -> usize {
        distinct_modes(self.base_sens_cfg.game).len()
    }

    pub fn current_sens_config(&self) -> SensitivityConfig {
        self.sens_config_for_multiplier(self.current_multiplier)
    }

    pub fn sens_config_for_multiplier(&self, mult: f64) -> SensitivityConfig {
        let clamped_mult = clamp_multiplier(&self.base_sens_cfg, mult);
        let base_sens = if self.base_sens_cfg.in_game_sens.is_finite()
            && self.base_sens_cfg.in_game_sens > 0.0
        {
            self.base_sens_cfg.in_game_sens
        } else {
            SensitivityConfig::default().in_game_sens
        };
        let mut cfg = self.base_sens_cfg;
        cfg.in_game_sens = scale_sens_component(base_sens, clamped_mult, base_sens);
        cfg.sens_x = self
            .base_sens_cfg
            .sens_x
            .map(|x| scale_sens_component(x, clamped_mult, base_sens));
        cfg.sens_y = self
            .base_sens_cfg
            .sens_y
            .map(|y| scale_sens_component(y, clamped_mult, base_sens));
        cfg.randomizer.enabled = false;
        cfg
    }

    pub fn distinct_modes_tested(&self) -> usize {
        distinct_modes(self.base_sens_cfg.game)
            .into_iter()
            .filter(|&kind| self.trials.iter().any(|t| t.scenario_kind == kind))
            .count()
    }

    pub fn confidence_pct(&self) -> f64 {
        if self.trials.is_empty() {
            return 0.0;
        }
        self.compute_posterior().confidence_pct
    }

    pub fn record_trial(&mut self, stats: &SessionStats, scorecard: &ScorecardMetrics) {
        self.record_trial_with_insights(stats, scorecard, None);
    }

    pub fn record_trial_with_insights(
        &mut self,
        stats: &SessionStats,
        scorecard: &ScorecardMetrics,
        insights: Option<&KinematicInsights>,
    ) {
        if matches!(
            self.phase,
            SensFinderPhase::Phase1Prompt | SensFinderPhase::Complete
        ) {
            return;
        }

        let scenario_kind = self.current_scenario_kind();
        let actual_mult = clamp_multiplier(&self.base_sens_cfg, self.current_multiplier);
        let trial_cfg = self.sens_config_for_multiplier(actual_mult);
        let (fitness_score, bias, overshoot_ratio, undershoot_ratio, weight) =
            evaluate_trial_with_insights(stats, scorecard, insights, scenario_kind);

        let trial = SensTrialResult {
            round_index: self.current_round + 1,
            scenario_kind,
            multiplier: actual_mult,
            in_game_sens: trial_cfg.in_game_sens,
            cm_per_360: trial_cfg.cm_per_360(),
            accuracy_pct: sanitize(stats.accuracy_pct),
            hits: stats.hits,
            shots: stats.shots,
            kills_per_sec: sanitize(stats.kills_per_sec),
            mean_abs_error_deg: sanitize(scorecard.flick_error.mean_abs_error_deg),
            mean_error_deg: sanitize(scorecard.flick_error.mean_error_deg),
            overshoot_ratio,
            undershoot_ratio,
            tracking_otr: sanitize(scorecard.tracking.otr),
            tracking_smoothness: sanitize(scorecard.tracking.smoothness),
            bias,
            fitness_score,
            weight,
        };
        self.trials.push(trial);
        self.current_round += 1;

        let posterior = self.compute_posterior();
        match self.phase {
            SensFinderPhase::Phase1Discovery => {
                if self.trials.len() >= PHASE1_MIN_ROUNDS
                    && posterior.distinct_modes >= self.mode_count()
                    && ((posterior.consistent
                        && posterior.confidence_pct >= PHASE1_CONFIDENCE_THRESHOLD)
                        || self.trials.len() >= PHASE1_SAFETY_MAX_ROUNDS)
                {
                    self.phase = SensFinderPhase::Phase1Prompt;
                    self.last_rationale = format!(
                        "Phase 1 reached {:.1}% confidence across {} modes — keep tuning for 96–97% or apply now.",
                        posterior.confidence_pct, posterior.distinct_modes
                    );
                } else {
                    let (next_mult, rationale) = self.choose_next_multiplier(posterior);
                    self.current_multiplier = next_mult;
                    self.last_rationale = rationale;
                }
            }
            SensFinderPhase::Phase2Refinement => {
                if posterior.confidence_pct >= PHASE2_CONFIDENCE_TARGET_MIN
                    || self.trials.len() >= TOTAL_SAFETY_MAX_ROUNDS
                {
                    self.phase = SensFinderPhase::Complete;
                    self.last_rationale = format!(
                        "Phase 2 converged at {:.1}% confidence — sensitivity recommendation ready.",
                        posterior.confidence_pct
                    );
                } else {
                    let (next_mult, rationale) = self.choose_next_multiplier(posterior);
                    self.current_multiplier = next_mult;
                    self.last_rationale = rationale;
                }
            }
            SensFinderPhase::Phase1Prompt | SensFinderPhase::Complete => {}
        }
    }

    fn compute_posterior(&self) -> PosteriorSummary {
        let distinct_modes = self.distinct_modes_tested();
        let (lo, hi) = multiplier_bounds(&self.base_sens_cfg);
        if self.trials.is_empty() {
            return PosteriorSummary {
                rec_mult: clamp_multiplier(&self.base_sens_cfg, 1.0),
                sigma_post: 0.36,
                confidence_pct: 0.0,
                distinct_modes: 0,
                consistent: false,
            };
        }

        if (hi - lo).abs() <= 1e-12 {
            let diversity = (distinct_modes as f64 / self.mode_count() as f64).clamp(0.25, 1.0);
            let sample_evidence = 1.0 - (-0.48 * self.trials.len() as f64).exp();
            let confidence_pct = (100.0 * diversity * (0.68 + 0.32 * sample_evidence))
                .clamp(15.0, PHASE2_CONFIDENCE_TARGET_MAX);
            return PosteriorSummary {
                rec_mult: lo,
                sigma_post: 0.0,
                confidence_pct,
                distinct_modes,
                consistent: true,
            };
        }

        let eval = self.eval_h4_model(lo, hi);
        let diversity = (distinct_modes as f64 / self.mode_count() as f64).clamp(0.25, 1.0);
        let concentration = (1.0 - (eval.sigma_post / 0.36).powi(2)).clamp(0.0, 1.0);
        let sample_evidence = 1.0 - (-0.48 * self.trials.len() as f64).exp();
        let raw_conf = 0.68 * concentration + 0.32 * sample_evidence;
        let confidence_pct = (100.0 * diversity * raw_conf * eval.consistency)
            .clamp(15.0, PHASE2_CONFIDENCE_TARGET_MAX);

        PosteriorSummary {
            rec_mult: eval.rec_mult,
            sigma_post: eval.sigma_post,
            confidence_pct,
            distinct_modes,
            consistent: eval.consistency >= 0.85,
        }
    }

    fn eval_h4_model(&self, lo: f64, hi: f64) -> H4ModelEval {
        let base_cm = safe_base_cm(&self.base_sens_cfg);
        let u_from_mult = |m: f64| (base_cm / m.max(1e-6)).ln();
        let mult_from_u = |u: f64| base_cm / u.exp();

        let u_min = u_from_mult(hi);
        let u_max = u_from_mult(lo);

        let start_idx = self.trials.len().saturating_sub(MAX_N);
        let slice = &self.trials[start_idx..];
        let n = slice.len();

        let mut u_obs = [0.0_f64; MAX_N];
        let mut y_u = [0.0_f64; MAX_N];
        let mut y_g = [0.0_f64; MAX_N];
        let mut noise_var = [0.0_f64; MAX_N];

        // Kalman filter in log(cm/360) space with heteroscedastic jump noise
        let mut u_kf = u_from_mult(clamp_multiplier(&self.base_sens_cfg, 1.0));
        let mut p_kf = 0.36_f64.powi(2);

        let mut y_u_sum = 0.0_f64;
        for (i, t) in slice.iter().enumerate() {
            let m_t = clamp_multiplier(&self.base_sens_cfg, t.multiplier);
            u_obs[i] = u_from_mult(m_t);
            let delta_u = if i == 0 { 0.0 } else { u_obs[i] - u_obs[i - 1] };
            let het_sq = SIGMA_0_SQ + ALPHA_JUMP * delta_u * delta_u;
            let r_i = (0.025 / t.weight.max(0.05)) + het_sq;
            noise_var[i] = r_i;
            y_u[i] = (t.fitness_score / 100.0).clamp(0.0, 1.0);
            y_g[i] = t.bias.clamp(-1.0, 1.0);
            y_u_sum += y_u[i];

            let u_implied = (u_obs[i] + 0.34 * y_g[i]).clamp(u_min, u_max);
            let p_pred = p_kf + 0.00005;
            let k_gain = p_pred / (p_pred + r_i);
            u_kf = (u_kf + k_gain * (u_implied - u_kf)).clamp(u_min, u_max);
            p_kf = (1.0 - k_gain) * p_pred;
        }
        let mean_y_u = if n > 0 { y_u_sum / n as f64 } else { 0.5 };

        // Compare each round with its own map, so a hard map does not read as a bad sens.
        let y_u_orig = y_u;
        for (i, t) in slice.iter().enumerate() {
            let (sum, count) = slice
                .iter()
                .zip(&y_u_orig)
                .filter(|(o, _)| o.scenario_kind == t.scenario_kind)
                .fold((0.0, 0usize), |(s, c), (_, y)| (s + y, c + 1));
            if count >= 2 {
                y_u[i] = (y_u_orig[i] - sum / count as f64 + mean_y_u).clamp(0.0, 1.0);
            }
        }

        // Dual Gaussian Process (utility + balance) via in-place Cholesky-Banachiewicz
        let gp_u = Gp1d::fit(
            &u_obs[..n],
            &y_u[..n],
            &noise_var[..n],
            mean_y_u,
            0.35,
            0.40,
        );
        let gp_g = Gp1d::fit(&u_obs[..n], &y_g[..n], &noise_var[..n], 0.0, 0.60, 0.45);

        let mut u_grid = [0.0_f64; GRID_N];
        let mut mu_u_grid = [0.0_f64; GRID_N];
        let mut sigma_u_grid = [0.0_f64; GRID_N];
        let mut mu_g_grid = [0.0_f64; GRID_N];
        let mut sigma_g_grid = [0.0_f64; GRID_N];
        let mut log_p = [0.0_f64; GRID_N];

        let sigma_kf = p_kf.max(1e-6).sqrt();
        let has_signal = slice.iter().any(|t| t.fitness_score > 1.0);
        let temp = if has_signal { 0.25 } else { 10.0 };
        let mut max_log_p = f64::NEG_INFINITY;

        for k in 0..GRID_N {
            let u = u_min + (k as f64 / (GRID_N - 1) as f64) * (u_max - u_min);
            u_grid[k] = u;
            let (mu_u, sig_u) = gp_u.predict(u);
            let (mu_g, sig_g) = gp_g.predict(u);
            mu_u_grid[k] = mu_u;
            sigma_u_grid[k] = sig_u;
            mu_g_grid[k] = mu_g;
            sigma_g_grid[k] = sig_g;

            let d_kf = (u - u_kf) / sigma_kf;
            let mut lp = -0.5 * d_kf * d_kf + (0.75 * mu_u - 1.85 * mu_g * mu_g) / temp;
            if self.config.mousepad_cm > 0.0 {
                let k = if self.base_sens_cfg.game == GameId::Overwatch {
                    0.8
                } else {
                    1.0
                };
                let cm180 = u.exp() / 2.0;
                let room = self.config.mousepad_cm * k;
                lp -= 8.0 * (cm180 / room - 1.0).max(0.0).powi(2);
            }
            log_p[k] = lp;
            if lp > max_log_p {
                max_log_p = lp;
            }
        }

        let mut p = [1.0 / GRID_N as f64; GRID_N];
        let mut sum_p = 0.0_f64;
        for k in 0..GRID_N {
            let w = (log_p[k] - max_log_p).exp();
            p[k] = w;
            sum_p += w;
        }
        if sum_p > 0.0 && sum_p.is_finite() {
            for val in &mut p {
                *val /= sum_p;
            }
        } else {
            p.fill(1.0 / GRID_N as f64);
        }

        let mu_post_u: f64 = u_grid.iter().zip(p.iter()).map(|(u, w)| u * w).sum();
        let var_post: f64 = u_grid
            .iter()
            .zip(p.iter())
            .map(|(u, w)| {
                let d = u - mu_post_u;
                w * d * d
            })
            .sum();
        let sigma_post = var_post.max(0.0).sqrt();
        let rec_mult = clamp_multiplier(&self.base_sens_cfg, mult_from_u(mu_post_u));

        // Consistency check: GP bias residual RMS + directional contradiction against posterior optimum.
        let consistency = if n >= 2 {
            let mut w_sum = 0.0_f64;
            let mut sq_err_sum = 0.0_f64;
            let mut contra_weight = 0.0_f64;
            for (i, t) in slice.iter().enumerate() {
                let w = t.weight.max(0.05);
                let (pred_g, _) = gp_g.predict(u_obs[i]);
                let err = y_g[i] - pred_g;
                sq_err_sum += w * err * err;
                let du = mu_post_u - u_obs[i];
                if du.abs() > 0.06 && y_g[i].abs() > 0.12 && (du * y_g[i]) < 0.0 {
                    contra_weight += w;
                }
                w_sum += w;
            }
            let rms_g = (sq_err_sum / w_sum.max(1e-6)).sqrt();
            let contra_frac = contra_weight / w_sum.max(1e-6);
            let excess_rms = (rms_g - 0.14).max(0.0);
            let excess_contra = (contra_frac - 0.35).max(0.0);
            (1.0 - (excess_rms / 0.25).powi(2) * 0.55 - excess_contra * 0.65).clamp(0.25, 1.0)
        } else {
            1.0
        };

        H4ModelEval {
            rec_mult,
            sigma_post,
            consistency,
            u_grid,
            mu_u_grid,
            sigma_u_grid,
            mu_g_grid,
            sigma_g_grid,
        }
    }

    fn choose_next_multiplier(&self, posterior: PosteriorSummary) -> (f64, String) {
        let prev = self.trials.last().expect("trials non-empty");
        let rec_mult = posterior.rec_mult;
        let (lo, hi) = multiplier_bounds(&self.base_sens_cfg);

        let min_rel_sep = if self.phase == SensFinderPhase::Phase2Refinement {
            0.025
        } else {
            0.045
        };

        let next_mult = if (hi - lo).abs() <= 1e-12 {
            lo
        } else if self.phase == SensFinderPhase::Phase1Discovery && self.trials.len() == 1 {
            let sigma = posterior.sigma_post.max(0.05);
            let step_cap = MAX_LOG_STEP;
            let slower = rec_mult * (-0.85 * sigma).max(-step_cap).exp();
            let faster = rec_mult * (0.85 * sigma).min(step_cap).exp();
            let tight_slower = rec_mult * (-0.45 * sigma).max(-step_cap).exp();
            let tight_faster = rec_mult * (0.45 * sigma).min(step_cap).exp();
            let mut candidates = if prev.bias > 0.12 {
                [
                    prev.multiplier * 0.76,
                    slower,
                    tight_slower,
                    faster,
                    rec_mult,
                ]
            } else if prev.bias < -0.12 {
                [
                    prev.multiplier * 1.30,
                    faster,
                    tight_faster,
                    slower,
                    rec_mult,
                ]
            } else {
                [
                    slower,
                    faster,
                    prev.multiplier * 0.78,
                    tight_slower,
                    tight_faster,
                ]
            };
            for c in &mut candidates {
                *c = clamp_step_around(&self.base_sens_cfg, *c, rec_mult, step_cap);
            }
            self.pick_distinct_candidate(&candidates, rec_mult, min_rel_sep)
        } else {
            // Trust-Region UCB acquisition with fixed step cap in all phases:
            // argmax [0.75 * mu_u - 1.85 * mu_g^2 + beta_t * (0.5 * sigma_u + 0.5 * sigma_g)]
            let eval = self.eval_h4_model(lo, hi);
            let base_cm = safe_base_cm(&self.base_sens_cfg);
            let u_est = (base_cm / rec_mult.max(1e-6)).ln();
            let remaining = TOTAL_SAFETY_MAX_ROUNDS.saturating_sub(self.trials.len());
            let beta_base = 1.4 / (1.0 + 0.12 * self.trials.len() as f64);
            let damping = if remaining <= 7 {
                (remaining as f64 / 7.0).clamp(0.20, 1.0)
            } else {
                1.0
            };
            let beta_t = beta_base * damping;
            let tr_radius = (MAX_LOG_STEP * damping.max(0.35)).min(MAX_LOG_STEP);

            let mut best_mult: Option<f64> = None;
            let mut best_acq = f64::NEG_INFINITY;
            for k in 0..GRID_N {
                let u = eval.u_grid[k];
                if (u - u_est).abs() > MAX_LOG_STEP {
                    continue;
                }
                let mult = clamp_multiplier(&self.base_sens_cfg, base_cm / u.exp());
                if self.is_too_close(mult, min_rel_sep) {
                    continue;
                }
                let mu_u = eval.mu_u_grid[k];
                let mu_g = eval.mu_g_grid[k];
                let sig_u = eval.sigma_u_grid[k];
                let sig_g = eval.sigma_g_grid[k];
                let dist = (u - u_est).abs();
                let tr_penalty = if dist > tr_radius {
                    2.0 * (dist - tr_radius)
                } else {
                    0.0
                };
                let acq = 0.75 * mu_u - 1.85 * mu_g * mu_g + beta_t * (0.5 * sig_u + 0.5 * sig_g)
                    - tr_penalty;
                if acq > best_acq {
                    best_acq = acq;
                    best_mult = Some(mult);
                }
            }
            best_mult
                .unwrap_or_else(|| self.avoid_duplicate_multiplier(rec_mult, rec_mult, min_rel_sep))
        };

        let next_cfg = self.sens_config_for_multiplier(next_mult);
        let next_kind = self.current_scenario_kind();

        let direction_hint = if prev.bias > 0.12 {
            format!(
                "Overshoot/jitter bias in {} ({:.1}% acc)",
                prev.scenario_kind.display_name(),
                prev.accuracy_pct
            )
        } else if prev.bias < -0.12 {
            format!(
                "Undershoot/lag bias in {} ({:.1}% acc)",
                prev.scenario_kind.display_name(),
                prev.accuracy_pct
            )
        } else {
            format!(
                "Balanced control in {} ({:.1}% acc, AI score {:.1}/100)",
                prev.scenario_kind.display_name(),
                prev.accuracy_pct,
                prev.fitness_score
            )
        };

        let speed_word = if next_mult < prev.multiplier {
            "slower"
        } else if next_mult > prev.multiplier {
            "faster"
        } else {
            "refined"
        };

        let rationale = format!(
            "{direction_hint} — testing {speed_word} {} candidate: {:.3} ({:.1} cm/360°, {:.2}x, {:.1}% conf).",
            next_kind.display_name(),
            next_cfg.in_game_sens,
            next_cfg.cm_per_360(),
            next_mult,
            posterior.confidence_pct,
        );
        (next_mult, rationale)
    }

    fn pick_distinct_candidate(
        &self,
        candidates: &[f64],
        fallback_anchor: f64,
        min_rel_sep: f64,
    ) -> f64 {
        for &raw in candidates {
            let clamped = clamp_multiplier(&self.base_sens_cfg, raw);
            if !self.is_too_close(clamped, min_rel_sep) {
                return clamped;
            }
        }
        self.avoid_duplicate_multiplier(fallback_anchor, fallback_anchor, min_rel_sep)
    }

    fn is_too_close(&self, probe: f64, min_rel_sep: f64) -> bool {
        self.trials
            .iter()
            .any(|t| (probe - t.multiplier).abs() / t.multiplier.max(0.01) < min_rel_sep)
    }

    fn avoid_duplicate_multiplier(&self, candidate: f64, anchor: f64, min_rel_sep: f64) -> f64 {
        let mut sorted: Vec<f64> = self.trials.iter().map(|t| t.multiplier).collect();
        sorted.sort_by(f64::total_cmp);

        let m = clamp_multiplier(&self.base_sens_cfg, candidate);
        if sorted.is_empty() {
            return m;
        }

        let min_rel_dist = |probe: f64| {
            sorted
                .iter()
                .map(|&x| (probe - x).abs() / x.max(0.01))
                .fold(f64::INFINITY, f64::min)
        };

        if min_rel_dist(m) >= min_rel_sep {
            return m;
        }

        let offsets = [0.94, 1.06, 0.90, 1.11, 0.85, 1.18, 0.78, 1.28];
        for factor in offsets {
            let probe =
                clamp_step_around(&self.base_sens_cfg, anchor * factor, anchor, MAX_LOG_STEP);
            if min_rel_dist(probe) >= min_rel_sep {
                return probe;
            }
        }

        let (lo, hi) = multiplier_bounds(&self.base_sens_cfg);
        if (hi - lo).abs() <= 1e-12 {
            return lo;
        }

        let mut probes = vec![lo, hi];
        let first_tested = sorted[0].clamp(lo, hi);
        if first_tested > lo {
            probes.push((lo * first_tested).sqrt());
        }
        for pair in sorted.windows(2) {
            let a = pair[0].clamp(lo, hi);
            let b = pair[1].clamp(lo, hi);
            if b > a {
                probes.push((a * b).sqrt());
            }
        }
        let last_tested = sorted[sorted.len() - 1].clamp(lo, hi);
        if hi > last_tested {
            probes.push((last_tested * hi).sqrt());
        }

        let mut best_probe = m;
        let mut best_dist = min_rel_dist(m);
        for probe in probes {
            let clamped = probe.clamp(lo, hi);
            let dist = min_rel_dist(clamped);
            if dist > best_dist {
                best_dist = dist;
                best_probe = clamped;
            }
        }
        best_probe
    }

    pub fn recommend(&self) -> SensFinderRecommendation {
        if self.trials.is_empty() {
            return SensFinderRecommendation {
                phase: self.phase,
                distinct_modes_tested: 0,
                recommended_sens: self.base_sens_cfg.in_game_sens,
                recommended_multiplier: 1.0,
                recommended_cm_per_360: self.base_sens_cfg.cm_per_360(),
                range_low_sens: self.base_sens_cfg.in_game_sens * 0.92,
                range_high_sens: self.base_sens_cfg.in_game_sens * 1.08,
                confidence_pct: 0.0,
                aim_profile: "Untested".to_string(),
                diagnosis: "Complete at least one calibration trial to generate a recommendation."
                    .to_string(),
            };
        }

        let posterior = self.compute_posterior();
        let rec_mult = posterior.rec_mult;
        let rec_cfg = self.sens_config_for_multiplier(rec_mult);
        let rec_cm = rec_cfg.cm_per_360();
        let band = posterior.sigma_post.clamp(0.03, 0.18);

        let best = self
            .trials
            .iter()
            .max_by(|a, b| a.fitness_score.total_cmp(&b.fitness_score))
            .expect("trials non-empty");
        let baseline = &self.trials[0];

        let aim_profile = if rec_cm >= 50.0 {
            "Low-Sens Arm Precision"
        } else if rec_cm >= 30.0 {
            "Balanced Hybrid Control"
        } else {
            "High-Sens Wrist Agility"
        }
        .to_string();

        let base_mult = baseline.multiplier.max(1e-6);
        let delta_pct = ((rec_mult / base_mult) - 1.0) * 100.0;
        let change_desc = if delta_pct.abs() < 3.0 {
            format!("matches your baseline closely ({:+.1}%)", delta_pct)
        } else if delta_pct < 0.0 {
            format!(
                "is {:.1}% slower than your baseline ({:.3} -> {:.3}), reducing overshoot",
                -delta_pct, baseline.in_game_sens, rec_cfg.in_game_sens
            )
        } else {
            format!(
                "is {:.1}% faster than your baseline ({:.3} -> {:.3}), improving snap speed",
                delta_pct, baseline.in_game_sens, rec_cfg.in_game_sens
            )
        };

        let diagnosis = format!(
            "Optimal {} sensitivity {change_desc}. Peak trial ({}) achieved {:.1}% accuracy and AI score {:.1}/100 at {:.1} cm/360° ({:.1}% confidence across {} modes).",
            self.base_sens_cfg.game.display_name(),
            best.scenario_kind.display_name(),
            best.accuracy_pct,
            best.fitness_score,
            rec_cm,
            posterior.confidence_pct,
            posterior.distinct_modes,
        );

        SensFinderRecommendation {
            phase: self.phase,
            distinct_modes_tested: posterior.distinct_modes,
            recommended_sens: rec_cfg.in_game_sens,
            recommended_multiplier: rec_mult,
            recommended_cm_per_360: rec_cm,
            range_low_sens: rec_cfg.in_game_sens * (1.0 - band),
            range_high_sens: rec_cfg.in_game_sens * (1.0 + band),
            confidence_pct: posterior.confidence_pct,
            aim_profile,
            diagnosis,
        }
    }
}

struct H4ModelEval {
    rec_mult: f64,
    sigma_post: f64,
    consistency: f64,
    u_grid: [f64; GRID_N],
    mu_u_grid: [f64; GRID_N],
    sigma_u_grid: [f64; GRID_N],
    mu_g_grid: [f64; GRID_N],
    sigma_g_grid: [f64; GRID_N],
}

struct Gp1d {
    n: usize,
    x: [f64; MAX_N],
    alpha: [f64; MAX_N],
    l: [f64; MAX_N * MAX_N],
    mean: f64,
    sf_sq: f64,
    ell: f64,
    valid: bool,
}

impl Gp1d {
    fn fit(xs: &[f64], ys: &[f64], noise_vars: &[f64], prior_mean: f64, sf: f64, ell: f64) -> Self {
        let n = xs.len().min(MAX_N);
        let sf_sq = sf * sf;
        let mut gp = Self {
            n,
            x: [0.0; MAX_N],
            alpha: [0.0; MAX_N],
            l: [0.0; MAX_N * MAX_N],
            mean: prior_mean,
            sf_sq,
            ell,
            valid: false,
        };
        if n == 0 {
            return gp;
        }
        gp.x[..n].copy_from_slice(&xs[..n]);

        for i in 0..n {
            for j in 0..=i {
                let d = (xs[i] - xs[j]) / ell;
                let mut k_ij = sf_sq * (-0.5 * d * d).exp();
                if i == j {
                    k_ij += noise_vars[i].max(1e-6) + 1e-6;
                }
                gp.l[i * n + j] = k_ij;
                gp.l[j * n + i] = k_ij;
            }
        }

        if !cholesky_banachiewicz(&mut gp.l, n) {
            return gp;
        }
        let mut centered = [0.0_f64; MAX_N];
        for i in 0..n {
            centered[i] = ys[i] - prior_mean;
        }
        solve_cholesky_rhs(&gp.l, n, &centered[..n], &mut gp.alpha[..n]);
        gp.valid = true;
        gp
    }

    fn predict(&self, x_star: f64) -> (f64, f64) {
        if !self.valid || self.n == 0 {
            return (self.mean, self.sf_sq.sqrt());
        }
        let mut k_star = [0.0_f64; MAX_N];
        let mut dot = 0.0_f64;
        for (i, slot) in k_star.iter_mut().enumerate().take(self.n) {
            let d = (x_star - self.x[i]) / self.ell;
            let kv = self.sf_sq * (-0.5 * d * d).exp();
            *slot = kv;
            dot += kv * self.alpha[i];
        }
        let mut v = [0.0_f64; MAX_N];
        solve_cholesky_lower(&self.l, self.n, &k_star[..self.n], &mut v[..self.n]);
        let v_sq: f64 = v[..self.n].iter().map(|z| z * z).sum();
        let var = (self.sf_sq - v_sq).max(1e-6);
        (self.mean + dot, var.sqrt())
    }
}

/// In-place Cholesky-Banachiewicz factorization (`A = L * L^T`) stored in lower triangle of `mat`.
fn cholesky_banachiewicz(mat: &mut [f64; MAX_N * MAX_N], n: usize) -> bool {
    for i in 0..n {
        for j in 0..=i {
            let mut sum = mat[i * n + j];
            for k in 0..j {
                sum -= mat[i * n + k] * mat[j * n + k];
            }
            if i == j {
                if !sum.is_finite() || sum <= 1e-12 {
                    return false;
                }
                mat[i * n + i] = sum.sqrt();
            } else {
                let diag = mat[j * n + j];
                if !diag.is_finite() || diag <= 1e-12 {
                    return false;
                }
                mat[i * n + j] = sum / diag;
            }
        }
    }
    true
}

fn solve_cholesky_lower(l: &[f64; MAX_N * MAX_N], n: usize, rhs: &[f64], out: &mut [f64]) {
    for i in 0..n {
        let mut sum = rhs[i];
        for k in 0..i {
            sum -= l[i * n + k] * out[k];
        }
        out[i] = sum / l[i * n + i];
    }
}

fn solve_cholesky_rhs(l: &[f64; MAX_N * MAX_N], n: usize, rhs: &[f64], out: &mut [f64]) {
    let mut z = [0.0_f64; MAX_N];
    solve_cholesky_lower(l, n, rhs, &mut z[..n]);
    for i in (0..n).rev() {
        let mut sum = z[i];
        for k in (i + 1)..n {
            sum -= l[k * n + i] * out[k];
        }
        out[i] = sum / l[i * n + i];
    }
}

fn safe_base_cm(base: &SensitivityConfig) -> f64 {
    let cm = base.cm_per_360();
    if cm.is_finite() && cm > 0.0 { cm } else { 35.0 }
}

fn evaluate_trial_with_insights(
    stats: &SessionStats,
    scorecard: &ScorecardMetrics,
    insights: Option<&KinematicInsights>,
    kind: ScenarioKind,
) -> (f64, f64, f64, f64, f64) {
    let (fitness, base_bias, overshoot_ratio, undershoot_ratio, weight) =
        evaluate_trial(stats, scorecard, kind);

    let Some(ki) = insights else {
        return (
            fitness,
            base_bias,
            overshoot_ratio,
            undershoot_ratio,
            weight,
        );
    };
    if stats.shots == 0 {
        return (
            fitness,
            base_bias,
            overshoot_ratio,
            undershoot_ratio,
            weight,
        );
    }

    // High-Sens signature: overshoot_ratio > 1.05, submovements >= 3, tremor_rms
    let ou_ratio = if scorecard.flick_error.undershoots > 0 {
        scorecard.flick_error.overshoots as f64 / scorecard.flick_error.undershoots as f64
    } else if scorecard.flick_error.overshoots > 0 {
        2.0
    } else {
        0.0
    };
    let over_sig = if ou_ratio > 1.05 {
        ((ou_ratio - 1.05) * 0.45).clamp(0.0, 0.5)
    } else {
        0.0
    } + (sanitize(ki.overshoot_deg) / 3.0).clamp(0.0, 0.35);
    let submov_sig = if ki.submovements_per_flick >= 3.0 {
        ((ki.submovements_per_flick - 2.0) * 0.22).clamp(0.0, 0.45)
    } else {
        0.0
    };
    let tremor_sig = ((sanitize(ki.tremor_rms) - 1.5).max(0.0) / 8.0).clamp(0.0, 0.35);
    let high_sig = (over_sig + submov_sig + tremor_sig).clamp(0.0, 1.0);

    // Low-Sens signature: undershoot_ratio, tracking_lag_ms, prolonged MT, clutch_resets
    let lag_sig = ((sanitize(ki.tracking_lag_ms) - 80.0).max(0.0) / 160.0).clamp(0.0, 0.45);
    let mt_sig = ((sanitize(scorecard.flick_error.mean_shot_time_ms) - 450.0).max(0.0) / 500.0)
        .clamp(0.0, 0.35);
    let clutch_sig = (ki.clutch_resets as f64 * 0.25).clamp(0.0, 0.50);
    let low_sig = (0.45 * undershoot_ratio + lag_sig + mt_sig + clutch_sig).clamp(0.0, 1.0);

    let blended_bias = (0.55 * base_bias + 0.45 * (high_sig - low_sig)).clamp(-1.0, 1.0);
    (
        fitness,
        blended_bias,
        overshoot_ratio,
        undershoot_ratio,
        weight,
    )
}

fn evaluate_trial(
    stats: &SessionStats,
    scorecard: &ScorecardMetrics,
    kind: ScenarioKind,
) -> (f64, f64, f64, f64, f64) {
    if kind.is_tracking() {
        if stats.shots == 0 {
            return (0.0, 0.0, 0.0, 0.0, 0.05);
        }
        let otr = sanitize(scorecard.tracking.otr).clamp(0.0, 1.0);
        let smooth = sanitize(scorecard.tracking.smoothness).clamp(0.0, 1.0);
        let acc = sanitize(stats.accuracy_pct).clamp(0.0, 100.0);
        let fitness = (otr * 60.0 + smooth * 30.0 + acc * 0.10).clamp(0.0, 100.0);
        let bias = if smooth < 0.58 && otr < 0.72 {
            ((0.58 - smooth) * 1.4).clamp(0.0, 0.85)
        } else if smooth > 0.72 && otr < 0.50 {
            -((0.55 - otr) * 1.2).clamp(0.0, 0.85)
        } else if otr >= 0.82 && smooth >= 0.82 {
            0.0
        } else {
            ((0.72 - smooth) * 0.25 * (1.0 - otr).clamp(0.0, 1.0)).clamp(-0.10, 0.10)
        };
        let weight = 0.4 + 0.6 * fitness / 100.0;
        return (fitness, bias, 0.0, 0.0, weight);
    }

    if stats.shots == 0 || stats.hits == 0 {
        return (0.0, 0.0, 0.0, 0.0, 0.05);
    }

    let acc = sanitize(stats.accuracy_pct).clamp(0.0, 100.0);
    let kps = sanitize(stats.kills_per_sec).max(0.0);
    let mean_abs_err = sanitize(scorecard.flick_error.mean_abs_error_deg).max(0.0);
    let mean_err = sanitize(scorecard.flick_error.mean_error_deg);

    let sample_total = scorecard.flick_error.sample_count.max(1) as f64;
    let overshoot_ratio = scorecard.flick_error.overshoots as f64 / sample_total;
    let undershoot_ratio = scorecard.flick_error.undershoots as f64 / sample_total;

    let acc_pts = acc * 0.42;
    let fitness = if matches!(
        kind,
        ScenarioKind::Turn180Flick | ScenarioKind::WideSwingFlick
    ) {
        // Turn rounds: reward a fast, clean turn instead of kills per second.
        let tpk_ms = sanitize(stats.time_per_kill_ms);
        if tpk_ms <= 0.0 {
            0.0
        } else {
            (acc_pts + 58.0 * (-(tpk_ms / 1000.0) / 2.0).exp()).clamp(0.0, 100.0)
        }
    } else {
        let speed_pts = 30.0 * (1.0 - (-kps / 2.2).exp());
        let precision_pts = 28.0 * (-mean_abs_err / 3.5).exp();
        (acc_pts + speed_pts + precision_pts).clamp(0.0, 100.0)
    };

    let miss_bias = overshoot_ratio - undershoot_ratio;
    let angle_bias = (mean_err / 2.5).clamp(-1.0, 1.0);
    let bias = (0.65 * miss_bias + 0.35 * angle_bias).clamp(-1.0, 1.0);
    let weight =
        (stats.shots.min(30) as f64 / 20.0).clamp(0.15, 1.25) * (0.4 + 0.6 * fitness / 100.0);

    (fitness, bias, overshoot_ratio, undershoot_ratio, weight)
}

fn scale_sens_component(value: f64, mult: f64, fallback: f64) -> f64 {
    let safe_val = if value.is_finite() && value > 0.0 {
        value
    } else if fallback.is_finite() && fallback > 0.0 {
        fallback
    } else {
        SensitivityConfig::default().in_game_sens
    };
    let scaled = safe_val * mult;
    if scaled.is_finite() {
        scaled.max(1e-4)
    } else {
        safe_val.max(1e-4)
    }
}

fn multiplier_bounds(base: &SensitivityConfig) -> (f64, f64) {
    let base_cm = base.cm_per_360();
    if !base_cm.is_finite() || base_cm <= 0.0 {
        return (MIN_MULT, MAX_MULT);
    }
    let min_m_from_cm = base_cm / MAX_CM_PER_360;
    let max_m_from_cm = base_cm / MIN_CM_PER_360;
    let lo = min_m_from_cm.max(MIN_MULT);
    let hi = max_m_from_cm.min(MAX_MULT);
    if lo <= hi {
        (lo, hi)
    } else if max_m_from_cm < MIN_MULT {
        (MIN_MULT, MIN_MULT)
    } else {
        (MAX_MULT, MAX_MULT)
    }
}

fn clamp_multiplier(base: &SensitivityConfig, mult: f64) -> f64 {
    let safe_m = if mult.is_finite() {
        mult.clamp(MIN_MULT, MAX_MULT)
    } else {
        1.0
    };
    let (lo, hi) = multiplier_bounds(base);
    safe_m.clamp(lo, hi)
}

fn clamp_step_around(base: &SensitivityConfig, mult: f64, anchor: f64, max_log_step: f64) -> f64 {
    let safe_anchor = clamp_multiplier(base, anchor);
    let step_lo = safe_anchor * (-max_log_step).exp();
    let step_hi = safe_anchor * max_log_step.exp();
    clamp_multiplier(base, mult.clamp(step_lo, step_hi))
}

fn sanitize(v: f64) -> f64 {
    if v.is_finite() { v } else { 0.0 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scenario::{FlickErrorSummary, TrackingMetrics};
    use crate::sensitivity::GameId;

    fn make_click_result(
        acc: f64,
        kps: f64,
        overshoots: u64,
        undershoots: u64,
        mean_err: f64,
        abs_err: f64,
    ) -> (SessionStats, ScorecardMetrics) {
        let hits = (acc.round() as u64).max(1);
        let stats = SessionStats {
            hits,
            misses: 100 - hits.min(100),
            shots: 100,
            accuracy_pct: acc,
            kills_per_sec: kps,
            ..SessionStats::default()
        };
        let sc = ScorecardMetrics {
            flick_error: FlickErrorSummary {
                sample_count: 100,
                overshoots,
                undershoots,
                on_targets: 100 - (overshoots + undershoots).min(100),
                mean_error_deg: mean_err,
                mean_abs_error_deg: abs_err,
                ..FlickErrorSummary::default()
            },
            ..ScorecardMetrics::default()
        };
        (stats, sc)
    }

    fn make_track_result(otr: f64, smoothness: f64) -> (SessionStats, ScorecardMetrics) {
        let acc = (otr * 100.0).clamp(0.0, 100.0);
        let stats = SessionStats {
            hits: acc.round() as u64,
            shots: 100,
            accuracy_pct: acc,
            ..SessionStats::default()
        };
        let sc = ScorecardMetrics {
            tracking: TrackingMetrics {
                otr,
                smoothness,
                ..TrackingMetrics::default()
            },
            ..ScorecardMetrics::default()
        };
        (stats, sc)
    }

    fn simulate_trial_for_ideal(
        kind: ScenarioKind,
        m: f64,
        ideal_mult: f64,
    ) -> (SessionStats, ScorecardMetrics) {
        let dist = (m - ideal_mult).abs();
        if kind.is_tracking() {
            let otr = (0.86 - dist * 0.65).clamp(0.20, 0.96);
            let smooth = if m > ideal_mult {
                (0.84 - (m - ideal_mult) * 0.90).clamp(0.25, 0.94)
            } else {
                (0.84 - (ideal_mult - m) * 0.25).clamp(0.55, 0.92)
            };
            make_track_result(otr, smooth)
        } else {
            let acc = (93.0 - dist * 55.0).clamp(40.0, 98.0);
            let kps = (2.3 - dist * 1.4).clamp(0.8, 2.5);
            let overshoots = if m > ideal_mult { 20 } else { 4 };
            let undershoots = if m < ideal_mult { 20 } else { 4 };
            let mean_err = (m - ideal_mult) * 2.0;
            make_click_result(acc, kps, overshoots, undershoots, mean_err, dist * 3.0)
        }
    }

    #[test]
    fn config_clamps_round_duration_and_cycles_all_four_modes() {
        let base = SensitivityConfig::try_new(GameId::Cs2, 1.27, 800.0, 103.0, false).unwrap();
        let too_short = SensFinderSession::new(
            SensFinderConfig {
                round_duration_secs: 2.0,
                ..SensFinderConfig::default()
            },
            base,
        );
        assert!((too_short.config.round_duration_secs - 8.0).abs() < 1e-12);

        let too_long = SensFinderSession::new(
            SensFinderConfig {
                round_duration_secs: 90.0,
                ..SensFinderConfig::default()
            },
            base,
        );
        assert!((too_long.config.round_duration_secs - 30.0).abs() < 1e-12);

        let mut finder = SensFinderSession::new(SensFinderConfig::default(), base);
        assert_eq!(finder.phase(), SensFinderPhase::Phase1Discovery);
        for expected in FINDER_MODE_CYCLE {
            assert_eq!(finder.current_scenario_kind(), expected);
            let (s, sc) = simulate_trial_for_ideal(expected, finder.current_multiplier, 1.0);
            finder.record_trial(&s, &sc);
        }
        assert_eq!(finder.distinct_modes_tested(), 4);
        assert_eq!(
            finder
                .trials
                .iter()
                .map(|t| t.scenario_kind)
                .collect::<Vec<_>>(),
            FINDER_MODE_CYCLE
        );
    }

    fn cycle_counts(game: GameId) -> std::collections::HashMap<ScenarioKind, usize> {
        let mut counts = std::collections::HashMap::new();
        for &k in mode_cycle(game) {
            *counts.entry(k).or_insert(0) += 1;
        }
        counts
    }

    #[test]
    fn valorant_cycle_counts() {
        use ScenarioKind::*;
        let c = cycle_counts(GameId::Valorant);
        assert_eq!(mode_cycle(GameId::Valorant).len(), 20);
        assert_eq!(c[&Microshot] + c[&FarMicroWall], 9);
        assert_eq!(c[&WideWall] + c[&OneWallOneTarget], 5);
        assert_eq!(c[&Controlstrafes], 4);
        assert_eq!(c[&Turn180Flick], 2);
        assert_eq!(distinct_modes(GameId::Valorant).len(), 6);
    }

    #[test]
    fn overwatch_cycle_counts() {
        use ScenarioKind::*;
        let c = cycle_counts(GameId::Overwatch);
        assert_eq!(mode_cycle(GameId::Overwatch).len(), 20);
        assert_eq!(c[&Microshot], 3);
        assert_eq!(c[&WideSwingFlick], 5);
        assert_eq!(c[&VerticalArcFlyer] + c[&DashBlinkTarget], 6);
        assert_eq!(c[&Turn180Flick], 4);
        assert_eq!(c[&CloseSpinTracking], 2);
        assert_eq!(distinct_modes(GameId::Overwatch).len(), 6);
    }

    #[test]
    fn other_games_keep_four_modes() {
        for game in [
            GameId::Cs2,
            GameId::ApexLegends,
            GameId::Raw,
            GameId::AimLab,
        ] {
            assert_eq!(mode_cycle(game), &FINDER_MODE_CYCLE[..]);
            assert_eq!(distinct_modes(game).len(), 4);
        }
        let base = SensitivityConfig::try_new(GameId::Valorant, 0.40, 800.0, 103.0, false).unwrap();
        let finder = SensFinderSession::new(SensFinderConfig::default(), base);
        assert_eq!(finder.mode_count(), 6);
        assert_eq!(finder.current_scenario_kind(), ScenarioKind::Microshot);
    }

    #[test]
    fn phase1_never_stops_before_all_4_modes_and_gates_at_90_pct_then_prompts() {
        let base = SensitivityConfig::try_new(GameId::Cs2, 1.27, 800.0, 103.0, false).unwrap();
        let mut finder = SensFinderSession::new(SensFinderConfig::default(), base);

        // First 3 rounds cannot stop Phase 1 even with perfect scores (diversity <= 0.75 -> conf <= 75%)
        for round in 0..3 {
            let kind = finder.current_scenario_kind();
            let (s, sc) = simulate_trial_for_ideal(kind, finder.current_multiplier, 1.0);
            finder.record_trial(&s, &sc);
            assert_eq!(
                finder.phase(),
                SensFinderPhase::Phase1Discovery,
                "Phase 1 stopped early at round {}",
                round + 1
            );
            assert!(finder.confidence_pct() <= 75.0 + 1e-9);
            assert!(!finder.is_awaiting_phase1_decision());
        }

        // Advance until Phase 1 stops
        while finder.phase() == SensFinderPhase::Phase1Discovery {
            let kind = finder.current_scenario_kind();
            let (s, sc) = simulate_trial_for_ideal(kind, finder.current_multiplier, 0.85);
            finder.record_trial(&s, &sc);
        }

        assert_eq!(finder.phase(), SensFinderPhase::Phase1Prompt);
        assert!(finder.is_awaiting_phase1_decision());
        assert!(!finder.is_complete());
        assert!(finder.trials.len() >= PHASE1_MIN_ROUNDS);
        assert_eq!(finder.distinct_modes_tested(), 4);
        assert!(finder.confidence_pct() >= PHASE1_CONFIDENCE_THRESHOLD);

        // record_trial must be a strict no-op while in Phase1Prompt
        let trials_before = finder.trials.len();
        let mult_before = finder.current_multiplier;
        let (s, sc) = make_click_result(95.0, 2.5, 0, 0, 0.0, 0.2);
        finder.record_trial(&s, &sc);
        assert_eq!(finder.trials.len(), trials_before);
        assert_eq!(finder.phase(), SensFinderPhase::Phase1Prompt);
        assert!((finder.current_multiplier - mult_before).abs() < 1e-12);
    }

    #[test]
    fn finish_at_phase1_and_continue_phase2_converges_to_96_97_pct() {
        let base = SensitivityConfig::try_new(GameId::Valorant, 0.45, 800.0, 103.0, false).unwrap();

        // Branch 1: finish_at_phase1 -> Complete
        let mut f1 = SensFinderSession::new(SensFinderConfig::default(), base);
        while f1.phase() == SensFinderPhase::Phase1Discovery {
            let (s, sc) =
                simulate_trial_for_ideal(f1.current_scenario_kind(), f1.current_multiplier, 0.80);
            f1.record_trial(&s, &sc);
        }
        assert_eq!(f1.phase(), SensFinderPhase::Phase1Prompt);
        f1.finish_at_phase1();
        assert_eq!(f1.phase(), SensFinderPhase::Complete);
        assert!(f1.is_complete());

        let count_after_finish = f1.trials.len();
        let (s_extra, sc_extra) = make_click_result(99.0, 2.5, 0, 0, 0.0, 0.1);
        f1.record_trial(&s_extra, &sc_extra);
        assert_eq!(f1.trials.len(), count_after_finish);

        // Branch 2: continue_phase2 -> Phase2Refinement -> Complete at 96..=97%
        let mut f2 = SensFinderSession::new(SensFinderConfig::default(), base);
        while f2.phase() == SensFinderPhase::Phase1Discovery {
            let (s, sc) =
                simulate_trial_for_ideal(f2.current_scenario_kind(), f2.current_multiplier, 0.80);
            f2.record_trial(&s, &sc);
        }
        let phase1_trials = f2.trials.len();
        f2.continue_phase2();
        assert_eq!(f2.phase(), SensFinderPhase::Phase2Refinement);
        assert!(!f2.is_awaiting_phase1_decision());

        while !f2.is_complete() {
            let (s, sc) =
                simulate_trial_for_ideal(f2.current_scenario_kind(), f2.current_multiplier, 0.80);
            f2.record_trial(&s, &sc);
        }

        assert_eq!(f2.phase(), SensFinderPhase::Complete);
        assert!(f2.trials.len() > phase1_trials);
        let rec = f2.recommend();
        assert!(
            (PHASE2_CONFIDENCE_TARGET_MIN..=PHASE2_CONFIDENCE_TARGET_MAX)
                .contains(&rec.confidence_pct),
            "expected Phase 2 confidence in 96..=97%, got {}",
            rec.confidence_pct
        );

        // record_trial must be a strict no-op after Complete
        let final_count = f2.trials.len();
        f2.record_trial(&s_extra, &sc_extra);
        assert_eq!(f2.trials.len(), final_count);
    }

    #[test]
    fn adaptive_finder_lowers_sens_when_baseline_overshoots_and_slower_scores_higher() {
        let base = SensitivityConfig::try_new(GameId::Valorant, 0.50, 800.0, 103.0, false).unwrap();
        let mut finder = SensFinderSession::new(SensFinderConfig::default(), base);

        // Round 1 (1.0x = 0.50): overshoots heavily
        let (s1, sc1) = make_click_result(68.0, 1.4, 24, 8, 1.1, 1.6);
        finder.record_trial(&s1, &sc1);
        assert!(
            finder.current_multiplier < 1.0,
            "overshoot baseline should probe slower multiplier, got {}",
            finder.current_multiplier
        );

        while finder.phase() == SensFinderPhase::Phase1Discovery {
            let (s, sc) = simulate_trial_for_ideal(
                finder.current_scenario_kind(),
                finder.current_multiplier,
                0.72,
            );
            finder.record_trial(&s, &sc);
        }
        finder.continue_phase2();
        while !finder.is_complete() {
            let (s, sc) = simulate_trial_for_ideal(
                finder.current_scenario_kind(),
                finder.current_multiplier,
                0.72,
            );
            finder.record_trial(&s, &sc);
        }

        let rec = finder.recommend();
        assert!(rec.recommended_sens.is_finite());
        assert!(
            rec.recommended_sens < 0.43 && rec.recommended_sens > 0.28,
            "expected recommended sens near 0.36, got {}",
            rec.recommended_sens
        );
        assert!(rec.confidence_pct >= PHASE2_CONFIDENCE_TARGET_MIN);
        assert!(
            rec.range_low_sens < rec.recommended_sens && rec.recommended_sens < rec.range_high_sens
        );
    }

    #[test]
    fn adaptive_finder_raises_sens_when_baseline_undershoots_and_handles_zero_hits() {
        let base = SensitivityConfig::try_new(GameId::Valorant, 0.20, 800.0, 103.0, false).unwrap();
        let mut finder = SensFinderSession::new(SensFinderConfig::default(), base);

        // Zero-hit first trial should not NaN or panic
        let empty = SessionStats::default();
        let empty_sc = ScorecardMetrics::default();
        finder.record_trial(&empty, &empty_sc);
        assert!(finder.current_multiplier.is_finite());

        // Reset with undershoot baseline
        let mut finder2 = SensFinderSession::new(SensFinderConfig::default(), base);
        let (s1, sc1) = make_click_result(70.0, 1.1, 4, 26, -1.2, 1.7);
        finder2.record_trial(&s1, &sc1);
        assert!(
            finder2.current_multiplier > 1.0,
            "undershoot baseline should probe faster multiplier, got {}",
            finder2.current_multiplier
        );

        while finder2.phase() == SensFinderPhase::Phase1Discovery {
            let (s, sc) = simulate_trial_for_ideal(
                finder2.current_scenario_kind(),
                finder2.current_multiplier,
                1.45,
            );
            finder2.record_trial(&s, &sc);
        }

        let rec = finder2.recommend();
        assert!(rec.recommended_cm_per_360.is_finite());
        assert!(rec.recommended_sens > base.in_game_sens);
        assert!(!rec.diagnosis.is_empty());
    }

    #[test]
    fn tracking_scoring_rewards_high_otr_and_smoothness() {
        let (s_good, sc_good) = make_track_result(0.85, 0.90);
        let (fitness_good, bias_good, _, _, _) =
            evaluate_trial(&s_good, &sc_good, ScenarioKind::Spheretrack);
        assert!(fitness_good > 80.0);
        assert!(bias_good.abs() < 0.2);

        let (s_jitter, sc_jitter) = make_track_result(0.55, 0.35);
        let (fitness_jitter, bias_jitter, _, _, _) =
            evaluate_trial(&s_jitter, &sc_jitter, ScenarioKind::Spheretrack);
        assert!(fitness_jitter < fitness_good);
        assert!(
            bias_jitter > 0.15,
            "jittery tracking should have positive bias"
        );

        let (s_lag, sc_lag) = make_track_result(0.30, 0.85);
        let (_, bias_lag, _, _, _) = evaluate_trial(&s_lag, &sc_lag, ScenarioKind::Spheretrack);
        assert!(
            bias_lag < -0.15,
            "lagging smooth tracking should have negative bias"
        );
    }

    #[test]
    fn extreme_cm_per_360_clamp_boundaries_do_not_panic_and_keep_multiplier_consistent() {
        let ultra_fast =
            SensitivityConfig::try_new(GameId::Valorant, 10.0, 1600.0, 103.0, false).unwrap();
        assert!(ultra_fast.cm_per_360() < 1.25);

        for probe in [0.1, 0.25, 1.0, 2.5, f64::NAN, f64::INFINITY] {
            let clamped = clamp_multiplier(&ultra_fast, probe);
            assert!(clamped.is_finite() && clamped > 0.0);
            assert!((clamped - MIN_MULT).abs() < 1e-12);
        }

        let mut fast_finder = SensFinderSession::new(SensFinderConfig::default(), ultra_fast);
        assert!((fast_finder.current_multiplier - MIN_MULT).abs() < 1e-12);
        let (s, sc) = make_click_result(75.0, 1.5, 10, 10, 0.2, 1.0);
        fast_finder.record_trial(&s, &sc);
        assert!((fast_finder.trials[0].multiplier - MIN_MULT).abs() < 1e-12);
        assert!(
            (fast_finder.trials[0].in_game_sens / ultra_fast.in_game_sens - MIN_MULT).abs() < 1e-12
        );

        let ultra_slow =
            SensitivityConfig::try_new(GameId::Valorant, 0.02, 400.0, 103.0, false).unwrap();
        assert!(ultra_slow.cm_per_360() > 640.0);

        for probe in [0.1, 1.0, 4.0, 10.0, f64::NAN, f64::NEG_INFINITY] {
            let clamped = clamp_multiplier(&ultra_slow, probe);
            assert!(clamped.is_finite() && clamped > 0.0);
            assert!((clamped - MAX_MULT).abs() < 1e-12);
        }

        let mut slow_finder = SensFinderSession::new(SensFinderConfig::default(), ultra_slow);
        assert!((slow_finder.current_multiplier - MAX_MULT).abs() < 1e-12);
        slow_finder.current_multiplier = 1.0;
        slow_finder.record_trial(&s, &sc);
        assert!((slow_finder.trials[0].multiplier - MAX_MULT).abs() < 1e-12);
        assert!(
            (slow_finder.trials[0].in_game_sens / ultra_slow.in_game_sens - MAX_MULT).abs() < 1e-12
        );
    }

    #[test]
    fn sens_config_for_multiplier_preserves_xy_ratio_disables_randomizer_and_guards_non_finite() {
        let mut base =
            SensitivityConfig::try_new(GameId::Valorant, 0.40, 800.0, 103.0, false).unwrap();
        base.sens_x = Some(0.60);
        base.sens_y = Some(0.30);
        base.randomizer.enabled = true;

        let finder = SensFinderSession::new(SensFinderConfig::default(), base);
        let scaled = finder.sens_config_for_multiplier(0.75);
        assert!(!scaled.randomizer.enabled);
        assert!((scaled.in_game_sens - 0.30).abs() < 1e-12);
        let sx = scaled.sens_x.expect("sens_x preserved");
        let sy = scaled.sens_y.expect("sens_y preserved");
        assert!((sx - 0.45).abs() < 1e-12);
        assert!((sy - 0.225).abs() < 1e-12);
        assert!((sx / sy - 2.0).abs() < 1e-12);

        let mut bad_base = base;
        bad_base.in_game_sens = f64::NAN;
        bad_base.sens_x = Some(f64::INFINITY);
        bad_base.sens_y = Some(-5.0);
        let bad_finder = SensFinderSession::new(SensFinderConfig::default(), bad_base);
        let guarded = bad_finder.sens_config_for_multiplier(f64::NAN);
        assert!(!guarded.randomizer.enabled);
        assert!(guarded.in_game_sens.is_finite() && guarded.in_game_sens >= 1e-4);
        let gx = guarded.sens_x.expect("sens_x present");
        let gy = guarded.sens_y.expect("sens_y present");
        assert!(gx.is_finite() && gx >= 1e-4);
        assert!(gy.is_finite() && gy >= 1e-4);
    }

    #[test]
    fn empty_trials_fallback_and_boundary_adjacent_base_sens_stay_distinct() {
        let base = SensitivityConfig::try_new(GameId::Valorant, 0.35, 800.0, 103.0, false).unwrap();
        let finder = SensFinderSession::new(SensFinderConfig::default(), base);

        let empty_rec = finder.recommend();
        assert!((empty_rec.recommended_sens - base.in_game_sens).abs() < 1e-12);
        assert!((empty_rec.recommended_multiplier - 1.0).abs() < 1e-12);
        assert!((empty_rec.confidence_pct - 0.0).abs() < 1e-12);
        assert_eq!(empty_rec.aim_profile, "Untested");
        assert_eq!(empty_rec.distinct_modes_tested, 0);
        assert!(
            empty_rec.range_low_sens < empty_rec.recommended_sens
                && empty_rec.recommended_sens < empty_rec.range_high_sens
        );

        // Slow-edge boundary: Valorant 0.102 @ 800 DPI -> achievable [1.0005, 4.0]
        let slow_edge =
            SensitivityConfig::try_new(GameId::Valorant, 0.102, 800.0, 103.0, false).unwrap();
        let mut slow_finder = SensFinderSession::new(SensFinderConfig::default(), slow_edge);
        while slow_finder.phase() == SensFinderPhase::Phase1Discovery {
            let m = slow_finder.current_multiplier;
            let acc = (95.0 - m * 15.0).clamp(40.0, 95.0);
            let (s, sc) = make_click_result(acc, 1.5, 25, 2, 1.0, 1.2);
            slow_finder.record_trial(&s, &sc);
        }
        slow_finder.continue_phase2();
        while !slow_finder.is_complete() {
            let m = slow_finder.current_multiplier;
            let acc = (95.0 - m * 15.0).clamp(40.0, 95.0);
            let (s, sc) = make_click_result(acc, 1.5, 25, 2, 1.0, 1.2);
            slow_finder.record_trial(&s, &sc);
        }
        for i in 0..slow_finder.trials.len() {
            for j in (i + 1)..slow_finder.trials.len() {
                let a = slow_finder.trials[i].multiplier;
                let b = slow_finder.trials[j].multiplier;
                assert!(
                    (a - b).abs() / a.max(0.01) >= 0.024,
                    "slow-edge duplicate/too-close multipliers in rounds {} and {}: {:.4} vs {:.4}",
                    i + 1,
                    j + 1,
                    a,
                    b
                );
            }
        }

        // Fast-edge boundary: Valorant 2.5 @ 800 DPI -> achievable [0.25, 1.3061]
        let fast_edge =
            SensitivityConfig::try_new(GameId::Valorant, 2.5, 800.0, 103.0, false).unwrap();
        let mut fast_finder = SensFinderSession::new(SensFinderConfig::default(), fast_edge);
        while fast_finder.phase() == SensFinderPhase::Phase1Discovery {
            let m = fast_finder.current_multiplier;
            let acc = (65.0 + m * 20.0).clamp(40.0, 95.0);
            let (s, sc) = make_click_result(acc, 1.5, 2, 25, -1.0, 1.2);
            fast_finder.record_trial(&s, &sc);
        }
        fast_finder.continue_phase2();
        while !fast_finder.is_complete() {
            let m = fast_finder.current_multiplier;
            let acc = (65.0 + m * 20.0).clamp(40.0, 95.0);
            let (s, sc) = make_click_result(acc, 1.5, 2, 25, -1.0, 1.2);
            fast_finder.record_trial(&s, &sc);
        }
        for i in 0..fast_finder.trials.len() {
            for j in (i + 1)..fast_finder.trials.len() {
                let a = fast_finder.trials[i].multiplier;
                let b = fast_finder.trials[j].multiplier;
                assert!(
                    (a - b).abs() / a.max(0.01) >= 0.024,
                    "fast-edge duplicate/too-close multipliers in rounds {} and {}: {:.4} vs {:.4}",
                    i + 1,
                    j + 1,
                    a,
                    b
                );
            }
        }
    }

    #[test]
    fn safety_caps_force_phase_transitions_even_with_zero_hit_trials() {
        let base = SensitivityConfig::default();
        let mut finder = SensFinderSession::new(SensFinderConfig::default(), base);
        let empty = SessionStats::default();
        let empty_sc = ScorecardMetrics::default();

        for _ in 0..PHASE1_SAFETY_MAX_ROUNDS {
            finder.record_trial(&empty, &empty_sc);
        }
        assert_eq!(finder.phase(), SensFinderPhase::Phase1Prompt);
        assert_eq!(finder.trials.len(), PHASE1_SAFETY_MAX_ROUNDS);

        finder.continue_phase2();
        assert_eq!(finder.phase(), SensFinderPhase::Phase2Refinement);
        for _ in PHASE1_SAFETY_MAX_ROUNDS..TOTAL_SAFETY_MAX_ROUNDS {
            finder.record_trial(&empty, &empty_sc);
        }
        assert_eq!(finder.phase(), SensFinderPhase::Complete);
        assert_eq!(finder.trials.len(), TOTAL_SAFETY_MAX_ROUNDS);
    }

    #[test]
    fn cholesky_banachiewicz_solves_spd_linear_system() {
        let mut mat = [0.0_f64; MAX_N * MAX_N];
        // 3x3 SPD: [[4, 12, -16], [12, 37, -43], [-16, -43, 98]]
        let vals = [4.0, 12.0, -16.0, 12.0, 37.0, -43.0, -16.0, -43.0, 98.0];
        mat[..9].copy_from_slice(&vals);
        assert!(cholesky_banachiewicz(&mut mat, 3));
        let rhs = [1.0, 2.0, 3.0];
        let mut out = [0.0_f64; 3];
        solve_cholesky_rhs(&mat, 3, &rhs, &mut out);
        // Check A * out == rhs
        for r in 0..3 {
            let dot = vals[r * 3] * out[0] + vals[r * 3 + 1] * out[1] + vals[r * 3 + 2] * out[2];
            assert!((dot - rhs[r]).abs() < 1e-9, "row {r}: {dot} vs {}", rhs[r]);
        }
    }

    #[test]
    fn h4_kalman_gp_converges_for_wrist_hybrid_and_arm_without_downward_collapse() {
        // Start everyone from Hybrid 35 cm/360 (Valorant 0.4664 @ 800 DPI)
        let base =
            SensitivityConfig::try_new(GameId::Valorant, 0.4664, 800.0, 103.0, false).unwrap();

        let simulate_cm = |kind: ScenarioKind,
                           cur_cm: f64,
                           target_cm: f64|
         -> (SessionStats, ScorecardMetrics, KinematicInsights) {
            let u_cur = cur_cm.ln();
            let u_opt = target_cm.ln();
            let du = u_cur - u_opt; // < 0 => too fast (High-Sens); > 0 => too slow (Low-Sens)
            let dist = du.abs();

            let mut ki = KinematicInsights::new();
            if du < -0.05 {
                // High-Sens signature: overshoot, >= 3 submovements, tremor
                ki.overshoot_deg = (dist * 3.2).clamp(0.1, 3.5);
                ki.submovements_per_flick = 3.0 + (dist * 3.0).min(2.5);
                ki.tremor_rms = 2.0 + dist * 6.0;
            } else if du > 0.05 {
                // Low-Sens signature: lag, clutch resets
                ki.tracking_lag_ms = 90.0 + dist * 160.0;
                ki.clutch_resets = if dist > 0.15 { 2 } else { 1 };
                ki.submovements_per_flick = 1.5;
            } else {
                ki.submovements_per_flick = 1.2;
            }

            if kind.is_tracking() {
                let otr = (0.88 - dist * 0.55).clamp(0.20, 0.96);
                let smooth = if du < 0.0 {
                    (0.86 - dist * 0.85).clamp(0.25, 0.94)
                } else {
                    (0.86 - dist * 0.25).clamp(0.55, 0.92)
                };
                let (s, sc) = make_track_result(otr, smooth);
                (s, sc, ki)
            } else {
                let acc = (94.0 - dist * 50.0).clamp(40.0, 98.0);
                let kps = (2.3 - dist * 1.2).clamp(0.8, 2.5);
                let overshoots = if du < -0.05 { 24 } else { 3 };
                let undershoots = if du > 0.05 { 24 } else { 3 };
                let mean_err = -du * 2.5;
                let (mut s, mut sc) =
                    make_click_result(acc, kps, overshoots, undershoots, mean_err, dist * 3.0);
                if du > 0.05 {
                    sc.flick_error.mean_shot_time_ms = 480.0 + dist * 300.0;
                } else {
                    sc.flick_error.mean_shot_time_ms = 310.0;
                }
                s.elapsed_secs = 12.0;
                (s, sc, ki)
            }
        };

        for (label, target_cm) in [("Wrist", 22.0_f64), ("Hybrid", 35.0_f64), ("Arm", 54.0_f64)] {
            let mut finder = SensFinderSession::new(SensFinderConfig::default(), base);
            while finder.phase() == SensFinderPhase::Phase1Discovery {
                let cur_cm = finder.current_sens_config().cm_per_360();
                let (s, sc, ki) = simulate_cm(finder.current_scenario_kind(), cur_cm, target_cm);
                finder.record_trial_with_insights(&s, &sc, Some(&ki));
            }
            finder.continue_phase2();
            while !finder.is_complete() {
                let cur_cm = finder.current_sens_config().cm_per_360();
                let (s, sc, ki) = simulate_cm(finder.current_scenario_kind(), cur_cm, target_cm);
                finder.record_trial_with_insights(&s, &sc, Some(&ki));
            }

            let rec = finder.recommend();
            let rel_err = (rec.recommended_cm_per_360 - target_cm).abs() / target_cm;
            assert!(
                rel_err <= 0.16,
                "{label} (~{target_cm} cm/360) converged to {:.2} cm/360 (rel_err={:.3})",
                rec.recommended_cm_per_360,
                rel_err
            );
            // Zero downward collapse (recommended cm/360 must stay well above min bound)
            assert!(
                rec.recommended_cm_per_360 >= 15.0,
                "{label} collapsed downward to {:.2} cm/360",
                rec.recommended_cm_per_360
            );
        }
    }

    #[test]
    fn turn_rounds_score_faster_kills_higher() {
        for kind in [ScenarioKind::Turn180Flick, ScenarioKind::WideSwingFlick] {
            let (mut fast, sc) = make_click_result(70.0, 1.0, 4, 4, 0.0, 1.0);
            let mut slow = fast;
            fast.time_per_kill_ms = 600.0;
            slow.time_per_kill_ms = 1500.0;
            let (f_fast, ..) = evaluate_trial(&fast, &sc, kind);
            let (f_slow, ..) = evaluate_trial(&slow, &sc, kind);
            assert!(f_fast > f_slow, "{kind:?}: {f_fast} <= {f_slow}");
            let expected = 70.0 * 0.42 + 58.0 * (-0.3_f64).exp();
            assert!((f_fast - expected).abs() < 1e-9);
            fast.time_per_kill_ms = 0.0;
            assert_eq!(evaluate_trial(&fast, &sc, kind).0, 0.0);
        }
    }

    #[test]
    fn random_sign_player_stays_below_phase1_threshold() {
        let base = SensitivityConfig::try_new(GameId::Valorant, 0.40, 800.0, 103.0, false).unwrap();
        let mut finder = SensFinderSession::new(SensFinderConfig::default(), base);

        for round in 0..PHASE1_SAFETY_MAX_ROUNDS {
            let sign = if round % 2 == 0 { 1.0 } else { -1.0 };
            let (s, sc) = if finder.current_scenario_kind().is_tracking() {
                let smooth = if sign > 0.0 { 0.38 } else { 0.85 };
                let otr = if sign > 0.0 { 0.55 } else { 0.35 };
                make_track_result(otr, smooth)
            } else {
                let overshoots = if sign > 0.0 { 28 } else { 4 };
                let undershoots = if sign < 0.0 { 28 } else { 4 };
                make_click_result(68.0, 1.4, overshoots, undershoots, sign * 1.4, 1.8)
            };
            finder.record_trial(&s, &sc);
            assert!(
                finder.confidence_pct() < PHASE1_CONFIDENCE_THRESHOLD,
                "random-sign player reached {:.1}% >= {}% at round {}",
                finder.confidence_pct(),
                PHASE1_CONFIDENCE_THRESHOLD,
                round + 1
            );
            if round + 1 < PHASE1_SAFETY_MAX_ROUNDS {
                assert_eq!(
                    finder.phase(),
                    SensFinderPhase::Phase1Discovery,
                    "Phase 1 stopped early on inconsistent data at round {}",
                    round + 1
                );
            }
        }
        // Phase 1 only hits Prompt via safety cap, still with low confidence.
        assert_eq!(finder.phase(), SensFinderPhase::Phase1Prompt);
        assert!(finder.confidence_pct() < PHASE1_CONFIDENCE_THRESHOLD);
    }

    #[test]
    fn probes_never_jump_to_grid_edges_or_exceed_fixed_step() {
        let base = SensitivityConfig::try_new(GameId::Valorant, 0.40, 800.0, 103.0, false).unwrap();
        let max_step = 0.35_f64;

        for ideal_mult in [0.65_f64, 1.0, 1.45] {
            let mut finder = SensFinderSession::new(SensFinderConfig::default(), base);
            for round in 0..TOTAL_SAFETY_MAX_ROUNDS {
                if finder.phase() == SensFinderPhase::Phase1Prompt {
                    finder.continue_phase2();
                }
                if finder.is_complete() {
                    break;
                }
                let est_before = finder.recommend().recommended_multiplier;
                let probe = finder.current_multiplier;
                if round >= 1 {
                    let log_step = (probe / est_before).ln().abs();
                    assert!(
                        log_step <= max_step + 1e-6,
                        "ideal={ideal_mult} round {}: probe {probe:.3}x moved log_step={log_step:.3} > {max_step} from est={est_before:.3}x",
                        round + 1
                    );
                }
                if (1..=3).contains(&round) {
                    assert!(
                        probe > MIN_MULT + 0.05 && probe < MAX_MULT - 0.5,
                        "ideal={ideal_mult} round {}: probe {probe:.3}x jumped near grid edge [{MIN_MULT}, {MAX_MULT}]",
                        round + 1
                    );
                }
                let (s, sc) =
                    simulate_trial_for_ideal(finder.current_scenario_kind(), probe, ideal_mult);
                finder.record_trial(&s, &sc);
            }
        }
    }

    #[test]
    fn perfect_tracking_produces_zero_bias() {
        let (s, sc) = make_track_result(0.95, 1.0);
        let (fitness, bias, _, _, _) = evaluate_trial(&s, &sc, ScenarioKind::Spheretrack);
        assert!(fitness > 90.0);
        assert!(
            bias.abs() < 0.02,
            "perfect tracking bias should be ~0, got {bias:.4}"
        );
    }

    #[test]
    fn recommend_delta_text_compares_against_baseline_trial_multiplier() {
        // Ultra-fast base clamps trial[0].multiplier to MIN_MULT (0.25), not 1.0.
        let ultra_fast =
            SensitivityConfig::try_new(GameId::Valorant, 10.0, 1600.0, 103.0, false).unwrap();
        let mut finder = SensFinderSession::new(SensFinderConfig::default(), ultra_fast);
        let (s, sc) = make_click_result(85.0, 2.0, 5, 5, 0.0, 0.5);
        finder.record_trial(&s, &sc);
        let rec = finder.recommend();
        assert!(
            rec.diagnosis.contains("matches your baseline closely"),
            "expected baseline match when rec_mult == trials[0].multiplier ({:.3}), got: {}",
            finder.trials[0].multiplier,
            rec.diagnosis
        );
    }

    #[test]
    fn finder_bounds_respect_sens_x() {
        let mut cfg =
            SensitivityConfig::try_new(GameId::Valorant, 0.35, 800.0, 103.0, false).unwrap();
        cfg.sens_x = Some(0.70);
        cfg.sens_y = Some(0.35);
        let expected_cm = cfg.cm_per_360_x();
        assert!((safe_base_cm(&cfg) - expected_cm).abs() < 1e-9);
        let (lo, _) = multiplier_bounds(&cfg);
        let expected_lo = (expected_cm / MAX_CM_PER_360).max(MIN_MULT);
        assert!((lo - expected_lo).abs() < 1e-9);
    }

    fn fixed_trial(kind: ScenarioKind, mult: f64, fitness: f64, bias: f64) -> SensTrialResult {
        SensTrialResult {
            round_index: 0,
            scenario_kind: kind,
            multiplier: mult,
            in_game_sens: 0.0,
            cm_per_360: 0.0,
            accuracy_pct: 0.0,
            hits: 0,
            shots: 0,
            kills_per_sec: 0.0,
            mean_abs_error_deg: 0.0,
            mean_error_deg: 0.0,
            overshoot_ratio: 0.0,
            undershoot_ratio: 0.0,
            tracking_otr: 0.0,
            tracking_smoothness: 0.0,
            bias,
            fitness_score: fitness,
            weight: 1.0,
        }
    }

    #[test]
    fn hard_map_does_not_look_like_bad_sens() {
        // Map B is tried at faster multipliers than map A, so without the per-map
        // correction its constant 30-point penalty would read as "faster is worse".
        let rec_cm = |offset: f64| {
            let mut f =
                SensFinderSession::new(SensFinderConfig::default(), SensitivityConfig::default());
            let score = |m: f64| 85.0 - 60.0 * (m / 1.1_f64).ln().powi(2);
            for (a, b) in [(0.6, 1.3), (0.75, 1.6), (0.9, 2.0)] {
                f.trials
                    .push(fixed_trial(ScenarioKind::Microshot, a, score(a), 0.0));
                f.trials.push(fixed_trial(
                    ScenarioKind::Turn180Flick,
                    b,
                    score(b) - offset,
                    0.0,
                ));
            }
            f.recommend().recommended_cm_per_360
        };
        let (plain, hard) = (rec_cm(0.0), rec_cm(30.0));
        assert!(
            (hard / plain - 1.0).abs() < 0.02,
            "offset map moved the recommendation: {plain:.2} -> {hard:.2} cm/360"
        );
        // The Kalman prior dominates the score term, so even without the correction the
        // shift is only ~1%; the tight bound is what fails if the correction is removed.
        assert!(
            (hard / plain - 1.0).abs() < 0.001,
            "{plain:.3} vs {hard:.3}"
        );
    }

    #[test]
    fn small_pad_raises_sensitivity() {
        // Valorant 0.272 at 800 DPI is ~60 cm/360; the rounds peak at that sens.
        let base =
            SensitivityConfig::try_new(GameId::Valorant, 0.272, 800.0, 103.0, false).unwrap();
        let rec_cm = |pad: f64| {
            let cfg = SensFinderConfig {
                mousepad_cm: pad,
                ..SensFinderConfig::default()
            };
            let mut f = SensFinderSession::new(cfg, base);
            let kinds = [ScenarioKind::Microshot, ScenarioKind::WideWall];
            for (i, m) in [0.85_f64, 1.0, 1.15, 0.9, 1.1, 1.0].into_iter().enumerate() {
                let score = 85.0 - 60.0 * m.ln().powi(2);
                let bias = (m.ln() * 1.5).clamp(-1.0, 1.0);
                f.trials.push(fixed_trial(kinds[i % 2], m, score, bias));
            }
            f.recommend().recommended_cm_per_360
        };
        let (raw, small) = (rec_cm(0.0), rec_cm(20.0));
        assert!((raw - 60.0).abs() < 6.0, "raw result {raw:.1} cm/360");
        assert!(
            small <= raw * 0.95,
            "20 cm pad: {small:.1} vs {raw:.1} cm/360"
        );
    }
}
