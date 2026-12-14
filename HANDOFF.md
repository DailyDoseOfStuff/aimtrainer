# Handoff — aimtrainer

## Current status (2026-12-14)

**BUILD_SPEC.md T15-T23 is built**, except T15 step 3 (stopped, needs a decision, see below). Built in a Linux cloud session; tested on Windows 2026-12-14 (all automated checks pass), not yet hand-played.

| Item | State |
|---|---|
| Branch | `claude/project-thread-1j30n2`, started from `work/integration` at `e1c86f1` (fast-forward only; the cloud session may push only to its own branch). PR into `main`, not merged: owner playtests first. To continue locally: `git fetch origin && git checkout work/integration && git merge --ff-only origin/claude/project-thread-1j30n2`. |
| Built | T1-T23 (table below). T15 step 3 not built. |
| Checks at the T23 commits | `cargo fmt --check` clean; `cargo clippy --workspace --all-targets --target x86_64-pc-windows-msvc -- -D warnings` clean; aim_core 186 + aim_app 111 unit tests pass (`raw_input_manager_disabled` skipped); aim_render tests compile; e2e compiles (`cargo check --tests` for the Windows target). |
| Windows run (2026-12-14, AL-TUF-A15, at `9e3b97d`) | See "Windows test pass" below: build, fmt, clippy, aim_core 186, aim_app 113, aim_render 34 (GPU), e2e 138/138 all pass; `launch.bat` starts the app. No failures, no fixes. |
| e2e | 138/138 on the T23 binary (covers T13-T23, incl. all 53 scenario slugs). |
| Hand testing | Nobody has played or looked at this build. The menu/visual rows of "Test on Windows" still need a human. |

### Windows test pass (2026-12-14)
Run on this PC after `git merge --ff-only origin/claude/project-thread-1j30n2` into `work/integration` (HEAD `9e3b97d`, same as PR 4 head).

| Check | Command | Result |
|---|---|---|
| Release build | `cargo build --release --workspace` | pass, 0 warnings |
| Format / lint | `cargo fmt --check`; `cargo clippy --workspace --all-targets -- -D warnings` | pass |
| Core + app unit tests | `cargo test --workspace --exclude aim_render --no-fail-fast` | aim_core 186/186, aim_app 113/113. `raw_input_manager_disabled_spawns_nothing_and_enabled_drops_cleanly` **passed** here (failed on this PC on 12-13) |
| GPU render tests (T20 uniforms) | `cargo test -p aim_render -- --test-threads=1` | 34/34 |
| e2e | `cargo test --manifest-path e2e/Cargo.toml --no-fail-fast -- --test-threads=1` | lib 17, tier1 53, tier2 39, tier3 16, tier4 9, tier5 4 = 138/138 |
| `launch.bat` smoke | run it, check process after 8 s | `aimtrainer.exe` running and responding; stopped by PID |
| Prefs safety (T1-T4) | backed up `%APPDATA%\Calibre\user_config.json`, launched twice against it (no settings changed), diffed | **load path** verified on real prefs: file unchanged byte for byte, no `.bak`. Save path (atomic write, debounce, `.bak`) not exercised: nothing was changed in the UI. Scripted/e2e runs use no prefs path (`config.rs` ~1606), so they never touch real prefs or `scenario_history.json` |
| Menu checklist rows | — | **not done on screen**: computer-use could not be granted over Remote Control for `aimtrainer.exe` (not a Start-menu app). To let an agent do them, send the request from the Claude desktop app on this PC. Test-covered only (not seen): Overwatch finder rounds include Wide Swing Flick (`overwatch_cycle_counts`), weapon save (`set_weapon_saves_only_the_target_game_profile`), PB save (`finished_round_is_saved_to_scenario_history`), results card drawn with no best/gain/loss (menu smoke test). Eyes-only: colours, previews, card vs Play hit-testing, crosshair paste, HUD look |

