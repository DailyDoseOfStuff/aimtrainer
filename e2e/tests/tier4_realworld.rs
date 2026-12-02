use std::fs;
use std::time::Duration;

use aimtrainer_e2e::ref_math::{GamePreset, assert_approx_eq, assert_vec3_approx_eq};
use aimtrainer_e2e::runner::{TempTestDir, run_cli, run_scripted};
use aimtrainer_e2e::schema::{
    AppConfigFile, ColorConfigValue, EvalSensOutput, is_hardware_adapter, normalize_backend,
    normalize_game_name, normalize_present_mode, normalize_scenario_name, parse_list_games,
    validate_f12_memory_schema, validate_f13_analytics_schema,
};

const CLI_TIMEOUT: Duration = Duration::from_secs(15);
const GPU_TIMEOUT: Duration = Duration::from_secs(45);

fn eval_sens(args: &[&str]) -> EvalSensOutput {
    let mut full = vec!["--eval-sens-json"];
    full.extend_from_slice(args);
    let out = run_cli(&full, CLI_TIMEOUT);
    assert!(
        out.success,
        "--eval-sens-json {:?} failed: {}",
        full, out.stderr
    );
    serde_json::from_str::<EvalSensOutput>(out.stdout.trim())
        .unwrap_or_else(|e| panic!("Bad eval JSON: {e}\n{}", out.stdout))
}

#[test]
fn t4_01_valorant_onboarding_and_calibration() {
    let dir = TempTestDir::new("t4_01");

    // 1) Discover supported games
    let list = run_cli(["--list-games"], CLI_TIMEOUT);
    assert!(list.success);
    let parsed = parse_list_games(&list.stdout);
    if parsed.is_json {
        assert!(parsed.entries.iter().any(|e| e.id == "valorant"));
    } else {
        assert!(list.stdout.to_ascii_lowercase().contains("valorant"));
    }

    // 2) Calibrate Valorant 0.3 @ 800 DPI
    let eval = eval_sens(&[
        "--game", "valorant", "--sens", "0.3", "--dpi", "800", "--dx", "1000", "--dy", "0",
    ]);
    assert_approx_eq(eval.cm_per_360, 54.42857142857143, 1e-6, "t4_01_eval_cm");
    assert_approx_eq(
        eval.conversion_factor,
        GamePreset::Valorant.conversion_factor(),
        1e-6,
        "t4_01_eval_cf",
    );

    // 3) Save user config.json
    let cfg_path = dir.child("config.json");
    let cfg = AppConfigFile {
        game: Some("valorant".to_string()),
        in_game_sens: Some(0.3),
        dpi: Some(800.0),
        fov_deg: Some(103.0),
        present_mode: Some("immediate".to_string()),
        ..Default::default()
    };
    fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap()).unwrap();
    let cfg_str = cfg_path.to_string_lossy().into_owned();

    // 4) Run 3s Gridshot session with saved config
    let tel = dir.child("out.json");
    let (_, r, _) = run_scripted(
        [
            "--config",
            &cfg_str,
            "--scenario",
            "gridshot",
            "--scripted-profile",
            "aim-hits",
            "--duration",
            "3.0",
        ],
        &tel,
        GPU_TIMEOUT,
    );
    assert_eq!(normalize_game_name(&r.game), "valorant");
    assert_approx_eq(r.cm_per_360, 54.42857142857143, 1e-6, "t4_01_run_cm");
    assert_approx_eq(
        r.conversion_factor,
        GamePreset::Valorant.conversion_factor(),
        1e-6,
        "t4_01_run_cf",
    );
    assert!(r.stats.hits > 0);
    assert!(r.stats.accuracy_pct >= 80.0);
    assert!(r.stats.elapsed_secs >= 2.5);
}

