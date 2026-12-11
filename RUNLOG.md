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

## Round 3a: Valorant peek plan (Dec 11, cloud)

Source: user's Gemini plan (design input only). Skipped: local REA of game/Aimlabs/KovaaK's files, named maps, agent/ability names. All plan numbers are unverified placeholders in `profiles/valorant.json`.

- Profile data: `tick_hz` 128, `movement.decay` [3.3, 28.6] (release curve v0*e^-kt - c*t), run 5.40, deadzone `still_speed` 1.485, hitbox head r 0.13 @ 1.64 (crouched 1.20), body r 0.34 to 1.50, `peek.styles` (jiggle, shoulder, tight, wide, ferrari, crouch_swing, contact_walk: exposure, hold, speed, crouch, bait, mix weight), `ref_reaction` 0.2, `bait_share` 0.65. Older saved profiles without `peek` fall back to the built-in data; without `decay` they keep the old linear brake (reset profile to get it).
- `aim_core::peek`: corner sightline solver (tangent point, lane position for a wanted body width, shoulder bait keeps head hidden), hold gap `atan(v*(RT+delay)/d)`.
- `movement`: release decay curve, `Mover::on_floor` (bots on ledges).
- `drills/` split into `mod.rs` + `peeks.rs`. Fixed-step sim (128 Hz accumulator) when the profile sets `tick_hz`. Bots now: crouch, per-pose hitbox heights, edge-aware visibility (a shoulder past a corner counts), pose ring buffer for synthetic view delay.
- New Valorant drills: defender_hold (M1, weighted mix), corridor_peek (M2), wall_peek (M3, deadzone shots counted as moving shots), slice_the_pie (M4, 4-6 holders, "seen by 2+ angles"), peekers_advantage (M5, 0-80 ms view delay, bot clock on real pose, hold-gap error), bait_punish (M6, 65% baits, false-positive %), elevation_pre_aim (M8, +1.8/+3.8 ledges). pre_aim_walk = M7: now also grades head-plane error, floor %, chest %, corner-glue RMS.
- Replaced: angle_hold (superseded by defender_hold + corridor_peek). Its old history entry is ignored.
- Cut/simplified: Mode 9 utility (optional) not built; head-height trim strip not rendered (needs a render colour); hitbox is head sphere + one body capsule (no separate leg capsule); peek bots move kinematically along a lane; holders react on the peeker's head/body centre, not a shoulder edge; bots "shoot" as an instant death after their reaction.
- Tests: aim_core 113 pass (new: decay curve, tangent solver x5, fixed step, shoulder bait, bot reaction, false positive, crouch, view delay, holder cover, two-angle flag, ledges, placement grading). aim_app 62 pass (raw-input Windows test skipped). Clippy aim_core clean; workspace still the 15 pre-existing Windows-only errors.

## Round 3b: menu and Settings redesign (Dec 11, cloud)

Ask (relayed): redesign the whole menu so it looks good and is easy to navigate, Settings included.

