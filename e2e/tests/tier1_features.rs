use std::fs;
use std::process::Command;
use std::time::Duration;

use aimtrainer_e2e::bin_locator::require_binary;
use aimtrainer_e2e::ref_math::{
    APP_YAW_DEG_PER_COUNT, DEFAULT_R6S_MULTIPLIER, GamePreset, assert_approx_eq,
    assert_vec3_approx_eq, eval_camera_delta, eval_camera_delta_xy, focal_length_zoom_scale,
    horiz_to_vert_fov_16_9, vec3_norm,
};
use aimtrainer_e2e::runner::{
    ScriptedRunOptions, TempTestDir, dell_monitor_bounds, laptop_monitor_bounds, run_cli,
    run_scripted, run_scripted_with_options,
};
use aimtrainer_e2e::schema::{
    AppConfigFile, ColorConfigValue, EvalSensOutput, MonitorBoundsReport, is_hardware_adapter,
    normalize_backend, normalize_game_name, normalize_present_mode, normalize_scenario_name,
    parse_list_games, validate_f12_memory_schema, validate_f13_analytics_schema,
};

const CLI_TIMEOUT: Duration = Duration::from_secs(15);
const GPU_TIMEOUT: Duration = Duration::from_secs(30);

fn eval_sens(args: &[&str]) -> EvalSensOutput {
    let mut full = vec!["--eval-sens-json"];
    full.extend_from_slice(args);
    let out = run_cli(&full, CLI_TIMEOUT);
    assert!(
        out.success,
        "--eval-sens-json {:?} failed (exit {:?})\nstdout: {}\nstderr: {}",
        full, out.status_code, out.stdout, out.stderr
    );
    serde_json::from_str::<EvalSensOutput>(out.stdout.trim()).unwrap_or_else(|e| {
        panic!(
            "Failed to parse --eval-sens-json output: {e}\nstdout:\n{}",
            out.stdout
        )
    })
}

fn assert_eval_matches_preset(out: &EvalSensOutput, preset: GamePreset, sens: f64, dpi: f64) {
    assert_eq!(normalize_game_name(&out.game), preset.cli_slug());
    assert_approx_eq(out.in_game_sens, sens, 1e-9, "in_game_sens");
    assert_approx_eq(out.app_yaw, APP_YAW_DEG_PER_COUNT, 1e-9, "app_yaw");
    assert_approx_eq(out.game_yaw, preset.game_yaw(), 1e-6, "game_yaw");
    assert_approx_eq(
        out.conversion_factor,
        preset.conversion_factor(),
        1e-6,
        "conversion_factor",
    );
    assert_approx_eq(out.app_sens, preset.app_sensitivity(sens), 1e-6, "app_sens");
    assert_approx_eq(
        out.deg_per_count,
        preset.deg_per_count(sens),
        1e-6,
        "deg_per_count",
    );
    assert_approx_eq(
        out.cm_per_360,
        preset.cm_per_360(sens, dpi),
        1e-6,
        "cm_per_360",
    );
}

// ===== Area A: Sensitivity Presets & Conversion (T1-A01..T1-A06) =====

#[test]
fn t1_a01_list_games_reports_all_nine_presets_and_baseline() {
    let out = run_cli(["--list-games"], CLI_TIMEOUT);
    assert!(out.success, "--list-games failed: {:?}", out.stderr);
    let parsed = parse_list_games(&out.stdout);
    let expected_presets = [
        ("valorant", GamePreset::Valorant),
        ("overwatch", GamePreset::Overwatch),
        ("cs2", GamePreset::Cs2),
        ("apex", GamePreset::ApexLegends),
        ("quake", GamePreset::Quake),
        ("cod", GamePreset::CallOfDuty),
        ("fortnite", GamePreset::Fortnite),
        (
            "r6s",
            GamePreset::RainbowSixSiege {
                multiplier: DEFAULT_R6S_MULTIPLIER,
            },
        ),
        ("raw", GamePreset::Raw),
    ];
    if parsed.is_json {
        let ids: Vec<String> = parsed.entries.iter().map(|e| e.id.clone()).collect();
        for (g, preset) in expected_presets {
            let entry = parsed
                .entries
                .iter()
                .find(|e| e.id == g)
                .unwrap_or_else(|| panic!("JSON --list-games missing '{g}' in {ids:?}"));
            if let Some(yaw) = entry.game_yaw {
                assert_approx_eq(
                    yaw,
                    preset.game_yaw(),
                    1e-6,
                    &format!("list_games_{g}_game_yaw"),
                );
            }
            if let Some(cf) = entry.conversion_factor {
                assert_approx_eq(
                    cf,
                    preset.conversion_factor(),
                    1e-6,
                    &format!("list_games_{g}_conversion_factor"),
                );
            }
        }
        assert!(
            parsed
                .app_yaw
                .map(|y| (y - APP_YAW_DEG_PER_COUNT).abs() < 1e-6)
                .unwrap_or_else(|| out.stdout.contains("0.022")),
            "--list-games JSON missing baseline 0.022: {}",
            out.stdout
        );
    } else {
        let lower = out.stdout.to_ascii_lowercase();
        for (g, _) in expected_presets {
            assert!(
                lower.contains(g)
                    || (g == "r6s" && lower.contains("rainbow"))
                    || (g == "cod" && lower.contains("call")),
                "Text --list-games missing '{g}':\n{}",
                out.stdout
            );
        }
        assert!(
            out.stdout.contains("0.022"),
            "Missing 0.022 in:\n{}",
            out.stdout
        );
        assert!(
            out.stdout.contains("0.07"),
            "Missing 0.07 in:\n{}",
            out.stdout
        );
        assert!(
            out.stdout.contains("0.0066"),
            "Missing 0.0066 in:\n{}",
            out.stdout
        );
    }
}

#[test]
fn t1_a02_eval_sens_valorant() {
    let out = eval_sens(&[
        "--game", "valorant", "--sens", "0.3", "--dpi", "800", "--dx", "0", "--dy", "0",
    ]);
    assert_eval_matches_preset(&out, GamePreset::Valorant, 0.3, 800.0);
    assert_approx_eq(out.cm_per_360, 54.42857142857143, 1e-6, "valorant_cm360");
}

#[test]
fn t1_a03_eval_sens_overwatch_and_cod() {
    let ow = eval_sens(&[
        "--game",
        "overwatch",
        "--sens",
        "5.0",
        "--dpi",
        "800",
        "--dx",
        "0",
        "--dy",
        "0",
    ]);
    assert_eval_matches_preset(&ow, GamePreset::Overwatch, 5.0, 800.0);

    let cod = eval_sens(&[
        "--game", "cod", "--sens", "5.0", "--dpi", "800", "--dx", "0", "--dy", "0",
    ]);
    assert_eval_matches_preset(&cod, GamePreset::CallOfDuty, 5.0, 800.0);
}

#[test]
fn t1_a04_eval_sens_one_to_one_games_cs2_apex_quake_raw() {
    let presets = [
        ("cs2", GamePreset::Cs2),
        ("apex", GamePreset::ApexLegends),
        ("quake", GamePreset::Quake),
        ("raw", GamePreset::Raw),
    ];
    for (slug, preset) in presets {
        let out = eval_sens(&[
            "--game", slug, "--sens", "1.0", "--dpi", "800", "--dx", "0", "--dy", "0",
        ]);
        assert_eval_matches_preset(&out, preset, 1.0, 800.0);
    }
}

#[test]
fn t1_a05_eval_sens_fortnite() {
    let out = eval_sens(&[
        "--game", "fortnite", "--sens", "10.0", "--dpi", "800", "--dx", "0", "--dy", "0",
    ]);
    assert_eval_matches_preset(&out, GamePreset::Fortnite, 10.0, 800.0);
}

#[test]
fn t1_a06_eval_sens_r6s_default_and_custom_multiplier() {
    let def = eval_sens(&[
        "--game", "r6s", "--sens", "10.0", "--dpi", "800", "--dx", "0", "--dy", "0",
    ]);
    assert_eval_matches_preset(
        &def,
        GamePreset::RainbowSixSiege { multiplier: 0.02 },
        10.0,
        800.0,
    );

    let custom = eval_sens(&[
        "--game",
        "r6s",
        "--r6-multiplier",
        "0.00223",
        "--sens",
        "36.0",
        "--dpi",
        "800",
        "--dx",
        "0",
        "--dy",
        "0",
    ]);
    assert_eval_matches_preset(
        &custom,
        GamePreset::RainbowSixSiege {
            multiplier: 0.00223,
        },
        36.0,
        800.0,
    );
}

