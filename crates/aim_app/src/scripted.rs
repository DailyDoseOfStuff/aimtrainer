use crate::config::ScriptedProfile;
use aim_core::camera::{Camera, MAX_PITCH_RAD};
use aim_core::scenario::{COUNTER_STRAFE_STILL_SPEED, ScenarioEngine, ScenarioKind};
use aim_core::sensitivity::SensitivityConfig;
use glam::DVec3;
use std::f64::consts::{PI, TAU};
use winit::event::ElementState;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScriptedStep {
    pub dx: f64,
    pub dy: f64,
    pub mouse_button: Option<ElementState>,
    pub forward: bool,
    pub back: bool,
    pub left: bool,
    pub right: bool,
    pub jump: bool,
    pub crouch: bool,
}

#[derive(Debug, Clone)]
pub struct ScriptedDriver {
    profile: ScriptedProfile,
    frame_idx: u64,
    shot_cooldown_secs: f64,
    shot_count: u64,
    tracking_timer_secs: f64,
    tracking_holding: bool,
    prev_target_aim: Option<DVec3>,
    prev_dt_secs: f64,
}

impl ScriptedDriver {
    pub fn new(profile: ScriptedProfile) -> Self {
        Self {
            profile,
            frame_idx: 0,
            shot_cooldown_secs: 0.0,
            shot_count: 0,
            tracking_timer_secs: 0.0,
            tracking_holding: false,
            prev_target_aim: None,
            prev_dt_secs: 0.0,
        }
    }

    #[cfg(test)]
    pub fn step(
        &mut self,
        dt_secs: f64,
        camera: &Camera,
        sens: &SensitivityConfig,
        engine: &ScenarioEngine,
    ) -> ScriptedStep {
        self.step_with_xy(dt_secs, camera, sens, engine, false, 1.0)
    }