#[test]
fn t4_02_ow2_to_valorant_muscle_memory_parity() {
    let dir = TempTestDir::new("t4_02");

    let ow_eval = eval_sens(&[
        "--game",
        "overwatch",
        "--sens",
        "3.1818181818181817",
        "--dpi",
        "800",
        "--dx",
        "400",
        "--dy",
        "-120",
    ]);
    let val_eval = eval_sens(&[
        "--game", "valorant", "--sens", "0.3", "--dpi", "800", "--dx", "400", "--dy", "-120",
    ]);
    assert_approx_eq(ow_eval.deg_per_count, 0.021, 1e-6, "ow_dpc");
    assert_approx_eq(val_eval.deg_per_count, 0.021, 1e-6, "val_dpc");
    assert_approx_eq(ow_eval.cm_per_360, val_eval.cm_per_360, 1e-6, "cm_parity");
    assert_vec3_approx_eq(ow_eval.forward, val_eval.forward, 1e-6, "fwd_parity");

    let ow_tel = dir.child("ow_flick.json");
    let (_, ow_run, _) = run_scripted(
        [
            "--game",
            "overwatch",
            "--sens",
            "3.1818181818181817",
            "--dpi",
            "800",
            "--scenario",
            "flick",
            "--scripted-profile",
            "aim-hits",
            "--duration",
            "2.0",
        ],
        &ow_tel,
        GPU_TIMEOUT,
    );
    let val_tel = dir.child("val_flick.json");
    let (_, val_run, _) = run_scripted(
        [
            "--game",
            "valorant",
            "--sens",
            "0.3",
            "--dpi",
            "800",
            "--scenario",
            "flick",
            "--scripted-profile",
            "aim-hits",
            "--duration",
            "2.0",
        ],
        &val_tel,
        GPU_TIMEOUT,
    );
    assert!(ow_run.stats.hits > 0 && val_run.stats.hits > 0);
}

#[test]
fn t4_03_r6s_custom_multiplier_setup() {
    let dir = TempTestDir::new("t4_03");
    let preset = GamePreset::RainbowSixSiege {
        multiplier: 0.00223,
    };

    let eval = eval_sens(&[
        "--game",
        "r6s",
        "--r6-multiplier",
        "0.00223",
        "--sens",
        "36",
        "--dpi",
        "800",
        "--dx",
        "500",
        "--dy",
        "0",
    ]);
    assert_approx_eq(
        eval.cm_per_360,
        preset.cm_per_360(36.0, 800.0),
        1e-6,
        "r6_eval_cm",
    );
    assert_approx_eq(
        eval.conversion_factor,
        preset.conversion_factor(),
        1e-6,
        "r6_eval_cf",
    );

    let tel = dir.child("r6_micro.json");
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
            "--scenario",
            "microshot",
            "--scripted-profile",
            "aim-hits",
            "--duration",
            "2.5",
        ],
        &tel,
        GPU_TIMEOUT,
    );
    assert_approx_eq(
        r.cm_per_360,
        preset.cm_per_360(36.0, 800.0),
        1e-6,
        "r6_run_cm",
    );
    assert_approx_eq(
        r.conversion_factor,
        preset.conversion_factor(),
        1e-6,
        "r6_run_cf",
    );
    assert!(r.stats.hits > 0);
    assert_eq!(r.stats.shots, r.stats.hits + r.stats.misses);
}