// ===== Area B: Camera Math & Eval CLI (T1-B01..T1-B05) =====

#[test]
fn t1_b01_camera_yaw_right_dx_positive() {
    let out = eval_sens(&[
        "--game", "valorant", "--sens", "0.3", "--dx", "1000", "--dy", "0",
    ]);
    let expected = eval_camera_delta(GamePreset::Valorant.deg_per_count(0.3), 1000.0, 0.0, false);
    assert_approx_eq(
        out.delta_yaw_deg,
        expected.delta_yaw_deg,
        1e-6,
        "delta_yaw_deg",
    );
    assert_approx_eq(out.delta_pitch_deg, 0.0, 1e-6, "delta_pitch_deg");
    assert_vec3_approx_eq(out.forward, expected.forward, 1e-6, "forward");
    assert_approx_eq(vec3_norm(out.forward), 1.0, 1e-6, "forward_norm");
}

#[test]
fn t1_b02_camera_pitch_up_dy_negative() {
    let out = eval_sens(&[
        "--game", "valorant", "--sens", "0.3", "--dx", "0", "--dy", "-1000",
    ]);
    let expected = eval_camera_delta(GamePreset::Valorant.deg_per_count(0.3), 0.0, -1000.0, false);
    assert_approx_eq(out.delta_yaw_deg, 0.0, 1e-6, "delta_yaw_deg");
    assert_approx_eq(
        out.delta_pitch_deg,
        expected.clamped_pitch_deg,
        1e-6,
        "delta_pitch_deg",
    );
    assert_vec3_approx_eq(out.forward, expected.forward, 1e-6, "forward");
}

#[test]
fn t1_b03_camera_invert_y_flips_pitch() {
    let out = eval_sens(&[
        "--game",
        "valorant",
        "--sens",
        "0.3",
        "--dx",
        "0",
        "--dy",
        "-1000",
        "--invert-y",
    ]);
    let expected = eval_camera_delta(GamePreset::Valorant.deg_per_count(0.3), 0.0, -1000.0, true);
    assert_approx_eq(
        out.delta_pitch_deg,
        expected.clamped_pitch_deg,
        1e-6,
        "delta_pitch_deg_invert",
    );
    assert_vec3_approx_eq(out.forward, expected.forward, 1e-6, "forward_invert");
}

#[test]
fn t1_b04_camera_rotation_linearity_no_accel() {
    let d250 = eval_sens(&["--game", "cs2", "--sens", "1.0", "--dx", "250", "--dy", "0"]);
    let d500 = eval_sens(&["--game", "cs2", "--sens", "1.0", "--dx", "500", "--dy", "0"]);
    let d1000 = eval_sens(&[
        "--game", "cs2", "--sens", "1.0", "--dx", "1000", "--dy", "0",
    ]);
    let s2_d500 = eval_sens(&["--game", "cs2", "--sens", "2.0", "--dx", "500", "--dy", "0"]);

    assert_approx_eq(d500.delta_yaw_deg, 2.0 * d250.delta_yaw_deg, 1e-6, "2x_dx");
    assert_approx_eq(d1000.delta_yaw_deg, 4.0 * d250.delta_yaw_deg, 1e-6, "4x_dx");
    assert_approx_eq(
        s2_d500.delta_yaw_deg,
        d1000.delta_yaw_deg,
        1e-6,
        "sens_x_dx_linearity",
    );
    assert_vec3_approx_eq(s2_d500.forward, d1000.forward, 1e-6, "fwd_linearity");
}

#[test]
fn t1_b05_camera_diagonal_two_axis_turn() {
    let out = eval_sens(&[
        "--game", "cs2", "--sens", "1.0", "--dx", "500", "--dy", "-250",
    ]);
    let expected = eval_camera_delta(GamePreset::Cs2.deg_per_count(1.0), 500.0, -250.0, false);
    assert_approx_eq(out.delta_yaw_deg, 11.0, 1e-6, "diag_yaw");
    assert_approx_eq(out.delta_pitch_deg, 5.5, 1e-6, "diag_pitch");
    assert_vec3_approx_eq(out.forward, expected.forward, 1e-6, "diag_forward");
}

// ===== Area C: Scenarios & Hit/Miss Registration (T1-C01..T1-C05) =====

#[test]
fn t1_c01_scripted_gridshot_aim_hits() {
    let dir = TempTestDir::new("t1_c01");
    let tel = dir.child("tel.json");
    let (_, r, _) = run_scripted(
        [
            "--scenario",
            "gridshot",
            "--scripted-profile",
            "aim-hits",
            "--duration",
            "1.5",
        ],
        &tel,
        GPU_TIMEOUT,
    );
    assert_eq!(normalize_scenario_name(&r.scenario), "gridshot");
    assert!(r.stats.shots > 0, "expected shots > 0, got {:?}", r.stats);
    assert!(r.stats.hits > 0, "expected hits > 0, got {:?}", r.stats);
    assert!(
        r.stats.hits == r.stats.shots || r.stats.accuracy_pct >= 90.0,
        "aim-hits accuracy too low: {:?}",
        r.stats
    );
    assert!(r.stats.score > 0, "expected positive score: {:?}", r.stats);
    assert!(
        r.stats.best_streak >= 1,
        "expected streak >= 1: {:?}",
        r.stats
    );
}

#[test]
fn t1_c02_scripted_gridshot_mixed() {
    let dir = TempTestDir::new("t1_c02");
    let tel = dir.child("tel.json");
    let (_, r, _) = run_scripted(
        [
            "--scenario",
            "gridshot",
            "--scripted-profile",
            "mixed",
            "--duration",
            "1.5",
        ],
        &tel,
        GPU_TIMEOUT,
    );
    assert!(r.stats.hits > 0, "mixed expected hits > 0: {:?}", r.stats);
    assert!(
        r.stats.misses > 0,
        "mixed expected misses > 0: {:?}",
        r.stats
    );
    assert_eq!(r.stats.shots, r.stats.hits + r.stats.misses);
    let expected_acc = 100.0 * (r.stats.hits as f64) / (r.stats.shots as f64);
    assert!(r.stats.accuracy_pct > 0.0 && r.stats.accuracy_pct < 100.0);
    assert_approx_eq(r.stats.accuracy_pct, expected_acc, 0.05, "mixed_accuracy");
}

#[test]
fn t1_c03_scripted_gridshot_miss_only() {
    let dir = TempTestDir::new("t1_c03");
    let tel = dir.child("tel.json");
    let (_, r, _) = run_scripted(
        [
            "--scenario",
            "gridshot",
            "--scripted-profile",
            "miss-only",
            "--duration",
            "1.5",
        ],
        &tel,
        GPU_TIMEOUT,
    );
    assert_eq!(r.stats.hits, 0, "miss-only expected 0 hits: {:?}", r.stats);
    assert!(
        r.stats.misses > 0,
        "miss-only expected misses > 0: {:?}",
        r.stats
    );
    assert_eq!(r.stats.shots, r.stats.misses);
    assert_approx_eq(r.stats.accuracy_pct, 0.0, 1e-6, "miss_only_acc");
    assert_eq!(r.stats.best_streak, 0);
}

#[test]
fn t1_c04_scripted_flick_aim_hits() {
    let dir = TempTestDir::new("t1_c04");
    let tel = dir.child("tel.json");
    let (_, r, _) = run_scripted(
        [
            "--scenario",
            "flick",
            "--scripted-profile",
            "aim-hits",
            "--duration",
            "1.5",
        ],
        &tel,
        GPU_TIMEOUT,
    );
    assert_eq!(normalize_scenario_name(&r.scenario), "flick");
    assert!(r.stats.shots > 0);
    assert!(r.stats.hits > 0);
    assert!(r.stats.elapsed_secs >= 1.0);
}

#[test]
fn t1_c05_scripted_microshot_and_tracking() {
    let dir = TempTestDir::new("t1_c05");
    let tel_micro = dir.child("micro.json");
    let (_, micro, _) = run_scripted(
        [
            "--scenario",
            "microshot",
            "--scripted-profile",
            "aim-hits",
            "--duration",
            "1.5",
        ],
        &tel_micro,
        GPU_TIMEOUT,
    );
    assert_eq!(normalize_scenario_name(&micro.scenario), "microshot");
    assert!(micro.stats.hits > 0);
    assert!(micro.stats.shots >= micro.stats.hits);

    let tel_track = dir.child("tracking.json");
    let (_, track, _) = run_scripted(
        [
            "--scenario",
            "tracking",
            "--scripted-profile",
            "aim-hits",
            "--duration",
            "1.5",
        ],
        &tel_track,
        GPU_TIMEOUT,
    );
    assert_eq!(normalize_scenario_name(&track.scenario), "tracking");
    assert!(track.stats.elapsed_secs >= 1.0);
    assert!(track.stats.shots > 0 || track.stats.hits > 0);
    assert!((0.0..=100.0).contains(&track.stats.accuracy_pct));
}

