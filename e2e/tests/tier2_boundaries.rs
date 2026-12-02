use std::fs;
use std::time::Duration;

use aimtrainer_e2e::ref_math::{
    GamePreset, assert_approx_eq, assert_vec3_approx_eq, eval_camera_delta, vec3_norm,
};
use aimtrainer_e2e::runner::{
    ScriptedRunOptions, TempTestDir, run_cli, run_scripted, run_scripted_raw,
    run_scripted_raw_with_options,
};
use aimtrainer_e2e::schema::{
    AppConfigFile, ColorConfigValue, EvalSensOutput, validate_f12_memory_schema,
    validate_f13_analytics_schema, validate_telemetry_schema_strict,
};

const CLI_TIMEOUT: Duration = Duration::from_secs(15);
const GPU_TIMEOUT: Duration = Duration::from_secs(30);

fn assert_cli_fails(args: &[&str], label: &str) {
    let out = run_cli(args, CLI_TIMEOUT);
    assert!(
        !out.success,
        "{label}: expected non-zero exit for {:?}, got exit 0.\nstdout: {}\nstderr: {}",
        args, out.stdout, out.stderr
    );
    assert!(
        !out.stderr.trim().is_empty() || !out.stdout.trim().is_empty(),
        "{label}: expected diagnostic output on failure for {:?}",
        args
    );
}

fn eval_sens_ok(args: &[&str]) -> EvalSensOutput {
    let mut full = vec!["--eval-sens-json"];
    full.extend_from_slice(args);
    let out = run_cli(&full, CLI_TIMEOUT);
    assert!(
        out.success,
        "Expected success for {:?}, got exit {:?}\nstdout: {}\nstderr: {}",
        full, out.status_code, out.stdout, out.stderr
    );
    serde_json::from_str::<EvalSensOutput>(out.stdout.trim())
        .unwrap_or_else(|e| panic!("Invalid JSON from {:?}: {e}\n{}", full, out.stdout))
}

// ===== Area A: Sensitivity Boundaries & Negative (T2-A01..T2-A06) =====

#[test]
fn t2_a01_reject_zero_sens() {
    assert_cli_fails(
        &["--eval-sens-json", "--game", "valorant", "--sens", "0.0"],
        "t2_a01",
    );
}

#[test]
fn t2_a02_reject_negative_sens() {
    assert_cli_fails(
        &["--eval-sens-json", "--game", "valorant", "--sens", "-0.5"],
        "t2_a02",
    );
}

#[test]
fn t2_a03_reject_nan_and_inf_sens() {
    assert_cli_fails(
        &["--eval-sens-json", "--game", "valorant", "--sens", "NaN"],
        "t2_a03_nan",
    );
    assert_cli_fails(
        &["--eval-sens-json", "--game", "valorant", "--sens", "inf"],
        "t2_a03_inf",
    );
}

#[test]
fn t2_a04_reject_invalid_dpi_zero_negative_nan() {
    for bad in ["0.0", "-800", "NaN"] {
        assert_cli_fails(
            &[
                "--eval-sens-json",
                "--game",
                "valorant",
                "--sens",
                "0.3",
                "--dpi",
                bad,
            ],
            &format!("t2_a04_{bad}"),
        );
    }
}

#[test]
fn t2_a05_reject_invalid_r6_multiplier() {
    for bad in ["0.0", "-0.02", "NaN"] {
        assert_cli_fails(
            &[
                "--eval-sens-json",
                "--game",
                "r6s",
                "--sens",
                "10.0",
                "--r6-multiplier",
                bad,
            ],
            &format!("t2_a05_{bad}"),
        );
    }
}