### Test on Windows (T15-T23)
| Where | Check |
|---|---|
| Build | **Done 12-14**: build, e2e 138/138, `launch.bat` starts the app |
| Render tests | **Done 12-14**: `cargo test -p aim_render` 34/34 on GPU |
| Map visuals (T20) | Play one map per family (Still, Peek, Open, Air): each has its own arena colours, grid lines readable |
| Theme (T17) | Amber accent and grey surfaces read well; check the sizes left unchanged (24, 16, 20, 15, 17, 72) |
| Top bar (T18) | Exactly Play, Sens Finder, Progress, Settings; app opens on Play |
| Play page (T19) | Precision/Movement tabs, search, chips; clicking a card opens details, its Play button starts the map; previews look right at small and full window sizes |
| Overwatch weapon (T18) | Weapon picker now in Settings > Profiles and still saves |
| Crosshair (T18) | Settings > Crosshair shows the full editor; pasting a crosshair code applies it |
| Sens Finder (T15, T16) | Valorant and Overwatch round lists differ (Overwatch includes Wide Swing Flick); mousepad width in the setup card; the result is saved per game profile |
| HUD (T23) | During a run only timer and score show. "Hold Left Click to track" now shows only in Debug: decide if tracking players need it back |
| Results (T23) | Score with +/- from best (blank first run), chart after 2 runs, one advice sentence, Retry/Back, Details opens |
| Progress (T21) | Best scores survive a restart; existing users start with no PBs until they replay each map |
| Rollback point | tag `pre-agy` (plan committed, no code changes) |
| Owner's old edit | stashed: `git stash list` → "local nav_tab=Settings tweak (pre-integration)" |