// ===== Area D: 3D Scripted Run & Present Modes (T1-D01..T1-D05) =====

#[test]
fn t1_d01_release_binary_exists_and_executes_cli_smoke() {
    let bin = require_binary();
    let meta = fs::metadata(&bin).expect("aimtrainer.exe metadata");
    assert!(meta.len() > 0, "aimtrainer.exe must be non-empty");

    let help = run_cli(["--help"], CLI_TIMEOUT);
    assert!(help.success, "--help failed: {}", help.stderr);
    let list = run_cli(["--list-games"], CLI_TIMEOUT);
    assert!(list.success, "--list-games failed: {}", list.stderr);

    if std::env::var("AIMTRAINER_E2E_RUN_WORKSPACE_TESTS").as_deref() == Ok("1") {
        let root_manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("Cargo.toml");
        let st = Command::new("cargo")
            .args(["test", "--manifest-path"])
            .arg(&root_manifest)
            .status()
            .expect("invoke workspace cargo test");
        assert!(st.success(), "workspace cargo test failed");
    }
}

#[test]
fn t1_d02_scripted_default_selects_hardware_gpu() {
    let dir = TempTestDir::new("t1_d02");
    let tel = dir.child("tel.json");
    let (_, r, _) = run_scripted(["--duration", "1.0"], &tel, GPU_TIMEOUT);
    assert!(
        is_hardware_adapter(&r.adapter_name),
        "Expected hardware GPU adapter, got '{}'",
        r.adapter_name
    );
    let backend = normalize_backend(&r.backend);
    assert!(
        backend == "dx12" || backend == "vulkan",
        "Expected hardware backend dx12/vulkan, got '{}'",
        r.backend
    );
    assert!(r.telemetry.sample_count > 0);
}

#[test]
fn t1_d03_scripted_present_mode_immediate() {
    let dir = TempTestDir::new("t1_d03");
    let tel = dir.child("tel.json");
    let (_, r, _) = run_scripted(
        ["--present-mode", "immediate", "--duration", "1.5"],
        &tel,
        GPU_TIMEOUT,
    );
    assert_eq!(normalize_present_mode(&r.present_mode), "immediate");
    assert!(
        r.telemetry.fps > 60.0,
        "Immediate mode expected fps > 60, got {}",
        r.telemetry.fps
    );
}

#[test]
fn t1_d04_scripted_present_mode_mailbox_or_fallback() {
    let dir = TempTestDir::new("t1_d04");
    let tel = dir.child("tel.json");
    let (_, r, _) = run_scripted(
        ["--present-mode", "mailbox", "--duration", "1.5"],
        &tel,
        GPU_TIMEOUT,
    );
    let mode = normalize_present_mode(&r.present_mode);
    assert!(
        mode == "mailbox" || mode == "immediate" || mode == "fifo",
        "Unexpected present_mode for mailbox request: '{}'",
        r.present_mode
    );
}

#[test]
fn t1_d05_scripted_present_mode_fifo() {
    let dir = TempTestDir::new("t1_d05");
    let tel = dir.child("tel.json");
    let (_, r, _) = run_scripted(
        ["--present-mode", "fifo", "--duration", "1.5"],
        &tel,
        GPU_TIMEOUT,
    );
    assert_eq!(normalize_present_mode(&r.present_mode), "fifo");
    assert!(r.telemetry.sample_count > 10);
    assert!(r.telemetry.fps > 0.0);
}

// ===== Area E: Telemetry & Performance Metrics (T1-E01..T1-E05) =====

#[test]
fn t1_e01_telemetry_schema_all_required_keys_present() {
    let dir = TempTestDir::new("t1_e01");
    let tel = dir.child("tel.json");
    // run_scripted calls validate_telemetry_schema_strict which verifies all 11 top keys,
    // 7 stats keys, 11 telemetry keys, and zero non-finite/null numbers.
    let (_, r, _) = run_scripted(["--duration", "1.5"], &tel, GPU_TIMEOUT);
    assert!(!r.adapter_name.trim().is_empty());
    assert!(r.telemetry.sample_count > 0);
}

#[test]
fn t1_e02_telemetry_frame_percentiles_ordered_and_consistent() {
    let dir = TempTestDir::new("t1_e02");
    let tel = dir.child("tel.json");
    let (_, r, _) = run_scripted(
        ["--present-mode", "immediate", "--duration", "2.0"],
        &tel,
        GPU_TIMEOUT,
    );
    let t = &r.telemetry;
    assert!(t.sample_count > 0);
    assert!(t.mean_frame_ms > 0.0);
    assert!(
        t.p50_frame_ms > 0.0
            && t.p50_frame_ms <= t.p95_frame_ms
            && t.p95_frame_ms <= t.p99_frame_ms
            && t.p99_frame_ms <= t.max_frame_ms,
        "Invalid frame percentile ordering: {:?}",
        t
    );
    let expected_fps = 1000.0 / t.mean_frame_ms;
    let rel_err = ((t.fps - expected_fps) / expected_fps).abs();
    assert!(
        rel_err <= 0.25,
        "fps ({}) inconsistent with 1000/mean_frame_ms ({expected_fps})",
        t.fps
    );
}

#[test]
fn t1_e03_telemetry_input_processing_latency_recorded() {
    let dir = TempTestDir::new("t1_e03");
    let tel = dir.child("tel.json");
    let (_, r, _) = run_scripted(
        ["--scripted-profile", "mixed", "--duration", "2.0"],
        &tel,
        GPU_TIMEOUT,
    );
    let t = &r.telemetry;
    assert!(t.input_proc_samples > 0);
    assert!(t.input_proc_mean_us >= 0.0);
    assert!(
        t.input_proc_max_us > 0.0,
        "Expected non-zero measured input_proc_max_us when input_proc_samples > 0, got {}",
        t.input_proc_max_us
    );
    assert!(t.input_proc_mean_us <= t.input_proc_max_us);
    assert!(t.input_proc_p99_us <= t.input_proc_max_us);
}

#[test]
fn t1_e04_telemetry_rapid_turn_no_stalls_or_nans() {
    let dir = TempTestDir::new("t1_e04");
    let tel = dir.child("tel.json");
    let (_, r, _) = run_scripted(
        ["--scripted-profile", "rapid-turn", "--duration", "2.0"],
        &tel,
        GPU_TIMEOUT,
    );
    assert!(
        r.telemetry.max_frame_ms < 100.0,
        "Unexpected frame stall: max_frame_ms = {}",
        r.telemetry.max_frame_ms
    );
    assert!(
        r.telemetry.input_proc_p99_us < 1000.0,
        "Input processing p99 too high: {}",
        r.telemetry.input_proc_p99_us
    );
}

#[test]
fn t1_e05_telemetry_sens_sweep_valid() {
    let dir = TempTestDir::new("t1_e05");
    let tel = dir.child("tel.json");
    let (_, r, _) = run_scripted(
        ["--scripted-profile", "sens-sweep", "--duration", "2.0"],
        &tel,
        GPU_TIMEOUT,
    );
    assert!(r.telemetry.sample_count > 0);
    assert!(r.stats.shots > 0 || r.stats.elapsed_secs >= 1.5);
}

// ===== Area F: Config & CLI Contract (T1-F01..T1-F06) =====

#[test]
fn t1_f01_cli_help_lists_core_flags() {
    let out = run_cli(["--help"], CLI_TIMEOUT);
    assert!(out.success, "--help failed: {}", out.stderr);
    for flag in [
        "--game",
        "--sens",
        "--dpi",
        "--scenario",
        "--scripted-run",
        "--telemetry-json",
        "--eval-sens-json",
        "--list-games",
    ] {
        assert!(
            out.stdout.contains(flag),
            "--help missing flag '{flag}':\n{}",
            out.stdout
        );
    }
}

#[test]
fn t1_f02_config_file_loaded_into_eval_sens() {
    let dir = TempTestDir::new("t1_f02");
    let cfg_path = dir.child("config.json");
    let cfg = AppConfigFile {
        game: Some("overwatch".to_string()),
        in_game_sens: Some(4.0),
        dpi: Some(1600.0),
        ..Default::default()
    };
    fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap()).unwrap();

    let cfg_str = cfg_path.to_string_lossy().into_owned();
    let out = eval_sens(&["--config", &cfg_str, "--dx", "100", "--dy", "0"]);
    assert_eval_matches_preset(&out, GamePreset::Overwatch, 4.0, 1600.0);
    assert_approx_eq(out.cm_per_360, 21.647727272727273, 1e-6, "ow_4_1600_cm");
}