#[test]
fn t2_a06_fortnite_sens_boundaries_and_zero_reject() {
    let min_ok = eval_sens_ok(&[
        "--game", "fortnite", "--sens", "1.0", "--dpi", "800", "--dx", "0", "--dy", "0",
    ]);
    assert_approx_eq(
        min_ok.cm_per_360,
        GamePreset::Fortnite.cm_per_360(1.0, 800.0),
        1e-6,
        "fn_1pct_cm360",
    );

    let max_ok = eval_sens_ok(&[
        "--game", "fortnite", "--sens", "100.0", "--dpi", "800", "--dx", "0", "--dy", "0",
    ]);
    assert_approx_eq(
        max_ok.cm_per_360,
        GamePreset::Fortnite.cm_per_360(100.0, 800.0),
        1e-6,
        "fn_100pct_cm360",
    );

    assert_cli_fails(
        &[
            "--eval-sens-json",
            "--game",
            "fortnite",
            "--sens",
            "0.0",
            "--dpi",
            "800",
        ],
        "t2_a06_zero",
    );
}

// ===== Area B: Camera Math Boundaries & Negative (T2-B01..T2-B05) =====

#[test]
fn t2_b01_camera_pitch_clamp_upward_89_deg() {
    let out = eval_sens_ok(&[
        "--game", "valorant", "--sens", "1.0", "--dx", "0", "--dy", "-10000",
    ]);
    assert_vec3_approx_eq(
        out.forward,
        [
            0.0,
            89.0_f64.to_radians().sin(),
            -89.0_f64.to_radians().cos(),
        ],
        1e-6,
        "up_clamp_fwd",
    );
    assert!(out.delta_pitch_deg.is_finite() && out.delta_pitch_deg > 0.0);
    // Ambiguity E4: accept either clamped 89.0 or raw linear delta (700.0)
    assert!(
        (out.delta_pitch_deg - 89.0).abs() < 1e-6 || (out.delta_pitch_deg - 700.0).abs() < 1e-3,
        "Unexpected delta_pitch_deg under extreme upward dy: {}",
        out.delta_pitch_deg
    );
}

#[test]
fn t2_b02_camera_pitch_clamp_downward_neg_89_deg() {
    let out = eval_sens_ok(&[
        "--game", "valorant", "--sens", "1.0", "--dx", "0", "--dy", "10000",
    ]);
    assert_vec3_approx_eq(
        out.forward,
        [
            0.0,
            -89.0_f64.to_radians().sin(),
            -89.0_f64.to_radians().cos(),
        ],
        1e-6,
        "down_clamp_fwd",
    );
    assert!(out.delta_pitch_deg.is_finite() && out.delta_pitch_deg < 0.0);
    assert!(
        (out.delta_pitch_deg + 89.0).abs() < 1e-6 || (out.delta_pitch_deg + 700.0).abs() < 1e-3,
        "Unexpected delta_pitch_deg under extreme downward dy: {}",
        out.delta_pitch_deg
    );
}

#[test]
fn t2_b03_camera_yaw_720_deg_wrap() {
    let out = eval_sens_ok(&[
        "--game",
        "cs2",
        "--sens",
        "1.0",
        "--dx",
        "32727.272727272728",
        "--dy",
        "0",
    ]);
    assert_vec3_approx_eq(out.forward, [0.0, 0.0, -1.0], 1e-4, "720_wrap_fwd");
    assert_approx_eq(vec3_norm(out.forward), 1.0, 1e-6, "720_wrap_norm");
}

#[test]
fn t2_b04_camera_zero_delta_identity_forward() {
    let out = eval_sens_ok(&[
        "--game", "valorant", "--sens", "0.35", "--dx", "0", "--dy", "0",
    ]);
    assert_approx_eq(out.delta_yaw_deg, 0.0, 1e-9, "zero_yaw");
    assert_approx_eq(out.delta_pitch_deg, 0.0, 1e-9, "zero_pitch");
    assert_vec3_approx_eq(out.forward, [0.0, 0.0, -1.0], 1e-9, "identity_fwd");
}

