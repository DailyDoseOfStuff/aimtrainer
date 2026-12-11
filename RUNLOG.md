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

## Round 3c: Overwatch hitscan plan, modes 1-7 (Dec 11, cloud)

Built from the Overwatch 2 hitscan research plan. Every plan number (hero-class speeds and hitboxes, ranges, ledge heights, weapon rate/damage/crit/spread, peek timings, bot accel) lives in `profiles/overwatch.json` as `ow` data, marked unverified placeholders. Code holds only arena layout and knob scaling. No hero, ability, map or game asset names: archetypes are flanker, agile, flyer, slender, speedster, slider; weapons auto_rifle, smg, revolver, scoped, railgun.

- profile.rs: `Ability` (blink, air_jumps, flight, wall_ride, slide), `MoveArchetype` (speed, own hitbox, strafe leg range, crouch share, ability), `FireMode` (auto, semi, charge), `HitscanWeapon`, `OwParams` (bot_accel, archetypes, weapons, drill_weapons, bot_hp, brawl_bots, close/mid/long range, ledge_height, peeks) with validation. `GameProfile.weapon` = chosen weapon (None = per-drill default).
- New `drills/overwatch.rs`:
  - Zero-inertia strafing: bots use `bot_accel` (500 m/s^2 placeholder), so reversals hit full speed in about 2 ticks. Crouch spam by `crouch_share`.
  - Abilities: blink (side or through the player, lands in front), air jumps, figure-8 flight with bursts, wall-ride arcs, slide (lowers head) then jump.
  - Per-bot hitbox from the archetype in head/body/visibility/raycast/targets.
  - Weapons: auto fire while LMB held at the data rate (cadence kept across frames), semi rate-gated, charge builds only while on target (min 25% damage), spread cone, crit = head x crit_mult, real HP for kill drills.
  - Cover dance: wall corner peeks solved with `peek::Sightline` (exposure widths from `peeks` data) plus a bot weaving round a pillar.
  - High ground: ledge platform; head-glitch setback from y > k*d so only the head clears the lip; some bots drop down instead.
- Drills (Overwatch list is now 10):
  - Superseded and replaced: strafe_track -> reactive_strafe (mode 1), vertical_track -> aerial_track (mode 3), close_erratic -> blink_reacquire (mode 4). Old history entries for those slugs stay in the file but no longer show.
  - New: cover_dance (mode 2), high_ground (mode 5), target_switch (mode 6, brawl 3-4 bots), scoped_duel (mode 7, scoped weapon, ADS zooms to its FOV).
  - Kept: flick_track, jump_strafe_duel, projectile_lead.
  - Categories: Tracking (reactive_strafe, aerial_track); Reacquire & switch (blink_reacquire, flick_track, target_switch, jump_strafe_duel); Peeks & high ground (cover_dance, high_ground, scoped_duel); Projectiles.
- Telemetry (results rows): reversal reaction ms (reversal to crosshair following), tracking smoothness deg/s (RMS of crosshair minus target angular velocity, 20 ms low-pass, skips 150 ms after reversals and flicks onto new targets), exposures punished %, first-shot head % per exposure, reacquire ms (blinks, cover dance), switch time ms (brawl), vertical/pitch error (aerial, high ground), pre-aim error (scoped duel), weapon used. Crit % = Head %.
- App: Overwatch drills page has a Hitscan weapon picker (Drill default + 5 weapons), saved to the profile. HUD shows weapon (and charge %). Scoped weapon sets ADS zoom FOV. `--drill` help and README slug lists updated.
- Fix during build: smoothness first read 36-53 deg/s for perfect play; causes were fixed-step aliasing (now target rate over simulated time) and the snap to a respawned bot leaking through the filter (now reset on flicks). Ideal now ~18, shaky aim ~36.

