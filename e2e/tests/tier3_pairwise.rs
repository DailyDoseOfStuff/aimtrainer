use std::fs;
use std::time::Duration;

use aimtrainer_e2e::ref_math::{GamePreset, assert_approx_eq, assert_vec3_approx_eq};
use aimtrainer_e2e::runner::{TempTestDir, run_cli, run_scripted};
use aimtrainer_e2e::schema::{
    AppConfigFile, ColorConfigValue, EvalSensOutput, normalize_game_name, normalize_present_mode,
    normalize_scenario_name, validate_f12_memory_schema, validate_f13_analytics_schema,
};

const CLI_TIMEOUT: Duration = Duration::from_secs(15);
const GPU_TIMEOUT: Duration = Duration::from_secs(30);

fn eval_sens(args: &[&str]) -> EvalSensOutput {
    let mut full = vec!["--eval-sens-json"];
    full.extend_from_slice(args);
    let out = run_cli(&full, CLI_TIMEOUT);
    assert!(
        out.success,
        "--eval-sens-json {:?} failed (exit {:?})\n{}",
        full, out.status_code, out.stderr
    );
    serde_json::from_str::<EvalSensOutput>(out.stdout.trim())
        .unwrap_or_else(|e| panic!("Bad JSON for {:?}: {e}\n{}", full, out.stdout))
}

#[test]
fn t3_01_valorant_gridshot_aim_hits_immediate_800dpi_fov103() {
    let dir = TempTestDir::new("t3_01");
    let tel = dir.child("tel.json");
    let (_, r, _) = run_scripted(
        [
            "--game",
            "valorant",
            "--sens",
            "0.35",
            "--dpi",
            "800",
            "--fov",
            "103",
            "--scenario",
            "gridshot",
            "--scripted-profile",
            "aim-hits",
            "--present-mode",
            "immediate",
            "--duration",
            "1.5",
        ],
        &tel,
        GPU_TIMEOUT,
    );
    assert_approx_eq(
        r.conversion_factor,
        GamePreset::Valorant.conversion_factor(),
        1e-6,
        "t3_01_cf",
    );
    assert_approx_eq(
        r.cm_per_360,
        GamePreset::Valorant.cm_per_360(0.35, 800.0),
        1e-6,
        "t3_01_cm360",
    );
    assert!(r.stats.hits > 0);
    assert_eq!(normalize_present_mode(&r.present_mode), "immediate");
}

#[test]
fn t3_02_overwatch_flick_mixed_mailbox_1600dpi_invert_y() {
    let dir = TempTestDir::new("t3_02");
    let tel = dir.child("tel.json");
    let (_, r, _) = run_scripted(
        [
            "--game",
            "overwatch",
            "--sens",
            "5.0",
            "--dpi",
            "1600",
            "--invert-y",
            "--scenario",
            "flick",
            "--scripted-profile",
            "mixed",
            "--present-mode",
            "mailbox",
            "--duration",
            "1.5",
        ],
        &tel,
        GPU_TIMEOUT,
    );
    assert_approx_eq(r.conversion_factor, 0.3, 1e-6, "t3_02_cf");
    assert_approx_eq(
        r.cm_per_360,
        GamePreset::Overwatch.cm_per_360(5.0, 1600.0),
        1e-6,
        "t3_02_cm360",
    );
    assert!(r.stats.hits > 0 && r.stats.misses > 0);
}

#[test]
fn t3_03_cs2_microshot_aim_hits_fifo_400dpi_fov90() {
    let dir = TempTestDir::new("t3_03");
    let tel = dir.child("tel.json");
    let (_, r, _) = run_scripted(
        [
            "--game",
            "cs2",
            "--sens",
            "1.5",
            "--dpi",
            "400",
            "--fov",
            "90",
            "--scenario",
            "microshot",
            "--scripted-profile",
            "aim-hits",
            "--present-mode",
            "fifo",
            "--duration",
            "1.5",
        ],
        &tel,
        GPU_TIMEOUT,
    );
    assert_approx_eq(r.conversion_factor, 1.0, 1e-6, "t3_03_cf");
    assert_approx_eq(
        r.cm_per_360,
        GamePreset::Cs2.cm_per_360(1.5, 400.0),
        1e-6,
        "t3_03_cm360",
    );
    assert_eq!(normalize_present_mode(&r.present_mode), "fifo");
    assert!(r.stats.hits > 0);
}

