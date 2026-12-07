//! Adaptive two-phase AI sensitivity calibration engine using multi-mode
//! rotation, flick/tracking kinematics, and a Bayesian log-multiplier grid posterior.

use crate::scenario::{ScenarioKind, ScorecardMetrics, SessionStats};
use crate::sensitivity::SensitivityConfig;
use serde::{Deserialize, Serialize};

const MIN_MULT: f64 = 0.25;
const MAX_MULT: f64 = 4.0;
const MIN_CM_PER_360: f64 = 5.0;
const MAX_CM_PER_360: f64 = 160.0;
const GRID_N: usize = 81;

pub const FINDER_MODE_CYCLE: [ScenarioKind; 4] = [
    ScenarioKind::OneWallOneTarget,
    ScenarioKind::Microshot,
    ScenarioKind::Spheretrack,
    ScenarioKind::Switchtrack,
];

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
}

impl Default for SensFinderConfig {
    fn default() -> Self {
        Self {
            round_duration_secs: 12.0,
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
        let first_kind = FINDER_MODE_CYCLE[0];
        Self {
            config,
            base_sens_cfg,
            trials: Vec::with_capacity(PHASE1_SAFETY_MAX_ROUNDS),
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
        FINDER_MODE_CYCLE[self.current_round % FINDER_MODE_CYCLE.len()]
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
        let mut seen = [false; FINDER_MODE_CYCLE.len()];
        for t in &self.trials {
            for (idx, &kind) in FINDER_MODE_CYCLE.iter().enumerate() {
                if t.scenario_kind == kind {
                    seen[idx] = true;
                }
            }
        }
        seen.into_iter().filter(|&b| b).count()
    }

    pub fn confidence_pct(&self) -> f64 {
        if self.trials.is_empty() {
            return 0.0;
        }
        self.compute_posterior().confidence_pct
    }

    pub fn record_trial(&mut self, stats: &SessionStats, scorecard: &ScorecardMetrics) {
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
            evaluate_trial(stats, scorecard, scenario_kind.is_tracking());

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
                    && posterior.distinct_modes >= FINDER_MODE_CYCLE.len()
                    && (posterior.confidence_pct >= PHASE1_CONFIDENCE_THRESHOLD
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
            };
        }

        if (hi - lo).abs() <= 1e-12 {
            let diversity =
                (distinct_modes as f64 / FINDER_MODE_CYCLE.len() as f64).clamp(0.25, 1.0);
            let sample_evidence = 1.0 - (-0.48 * self.trials.len() as f64).exp();
            let confidence_pct = (100.0 * diversity * (0.68 + 0.32 * sample_evidence))
                .clamp(15.0, PHASE2_CONFIDENCE_TARGET_MAX);
            return PosteriorSummary {
                rec_mult: lo,
                sigma_post: 0.0,
                confidence_pct,
                distinct_modes,
            };
        }

        let ln_lo = lo.ln();
        let ln_hi = hi.ln();
        let best_fitness = self
            .trials
            .iter()
            .map(|t| t.fitness_score)
            .fold(0.0_f64, f64::max);

        let mut grid_ln = [0.0_f64; GRID_N];
        let mut p = [1.0 / GRID_N as f64; GRID_N];
        for (k, slot) in grid_ln.iter_mut().enumerate() {
            *slot = ln_lo + (k as f64 / (GRID_N - 1) as f64) * (ln_hi - ln_lo);
        }

        for t in &self.trials {
            let m_t = clamp_multiplier(&self.base_sens_cfg, t.multiplier);
            let m_implied = clamp_multiplier(&self.base_sens_cfg, m_t * (-0.34 * t.bias).exp());
            let ln_m_t = m_t.ln();
            let ln_m_implied = m_implied.ln();
            let sigma_obs = (0.22 / t.weight.max(0.05).sqrt()).clamp(0.16, 0.75);
            let score_gap = ((best_fitness - t.fitness_score) / 25.0).max(0.0);

            for k in 0..GRID_N {
                let d_like = (grid_ln[k] - ln_m_implied) / sigma_obs;
                let likelihood = (-0.5 * d_like * d_like).exp();
                let d_pen = (grid_ln[k] - ln_m_t) / 0.14;
                let penalty = (-0.30 * score_gap * (-d_pen * d_pen).exp()).exp();
                p[k] *= likelihood * penalty;
            }

            let sum_p: f64 = p.iter().sum();
            if sum_p > 0.0 && sum_p.is_finite() {
                for val in &mut p {
                    *val /= sum_p;
                }
            } else {
                p.fill(1.0 / GRID_N as f64);
            }
        }

        let mu: f64 = grid_ln.iter().zip(p.iter()).map(|(x, w)| x * w).sum();
        let rec_mult = clamp_multiplier(&self.base_sens_cfg, mu.exp());
        let var: f64 = grid_ln
            .iter()
            .zip(p.iter())
            .map(|(x, w)| {
                let d = x - mu;
                w * d * d
            })
            .sum();
        let sigma_post = var.max(0.0).sqrt();

        let diversity = (distinct_modes as f64 / FINDER_MODE_CYCLE.len() as f64).clamp(0.25, 1.0);
        let concentration = (1.0 - (sigma_post / 0.36).powi(2)).clamp(0.0, 1.0);
        let sample_evidence = 1.0 - (-0.48 * self.trials.len() as f64).exp();
        let confidence_pct = (100.0 * diversity * (0.68 * concentration + 0.32 * sample_evidence))
            .clamp(15.0, PHASE2_CONFIDENCE_TARGET_MAX);

        PosteriorSummary {
            rec_mult,
            sigma_post,
            confidence_pct,
            distinct_modes,
        }
    }

    fn choose_next_multiplier(&self, posterior: PosteriorSummary) -> (f64, String) {
        let prev = self.trials.last().expect("trials non-empty");
        let rec_mult = posterior.rec_mult;
        let sigma = posterior.sigma_post.max(0.05);

        let slower = rec_mult * (-0.85 * sigma).exp();
        let faster = rec_mult * (0.85 * sigma).exp();
        let tight_slower = rec_mult * (-0.45 * sigma).exp();
        let tight_faster = rec_mult * (0.45 * sigma).exp();

        let min_rel_sep = if self.phase == SensFinderPhase::Phase2Refinement {
            0.025
        } else {
            0.045
        };

        let candidates: [f64; 5] =
            if self.phase == SensFinderPhase::Phase1Discovery && self.trials.len() == 1 {
                if prev.bias > 0.12 {
                    [
                        prev.multiplier * 0.72,
                        slower,
                        tight_slower,
                        faster,
                        rec_mult,
                    ]
                } else if prev.bias < -0.12 {
                    [
                        prev.multiplier * 1.35,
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
                }
            } else if prev.bias > 0.05 {
                [slower, rec_mult, tight_slower, faster, tight_faster]
            } else if prev.bias < -0.05 {
                [faster, rec_mult, tight_faster, slower, tight_slower]
            } else if self.current_round.is_multiple_of(2) {
                [slower, faster, rec_mult, tight_slower, tight_faster]
            } else {
                [faster, slower, rec_mult, tight_faster, tight_slower]
            };

        let next_mult = self.pick_distinct_candidate(&candidates, rec_mult, min_rel_sep);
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

        let offsets = [0.94, 1.06, 0.90, 1.11, 0.82, 1.22, 0.72, 1.38];
        for factor in offsets {
            let probe = clamp_multiplier(&self.base_sens_cfg, anchor * factor);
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

        let delta_pct = (rec_mult - 1.0) * 100.0;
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

fn evaluate_trial(
    stats: &SessionStats,
    scorecard: &ScorecardMetrics,
    is_tracking: bool,
) -> (f64, f64, f64, f64, f64) {
    if is_tracking {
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
        } else {
            (0.62 - smooth) * 0.35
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
    let speed_pts = 30.0 * (1.0 - (-kps / 2.2).exp());
    let precision_pts = 28.0 * (-mean_abs_err / 3.5).exp();
    let fitness = (acc_pts + speed_pts + precision_pts).clamp(0.0, 100.0);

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
        let base = SensitivityConfig::default();
        let too_short = SensFinderSession::new(
            SensFinderConfig {
                round_duration_secs: 2.0,
            },
            base,
        );
        assert!((too_short.config.round_duration_secs - 8.0).abs() < 1e-12);

        let too_long = SensFinderSession::new(
            SensFinderConfig {
                round_duration_secs: 90.0,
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

    #[test]
    fn phase1_never_stops_before_all_4_modes_and_gates_at_90_pct_then_prompts() {
        let base = SensitivityConfig::try_new(GameId::Valorant, 0.40, 800.0, 103.0, false).unwrap();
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
        let (fitness_good, bias_good, _, _, _) = evaluate_trial(&s_good, &sc_good, true);
        assert!(fitness_good > 80.0);
        assert!(bias_good.abs() < 0.2);

        let (s_jitter, sc_jitter) = make_track_result(0.55, 0.35);
        let (fitness_jitter, bias_jitter, _, _, _) = evaluate_trial(&s_jitter, &sc_jitter, true);
        assert!(fitness_jitter < fitness_good);
        assert!(
            bias_jitter > 0.15,
            "jittery tracking should have positive bias"
        );

        let (s_lag, sc_lag) = make_track_result(0.30, 0.85);
        let (_, bias_lag, _, _, _) = evaluate_trial(&s_lag, &sc_lag, true);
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
}
