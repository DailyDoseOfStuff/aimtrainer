use std::time::Duration;

use aimtrainer_e2e::ref_math::{GamePreset, assert_approx_eq};
use aimtrainer_e2e::runner::{TempTestDir, run_cli, run_scripted};
use aimtrainer_e2e::schema::{
    ALL_SCENARIO_SLUGS, EvalSensOutput, is_hardware_adapter, normalize_game_name,
    normalize_scenario_name, parse_list_games, validate_f12_memory_schema,
    validate_f13_analytics_schema,
};

const CLI_TIMEOUT: Duration = Duration::from_secs(15);
const GPU_TIMEOUT: Duration = Duration::from_secs(45);

#[test]
fn t5_01_cli_discovery_and_34_scenario_normalization() {
    assert_eq!(ALL_SCENARIO_SLUGS.len(), 52);
    let help = run_cli(["--help"], CLI_TIMEOUT);
    assert!(help.success, "--help failed: {}", help.stderr);
    for slug in ALL_SCENARIO_SLUGS {
        assert!(
            help.stdout.contains(slug),
            "--help output missing scenario '{slug}':\n{}",
            help.stdout
        );
    }

    let list = run_cli(["--list-games"], CLI_TIMEOUT);
    assert!(list.success, "--list-games failed: {}", list.stderr);
    let parsed = parse_list_games(&list.stdout);
    assert!(parsed.is_json, "Expected JSON from --list-games");
    assert_eq!(parsed.entries.len(), 10);
    assert!(parsed.entries.iter().any(|e| e.id == "aimlab"));
    assert!(parsed.entries.iter().any(|e| e.id == "valorant"));

    let eval_out = run_cli(
        [
            "--eval-sens-json",
            "--game",
            "aimlab",
            "--sens",
            "0.42",
            "--dpi",
            "800",
            "--dx",
            "400",
            "--dy",
            "-100",
        ],
        CLI_TIMEOUT,
    );
    assert!(
        eval_out.success,
        "--eval-sens-json failed: {}",
        eval_out.stderr
    );
    let eval: EvalSensOutput = serde_json::from_str(eval_out.stdout.trim())
        .unwrap_or_else(|e| panic!("Bad eval JSON: {e}\n{}", eval_out.stdout));
    assert_eq!(normalize_game_name(&eval.game), "aimlab");
    assert_approx_eq(
        eval.cm_per_360,
        GamePreset::AimLab.cm_per_360(0.42, 800.0),
        1e-6,
        "t5_01_aimlab_cm_per_360",
    );

    for (raw, expected) in [
        ("motionshot", "motionshot"),
        ("Motionshot", "motionshot"),
        ("strafetrack", "strafetrack"),
        ("strafe_track", "strafetrack"),
        ("strafe-track", "strafetrack"),
        ("spheretrack", "spheretrack"),
        ("sphere_track", "spheretrack"),
        ("speedtrack", "speedtrack"),
        ("speed_track", "speedtrack"),
        ("switchtrack", "switchtrack"),
        ("switch_track", "switchtrack"),
        ("headshot", "headshot"),
        ("headshot_precision", "headshot"),
        ("blinkshot", "blinkshot"),
        ("pulseshot", "blinkshot"),
        ("wide_wall", "wide_wall"),
        ("vt_1w3ts", "wide_wall"),
        ("pasu", "pasu"),
        ("close_fast_strafes", "close_fast_strafes"),
        ("air_aether", "air_aether"),
        ("pokeball", "pokeball"),
        ("vox_target_switch", "vox_target_switch"),
        ("valorant_head_peek", "valorant_head_peek"),
        ("cs2_angle_hold", "cs2_angle_hold"),
        ("reflex_flick", "reflex_flick"),
        ("decisionshot", "decisionshot"),
        ("audiospatial", "audiospatial"),
    ] {
        assert_eq!(normalize_scenario_name(raw), expected, "alias '{raw}'");
    }
}

