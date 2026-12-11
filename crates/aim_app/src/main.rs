mod app;
mod audio;
mod config;
mod menu;
mod monitor;
mod pacing;
mod raw_input;
mod scripted;
mod theme;

use crate::config::{CliMode, help_text, parse_and_load_interactive};
use aim_core::camera::{Camera, focal_length_zoom_scale};
use aim_core::hit::Ray;
use aim_core::scenario::{BatteryPhase, CalibrationBattery, ScorecardMetrics, SessionStats};
use aim_core::sensitivity::{APP_YAW_DEG_PER_COUNT, GameId, SensitivityConfig};
use glam::DVec3;
use serde::Serialize;
use std::env;
use std::process;

#[derive(Debug, Serialize)]
struct GameEntry {
    game: &'static str,
    display_name: &'static str,
    game_yaw: f64,
    conversion_factor: f64,
}

#[derive(Debug, Serialize)]
struct ListGamesOutput {
    app_yaw: f64,
    games: Vec<GameEntry>,
}

#[derive(Debug, Serialize)]
struct EvalSensOutput {
    game: &'static str,
    in_game_sens: f64,
    app_yaw: f64,
    game_yaw: f64,
    conversion_factor: f64,
    app_sens: f64,
    deg_per_count: f64,
    cm_per_360: f64,
    delta_yaw_deg: f64,
    delta_pitch_deg: f64,
    forward: [f64; 3],
    // Additive F13 X/Y, FOV & ADS fields
    in_game_sens_x: f64,
    in_game_sens_y: f64,
    app_sens_x: f64,
    app_sens_y: f64,
    ads_active: bool,
    ads_sens_x: f64,
    ads_sens_y: f64,
    zoom_fov_deg: f64,
    ads_focal_scale: f64,
    effective_ads_sens_x: f64,
    effective_ads_sens_y: f64,
    vertical_fov_deg: f64,
    active_fov_deg: f64,
}

fn build_list_games_json() -> Result<String, String> {
    let games = GameId::ALL_PRESETS
        .iter()
        .map(|g| GameEntry {
            game: g.cli_name(),
            display_name: g.display_name(),
            game_yaw: g.yaw_deg_per_count(),
            conversion_factor: g.conversion_factor(),
        })
        .collect();
    let payload = ListGamesOutput {
        app_yaw: APP_YAW_DEG_PER_COUNT,
        games,
    };
    serde_json::to_string_pretty(&payload)
        .map_err(|e| format!("failed to serialize --list-games JSON: {e}"))
}

fn build_eval_sens_json(
    sens: &SensitivityConfig,
    dx: f64,
    dy: f64,
    ads_active: bool,
) -> Result<String, String> {
    sens.validate().map_err(|e| e.to_string())?;
    let ads_active = ads_active && sens.ads.enabled;
    let mut camera = Camera::from_sensitivity_config(DVec3::new(0.0, 1.6, 0.0), sens);
    camera.sync_from_sensitivity_config(sens, ads_active);
    let (active_ax, active_ay) = sens.app_sensitivity_xy(ads_active, 1.0);
    camera.apply_raw_mouse_delta_xy(dx, dy, active_ax, active_ay);
    let forward = camera.forward();
    let ads_focal_scale = if sens.ads.focal_length_scaling {
        focal_length_zoom_scale(sens.fov_deg, sens.ads.zoom_fov_deg)
    } else {
        1.0
    };
    let (eff_ads_x, eff_ads_y) = sens.app_sensitivity_xy(true, 1.0);
    let payload = EvalSensOutput {
        game: sens.game.cli_name(),
        in_game_sens: sens.in_game_sens,
        app_yaw: APP_YAW_DEG_PER_COUNT,
        game_yaw: sens.game.yaw_deg_per_count(),
        conversion_factor: sens.conversion_factor(),
        app_sens: sens.app_sensitivity(),
        deg_per_count: sens.deg_per_count(),
        cm_per_360: sens.cm_per_360(),
        delta_yaw_deg: camera.yaw_rad.to_degrees(),
        delta_pitch_deg: camera.pitch_rad.to_degrees(),
        forward: [forward.x, forward.y, forward.z],
        in_game_sens_x: sens.effective_sens_x(),
        in_game_sens_y: sens.effective_sens_y(),
        app_sens_x: active_ax,
        app_sens_y: active_ay,
        ads_active,
        ads_sens_x: sens
            .ads
            .ads_sens_x
            .unwrap_or_else(|| sens.effective_sens_x()),
        ads_sens_y: sens
            .ads
            .ads_sens_y
            .unwrap_or_else(|| sens.effective_sens_y()),
        zoom_fov_deg: sens.ads.zoom_fov_deg,
        ads_focal_scale,
        effective_ads_sens_x: eff_ads_x,
        effective_ads_sens_y: eff_ads_y,
        vertical_fov_deg: sens.vertical_fov_deg(),
        active_fov_deg: sens.active_fov_deg(ads_active),
    };
    serde_json::to_string_pretty(&payload)
        .map_err(|e| format!("failed to serialize --eval-sens-json output: {e}"))
}