#[test]
fn t1_f03_cli_flags_override_config_file() {
    let dir = TempTestDir::new("t1_f03");
    let cfg_path = dir.child("overwatch.json");
    let cfg = AppConfigFile {
        game: Some("overwatch".to_string()),
        in_game_sens: Some(4.0),
        dpi: Some(800.0),
        ..Default::default()
    };
    fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap()).unwrap();

    let cfg_str = cfg_path.to_string_lossy().into_owned();
    let out = eval_sens(&[
        "--config", &cfg_str, "--game", "valorant", "--sens", "0.5", "--dx", "0", "--dy", "0",
    ]);
    assert_eval_matches_preset(&out, GamePreset::Valorant, 0.5, 800.0);
}

#[test]
fn t1_f04_dpi_scales_cm_per_360_not_deg_per_count() {
    let d400 = eval_sens(&[
        "--game", "valorant", "--sens", "0.3", "--dpi", "400", "--dx", "100", "--dy", "0",
    ]);
    let d1600 = eval_sens(&[
        "--game", "valorant", "--sens", "0.3", "--dpi", "1600", "--dx", "100", "--dy", "0",
    ]);
    assert_approx_eq(d400.deg_per_count, 0.021, 1e-9, "dpc_400");
    assert_approx_eq(d1600.deg_per_count, 0.021, 1e-9, "dpc_1600");
    assert_approx_eq(d400.delta_yaw_deg, 2.1, 1e-6, "yaw_400");
    assert_approx_eq(d1600.delta_yaw_deg, 2.1, 1e-6, "yaw_1600");
    assert_approx_eq(
        d400.cm_per_360,
        4.0 * d1600.cm_per_360,
        1e-6,
        "dpi_4x_ratio",
    );
}

#[test]
fn t1_f05_fov_does_not_alter_deg_per_count() {
    let f90 = eval_sens(&[
        "--game", "cs2", "--sens", "1.0", "--fov", "90.0", "--dx", "100", "--dy", "0",
    ]);
    let f120 = eval_sens(&[
        "--game", "cs2", "--sens", "1.0", "--fov", "120.0", "--dx", "100", "--dy", "0",
    ]);
    assert_approx_eq(f90.deg_per_count, 0.022, 1e-9, "f90_dpc");
    assert_approx_eq(f120.deg_per_count, 0.022, 1e-9, "f120_dpc");
    assert_approx_eq(f90.delta_yaw_deg, 2.2, 1e-6, "f90_yaw");
    assert_approx_eq(f120.delta_yaw_deg, 2.2, 1e-6, "f120_yaw");
}

#[test]
fn t1_f06_deterministic_seed_scripted_runs() {
    let dir = TempTestDir::new("t1_f06");
    let tel_a = dir.child("run_a.json");
    let tel_b = dir.child("run_b.json");
    let args = [
        "--scenario",
        "gridshot",
        "--scripted-profile",
        "mixed",
        "--seed",
        "42",
        "--duration",
        "1.5",
    ];
    let (_, ra, _) = run_scripted(args, &tel_a, GPU_TIMEOUT);
    let (_, rb, _) = run_scripted(args, &tel_b, GPU_TIMEOUT);
    assert_eq!(normalize_game_name(&ra.game), normalize_game_name(&rb.game));
    assert_eq!(
        normalize_scenario_name(&ra.scenario),
        normalize_scenario_name(&rb.scenario)
    );
    assert_approx_eq(ra.cm_per_360, rb.cm_per_360, 1e-9, "seed_cm360");
    assert!(ra.stats.shots > 0 && rb.stats.shots > 0);
    assert!(
        ra.stats.hits > 0 && rb.stats.hits > 0,
        "Expected hits > 0 in both seeded runs: a={:?}, b={:?}",
        ra.stats,
        rb.stats
    );
    assert!(
        ra.stats.shots.abs_diff(rb.stats.shots) <= 1,
        "Seeded runs shots diverged beyond +/-1: a={}, b={}",
        ra.stats.shots,
        rb.stats.shots
    );
    assert!(
        ra.stats.hits.abs_diff(rb.stats.hits) <= 1,
        "Seeded runs hits diverged beyond +/-1: a={}, b={}",
        ra.stats.hits,
        rb.stats.hits
    );
    assert!(
        ra.stats.misses.abs_diff(rb.stats.misses) <= 1,
        "Seeded runs misses diverged beyond +/-1: a={}, b={}",
        ra.stats.misses,
        rb.stats.misses
    );
    assert!(
        (ra.stats.accuracy_pct - rb.stats.accuracy_pct).abs() <= 5.0,
        "Seeded runs accuracy_pct diverged beyond 5.0: a={}, b={}",
        ra.stats.accuracy_pct,
        rb.stats.accuracy_pct
    );
}

// ===== Area G: F12 GPU VRAM Offload & Low System RAM (T1-G01..T1-G03) =====

#[test]
fn t1_g01_f12_memory_telemetry_and_vram_residency() {
    let dir = TempTestDir::new("t1_g01");
    let tel = dir.child("tel.json");
    let (_, r, raw) = run_scripted(
        [
            "--scenario",
            "gridshot",
            "--present-mode",
            "immediate",
            "--duration",
            "1.5",
        ],
        &tel,
        GPU_TIMEOUT,
    );
    let mem = validate_f12_memory_schema(&raw, &r);
    assert!(mem.vram_stats.static_geometry_bytes > 0);
    assert!(mem.vram_stats.target_buffers_bytes > 0);
    assert!(mem.vram_stats.particle_buffers_bytes > 0);
    assert!(mem.vram_stats.uniform_bytes > 0);
    assert!(mem.vram_stats.render_target_bytes > 0);
    assert!(
        mem.working_set_bytes < 512 * 1024 * 1024,
        "Working set exceeded 512 MiB bound: {}",
        mem.working_set_bytes
    );
    assert!(
        mem.private_bytes < 1024 * 1024 * 1024,
        "Private bytes exceeded 1 GiB bound: {}",
        mem.private_bytes
    );
}

#[test]
fn t1_g02_f12_immediate_low_latency_preserved_with_vram_offload() {
    let dir = TempTestDir::new("t1_g02");
    let tel = dir.child("tel.json");
    let (_, r, raw) = run_scripted(
        [
            "--scenario",
            "gridshot",
            "--present-mode",
            "immediate",
            "--scripted-profile",
            "mixed",
            "--duration",
            "2.0",
        ],
        &tel,
        GPU_TIMEOUT,
    );
    let _ = validate_f12_memory_schema(&raw, &r);
    assert!(
        r.telemetry.fps >= 120.0,
        "Immediate FPS below 120: {}",
        r.telemetry.fps
    );
    assert!(
        r.telemetry.p99_frame_ms <= 20.0,
        "Immediate p99_frame_ms > 20.0: {}",
        r.telemetry.p99_frame_ms
    );
    assert!(
        r.telemetry.input_proc_p99_us <= 500.0,
        "Immediate input_proc_p99_us > 500: {}",
        r.telemetry.input_proc_p99_us
    );
    assert!(r.telemetry.input_proc_max_us > 0.0);
}

#[test]
fn t1_g03_f12_post_processing_fx_vram_delta() {
    let dir = TempTestDir::new("t1_g03");
    let tel_off = dir.child("pp_off.json");
    let tel_on = dir.child("pp_on.json");

    let (_, r_off, raw_off) = run_scripted(
        [
            "--width",
            "1280",
            "--height",
            "720",
            "--post-processing-fx=false",
            "--duration",
            "1.0",
        ],
        &tel_off,
        GPU_TIMEOUT,
    );
    let (_, r_on, raw_on) = run_scripted(
        [
            "--width",
            "1280",
            "--height",
            "720",
            "--post-processing-fx=true",
            "--duration",
            "1.0",
        ],
        &tel_on,
        GPU_TIMEOUT,
    );

    let mem_off = validate_f12_memory_schema(&raw_off, &r_off);
    let mem_on = validate_f12_memory_schema(&raw_on, &r_on);
    let expected_rt_delta = 1280 * 720 * 4;
    assert!(
        mem_on.vram_stats.render_target_bytes
            >= mem_off.vram_stats.render_target_bytes + expected_rt_delta,
        "Expected post_processing_fx=true to allocate >= {expected_rt_delta} extra RT VRAM bytes (off={}, on={})",
        mem_off.vram_stats.render_target_bytes,
        mem_on.vram_stats.render_target_bytes
    );
    assert!(mem_on.gpu_vram_bytes > mem_off.gpu_vram_bytes);
}

