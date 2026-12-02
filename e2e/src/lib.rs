pub mod bin_locator;
pub mod ref_math;
pub mod runner;
pub mod schema;

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::PathBuf;

    use crate::bin_locator::{require_binary_at, resolve_binary_path_with_env};
    use crate::ref_math::{
        APP_YAW_DEG_PER_COUNT, GamePreset, assert_approx_eq, assert_vec3_approx_eq,
        eval_camera_delta, eval_camera_delta_xy, focal_length_zoom_scale, horiz_to_vert_fov_16_9,
        vec3_norm,
    };
    use crate::runner::{
        TempTestDir, dell_monitor_bounds, laptop_monitor_bounds, non_primary_monitor_work_area,
        run_scripted_raw,
    };
    use crate::schema::{
        AppConfigFile, ColorConfigValue, EvalSensOutput, MonitorBoundsReport, normalize_backend,
        normalize_game_name, normalize_present_mode, normalize_scenario_name, parse_list_games,
        validate_f12_memory_schema, validate_f13_analytics_schema,
        validate_m36_window_placement_schema, validate_telemetry_schema_strict,
    };

    #[test]
    fn ref_math_all_nine_game_presets_match_ieee754_spec() {
        assert_approx_eq(APP_YAW_DEG_PER_COUNT, 0.022, 1e-15, "app_yaw");

        let val = GamePreset::Valorant;
        assert_approx_eq(
            val.conversion_factor(),
            3.181_818_181_818_182,
            1e-12,
            "val_cf",
        );
        assert_approx_eq(
            val.app_sensitivity(0.3),
            0.9545454545454546,
            1e-12,
            "val_app",
        );
        assert_approx_eq(val.deg_per_count(0.3), 0.021, 1e-12, "val_dpc");
        assert_approx_eq(
            val.cm_per_360(0.3, 800.0),
            54.42857142857143,
            1e-12,
            "val_cm_0.3",
        );
        assert_approx_eq(
            val.cm_per_360(0.35, 800.0),
            46.653_061_224_489_8,
            1e-12,
            "val_cm_0.35",
        );

        let ow = GamePreset::Overwatch;
        assert_approx_eq(ow.conversion_factor(), 0.3, 1e-12, "ow_cf");
        assert_approx_eq(ow.app_sensitivity(5.0), 1.5, 1e-12, "ow_app");
        assert_approx_eq(ow.deg_per_count(5.0), 0.033, 1e-12, "ow_dpc");
        assert_approx_eq(ow.cm_per_360(5.0, 800.0), 34.63636363636364, 1e-12, "ow_cm");

        let cod = GamePreset::CallOfDuty;
        assert_approx_eq(cod.conversion_factor(), 0.3, 1e-12, "cod_cf");
        assert_approx_eq(
            cod.cm_per_360(5.0, 800.0),
            34.63636363636364,
            1e-12,
            "cod_cm",
        );

        for p in [
            GamePreset::Cs2,
            GamePreset::ApexLegends,
            GamePreset::Quake,
            GamePreset::Raw,
        ] {
            assert_approx_eq(p.conversion_factor(), 1.0, 1e-12, "1to1_cf");
            assert_approx_eq(p.deg_per_count(1.0), 0.022, 1e-12, "1to1_dpc");
            assert_approx_eq(
                p.cm_per_360(1.0, 800.0),
                51.95454545454545,
                1e-12,
                "1to1_cm",
            );
        }

        let fn_game = GamePreset::Fortnite;
        assert_approx_eq(fn_game.game_yaw(), 1.0 / 180.0, 1e-12, "fn_yaw");
        assert_approx_eq(
            fn_game.conversion_factor(),
            0.2525252525252525,
            1e-12,
            "fn_cf",
        );
        assert_approx_eq(fn_game.cm_per_360(10.0, 800.0), 20.574, 1e-12, "fn_cm");

        let r6_default = GamePreset::RainbowSixSiege { multiplier: 0.02 };
        assert_approx_eq(
            r6_default.game_yaw(),
            0.005729577951308233,
            1e-12,
            "r6_def_yaw",
        );
        assert_approx_eq(
            r6_default.cm_per_360(10.0, 800.0),
            19.94911335029519,
            1e-12,
            "r6_def_cm",
        );

        let r6_custom = GamePreset::RainbowSixSiege {
            multiplier: 0.00223,
        };
        assert_approx_eq(
            r6_custom.game_yaw(),
            0.0006388479415708679,
            1e-12,
            "r6_cust_yaw",
        );
        assert_approx_eq(
            r6_custom.cm_per_360(36.0, 800.0),
            49.69883744468227,
            1e-12,
            "r6_cust_cm",
        );
    }

    #[test]
    fn ref_math_camera_yaw_pitch_clamp_and_invert_y() {
        let dpc = GamePreset::Valorant.deg_per_count(0.3);

        let right = eval_camera_delta(dpc, 1000.0, 0.0, false);
        assert_approx_eq(right.delta_yaw_deg, 21.0, 1e-12, "yaw_right");
        assert_approx_eq(right.clamped_pitch_deg, 0.0, 1e-12, "pitch_right");
        assert_vec3_approx_eq(
            right.forward,
            [0.35836794954530027, 0.0, -0.9335804264972017],
            1e-12,
            "right_fwd",
        );
        assert_approx_eq(vec3_norm(right.forward), 1.0, 1e-12, "right_norm");

        let up = eval_camera_delta(dpc, 0.0, -1000.0, false);
        assert_approx_eq(up.clamped_pitch_deg, 21.0, 1e-12, "pitch_up");
        assert_vec3_approx_eq(
            up.forward,
            [0.0, 0.35836794954530027, -0.9335804264972017],
            1e-12,
            "up_fwd",
        );

        let up_inv = eval_camera_delta(dpc, 0.0, -1000.0, true);
        assert_approx_eq(up_inv.clamped_pitch_deg, -21.0, 1e-12, "pitch_up_inv");
        assert_vec3_approx_eq(
            up_inv.forward,
            [0.0, -0.35836794954530027, -0.9335804264972017],
            1e-12,
            "up_inv_fwd",
        );

        let clamp_hi = eval_camera_delta(dpc, 0.0, -10000.0, false);
        assert_approx_eq(clamp_hi.clamped_pitch_deg, 89.0, 1e-12, "clamp_hi");
        assert_vec3_approx_eq(
            clamp_hi.forward,
            [0.0, 0.9998476951563913, -0.0174524064372836],
            1e-12,
            "clamp_hi_fwd",
        );

        let clamp_lo = eval_camera_delta(dpc, 0.0, 10000.0, false);
        assert_approx_eq(clamp_lo.clamped_pitch_deg, -89.0, 1e-12, "clamp_lo");
        assert_vec3_approx_eq(
            clamp_lo.forward,
            [0.0, -0.9998476951563913, -0.0174524064372836],
            1e-12,
            "clamp_lo_fwd",
        );
    }

    #[test]
    fn schema_deserialization_and_normalization_handles_contract_variants() {
        let eval_json = r#"{
            "game": "RainbowSixSiege",
            "in_game_sens": 36.0,
            "app_yaw": 0.022,
            "game_yaw": 0.0006388479415708679,
            "conversion_factor": 0.029038542798675813,
            "app_sens": 1.0453875407523294,
            "deg_per_count": 0.022998525896551245,
            "cm_per_360": 49.69883744468227,
            "delta_yaw_deg": 0.0,
            "delta_pitch_deg": 0.0,
            "forward": [0.0, 0.0, -1.0]
        }"#;
        let parsed_eval: EvalSensOutput = serde_json::from_str(eval_json).unwrap();
        assert_eq!(normalize_game_name(&parsed_eval.game), "r6s");

        let telemetry_json = r#"{
            "adapter_name": "NVIDIA GeForce RTX 3050 Ti Laptop GPU",
            "backend": "Dx12",
            "present_mode": "Immediate",
            "game": "Valorant",
            "in_game_sens": 0.3,
            "conversion_factor": 3.181818181818182,
            "app_sens": 0.9545454545454546,
            "cm_per_360": 54.42857142857143,
            "scenario": "Gridshot",
            "stats": {
                "hits": 12,
                "misses": 2,
                "shots": 14,
                "accuracy_pct": 85.7142857,
                "score": 1200,
                "best_streak": 6,
                "elapsed_secs": 3.0
            },
            "telemetry": {
                "sample_count": 500,
                "fps": 420.5,
                "mean_frame_ms": 2.38,
                "p50_frame_ms": 2.20,
                "p95_frame_ms": 3.10,
                "p99_frame_ms": 4.05,
                "max_frame_ms": 6.20,
                "input_proc_samples": 14,
                "input_proc_mean_us": 1.8,
                "input_proc_p99_us": 4.2,
                "input_proc_max_us": 6.5
            }
        }"#;
        let report = validate_telemetry_schema_strict(telemetry_json);
        assert_eq!(normalize_backend(&report.backend), "dx12");
        assert_eq!(normalize_present_mode(&report.present_mode), "immediate");
        assert_eq!(normalize_game_name(&report.game), "valorant");
        assert_eq!(normalize_scenario_name(&report.scenario), "gridshot");
        assert!(report.stats.streak.is_none());

        let list_json = r#"{"app_yaw": 0.022, "games": [{"id": "valorant", "game_yaw": 0.07, "conversion_factor": 3.181818}]}"#;
        let parsed_list = parse_list_games(list_json);
        assert!(parsed_list.is_json);
        assert_eq!(parsed_list.entries.len(), 1);
        assert_eq!(parsed_list.entries[0].id, "valorant");

        let list_text = "APP_YAW=0.022\nvalorant 0.07 3.1818\n";
        let parsed_text = parse_list_games(list_text);
        assert!(!parsed_text.is_json);
        assert!(parsed_text.raw.contains("valorant"));
    }

    #[test]
    fn temp_test_dir_creates_isolated_dirs_and_cleans_up_on_drop() {
        let path_a: PathBuf;
        let path_b: PathBuf;
        {
            let dir_a = TempTestDir::new("alpha test");
            let dir_b = TempTestDir::new("alpha test");
            path_a = dir_a.path().to_path_buf();
            path_b = dir_b.path().to_path_buf();
            assert_ne!(path_a, path_b);
            assert!(path_a.is_dir());
            assert!(path_b.is_dir());
            fs::write(dir_a.child("sample.json"), "{}").unwrap();
            assert!(dir_a.child("sample.json").is_file());
        }
        assert!(
            !path_a.exists(),
            "TempTestDir should remove {} on Drop",
            path_a.display()
        );
        assert!(
            !path_b.exists(),
            "TempTestDir should remove {} on Drop",
            path_b.display()
        );
    }

    #[test]
    fn bin_locator_rejects_missing_binary_and_respects_override() {
        let dir = TempTestDir::new("missing_bin_check");
        let missing = dir.child("nonexistent_aimtrainer.exe");
        let err = require_binary_at(&missing).unwrap_err();
        assert!(err.contains("E2E binary missing"));
        assert!(err.contains("cargo build --release"));

        let custom = resolve_binary_path_with_env(Some(r"C:\custom\aim.exe"));
        assert_eq!(custom, PathBuf::from(r"C:\custom\aim.exe"));

        let fallback = resolve_binary_path_with_env(Some("   "));
        assert!(
            fallback.ends_with(
                PathBuf::from("target")
                    .join("release")
                    .join("aimtrainer.exe")
            )
        );
    }

    #[test]
    fn validate_telemetry_schema_allows_optional_nulls() {
        let json_with_optional_nulls = r#"{
            "adapter_name": "NVIDIA GeForce RTX 3050 Ti Laptop GPU",
            "backend": "dx12",
            "present_mode": "immediate",
            "game": "valorant",
            "in_game_sens": 0.3,
            "conversion_factor": 3.181818181818182,
            "app_sens": 0.9545454545454546,
            "cm_per_360": 54.42857142857143,
            "scenario": "gridshot",
            "stats": {
                "hits": 0,
                "misses": 5,
                "shots": 5,
                "accuracy_pct": 0.0,
                "score": 0,
                "best_streak": 0,
                "elapsed_secs": 1.5,
                "streak": null,
                "duration_secs": null,
                "mean_ttk_ms": null
            },
            "telemetry": {
                "sample_count": 200,
                "fps": 400.0,
                "mean_frame_ms": 2.5,
                "p50_frame_ms": 2.4,
                "p95_frame_ms": 3.0,
                "p99_frame_ms": 3.5,
                "max_frame_ms": 5.0,
                "input_proc_samples": 5,
                "input_proc_mean_us": 1.2,
                "input_proc_p99_us": 2.5,
                "input_proc_max_us": 3.1
            }
        }"#;
        let report = validate_telemetry_schema_strict(json_with_optional_nulls);
        assert!(report.stats.mean_ttk_ms.is_none());
        assert!(report.stats.streak.is_none());
        assert!(report.stats.duration_secs.is_none());
    }

    #[test]
    #[should_panic(expected = "Unexpected null at JSON path 'root.telemetry.fps'")]
    fn validate_telemetry_schema_rejects_required_field_null_fps() {
        let json_with_null_fps = r#"{
            "adapter_name": "NVIDIA GeForce RTX 3050 Ti Laptop GPU",
            "backend": "dx12",
            "present_mode": "immediate",
            "game": "valorant",
            "in_game_sens": 0.3,
            "conversion_factor": 3.181818181818182,
            "app_sens": 0.9545454545454546,
            "cm_per_360": 54.42857142857143,
            "scenario": "gridshot",
            "stats": {
                "hits": 0,
                "misses": 5,
                "shots": 5,
                "accuracy_pct": 0.0,
                "score": 0,
                "best_streak": 0,
                "elapsed_secs": 1.5,
                "mean_ttk_ms": null
            },
            "telemetry": {
                "sample_count": 200,
                "fps": null,
                "mean_frame_ms": 2.5,
                "p50_frame_ms": 2.4,
                "p95_frame_ms": 3.0,
                "p99_frame_ms": 3.5,
                "max_frame_ms": 5.0,
                "input_proc_samples": 5,
                "input_proc_mean_us": 1.2,
                "input_proc_p99_us": 2.5,
                "input_proc_max_us": 3.1
            }
        }"#;
        let _ = validate_telemetry_schema_strict(json_with_null_fps);
    }

    #[test]
    fn ref_math_aimlab_preset_and_xy_ads_fov_parity() {
        let aimlab = GamePreset::AimLab;
        assert_eq!(aimlab.cli_slug(), "aimlab");
        assert_approx_eq(aimlab.game_yaw(), 0.05, 1e-12, "aimlab_yaw");
        assert_approx_eq(aimlab.conversion_factor(), 0.05 / 0.022, 1e-12, "aimlab_cf");
        assert_approx_eq(
            aimlab.cm_per_360(0.42, 800.0),
            GamePreset::Valorant.cm_per_360(0.3, 800.0),
            1e-12,
            "aimlab_valorant_cm_parity",
        );

        let xy = eval_camera_delta_xy(
            aimlab.deg_per_count(0.4),
            aimlab.deg_per_count(0.8),
            100.0,
            -100.0,
            false,
        );
        assert_approx_eq(xy.delta_yaw_deg, 2.0, 1e-12, "xy_yaw");
        assert_approx_eq(xy.clamped_pitch_deg, 4.0, 1e-12, "xy_pitch");

        let vfov = horiz_to_vert_fov_16_9(103.0);
        assert_approx_eq(vfov, 70.53280043291679, 1e-12, "vfov_103");

        let zoom_scale = focal_length_zoom_scale(103.0, 70.0);
        assert_approx_eq(zoom_scale, 0.556970225013564, 1e-12, "zoom_scale_103_70");
    }

    fn sample_f12_f13_telemetry_json(vram_total: u64, otr: f64) -> String {
        format!(
            r#"{{
                "adapter_name": "NVIDIA GeForce RTX 3050 Ti Laptop GPU",
                "backend": "Dx12",
                "present_mode": "Immediate",
                "game": "aimlab",
                "in_game_sens": 0.42,
                "conversion_factor": 2.272727272727273,
                "app_sens": 0.9545454545454546,
                "cm_per_360": 54.42857142857142,
                "scenario": "controlstrafes",
                "sens_x": 0.42,
                "sens_y": 0.42,
                "ads_enabled": true,
                "randomizer_enabled": false,
                "stats": {{
                    "hits": 20,
                    "misses": 5,
                    "shots": 25,
                    "accuracy_pct": 80.0,
                    "score": 4000,
                    "streak": 4,
                    "best_streak": 10,
                    "elapsed_secs": 1.5,
                    "duration_secs": 1.5,
                    "mean_ttk_ms": 120.0,
                    "kill_total": 10,
                    "headshots": 15,
                    "bodyshots": 5,
                    "despawns": 0,
                    "time_per_kill_ms": 150.0,
                    "kills_per_sec": 6.6666667
                }},
                "telemetry": {{
                    "sample_count": 500,
                    "total_frames": 500,
                    "fps": 420.5,
                    "mean_frame_ms": 2.38,
                    "p50_frame_ms": 2.20,
                    "p95_frame_ms": 3.10,
                    "p99_frame_ms": 4.05,
                    "max_frame_ms": 6.20,
                    "mean_render_submit_ms": 0.4,
                    "p99_render_submit_ms": 0.9,
                    "input_proc_samples": 25,
                    "input_proc_mean_us": 1.8,
                    "input_proc_p99_us": 4.2,
                    "input_proc_max_us": 6.5
                }},
                "memory": {{
                    "gpu_vram_bytes": 7592520,
                    "working_set_bytes": 170000000,
                    "private_bytes": 350000000,
                    "vram_stats": {{
                        "static_geometry_bytes": 61128,
                        "target_buffers_bytes": 40960,
                        "particle_buffers_bytes": 116240,
                        "uniform_bytes": 1392,
                        "render_target_bytes": 7372800,
                        "total_bytes": {vram_total}
                    }}
                }},
                "scorecard": {{
                    "kill_total": 10,
                    "headshots": 15,
                    "bodyshots": 5,
                    "despawns": 0,
                    "time_per_kill_ms": 150.0,
                    "kills_per_sec": 6.6666667,
                    "acc_sectors": [100.0, 80.0, 75.0, 0.0, 0.0, 0.0, 0.0, 0.0],
                    "rt_sectors_ms": [120.0, 140.0, 160.0, 0.0, 0.0, 0.0, 0.0, 0.0],
                    "miss_sectors": {{
                        "right": 1, "up_right": 1, "up": 2, "up_left": 1,
                        "left": 0, "down_left": 0, "down": 0, "down_right": 0
                    }},
                    "flick_error": {{
                        "sample_count": 25,
                        "undershoots": 2,
                        "on_targets": 20,
                        "overshoots": 3,
                        "mean_error_deg": 0.1,
                        "mean_abs_error_deg": 0.4,
                        "mean_distance_deg": 8.5,
                        "mean_shot_time_ms": 140.0,
                        "recent_samples_count": 25
                    }},
                    "tracking": {{
                        "otr": {otr},
                        "avg_time_on_ms": 300.0,
                        "avg_time_off_ms": 100.0,
                        "max_time_on_ms": 450.0,
                        "max_time_off_ms": 150.0,
                        "smoothness": 0.72
                    }}
                }}
            }}"#
        )
    }

    #[test]
    fn schema_f12_and_f13_normalization_config_and_validators() {
        assert_eq!(normalize_game_name("Aim Lab"), "aimlab");
        assert_eq!(normalize_scenario_name("Sixshot"), "sixshot");
        assert_eq!(normalize_scenario_name("Spidershot"), "spidershot");
        assert_eq!(normalize_scenario_name("1w1t"), "1w1t");
        assert_eq!(normalize_scenario_name("Controlstrafes"), "controlstrafes");
        assert_eq!(normalize_scenario_name("SmoothPill"), "smooth_pill");
        assert_eq!(normalize_scenario_name("Multiclick"), "multiclick");
        assert_eq!(normalize_scenario_name("TargetSwitch"), "target_switch");

        let cfg = AppConfigFile {
            game: Some("aimlab".to_string()),
            in_game_sens: Some(0.42),
            arena_floor_tint: Some(ColorConfigValue::Rgba([1.2, 1.2, 1.2, 1.5])),
            crosshair_color: Some(ColorConfigValue::Str("#00FF88FF".to_string())),
            ..Default::default()
        };
        let cfg_json = serde_json::to_string(&cfg).unwrap();
        assert!(cfg_json.contains("in_game_sens"));
        assert!(cfg_json.contains("arena_floor_tint"));

        let raw = sample_f12_f13_telemetry_json(7592520, 0.75);
        let report = validate_telemetry_schema_strict(&raw);
        let mem = validate_f12_memory_schema(&raw, &report);
        assert_eq!(mem.gpu_vram_bytes, 7592520);
        let sc = validate_f13_analytics_schema(&raw, &report);
        assert_eq!(sc.headshots, 15);
        assert_eq!(sc.miss_sectors.total(), 5);
    }

    #[test]
    #[should_panic(expected = "vram_stats.total_bytes")]
    fn schema_f12_validator_rejects_mismatched_vram_total() {
        let raw = sample_f12_f13_telemetry_json(1234, 0.75);
        let report = validate_telemetry_schema_strict(&raw);
        let _ = validate_f12_memory_schema(&raw, &report);
    }

    #[test]
    #[should_panic(expected = "tracking.otr out of [0, 1]")]
    fn schema_f13_validator_rejects_out_of_range_otr() {
        let raw = sample_f12_f13_telemetry_json(7592520, 1.25);
        let report = validate_telemetry_schema_strict(&raw);
        let _ = validate_f13_analytics_schema(&raw, &report);
    }

    #[test]
    fn runner_monitor_enumeration_smoke_test() {
        if let Some((left, top, right, bottom)) = non_primary_monitor_work_area() {
            assert!(
                right > left,
                "expected valid monitor width: {left}..{right}"
            );
            assert!(
                bottom > top,
                "expected valid monitor height: {top}..{bottom}"
            );
        }
        if let Some((l, t, r, b)) = laptop_monitor_bounds() {
            let lap = MonitorBoundsReport {
                left: l,
                top: t,
                right: r,
                bottom: b,
            };
            assert!(lap.width() > 0 && lap.height() > 0);
            for (dl, dt, dr, db) in dell_monitor_bounds() {
                let dell = MonitorBoundsReport {
                    left: dl,
                    top: dt,
                    right: dr,
                    bottom: db,
                };
                assert!(
                    !lap.intersects(dell),
                    "Laptop bounds {:?} must not intersect Dell bounds {:?}",
                    lap,
                    dell
                );
            }
        }
    }

    fn sample_window_placement_json(
        is_primary: bool,
        is_dell: bool,
        background_mode: bool,
        foreground_untouched: bool,
        actual_rect: (i32, i32, i32, i32),
    ) -> String {
        format!(
            r#"{{
                "adapter_name": "NVIDIA GeForce RTX 3050 Ti Laptop GPU",
                "backend": "Dx12",
                "present_mode": "Immediate",
                "game": "valorant",
                "in_game_sens": 0.35,
                "conversion_factor": 3.181818181818182,
                "app_sens": 1.1136363636363638,
                "cm_per_360": 46.6530612244898,
                "scenario": "gridshot",
                "stats": {{
                    "hits": 5,
                    "misses": 1,
                    "shots": 6,
                    "accuracy_pct": 83.33,
                    "score": 500,
                    "best_streak": 5,
                    "elapsed_secs": 1.0
                }},
                "telemetry": {{
                    "sample_count": 120,
                    "fps": 240.0,
                    "mean_frame_ms": 4.16,
                    "p50_frame_ms": 4.0,
                    "p95_frame_ms": 5.0,
                    "p99_frame_ms": 6.0,
                    "max_frame_ms": 8.0,
                    "input_proc_samples": 6,
                    "input_proc_mean_us": 1.5,
                    "input_proc_p99_us": 3.0,
                    "input_proc_max_us": 4.0
                }},
                "window_placement": {{
                    "device_name": "\\\\.\\DISPLAY1",
                    "friendly_name": "",
                    "device_id": "MONITOR\\CMN153C\\0001",
                    "is_primary": {is_primary},
                    "is_internal": true,
                    "is_dell": {is_dell},
                    "background_mode": {background_mode},
                    "hidden": false,
                    "window_x": -1888,
                    "window_y": 392,
                    "window_width": 1280,
                    "window_height": 720,
                    "monitor_bounds": {{ "left": -1920, "top": 360, "right": 0, "bottom": 1440 }},
                    "actual_window_rect": {{
                        "left": {},
                        "top": {},
                        "right": {},
                        "bottom": {}
                    }},
                    "verified_on_target": true,
                    "foreground_untouched": {foreground_untouched}
                }}
            }}"#,
            actual_rect.0, actual_rect.1, actual_rect.2, actual_rect.3
        )
    }

    #[test]
    fn schema_m36_window_placement_accepts_valid_laptop_and_config_fields() {
        let raw = sample_window_placement_json(false, false, true, true, (-1888, 392, -592, 1151));
        let report = validate_telemetry_schema_strict(&raw);
        let wp = validate_m36_window_placement_schema(&raw, &report);
        assert_eq!(wp.device_name, r"\\.\DISPLAY1");
        assert!(wp.is_internal);
        assert!(wp.verified_on_target);

        let cfg = AppConfigFile {
            monitor: Some("laptop".to_string()),
            background_test: Some(true),
            ..Default::default()
        };
        let cfg_json = serde_json::to_string(&cfg).unwrap();
        assert!(cfg_json.contains(r#""monitor":"laptop""#));
        assert!(cfg_json.contains(r#""background_test":true"#));
    }

    #[test]
    #[should_panic(expected = "window_placement.is_dell must be false")]
    fn schema_m36_window_placement_rejects_dell_display() {
        let raw = sample_window_placement_json(false, true, true, true, (-1888, 392, -592, 1151));
        let report = validate_telemetry_schema_strict(&raw);
        let _ = validate_m36_window_placement_schema(&raw, &report);
    }

    #[test]
    #[should_panic(expected = "window_placement.foreground_untouched must be true")]
    fn schema_m36_window_placement_rejects_focus_steal() {
        let raw = sample_window_placement_json(false, false, true, false, (-1888, 392, -592, 1151));
        let report = validate_telemetry_schema_strict(&raw);
        let _ = validate_m36_window_placement_schema(&raw, &report);
    }

    #[test]
    #[should_panic(expected = "not strictly contained inside monitor_bounds")]
    fn schema_m36_window_placement_rejects_overhanging_rect() {
        let raw = sample_window_placement_json(false, false, true, true, (-1920, 360, 16, 1479));
        let report = validate_telemetry_schema_strict(&raw);
        let _ = validate_m36_window_placement_schema(&raw, &report);
    }

    #[test]
    #[should_panic(expected = "Forbidden '--monitor=primary'")]
    fn runner_rejects_monitor_primary_in_scripted_raw() {
        let _ = run_scripted_raw(["--monitor=Primary"], std::time::Duration::from_secs(1));
    }
}