### Built so far
| Task | Commit | What |
|---|---|---|
| T1 | `0b65bc8` | Lenient preference loading |
| T2 | `d3c7e20` | Atomic preference writes with `.bak` |
| T3 | `696ba1c` | Bad crosshair colour / values no longer fatal |
| T4 | `77f0207` | Profile defaults layered; stricter validation |
| T5 | `b2f14d9` | Clippy lint fixed |
| T6 | `47da59c` | App high/medium bugs |
| T7 | `75e01e5` | Core bugs |
| T8 | `2624d2f` | App low bugs |
| T9 | `06b62de` | Precision / Movement labels |
| T10 | `2c192f5` | Player movement and crouch |
| T11 | `aec348c` | 6 Precision maps |
| T12 | `f16a213` | 6 Movement maps (52 scenarios) |
| T13 | `f0c928d` | Target size in degrees, size tiers |
| T14 | `562ce52` | Finder consistency, step cap, bias fixes |
| T15 (steps 1, 2, 4, 5) | `bf69cc8` | Wide Swing Flick map (53 scenarios), per-game finder round lists, turn-round scoring, finder result saved per game profile. **Step 3 not built, see below.** |
| T16 | `d0927f7` | Finder compares each round with its own map's mean; usable mousepad width (prefs + setup card) penalises sens slower than the pad allows. |
| T21 | `c7c4ea1` | Best score and last 20 runs per map saved to `scenario_history.json` in the prefs folder; PBs now survive restart. |
| T17 | `40b486d` | New theme colours (amber accent, grey surfaces), red/blue/purple skill labels, text sizes 28/18/14/12, corner radius 10. Sizes the spec does not list were left as is: 24 and 16 (`mono_lg`/`mono_md` numbers), 20 (egui Heading style), 15 (drill HUD line), 17 (HUD stats), 72 (countdown). |
| T22 | `3701c21` | Plain motion words (Still, Side to side, ...), radius/depth pills and arena-bounds debug caption removed, Purpose/Goal as plain lines, floor/wall settings say grid size. The list rows had no `r=...m` text left to remove; `hub.rs` needed no change. |
| T20 | `8615852` | Map families get their own arena colours (Still slate, Peek sand, Open teal, Air indigo); drills use Peek (Precision) or Open (Movement). Four `map_*` fields appended to `FrameUniforms` in Rust and in arena/healthbar/particle/target WGSL; CPU test `frame_uniforms_match_every_wgsl_declaration` parses and validates each shader with naga (via `wgpu::naga`) and checks field order and size. **Not seen on screen**: no GPU here, so the GPU render tests did not run and nobody has looked at one map per family yet. |
| T18 (steps 1-3) | `0195283` | New top-bar tabs: **Progress** (recent accuracy chart, recent runs, best score / best accuracy / run count per map from `scenario_history.json`) and **Sens Finder** (emits `OpenSensFinderSetup`; highlighted during the finder phases; does not change `nav_tab`). Settings > Crosshair now shows the full editor (stacked layout) instead of a link. "Recent runs" is this session's list (`recent_sessions`); saved history has no cross-map order. Old tabs (Programs, Crosshair, Drills, Free play) stay until step 4, which waits for T19. Both new tabs drawn by the menu smoke test at all six sizes. |
| T19 | `68fec77` | **Play** tab is now the map select page (`menu/programs.rs`): Precision (Valorant style) / Movement (Overwatch style) tabs, search, All/Click/Track/Switch chips, the three drill playlist buttons, then a card grid (3 / 2 / 1 columns for wide / medium / compact) of maps and drills. Card: 120 px preview painted from `map_theme()` (gamma 1/2.2), name, one-line summary, skill word in its colour, "Best N" or "Not played", Play. Clicking a map card opens the details panel (size tier, Add to playlist, queue, Close); its Play uses the same code as the card. Old hub page removed (and the theme helpers only it used); `ProgramSort` removed; `inspected_scenario` is now `Option`. Choices the spec left open: the tab is `drill.game` (Valorant = Precision), so General drills show under the open tab and run with that game's profile; drills map to chips as Tracking = Track, "Reacquire & switch" = Switch, everything else = Click; drill cards have Play only (no details panel: the queue holds maps only); drill previews use Peek/Open like a drill run. Tests: `each_card_sits_under_its_category_group_tab`, `skill_chip_and_search_narrow_the_cards`, `preview_colours_are_gamma_encoded`; smoke test draws Play (both tabs, every chip, details open) at 600/960/1920. **Not seen on screen**: no window here; card click vs Play button hit-testing and the preview look need a check on Windows. |
| T18 (step 4) | `7298764` | Top bar is exactly **Play, Sens Finder, Progress, Settings**; default tab `NavTab::Play`. `NavTab::Programs`, `Crosshair` and `Drills` deleted, with the Drills page (`draw_drills_page`, its chips, card, grid helpers, `DrillUi::tag`/`category`) and the tests that named them (`tag_and_category_filters_match_the_drill_tags`, `grid_columns_follow_width`, `target_progress_clamps_and_handles_no_runs`); `default_ui_opens_on_valorant_drills` is now `default_ui_opens_on_play_with_valorant`. The Overwatch hitscan weapon picker lived only on the Drills page, so it moved into Settings > Profiles (same `set_weapon` save path) rather than being lost. Saved playlists, settings and drill profiles untouched. The nav tab was never saved to prefs (`NavTab` has no serde, no prefs field), so there is no old saved value to migrate. |
| T23 | `bf4c540`, `c8b0588`, `fbbfd6d` | Quiet HUD: during a run only timer, time bar and score; accuracy, kills/OTR line, "Hold Left Click to track", sens/mode/FPS panel and engine line show only in HUD mode **Debug** (Minimal and Standard now look the same; Settings hover text updated). Drill HUD: time and score, key hint during the countdown, full line in Debug. Results card (single map and each map of a playlist): big score with difference from the best **before** this run (new `UiState::best_before_run`, set in `app.rs` before `scenario_history.record`; none on a map's first run), accuracy, time per kill (click) or time on target % (track), a line chart of the stored scores (from 2 runs), one sentence (`results_sentence`), then Retry and Back (or Next and Retry in a playlist). Export Stats.csv, Quit / Back to Main Menu and the full scorecard are in the collapsed **Details**. Tests: `results_sentence_*` (one per sentence plus zero flick samples), `finished_round_is_saved_to_scenario_history` checks `best_before_run`; smoke test draws both cards with no best, a gain and a loss. **Not changed**: the multi-map playlist summary table and the drill results card (drills have no flick samples, no 20-run score history: the spec's card does not fit them). **Not seen on screen**: no window here; the Details section is drawn closed only.

The per-task detail rows further down were written by the Antigravity agents. They were not reviewed line by line; what was checked independently is the fmt, clippy and test results above.

### Stopped: T15 step 3 (per-game starting estimate)
Built exactly as BUILD_SPEC.md says (Valorant `u_kf` ln(60), `p_kf` (ln(90/35)/4)^2; Overwatch ln(35), (ln(60/20)/4)^2). The new test `valorant_prior_pulls_toward_60` passed, but the existing test `sens_finder::tests::random_sign_player_stays_below_phase1_threshold` (Valorant, 0.40 sens, 800 DPI) failed: a player whose errors flip sign every round reached 90.4% confidence and the Phase 1 prompt at round 8. The tighter Valorant prior variance makes the posterior look more certain than the data is. Passing would mean changing a spec number (`p_kf`) or moving that test off Valorant, which hides the regression. Reverted, not committed. Needs a decision: loosen the Valorant `p_kf`, or accept and move the test to `GameId::Cs2`.

