//! Per-profile drill history: one JSON file per game, never mixed.
//!
//! App usage:
//! ```ignore
//! let path = DrillHistory::path(prefs_dir, Game::Valorant); // drill_history_valorant.json
//! let (mut h, warning) = DrillHistory::load(&path);         // corrupt file -> .bak + empty
//! let level = h.level(kind);                                 // start the Drill at this level
//! let out = h.record(kind, &drill.metrics());                // best / avg / level-up
//! h.save(&path)?;                                            // temp file + rename
//! ```

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::drills::{DrillKind, DrillMetrics, MAX_LEVEL};
use crate::profile::{Game, write_atomic};

pub const KEEP_RUNS: usize = 10;
/// Runs at/over target at the current level needed to step up.
pub const RUNS_TO_LEVEL_UP: u8 = 3;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DrillRecord {
    pub best: Option<f64>,
    /// Last `KEEP_RUNS` runs, oldest first.
    pub runs: Vec<DrillMetrics>,
    pub level: u8,
    pub over_target: u8,
}

impl Default for DrillRecord {
    fn default() -> Self {
        Self {
            best: None,
            runs: Vec::new(),
            level: 1,
            over_target: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RecordOutcome {
    pub new_best: bool,
    pub leveled_up: bool,
    /// Level for the next run.
    pub level: u8,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct DrillHistory {
    /// Keyed by `DrillKind::slug()`.
    pub drills: BTreeMap<String, DrillRecord>,
}

impl DrillHistory {
    pub fn path(prefs_dir: &Path, game: Game) -> PathBuf {
        prefs_dir.join(format!("drill_history_{}.json", game.slug()))
    }

    /// Missing file = empty. Corrupt file is copied to `<file>.bak` and an empty history is
    /// returned with a warning, so the next save never destroys the only copy.
    pub fn load(path: &Path) -> (Self, Option<String>) {
        load_json(path)
    }

    pub fn save(&self, path: &Path) -> io::Result<()> {
        let json = serde_json::to_string_pretty(self).map_err(io::Error::other)?;
        write_atomic(path, json.as_bytes())
    }

    pub fn record_of(&self, kind: DrillKind) -> Option<&DrillRecord> {
        self.drills.get(kind.slug())
    }

    /// Level to play next (1 if never played).
    pub fn level(&self, kind: DrillKind) -> u8 {
        self.record_of(kind)
            .map_or(1, |r| r.level.clamp(1, MAX_LEVEL))
    }

    pub fn best(&self, kind: DrillKind) -> Option<f64> {
        self.record_of(kind).and_then(|r| r.best)
    }

    /// Mean score over the stored (<= 10) runs.
    pub fn average(&self, kind: DrillKind) -> Option<f64> {
        let r = self.record_of(kind)?;
        (!r.runs.is_empty())
            .then(|| r.runs.iter().map(|m| m.score).sum::<f64>() / r.runs.len() as f64)
    }

    pub fn record(&mut self, kind: DrillKind, m: &DrillMetrics) -> RecordOutcome {
        let r = self.drills.entry(kind.slug().to_string()).or_default();
        let new_best = r.best.is_none_or(|b| m.score > b);
        if new_best {
            r.best = Some(m.score);
        }
        r.runs.push(m.clone());
        if r.runs.len() > KEEP_RUNS {
            r.runs.drain(..r.runs.len() - KEEP_RUNS);
        }
        let mut leveled_up = false;
        // Only runs played at the current level count toward stepping up.
        if m.level == r.level && m.score >= kind.target_score() {
            r.over_target += 1;
            if r.over_target >= RUNS_TO_LEVEL_UP {
                r.over_target = 0;
                if r.level < MAX_LEVEL {
                    r.level += 1;
                    leveled_up = true;
                }
            }
        }
        RecordOutcome {
            new_best,
            leveled_up,
            level: r.level,
        }
    }
}

/// Shared loader for the history files: missing file = default; corrupt file is copied to
/// `<file>.bak` and the default is returned with a warning.
pub(crate) fn load_json<T: DeserializeOwned + Default>(path: &Path) -> (T, Option<String>) {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return (T::default(), None),
        Err(e) => return (T::default(), Some(format!("{}: {e}", path.display()))),
    };
    match serde_json::from_str(&text) {
        Ok(h) => (h, None),
        Err(e) => {
            let bak = path.with_extension("json.bak");
            let saved = std::fs::copy(path, &bak).is_ok();
            (
                T::default(),
                Some(format!(
                    "{}: {e}; {}",
                    path.display(),
                    if saved {
                        format!("backed up to {}", bak.display())
                    } else {
                        "backup failed".to_string()
                    }
                )),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(level: u8, score: f64) -> DrillMetrics {
        DrillMetrics {
            level,
            score,
            ..DrillMetrics::default()
        }
    }

    #[test]
    fn level_up_after_three_runs_over_target() {
        let k = DrillKind::ReactiveStrafe;
        let t = k.target_score();
        let mut h = DrillHistory::default();
        assert_eq!(h.level(k), 1);
        assert!(!h.record(k, &run(1, t)).leveled_up);
        assert!(!h.record(k, &run(1, t - 1.0)).leveled_up);
        assert!(!h.record(k, &run(1, t + 5.0)).leveled_up);
        let o = h.record(k, &run(1, t + 1.0));
        assert!(o.leveled_up);
        assert_eq!(o.level, 2);
        assert_eq!(h.record_of(k).unwrap().over_target, 0);
        // Cap.
        h.drills.get_mut(k.slug()).unwrap().level = MAX_LEVEL;
        for _ in 0..3 {
            assert!(!h.record(k, &run(MAX_LEVEL, t)).leveled_up);
        }
        assert_eq!(h.level(k), MAX_LEVEL);
    }

    #[test]
    fn rolling_average_capped_at_ten_and_best() {
        let k = DrillKind::CounterStrafeClick;
        let mut h = DrillHistory::default();
        for i in 1..=15 {
            h.record(k, &run(1, f64::from(i)));
        }
        let r = h.record_of(k).unwrap();
        assert_eq!(r.runs.len(), 10);
        assert_eq!(h.average(k), Some((6..=15).sum::<i32>() as f64 / 10.0));
        assert_eq!(h.best(k), Some(15.0));
        assert!(!h.record(k, &run(1, 3.0)).new_best);
    }

    #[test]
    fn per_game_files_separate_and_corrupt_kept() {
        let dir = std::env::temp_dir().join(format!("aim_core_hist_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let pv = DrillHistory::path(&dir, Game::Valorant);
        let po = DrillHistory::path(&dir, Game::Overwatch);
        assert_ne!(pv, po);
        let mut hv = DrillHistory::default();
        hv.record(DrillKind::CounterStrafeClick, &run(1, 42.0));
        hv.save(&pv).unwrap();
        let mut ho = DrillHistory::default();
        ho.record(DrillKind::ReactiveStrafe, &run(1, 7.0));
        ho.save(&po).unwrap();
        let (lv, w) = DrillHistory::load(&pv);
        assert!(w.is_none());
        assert_eq!(lv, hv);
        assert!(lv.record_of(DrillKind::ReactiveStrafe).is_none());
        assert_eq!(
            DrillHistory::load(&po).0.best(DrillKind::ReactiveStrafe),
            Some(7.0)
        );
        // Corrupt: backup kept, empty returned.
        std::fs::write(&pv, "not json").unwrap();
        let (e, w) = DrillHistory::load(&pv);
        assert!(w.is_some() && e.drills.is_empty());
        assert_eq!(
            std::fs::read_to_string(pv.with_extension("json.bak")).unwrap(),
            "not json"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