#[derive(Debug, Serialize)]
struct BatteryProbeReport {
    phase: BatteryPhase,
    duration_secs: f64,
    stats: SessionStats,
    scorecard: ScorecardMetrics,
}

#[derive(Debug, Serialize)]
struct WashoutReport {
    required_clicks: u32,
    required_secs: f64,
    clicks_discarded: u32,
    elapsed_secs: f64,
}

#[derive(Debug, Serialize)]
struct CalibrationBatteryOutput {
    step_ratio: f64,
    seed: u64,
    complete: bool,
    simulated_steps: usize,
    washout: WashoutReport,
    probes: Vec<BatteryProbeReport>,
    stats: SessionStats,
    scorecard: ScorecardMetrics,
}

/// Deterministically drive a `CalibrationBattery` with a synthetic perfect aimer and report each
/// probe phase. Used by `--calibration-battery` so the battery is reachable without the UI.
fn run_calibration_battery(step_ratio: f64, seed: u64) -> Result<String, String> {
    const DT_SECS: f64 = 1.0 / 240.0;
    const SHOT_INTERVAL_SECS: f64 = 0.125;
    const MAX_STEPS: usize = 240 * 360;
    const EYE: DVec3 = DVec3::new(0.0, 1.6, 0.0);

    let is_probe = |phase: BatteryPhase| {
        matches!(
            phase,
            BatteryPhase::PhaseAMicroClick
                | BatteryPhase::PhaseBWideSwitch
                | BatteryPhase::PhaseCReactiveStrafe
        )
    };

    let mut battery = CalibrationBattery::new(step_ratio, seed);
    let mut probes = Vec::new();
    let mut last_phase = battery.phase();
    let mut snap_stats = *battery.stats();
    let mut snap_scorecard = battery.scorecard();
    let mut snap_elapsed = battery.phase_elapsed_secs();
    let mut shot_cooldown = 0.0_f64;
    let mut now_ns = 0_u64;
    let mut simulated_steps = 0_usize;

    while !battery.is_complete() && simulated_steps < MAX_STEPS {
        let phase = battery.phase();
        if is_probe(phase) {
            snap_stats = *battery.stats();
            snap_scorecard = battery.scorecard();
            snap_elapsed = battery.phase_elapsed_secs();
        }

        let target = battery.targets().first().map(|t| t.aim_point());
        let ray = match target {
            Some(point) => {
                let delta = point - EYE;
                let dir = if delta.length_squared() > 1e-12 {
                    delta.normalize()
                } else {
                    DVec3::NEG_Z
                };
                Ray { origin: EYE, dir }
            }
            None => Ray {
                origin: EYE,
                dir: DVec3::NEG_Z,
            },
        };

        shot_cooldown -= DT_SECS;
        if shot_cooldown <= 0.0 && (target.is_some() || phase == BatteryPhase::Washout) {
            battery.handle_shot(&ray, now_ns);
            shot_cooldown = SHOT_INTERVAL_SECS;
        }
        if phase == BatteryPhase::PhaseCReactiveStrafe {
            battery.handle_tracking_sample(&ray, DT_SECS, true);
        }

        battery.tick(DT_SECS);
        simulated_steps += 1;
        now_ns = now_ns.saturating_add((DT_SECS * 1e9) as u64);

        let next_phase = battery.phase();
        if next_phase != last_phase {
            if is_probe(last_phase) {
                probes.push(BatteryProbeReport {
                    phase: last_phase,
                    duration_secs: snap_elapsed,
                    stats: snap_stats,
                    scorecard: snap_scorecard,
                });
            }
            last_phase = next_phase;
        }
    }

    if battery.is_complete() && is_probe(last_phase) {
        probes.push(BatteryProbeReport {
            phase: last_phase,
            duration_secs: battery.phase_elapsed_secs(),
            stats: *battery.stats(),
            scorecard: battery.scorecard(),
        });
    }

    let washout = battery.washout();
    let output = CalibrationBatteryOutput {
        step_ratio,
        seed,
        complete: battery.is_complete(),
        simulated_steps,
        washout: WashoutReport {
            required_clicks: washout.required_clicks,
            required_secs: washout.required_secs,
            clicks_discarded: washout.clicks_discarded,
            elapsed_secs: washout.elapsed_secs,
        },
        probes,
        stats: *battery.stats(),
        scorecard: battery.scorecard(),
    };
    serde_json::to_string_pretty(&output)
        .map_err(|e| format!("failed to serialize --calibration-battery output: {e}"))
}

