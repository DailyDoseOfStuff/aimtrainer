//! Best score and recent runs per scenario map, so a PB survives restarting the app.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::scenario::ScenarioKind;

pub const KEEP_RUNS: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Run {
    pub score: i64,
    pub accuracy_pct: f64,
    pub time_per_kill_ms: f64,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct MapRecord {
    pub best_score: i64,
    pub best_accuracy: f64,
    /// Last `KEEP_RUNS` runs, oldest first.
    pub runs: Vec<Run>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ScenarioHistory {
    /// Keyed by `ScenarioKind::as_str()`.
    pub maps: BTreeMap<String, MapRecord>,
}

impl ScenarioHistory {
    pub fn record_of(&self, kind: ScenarioKind) -> Option<&MapRecord> {
        self.maps.get(kind.as_str())
    }

    pub fn record(&mut self, kind: ScenarioKind, run: Run) {
        let r = self.maps.entry(kind.as_str().to_string()).or_default();
        if r.runs.is_empty() {
            r.best_score = run.score;
            r.best_accuracy = run.accuracy_pct;
        } else {
            r.best_score = r.best_score.max(run.score);
            r.best_accuracy = r.best_accuracy.max(run.accuracy_pct);
        }
        r.runs.push(run);
        if r.runs.len() > KEEP_RUNS {
            r.runs.drain(..r.runs.len() - KEEP_RUNS);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(score: i64) -> Run {
        Run {
            score,
            accuracy_pct: score as f64,
            time_per_kill_ms: 500.0,
        }
    }

    #[test]
    fn only_last_twenty_runs_kept_and_best_survives() {
        let mut h = ScenarioHistory::default();
        for s in 1..=25 {
            h.record(ScenarioKind::Microshot, run(s));
        }
        h.record(ScenarioKind::Microshot, run(-3));
        let r = h.record_of(ScenarioKind::Microshot).unwrap();
        assert_eq!(r.runs.len(), KEEP_RUNS);
        assert_eq!(r.runs.first().unwrap().score, 7);
        assert_eq!(r.runs.last().unwrap().score, -3);
        assert_eq!((r.best_score, r.best_accuracy), (25, 25.0));
        assert!(h.record_of(ScenarioKind::Gridshot).is_none());
    }

    #[test]
    fn first_run_sets_best_even_when_negative() {
        let mut h = ScenarioHistory::default();
        h.record(ScenarioKind::Gridshot, run(-10));
        assert_eq!(h.record_of(ScenarioKind::Gridshot).unwrap().best_score, -10);
    }
}