    pub fn step_with_xy(
        &mut self,
        dt_secs: f64,
        camera: &Camera,
        sens: &SensitivityConfig,
        engine: &ScenarioEngine,
        ads_active: bool,
        rand_mult: f64,
    ) -> ScriptedStep {
        let dt = if dt_secs.is_finite() && dt_secs > 0.0 {
            dt_secs
        } else {
            0.0
        };
        let (rad_x, rad_y) = sens.rad_per_count_xy(ads_active, rand_mult);
        let is_tracking = engine.config().kind.is_tracking();
        let first_target_aim = engine.targets().first().map(|t| t.aim_point());
        let first_target_body = engine.targets().first().map(|t| t.center());
        let rules = engine.active_rules();
        let mut forward = false;
        let mut back = false;
        let mut left = false;
        let mut right = false;
        let jump = false;
        let mut crouch = false;
        let mut target_visible = true;

        if self.profile == ScriptedProfile::AimHits && rules.player_movement {
            if engine.config().kind == ScenarioKind::CrouchPeek {
                crouch = true;
            }
            target_visible = engine
                .targets()
                .first()
                .is_some_and(|_| engine.is_target_visible(0));
            if !target_visible {
                let eye = engine.eye();
                let mut best_dx = 0.0_f64;
                for mag in [0.6, 1.2, 1.8, 2.4, 3.0] {
                    if engine.is_target_visible_from(eye + DVec3::X * mag, 0) {
                        best_dx = mag;
                        break;
                    }
                    if engine.is_target_visible_from(eye - DVec3::X * mag, 0) {
                        best_dx = -mag;
                        break;
                    }
                }
                if best_dx > 0.0 {
                    right = true;
                } else if best_dx < 0.0 {
                    left = true;
                }
            }
        }
        let _ = (&mut forward, &mut back);

        let (dx, dy, mouse_button) = if is_tracking {
            self.tracking_timer_secs += dt;
            let (dx, dy) = match self.profile {
                ScriptedProfile::AimHits => match first_target_aim {
                    Some(c) => {
                        let lead = if let Some(prev) = self.prev_target_aim
                            && self.prev_dt_secs > 1e-6
                            && dt > 0.0
                            && (c - prev).length() < 2.0
                        {
                            c + ((c - prev) / self.prev_dt_secs) * dt
                        } else {
                            c
                        };
                        self.prev_target_aim = Some(c);
                        self.prev_dt_secs = dt;
                        aim_deltas_to_point_xy(camera, lead, rad_x, rad_y)
                    }
                    None => (0.0, 0.0),
                },
                ScriptedProfile::Mixed => {
                    let phase = self.tracking_timer_secs % 0.50;
                    if phase < 0.30 {
                        match first_target_body {
                            Some(c) => aim_deltas_to_point_xy(camera, c, rad_x, rad_y),
                            None => (0.0, 0.0),
                        }
                    } else {
                        aim_deltas_to_yaw_pitch_xy(camera, 0.0, 45.0_f64.to_radians(), rad_x, rad_y)
                    }
                }
                ScriptedProfile::MissOnly => {
                    aim_deltas_to_yaw_pitch_xy(camera, 0.0, 55.0_f64.to_radians(), rad_x, rad_y)
                }
                ScriptedProfile::SensSweep => {
                    let a = self.frame_idx as f64 * 0.2;
                    (18.0 * a.cos() + 6.0, 8.0 * (a * 1.3).sin())
                }
                ScriptedProfile::RapidTurn => rapid_turn_deltas(self.frame_idx),
            };

            let mouse_button = if self.profile == ScriptedProfile::MissOnly {
                if self.frame_idx >= 1 && !self.tracking_holding {
                    self.tracking_holding = true;
                    Some(ElementState::Pressed)
                } else {
                    None
                }
            } else if !self.tracking_holding {
                self.tracking_holding = true;
                Some(ElementState::Pressed)
            } else {
                None
            };
            (dx, dy, mouse_button)
        } else {
            self.shot_cooldown_secs -= dt;
            let ready_to_fire = self.shot_cooldown_secs <= 0.0;
            let still_ok = rules.moving_inaccuracy_deg <= 0.0
                || engine.player_speed() <= COUNTER_STRAFE_STILL_SPEED;
            let vis_ok = self.profile != ScriptedProfile::AimHits || target_visible;
            let fire_allowed = ready_to_fire
                && (self.profile != ScriptedProfile::MissOnly || self.frame_idx >= 1)
                && (self.profile != ScriptedProfile::AimHits || (vis_ok && still_ok));

            let (dx, dy) = match self.profile {
                ScriptedProfile::AimHits => match first_target_aim {
                    Some(c) => aim_deltas_to_point_xy(camera, c, rad_x, rad_y),
                    None => (0.0, 0.0),
                },
                ScriptedProfile::Mixed => {
                    let intentional_miss = self.shot_count % 3 == 1;
                    if intentional_miss {
                        aim_deltas_to_yaw_pitch_xy(camera, 0.0, 45.0_f64.to_radians(), rad_x, rad_y)
                    } else {
                        match first_target_body {
                            Some(c) => aim_deltas_to_point_xy(camera, c, rad_x, rad_y),
                            None => (0.0, 0.0),
                        }
                    }
                }
                ScriptedProfile::MissOnly => {
                    aim_deltas_to_yaw_pitch_xy(camera, 0.0, 55.0_f64.to_radians(), rad_x, rad_y)
                }
                ScriptedProfile::SensSweep => {
                    let a = self.frame_idx as f64 * 0.2;
                    (18.0 * a.cos() + 6.0, 8.0 * (a * 1.3).sin())
                }
                ScriptedProfile::RapidTurn => rapid_turn_deltas(self.frame_idx),
            };

            let mouse_button = if fire_allowed {
                self.shot_cooldown_secs = (self.shot_cooldown_secs + 0.05).max(0.0);
                self.shot_count += 1;
                Some(ElementState::Pressed)
            } else {
                None
            };
            (dx, dy, mouse_button)
        };

        self.frame_idx += 1;
        ScriptedStep {
            dx,
            dy,
            mouse_button,
            forward,
            back,
            left,
            right,
            jump,
            crouch,
        }
    }
}

