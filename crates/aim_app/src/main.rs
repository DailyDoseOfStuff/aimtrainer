mod app;
mod config;
mod scripted;

use crate::config::{CliMode, help_text, parse_and_load};
use aim_core::camera::Camera;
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

fn build_eval_sens_json(sens: &SensitivityConfig, dx: f64, dy: f64) -> Result<String, String> {
    sens.validate().map_err(|e| e.to_string())?;
    let mut camera = Camera::from_sensitivity_config(DVec3::new(0.0, 1.6, 0.0), sens);
    camera.apply_raw_mouse_delta(dx, dy, sens.app_sensitivity());
    let forward = camera.forward();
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
    };
    serde_json::to_string_pretty(&payload)
        .map_err(|e| format!("failed to serialize --eval-sens-json output: {e}"))
}

fn run_cli(args: &[String]) -> Result<(), String> {
    let cfg = parse_and_load(args).map_err(|e| e.to_string())?;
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
            let json = build_eval_sens_json(&cfg.sensitivity, cfg.dx, cfg.dy)?;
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

    #[test]
    fn list_games_json_has_all_9_presets_at_full_precision() {
        let json = build_list_games_json().unwrap();
        let val: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(val["app_yaw"].as_f64().unwrap(), APP_YAW_DEG_PER_COUNT);
        let games = val["games"].as_array().unwrap();
        assert_eq!(games.len(), 9);
        let valorant = games.iter().find(|g| g["game"] == "valorant").unwrap();
        assert!(
            (valorant["conversion_factor"].as_f64().unwrap() - (0.07 / 0.022)).abs() < 1e-12
        );
        let r6s = games.iter().find(|g| g["game"] == "r6s").unwrap();
        let expected_r6s_yaw = 0.0001 * 180.0 / std::f64::consts::PI;
        assert!((r6s["game_yaw"].as_f64().unwrap() - expected_r6s_yaw).abs() < 1e-12);
    }

    #[test]
    fn eval_sens_json_matches_camera_and_sensitivity_math() {
        let sens = SensitivityConfig::try_new(GameId::Valorant, 0.3, 800.0, 103.0, false).unwrap();
        let json = build_eval_sens_json(&sens, -500.0, -50.0).unwrap();
        let val: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(val["game"].as_str().unwrap(), "valorant");
        assert_eq!(val["in_game_sens"].as_f64().unwrap(), 0.3);
        assert!((val["cm_per_360"].as_f64().unwrap() - 54.42857142857143).abs() < 1e-9);
        // -500 * 0.3 * 0.07 = -10.5 deg -> wrapped to 349.5 deg
        assert!((val["delta_yaw_deg"].as_f64().unwrap() - 349.5).abs() < 1e-9);
        // -(-50) * 0.3 * 0.07 = +1.05 deg
        assert!((val["delta_pitch_deg"].as_f64().unwrap() - 1.05).abs() < 1e-9);
        let fwd = val["forward"].as_array().unwrap();
        assert_eq!(fwd.len(), 3);
        let fx = fwd[0].as_f64().unwrap();
        let fy = fwd[1].as_f64().unwrap();
        let fz = fwd[2].as_f64().unwrap();
        assert!((fx * fx + fy * fy + fz * fz - 1.0).abs() < 1e-12);
        assert!(fx < 0.0);
        assert!(fy > 0.0);
        assert!(fz < 0.0);
    }
}