fn run_cli(args: &[String]) -> Result<(), String> {
    let cfg = parse_and_load_interactive(args).map_err(|e| e.to_string())?;
    match cfg.mode {
        CliMode::Help => {
            println!("{}", help_text());
            Ok(())
        }
        CliMode::ListGames => {
            let json = build_list_games_json()?;
            println!("{json}");
            Ok(())
        }
        CliMode::EvalSensJson => {
            let json = build_eval_sens_json(&cfg.sensitivity, cfg.dx, cfg.dy, cfg.ads_active)?;
            println!("{json}");
            Ok(())
        }
        CliMode::CalibrationBattery => {
            let json = run_calibration_battery(cfg.battery_step_ratio, cfg.scenario.seed)?;
            println!("{json}");
            Ok(())
        }
        CliMode::Run => app::run(cfg),
    }
}

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    if let Err(err) = run_cli(&args) {
        eprintln!("aimtrainer error: {err}");
        process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::parse_and_load;
    use aim_core::sensitivity::AIMLAB_YAW_DEG_PER_COUNT;

    #[test]
    fn list_games_json_has_all_10_presets_at_full_precision() {
        let json = build_list_games_json().unwrap();
        let val: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(val["app_yaw"].as_f64().unwrap(), APP_YAW_DEG_PER_COUNT);
        let games = val["games"].as_array().unwrap();
        assert_eq!(games.len(), 10);
        let valorant = games.iter().find(|g| g["game"] == "valorant").unwrap();
        assert!((valorant["conversion_factor"].as_f64().unwrap() - (0.07 / 0.022)).abs() < 1e-12);
        let aimlab = games.iter().find(|g| g["game"] == "aimlab").unwrap();
        assert!((aimlab["game_yaw"].as_f64().unwrap() - AIMLAB_YAW_DEG_PER_COUNT).abs() < 1e-12);
        assert!(
            (aimlab["conversion_factor"].as_f64().unwrap()
                - (AIMLAB_YAW_DEG_PER_COUNT / APP_YAW_DEG_PER_COUNT))
                .abs()
                < 1e-12
        );
        let r6s = games.iter().find(|g| g["game"] == "r6s").unwrap();
        let expected_r6s_yaw = 0.0001 * 180.0 / std::f64::consts::PI;
        assert!((r6s["game_yaw"].as_f64().unwrap() - expected_r6s_yaw).abs() < 1e-12);
    }

    #[test]
    fn eval_sens_json_matches_camera_and_sensitivity_math() {
        let sens = SensitivityConfig::try_new(GameId::Valorant, 0.3, 800.0, 103.0, false).unwrap();
        let json = build_eval_sens_json(&sens, -500.0, -50.0, false).unwrap();
        let val: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(val["game"].as_str().unwrap(), "valorant");
        assert_eq!(val["in_game_sens"].as_f64().unwrap(), 0.3);
        assert!((val["cm_per_360"].as_f64().unwrap() - 54.42857142857143).abs() < 1e-9);
        // -500 * 0.3 * 0.07 = -10.5 deg -> wrapped to 349.5 deg
        assert!((val["delta_yaw_deg"].as_f64().unwrap() - 349.5).abs() < 1e-9);
        // -(-50) * 0.3 * 0.07 = +1.05 deg
        assert!((val["delta_pitch_deg"].as_f64().unwrap() - 1.05).abs() < 1e-9);
        assert!((val["vertical_fov_deg"].as_f64().unwrap() - 70.5328).abs() < 1e-3);
        assert!(!val["ads_active"].as_bool().unwrap());
        let fwd = val["forward"].as_array().unwrap();
        assert_eq!(fwd.len(), 3);
        let fx = fwd[0].as_f64().unwrap();
        let fy = fwd[1].as_f64().unwrap();
        let fz = fwd[2].as_f64().unwrap();
        assert!((fx * fx + fy * fy + fz * fz - 1.0).abs() < 1e-12);
        assert!(fx < 0.0);
        assert!(fy > 0.0);
        assert!(fz < 0.0);

        // X/Y + ADS focal scaling check
        let mut xy_sens = sens;
        xy_sens.sens_x = Some(0.4);
        xy_sens.sens_y = Some(0.2);
        xy_sens.ads.zoom_fov_deg = 60.0;
        let ads_json = build_eval_sens_json(&xy_sens, 100.0, -100.0, true).unwrap();
        let ads_val: serde_json::Value = serde_json::from_str(&ads_json).unwrap();
        assert!(ads_val["ads_active"].as_bool().unwrap());
        assert_eq!(ads_val["active_fov_deg"].as_f64().unwrap(), 60.0);
        let expected_scale = focal_length_zoom_scale(103.0, 60.0);
        assert!((ads_val["ads_focal_scale"].as_f64().unwrap() - expected_scale).abs() < 1e-12);
        assert!(
            (ads_val["delta_yaw_deg"].as_f64().unwrap() - 100.0 * 0.4 * 0.07 * expected_scale)
                .abs()
                < 1e-9
        );
        assert!(
            (ads_val["delta_pitch_deg"].as_f64().unwrap() - 100.0 * 0.2 * 0.07 * expected_scale)
                .abs()
                < 1e-9
        );

        // When --ads is paired with --ads-enabled=false, ads_active in JSON must be false
        let cfg_disabled = parse_and_load(&[
            "--eval-sens-json".to_string(),
            "--game".to_string(),
            "valorant".to_string(),
            "--sens".to_string(),
            "0.3".to_string(),
            "--ads".to_string(),
            "--ads-enabled=false".to_string(),
            "--zoom-fov".to_string(),
            "60".to_string(),
            "--dx".to_string(),
            "100".to_string(),
        ])
        .unwrap();
        assert!(!cfg_disabled.ads_active);
        let disabled_json = build_eval_sens_json(
            &cfg_disabled.sensitivity,
            cfg_disabled.dx,
            cfg_disabled.dy,
            true,
        )
        .unwrap();
        let disabled_val: serde_json::Value = serde_json::from_str(&disabled_json).unwrap();
        assert!(!disabled_val["ads_active"].as_bool().unwrap());
        assert_eq!(disabled_val["active_fov_deg"].as_f64().unwrap(), 103.0);
        assert!(
            (disabled_val["app_sens_x"].as_f64().unwrap() - sens.app_sensitivity()).abs() < 1e-12
        );
    }

    #[test]
    fn calibration_battery_cli_report_is_deterministic_and_complete() {
        let first = run_calibration_battery(0.10, 7).unwrap();
        let second = run_calibration_battery(0.10, 7).unwrap();
        assert_eq!(first, second);

        let value: serde_json::Value = serde_json::from_str(&first).unwrap();
        assert!(value["complete"].as_bool().unwrap());
        let probes = value["probes"].as_array().unwrap();
        assert_eq!(probes.len(), 3);
        let phases: Vec<&str> = probes
            .iter()
            .map(|p| p["phase"].as_str().unwrap())
            .collect();
        assert_eq!(
            phases,
            vec![
                "phase_a_micro_click",
                "phase_b_wide_switch",
                "phase_c_reactive_strafe"
            ]
        );
        assert!(probes[0]["stats"]["shots"].as_u64().unwrap() > 0);
    }
}