### Needs your check (not reproducible in tests)
| Item | How | Pass if |
|---|---|---|
| Screen recovery after display loss (A3 H1) | Mid-round: alt-tab, lock the PC, unlock, return | Picture updates, not frozen or black |
| Audio after device change (A3 M1) | Mid-round: unplug headset, plug back | Hit sounds return without restart |
| Minimized CPU use (A3 M2) | Minimize the app, watch Task Manager | CPU near idle |
| Raw input edge cases (A3 L7-L9, L12) | Play, alt-tab while holding fire, close the app | Fire not stuck; app closes cleanly |
| Telemetry, H hand swap, `--config` (A3 L3, L5, L11) | Press H, restart; return to menu after a run | Expected: hand swap may not be saved; report if it matters |

### Tooling state
- **Antigravity (`agy`)**: stopped at 17:57 by its five-hour quota after T14. Not resumed: the owner asked for docs only. To resume: `agy -c -p "<continue with BUILD_SPEC.md>" --dangerously-skip-permissions` from the repo folder (this gives it full access to the PC).
- **Gemini audit**: the owner mentioned one. No PR, unpushed branch, stash, uncommitted change or second copy of the repo was found on AL-TUF-A15. Commit `07f20d8` (Dec 10, "audit fixes") is already in `main` and may be it; authorship unconfirmed.
- `gh` is not installed on this PC, so pull requests cannot be listed or opened from here.

---

## Session 2026-12-13: integration, audit, plan, Antigravity build

Branch: `work/integration` (from `origin/main` 621b5b7). Plan: [plan.md](plan.md).

### Action log
| # | Action | Result |
|---|---|---|
| 1 | `git fetch --all --prune` | New remote branches: `feat/fun-pack`, `feat/spray-control`; `main` and `feat/val-ow-trainer` moved to 621b5b7. |
| 2 | Checked what is unmerged: `git cherry origin/main <branch>` | Every fun-pack commit (6) and the spray-control commit show `-`: patch-equivalent commits are already in `origin/main`. `feat/val-ow-trainer` == `origin/main`. Nothing left to merge; `origin/main` is the latest work. |
| 3 | Local `feat/val-ow-trainer` had one uncommitted edit (`menu/mod.rs`: `nav_tab: NavTab::Settings`) | Stashed, not dropped: `git stash list` → "local nav_tab=Settings tweak (pre-integration)". Re-apply with `git stash pop` if wanted. |
| 4 | `git switch -c work/integration origin/main` | Working branch for testing. |
| 5 | Baseline `cargo test --workspace --exclude aimtrainer_e2e --no-fail-fast` (Windows, GPU) | aim_core 153/153. aim_app 81/82: `raw_input_manager_disabled_spawns_nothing_and_enabled_drops_cleanly` fails (raw_input.rs:719); cloud runs always skipped it. aim_render 30/31 in the parallel workspace run (`scene_core_zero_cpu_mesh_mirrors_and_zero_readback_buffers`), 31/31 when run alone: flaky under GPU contention. |
| 6 | Renamed `handoff.md` → `HANDOFF.md` (same file on NTFS) | Old Dec 8 handoff kept below. |

| 7 | Audit with subagents (delegate skill) | Reports in `docs/audit/2026-12-13/`. A1 wrote no report file; written from its raw logs. A3 is static reading only, so plan.md requires a failing test before each fix. |
| 8 | Merged competitor research from `origin/claude/project-thread-1j30n2` (branch name differs from the one first requested) | `docs/research/competitive-aim-trainers.md`. |
| 9 | Wrote `plan.md` | 23 tasks in 6 phases. |