// ===== Area H: F13.1 AimLab Preset, X/Y Sens, ADS/Zoom, FOV & Randomizer (T1-H01..T1-H05) =====

#[test]
fn t1_h01_f13_aimlab_preset_in_list_games_and_valorant_parity() {
    let list_out = run_cli(["--list-games"], CLI_TIMEOUT);
    assert!(list_out.success, "--list-games failed: {}", list_out.stderr);
    let parsed = parse_list_games(&list_out.stdout);
    assert!(parsed.is_json, "Expected JSON from --list-games");
    assert_eq!(parsed.entries.len(), 10, "Expected 10 game presets");
    let aimlab_entry = parsed
        .entries
        .iter()
        .find(|e| e.id == "aimlab")
        .expect("--list-games missing 'aimlab'");
    assert_approx_eq(
        aimlab_entry.game_yaw.expect("aimlab game_yaw"),
        GamePreset::AimLab.game_yaw(),
        1e-9,
        "list_aimlab_yaw",
    );
    assert_approx_eq(
        aimlab_entry
            .conversion_factor
            .expect("aimlab conversion_factor"),
        GamePreset::AimLab.conversion_factor(),
        1e-9,
        "list_aimlab_cf",
    );

    let al = eval_sens(&[
        "--game", "aimlab", "--sens", "0.42", "--dpi", "800", "--dx", "100", "--dy", "-50",
    ]);
    assert_eval_matches_preset(&al, GamePreset::AimLab, 0.42, 800.0);

    let val = eval_sens(&[
        "--game", "valorant", "--sens", "0.3", "--dpi", "800", "--dx", "100", "--dy", "-50",
    ]);
    assert_approx_eq(al.app_sens, val.app_sens, 1e-9, "al_val_app_sens");
    assert_approx_eq(al.deg_per_count, val.deg_per_count, 1e-9, "al_val_dpc");
    assert_approx_eq(al.cm_per_360, val.cm_per_360, 1e-9, "al_val_cm360");
    assert_approx_eq(al.delta_yaw_deg, val.delta_yaw_deg, 1e-9, "al_val_yaw");
    assert_approx_eq(
        al.delta_pitch_deg,
        val.delta_pitch_deg,
        1e-9,
        "al_val_pitch",
    );
    assert_vec3_approx_eq(al.forward, val.forward, 1e-9, "al_val_forward");
}

#[test]
fn t1_h02_f13_independent_xy_sensitivity() {
    let out = eval_sens(&[
        "--game", "aimlab", "--sens-x", "0.4", "--sens-y", "0.8", "--dx", "100", "--dy", "-100",
    ]);
    assert_approx_eq(
        out.in_game_sens_x.expect("in_game_sens_x"),
        0.4,
        1e-9,
        "in_game_sens_x",
    );
    assert_approx_eq(
        out.in_game_sens_y.expect("in_game_sens_y"),
        0.8,
        1e-9,
        "in_game_sens_y",
    );
    assert_approx_eq(
        out.app_sens_x.expect("app_sens_x"),
        GamePreset::AimLab.app_sensitivity(0.4),
        1e-9,
        "app_sens_x",
    );
    assert_approx_eq(
        out.app_sens_y.expect("app_sens_y"),
        GamePreset::AimLab.app_sensitivity(0.8),
        1e-9,
        "app_sens_y",
    );
    let expected = eval_camera_delta_xy(
        GamePreset::AimLab.deg_per_count(0.4),
        GamePreset::AimLab.deg_per_count(0.8),
        100.0,
        -100.0,
        false,
    );
    assert_approx_eq(out.delta_yaw_deg, expected.delta_yaw_deg, 1e-9, "xy_yaw");
    assert_approx_eq(
        out.delta_pitch_deg,
        expected.clamped_pitch_deg,
        1e-9,
        "xy_pitch",
    );
    assert_vec3_approx_eq(out.forward, expected.forward, 1e-9, "xy_fwd");

    let dir = TempTestDir::new("t1_h02");
    let tel = dir.child("tel.json");
    let (_, r, _) = run_scripted(
        [
            "--game",
            "aimlab",
            "--sens-x",
            "0.4",
            "--sens-y",
            "0.8",
            "--duration",
            "1.0",
        ],
        &tel,
        GPU_TIMEOUT,
    );
    assert_approx_eq(r.sens_x.expect("r.sens_x"), 0.4, 1e-9, "run_sens_x");
    assert_approx_eq(r.sens_y.expect("r.sens_y"), 0.8, 1e-9, "run_sens_y");
}

#[test]
fn t1_h03_f13_ads_zoom_focal_length_scaling_and_disable_fallback() {
    let focal = focal_length_zoom_scale(103.0, 70.0);

    let ads_default = eval_sens(&[
        "--game",
        "valorant",
        "--sens",
        "0.35",
        "--fov",
        "103",
        "--zoom-fov",
        "70",
        "--ads",
        "--dx",
        "100",
        "--dy",
        "-50",
    ]);
    assert_eq!(ads_default.ads_active, Some(true));
    assert_approx_eq(
        ads_default.active_fov_deg.expect("active_fov_deg"),
        70.0,
        1e-9,
        "ads_active_fov",
    );
    assert_approx_eq(
        ads_default.ads_focal_scale.expect("ads_focal_scale"),
        focal,
        1e-9,
        "ads_focal_scale",
    );
    let expected_eff = GamePreset::Valorant.app_sensitivity(0.35) * focal;
    assert_approx_eq(
        ads_default
            .effective_ads_sens_x
            .expect("effective_ads_sens_x"),
        expected_eff,
        1e-9,
        "eff_ads_x",
    );
    assert_approx_eq(
        ads_default.delta_yaw_deg,
        100.0 * GamePreset::Valorant.deg_per_count(0.35) * focal,
        1e-9,
        "ads_delta_yaw",
    );

    let ads_no_focal = eval_sens(&[
        "--game",
        "valorant",
        "--sens",
        "0.35",
        "--fov",
        "103",
        "--zoom-fov",
        "70",
        "--ads",
        "--no-ads-focal-scaling",
        "--dx",
        "100",
        "--dy",
        "0",
    ]);
    assert_approx_eq(
        ads_no_focal.ads_focal_scale.expect("no_focal_scale"),
        1.0,
        1e-9,
        "no_focal_scale",
    );
    assert_approx_eq(
        ads_no_focal.effective_ads_sens_x.expect("no_focal_eff_x"),
        GamePreset::Valorant.app_sensitivity(0.35),
        1e-9,
        "no_focal_eff_x",
    );

    let ads_custom = eval_sens(&[
        "--game",
        "aimlab",
        "--ads",
        "--ads-sens-x",
        "0.25",
        "--ads-sens-y",
        "0.3",
        "--ads-multiplier",
        "1.2",
        "--fov",
        "103",
        "--zoom-fov",
        "70",
        "--dx",
        "100",
        "--dy",
        "-100",
    ]);
    let eff_x = GamePreset::AimLab.app_sensitivity(0.25) * focal * 1.2;
    let eff_y = GamePreset::AimLab.app_sensitivity(0.30) * focal * 1.2;
    assert_approx_eq(
        ads_custom.effective_ads_sens_x.expect("custom_eff_x"),
        eff_x,
        1e-9,
        "custom_eff_x",
    );
    assert_approx_eq(
        ads_custom.effective_ads_sens_y.expect("custom_eff_y"),
        eff_y,
        1e-9,
        "custom_eff_y",
    );

    let ads_disabled = eval_sens(&[
        "--game",
        "valorant",
        "--sens",
        "0.35",
        "--fov",
        "103",
        "--zoom-fov",
        "70",
        "--ads",
        "--ads-enabled=false",
        "--dx",
        "100",
        "--dy",
        "0",
    ]);
    assert_eq!(ads_disabled.ads_active, Some(false));
    assert_approx_eq(
        ads_disabled.active_fov_deg.expect("hip_active_fov"),
        103.0,
        1e-9,
        "hip_active_fov",
    );
    assert_approx_eq(
        ads_disabled.delta_yaw_deg,
        100.0 * GamePreset::Valorant.deg_per_count(0.35),
        1e-9,
        "hip_fallback_yaw",
    );

    let dir = TempTestDir::new("t1_h03");
    let tel = dir.child("ads_run.json");
    let (_, r, _) = run_scripted(
        ["--ads-enabled=true", "--duration", "1.0"],
        &tel,
        GPU_TIMEOUT,
    );
    assert_eq!(r.ads_enabled, Some(true));
}