#[test]
fn t3_04_apex_tracking_mixed_immediate_1200dpi_config() {
    let dir = TempTestDir::new("t3_04");
    let cfg_path = dir.child("apex.json");
    let tel = dir.child("tel.json");
    let cfg = AppConfigFile {
        game: Some("apex".to_string()),
        in_game_sens: Some(2.0),
        dpi: Some(1200.0),
        scenario: Some("tracking".to_string()),
        present_mode: Some("immediate".to_string()),
        ..Default::default()
    };
    fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap()).unwrap();
    let cfg_str = cfg_path.to_string_lossy().into_owned();

    let (_, r, _) = run_scripted(
        [
            "--config",
            &cfg_str,
            "--scripted-profile",
            "mixed",
            "--duration",
            "1.5",
        ],
        &tel,
        GPU_TIMEOUT,
    );
    assert_eq!(normalize_game_name(&r.game), "apex");
    assert_eq!(normalize_scenario_name(&r.scenario), "tracking");
    assert_approx_eq(r.conversion_factor, 1.0, 1e-6, "t3_04_cf");
    assert_approx_eq(
        r.cm_per_360,
        GamePreset::ApexLegends.cm_per_360(2.0, 1200.0),
        1e-6,
        "t3_04_cm360",
    );
    assert!(r.stats.elapsed_secs >= 1.0);
    assert!((0.0..=100.0).contains(&r.stats.accuracy_pct));
}

#[test]
fn t3_05_quake_gridshot_rapid_turn_immediate_3200dpi_invert_y() {
    let dir = TempTestDir::new("t3_05");
    let tel = dir.child("tel.json");
    let (_, r, _) = run_scripted(
        [
            "--game",
            "quake",
            "--sens",
            "1.2",
            "--dpi",
            "3200",
            "--invert-y",
            "--scenario",
            "gridshot",
            "--scripted-profile",
            "rapid-turn",
            "--present-mode",
            "immediate",
            "--duration",
            "1.5",
        ],
        &tel,
        GPU_TIMEOUT,
    );
    assert_approx_eq(r.conversion_factor, 1.0, 1e-6, "t3_05_cf");
    assert_approx_eq(
        r.cm_per_360,
        GamePreset::Quake.cm_per_360(1.2, 3200.0),
        1e-6,
        "t3_05_cm360",
    );
    assert!(r.telemetry.max_frame_ms < 100.0);
}

#[test]
fn t3_06_cod_flick_miss_only_fifo_800dpi_fov120() {
    let dir = TempTestDir::new("t3_06");
    let tel = dir.child("tel.json");
    let (_, r, _) = run_scripted(
        [
            "--game",
            "cod",
            "--sens",
            "6.0",
            "--dpi",
            "800",
            "--fov",
            "120",
            "--scenario",
            "flick",
            "--scripted-profile",
            "miss-only",
            "--present-mode",
            "fifo",
            "--duration",
            "1.5",
        ],
        &tel,
        GPU_TIMEOUT,
    );
    assert_approx_eq(r.conversion_factor, 0.3, 1e-6, "t3_06_cf");
    assert_approx_eq(
        r.cm_per_360,
        GamePreset::CallOfDuty.cm_per_360(6.0, 800.0),
        1e-6,
        "t3_06_cm360",
    );
    assert_eq!(r.stats.hits, 0);
    assert!(r.stats.misses > 0);
}

#[test]
fn t3_07_fortnite_microshot_sens_sweep_immediate_800dpi() {
    let dir = TempTestDir::new("t3_07");
    let tel = dir.child("tel.json");
    let (_, r, _) = run_scripted(
        [
            "--game",
            "fortnite",
            "--sens",
            "10.0",
            "--dpi",
            "800",
            "--scenario",
            "microshot",
            "--scripted-profile",
            "sens-sweep",
            "--present-mode",
            "immediate",
            "--duration",
            "1.5",
        ],
        &tel,
        GPU_TIMEOUT,
    );
    assert_approx_eq(
        r.conversion_factor,
        GamePreset::Fortnite.conversion_factor(),
        1e-6,
        "t3_07_cf",
    );
    assert_approx_eq(
        r.cm_per_360,
        GamePreset::Fortnite.cm_per_360(10.0, 800.0),
        1e-6,
        "t3_07_cm360",
    );
    assert!(r.telemetry.sample_count > 0);
}