### Errors and fixes
| Error | Fix / status |
|---|---|
| Clippy `chunks_exact_to_as_chunks` at `renderer.rs:4481` | Fixed in T5 (`as_chunks::<4>().0`); workspace clippy clean |
| `raw_input_manager_disabled...` test fails on this PC | Known; skipped in the check command. Passed on 12-14: may be flaky, not proven fixed. |
| 12-14: `cmd //c launch.bat` from Git Bash said "not recognized" | Use PowerShell `cmd /c <absolute path>\launch.bat`. |
| 12-14: computer-use refused `aimtrainer.exe` over Remote Control | Only Start-menu apps by display name can be granted remotely; approve from the desktop app on the PC instead. Do not screen-capture by script to get around it. |
| aim_render test failed once in parallel run | Passes alone; GPU contention, no change. |
| T6 `handle_redraw` borrow error on `self.frame_world_brushes()` | Changed to associated helper `AimApp::frame_world_brushes(&self.world_brushes)` for split-borrow compatibility. |
| T7 `ElevationPreAim` / `PreAimWalk` `harder_level_never_scores_higher_for_ideal_play` failed when changing `autopilot` | Kept `autopilot` in `drills/mod.rs` unchanged and fixed `grade_placement` in `drills/peeks.rs` to skip corner grading while a bot is visible (`SPEC.md`). |
| T13 `aim_hits_profile_achieves_high_accuracy_across_all_scenarios` failed on `close_orbit` (`72.0%`) after shrinking `CloseOrbit` from `8.58°` to `3.5°` | `ScriptedDriver` (`AimHits`) aimed at pre-step target coordinates while `handle_tracking_sample` ran post-step (`1.65°/frame` lag vs `1.75°` half-angle). Added 1-frame finite-difference velocity lead in `ScriptedDriver` for `AimHits` tracking (`scripted.rs`). |

### Task status & choices (plan.md T1–T23)
| Task | Status | Notes / Choices |
|---|---|---|
| T1 | done | Custom `Deserialize` for `UserPrefs` via `RawUserPrefs` (`Option<serde_json::Value>` per field) falling back per-field to `UserPrefs::default()` instead of `T::default()` so scalar defaults (`dpi`, `fov_deg`, `duration_secs`, `game`, etc.) stay valid. |
| T2 | done | Exposed `pub fn write_atomic` in `aim_core::profile` (guarding empty parent path), reused it in `save_user_prefs`, backed up corrupt `user_config.json` to `.bak` while setting `prefs_load_warning` / `prefs_save_blocked` so autosave never wipes a corrupt file, and debounced prefs writes in `AimApp::process_pref_save` until drag release (`!ctx.dragged_id().is_some() && !any_down()`). |
| T3 | done | Clamped/defaulted `CrosshairBuilderConfig.color` channels in `aim_render::config` `Deserialize`, and added `sanitize_user_prefs` in `aim_app::config` for persisted `UserPrefs` so out-of-range saved values default/clamp cleanly at launch while CLI/`--config` validation remains strict. |
| T4 | done | Cleared `peek`/`ow` to `None` in `GameProfile::save` when equal to `default_for(game)` so built-in updates flow through `peek_params`/`ow_params`, validated `weapon` against `ow_params()` even when `ow` is `None`, rejected `brawl_bots[1] > 4` in `validate_ow`, and added `DrillUi::save_profile(game)` called from `set_weapon`. |
| T5 | done | Replaced `frame.chunks_exact(4)` with `frame.as_chunks::<4>().0` at `crates/aim_render/src/renderer.rs:4481`; `cargo clippy --workspace --all-targets -- -D warnings` passes with zero hidden warnings. |
| T6 | done (partial: H1/M1/M2 not reproduced) | Reproduced & fixed: **H2** (content-hash cache key in `SceneCore::world_brushes_signature` + `Some(&[])` via `frame_world_brushes` + `set_world_brushes` in `start_drill`/`end_drill`), **H3** (`save_user_prefs_if_configured()` in `apply_finder_recommendation`), **H4** (`save_user_prefs_if_configured` persists `finder.base_sens_cfg` & `saved_normal_duration_secs` during unapplied finder session), **H5** (`UiAction::OpenSensSettings` from top-bar sens pill cleans up drill & finder before opening Settings), **M3** (Sensitivity/ADS/Randomizer disabled while `drill.hud.is_some()` + shows drill profile game), **M4** (`Reset All Defaults` disabled during active drill), **M5** (hid dead `Back` button on main-menu Settings tab when `!from_pause`), **M6** (debounced per-game `pending_save` autosave in `draw_profiles_card`), **M7** (`GameProfile::load_or_default` backs up corrupt JSON to `.json.bak`). **Not reproduced** (no production edits): **H1** (requires live `winit::Window` + `wgpu::Surface` + OS/driver `CurrentSurfaceTexture::Lost`), **M1** (requires live WASAPI device unplug/default-endpoint error), **M2** (requires live `EventLoop` + `Window` + OS `SurfaceOccluded` state). |
| T7 | done | Reproduced & fixed: **A2 #5** (`drills/overwatch.rs` `shoot_ow` consumes `exp_first` only for hit bot `i` or nearest exposed on miss), **A2 #6** (`drills/peeks.rs` `grade_placement` skips corner placement while any bot is visible), **A2 #8/f** (`weapon.rs` `apply_view_kick` returns `[yaw, pitch]` applied + `RecoilState::clip_outstanding_pitch`, wired in `app.rs::apply_kick`), **A2 #9/g** (`scenario.rs` `Glider` rolls `cruise_speed` once per segment in `TargetMotionState` and uses it in drag check), **A2 #11** (`profile.rs` `validate` requires >=1 non-bait style and >=1 bait style when `bait_share > 0`), **A2 e** (`drills/overwatch.rs` clears `visible_since = None` on `!vis && o.exposed` so autopilot respects reaction gate on re-peek). Verified **A2 #14/#15** (`ProjectileLead` / `ScopedDuel` L10) are autopilot/physics ceilings rather than metric bugs (no edits). |
| T8 | done (partial: L3/L5/L7-L9/L11-L12 not reproduced) | Reproduced & fixed: **L1** (`handle_escape_key` on `RoundComplete`/`PlaylistComplete` triggers `BackToMainMenu`), **L2** (`reset_session` clears `replay_events`/`replay_mouse_deltas` and normalizes delta QPC timestamps via `run_start_qpc_ns` / `raw_input::now_qpc_ns`), **L4** (`save_user_prefs_if_configured` surfaces save errors to `export_status` + `log::warn!`), **L6** (`reset_customizations_to_default` resets `ui_state.weapon` to `WeaponKind::Classic`), **L10** (`export_stats_csv_for_current_view` appends `_2`, `_3`, ... when CSV already exists instead of overwriting). **Not reproduced** (no production edits): **L3** (`build_telemetry_report` requires live `Window`/`Renderer`), **L5** (`H` hand-swap lives inline in `window_event` requiring `ActiveEventLoop`), **L7/L8/L9/L12** (Win32 `HWND_MESSAGE` thread / `WndProc` / `RegisterRawInputDevices`, non-functional in headless tests on this host), **L11** (`--config` log-only notice with no testable config state failure). |