#[test]
fn t4_04_four_scenario_daily_training_routine() {
    let dir = TempTestDir::new("t4_04");
    let cfg_path = dir.child("routine.json");
    let cfg = AppConfigFile {
        game: Some("valorant".to_string()),
        in_game_sens: Some(0.35),
        dpi: Some(800.0),
        present_mode: Some("immediate".to_string()),
        ..Default::default()
    };
    fs::write(&cfg_path, serde_json::to_string_pretty(&cfg).unwrap()).unwrap();
    let cfg_str = cfg_path.to_string_lossy().into_owned();

    for scenario in ["gridshot", "flick", "microshot", "tracking"] {
        let tel = dir.child(&format!("{scenario}.json"));
        let (_, r, _) = run_scripted(
            [
                "--config",
                &cfg_str,
                "--scenario",
                scenario,
                "--scripted-profile",
                "aim-hits",
                "--duration",
                "2.0",
            ],
            &tel,
            GPU_TIMEOUT,
        );
        assert_eq!(normalize_game_name(&r.game), "valorant");
        assert_eq!(normalize_scenario_name(&r.scenario), scenario);
        assert!(r.stats.elapsed_secs >= 1.5);
        assert!(r.telemetry.sample_count > 0);
        if scenario == "tracking" {
            assert!(
                r.stats.shots > 0 || r.stats.hits > 0,
                "Expected shots > 0 or hits > 0 for tracking, got {:?}",
                r.stats
            );
        } else {
            assert!(
                r.stats.hits > 0,
                "Expected hits > 0 for {scenario} with aim-hits, got {:?}",
                r.stats
            );
        }
        assert!(
            is_hardware_adapter(&r.adapter_name),
            "Expected hardware adapter for {scenario}, got '{}'",
            r.adapter_name
        );
    }
}

#[test]
fn t4_05_high_fps_low_latency_release_benchmark() {
    let dir = TempTestDir::new("t4_05");
    let tel = dir.child("bench.json");
    let (_, r, _) = run_scripted(
        [
            "--scenario",
            "gridshot",
            "--game",
            "valorant",
            "--sens",
            "0.3",
            "--present-mode",
            "immediate",
            "--scripted-profile",
            "mixed",
            "--duration",
            "5.0",
        ],
        &tel,
        GPU_TIMEOUT,
    );

    assert!(
        r.adapter_name.contains("RTX 3050 Ti") && is_hardware_adapter(&r.adapter_name),
        "Expected NVIDIA RTX 3050 Ti adapter, got '{}'",
        r.adapter_name
    );
    assert_eq!(normalize_backend(&r.backend), "dx12");
    assert_eq!(normalize_present_mode(&r.present_mode), "immediate");

    let t = &r.telemetry;
    assert!(t.fps >= 120.0, "fps below 120: {}", t.fps);
    assert!(
        t.mean_frame_ms <= 8.33,
        "mean_frame_ms > 8.33: {}",
        t.mean_frame_ms
    );
    assert!(
        t.p95_frame_ms <= 12.0,
        "p95_frame_ms > 12.0: {}",
        t.p95_frame_ms
    );
    assert!(
        t.p99_frame_ms <= 20.0,
        "p99_frame_ms > 20.0: {}",
        t.p99_frame_ms
    );
    assert!(
        t.max_frame_ms <= 50.0,
        "max_frame_ms > 50.0: {}",
        t.max_frame_ms
    );

    assert!(t.input_proc_samples > 0);
    assert!(
        t.input_proc_max_us > 0.0,
        "Expected non-zero measured input_proc_max_us when input_proc_samples > 0, got {}",
        t.input_proc_max_us
    );
    assert!(
        t.input_proc_mean_us <= 100.0,
        "input_proc_mean_us > 100: {}",
        t.input_proc_mean_us
    );
    assert!(
        t.input_proc_p99_us <= 500.0,
        "input_proc_p99_us > 500: {}",
        t.input_proc_p99_us
    );
    assert!(
        t.input_proc_max_us <= 2000.0,
        "input_proc_max_us > 2000: {}",
        t.input_proc_max_us
    );

    assert!(r.stats.hits > 0 && r.stats.misses > 0);
}