#[test]
fn t1_h04_f13_horizontal_to_vertical_fov_16_9_parity() {
    let f103 = eval_sens(&["--fov", "103", "--dx", "0", "--dy", "0"]);
    assert_approx_eq(
        f103.vertical_fov_deg.expect("vfov_103"),
        horiz_to_vert_fov_16_9(103.0),
        1e-9,
        "vfov_103",
    );
    assert_approx_eq(
        f103.active_fov_deg.expect("afov_103"),
        103.0,
        1e-9,
        "afov_103",
    );

    let f90 = eval_sens(&["--fov", "90", "--dx", "0", "--dy", "0"]);
    assert_approx_eq(
        f90.vertical_fov_deg.expect("vfov_90"),
        horiz_to_vert_fov_16_9(90.0),
        1e-9,
        "vfov_90",
    );
    assert_approx_eq(f90.active_fov_deg.expect("afov_90"), 90.0, 1e-9, "afov_90");
}

#[test]
fn t1_h05_f13_sensitivity_randomizer_off_determinism_and_enabled_variance() {
    let dir = TempTestDir::new("t1_h05");
    let tel_off_a = dir.child("off_a.json");
    let tel_off_b = dir.child("off_b.json");
    let tel_low = dir.child("rand_low.json");
    let tel_high = dir.child("rand_high.json");
    let tel_stoch = dir.child("rand_stoch.json");

    // 1) Off-by-default deterministic reproduction
    let off_args = [
        "--scenario",
        "sixshot",
        "--scripted-profile",
        "mixed",
        "--seed",
        "123",
        "--duration",
        "1.5",
    ];
    let (_, off_a, raw_off_a) = run_scripted(off_args, &tel_off_a, GPU_TIMEOUT);
    let (_, off_b, raw_off_b) = run_scripted(off_args, &tel_off_b, GPU_TIMEOUT);
    assert_eq!(off_a.randomizer_enabled, Some(false));
    assert_eq!(off_b.randomizer_enabled, Some(false));
    let _ = validate_f13_analytics_schema(&raw_off_a, &off_a);
    let _ = validate_f13_analytics_schema(&raw_off_b, &off_b);
    assert!(off_a.stats.shots.abs_diff(off_b.stats.shots) <= 1);
    assert!(off_a.stats.hits.abs_diff(off_b.stats.hits) <= 1);
    assert!(off_a.stats.misses.abs_diff(off_b.stats.misses) <= 1);

    // 2) Enabled randomizer bounded scaling effect under sens-sweep (0.1x vs 2.5x)
    let (_, r_low, raw_low) = run_scripted(
        [
            "--scenario",
            "gridshot",
            "--scripted-profile",
            "sens-sweep",
            "--seed",
            "99",
            "--sens-randomizer=true",
            "--rand-std-dev",
            "0.0",
            "--rand-min-mult",
            "0.1",
            "--rand-max-mult",
            "0.1",
            "--rand-seed",
            "77",
            "--duration",
            "1.2",
        ],
        &tel_low,
        GPU_TIMEOUT,
    );
    let (_, r_high, raw_high) = run_scripted(
        [
            "--scenario",
            "gridshot",
            "--scripted-profile",
            "sens-sweep",
            "--seed",
            "99",
            "--sens-randomizer=true",
            "--rand-std-dev",
            "0.0",
            "--rand-min-mult",
            "2.5",
            "--rand-max-mult",
            "2.5",
            "--rand-seed",
            "77",
            "--duration",
            "1.2",
        ],
        &tel_high,
        GPU_TIMEOUT,
    );
    assert_eq!(r_low.randomizer_enabled, Some(true));
    assert_eq!(r_high.randomizer_enabled, Some(true));
    let sc_low = validate_f13_analytics_schema(&raw_low, &r_low);
    let sc_high = validate_f13_analytics_schema(&raw_high, &r_high);
    assert!(
        sc_high.flick_error.mean_abs_error_deg > sc_low.flick_error.mean_abs_error_deg + 20.0,
        "Expected 2.5x randomizer multiplier to produce >20 deg larger sweep error than 0.1x (low={}, high={})",
        sc_low.flick_error.mean_abs_error_deg,
        sc_high.flick_error.mean_abs_error_deg
    );

    // 3) Stochastic bounded randomizer run completes cleanly with valid telemetry
    let (_, r_stoch, raw_stoch) = run_scripted(
        [
            "--scenario",
            "gridshot",
            "--scripted-profile",
            "sens-sweep",
            "--seed",
            "99",
            "--sens-randomizer=true",
            "--rand-std-dev",
            "0.4",
            "--rand-min-mult",
            "0.5",
            "--rand-max-mult",
            "1.8",
            "--rand-interval",
            "0.1",
            "--rand-seed",
            "88",
            "--duration",
            "1.2",
        ],
        &tel_stoch,
        GPU_TIMEOUT,
    );
    assert_eq!(r_stoch.randomizer_enabled, Some(true));
    let _ = validate_f13_analytics_schema(&raw_stoch, &r_stoch);
}

// ===== Area I: F13.2 Crosshair Builder, Cosmetics & Low-Latency Configs (T1-I01..T1-I03) =====

#[test]
fn t1_i01_f13_crosshair_builder_cli_and_config() {
    let dir = TempTestDir::new("t1_i01");
    let tel_cli = dir.child("cli.json");
    let (_, r_cli, raw_cli) = run_scripted(
        [
            "--crosshair-dot=true",
            "--crosshair-dot-size",
            "3.0",
            "--crosshair-length",
            "10.0",
            "--crosshair-thickness",
            "2.5",
            "--crosshair-gap",
            "4.0",
            "--crosshair-circle-radius",
            "12.0",
            "--crosshair-outline-opacity",
            "0.8",
            "--crosshair-color",
            "#00FF88FF",
            "--duration",
            "1.0",
        ],
        &tel_cli,
        GPU_TIMEOUT,
    );
    let _ = validate_f12_memory_schema(&raw_cli, &r_cli);

    let cfg_path = dir.child("crosshair_cfg.json");
    let cfg = AppConfigFile {
        crosshair_dot: Some(false),
        crosshair_dot_size: Some(2.0),
        crosshair_length: Some(8.0),
        crosshair_thickness: Some(2.0),
        crosshair_gap: Some(3.0),
        crosshair_circle_radius: Some(16.0),
        crosshair_outline_opacity: Some(0.5),
        crosshair_color: Some(ColorConfigValue::Str("0.1,0.9,0.5,1.0".to_string())),
        ..Default::default()
    };
    fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap()).unwrap();
    let cfg_str = cfg_path.to_string_lossy().into_owned();
    let tel_cfg = dir.child("cfg.json");
    let (_, r_cfg, raw_cfg) = run_scripted(
        ["--config", &cfg_str, "--duration", "1.0"],
        &tel_cfg,
        GPU_TIMEOUT,
    );
    let _ = validate_f12_memory_schema(&raw_cfg, &r_cfg);
    assert!(r_cfg.telemetry.sample_count > 0);
}

#[test]
fn t1_i02_f13_target_arena_cosmetics_and_bom_config() {
    let dir = TempTestDir::new("t1_i02");
    let cfg_path = dir.child("bom_cosmetics.json");
    let tel = dir.child("tel.json");

    let cfg = AppConfigFile {
        game: Some("aimlab".to_string()),
        in_game_sens: Some(0.42),
        dpi: Some(800.0),
        fov_deg: Some(103.0),
        scenario: Some("multiclick".to_string()),
        duration_secs: Some(1.5),
        target_color: Some(ColorConfigValue::Str("#FF3344".to_string())),
        hit_target_color: Some(ColorConfigValue::Str("0.2,1.0,0.2,1.0".to_string())),
        miss_target_color: Some(ColorConfigValue::Rgba([0.9, 0.1, 0.1, 1.0])),
        target_metallic: Some(0.4),
        target_smoothness: Some(0.7),
        healthbar_scale: Some(1.2),
        healthbar_opacity: Some(0.9),
        arena_floor_tint: Some(ColorConfigValue::Rgba([1.2, 1.2, 1.2, 1.5])),
        arena_wall_tint: Some(ColorConfigValue::Str("#445566".to_string())),
        arena_sky_tint: Some(ColorConfigValue::Rgba([0.1, 0.2, 0.3, 1.0])),
        audio_enabled: Some(false),
        hit_sound_cooldown_secs: Some(0.05),
        audio_pitch_scaling: Some(false),
        ..Default::default()
    };
    let json_body = serde_json::to_string_pretty(&cfg).unwrap();
    let mut bom_bytes = vec![0xEF_u8, 0xBB, 0xBF];
    bom_bytes.extend_from_slice(json_body.as_bytes());
    fs::write(&cfg_path, bom_bytes).unwrap();
    let cfg_str = cfg_path.to_string_lossy().into_owned();

    let (_, r, raw) = run_scripted(["--config", &cfg_str], &tel, GPU_TIMEOUT);
    assert_eq!(normalize_game_name(&r.game), "aimlab");
    assert_eq!(normalize_scenario_name(&r.scenario), "multiclick");
    assert!(r.stats.hits > 0);
    let _ = validate_f12_memory_schema(&raw, &r);
    let _ = validate_f13_analytics_schema(&raw, &r);
}