| T9 | done | Added `CategoryGroup { Precision, Movement }` + `label()` + `ScenarioKind::category_group()` in `aim_core::scenario`, and `DrillKind::category_group(selected_game)` in `aim_core::drills` (General drills delegate via `profile_game(selected_game)`). Added exhaustive unit tests over `ScenarioKind::ALL` and `DrillKind::ALL`. |
| T10 | done | Added crouch (`step_with_crouch`, `eye_height`, `CROUCH_SPEED_SCALE = 0.55`) to `aim_core::movement::Mover`; wired `crouch: bool` into `DrillInput`, `Drill`, `DrillKeys` (`Ctrl`/`C`), and `menu/settings.rs` `CONTROLS`. Added `player_movement`, `moving_inaccuracy_deg`, `cover_boxes`, `ScenarioPlayerInput`, `step_with_input`, `eye()`, `cover_meshes()`, and cover-box collision/occlusion to `ScenarioRules`/`ScenarioEngine` while keeping existing stationary maps fixed at `(0.0, 1.6, 0.0)`. |
| T11 | done | Added 6 Precision maps (`AnglePeek`, `JigglePeek`, `CrouchPeek`, `CounterStrafeTap`, `HeadLevelAngleHold`, `FarMicroWall`) with `cover_boxes` AABB occlusion (`raycast_best_zone`), moving inaccuracy (`apply_moving_inaccuracy`), `~0.44°` angular diameter on `FarMicroWall`, and `AimApp` wiring scenario `cover_meshes()` into `world_brushes` when `drill.is_none()`. Extended `ScriptedDriver` / `run_headless_profile` to crouch, peek around cover, and wait until still on `moving_inaccuracy_deg > 0.0`; updated `config.rs` (`help_text()` / `ALL.len() == 46`) and `e2e/src/schema.rs`. |
| T12 | done | Added 6 Movement maps (`VerticalArcFlyer`, `Orbit360Tracking`, `DashBlinkTarget`, `Turn180Flick`, `WallRiderArcs`, `CloseSpinTracking`) in large open arenas: extended `MotionProfile::Whirl` for continuous 360° wraparound when `arc_half_rad >= PI`, added 180°±45° rear-facing spawn relative to `prev_aim_dir` for `Turn180Flick`, and added high-speed `dash_speed: 24.0` bursts for `DashBlinkTarget`. Updated `config.rs` (`help_text()`, `ALL.len() == 52`), `e2e/src/schema.rs` (`ALL_SCENARIO_SLUGS = 52`), and `e2e/tests/tier5_aimlabs_parity.rs`. |
| T13 | done | Added `MIN_ANGULAR_DIAMETER_DEG = 0.3`, `angular_diameter_deg` / `radius_for_angular_diameter` / `clamp_radius_min_angular`, `TargetSizeTier` (`Default`, `Standard` `1.0°`, `Small` `0.64°`, `FarMicro` `0.45°`), `ScenarioConfig.size_tier`, and `ScenarioRules.angular_diameter_deg`. Dropped `Microshot` default to `0.64°` with `[-12.0, -10.0]` depth band; set `Gridshot` to `1.5°` (keeping 3x3 plane intact); set `Sixshot` & `PinpointChain` to `0.45°` with depth bands (`[-22.0, -19.0]` / `[-15.0, -13.0]`); widened `WideWall`/`OneWallOneTarget`/`ReflexFlick`/`HandCannon` depth bands; reduced `> 5.0°` tracking maps (`CloseOrbit`, `Controlstrafes`, `CloseSpinTracking`) to `3.5°`; exposed per-scenario tier selector on `programs.rs` and wired `UiState::scenario_size_tiers` in `app.rs`. Verified workspace tests + all 138 `e2e` tests pass with zero `e2e` edits needed. |
| T14 | done | Reproduced & fixed all 5 probe-backed finder/sensitivity bugs (failing regression tests written first): (1) added GP bias residual RMS (`rms_g`) + directional contradiction (`contra_frac`) `consistency` term to `eval_h4_model` / `confidence_pct` and gated Phase 1 early completion on `posterior.consistent`; (2) added `MAX_LOG_STEP = 0.30` trust-region step cap in all phases of `choose_next_multiplier` and `avoid_duplicate_multiplier`; (3) zeroed tracking `bias` when `otr >= 0.82 && smooth >= 0.82` and damped neutral zone so ideal tracking never triggers `"Undershoot/lag bias"`; (4) computed `recommend()` `delta_pct` relative to `self.trials[0].multiplier` instead of `1.0`; (5) delegated `SensitivityConfig::cm_per_360` to `cm_per_360_x` so `sens_x` is respected in `safe_base_cm`/`multiplier_bounds` while preserving `e2e` `eval-sens` tests. |