fn rapid_turn_deltas(frame_idx: u64) -> (f64, f64) {
    let sign = if frame_idx.is_multiple_of(2) {
        1.0
    } else {
        -1.0
    };
    let dx = if frame_idx.is_multiple_of(3) {
        6000.0
    } else {
        sign * 4200.0
    };
    let dy = sign * 3200.0;
    (dx, dy)
}

#[cfg(test)]
pub fn aim_deltas_to_point(camera: &Camera, target: DVec3, rad_per_count: f64) -> (f64, f64) {
    aim_deltas_to_point_xy(camera, target, rad_per_count, rad_per_count)
}

pub fn aim_deltas_to_point_xy(
    camera: &Camera,
    target: DVec3,
    rad_per_count_x: f64,
    rad_per_count_y: f64,
) -> (f64, f64) {
    let delta = target - camera.position;
    let len = delta.length();
    if !len.is_finite() || len <= 1e-9 {
        return (0.0, 0.0);
    }
    let dir = delta / len;
    let target_yaw = dir.x.atan2(-dir.z).rem_euclid(TAU);
    let target_pitch = dir.y.clamp(-1.0, 1.0).asin();
    aim_deltas_to_yaw_pitch_xy(
        camera,
        target_yaw,
        target_pitch,
        rad_per_count_x,
        rad_per_count_y,
    )
}

#[allow(dead_code)]
pub fn aim_deltas_to_yaw_pitch(
    camera: &Camera,
    target_yaw_rad: f64,
    target_pitch_rad: f64,
    rad_per_count: f64,
) -> (f64, f64) {
    aim_deltas_to_yaw_pitch_xy(
        camera,
        target_yaw_rad,
        target_pitch_rad,
        rad_per_count,
        rad_per_count,
    )
}

pub fn aim_deltas_to_yaw_pitch_xy(
    camera: &Camera,
    target_yaw_rad: f64,
    target_pitch_rad: f64,
    rad_per_count_x: f64,
    rad_per_count_y: f64,
) -> (f64, f64) {
    if !rad_per_count_x.is_finite()
        || rad_per_count_x <= 0.0
        || !rad_per_count_y.is_finite()
        || rad_per_count_y <= 0.0
    {
        return (0.0, 0.0);
    }
    let clamped_pitch = target_pitch_rad.clamp(-MAX_PITCH_RAD, MAX_PITCH_RAD);
    let delta_yaw = shortest_signed_angle_diff(target_yaw_rad, camera.yaw_rad);
    let delta_pitch = clamped_pitch - camera.pitch_rad;

    let dx = delta_yaw / rad_per_count_x;
    let y_sign = if camera.invert_y { -1.0 } else { 1.0 };
    let dy = -y_sign * (delta_pitch / rad_per_count_y);
    (dx, dy)
}

fn shortest_signed_angle_diff(target: f64, current: f64) -> f64 {
    let mut diff = (target - current).rem_euclid(TAU);
    if diff > PI {
        diff -= TAU;
    }
    diff
}

#[cfg(test)]
mod tests {
    use super::*;
    use aim_core::hit::Collider;
    use aim_core::scenario::{ScenarioConfig, ScenarioKind, ScenarioPlayerInput, ShotOutcome};
    use aim_core::sensitivity::GameId;

