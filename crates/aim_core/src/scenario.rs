use glam::DVec3;
use rand::{RngExt, SeedableRng, rngs::SmallRng};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

use crate::hit::{Collider, Ray, raycast_targets};

pub const HIT_FLASH_DURATION_SECS: f32 = 0.12;

const GRID_XS: [f64; 3] = [-1.1, 0.0, 1.1];
const GRID_YS: [f64; 3] = [0.65, 1.6, 2.55];
const GRIDSHOT_Z: f64 = -10.0;
const GRIDSHOT_RADIUS: f64 = 0.38;

const FLICK_ANCHOR: DVec3 = DVec3::new(0.0, 1.6, -10.0);
const FLICK_RADIUS: f64 = 0.35;

const MICROSHOT_CENTER: DVec3 = DVec3::new(0.0, 1.6, -11.0);
const MICROSHOT_RADIUS: f64 = 0.16;

const TRACKING_START: DVec3 = DVec3::new(0.0, 1.6, -10.5);
const TRACKING_RADIUS: f64 = 0.40;
const TRACKING_MIN_X: f64 = -3.2;
const TRACKING_MAX_X: f64 = 3.2;
const TRACKING_MIN_Y: f64 = 0.85;
const TRACKING_MAX_Y: f64 = 2.55;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScenarioKind {
    Gridshot,
    Flick,
    Microshot,
    Tracking,
}

impl ScenarioKind {
    pub const ALL: [Self; 4] = [Self::Gridshot, Self::Flick, Self::Microshot, Self::Tracking];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Gridshot => "gridshot",
            Self::Flick => "flick",
            Self::Microshot => "microshot",
            Self::Tracking => "tracking",
        }
    }
}