#[test]
fn t1_i03_f13_low_latency_cli_and_config_flags() {
    let dir = TempTestDir::new("t1_i03");
    let tel_cli = dir.child("cli.json");
    let (_, r_cli, raw_cli) = run_scripted(
        [
            "--max-queued-frames",
            "2",
            "--fps-limit",
            "144",
            "--post-processing-fx=false",
            "--duration",
            "1.0",
        ],
        &tel_cli,
        GPU_TIMEOUT,
    );
    let _ = validate_f12_memory_schema(&raw_cli, &r_cli);
    assert!(r_cli.telemetry.sample_count > 0);

    let cfg_path = dir.child("ll_cfg.json");
    let cfg = AppConfigFile {
        max_queued_frames: Some(1),
        fps_limit: Some(240),
        post_processing_fx: Some(true),
        ..Default::default()
    };
    fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap()).unwrap();
    let cfg_str = cfg_path.to_string_lossy().into_owned();
    let tel_cfg = dir.child("cfg.json");
    let (_, r_cfg, raw_cfg) = run_scripted(
        ["--config", &cfg_str, "--duration", "1.0"],
        &tel_cfg,
        GPU_TIMEOUT,
    );
    let mem_cli = validate_f12_memory_schema(&raw_cli, &r_cli);
    let mem_cfg = validate_f12_memory_schema(&raw_cfg, &r_cfg);
    assert!(mem_cfg.gpu_vram_bytes > mem_cli.gpu_vram_bytes);
}

// ===== Area J: F13.3 7 New Scenarios & Headshot 2x Scoring (T1-J01..T1-J04) =====

#[test]
fn t1_j01_f13_static_flick_scenarios_sixshot_and_spidershot() {
    let dir = TempTestDir::new("t1_j01");
    for scenario in ["sixshot", "spidershot"] {
        let tel_hits = dir.child(&format!("{scenario}_hits.json"));
        let (_, r_hits, raw_hits) = run_scripted(
            [
                "--scenario",
                scenario,
                "--scripted-profile",
                "aim-hits",
                "--duration",
                "1.5",
            ],
            &tel_hits,
            GPU_TIMEOUT,
        );
        assert_eq!(normalize_scenario_name(&r_hits.scenario), scenario);
        let sc_hits = validate_f13_analytics_schema(&raw_hits, &r_hits);
        assert!(sc_hits.kill_total > 0, "{scenario} expected kills > 0");
        assert!(sc_hits.bodyshots > 0);
        assert_eq!(sc_hits.headshots, 0);

        let tel_mix = dir.child(&format!("{scenario}_mixed.json"));
        let (_, r_mix, raw_mix) = run_scripted(
            [
                "--scenario",
                scenario,
                "--scripted-profile",
                "mixed",
                "--duration",
                "1.5",
            ],
            &tel_mix,
            GPU_TIMEOUT,
        );
        let _ = validate_f13_analytics_schema(&raw_mix, &r_mix);
        assert!(r_mix.stats.hits > 0 && r_mix.stats.misses > 0);
    }
}

#[test]
fn t1_j02_f13_1w1t_dynamic_hits_and_lifetime_despawn() {
    let dir = TempTestDir::new("t1_j02");
    let tel_hits = dir.child("1w1t_hits.json");
    let (_, r_hits, raw_hits) = run_scripted(
        [
            "--scenario",
            "1w1t",
            "--scripted-profile",
            "aim-hits",
            "--duration",
            "1.5",
        ],
        &tel_hits,
        GPU_TIMEOUT,
    );
    assert_eq!(normalize_scenario_name(&r_hits.scenario), "1w1t");
    let sc_hits = validate_f13_analytics_schema(&raw_hits, &r_hits);
    assert!(sc_hits.kill_total > 0);
    assert_eq!(sc_hits.despawns, 0);

    let tel_miss = dir.child("1w1t_miss.json");
    let (_, r_miss, raw_miss) = run_scripted(
        [
            "--scenario",
            "1w1t",
            "--scripted-profile",
            "miss-only",
            "--duration",
            "2.6",
        ],
        &tel_miss,
        GPU_TIMEOUT,
    );
    let sc_miss = validate_f13_analytics_schema(&raw_miss, &r_miss);
    assert_eq!(r_miss.stats.hits, 0);
    assert!(r_miss.stats.misses > 0);
    assert!(
        sc_miss.despawns >= 1,
        "Expected LifeTimeDespawn >= 1 on 2.6s miss-only 1w1t, got {:?}",
        sc_miss.despawns
    );
}

#[test]
fn t1_j03_f13_headshot_2x_scoring_controlstrafes_and_multiclick() {
    let dir = TempTestDir::new("t1_j03");
    for scenario in ["controlstrafes", "multiclick"] {
        let tel_hs = dir.child(&format!("{scenario}_hs.json"));
        let (_, r_hs, raw_hs) = run_scripted(
            [
                "--scenario",
                scenario,
                "--scripted-profile",
                "aim-hits",
                "--duration",
                "1.5",
            ],
            &tel_hs,
            GPU_TIMEOUT,
        );
        assert_eq!(normalize_scenario_name(&r_hs.scenario), scenario);
        let sc_hs = validate_f13_analytics_schema(&raw_hs, &r_hs);
        assert!(
            sc_hs.headshots > 0,
            "{scenario} aim-hits expected headshots > 0"
        );
        assert_eq!(sc_hs.bodyshots, 0);

        let tel_mix = dir.child(&format!("{scenario}_mix.json"));
        let (_, r_mix, raw_mix) = run_scripted(
            [
                "--scenario",
                scenario,
                "--scripted-profile",
                "mixed",
                "--duration",
                "1.5",
            ],
            &tel_mix,
            GPU_TIMEOUT,
        );
        let sc_mix = validate_f13_analytics_schema(&raw_mix, &r_mix);
        assert!(
            sc_mix.bodyshots > 0,
            "{scenario} mixed expected bodyshots > 0"
        );
        assert_eq!(sc_mix.headshots, 0);

        let hs_rate = (r_hs.stats.score as f64) / (r_hs.stats.hits as f64);
        let mix_rate = (r_mix.stats.score as f64) / (r_mix.stats.hits as f64);
        assert!(
            hs_rate > mix_rate * 1.4,
            "{scenario} expected 2x headshot rate > 1.4x mixed rate (hs={hs_rate}, mix={mix_rate})"
        );
    }
}

#[test]
fn t1_j04_f13_smooth_pill_and_target_switch() {
    let dir = TempTestDir::new("t1_j04");

    let tel_sp_hits = dir.child("smooth_pill_hits.json");
    let (_, r_sp_hits, raw_sp_hits) = run_scripted(
        [
            "--scenario",
            "smooth_pill",
            "--scripted-profile",
            "aim-hits",
            "--duration",
            "1.5",
        ],
        &tel_sp_hits,
        GPU_TIMEOUT,
    );
    assert_eq!(normalize_scenario_name(&r_sp_hits.scenario), "smooth_pill");
    let sc_sp_hits = validate_f13_analytics_schema(&raw_sp_hits, &r_sp_hits);
    assert!(r_sp_hits.stats.hits > 0);
    assert!(
        sc_sp_hits.tracking.otr >= 0.8,
        "Expected smooth_pill aim-hits OTR >= 0.8, got {}",
        sc_sp_hits.tracking.otr
    );

    let tel_ts = dir.child("target_switch_hits.json");
    let (_, r_ts, raw_ts) = run_scripted(
        [
            "--scenario",
            "target_switch",
            "--scripted-profile",
            "aim-hits",
            "--duration",
            "1.5",
        ],
        &tel_ts,
        GPU_TIMEOUT,
    );
    assert_eq!(normalize_scenario_name(&r_ts.scenario), "target_switch");
    let sc_ts = validate_f13_analytics_schema(&raw_ts, &r_ts);
    assert!(sc_ts.kill_total > 0);
    assert!(sc_ts.bodyshots > 0);
}

