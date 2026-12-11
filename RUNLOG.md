# RUNLOG

## aim_core builder (Valorant + Overwatch drills)
- Steps committed in user's order: profiles + cm/360 (`profile.rs`, `profiles/*.json`); movement (`movement.rs`); drill engine + counter-strafe click + strafe tracking (`drills.rs`); history (`history.rs`); other 10 drills.
- Deviations from spec: `GameProfile.zoom` holds VAL zoom multiplier or OW relative zoom %; OW hero class picks the *bot* hitbox; recoil only in multi-tap (per spec "Recoil (multi-tap)"); overshoot is None for multi-tap (several targets make "approach direction" ambiguous); fixed fire interval 0.1 s hitscan / 0.45 s projectile (constants, not profile); bots do not shoot back in the duel drills; projectiles are drawn as tinted sphere TargetStates in `targets()`; tracking time-on-target counts only while fire is held.
- Errors hit: counter-strafe autopilot oscillated at x=0 (fixed: keep strafe direction from velocity); borrow of rng in spawn (local var); scratchpad was wiped mid-run (rewrote temp splice file).
- Verified: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` all clean.

## aim_app drills integration
- Done: Settings "Game Profiles (Drills)" card (both profiles, cm/360, Save); Drills nav tab; drill run flow on the existing Countdown/Playing/Paused/RoundComplete phases (`AimApp.drill`, `drill_saved`, W/A/S/D/Space physical keys); drill HUD + results panel; history recorded once per completed round; user sens/camera/ADS/world restored on leave; prefs save always uses the saved user sens; `--drill <slug>` (requires `--scripted-run`) prints metrics JSON and does no profile/history IO.
- Errors hit: a PowerShell script ran with the wrong cwd and left an empty `config.rs` at repo root (deleted); new app test made the `raw_input` unit test fail (raw-input OS registration is process-wide) - fixed by running the drill test with `background_test: true`; egui `Id::new` deprecation (switched to `Id::unique` like the rest of the menu code).
- Verified: cargo fmt, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` clean. Release exe: all 12 `--drill <slug> --scripted-run --duration 3` runs exit 0 with JSON (results in target/drill_runs.log); unknown slug exits 1 with the slug list; interactive exe (`--monitor laptop --fps-limit 120`) alive after 4 s, then killed by PID. %APPDATA%\Calibre untouched by these runs.
- Not checked: no screenshot (opening the Drills tab needs a mouse click in the real window); real hand play of drills.

## Cloud takeover (Dec 11, Linux container)
- Base: branch feat/val-ow-trainer at d7fc923; reviewed 48bfa52..HEAD against the plan doc.
- Tests on Linux: `cargo test -p aim_core` all pass. `aim_app`: 62 pass; `raw_input_manager_disabled_spawns_nothing_and_enabled_drops_cleanly` fails because raw input is a no-op off Windows (pre-existing, skipped with `--skip`). `aim_render`: 17 GPU tests fail with AdapterNotFound / no DX12 (no GPU here; crate untouched by this branch).
- Clippy: `-p aim_core` clean. Workspace clippy has 15 pre-existing errors, all Windows-only code seen as dead on Linux (monitor.rs, raw_input.rs, app.rs window attrs `mut`, aim_render memory.rs). None from this branch; no new ones after the fixes.
- Headless drills: `--drill` needs a real GPU window, so it can't run here. The core test `every_drill_playable_by_autopilot` plays all 12 drills instead.
- Fix 1: MicroFlick, FlickTrack and ProjectileLead spawned bots relative to the world origin, not the player. After strafing to the edge (3 m), a "2-10 deg" micro-flick landed up to ~20 deg off. Spawns now offset by the player position. Test `flick_spawns_measured_from_player_not_origin`.
- Fix 2: MultiTap knob was "targets per wave" 3..7; more targets per wave means less respawn idle, so points/min rose with level (ideal play 242 -> 294) and level-ups got easier. Now a fixed 3-target wave (plan: 2 to 3 targets) and the knob is the wave time limit 3.0 -> 1.2 s. Test `harder_level_never_scores_higher_for_ideal_play` checks all 12 drills.
- Built (missing from plan): vertical error deg (Vertical tracking), lead error deg (Projectile lead), moving accuracy % (Jump-strafe duel, shots at > 1 m/s or airborne). New optional fields on DrillMetrics with serde defaults, so old history files still load; results panel shows them via `rows()`. Test `plan_metrics_for_vertical_lead_and_moving_duel`.
- Not done: "hover arcs" in Vertical tracking (only gravity jumps); visual/hand play on Windows.
- Noted, not changed: editing sens in Settings while a drill is paused edits the drill's temp sens and is discarded when the drill ends; level-up counts 3 runs over target cumulatively (a miss doesn't reset it); CloseErratic dash speed 14 m/s and 0.18 s are scenario constants, not profile values.

## Round 2: user's sens defaults + menu review (Dec 11)
- Profile defaults set to the user's real settings: Valorant 800 DPI / 0.289 (56.50 cm/360), Overwatch 1000 DPI / 4.1 (33.79 cm/360). FOV defaults unchanged. `cm_per_360_values` test updated to check both. Note: a profile already saved in %APPDATA% overrides these defaults.
- Menu/select review (code only, no screen here): nav tabs, Drills page, game selector, profile cards in Settings, drill HUD, results modal. Patterns match the rest of the UI (same pill buttons, `selectable_value`, right-aligned card headers as hub.rs). Ids are static `Id::unique` hashes, not per-frame. Results Back/Retry and pause paths end or restart the drill correctly.
- Fix: drill HUD ignored HUD mode; Minimal now drops the key-hint line.
- Can't judge without seeing it: spacing, clipping or wrapping on his screen sizes; which menus/selects he finds broken. Needs his specifics or screenshots.
- Checks: aim_core tests pass; aim_app 62 pass (raw-input test skipped, Windows-only); workspace clippy same 15 pre-existing Windows-only errors.