impl fmt::Display for ScenarioKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ScenarioKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "gridshot" | "grid" => Ok(Self::Gridshot),
            "flick" | "spidershot" => Ok(Self::Flick),
            "microshot" | "micro" => Ok(Self::Microshot),
            "tracking" | "track" => Ok(Self::Tracking),
            _ => Err(format!("unknown scenario: '{s}'")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ScenarioConfig {
    pub kind: ScenarioKind,
    pub duration_secs: f64,
    pub seed: u64,
}

impl Default for ScenarioConfig {
    fn default() -> Self {
        Self {
            kind: ScenarioKind::Gridshot,
            duration_secs: 30.0,
            seed: 42,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TargetState {
    pub id: u64,
    pub collider: Collider,
    pub is_anchor: bool,
    pub hit_flash_secs: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ShotOutcome {
    Hit { target_id: u64, distance: f64 },
    Miss,
    Ignored,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SessionStats {
    pub hits: u64,
    pub misses: u64,
    pub shots: u64,
    pub score: i64,
    pub streak: u32,
    pub best_streak: u32,
    pub accuracy_pct: f64,
    pub elapsed_secs: f64,
    pub duration_secs: f64,
    pub mean_ttk_ms: f64,
}

impl SessionStats {
    fn new(duration_secs: f64) -> Self {
        Self {
            hits: 0,
            misses: 0,
            shots: 0,
            score: 0,
            streak: 0,
            best_streak: 0,
            accuracy_pct: 0.0,
            elapsed_secs: 0.0,
            duration_secs,
            mean_ttk_ms: 0.0,
        }
    }
}

#[derive(Debug, Clone)]
pub struct ScenarioEngine {
    config: ScenarioConfig,
    rng: SmallRng,
    targets: Vec<TargetState>,
    occupied_slots: [usize; 3],
    next_target_id: u64,
    stats: SessionStats,
    last_hit_ns: Option<u64>,
    total_ttk_ns: u128,
    ttk_samples: u64,
    tracking_vel: DVec3,
    tracking_reversal_timer: f64,
    tracking_firing_secs: f64,
    tracking_hit_secs: f64,
}

impl ScenarioEngine {
    pub fn new(mut config: ScenarioConfig) -> Self {
        config.duration_secs = if config.duration_secs.is_finite() {
            config.duration_secs.max(0.0)
        } else {
            0.0
        };
        let mut engine = Self {
            config,
            rng: SmallRng::seed_from_u64(config.seed),
            targets: Vec::with_capacity(3),
            occupied_slots: [0, 1, 2],
            next_target_id: 1,
            stats: SessionStats::new(config.duration_secs),
            last_hit_ns: None,
            total_ttk_ns: 0,
            ttk_samples: 0,
            tracking_vel: DVec3::ZERO,
            tracking_reversal_timer: 0.0,
            tracking_firing_secs: 0.0,
            tracking_hit_secs: 0.0,
        };
        engine.spawn_initial_targets();
        engine
    }

    pub fn config(&self) -> &ScenarioConfig {
        &self.config
    }

    pub fn targets(&self) -> &[TargetState] {
        &self.targets
    }

    pub fn stats(&self) -> &SessionStats {
        &self.stats
    }

    pub fn is_finished(&self) -> bool {
        self.stats.elapsed_secs >= self.stats.duration_secs
    }

    pub fn reset(&mut self) {
        self.rng = SmallRng::seed_from_u64(self.config.seed);
        self.targets.clear();
        self.occupied_slots = [0, 1, 2];
        self.next_target_id = 1;
        self.stats = SessionStats::new(self.config.duration_secs);
        self.last_hit_ns = None;
        self.total_ttk_ns = 0;
        self.ttk_samples = 0;
        self.tracking_vel = DVec3::ZERO;
        self.tracking_reversal_timer = 0.0;
        self.tracking_firing_secs = 0.0;
        self.tracking_hit_secs = 0.0;
        self.spawn_initial_targets();
    }

    pub fn tick(&mut self, dt_secs: f64) {
        if !dt_secs.is_finite() || dt_secs <= 0.0 {
            return;
        }
        let dt_f32 = dt_secs as f32;
        for target in &mut self.targets {
            target.hit_flash_secs = (target.hit_flash_secs - dt_f32).max(0.0);
        }
        if self.is_finished() {
            return;
        }
        let prev = self.stats.elapsed_secs;
        self.stats.elapsed_secs = (prev + dt_secs).min(self.stats.duration_secs);
        let effective_dt = self.stats.elapsed_secs - prev;
        if self.config.kind == ScenarioKind::Tracking && effective_dt > 0.0 {
            self.advance_tracking(effective_dt);
        }
    }

    pub fn handle_shot(&mut self, ray: &Ray, now_ns: u64) -> ShotOutcome {
        if self.is_finished() {
            return ShotOutcome::Ignored;
        }
        self.stats.shots += 1;
        let hit = raycast_targets(ray, self.targets.iter().map(|t| (t.id, &t.collider)));
        match hit {
            Some(hit_res) => {
                self.stats.hits += 1;
                self.stats.streak += 1;
                self.stats.best_streak = self.stats.best_streak.max(self.stats.streak);
                let streak_bonus = (self.stats.streak.min(10) as i64 - 1) * 10;
                self.stats.score += 100 + streak_bonus;

                if let Some(prev_ns) = self.last_hit_ns
                    && now_ns >= prev_ns
                {
                    self.total_ttk_ns += (now_ns - prev_ns) as u128;
                    self.ttk_samples += 1;
                    self.stats.mean_ttk_ms =
                        (self.total_ttk_ns as f64 / self.ttk_samples as f64) / 1_000_000.0;
                }
                self.last_hit_ns = Some(now_ns);
                self.stats.accuracy_pct =
                    (self.stats.hits as f64 / self.stats.shots as f64) * 100.0;

                self.respawn_after_hit(hit_res.target_id);
                ShotOutcome::Hit {
                    target_id: hit_res.target_id,
                    distance: hit_res.distance,
                }
            }
            None => {
                self.stats.misses += 1;
                self.stats.streak = 0;
                self.stats.score -= 25;
                self.stats.accuracy_pct =
                    (self.stats.hits as f64 / self.stats.shots as f64) * 100.0;
                ShotOutcome::Miss
            }
        }
    }

    pub fn handle_tracking_sample(&mut self, ray: &Ray, dt_secs: f64, firing: bool) {
        if !firing
            || self.is_finished()
            || self.config.kind != ScenarioKind::Tracking
            || !dt_secs.is_finite()
            || dt_secs <= 0.0
        {
            return;
        }
        self.tracking_firing_secs += dt_secs;
        self.stats.shots += 1;
        if raycast_targets(ray, self.targets.iter().map(|t| (t.id, &t.collider))).is_some() {
            self.tracking_hit_secs += dt_secs;
            self.stats.hits += 1;
            self.stats.streak += 1;
            self.stats.best_streak = self.stats.best_streak.max(self.stats.streak);
            if let Some(target) = self.targets.first_mut() {
                target.hit_flash_secs = 0.06;
            }
        } else {
            self.stats.misses += 1;
            self.stats.streak = 0;
        }
        self.stats.accuracy_pct = (self.tracking_hit_secs / self.tracking_firing_secs) * 100.0;
        let miss_secs = self.tracking_firing_secs - self.tracking_hit_secs;
        self.stats.score =
            (self.tracking_hit_secs * 1000.0).round() as i64 - (miss_secs * 200.0).round() as i64;
    }

    fn alloc_target_id(&mut self) -> u64 {
        let id = self.next_target_id;
        self.next_target_id += 1;
        id
    }

    fn grid_slot_pos(slot: usize) -> DVec3 {
        let col = slot % 3;
        let row = slot / 3;
        DVec3::new(GRID_XS[col], GRID_YS[row], GRIDSHOT_Z)
    }

    fn spawn_initial_targets(&mut self) {
        self.targets.clear();
        match self.config.kind {
            ScenarioKind::Gridshot => {
                let mut pool = [0_usize, 1, 2, 3, 4, 5, 6, 7, 8];
                for i in 0..3 {
                    let j = self.rng.random_range(i..9);
                    pool.swap(i, j);
                    let slot = pool[i];
                    self.occupied_slots[i] = slot;
                    let id = self.alloc_target_id();
                    self.targets.push(TargetState {
                        id,
                        collider: Collider::Sphere {
                            center: Self::grid_slot_pos(slot),
                            radius: GRIDSHOT_RADIUS,
                        },
                        is_anchor: false,
                        hit_flash_secs: 0.0,
                    });
                }
            }
            ScenarioKind::Flick => {
                let id = self.alloc_target_id();
                self.targets.push(TargetState {
                    id,
                    collider: Collider::Sphere {
                        center: FLICK_ANCHOR,
                        radius: FLICK_RADIUS,
                    },
                    is_anchor: true,
                    hit_flash_secs: 0.0,
                });
            }
            ScenarioKind::Microshot => {
                let id = self.alloc_target_id();
                self.targets.push(TargetState {
                    id,
                    collider: Collider::Sphere {
                        center: MICROSHOT_CENTER,
                        radius: MICROSHOT_RADIUS,
                    },
                    is_anchor: false,
                    hit_flash_secs: 0.0,
                });
            }
            ScenarioKind::Tracking => {
                let dir_sign = if self.rng.random_bool(0.5) { 1.0 } else { -1.0 };
                let vy = self.rng.random_range(-0.4..0.4);
                self.tracking_vel = DVec3::new(dir_sign * 2.4, vy, 0.0);
                self.tracking_reversal_timer = self.rng.random_range(0.6..1.5);
                let id = self.alloc_target_id();
                self.targets.push(TargetState {
                    id,
                    collider: Collider::Sphere {
                        center: TRACKING_START,
                        radius: TRACKING_RADIUS,
                    },
                    is_anchor: false,
                    hit_flash_secs: 0.0,
                });
            }
        }
    }

    fn respawn_after_hit(&mut self, hit_target_id: u64) {
        match self.config.kind {
            ScenarioKind::Gridshot => {
                let Some(idx) = self.targets.iter().position(|t| t.id == hit_target_id) else {
                    return;
                };
                let mut free_slots = [0_usize; 6];
                let mut free_count = 0_usize;
                for slot in 0..9 {
                    if !self.occupied_slots.contains(&slot) {
                        free_slots[free_count] = slot;
                        free_count += 1;
                    }
                }
                if free_count == 0 {
                    return;
                }
                let chosen = free_slots[self.rng.random_range(0..free_count)];
                self.occupied_slots[idx] = chosen;
                let new_id = self.alloc_target_id();
                self.targets[idx] = TargetState {
                    id: new_id,
                    collider: Collider::Sphere {
                        center: Self::grid_slot_pos(chosen),
                        radius: GRIDSHOT_RADIUS,
                    },
                    is_anchor: false,
                    hit_flash_secs: HIT_FLASH_DURATION_SECS,
                };
            }
            ScenarioKind::Flick => {
                let was_anchor = self.targets.first().is_some_and(|t| t.is_anchor);
                let new_id = self.alloc_target_id();
                if was_anchor {
                    let pos = self.sample_flick_peripheral();
                    self.targets[0] = TargetState {
                        id: new_id,
                        collider: Collider::Sphere {
                            center: pos,
                            radius: FLICK_RADIUS,
                        },
                        is_anchor: false,
                        hit_flash_secs: HIT_FLASH_DURATION_SECS,
                    };
                } else {
                    self.targets[0] = TargetState {
                        id: new_id,
                        collider: Collider::Sphere {
                            center: FLICK_ANCHOR,
                            radius: FLICK_RADIUS,
                        },
                        is_anchor: true,
                        hit_flash_secs: HIT_FLASH_DURATION_SECS,
                    };
                }
            }
            ScenarioKind::Microshot => {
                let prev_pos = match self.targets.first().map(|t| t.collider) {
                    Some(Collider::Sphere { center, .. }) => center,
                    _ => MICROSHOT_CENTER,
                };
                let new_pos = self.sample_microshot_pos(prev_pos);
                let new_id = self.alloc_target_id();
                self.targets[0] = TargetState {
                    id: new_id,
                    collider: Collider::Sphere {
                        center: new_pos,
                        radius: MICROSHOT_RADIUS,
                    },
                    is_anchor: false,
                    hit_flash_secs: HIT_FLASH_DURATION_SECS,
                };
            }
            ScenarioKind::Tracking => {
                if let Some(target) = self.targets.first_mut() {
                    target.hit_flash_secs = HIT_FLASH_DURATION_SECS;
                }
            }
        }
    }

    fn sample_flick_peripheral(&mut self) -> DVec3 {
        for _ in 0..32 {
            let angle = self.rng.random_range(0.0..std::f64::consts::TAU);
            let radius = self.rng.random_range(1.8..3.4);
            let x = (radius * angle.cos()).clamp(-3.4, 3.4);
            let y = (1.6 + radius * angle.sin()).clamp(0.65, 3.2);
            let dist_sq = x * x + (y - 1.6) * (y - 1.6);
            if dist_sq >= 1.8 * 1.8 {
                return DVec3::new(x, y, FLICK_ANCHOR.z);
            }
        }
        let sign = if self.rng.random_bool(0.5) { 1.0 } else { -1.0 };
        let radius = self.rng.random_range(1.8..3.4);
        DVec3::new(sign * radius, 1.6, FLICK_ANCHOR.z)
    }

    fn sample_microshot_pos(&mut self, prev_pos: DVec3) -> DVec3 {
        for _ in 0..32 {
            let angle = self.rng.random_range(0.0..std::f64::consts::TAU);
            let r = self.rng.random_range(0.35..1.05);
            let candidate = DVec3::new(
                MICROSHOT_CENTER.x + r * angle.cos(),
                MICROSHOT_CENTER.y + r * angle.sin(),
                MICROSHOT_CENTER.z,
            );
            if (candidate - prev_pos).length() >= 0.40 {
                return candidate;
            }
        }
        let offset = prev_pos - MICROSHOT_CENTER;
        let dir = if offset.length() > 1e-6 {
            -offset.normalize()
        } else {
            DVec3::X
        };
        MICROSHOT_CENTER + dir * 0.75
    }

    fn advance_tracking(&mut self, effective_dt: f64) {
        let Some(target) = self.targets.first_mut() else {
            return;
        };
        let Collider::Sphere { mut center, .. } = target.collider else {
            return;
        };
        center += self.tracking_vel * effective_dt;

        if center.x <= TRACKING_MIN_X {
            center.x = TRACKING_MIN_X;
            self.tracking_vel.x = self.tracking_vel.x.abs();
        } else if center.x >= TRACKING_MAX_X {
            center.x = TRACKING_MAX_X;
            self.tracking_vel.x = -self.tracking_vel.x.abs();
        }

        if center.y <= TRACKING_MIN_Y {
            center.y = TRACKING_MIN_Y;
            self.tracking_vel.y = self.tracking_vel.y.abs();
        } else if center.y >= TRACKING_MAX_Y {
            center.y = TRACKING_MAX_Y;
            self.tracking_vel.y = -self.tracking_vel.y.abs();
        }

        self.tracking_reversal_timer -= effective_dt;
        if self.tracking_reversal_timer <= 0.0 {
            let speed_x = self.rng.random_range(1.6..3.6);
            let new_sign = -self.tracking_vel.x.signum();
            let vy = self.rng.random_range(-0.7..0.7);
            self.tracking_vel = DVec3::new(new_sign * speed_x, vy, 0.0);
            self.tracking_reversal_timer = self.rng.random_range(0.55..1.45);
        }

        target.collider = Collider::Sphere {
            center,
            radius: TRACKING_RADIUS,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sphere_center_and_radius(c: Collider) -> (DVec3, f64) {
        match c {
            Collider::Sphere { center, radius } => (center, radius),
            Collider::Aabb { .. } => panic!("expected sphere collider"),
        }
    }

    fn ray_at_target(origin: DVec3, target: &TargetState) -> Ray {
        let (center, _) = sphere_center_and_radius(target.collider);
        Ray::new(origin, center - origin)
    }

    #[test]
    fn deterministic_seed_and_reset_all_modes() {
        let origin = DVec3::new(0.0, 1.6, 0.0);
        for kind in ScenarioKind::ALL {
            let cfg_a = ScenarioConfig {
                kind,
                duration_secs: 30.0,
                seed: 777,
            };
            let cfg_b = ScenarioConfig {
                kind,
                duration_secs: 30.0,
                seed: 777,
            };
            let cfg_other = ScenarioConfig {
                kind,
                duration_secs: 30.0,
                seed: 778,
            };

            let mut eng_a = ScenarioEngine::new(cfg_a);
            let mut eng_b = ScenarioEngine::new(cfg_b);
            let mut eng_other = ScenarioEngine::new(cfg_other);
            assert_eq!(eng_a.targets(), eng_b.targets());

            // Advance and hit targets to test RNG progression + reset reproducibility
            let initial_snapshot = eng_a.targets().to_vec();
            for step in 1..=5_u64 {
                eng_a.tick(0.05);
                eng_b.tick(0.05);
                eng_other.tick(0.05);
                let ray_a = ray_at_target(origin, &eng_a.targets()[0]);
                let ray_b = ray_at_target(origin, &eng_b.targets()[0]);
                let ray_other = ray_at_target(origin, &eng_other.targets()[0]);
                eng_a.handle_shot(&ray_a, step * 100_000_000);
                eng_b.handle_shot(&ray_b, step * 100_000_000);
                eng_other.handle_shot(&ray_other, step * 100_000_000);
            }
            assert_eq!(eng_a.targets(), eng_b.targets());
            assert_eq!(eng_a.stats(), eng_b.stats());

            if kind != ScenarioKind::Tracking {
                assert_ne!(eng_a.targets(), eng_other.targets());
            } else {
                // Distinct seeds give distinct initial velocity/reversal progression
                let mut tr_a = ScenarioEngine::new(cfg_a);
                let mut tr_c = ScenarioEngine::new(ScenarioConfig {
                    kind: ScenarioKind::Tracking,
                    duration_secs: 30.0,
                    seed: 99999,
                });
                let mut diverged = false;
                for _ in 0..20 {
                    tr_a.tick(0.1);
                    tr_c.tick(0.1);
                    if tr_a.targets() != tr_c.targets() {
                        diverged = true;
                        break;
                    }
                }
                assert!(diverged);
            }

            let post_run_targets = eng_a.targets().to_vec();
            eng_a.reset();
            assert_eq!(eng_a.targets(), initial_snapshot.as_slice());
            assert_eq!(eng_a.stats().shots, 0);
            for step in 1..=5_u64 {
                eng_a.tick(0.05);
                let ray_a = ray_at_target(origin, &eng_a.targets()[0]);
                eng_a.handle_shot(&ray_a, step * 100_000_000);
            }
            assert_eq!(eng_a.targets(), post_run_targets.as_slice());
        }
    }

    #[test]
    fn gridshot_3_non_overlapping_and_free_slot_respawn() {
        let origin = DVec3::new(0.0, 1.6, 0.0);
        let mut eng = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Gridshot,
            duration_secs: 30.0,
            seed: 42,
        });
        assert_eq!(eng.targets().len(), 3);

        // Non-overlapping check
        for i in 0..3 {
            for j in (i + 1)..3 {
                let (ci, ri) = sphere_center_and_radius(eng.targets()[i].collider);
                let (cj, rj) = sphere_center_and_radius(eng.targets()[j].collider);
                assert!((ci - cj).length() > ri + rj);
            }
        }

        let before_positions: Vec<DVec3> = eng
            .targets()
            .iter()
            .map(|t| sphere_center_and_radius(t.collider).0)
            .collect();
        let hit_id = eng.targets()[0].id;
        let ray = ray_at_target(origin, &eng.targets()[0]);
        let outcome = eng.handle_shot(&ray, 1_000_000);
        assert!(matches!(outcome, ShotOutcome::Hit { target_id, .. } if target_id == hit_id));
        assert_eq!(eng.stats().hits, 1);
        assert_eq!(eng.stats().shots, 1);
        assert_eq!(eng.stats().streak, 1);
        assert_eq!(eng.stats().score, 100);
        assert!(eng.targets()[0].hit_flash_secs > 0.0);
        assert_ne!(eng.targets()[0].id, hit_id);

        let new_pos = sphere_center_and_radius(eng.targets()[0].collider).0;
        assert!(!before_positions.contains(&new_pos));

        // Miss resets streak and subtracts 25
        let miss_ray = Ray::new(origin, DVec3::new(0.0, 1.0, 0.0));
        assert_eq!(eng.handle_shot(&miss_ray, 2_000_000), ShotOutcome::Miss);
        assert_eq!(eng.stats().streak, 0);
        assert_eq!(eng.stats().best_streak, 1);
        assert_eq!(eng.stats().score, 75);
        assert_eq!(eng.stats().misses, 1);
        assert_eq!(eng.stats().shots, 2);
    }

    #[test]
    fn flick_alternates_anchor_and_peripheral() {
        let origin = DVec3::new(0.0, 1.6, 0.0);
        let mut eng = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Flick,
            duration_secs: 30.0,
            seed: 123,
        });
        assert_eq!(eng.targets().len(), 1);
        assert!(eng.targets()[0].is_anchor);

        for i in 0..10 {
            let expected_anchor = i % 2 == 0;
            assert_eq!(eng.targets()[0].is_anchor, expected_anchor);
            let (center, _) = sphere_center_and_radius(eng.targets()[0].collider);
            if !expected_anchor {
                let xy_dist = ((center.x - FLICK_ANCHOR.x).powi(2)
                    + (center.y - FLICK_ANCHOR.y).powi(2))
                .sqrt();
                assert!(xy_dist >= 1.8 - 1e-9, "peripheral too close: {xy_dist}");
            }
            let ray = ray_at_target(origin, &eng.targets()[0]);
            assert!(matches!(
                eng.handle_shot(&ray, (i as u64 + 1) * 100_000),
                ShotOutcome::Hit { .. }
            ));
        }
    }

    #[test]
    fn microshot_tight_cluster_and_min_jump() {
        let origin = DVec3::new(0.0, 1.6, 0.0);
        let mut eng = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Microshot,
            duration_secs: 30.0,
            seed: 99,
        });
        assert_eq!(eng.targets().len(), 1);

        let mut prev = sphere_center_and_radius(eng.targets()[0].collider).0;
        for step in 1..=25_u64 {
            let ray = ray_at_target(origin, &eng.targets()[0]);
            assert!(matches!(
                eng.handle_shot(&ray, step * 50_000_000),
                ShotOutcome::Hit { .. }
            ));
            let (center, radius) = sphere_center_and_radius(eng.targets()[0].collider);
            assert_eq!(radius, MICROSHOT_RADIUS);
            assert!((center - MICROSHOT_CENTER).length() <= 1.05 + 1e-9);
            assert!((center - prev).length() >= 0.40 - 1e-9);
            prev = center;
        }
    }

    #[test]
    fn tracking_bounded_motion_and_time_weighted_stats() {
        let origin = DVec3::new(0.0, 1.6, 0.0);
        let mut eng = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Tracking,
            duration_secs: 20.0,
            seed: 7,
        });
        for _ in 0..500 {
            eng.tick(0.016);
            let (center, _) = sphere_center_and_radius(eng.targets()[0].collider);
            assert!(center.x >= TRACKING_MIN_X && center.x <= TRACKING_MAX_X);
            assert!(center.y >= TRACKING_MIN_Y && center.y <= TRACKING_MAX_Y);
        }

        // firing=false is a no-op
        let hit_ray = ray_at_target(origin, &eng.targets()[0]);
        eng.handle_tracking_sample(&hit_ray, 0.1, false);
        assert_eq!(eng.stats().shots, 0);

        // Mixed hit & miss samples with firing=true
        let miss_ray = Ray::new(origin, DVec3::new(0.0, 1.0, 0.0));
        eng.handle_tracking_sample(&hit_ray, 0.3, true);
        eng.handle_tracking_sample(&miss_ray, 0.1, true);
        assert_eq!(eng.stats().shots, 2);
        assert_eq!(eng.stats().hits, 1);
        assert_eq!(eng.stats().misses, 1);
        assert!((eng.stats().accuracy_pct - 75.0).abs() <= 1e-9);
        assert_eq!(eng.stats().score, 280); // 0.3*1000 - 0.1*200 = 300 - 20 = 280
    }

    #[test]
    fn post_finish_ignored_and_flash_decay_and_ttk() {
        let origin = DVec3::new(0.0, 1.6, 0.0);
        let mut eng = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Flick,
            duration_secs: 2.0,
            seed: 1,
        });

        let r1 = ray_at_target(origin, &eng.targets()[0]);
        assert!(matches!(
            eng.handle_shot(&r1, 1_000_000_000),
            ShotOutcome::Hit { .. }
        ));
        assert!(eng.targets()[0].hit_flash_secs > 0.0);

        eng.tick(0.5);
        assert_eq!(eng.targets()[0].hit_flash_secs, 0.0);

        let r2 = ray_at_target(origin, &eng.targets()[0]);
        assert!(matches!(
            eng.handle_shot(&r2, 1_200_000_000),
            ShotOutcome::Hit { .. }
        ));

        let r3 = ray_at_target(origin, &eng.targets()[0]);
        assert!(matches!(
            eng.handle_shot(&r3, 1_500_000_000),
            ShotOutcome::Hit { .. }
        ));

        // Deltas: 200ms and 300ms -> mean 250ms
        assert!((eng.stats().mean_ttk_ms - 250.0).abs() <= 1e-9);

        // Advance past duration -> capped and finished
        eng.tick(5.0);
        assert_eq!(eng.stats().elapsed_secs, 2.0);
        assert!(eng.is_finished());

        let snapshot_stats = *eng.stats();
        let r4 = ray_at_target(origin, &eng.targets()[0]);
        assert_eq!(eng.handle_shot(&r4, 3_000_000_000), ShotOutcome::Ignored);
        assert_eq!(*eng.stats(), snapshot_stats);
    }
}
