//! Clean-room benchmark scoring for Voltaic Season 5 and Aimlabs Official Benchmarks Season 2.

use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Voltaic Season 5
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum VoltaicTier {
    Iron,
    Bronze,
    Silver,
    Gold,
    Platinum,
    Diamond,
    Jade,
    Master,
    Grandmaster,
    Nova,
    Astra,
    Celestial,
}

impl VoltaicTier {
    pub const ALL: [VoltaicTier; 12] = [
        Self::Iron,
        Self::Bronze,
        Self::Silver,
        Self::Gold,
        Self::Platinum,
        Self::Diamond,
        Self::Jade,
        Self::Master,
        Self::Grandmaster,
        Self::Nova,
        Self::Astra,
        Self::Celestial,
    ];

    pub const fn energy_threshold(self) -> f64 {
        match self {
            Self::Iron => 100.0,
            Self::Bronze => 200.0,
            Self::Silver => 300.0,
            Self::Gold => 400.0,
            Self::Platinum => 500.0,
            Self::Diamond => 600.0,
            Self::Jade => 700.0,
            Self::Master => 800.0,
            Self::Grandmaster => 900.0,
            Self::Nova => 1000.0,
            Self::Astra => 1100.0,
            Self::Celestial => 1200.0,
        }
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Iron => "Iron",
            Self::Bronze => "Bronze",
            Self::Silver => "Silver",
            Self::Gold => "Gold",
            Self::Platinum => "Platinum",
            Self::Diamond => "Diamond",
            Self::Jade => "Jade",
            Self::Master => "Master",
            Self::Grandmaster => "Grandmaster",
            Self::Nova => "Nova",
            Self::Astra => "Astra",
            Self::Celestial => "Celestial",
        }
    }

    pub fn from_energy(energy: f64) -> Option<Self> {
        if !energy.is_finite() || energy < 100.0 {
            return None;
        }
        let mut best = None;
        for tier in Self::ALL {
            if energy + 1e-9 >= tier.energy_threshold() {
                best = Some(tier);
            }
        }
        best
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VoltaicDifficulty {
    Novice,
    Intermediate,
    Advanced,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VoltaicCategory {
    Clicking,
    Tracking,
    Switching,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VoltaicSubcategory {
    Dynamic,
    Static,
    Linear,
    Precise,
    Reactive,
    Control,
    Speed,
    Evasive,
    Stability,
}

impl VoltaicSubcategory {
    pub const ALL: [VoltaicSubcategory; 9] = [
        Self::Dynamic,
        Self::Static,
        Self::Linear,
        Self::Precise,
        Self::Reactive,
        Self::Control,
        Self::Speed,
        Self::Evasive,
        Self::Stability,
    ];

    pub const fn category(self) -> VoltaicCategory {
        match self {
            Self::Dynamic | Self::Static | Self::Linear => VoltaicCategory::Clicking,
            Self::Precise | Self::Reactive | Self::Control => VoltaicCategory::Tracking,
            Self::Speed | Self::Evasive | Self::Stability => VoltaicCategory::Switching,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VoltaicScenarioEntry {
    pub difficulty: VoltaicDifficulty,
    pub category: VoltaicCategory,
    pub subcategory: VoltaicSubcategory,
    pub slot_index: usize,
    pub name: &'static str,
}

const VOLTAIC_SCENARIO_PAIRS: [(VoltaicSubcategory, [&str; 2]); 9] = [
    (VoltaicSubcategory::Dynamic, ["Pasu", "Bounceshot"]),
    (VoltaicSubcategory::Static, ["1w3ts", "ww5t"]),
    (VoltaicSubcategory::Linear, ["Floating Heads", "Frogtagon"]),
    (VoltaicSubcategory::Precise, ["Smoothbot", "PreciseOrb"]),
    (VoltaicSubcategory::Reactive, ["Plaza", "Air"]),
    (
        VoltaicSubcategory::Control,
        ["Controlsphere", "Snake Track"],
    ),
    (VoltaicSubcategory::Speed, ["DotTS", "PatTS"]),
    (VoltaicSubcategory::Evasive, ["EvasiveTS", "KinTS"]),
    (VoltaicSubcategory::Stability, ["ControlTS", "DriftTS"]),
];

/// Returns the 18 scenarios (3 categories x 9 subcategories x 2 scenarios) for a Voltaic S5 difficulty.
pub fn voltaic_s5_scenarios(difficulty: VoltaicDifficulty) -> Vec<VoltaicScenarioEntry> {
    let mut out = Vec::with_capacity(18);
    for (subcat, names) in VOLTAIC_SCENARIO_PAIRS {
        for (slot_index, &name) in names.iter().enumerate() {
            out.push(VoltaicScenarioEntry {
                difficulty,
                category: subcat.category(),
                subcategory: subcat,
                slot_index,
                name,
            });
        }
    }
    out
}

/// Converts a raw scenario score to Voltaic energy (`100..=1200+`) via piecewise-linear interpolation.
pub fn score_to_voltaic_energy(score: f64, thresholds: &[f64; 12]) -> f64 {
    if !score.is_finite() || score <= 0.0 {
        return 0.0;
    }
    let t0 = thresholds[0];
    if score < t0 {
        return if t0 > 0.0 { 100.0 * (score / t0) } else { 0.0 };
    }
    for i in 0..11 {
        let lo = thresholds[i];
        let hi = thresholds[i + 1];
        if score <= hi {
            let span = (hi - lo).max(1e-9);
            let e_lo = ((i + 1) as f64) * 100.0;
            return e_lo + 100.0 * ((score - lo) / span);
        }
    }
    let span = (thresholds[11] - thresholds[10]).max(1e-9);
    1200.0 + 100.0 * ((score - thresholds[11]) / span)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VoltaicEvaluation {
    /// Max energy per subcategory across its 2 scenarios.
    pub subcategory_energies: [f64; 9],
    /// Harmonic mean `E_overall = 9.0 / sum(1.0 / max(E_i, 1.0))`.
    pub overall_energy: f64,
    pub rank: Option<VoltaicTier>,
    /// Highest tier achieved across ALL 9 subcategories.
    pub complete_rank: Option<VoltaicTier>,
    pub is_complete: bool,
}

/// Evaluates Voltaic S5 rank using 9x2 scenario energies.
pub fn evaluate_voltaic_s5(scenario_energies: &[[f64; 2]; 9]) -> VoltaicEvaluation {
    let mut subcategory_energies = [0.0_f64; 9];
    let mut inv_sum = 0.0_f64;
    for i in 0..9 {
        let e0 = if scenario_energies[i][0].is_finite() {
            scenario_energies[i][0].max(0.0)
        } else {
            0.0
        };
        let e1 = if scenario_energies[i][1].is_finite() {
            scenario_energies[i][1].max(0.0)
        } else {
            0.0
        };
        let max_e = e0.max(e1);
        subcategory_energies[i] = max_e;
        inv_sum += 1.0 / max_e.max(1.0);
    }

    let overall_energy = 9.0 / inv_sum;
    let rank = VoltaicTier::from_energy(overall_energy);

    let min_subcat = subcategory_energies
        .iter()
        .copied()
        .fold(f64::INFINITY, f64::min);
    let complete_rank = VoltaicTier::from_energy(min_subcat);
    let is_complete = rank.is_some() && complete_rank == rank;

    VoltaicEvaluation {
        subcategory_energies,
        overall_energy,
        rank,
        complete_rank,
        is_complete,
    }
}

pub fn evaluate_voltaic_s5_from_scores(
    scenario_scores: &[[f64; 2]; 9],
    thresholds: &[[[f64; 12]; 2]; 9],
) -> VoltaicEvaluation {
    let mut energies = [[0.0_f64; 2]; 9];
    for i in 0..9 {
        energies[i][0] = score_to_voltaic_energy(scenario_scores[i][0], &thresholds[i][0]);
        energies[i][1] = score_to_voltaic_energy(scenario_scores[i][1], &thresholds[i][1]);
    }
    evaluate_voltaic_s5(&energies)
}

// ---------------------------------------------------------------------------
// Aimlabs Official Benchmarks Season 2
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AimlabsDifficulty {
    Entry,
    Intermediate,
    Elite,
}

impl AimlabsDifficulty {
    pub const fn rank_span_label(self) -> &'static str {
        match self {
            Self::Entry => "Iron->Platinum",
            Self::Intermediate => "Topaz->Diamond",
            Self::Elite => "Master->Zenith",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AimlabsCategory {
    Tap,
    Track,
    Switch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum AimlabsSubTier {
    SubTier1,
    SubTier2,
    SubTier3,
    SubTier4,
    Complete,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AimlabsTaskSpec {
    pub category: AimlabsCategory,
    pub name: &'static str,
}

pub const AIMLABS_S2_TASKS: [AimlabsTaskSpec; 24] = [
    // Tap (8)
    AimlabsTaskSpec {
        category: AimlabsCategory::Tap,
        name: "Dualflick",
    },
    AimlabsTaskSpec {
        category: AimlabsCategory::Tap,
        name: "Depthflick",
    },
    AimlabsTaskSpec {
        category: AimlabsCategory::Tap,
        name: "Microflick",
    },
    AimlabsTaskSpec {
        category: AimlabsCategory::Tap,
        name: "Vertflick",
    },
    AimlabsTaskSpec {
        category: AimlabsCategory::Tap,
        name: "Reflexflick",
    },
    AimlabsTaskSpec {
        category: AimlabsCategory::Tap,
        name: "Pulseflick",
    },
    AimlabsTaskSpec {
        category: AimlabsCategory::Tap,
        name: "Gravflick",
    },
    AimlabsTaskSpec {
        category: AimlabsCategory::Tap,
        name: "Strafeflick",
    },
    // Track (8)
    AimlabsTaskSpec {
        category: AimlabsCategory::Track,
        name: "Swirltrack",
    },
    AimlabsTaskSpec {
        category: AimlabsCategory::Track,
        name: "Lasertrack",
    },
    AimlabsTaskSpec {
        category: AimlabsCategory::Track,
        name: "Dashtrack",
    },
    AimlabsTaskSpec {
        category: AimlabsCategory::Track,
        name: "Arenatrack",
    },
    AimlabsTaskSpec {
        category: AimlabsCategory::Track,
        name: "Hovertrack",
    },
    AimlabsTaskSpec {
        category: AimlabsCategory::Track,
        name: "Strafetrack",
    },
    AimlabsTaskSpec {
        category: AimlabsCategory::Track,
        name: "Gravtrack",
    },
    AimlabsTaskSpec {
        category: AimlabsCategory::Track,
        name: "Lifttrack",
    },
    // Switch (8)
    AimlabsTaskSpec {
        category: AimlabsCategory::Switch,
        name: "Longswitch",
    },
    AimlabsTaskSpec {
        category: AimlabsCategory::Switch,
        name: "Headswitch",
    },
    AimlabsTaskSpec {
        category: AimlabsCategory::Switch,
        name: "Gravswitch",
    },
    AimlabsTaskSpec {
        category: AimlabsCategory::Switch,
        name: "Strafeswitch",
    },
    AimlabsTaskSpec {
        category: AimlabsCategory::Switch,
        name: "Wideswitch",
    },
    AimlabsTaskSpec {
        category: AimlabsCategory::Switch,
        name: "Centerswitch",
    },
    AimlabsTaskSpec {
        category: AimlabsCategory::Switch,
        name: "Microswitch",
    },
    AimlabsTaskSpec {
        category: AimlabsCategory::Switch,
        name: "Vertswitch",
    },
];

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AimlabsS2Evaluation {
    pub difficulty: AimlabsDifficulty,
    /// Top recorded score per task slot (`AIMLABS_S2_TASKS` order).
    pub top_scores: [f64; 24],
    /// Sub-tier progress per task in `[0.0, 4.0+]` (4.0 = SubTier4 threshold).
    pub task_points: [f64; 24],
    pub mean_points: f64,
    pub sub_tier: Option<AimlabsSubTier>,
}

fn score_to_subtier_points(score: f64, thresholds: &[f64; 4]) -> f64 {
    if !score.is_finite() || score <= 0.0 {
        return 0.0;
    }
    if score < thresholds[0] {
        return if thresholds[0] > 0.0 {
            score / thresholds[0]
        } else {
            0.0
        };
    }
    for i in 0..3 {
        if score <= thresholds[i + 1] {
            let span = (thresholds[i + 1] - thresholds[i]).max(1e-9);
            return ((i + 1) as f64) + (score - thresholds[i]) / span;
        }
    }
    let span = (thresholds[3] - thresholds[2]).max(1e-9);
    4.0 + (score - thresholds[3]) / span
}

/// Evaluates Aimlabs Official Benchmarks S2 from task attempt `(task_name, score)` pairs.
///
/// Only the top score per subcategory task counts.
pub fn evaluate_aimlabs_s2(
    difficulty: AimlabsDifficulty,
    attempts: &[(&str, f64)],
    subtier_thresholds: &[[f64; 4]; 24],
) -> AimlabsS2Evaluation {
    let mut top_scores = [0.0_f64; 24];
    for &(name, score) in attempts {
        if !score.is_finite() {
            continue;
        }
        if let Some(idx) = AIMLABS_S2_TASKS
            .iter()
            .position(|t| t.name.eq_ignore_ascii_case(name.trim()))
            && score > top_scores[idx]
        {
            top_scores[idx] = score;
        }
    }

    let mut task_points = [0.0_f64; 24];
    let mut min_points = f64::INFINITY;
    let mut sum_points = 0.0_f64;
    for i in 0..24 {
        let pts = score_to_subtier_points(top_scores[i], &subtier_thresholds[i]);
        task_points[i] = pts;
        sum_points += pts;
        min_points = min_points.min(pts);
    }
    let mean_points = sum_points / 24.0;

    let sub_tier = if min_points + 1e-9 >= 4.0 {
        Some(AimlabsSubTier::Complete)
    } else if mean_points + 1e-9 >= 4.0 {
        Some(AimlabsSubTier::SubTier4)
    } else if mean_points + 1e-9 >= 3.0 {
        Some(AimlabsSubTier::SubTier3)
    } else if mean_points + 1e-9 >= 2.0 {
        Some(AimlabsSubTier::SubTier2)
    } else if mean_points + 1e-9 >= 1.0 {
        Some(AimlabsSubTier::SubTier1)
    } else {
        None
    };

    AimlabsS2Evaluation {
        difficulty,
        top_scores,
        task_points,
        mean_points,
        sub_tier,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voltaic_s5_18_scenarios_harmonic_mean_and_complete_rank() {
        let scenarios = voltaic_s5_scenarios(VoltaicDifficulty::Intermediate);
        assert_eq!(scenarios.len(), 18);

        // 2 scenarios per subcategory: max(100, 600) = 600, etc.
        let energies = [
            [100.0, 600.0],
            [600.0, 200.0],
            [600.0, 500.0],
            [600.0, 600.0],
            [600.0, 400.0],
            [600.0, 300.0],
            [600.0, 600.0],
            [600.0, 600.0],
            [600.0, 600.0],
        ];
        let eval = evaluate_voltaic_s5(&energies);
        assert!((eval.overall_energy - 600.0).abs() < 1e-9);
        assert_eq!(eval.rank, Some(VoltaicTier::Diamond));
        assert_eq!(eval.complete_rank, Some(VoltaicTier::Diamond));
        assert!(eval.is_complete);

        // Zero-energy subcategory clamped to 1.0 pulls harmonic mean sharply down.
        let mut skewed = energies;
        skewed[0] = [0.0, 0.0];
        let eval_skewed = evaluate_voltaic_s5(&skewed);
        let expected = 9.0 / (1.0 + 8.0 / 600.0);
        assert!((eval_skewed.overall_energy - expected).abs() < 1e-9);
        assert_eq!(eval_skewed.rank, None);
        assert!(!eval_skewed.is_complete);
    }

    #[test]
    fn aimlabs_s2_24_tasks_top_score_per_subcategory_and_complete() {
        assert_eq!(AIMLABS_S2_TASKS.len(), 24);
        assert_eq!(
            AIMLABS_S2_TASKS
                .iter()
                .filter(|t| t.category == AimlabsCategory::Tap)
                .count(),
            8
        );
        assert_eq!(
            AIMLABS_S2_TASKS
                .iter()
                .filter(|t| t.category == AimlabsCategory::Track)
                .count(),
            8
        );
        assert_eq!(
            AIMLABS_S2_TASKS
                .iter()
                .filter(|t| t.category == AimlabsCategory::Switch)
                .count(),
            8
        );
        assert_eq!(AimlabsDifficulty::Entry.rank_span_label(), "Iron->Platinum");
        assert_eq!(
            AimlabsDifficulty::Intermediate.rank_span_label(),
            "Topaz->Diamond"
        );
        assert_eq!(AimlabsDifficulty::Elite.rank_span_label(), "Master->Zenith");

        let thresholds = [[100.0, 200.0, 300.0, 400.0]; 24];
        let mut attempts: Vec<(&str, f64)> =
            AIMLABS_S2_TASKS.iter().map(|t| (t.name, 420.0)).collect();
        // Add lower repeat attempt for Dualflick — top score (420) must still win.
        attempts.push(("Dualflick", 50.0));

        let eval = evaluate_aimlabs_s2(AimlabsDifficulty::Elite, &attempts, &thresholds);
        assert!((eval.top_scores[0] - 420.0).abs() < 1e-9);
        assert_eq!(eval.sub_tier, Some(AimlabsSubTier::Complete));
    }
}