---

## Previous handoff: build & parity pass

Date: 2026-12-08
Repository: `C:\Users\allen\123Code\aimtrainer`
Base commit: `168a550 feat: add Aimlabs parity modes, two-phase AI sens finder, Calibre UI, and README`

## Completed in this pass

### 1. Fixed compile blockers & low-level runtime safety (`aim_app`)
- **`crates/aim_app/Cargo.toml`**: Added `Win32_System_Com_StructuredStorage` and `Win32_System_Variant` to `windows` features so `IMMDevice::Activate` compiles for WASAPI `IAudioClient3`.
- **`crates/aim_app/src/audio.rs`**: Added `WAVE_FORMAT_EXTENSIBLE` `SubFormat == KSDATAFORMAT_SUBTYPE_IEEE_FLOAT` check before writing `f32` samples (falls back to `winmm` otherwise) and cleared `-D warnings` lints.
- **`crates/aim_app/src/raw_input.rs` & `app.rs`**:
  - Fixed `RawMouseEvent` `size_of` compile assert and test from `16` to `24` (`u64 + i32 + i32 + u16 + u16` with 8-byte alignment).
  - Replaced 4-closure `drain_and_interleave` with single `FnMut(RawInputAction)` callback (fixes `E0524`/`E0499` in `app.rs` and tests) and removed `RAW_BTN_RIGHT_UP` from `RAW_BTN_RELEVANT_MASK`.
  - Tracked `registered_ok` so `is_capture_active()` never suppresses `winit` fallback if `RegisterRawInputDevices` fails.
- **`crates/aim_app/src/pacing.rs`**: Avoided panicking on hosts without `CREATE_WAITABLE_TIMER_HIGH_RESOLUTION`.