New structure:
- Top bar: `Valorant | Overwatch | Free play  Programs  Crosshair  Settings` (thin divider after the two games). Game tabs open the drills page for that game. Each tab has a hover tip. App now opens on Valorant drills (was Play hub, now "Free play").
- Drills page: "<Game> drills" title, profile pill (sens @ DPI · cm/360 · FOV, click = Settings > Game profiles), one-line how-to, category chips (All + the game's categories), then a section per category with a card grid.
  - Valorant categories: Peeks & angle holds (defender_hold, corridor_peek, peekers_advantage, bait_punish, jiggle_duel); Taking fights (wall_peek, slice_the_pie, counter_strafe_click); Crosshair placement (pre_aim_walk, elevation_pre_aim); Flicks & taps (micro_flick, multi_tap).
  - Overwatch categories: Tracking (strafe_track, vertical_track, close_erratic); Flick & track (flick_track, jump_strafe_duel); Projectiles (projectile_lead).
  - Card: name, Level badge, short description, Best / Avg(10) / Target, progress bar (avg vs target, green at target), score + knob line, Start.
  - Grid columns = floor((w+12)/(340+12)) clamped 1..3; rows via `ui.columns`, so no absolute positioning.
  - Footer: controls line for that game.
- Results panel: only rows that apply to the drill (skips "-").
- Settings: side list (200 px) on Medium/Wide, wrapped chips on Compact; one section at a time, footer (conversion line, Back, Reset All, Saved) always under it. Sections: Sensitivity (sens + cm/360, ADS, randomizer), Game profiles (Valorant/Overwatch sens, DPI, FOV, cm/360), Video & display (display/FOV/frame rate + visuals & arena), Crosshair (button to the editor page; disabled from pause), HUD, Audio, Controls (read-only key list: no rebinding exists in the app).
- aim_core: `DrillCategory` + `DrillKind::category()`.

Tests: aim_core 114 pass (new: categories_group_each_game_without_mixing). aim_app 65 pass (new: grid_columns_follow_width, target_progress_clamps_and_handles_no_runs, default_ui_opens_on_valorant_drills; headless egui pass now draws every Settings section and every drill category at 600x640, 960x720 and 1920x1080, and checks a stale category chip is cleared). aim_core clippy clean; workspace clippy = same 15 Windows-only pre-existing errors.

Eyeball on Windows:
1. Top bar: 6 tabs fit on one line at your normal window size; active tab orange; hover tips show.
2. App opens on Valorant drills; clicking Overwatch swaps the list and the profile pill.
3. Drill cards: 3 per row on a wide window, 2 at ~1000 px, 1 when narrow; Start buttons line up at the card bottom-right; cards in a row may differ in height (expected).
4. Category chips filter; "All" brings everything back.
5. Profile pill opens Settings on Game profiles.
6. Settings: side list on the left, one section on the right, footer always visible under it; narrow window switches to chips on top.
7. Settings > Crosshair button opens the crosshair page; from pause it shows a note instead.
8. Results panel after a drill: only relevant metrics listed.

## Fun pack: modes, recoil, skins (Dec 11, cloud, branch feat/fun-pack)
- Modes (aim_core scenario.rs): Skyglider (Glider motion: cruise, gravity toward hover height, random upward bursts, box bounds), Chaos Track (Chaos motion: random direction flips + dashes, snap rate), Pinpoint Chain (SpawnerKind::Chain: next target a short random step from the last one, r 0.085), Close Orbit (Whirl motion: radius 3.2-5 m around the player, front arc, flips, vertical bob). ALL is now 38; new `ScenarioKind::FUN_PACK`. 5 new tests.
- Recoil (aim_core weapon.rs): WeaponKind + WeaponProfile + RecoilState (fire-rate cap with carry, spray climb with cap, side drift/jitter, delayed recovery toward the spray start, player input against the kick cancels it). App: click shots gated by fire rate, full-auto while held (max 4 rounds per frame), kick after the shot ray, scenarios with their own auto-fire use `fire_unlimited` for the kick only, tracking scenarios get kick but no shots. `--weapon`/`--recoil`, `weapon` in user prefs and file config, Settings picker (UiState.weapon). Drills untouched.
- Skins (aim_render): WeaponSkin in ArenaTargetCosmetics (`weapon_skin`, serde default Stock), 4 extra vec4s in WeaponUniforms, weapon.wgsl `apply_skin` (pattern ids 1-6; Stock = id 0 keeps the original path). Glove/cuff moved to part id 4 so skins don't tint the hand; tritium check now `== 3`, metal check `1..=2`. `--weapon-skin`/`--skin`, Settings picker.
- Checks: all 8 WGSL files validate with naga 30.0.2. Installed Mesa lavapipe (software Vulkan) in the container: GPU tests that don't require DX12/WARP now run here. New `offscreen_every_weapon_skin_renders_and_changes_the_gun` passes; `AIM_SKIN_DUMP_DIR=<dir>` writes a PPM per skin (checked by eye: all 6 skins render as intended). aim_core 128 pass; aim_app 73 pass + the known Windows-only raw-input test; aim_render: all pass except the 13 DX12/WARP-only tests. Workspace clippy: no new warnings.
- Not checked: hand play on Windows; how the recoil numbers feel at real sens (values are first guesses in weapon.rs `profile()`); the same Deagle model is used for every recoil profile.