    fn run_headless_profile(
        profile: ScriptedProfile,
        kind: ScenarioKind,
        invert_y: bool,
        duration_secs: f64,
    ) -> (Camera, ScenarioEngine) {
        let sens = SensitivityConfig::try_new(GameId::Valorant, 0.35, 800.0, 103.0, invert_y)
            .expect("valid sens");
        let mut cam = Camera::from_sensitivity_config(DVec3::new(0.0, 1.6, 0.0), &sens);
        let mut engine = ScenarioEngine::new(ScenarioConfig {
            kind,
            duration_secs,
            seed: 42,
            ..ScenarioConfig::default()
        });
        let mut driver = ScriptedDriver::new(profile);

        let dt = 0.016_f64;
        let mut elapsed_ns = 0_u64;
        let mut holding = false;
        while !engine.is_finished() {
            let step = driver.step(dt, &cam, &sens, &engine);
            cam.apply_raw_mouse_delta(step.dx, step.dy, sens.app_sensitivity());
            if let Some(state) = step.mouse_button {
                match state {
                    ElementState::Pressed => {
                        holding = true;
                        if !kind.is_tracking() {
                            let _ = engine.handle_shot(&cam.ray(), elapsed_ns);
                        }
                    }
                    ElementState::Released => holding = false,
                }
            }
            let player_input = ScenarioPlayerInput {
                forward: step.forward,
                back: step.back,
                left: step.left,
                right: step.right,
                jump: step.jump,
                crouch: step.crouch,
                aim_dir: cam.forward(),
            };
            engine.step_with_input(dt, &player_input);
            cam.position = engine.eye();
            if kind.is_tracking() {
                engine.handle_tracking_sample(&cam.ray(), dt, holding);
            }
            elapsed_ns += (dt * 1_000_000_000.0) as u64;
        }
        (cam, engine)
    }

    #[test]
    fn aim_hits_profile_achieves_high_accuracy_across_all_scenarios() {
        for kind in ScenarioKind::ALL {
            for invert_y in [false, true] {
                let (_cam, eng) =
                    run_headless_profile(ScriptedProfile::AimHits, kind, invert_y, 1.5);
                let stats = eng.stats();
                assert!(
                    stats.hits > 0,
                    "aim-hits should score hits on {kind} (invert_y={invert_y})"
                );
                assert!(
                    stats.accuracy_pct >= 90.0,
                    "aim-hits accuracy too low on {kind}: {}",
                    stats.accuracy_pct
                );
            }
        }
    }

    #[test]
    fn mixed_profile_produces_both_hits_and_misses() {
        for kind in [
            ScenarioKind::Gridshot,
            ScenarioKind::Flick,
            ScenarioKind::Tracking,
        ] {
            let (_cam, eng) = run_headless_profile(ScriptedProfile::Mixed, kind, false, 1.5);
            let stats = eng.stats();
            assert!(stats.hits > 0, "mixed should have hits on {kind}");
            assert!(stats.misses > 0, "mixed should have misses on {kind}");
            assert!(
                stats.accuracy_pct > 0.0 && stats.accuracy_pct < 100.0,
                "mixed accuracy out of (0, 100) on {kind}: {}",
                stats.accuracy_pct
            );
        }
    }

    #[test]
    fn miss_only_profile_produces_zero_hits_and_zero_accuracy() {
        for kind in ScenarioKind::ALL {
            let (_cam, eng) = run_headless_profile(ScriptedProfile::MissOnly, kind, false, 1.0);
            let stats = eng.stats();
            assert_eq!(stats.hits, 0, "miss-only must have 0 hits on {kind}");
            assert!(stats.misses > 0, "miss-only must have misses on {kind}");
            assert_eq!(stats.accuracy_pct, 0.0);
            assert_eq!(stats.best_streak, 0);
        }
    }