#[test]
fn t3_08_r6s_custom_mult_tracking_aim_hits_mailbox_invert_y() {
    let dir = TempTestDir::new("t3_08");
    let tel = dir.child("tel.json");
    let preset = GamePreset::RainbowSixSiege {
        multiplier: 0.00223,
    };
    let (_, r, _) = run_scripted(
        [
            "--game",
            "r6s",
            "--r6-multiplier",
            "0.00223",
            "--sens",
            "36",
            "--dpi",
            "800",
            "--invert-y",
            "--scenario",
            "tracking",
            "--scripted-profile",
            "aim-hits",
            "--present-mode",
            "mailbox",
            "--duration",
            "1.5",
        ],
        &tel,
        GPU_TIMEOUT,
    );
    assert_approx_eq(
        r.conversion_factor,
        preset.conversion_factor(),
        1e-6,
        "t3_08_cf",
    );
    assert_approx_eq(
        r.cm_per_360,
        preset.cm_per_360(36.0, 800.0),
        1e-6,
        "t3_08_cm360",
    );
    assert!(r.telemetry.sample_count > 0);
    assert!(r.stats.elapsed_secs >= 1.0);
}

#[test]
fn t3_09_raw_config_overridden_by_valorant_cli_sens_sweep() {
    let dir = TempTestDir::new("t3_09");
    let cfg_path = dir.child("raw.json");
    let tel = dir.child("tel.json");
    let cfg = AppConfigFile {
        game: Some("raw".to_string()),
        in_game_sens: Some(2.5),
        dpi: Some(1600.0),
        ..Default::default()
    };
    fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap()).unwrap();
    let cfg_str = cfg_path.to_string_lossy().into_owned();

    let (_, r, _) = run_scripted(
        [
            "--config",
            &cfg_str,
            "--game",
            "valorant",
            "--sens",
            "0.3",
            "--scenario",
            "gridshot",
            "--scripted-profile",
            "sens-sweep",
            "--present-mode",
            "immediate",
            "--duration",
            "1.5",
        ],
        &tel,
        GPU_TIMEOUT,
    );
    assert_eq!(normalize_game_name(&r.game), "valorant");
    assert_approx_eq(
        r.cm_per_360,
        GamePreset::Valorant.cm_per_360(0.3, 1600.0),
        1e-6,
        "t3_09_cm360",
    );
}

#[test]
fn t3_10_cross_game_parity_valorant_cs2_overwatch_fortnite() {
    let cases = [
        ("valorant", "0.3"),
        ("cs2", "0.9545454545454546"),
        ("overwatch", "3.1818181818181817"),
        ("fortnite", "3.78"),
    ];
    let mut outputs = Vec::with_capacity(cases.len());
    for (game, sens) in cases {
        let out = eval_sens(&[
            "--game",
            game,
            "--sens",
            sens,
            "--dpi",
            "800",
            "--dx",
            "500",
            "--dy",
            "-250",
            "--invert-y",
        ]);
        assert_approx_eq(out.deg_per_count, 0.021, 1e-6, &format!("{game}_dpc"));
        assert_approx_eq(
            out.cm_per_360,
            54.42857142857143,
            1e-6,
            &format!("{game}_cm360"),
        );
        assert_approx_eq(out.delta_yaw_deg, 10.5, 1e-6, &format!("{game}_yaw"));
        assert_approx_eq(out.delta_pitch_deg, -5.25, 1e-6, &format!("{game}_pitch"));
        outputs.push(out);
    }
    let baseline = outputs[0].forward;
    for out in &outputs[1..] {
        assert_vec3_approx_eq(out.forward, baseline, 1e-6, "cross_game_fwd");
    }
}