// ===== Area K: F13.4 Aim Lab Scorecard & Analytics JSON (T1-K01..T1-K03) =====

#[test]
fn t1_k01_f13_scorecard_core_metrics_consistent_with_stats() {
    let dir = TempTestDir::new("t1_k01");
    let tel = dir.child("tel.json");
    let (_, r, raw) = run_scripted(
        [
            "--scenario",
            "multiclick",
            "--scripted-profile",
            "aim-hits",
            "--duration",
            "1.5",
        ],
        &tel,
        GPU_TIMEOUT,
    );
    let sc = validate_f13_analytics_schema(&raw, &r);
    assert!(sc.kill_total > 0);
    assert!(sc.headshots > 0);
    assert!(sc.time_per_kill_ms > 0.0);
    assert!(sc.kills_per_sec > 0.0);
    assert_approx_eq(
        r.stats.time_per_kill_ms.expect("stats.time_per_kill_ms"),
        sc.time_per_kill_ms,
        1e-6,
        "tpk_sync",
    );
    assert_approx_eq(
        r.stats.kills_per_sec.expect("stats.kills_per_sec"),
        sc.kills_per_sec,
        1e-6,
        "kps_sync",
    );
}

#[test]
fn t1_k02_f13_eight_sector_and_flick_error_telemetry() {
    let dir = TempTestDir::new("t1_k02");
    let tel = dir.child("tel.json");
    let (_, r, raw) = run_scripted(
        [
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
    let sc = validate_f13_analytics_schema(&raw, &r);
    assert!(sc.acc_sectors.iter().any(|&a| a > 0.0));
    assert!(sc.rt_sectors_ms.iter().any(|&rt| rt > 0.0));
    assert_eq!(sc.miss_sectors.total(), r.stats.misses);
    assert!(sc.flick_error.sample_count > 0);
    assert!(sc.flick_error.on_targets > 0);
    assert!(sc.flick_error.overshoots + sc.flick_error.undershoots > 0);
}

#[test]
fn t1_k03_f13_tracking_otr_time_on_off_and_smoothness() {
    let dir = TempTestDir::new("t1_k03");
    let tel = dir.child("tel.json");
    let (_, r, raw) = run_scripted(
        [
            "--scenario",
            "smooth_pill",
            "--scripted-profile",
            "mixed",
            "--duration",
            "1.5",
        ],
        &tel,
        GPU_TIMEOUT,
    );
    let sc = validate_f13_analytics_schema(&raw, &r);
    assert!(
        sc.tracking.otr > 0.1 && sc.tracking.otr < 0.95,
        "Expected mixed smooth_pill OTR in (0.1, 0.95), got {}",
        sc.tracking.otr
    );
    assert!(sc.tracking.avg_time_on_ms > 0.0);
    assert!(sc.tracking.avg_time_off_ms > 0.0);
    assert!(sc.tracking.max_time_on_ms + 1e-6 >= sc.tracking.avg_time_on_ms);
    assert!(sc.tracking.max_time_off_ms + 1e-6 >= sc.tracking.avg_time_off_ms);
    assert!(sc.tracking.smoothness > 0.0);
}

// ===== Area L: M3.6 Background Testing & Laptop-Screen-Only Enforcement (T1-L01..T1-L03) =====

#[test]
fn t1_l01_m36_default_scripted_run_opens_on_laptop_screen_only_no_focus_steal() {
    let dir = TempTestDir::new("t1_l01");
    let tel = dir.child("default_laptop.json");
    let opts = ScriptedRunOptions {
        inject_cli_defaults: false,
        clear_monitor_env: true,
        env_overrides: &[],
    };
    let (_, r, _) = run_scripted_with_options(["--duration", "1.0"], &tel, GPU_TIMEOUT, opts);
    let wp = r
        .window_placement
        .as_ref()
        .expect("window_placement must be present");

    assert_eq!(wp.device_name, r"\\.\DISPLAY1");
    assert!(wp.is_internal, "expected internal laptop panel: {wp:?}");
    assert!(!wp.is_primary, "expected non-primary panel: {wp:?}");
    assert!(!wp.is_dell, "expected non-Dell panel: {wp:?}");
    assert!(wp.background_mode, "expected background_mode=true: {wp:?}");
    assert!(
        wp.verified_on_target,
        "expected verified_on_target=true: {wp:?}"
    );
    assert!(
        wp.foreground_untouched,
        "expected foreground_untouched=true: {wp:?}"
    );
    assert!(wp.monitor_bounds.contains_rect(wp.actual_window_rect));

    if let Some((l, t, right, b)) = laptop_monitor_bounds() {
        let host_lap = MonitorBoundsReport {
            left: l,
            top: t,
            right,
            bottom: b,
        };
        assert_eq!(wp.monitor_bounds, host_lap);
        assert!(host_lap.contains_rect(wp.actual_window_rect));
    }
    for (dl, dt, dr, db) in dell_monitor_bounds() {
        let dell = MonitorBoundsReport {
            left: dl,
            top: dt,
            right: dr,
            bottom: db,
        };
        assert!(
            !dell.intersects(wp.actual_window_rect),
            "Window rect {:?} intersected Dell monitor {:?}",
            wp.actual_window_rect,
            dell
        );
    }
}

#[test]
fn t1_l02_m36_explicit_monitor_flags_non_dell_and_named_cmn153c() {
    let dir = TempTestDir::new("t1_l02");
    for (label, monitor_arg) in [
        ("laptop", "laptop"),
        ("non_dell", "non-dell"),
        ("cmn153c", "CMN153C"),
    ] {
        let tel = dir.child(&format!("{label}.json"));
        let (_, r, _) = run_scripted(
            [
                "--monitor",
                monitor_arg,
                "--background-test",
                "--duration",
                "1.0",
            ],
            &tel,
            GPU_TIMEOUT,
        );
        let wp = r
            .window_placement
            .as_ref()
            .expect("window_placement must be present");
        assert_eq!(
            wp.device_name, r"\\.\DISPLAY1",
            "case '{label}' resolved to unexpected display '{}'",
            wp.device_name
        );
        assert!(wp.is_internal);
        assert!(!wp.is_primary);
        assert!(!wp.is_dell);
        assert!(wp.background_mode);
        assert!(wp.verified_on_target);
        assert!(wp.foreground_untouched);
    }
}

#[test]
fn t1_l03_m36_env_vars_and_cli_override_precedence() {
    let dir = TempTestDir::new("t1_l03");

    // 1. Env vars alone (no CLI monitor/background flags) route to laptop in background
    let tel_env = dir.child("env_only.json");
    let env_opts = ScriptedRunOptions {
        inject_cli_defaults: false,
        clear_monitor_env: true,
        env_overrides: &[
            ("AIMTRAINER_TEST_MONITOR", "laptop"),
            ("AIMTRAINER_BACKGROUND_TEST", "1"),
        ],
    };
    let (_, r_env, _) =
        run_scripted_with_options(["--duration", "1.0"], &tel_env, GPU_TIMEOUT, env_opts);
    let wp_env = r_env.window_placement.as_ref().expect("wp_env");
    assert_eq!(wp_env.device_name, r"\\.\DISPLAY1");
    assert!(wp_env.is_internal);
    assert!(!wp_env.is_dell);
    assert!(wp_env.background_mode);
    assert!(wp_env.foreground_untouched);
    assert!(wp_env.verified_on_target);

    // 2. CLI `--monitor laptop` overrides `AIMTRAINER_TEST_MONITOR=primary`
    let tel_override = dir.child("cli_overrides_env.json");
    let override_opts = ScriptedRunOptions {
        inject_cli_defaults: false,
        clear_monitor_env: true,
        env_overrides: &[("AIMTRAINER_TEST_MONITOR", "primary")],
    };
    let (_, r_ovr, _) = run_scripted_with_options(
        ["--monitor", "laptop", "--duration", "1.0"],
        &tel_override,
        GPU_TIMEOUT,
        override_opts,
    );
    let wp_ovr = r_ovr.window_placement.as_ref().expect("wp_ovr");
    assert_eq!(wp_ovr.device_name, r"\\.\DISPLAY1");
    assert!(wp_ovr.is_internal);
    assert!(!wp_ovr.is_primary);
    assert!(!wp_ovr.is_dell);
    assert!(wp_ovr.background_mode);
    assert!(wp_ovr.foreground_untouched);
    assert!(wp_ovr.verified_on_target);
}