#[test]
fn t2_b05_negative_dx_dy_flags_accepted_and_nan_inf_rejected() {
    let out = eval_sens_ok(&[
        "--game", "valorant", "--sens", "0.3", "--dx", "-100", "--dy", "-50",
    ]);
    assert!(
        (out.delta_yaw_deg + 2.1).abs() < 1e-6 || (out.delta_yaw_deg - 357.9).abs() < 1e-6,
        "expected -2.1 or 357.9 deg yaw, got {}",
        out.delta_yaw_deg
    );
    assert!(
        out.delta_pitch_deg > 0.0,
        "expected positive pitch for -dy: {}",
        out.delta_pitch_deg
    );
    assert!(
        out.forward[0] < 0.0,
        "expected leftward forward[0] < 0 for -dx, got {:?}",
        out.forward
    );
    let expected = eval_camera_delta(
        GamePreset::Valorant.deg_per_count(0.3),
        -100.0,
        -50.0,
        false,
    );
    assert_vec3_approx_eq(out.forward, expected.forward, 1e-6, "neg_dx_dy_fwd");

    assert_cli_fails(
        &["--eval-sens-json", "--dx", "NaN", "--dy", "0"],
        "t2_b05_dx_nan",
    );
    assert_cli_fails(
        &["--eval-sens-json", "--dx", "0", "--dy", "inf"],
        "t2_b05_dy_inf",
    );
}

// ===== Area C: Scenarios & Hitreg Boundaries & Negative (T2-C01..T2-C05) =====

#[test]
fn t2_c01_reject_unknown_scenario() {
    let out = run_scripted_raw(
        ["--scenario", "deathmatch", "--duration", "0.5"],
        GPU_TIMEOUT,
    );
    assert!(
        !out.success,
        "Expected failure for unknown scenario 'deathmatch'"
    );
}

#[test]
fn t2_c02_reject_unknown_scripted_profile() {
    let out = run_scripted_raw(
        ["--scripted-profile", "wallhack", "--duration", "0.5"],
        GPU_TIMEOUT,
    );
    assert!(
        !out.success,
        "Expected failure for unknown profile 'wallhack'"
    );
}

#[test]
fn t2_c03_reject_zero_duration() {
    let out = run_scripted_raw(["--duration", "0.0"], GPU_TIMEOUT);
    assert!(!out.success, "Expected failure for --duration 0.0");
}

#[test]
fn t2_c04_reject_negative_and_nan_duration() {
    let neg = run_scripted_raw(["--duration", "-2.5"], GPU_TIMEOUT);
    assert!(!neg.success, "Expected failure for --duration -2.5");
    let nan = run_scripted_raw(["--duration", "NaN"], GPU_TIMEOUT);
    assert!(!nan.success, "Expected failure for --duration NaN");
}

#[test]
fn t2_c05_tiny_subsecond_duration_finite_stats() {
    let dir = TempTestDir::new("t2_c05");
    let tel = dir.child("tel.json");
    let (_, r, _) = run_scripted(
        [
            "--scenario",
            "gridshot",
            "--scripted-profile",
            "miss-only",
            "--duration",
            "0.1",
        ],
        &tel,
        GPU_TIMEOUT,
    );
    assert!(r.stats.accuracy_pct.is_finite());
    if r.stats.shots == 0 {
        assert_approx_eq(r.stats.accuracy_pct, 0.0, 1e-9, "zero_shots_acc");
    }
}

// ===== Area D: 3D Scripted Run & Present Mode Boundaries & Negative (T2-D01..T2-D05) =====

#[test]
fn t2_d01_reject_invalid_present_mode() {
    let out = run_scripted_raw(
        ["--present-mode", "vsync", "--duration", "0.5"],
        GPU_TIMEOUT,
    );
    assert!(!out.success, "Expected failure for --present-mode vsync");
}