#[test]
fn t4_06_immediate_vs_fifo_latency_comparison() {
    let dir = TempTestDir::new("t4_06");
    let imm_tel = dir.child("immediate.json");
    let fifo_tel = dir.child("fifo.json");

    let (_, imm, _) = run_scripted(
        [
            "--scenario",
            "gridshot",
            "--present-mode",
            "immediate",
            "--duration",
            "3.0",
        ],
        &imm_tel,
        GPU_TIMEOUT,
    );
    let (_, fifo, _) = run_scripted(
        [
            "--scenario",
            "gridshot",
            "--present-mode",
            "fifo",
            "--duration",
            "3.0",
        ],
        &fifo_tel,
        GPU_TIMEOUT,
    );

    assert!(
        imm.telemetry.fps >= 120.0,
        "Immediate FPS expected >= 120, got {}",
        imm.telemetry.fps
    );
    assert!(
        imm.telemetry.fps > fifo.telemetry.fps,
        "Expected immediate fps ({}) > fifo fps ({})",
        imm.telemetry.fps,
        fifo.telemetry.fps
    );
    assert!(
        imm.telemetry.mean_frame_ms < fifo.telemetry.mean_frame_ms,
        "Expected immediate mean_frame_ms ({}) < fifo mean_frame_ms ({})",
        imm.telemetry.mean_frame_ms,
        fifo.telemetry.mean_frame_ms
    );
}

#[test]
fn t4_07_sustained_rapid_turn_stress_stability() {
    let dir = TempTestDir::new("t4_07");
    let tel = dir.child("stress.json");
    let (_, r, _) = run_scripted(
        [
            "--scenario",
            "tracking",
            "--scripted-profile",
            "rapid-turn",
            "--present-mode",
            "immediate",
            "--duration",
            "5.0",
        ],
        &tel,
        GPU_TIMEOUT,
    );

    assert!(r.telemetry.sample_count >= 300);
    assert!(
        r.telemetry.p99_frame_ms <= 20.0,
        "Stress p99_frame_ms > 20.0: {}",
        r.telemetry.p99_frame_ms
    );
    assert!(
        r.telemetry.input_proc_p99_us <= 500.0,
        "Stress input_proc_p99_us > 500.0: {}",
        r.telemetry.input_proc_p99_us
    );
}

#[test]
fn t4_08_f12_sustained_ram_flatness_and_vram_residency() {
    let dir = TempTestDir::new("t4_08");
    let tel_short = dir.child("short_1_5s.json");
    let tel_long = dir.child("long_5_0s.json");

    let (_, r_short, raw_short) = run_scripted(
        [
            "--scenario",
            "gridshot",
            "--present-mode",
            "immediate",
            "--scripted-profile",
            "mixed",
            "--duration",
            "1.5",
        ],
        &tel_short,
        GPU_TIMEOUT,
    );
    let (_, r_long, raw_long) = run_scripted(
        [
            "--scenario",
            "gridshot",
            "--present-mode",
            "immediate",
            "--scripted-profile",
            "mixed",
            "--duration",
            "5.0",
        ],
        &tel_long,
        GPU_TIMEOUT,
    );

    let mem_short = validate_f12_memory_schema(&raw_short, &r_short);
    let mem_long = validate_f12_memory_schema(&raw_long, &r_long);

    assert!(r_long.telemetry.sample_count > r_short.telemetry.sample_count * 2);
    assert_eq!(mem_long.gpu_vram_bytes, mem_short.gpu_vram_bytes);
    assert!(
        mem_long.working_set_bytes < 512 * 1024 * 1024,
        "Sustained working_set_bytes exceeded 512 MiB: {}",
        mem_long.working_set_bytes
    );

    let max_ram_growth = 32 * 1024 * 1024;
    assert!(
        mem_long.working_set_bytes <= mem_short.working_set_bytes + max_ram_growth,
        "Working set grew > 32 MiB from 1.5s ({}) to 5.0s ({})",
        mem_short.working_set_bytes,
        mem_long.working_set_bytes
    );
    assert!(
        mem_long.private_bytes <= mem_short.private_bytes + max_ram_growth,
        "Private bytes grew > 32 MiB from 1.5s ({}) to 5.0s ({})",
        mem_short.private_bytes,
        mem_long.private_bytes
    );
}