#[test]
fn t3_11_valorant_tracking_rapid_turn_immediate_seed1337() {
    let dir = TempTestDir::new("t3_11");
    let tel = dir.child("tel.json");
    let (_, r, _) = run_scripted(
        [
            "--game",
            "valorant",
            "--scenario",
            "tracking",
            "--scripted-profile",
            "rapid-turn",
            "--present-mode",
            "immediate",
            "--seed",
            "1337",
            "--duration",
            "2.0",
        ],
        &tel,
        GPU_TIMEOUT,
    );
    assert!(r.telemetry.fps > 60.0);
    assert!(r.telemetry.sample_count > 0);
}

#[test]
fn t3_12_full_json_config_overwatch_gridshot_immediate() {
    let dir = TempTestDir::new("t3_12");
    let cfg_path = dir.child("full_cfg.json");
    let tel = dir.child("tel.json");
    let cfg = AppConfigFile {
        game: Some("overwatch".to_string()),
        in_game_sens: Some(5.0),
        dpi: Some(800.0),
        fov_deg: Some(103.0),
        invert_y: Some(true),
        scenario: Some("gridshot".to_string()),
        present_mode: Some("immediate".to_string()),
        ..Default::default()
    };
    fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap()).unwrap();
    let cfg_str = cfg_path.to_string_lossy().into_owned();

    let (_, r, _) = run_scripted(
        ["--config", &cfg_str, "--duration", "1.5"],
        &tel,
        GPU_TIMEOUT,
    );
    assert_eq!(normalize_game_name(&r.game), "overwatch");
    assert_eq!(normalize_scenario_name(&r.scenario), "gridshot");
    assert_eq!(normalize_present_mode(&r.present_mode), "immediate");
    assert_approx_eq(
        r.cm_per_360,
        GamePreset::Overwatch.cm_per_360(5.0, 800.0),
        1e-6,
        "t3_12_cm360",
    );

    let eval_out = eval_sens(&["--config", &cfg_str, "--dx", "0", "--dy", "-200"]);
    assert!(
        eval_out.delta_pitch_deg < 0.0,
        "Expected invert_y: true in JSON config to flip delta_pitch_deg < 0 on -dy, got {}",
        eval_out.delta_pitch_deg
    );
    assert!(
        eval_out.forward[1] < 0.0,
        "Expected invert_y: true in JSON config to flip forward[1] < 0 on -dy, got {:?}",
        eval_out.forward
    );
}

#[test]
fn t3_13_aimlab_controlstrafes_xy_sens_ads_immediate() {
    let dir = TempTestDir::new("t3_13");
    let tel = dir.child("tel.json");
    let (_, r, raw) = run_scripted(
        [
            "--game",
            "aimlab",
            "--sens-x",
            "0.4",
            "--sens-y",
            "0.6",
            "--ads-enabled=true",
            "--zoom-fov",
            "70",
            "--scenario",
            "controlstrafes",
            "--scripted-profile",
            "aim-hits",
            "--present-mode",
            "immediate",
            "--duration",
            "1.5",
        ],
        &tel,
        GPU_TIMEOUT,
    );
    assert_eq!(normalize_game_name(&r.game), "aimlab");
    assert_eq!(normalize_scenario_name(&r.scenario), "controlstrafes");
    assert_eq!(normalize_present_mode(&r.present_mode), "immediate");
    assert_approx_eq(r.sens_x.expect("sens_x"), 0.4, 1e-9, "t3_13_sx");
    assert_approx_eq(r.sens_y.expect("sens_y"), 0.6, 1e-9, "t3_13_sy");
    assert_eq!(r.ads_enabled, Some(true));
    let _ = validate_f12_memory_schema(&raw, &r);
    let sc = validate_f13_analytics_schema(&raw, &r);
    assert!(sc.headshots > 0);
}