    #[test]
    fn sens_sweep_and_rapid_turn_keep_camera_finite_and_bounded() {
        let (cam_sweep, eng_sweep) = run_headless_profile(
            ScriptedProfile::SensSweep,
            ScenarioKind::Gridshot,
            false,
            1.0,
        );
        assert!(eng_sweep.stats().shots > 0);
        assert!(cam_sweep.yaw_rad.is_finite());
        assert!(cam_sweep.pitch_rad.is_finite());
        assert!((cam_sweep.forward().length() - 1.0).abs() < 1e-9);

        let (cam_rapid, eng_rapid) = run_headless_profile(
            ScriptedProfile::RapidTurn,
            ScenarioKind::Tracking,
            true,
            1.0,
        );
        assert!(eng_rapid.stats().shots > 0);
        assert!(cam_rapid.yaw_rad.is_finite());
        assert!(cam_rapid.yaw_rad >= 0.0 && cam_rapid.yaw_rad < TAU);
        assert!(cam_rapid.pitch_rad.is_finite());
        assert!(cam_rapid.pitch_rad.abs() <= MAX_PITCH_RAD + 1e-12);

        // Verify direct aim helper hits target in one motion step
        let sens = SensitivityConfig::default();
        let mut cam = Camera::from_sensitivity_config(DVec3::new(0.0, 1.6, 0.0), &sens);
        let mut eng = ScenarioEngine::new(ScenarioConfig::default());
        let Collider::Sphere { center, .. } = eng.targets()[0].collider else {
            panic!("expected sphere");
        };
        let (dx, dy) = aim_deltas_to_point(&cam, center, sens.rad_per_count());
        cam.apply_raw_mouse_delta(dx, dy, sens.app_sensitivity());
        assert!(matches!(
            eng.handle_shot(&cam.ray(), 1_000_000),
            ShotOutcome::Hit { .. }
        ));
    }

    #[test]
    fn aim_hits_exercises_headshots_and_scorecard_on_f13_scenarios() {
        let (_cam, ctrl) = run_headless_profile(
            ScriptedProfile::AimHits,
            ScenarioKind::Controlstrafes,
            false,
            1.0,
        );
        assert!(ctrl.stats().headshots > 0);
        let sc_ctrl = ctrl.scorecard();
        assert!(sc_ctrl.tracking.otr > 0.9);

        let (_cam, multi) = run_headless_profile(
            ScriptedProfile::AimHits,
            ScenarioKind::Multiclick,
            false,
            1.0,
        );
        assert!(multi.stats().headshots > 0);
        assert!(multi.stats().kill_total > 0);
    }

    #[test]
    fn scripted_shot_cooldown_carryover_preserves_cadence_under_jitter() {
        let run_with_dts = |dts: &[f64]| -> u64 {
            let sens =
                SensitivityConfig::try_new(GameId::Valorant, 0.35, 800.0, 103.0, false).unwrap();
            let mut cam = Camera::from_sensitivity_config(DVec3::new(0.0, 1.6, 0.0), &sens);
            let mut engine = ScenarioEngine::new(ScenarioConfig {
                kind: ScenarioKind::Gridshot,
                duration_secs: 1.5,
                seed: 42,
                ..ScenarioConfig::default()
            });
            let mut driver = ScriptedDriver::new(ScriptedProfile::AimHits);
            let mut elapsed_ns = 0_u64;
            let mut idx = 0_usize;
            while !engine.is_finished() {
                let dt = dts[idx % dts.len()];
                idx += 1;
                let step = driver.step(dt, &cam, &sens, &engine);
                cam.apply_raw_mouse_delta(step.dx, step.dy, sens.app_sensitivity());
                if let Some(ElementState::Pressed) = step.mouse_button {
                    let _ = engine.handle_shot(&cam.ray(), elapsed_ns);
                }
                engine.tick(dt);
                elapsed_ns += (dt * 1_000_000_000.0) as u64;
            }
            engine.stats().shots
        };

        let uniform_shots = run_with_dts(&[0.016]);
        let jittered_shots =
            run_with_dts(&[0.007, 0.025, 0.011, 0.021, 0.009, 0.027, 0.014, 0.014]);
        assert!(
            uniform_shots.abs_diff(jittered_shots) <= 1,
            "shot cadence drifted under frame jitter: uniform={uniform_shots}, jittered={jittered_shots}"
        );
        assert!(
            uniform_shots >= 29,
            "expected ~30 shots over 1.5s at 50ms cooldown, got {uniform_shots}"
        );
    }
}