### 2. Fixed core logic & parser/replay validation (`aim_core`)
- **`crates/aim_core/src/scenario.rs`**:
  - Exposed `pub fn active_rules(&self)` and shared `raycast_best_zone` so `handle_tracking_sample` picks the nearest target across all targets and flashes the hit target (not `targets[0]`).
  - Fixed `Decisionshot` cue hits to transition to choices cleanly without inflating hits/streak/bodyshots/TTK, and routed wrong-color hits through miss telemetry.
  - Wired `HealthRule::ReflexTimedDecay { decay_per_sec: 1.5 }` onto `ScenarioKind::ReflexFlick`.
  - Added `ScenarioKind::training_purpose()` `(purpose, target_goal)` across all 34 `ScenarioKind::ALL` modes.
- **`crates/aim_core/src/formats.rs`**: Supported `0xAARRGGBB` in `VisualTheme` RGBA deserialization and fixed unprefixed hex flags parsing in `parse_face_line`.
- **`crates/aim_core/src/replay.rs`**: Validated finite `f32`/`f64` in `CalibreReplay::decode` and checked `u32` bounds in `encode`.

### 3. Wired features & mode purpose (`aim_app`, `aim_render`, `e2e`)
- **`crates/aim_app/src/app.rs`**: Wired `Escape` exit from Finder review/prompt/summary phases, `active_rules().auto_fire`, shared `emit_shot_outcome_feedback` (hitmarker + particles + tracers) for clicks/auto-fire, tracking hitmarkers, and `UiAction::ExportStatsCsv` (`aim_core::replay::export_stats_csv`).
- **`crates/aim_app/src/menu.rs`**: Wired `Export Stats.csv` button + status on scorecards, compact Voltaic S5 / Aimlabs S2 benchmark pill (`aim_core::benchmarks`), tracking `OTR / --` display in recent sessions, layered crosshair controls/preview, per-mode **Purpose** & **Goal** display on Hub and Programs, and purpose-driven training packs (`TacFPS`, `Reactive`, `Switch`, `Cognition`).
- **`crates/aim_render/src/renderer.rs`**: Added slice-signature guard for `world_brushes` uploads and included `brush_vb`/`brush_ib` in `SceneCore::all_buffer_usages` test.
- **`e2e/`**: Updated `e2e/src/schema.rs` (`ALL_SCENARIO_SLUGS` = 34 modes + aliases) and `e2e/tests/tier5_aimlabs_parity.rs` (`t5_01`, `t5_04`).

## Verification
- `cargo fmt --all -- --check`: clean
- `cargo clippy --workspace --all-targets -- -D warnings`: clean
- `cargo test --workspace`: **153 passed** (`aim_app`: 54, `aim_core`: 75, `aim_render`: 24), 0 failed
- `cargo build --release --workspace`: clean
- `e2e`: Full 5-tier suite (`138 passed`: 17 `aimtrainer_e2e` lib + 53 `tier1_features` + 39 `tier2_boundaries` + 16 `tier3_pairwise` + 9 `tier4_realworld` + 4 `tier5_aimlabs_parity`) passed after final code edits.
- Interactive windowed smoke run (`target/release/aimtrainer.exe --monitor laptop --fps-limit 120`, 3s live launch with WASAPI/RawInput/FramePacer/DX12/egui): stayed alive cleanly (`INTERACTIVE_SMOKE_OK`).

## Remaining / Unwired (intentional)
- Manual human mouse/audio playtest (physical mouse movement and audible speaker output) was not checked in headless automation.
- `aim_core::formats` file loaders (`.sce`, `.map` -> `world_brushes`, `Palette.ini`, `Themes/*.json`), `CalibreReplay`/`.perf` binary export, and `CalibrationBattery` remain core/unit-tested APIs without file-picker UI/CLI flags yet.
- Working tree remains uncommitted (`git status` contains all current feature-wave edits).

### agy run log (Claude)
- 15:01 agy /teamwork started on plan.md.
- 17:57 agy stopped: individual quota reached (HTTP 429, five-hour limit). T1-T14 committed, tree clean.
- 18:05 Claude verified T1-T14: fmt, clippy -D warnings clean; workspace tests 310 pass (raw_input test skipped); e2e 138/138 (correction: the release binary predated T13 and T14, so e2e covered T1-T12 only).
- Resume planned after quota reset (~19:32) with `agy -c`.