#[test]
fn t5_02_new_aimlabs_parity_modes_background_runs() {
    let dir = TempTestDir::new("t5_02");
    let modes = [
        ("motionshot", false, false),
        ("strafetrack", true, false),
        ("spheretrack", true, false),
        ("speedtrack", true, false),
        ("switchtrack", false, false),
        ("headshot", false, true),
        ("blinkshot", false, false),
    ];

    for (scenario, is_tracking, expect_headshots) in modes {
        let tel = dir.child(&format!("{scenario}.json"));
        let (_, r, raw) = run_scripted(
            [
                "--game",
                "aimlab",
                "--sens",
                "0.42",
                "--dpi",
                "800",
                "--scenario",
                scenario,
                "--scripted-profile",
                "aim-hits",
                "--present-mode",
                "immediate",
                "--duration",
                "1.5",
                "--background-test",
                "--monitor",
                "laptop",
            ],
            &tel,
            GPU_TIMEOUT,
        );

        assert_eq!(normalize_game_name(&r.game), "aimlab");
        assert_eq!(normalize_scenario_name(&r.scenario), scenario);
        assert!(
            is_hardware_adapter(&r.adapter_name),
            "{scenario} expected hardware adapter, got '{}'",
            r.adapter_name
        );
        assert!(
            r.stats.elapsed_secs >= 1.0,
            "{scenario} elapsed_secs={}",
            r.stats.elapsed_secs
        );
        assert!(r.telemetry.sample_count > 0);
        assert!(r.telemetry.fps.is_finite() && r.telemetry.fps > 0.0);
        assert!(
            r.stats.hits > 0,
            "{scenario} expected hits > 0, got {:?}",
            r.stats
        );
        assert!(
            r.stats.score > 0,
            "{scenario} expected score > 0, got {:?}",
            r.stats
        );

        let _ = validate_f12_memory_schema(&raw, &r);
        let sc = validate_f13_analytics_schema(&raw, &r);
        if is_tracking {
            assert!(
                sc.tracking.otr > 0.1,
                "{scenario} expected tracking.otr > 0.1, got {}",
                sc.tracking.otr
            );
        } else {
            assert!(
                sc.kill_total > 0,
                "{scenario} expected kill_total > 0, got {}",
                sc.kill_total
            );
        }
        if expect_headshots {
            assert!(
                sc.headshots > 0,
                "{scenario} expected headshots > 0, got {}",
                sc.headshots
            );
        }
    }
}

#[test]
fn t5_03_random_path_deep_depth_mixed_analytics() {
    let dir = TempTestDir::new("t5_03");

    for (scenario, is_tracking) in [("spheretrack", true), ("blinkshot", false)] {
        let tel = dir.child(&format!("{scenario}_mixed.json"));
        let (_, r, raw) = run_scripted(
            [
                "--game",
                "aimlab",
                "--sens",
                "0.42",
                "--scenario",
                scenario,
                "--scripted-profile",
                "mixed",
                "--present-mode",
                "immediate",
                "--duration",
                "1.5",
                "--background-test",
                "--monitor",
                "laptop",
            ],
            &tel,
            GPU_TIMEOUT,
        );

        assert_eq!(normalize_scenario_name(&r.scenario), scenario);
        let _ = validate_f12_memory_schema(&raw, &r);
        let sc = validate_f13_analytics_schema(&raw, &r);
        if is_tracking {
            assert!(
                sc.tracking.otr > 0.1 && sc.tracking.otr < 0.95,
                "{scenario} mixed otr={}",
                sc.tracking.otr
            );
        } else {
            assert!(sc.kill_total > 0, "{scenario} mixed kill_total=0");
            assert!(sc.flick_error.sample_count > 0);
        }
    }
}

#[test]
fn t5_04_extended_modes_smoke_background_runs() {
    let dir = TempTestDir::new("t5_04");
    for (scenario, is_tracking) in [
        ("wide_wall", false),
        ("pokeball", false),
        ("vox_target_switch", false),
        ("close_fast_strafes", true),
        ("reflex_flick", false),
        ("audiospatial", false),
    ] {
        let tel = dir.child(&format!("{scenario}.json"));
        let (_, r, raw) = run_scripted(
            [
                "--game",
                "aimlab",
                "--sens",
                "0.42",
                "--dpi",
                "800",
                "--scenario",
                scenario,
                "--scripted-profile",
                "aim-hits",
                "--present-mode",
                "immediate",
                "--duration",
                "1.5",
                "--background-test",
                "--monitor",
                "laptop",
            ],
            &tel,
            GPU_TIMEOUT,
        );
        assert_eq!(normalize_scenario_name(&r.scenario), scenario);
        assert!(r.telemetry.sample_count > 0);
        assert!(r.stats.hits > 0, "{scenario} expected hits > 0");
        let _ = validate_f12_memory_schema(&raw, &r);
        let sc = validate_f13_analytics_schema(&raw, &r);
        if is_tracking {
            assert!(sc.tracking.otr > 0.1, "{scenario} otr={}", sc.tracking.otr);
        } else {
            assert!(sc.kill_total > 0, "{scenario} kill_total=0");
        }
    }
}