#[test]
fn t2_d02_reject_unknown_game_in_eval_and_scripted() {
    assert_cli_fails(&["--eval-sens-json", "--game", "halo"], "t2_d02_eval");
    let out = run_scripted_raw(["--game", "halo", "--duration", "0.5"], GPU_TIMEOUT);
    assert!(!out.success, "Expected scripted failure for --game halo");
}

#[test]
fn t2_d03_extreme_valid_fovs_1_and_179() {
    let f1 = eval_sens_ok(&["--fov", "1.0", "--dx", "100", "--dy", "0"]);
    assert!(f1.deg_per_count.is_finite() && f1.delta_yaw_deg.is_finite());
    let f179 = eval_sens_ok(&["--fov", "179.0", "--dx", "100", "--dy", "0"]);
    assert!(f179.deg_per_count.is_finite() && f179.delta_yaw_deg.is_finite());
}

#[test]
fn t2_d04_reject_invalid_fovs_0_180_neg_nan() {
    for bad in ["0.0", "180.0", "-45.0", "NaN"] {
        assert_cli_fails(
            &["--eval-sens-json", "--fov", bad],
            &format!("t2_d04_{bad}"),
        );
    }
}

#[test]
fn t2_d05_consecutive_scripted_runs_clean_teardown() {
    let dir = TempTestDir::new("t2_d05");
    for i in 0..3 {
        let tel = dir.child(&format!("run_{i}.json"));
        let (_, r, _) = run_scripted(["--duration", "0.5"], &tel, GPU_TIMEOUT);
        assert!(r.telemetry.sample_count > 0, "Run {i} had 0 samples");
    }
}

// ===== Area E: Telemetry Boundaries & Negative (T2-E01..T2-E05) =====

#[test]
fn t2_e01_telemetry_missing_parent_dir_fails_cleanly() {
    let dir = TempTestDir::new("t2_e01");
    let blocking_file = dir.child("blocking_file");
    fs::write(&blocking_file, "not a directory").unwrap();
    let unwritable_tel = blocking_file.join("sub").join("out.json");
    let unwritable_str = unwritable_tel.to_string_lossy().into_owned();
    let out = run_scripted_raw(
        ["--duration", "0.5", "--telemetry-json", &unwritable_str],
        GPU_TIMEOUT,
    );
    assert!(
        !out.success,
        "Expected non-zero exit when telemetry path targets a child of a regular file"
    );
    assert!(
        !out.stderr.contains("panicked at"),
        "Binary panicked on unwritable telemetry path: {}",
        out.stderr
    );
}

#[test]
fn t2_e02_sustained_4s_immediate_ring_buffer_stress() {
    let dir = TempTestDir::new("t2_e02");
    let tel = dir.child("stress4s.json");
    let (_, r, _) = run_scripted(
        ["--present-mode", "immediate", "--duration", "4.0"],
        &tel,
        Duration::from_secs(40),
    );
    let t = &r.telemetry;
    assert!(t.sample_count > 100);
    assert!(
        t.p50_frame_ms <= t.p95_frame_ms
            && t.p95_frame_ms <= t.p99_frame_ms
            && t.p99_frame_ms <= t.max_frame_ms
    );
    assert!(t.fps > 0.0 && t.fps.is_finite());
}

fn assert_no_non_finite_string_tokens(val: &serde_json::Value, path: &str) {
    match val {
        serde_json::Value::String(s) => {
            let tok = s.trim().to_ascii_lowercase();
            assert!(
                !matches!(
                    tok.as_str(),
                    "nan"
                        | "-nan"
                        | "+nan"
                        | "inf"
                        | "+inf"
                        | "-inf"
                        | "infinity"
                        | "+infinity"
                        | "-infinity"
                ),
                "Non-finite string token '{s}' at JSON path '{path}'"
            );
        }
        serde_json::Value::Array(arr) => {
            for (idx, item) in arr.iter().enumerate() {
                assert_no_non_finite_string_tokens(item, &format!("{path}[{idx}]"));
            }
        }
        serde_json::Value::Object(map) => {
            for (k, v) in map {
                assert_no_non_finite_string_tokens(v, &format!("{path}.{k}"));
            }
        }
        _ => {}
    }
}