#[test]
fn t3_14_valorant_sixshot_cosmetics_crosshair_bom_config_cli_override() {
    let dir = TempTestDir::new("t3_14");
    let cfg_path = dir.child("cosmetic_bom.json");
    let tel = dir.child("tel.json");

    let cfg = AppConfigFile {
        game: Some("valorant".to_string()),
        in_game_sens: Some(0.3),
        scenario: Some("gridshot".to_string()),
        post_processing_fx: Some(true),
        max_queued_frames: Some(2),
        crosshair_dot: Some(true),
        crosshair_color: Some(ColorConfigValue::Str("#00FFFFFF".to_string())),
        target_color: Some(ColorConfigValue::Str("#FF4422".to_string())),
        arena_floor_tint: Some(ColorConfigValue::Rgba([0.9, 0.9, 1.0, 1.2])),
        ..Default::default()
    };
    let mut bom = vec![0xEF_u8, 0xBB, 0xBF];
    bom.extend_from_slice(serde_json::to_string_pretty(&cfg).unwrap().as_bytes());
    fs::write(&cfg_path, bom).unwrap();
    let cfg_str = cfg_path.to_string_lossy().into_owned();

    let (_, r, raw) = run_scripted(
        [
            "--config",
            &cfg_str,
            "--scenario",
            "sixshot",
            "--scripted-profile",
            "mixed",
            "--duration",
            "1.5",
        ],
        &tel,
        GPU_TIMEOUT,
    );
    assert_eq!(normalize_game_name(&r.game), "valorant");
    assert_eq!(normalize_scenario_name(&r.scenario), "sixshot");
    let mem = validate_f12_memory_schema(&raw, &r);
    assert!(mem.vram_stats.render_target_bytes > 8_000_000);
    let sc = validate_f13_analytics_schema(&raw, &r);
    assert!(sc.flick_error.sample_count > 0);
    assert_eq!(sc.miss_sectors.total(), r.stats.misses);
}

#[test]
fn t3_15_smooth_pill_randomizer_tracking_metrics_mailbox() {
    let dir = TempTestDir::new("t3_15");
    let tel = dir.child("tel.json");
    let (_, r, raw) = run_scripted(
        [
            "--game",
            "cs2",
            "--sens",
            "1.2",
            "--scenario",
            "smooth_pill",
            "--scripted-profile",
            "mixed",
            "--sens-randomizer=true",
            "--rand-seed",
            "123",
            "--present-mode",
            "mailbox",
            "--duration",
            "1.5",
        ],
        &tel,
        GPU_TIMEOUT,
    );
    assert_eq!(normalize_scenario_name(&r.scenario), "smooth_pill");
    assert_eq!(r.randomizer_enabled, Some(true));
    let _ = validate_f12_memory_schema(&raw, &r);
    let sc = validate_f13_analytics_schema(&raw, &r);
    assert!(sc.tracking.otr > 0.0 && sc.tracking.otr < 1.0);
    assert!(sc.tracking.avg_time_on_ms > 0.0);
    assert!(sc.tracking.smoothness > 0.0);
}

#[test]
fn t3_16_multiclick_and_target_switch_r6s_fps_limit_memory() {
    let dir = TempTestDir::new("t3_16");
    let preset = GamePreset::RainbowSixSiege {
        multiplier: 0.00223,
    };

    let tel_mc = dir.child("mc.json");
    let (_, r_mc, raw_mc) = run_scripted(
        [
            "--game",
            "r6s",
            "--r6-multiplier",
            "0.00223",
            "--sens",
            "36",
            "--scenario",
            "multiclick",
            "--scripted-profile",
            "aim-hits",
            "--fps-limit",
            "120",
            "--max-queued-frames",
            "1",
            "--duration",
            "1.5",
        ],
        &tel_mc,
        GPU_TIMEOUT,
    );
    assert_approx_eq(
        r_mc.cm_per_360,
        preset.cm_per_360(36.0, 800.0),
        1e-6,
        "t3_16_cm",
    );
    let _ = validate_f12_memory_schema(&raw_mc, &r_mc);
    let sc_mc = validate_f13_analytics_schema(&raw_mc, &r_mc);
    assert!(sc_mc.headshots > 0);

    let tel_ts = dir.child("ts.json");
    let (_, r_ts, raw_ts) = run_scripted(
        [
            "--game",
            "r6s",
            "--r6-multiplier",
            "0.00223",
            "--sens",
            "36",
            "--scenario",
            "target_switch",
            "--scripted-profile",
            "mixed",
            "--fps-limit",
            "120",
            "--max-queued-frames",
            "1",
            "--duration",
            "1.5",
        ],
        &tel_ts,
        GPU_TIMEOUT,
    );
    let _ = validate_f12_memory_schema(&raw_ts, &r_ts);
    let sc_ts = validate_f13_analytics_schema(&raw_ts, &r_ts);
    assert!(sc_ts.kill_total > 0);
}