Cuts: 62.5 Hz server snapshot toggle (plan's netcode sim); bots never shoot back in OW drills; hit sounds for auto fire not wired (app plays them on click only); per-weapon history (history is per drill, mixed weapons share it).

Tests: aim_core 127 pass (13 new in overwatch.rs: weapon choice, zero-inertia reversal under 30 ms, archetype hitbox, reversal + smoothness discrimination, auto-fire rate, blink reacquire, flight height, cover dance exposures, corner peek width, ledge head-glitch geometry, brawl respawn/switch, charge only on target, slide head). aim_app 67 pass (weapon picker list, set_weapon, HUD line). aim_core clippy clean; workspace clippy = same 15 Windows-only pre-existing errors.

Windows play test:
1. Overwatch drills page shows 4 categories and the Hitscan weapon picker; the choice survives a restart.
2. Reactive strafe: bot snaps direction instantly; holding LMB auto-fires at a steady rate.
3. Aerial tracking: flyer loops 5-8 m up; air-jumper and wall-rider show up across runs.
4. Blink reacquire: blinks stay on screen; Reacquire ms shown after.
5. Cover dance and scoped duel: corner peeks only show a sliver on pokes; pillar bot weaves in and out.
6. High ground: on glitch peeks only the head clears the ledge.
7. Scoped duel: right mouse zooms to the scoped FOV.
8. Brawl: health bars drop; killed bots respawn.

## Fun pack: modes, recoil, skins (Dec 11, cloud, branch feat/fun-pack)
- Modes (aim_core scenario.rs): Skyglider (Glider motion: cruise, gravity toward hover height, random upward bursts, box bounds), Chaos Track (Chaos motion: random direction flips + dashes, snap rate), Pinpoint Chain (SpawnerKind::Chain: next target a short random step from the last one, r 0.085), Close Orbit (Whirl motion: radius 3.2-5 m around the player, front arc, flips, vertical bob). ALL is now 38; new `ScenarioKind::FUN_PACK`. 5 new tests.
- Recoil (aim_core weapon.rs): WeaponKind + WeaponProfile + RecoilState (fire-rate cap with carry, spray climb with cap, side drift/jitter, delayed recovery toward the spray start, player input against the kick cancels it). App: click shots gated by fire rate, full-auto while held (max 4 rounds per frame), kick after the shot ray, scenarios with their own auto-fire use `fire_unlimited` for the kick only, tracking scenarios get kick but no shots. `--weapon`/`--recoil`, `weapon` in user prefs and file config, Settings picker (UiState.weapon). Drills untouched.
- Skins (aim_render): WeaponSkin in ArenaTargetCosmetics (`weapon_skin`, serde default Stock), 4 extra vec4s in WeaponUniforms, weapon.wgsl `apply_skin` (pattern ids 1-6; Stock = id 0 keeps the original path). Glove/cuff moved to part id 4 so skins don't tint the hand; tritium check now `== 3`, metal check `1..=2`. `--weapon-skin`/`--skin`, Settings picker.
- Checks: all 8 WGSL files validate with naga 30.0.2. Installed Mesa lavapipe (software Vulkan) in the container: GPU tests that don't require DX12/WARP now run here. New `offscreen_every_weapon_skin_renders_and_changes_the_gun` passes; `AIM_SKIN_DUMP_DIR=<dir>` writes a PPM per skin (checked by eye: all 6 skins render as intended). aim_core 128 pass; aim_app 73 pass + the known Windows-only raw-input test; aim_render: all pass except the 13 DX12/WARP-only tests. Workspace clippy: no new warnings.
- Not checked: hand play on Windows; how the recoil numbers feel at real sens (values are first guesses in weapon.rs `profile()`); the same Deagle model is used for every recoil profile.


## Round 3d: independent verification (Dec 11, cloud)

Reviewer who did not write the code. Checked every drill in `drills/` (mod.rs, peeks.rs, overwatch.rs) against both plans, profile.rs + profiles/*.json (validation, serde defaults, weapon choice), the drill wiring in app.rs (start/end drill, shoot, HUD, results, ADS scope FOV) and menu/drills.rs, and read the fun-pack files without editing them. Ran every drill with the autopilot at L1 and L10 and read all result rows for numbers perfect play can't reach.

Bugs fixed (each with a regression test that fails on the old code):
1. `drills/mod.rs:1510` + `overwatch.rs:748-786`, brawl (target_switch): every visible bot added tracking time, smoothness and reversal samples, so perfect play read 29-40% time on target, ~30 deg/s smoothness, 35-57 ms reversal. Fix: tracking time counts once per tick; smoothness/reversal only for the bot under the crosshair when more than one is alive. Now 99.4%, ~5-7 deg/s, ~16 ms. Test `brawl_tracking_metrics_follow_only_the_tracked_bot`.
2. `drills/mod.rs:1116,1711`, defender_hold / bait_punish: first-shot head % counted baits in the denominator (and bait kills in the numerator), so perfect play read 30% / 50%. Fix: per real peek only. Test `first_shot_head_counts_real_peeks_only`.
3. `drills/mod.rs:1825`, cover_dance / high_ground / scoped_duel: overshoot % read 23-44% for perfect play because a bot crouching or strafing past a held crosshair counted as the player's overshoot (not a plan metric for these modes). Fix: not reported for Overwatch peek drills. Test `ow_peek_drills_report_no_overshoot`.
4. `overwatch.rs:821` (+ end of `observe_ow`), OW peek drills: bots live on behind cover, so an exposure nobody shot at left the reaction clock running into the next one (single reactions up to ~2 s, scoped_duel L10 mean 428 ms for the autopilot). Fix: clear the pending reaction when the last exposed bot hides. Test `unshot_exposure_does_not_start_the_next_reaction`.
5. `drills/mod.rs:1321`, jiggle_duel: same stale clock (the jiggle bot never despawns); a peek left alone made the next reaction read 3.2 s. Fix: a jiggle back behind cover ends the engagement (reaction + overshoot restart). Test `jiggle_reaction_restarts_each_peek`.
6. `menu/drills.rs:493`, drill HUD said "Space jump" in Valorant drills, where jump does nothing. Fix: per-game key line. Test `hud_key_hint_offers_jump_only_where_it_works`.

Tests added where coverage was thin: old saved profiles without tick_hz/peek/ow/weapon load with no warning and fall back to built-in drill data (`old_saved_profiles_without_new_fields_still_load`); validation rejects values that would panic the drills (bait_share > 1, reversed ranges, negative weights, empty styles, unknown weapon, brawl_bots 0, bad bot_hp, crouch_share > 1, zero fire rate); unknown weapon in an old profile falls back to the drill default; every drill fresh and unplayed reports finite metrics. 11 new tests in total.

Results: `cargo test -p aim_core` 150 pass (was 141). `cargo test -p aim_app -- --skip raw_input_manager_disabled` 76 pass (was 75). `cargo test -p aim_render` 12 pass, 18 fail, all AdapterNotFound (no GPU or lavapipe in this container; nothing installed). `cargo clippy -p aim_core --all-targets -- -D warnings` clean. Workspace clippy: the same 15 pre-existing Windows-only errors (app.rs:2082, monitor.rs x12, raw_input.rs 124/133, aim_render memory.rs:64), none new. cargo fmt clean.

Open findings, not fixed:
- Design gap: saving a profile writes the full `peek` / `ow` blocks, so later changes to the built-in placeholder data never reach a user who has saved once. Needs a decision on layering user edits over defaults.
- `GameProfile::validate` checks `weapon` only against `self.ow`; an old file without `ow` accepts any name. Harmless (drill default is used and the picker shows "Drill default").
- `set_weapon` saves both profiles, so unsaved edits in Settings > Game profiles get saved too when the weapon is picked.
- Brawl yaw spread assumes at most 4 bots; `brawl_bots` above 4 in the data is not rejected.
- OW peek bots keep `visible_since` across exposures, so the autopilot (scripted runs only) skips its 0.2 s reaction on later exposures.
- Fun pack (not edited, another session owns it): `weapon.rs` keeps adding outstanding pitch when `apply_view_kick` clamps at the pitch limit, so recovery can pull the view below the spray start near straight up (edge case, not seen in play). `scenario.rs:4757` re-rolls the Glider cruise speed every tick rather than per leg (speed noise; may be intended). An unknown `weapon` value in user prefs fails the whole prefs parse (serde enum), resetting all prefs to defaults; the same holds for the other enum fields. No crash or panic found in the new scenarios, recoil or skin code.
- Not checked: hand play on Windows; GPU tests.
- Parent recheck after merging the recoil-practice commit (27939ca): aim_core 151 pass, aim_app 77 pass (raw_input test skipped), aim_core clippy clean, workspace clippy same 15 Windows-only errors, fmt clean. RUNLOG conflict resolved by keeping both sections.

## Recoil practice scenarios (Dec 11, cloud, branch feat/spray-control)
- Spray Control (1 sphere r 0.40 at 12 m, slow Strafer, 14 HP, 10/hit, 150/kill, -15/miss) and Hand Cannon (3 spheres r 0.24, Area spawner, 100/kill, -30/miss). `ScenarioKind::forced_weapon()` gives TacticalRifle / Revolver; the app plays them with that profile and keeps the saved Recoil pick for everything else (prefs save `ui_state.weapon`, not the forced one). ALL = 40.
- Tests: `recoil_pack_forces_its_weapon_and_spray_target_soaks_a_burst` (core), `recoil_practice_scenarios_force_their_weapon_but_keep_the_saved_pick` (app). The scripted aim-hits sweep over all scenarios passes (needed respawn delay 0 for Spray Control).

## Round 3e: one drills page with game tags, three playlists (Dec 11, cloud)
- User ask: no separate Valorant and Overwatch tabs; label drills Valorant, Overwatch or General; 3 playlists (Valorant, Overwatch, General).
- Core (`drills/mod.rs`): `DrillTag` {Valorant, Overwatch, General} and `DrillKind::tag()`. General = micro_flick, flick_track, multi_tap (plain flicks, taps, flick-track: no game-specific movement or peeks). `DrillKind::profile_game(selected)`: game drills keep their own profile; General drills use the selected one. `Drill::game()` = profile in use. `DrillTag::playlist()`: fixed order, warm-up first (Valorant 10 drills, Overwatch 9, General 3); every drill sits in exactly one playlist.
- App: top bar has one "Drills" tab in place of the two game tabs. Drills page: "General drills use" Valorant/Overwatch chips + profile pill, Overwatch weapon picker, playlist buttons, tag chips (All games / Valorant / Overwatch / General) and skill chips; each card shows a coloured tag badge. History is kept per profile game, so a General drill has a separate history and level for each game. Results screen in a playlist: "Drill n of N", primary "Next: <drill>", Retry; "Playlist done" at the end. Back or a single Start ends the playlist. Drill playlists are separate from the scenario playlists in Programs (those queue scenario modes, not drills).
- Note: multi_tap's recoil comes from the profile, so on the Overwatch profile it has none. `--drill` scripted runs of a General drill use the Valorant profile (selected default).
- Tests: +2 core (tags/playlists cover every drill once; General drills score on both profiles, others keep their own), +3 app (filters, playlist stepping, app playlist flow with General drills on the OW profile and history per game). Menu smoke test now draws every tag x category at three sizes.
- Results: aim_core 153 pass, aim_app 80 pass (raw_input test skipped), aim_core clippy clean, workspace clippy same 15 Windows-only errors, fmt clean.
- Not checked: how the page looks on Windows.