#[test]
fn t2_e03_very_short_run_zero_shots_finite_json() {
    let dir = TempTestDir::new("t2_e03");
    let tel = dir.child("tiny.json");
    let (_, _, raw) = run_scripted(
        ["--duration", "0.05", "--scripted-profile", "miss-only"],
        &tel,
        GPU_TIMEOUT,
    );
    let _ = validate_telemetry_schema_strict(&raw);
    let val: serde_json::Value =
        serde_json::from_str(&raw).expect("valid JSON from tiny scripted run");
    assert_no_non_finite_string_tokens(&val, "root");
}

#[test]
fn t2_e04_telemetry_path_with_spaces_and_parens() {
    let dir = TempTestDir::new("t2_e04");
    let tel = dir.child("telemetry with spaces (test).json");
    let (_, r, _) = run_scripted(["--duration", "0.5"], &tel, GPU_TIMEOUT);
    assert!(tel.is_file());
    assert!(r.telemetry.sample_count > 0);
}

#[test]
fn t2_e05_scripted_run_without_telemetry_json_succeeds() {
    let out = run_scripted_raw(["--duration", "0.5"], GPU_TIMEOUT);
    assert!(
        out.success,
        "Expected --scripted-run without --telemetry-json to succeed (exit {:?}):\nstdout: {}\nstderr: {}",
        out.status_code, out.stdout, out.stderr
    );
}

// ===== Area F: Config & CLI Contract Boundaries & Negative (T2-F01..T2-F06) =====

#[test]
fn t2_f01_reject_missing_config_file() {
    let dir = TempTestDir::new("t2_f01");
    let missing = dir.child("does_not_exist.json");
    let missing_str = missing.to_string_lossy().into_owned();
    assert_cli_fails(&["--config", &missing_str, "--eval-sens-json"], "t2_f01");
}

#[test]
fn t2_f02_reject_malformed_config_json() {
    let dir = TempTestDir::new("t2_f02");
    let bad = dir.child("broken.json");
    fs::write(&bad, "{ broken json").unwrap();
    let bad_str = bad.to_string_lossy().into_owned();
    assert_cli_fails(&["--config", &bad_str, "--eval-sens-json"], "t2_f02");
}

#[test]
fn t2_f03_empty_object_config_handled_cleanly() {
    let dir = TempTestDir::new("t2_f03");
    let empty_cfg = dir.child("empty.json");
    fs::write(&empty_cfg, "{}").unwrap();
    let cfg_str = empty_cfg.to_string_lossy().into_owned();
    let out = run_cli(["--config", &cfg_str, "--eval-sens-json"], CLI_TIMEOUT);
    if out.success {
        let parsed: EvalSensOutput = serde_json::from_str(out.stdout.trim())
            .expect("empty {} config succeeded so must emit valid EvalSensOutput JSON");
        assert!(parsed.cm_per_360.is_finite());
    } else {
        // Must exit cleanly with diagnostic, never panic
        assert!(
            !out.stderr.contains("panicked at"),
            "Binary panicked on {{}}: {}",
            out.stderr
        );
        assert!(
            !out.stderr.trim().is_empty() || !out.stdout.trim().is_empty(),
            "t2_f03: expected diagnostic output on failure for empty {{}} config"
        );
    }
}