#[test]
fn t4_09_aimlab_playlist_benchmark_and_full_analytics() {
    let dir = TempTestDir::new("t4_09");

    // 1) Verify AimLab preset in --list-games and calibrate 0.42 @ 800 DPI + ADS
    let list = run_cli(["--list-games"], CLI_TIMEOUT);
    assert!(list.success);
    let parsed = parse_list_games(&list.stdout);
    assert!(parsed.entries.iter().any(|e| e.id == "aimlab"));

    let eval = eval_sens(&[
        "--game",
        "aimlab",
        "--sens",
        "0.42",
        "--dpi",
        "800",
        "--ads",
        "--zoom-fov",
        "70",
        "--dx",
        "400",
        "--dy",
        "-100",
    ]);
    assert_approx_eq(eval.cm_per_360, 54.42857142857143, 1e-6, "t4_09_cm");
    assert_eq!(eval.ads_active, Some(true));

    // 2) Save Aim Lab profile config with BOM, crosshair builder, cosmetics, low-latency
    let cfg_path = dir.child("aimlab_profile.json");
    let cfg = AppConfigFile {
        game: Some("aimlab".to_string()),
        in_game_sens: Some(0.42),
        dpi: Some(800.0),
        fov_deg: Some(103.0),
        zoom_fov_deg: Some(70.0),
        ads_enabled: Some(true),
        present_mode: Some("immediate".to_string()),
        max_queued_frames: Some(1),
        crosshair_dot: Some(true),
        crosshair_length: Some(8.0),
        crosshair_color: Some(ColorConfigValue::Str("#00FF88FF".to_string())),
        target_color: Some(ColorConfigValue::Str("#00AAFFFF".to_string())),
        arena_floor_tint: Some(ColorConfigValue::Rgba([1.0, 1.0, 1.0, 1.0])),
        audio_enabled: Some(false),
        ..Default::default()
    };
    let mut bom = vec![0xEF_u8, 0xBB, 0xBF];
    bom.extend_from_slice(serde_json::to_string_pretty(&cfg).unwrap().as_bytes());
    fs::write(&cfg_path, bom).unwrap();
    let cfg_str = cfg_path.to_string_lossy().into_owned();

    // 3) Run 4-scenario Aim Lab / KovaaK's playlist
    for (scenario, profile) in [
        ("sixshot", "mixed"),
        ("controlstrafes", "aim-hits"),
        ("smooth_pill", "mixed"),
        ("target_switch", "aim-hits"),
    ] {
        let tel = dir.child(&format!("{scenario}.json"));
        let (_, r, raw) = run_scripted(
            [
                "--config",
                &cfg_str,
                "--scenario",
                scenario,
                "--scripted-profile",
                profile,
                "--duration",
                "1.5",
            ],
            &tel,
            GPU_TIMEOUT,
        );
        assert_eq!(normalize_game_name(&r.game), "aimlab");
        assert_eq!(normalize_scenario_name(&r.scenario), scenario);
        assert!(r.adapter_name.contains("RTX 3050 Ti") && is_hardware_adapter(&r.adapter_name));
        assert_eq!(normalize_backend(&r.backend), "dx12");
        assert!(
            r.telemetry.fps >= 120.0,
            "{scenario} fps={}",
            r.telemetry.fps
        );
        assert!(
            r.telemetry.input_proc_p99_us <= 500.0,
            "{scenario} input_proc_p99_us={}",
            r.telemetry.input_proc_p99_us
        );

        let _ = validate_f12_memory_schema(&raw, &r);
        let sc = validate_f13_analytics_schema(&raw, &r);
        match scenario {
            "sixshot" => {
                assert!(sc.kill_total > 0);
                assert!(sc.flick_error.sample_count > 0);
            }
            "controlstrafes" => {
                assert!(sc.headshots > 0);
            }
            "smooth_pill" => {
                assert!(sc.tracking.otr > 0.1 && sc.tracking.otr < 0.95);
            }
            "target_switch" => {
                assert!(sc.kill_total > 0 && sc.time_per_kill_ms > 0.0);
            }
            _ => unreachable!(),
        }
    }
}