#[test]
fn t2_f04_reject_invalid_values_in_config_json() {
    let dir = TempTestDir::new("t2_f04");
    let bad = dir.child("invalid_vals.json");
    fs::write(&bad, r#"{"game":"valorant","in_game_sens":-5.0,"dpi":800}"#).unwrap();
    let bad_str = bad.to_string_lossy().into_owned();
    assert_cli_fails(&["--config", &bad_str, "--eval-sens-json"], "t2_f04");
}

#[test]
fn t2_f05_reject_unknown_cli_flag() {
    assert_cli_fails(&["--does-not-exist", "123"], "t2_f05");
}

#[test]
fn t2_f06_reject_missing_flag_value() {
    assert_cli_fails(&["--game"], "t2_f06");
}

// ===== Area G: F12 + F13 Boundaries & Negative (T2-G01..T2-G06) =====

#[test]
fn t2_g01_reject_invalid_xy_sens_and_ads_params() {
    for args in [
        &["--eval-sens-json", "--sens-x", "0.0"][..],
        &["--eval-sens-json", "--sens-x", "-0.5"][..],
        &["--eval-sens-json", "--sens-y", "NaN"][..],
        &["--eval-sens-json", "--ads-sens-x", "-1.0"][..],
        &["--eval-sens-json", "--ads-sens-y", "0.0"][..],
        &["--eval-sens-json", "--ads-multiplier", "0.0"][..],
        &["--eval-sens-json", "--zoom-fov", "0.0"][..],
        &["--eval-sens-json", "--zoom-fov", "180.0"][..],
        &["--eval-sens-json", "--zoom-fov", "NaN"][..],
    ] {
        assert_cli_fails(args, &format!("t2_g01_cli_{args:?}"));
    }

    let dir = TempTestDir::new("t2_g01");
    for (idx, body) in [
        r#"{"sens_x": -0.1}"#,
        r#"{"ads_multiplier": 0.0}"#,
        r#"{"zoom_fov_deg": 200.0}"#,
    ]
    .iter()
    .enumerate()
    {
        let cfg = dir.child(&format!("bad_{idx}.json"));
        fs::write(&cfg, body).unwrap();
        let cfg_str = cfg.to_string_lossy().into_owned();
        assert_cli_fails(
            &["--config", &cfg_str, "--eval-sens-json"],
            &format!("t2_g01_json_{idx}"),
        );
    }
}

#[test]
fn t2_g02_reject_invalid_randomizer_params() {
    assert_cli_fails(
        &[
            "--eval-sens-json",
            "--sens-randomizer=true",
            "--rand-min-mult",
            "2.0",
            "--rand-max-mult",
            "0.5",
        ],
        "t2_g02_min_gt_max",
    );
    assert_cli_fails(
        &[
            "--eval-sens-json",
            "--sens-randomizer=true",
            "--rand-std-dev",
            "-0.1",
        ],
        "t2_g02_neg_stddev",
    );
    assert_cli_fails(
        &[
            "--eval-sens-json",
            "--sens-randomizer=true",
            "--rand-interval",
            "0.0",
        ],
        "t2_g02_zero_interval",
    );

    let dir = TempTestDir::new("t2_g02");
    let cfg = dir.child("bad_rand.json");
    fs::write(
        &cfg,
        r#"{"sens_randomizer":true,"rand_min_mult":1.5,"rand_max_mult":1.0,"rand_interval_secs":-1.0}"#,
    )
    .unwrap();
    let cfg_str = cfg.to_string_lossy().into_owned();
    assert_cli_fails(&["--config", &cfg_str, "--eval-sens-json"], "t2_g02_json");
}

#[test]
fn t2_g03_reject_invalid_low_latency_and_cosmetic_bounds() {
    assert_cli_fails(
        &["--eval-sens-json", "--max-queued-frames", "0"],
        "t2_g03_mqf_0",
    );
    assert_cli_fails(
        &["--eval-sens-json", "--max-queued-frames", "4"],
        "t2_g03_mqf_4",
    );

    let dir = TempTestDir::new("t2_g03");
    let bad_configs = [
        r#"{"target_metallic": 1.5}"#,
        r#"{"target_smoothness": -0.1}"#,
        r#"{"crosshair_outline_opacity": 1.2}"#,
        r#"{"healthbar_opacity": -0.1}"#,
        r#"{"healthbar_scale": -1.0}"#,
        r#"{"hit_sound_cooldown_secs": -0.01}"#,
        r#"{"crosshair_color": [1.0, 2.0, 0.0, 1.0]}"#,
        r#"{"arena_floor_tint": [0.5, 0.5, 0.5, 4.0]}"#,
    ];
    for (idx, body) in bad_configs.iter().enumerate() {
        let cfg = dir.child(&format!("bad_cos_{idx}.json"));
        fs::write(&cfg, body).unwrap();
        let cfg_str = cfg.to_string_lossy().into_owned();
        assert_cli_fails(
            &["--config", &cfg_str, "--eval-sens-json"],
            &format!("t2_g03_json_{idx}"),
        );
    }

    // Boundary acceptance: arena_*_tint channels up to 2.0 are valid
    let ok_cfg_path = dir.child("ok_tint_2.json");
    let ok_cfg = AppConfigFile {
        arena_floor_tint: Some(ColorConfigValue::Rgba([2.0, 2.0, 2.0, 2.0])),
        max_queued_frames: Some(3),
        ..Default::default()
    };
    fs::write(&ok_cfg_path, serde_json::to_string_pretty(&ok_cfg).unwrap()).unwrap();
    let ok_str = ok_cfg_path.to_string_lossy().into_owned();
    let out = run_cli(["--config", &ok_str, "--eval-sens-json"], CLI_TIMEOUT);
    assert!(out.success, "Boundary tint 2.0 failed: {}", out.stderr);
}

#[test]
fn t2_g04_randomizer_degenerate_unit_bounds_matches_deterministic_baseline() {
    let dir = TempTestDir::new("t2_g04");
    let tel_off = dir.child("off.json");
    let tel_unit = dir.child("unit.json");

    let (_, r_off, _) = run_scripted(
        [
            "--scenario",
            "gridshot",
            "--scripted-profile",
            "sens-sweep",
            "--seed",
            "42",
            "--duration",
            "1.5",
        ],
        &tel_off,
        GPU_TIMEOUT,
    );
    let (_, r_unit, _) = run_scripted(
        [
            "--scenario",
            "gridshot",
            "--scripted-profile",
            "sens-sweep",
            "--seed",
            "42",
            "--sens-randomizer=true",
            "--rand-min-mult",
            "1.0",
            "--rand-max-mult",
            "1.0",
            "--rand-std-dev",
            "0.0",
            "--duration",
            "1.5",
        ],
        &tel_unit,
        GPU_TIMEOUT,
    );

    assert_eq!(r_unit.randomizer_enabled, Some(true));
    assert_eq!(r_unit.stats.hits, r_off.stats.hits);
    assert!(
        r_unit.stats.misses.abs_diff(r_off.stats.misses) <= 1,
        "Unit-bound randomizer diverged from baseline: off={:?}, unit={:?}",
        r_off.stats,
        r_unit.stats
    );
}

#[test]
fn t2_g05_zero_hit_miss_only_on_new_scenarios_finite_scorecard_and_memory() {
    let dir = TempTestDir::new("t2_g05");
    for (scenario, dur) in [
        ("sixshot", "0.2"),
        ("1w1t", "0.2"),
        ("controlstrafes", "0.2"),
        ("smooth_pill", "0.2"),
    ] {
        let tel = dir.child(&format!("{scenario}_zero.json"));
        let (_, r, raw) = run_scripted(
            [
                "--scenario",
                scenario,
                "--scripted-profile",
                "miss-only",
                "--duration",
                dur,
            ],
            &tel,
            GPU_TIMEOUT,
        );
        let _ = validate_telemetry_schema_strict(&raw);
        let _ = validate_f12_memory_schema(&raw, &r);
        let sc = validate_f13_analytics_schema(&raw, &r);
        assert_eq!(sc.kill_total, 0);
        assert_eq!(r.stats.hits, 0);
        let val: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert_no_non_finite_string_tokens(&val, "root");
    }
}

#[test]
fn t2_g06_extreme_valid_zoom_fov_boundaries_1_and_179() {
    let z1 = eval_sens_ok(&["--ads", "--zoom-fov", "1.0", "--dx", "100", "--dy", "0"]);
    assert!(z1.ads_focal_scale.expect("z1 focal").is_finite());
    assert!(z1.effective_ads_sens_x.expect("z1 eff_x").is_finite());

    let z179 = eval_sens_ok(&["--ads", "--zoom-fov", "179.0", "--dx", "100", "--dy", "0"]);
    assert!(z179.ads_focal_scale.expect("z179 focal").is_finite());
    assert!(z179.effective_ads_sens_x.expect("z179 eff_x").is_finite());
}

#[test]
fn t2_g07_m36_reject_dell_missing_invalid_monitor_and_oversized_frame() {
    let assert_scripted_fails = |out: aimtrainer_e2e::runner::CmdOutput, label: &str| {
        assert!(
            !out.success,
            "{label}: expected non-zero exit, got exit 0.\nstdout: {}\nstderr: {}",
            out.stdout, out.stderr
        );
        assert!(
            !out.stderr.trim().is_empty() || !out.stdout.trim().is_empty(),
            "{label}: expected diagnostic output on failure"
        );
    };

    // 1. CLI --monitor DELL rejected (hard-fail before creating/showing Dell window)
    let out_dell_cli = run_scripted_raw(["--monitor", "DELL", "--duration", "0.5"], GPU_TIMEOUT);
    assert_scripted_fails(out_dell_cli, "t2_g07_cli_dell");

    // 2. Env AIMTRAINER_TEST_MONITOR=DELL + AIMTRAINER_BACKGROUND_TEST=1 rejected
    let out_dell_env = run_scripted_raw_with_options(
        ["--duration", "0.5"],
        GPU_TIMEOUT,
        ScriptedRunOptions {
            inject_cli_defaults: false,
            clear_monitor_env: true,
            env_overrides: &[
                ("AIMTRAINER_TEST_MONITOR", "DELL"),
                ("AIMTRAINER_BACKGROUND_TEST", "1"),
            ],
        },
    );
    assert_scripted_fails(out_dell_env, "t2_g07_env_dell");

    // 3. Nonexistent named monitor rejected
    let out_missing = run_scripted_raw(
        ["--monitor", "nonexistent_mon_123", "--duration", "0.5"],
        GPU_TIMEOUT,
    );
    assert_scripted_fails(out_missing, "t2_g07_nonexistent_mon");

    // 4. Whitespace-only --monitor rejected
    let out_ws = run_scripted_raw(["--monitor", "   ", "--duration", "0.5"], GPU_TIMEOUT);
    assert_scripted_fails(out_ws, "t2_g07_whitespace_mon");

    // 5. Invalid AIMTRAINER_BACKGROUND_TEST=maybe rejected
    let out_bad_bg_env = run_scripted_raw_with_options(
        ["--duration", "0.5"],
        GPU_TIMEOUT,
        ScriptedRunOptions {
            inject_cli_defaults: false,
            clear_monitor_env: true,
            env_overrides: &[("AIMTRAINER_BACKGROUND_TEST", "maybe")],
        },
    );
    assert_scripted_fails(out_bad_bg_env, "t2_g07_bad_bg_env");

    // 6. Oversized 1920x1080 client frame on 1920x1080 laptop panel rejected BEFORE ShowWindow
    // (0ms visible Dell overhang, 0 focus steals enforced by BackgroundGuard)
    let out_oversized = run_scripted_raw(
        ["--width", "1920", "--height", "1080", "--duration", "0.5"],
        GPU_TIMEOUT,
    );
    assert_scripted_fails(out_oversized, "t2_g07_oversized_frame");
}
