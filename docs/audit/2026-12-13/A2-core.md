# A2: aim_core bug audit (scenario, weapon, drills, sens_finder, sensitivity, camera, hit, profile, benchmarks)

Skills loaded: ponytail:ponytail (full), caveman:caveman (full), both via the Skill tool.
Repo: C:\Users\allen\123Code\aimtrainer @ 621b5b7. No repo files edited.

Baseline: `cargo test -p aim_core` -> 153 passed, 0 failed.

Probe crate (scratch only): C:\Users\allen\AppData\Local\Temp\claude\s\131330714989\scratchpad\probe
- `src/bin/finder2.rs`: sens finder with consistent ideal players (0.6/1.0/1.6x), impossible, random-sign and perfect players.
- `src/main.rs`: first sens finder runs (perfect / contradictory / zero-hit players), recoil at pitch limit, prefs enum parse.
- `src/bin/drills.rs`: every drill at L1 and L10 with the built-in autopilot (perfect play), prints every metric row.
- `src/bin/fuzz.rs`: 200k random strings through `eval_sens_formula` + 100k-deep parens: 0 panics.
Built with `--target-dir C:/Users/allen/123Code/aimtrainer/target` (the scratch dir alone fails: dlltool missing for getrandom on the gnu toolchain).

## Findings ranked by severity

### High

1. sens_finder.rs:344 + 374-392: confidence does not track how consistent the data are.
   The Kalman variance `p_kf` shrinks with the trial count only; it never looks at residuals. Confidence = 100 * diversity * (0.68 * concentration + 0.32 * (1 - e^(-0.48 n))), where concentration comes from the grid `sigma_post`, which mixes that data-blind KF term with GP terms. So confidence does depend somewhat on the data (zero-hit trials stop at 54.5%), but consistency hardly moves it.
   Probe (finder2.rs, 9-16 trials):
   | player | confidence | recommendation |
   |---|---|---|
   | consistent, ideal 0.6x | 96.2% | 0.665x |
   | consistent, ideal 1.0x | 96.2% | 1.001x |
   | consistent, ideal 1.6x | 96.4% | 1.365x |
   | impossible (overshoots when slower, undershoots when faster) | 97.0% | 0.937x |
   | random overshoot/undershoot sign each trial | 96.1% | **2.004x** |
   | flat perfect | 96.5% | 1.296x |
   Garbage input gets the same or higher confidence than clean input, plus a 2x recommendation.
   Fix: add a residual or consistency term, for example scale concentration by the GP fit residual RMS, or require the recommendation to be stable across the last k trials. Gate Phase 1 on that.

2. sens_finder.rs:533-566 (UCB acquisition): within the first 4 rounds, every probed player is sent to both grid edges: about 3.3-4.0x (about 11.7 cm/360 from the 46.6 cm default) and 0.292x (the MAX_CM 160 clamp), in rounds 2-3 or 3-4. Players probed: the 3 consistent ideal players above (same shape as the in-repo `simulate_trial_for_ideal`), plus the impossible, random and perfect players. Later rounds keep returning to the edges (0.30x, 3.87x).
   Cause: GP sigma is largest far from the data, and beta_t = 1.4/(1+0.12n) is large early, so the argmax lands on an edge.
   Effect: 2 of the 4 Phase-1 rounds are played at unusable sensitivities. Phase 1 can lock in after 4 rounds.
   Fix: add a trust region in every phase (today one applies only when remaining <= 7), or cap each step at about 0.25 in log-mult.

### Medium

3. sens_finder.rs:997: a perfect tracker gets bias -0.133 (smooth=1.0 -> (0.62-1.0)*0.35), which is past the -0.12 "undershoot/lag" threshold. Ideal tracking therefore pushes the recommendation faster (u_implied = u + 0.34*bias) and the text calls it "Undershoot/lag bias".
   Fix: zero bias when otr is high, or centre the term on the top of the range.

4. sens_finder.rs: does it only test small-angle modes? YES. FINDER_MODE_CYCLE (sens_finder.rs:18-23) is 1w1t, Microshot, Spheretrack and Switchtrack. Angular spans from the eye at (0, 1.6, 0), using scenario.rs spawner/bounds:
   - Microshot: x +-1.05 at 11 m, about +-5.5 deg (scenario.rs:980-990)
   - 1w1t: x +-3.2 at 12.5 m, about +-14 deg (scenario.rs:1080-1100)
   - Spheretrack: x +-4.6 at 12.5-19.5 m, about +-20 deg (scenario.rs:1279-1295)
   - Switchtrack: x +-5.5 at 19-25 m, about +-16 deg (scenario.rs:1335-1350)
   No large-angle, 180-degree or close-fast mode is tested (Flick, Spidershot, Bounce180, Speedtrack), so nothing penalises a too-high sens on big turns, and the finder is biased toward high sens. Coverage note: Switchtrack uses StaticClicking with 3 HP (scenario.rs:1335-1350), so scoring it as a click mode matches its rules. The cycle is therefore 3 click modes and 1 tracking mode (Spheretrack).
   Related: fitness from tracking and click modes goes into one GP over u, and modes cycle in a fixed order while the multiplier changes. Mode difficulty is therefore confounded with sens.
   Fix: add one wide-angle mode (Flick or Speedtrack) to the cycle, and normalise fitness per mode (z-score per mode) before the GP.

5. drills/overwatch.rs:681-693: OW peek first-shot head % (BUG). Any shot takes `exp_first` from EVERY exposed bot, so in 2-bot drills, shooting bot A spends bot B's first shot.
   Probe (perfect autopilot): HighGround first-shot head 85.7%, against head 100% and 95.2% exposures punished. CoverDance first-shot head 48.6% (L1) and 51.4% (L10), against head 88/83%.
   Fix: take exp_first only for the bot that was hit (or the one nearest the crosshair).
   Design question, not a bug: mod.rs:1912 divides by all exposures, including ones never shot at. That may be intended (it punishes ignored peeks); the owner should confirm.

6. drills/peeks.rs:340-368 (called every tick from mod.rs:1584): crosshair placement is graded against the nearest CORNER, even while a bot is out and being shot. The chest band is floor_y (crouch_head_y 1.2 m) to body_height (1.5 m).
   Bots stand 1.7 m to the side and 0.6 m behind the corner (mod.rs:1513). ElevationPreAim corners are raised (`ground_at(yaw,16) + Y*h`, peeks.rs ~85), so the head of a bot stepping out sits farther away and at a lower pitch than the corner's head point. That can drop below pitch(body_height) and count as "chest".
   PreAimWalk has flat corners and reads 0% chest and 0.0 head-plane error, which fits this explanation, but I did not compute the exact pitch delta (inferred, medium confidence).
   Probe (perfect autopilot): ElevationPreAim chest-aim 59.4% (L1) and 36.9% (L10). Corner-glue RMS is 3.8-5.1 deg in both placement drills, because the autopilot leaves the corner to shoot.
   Fix: grade only while no bot is visible (the pre-aim phase), or grade against the visible bot's head.

7. profile.rs (finding a): confirmed, see below. A saved profile freezes the peek/ow data.

### Low

8. weapon.rs:285-318 + 362-369 (finding f): confirmed. Probe: TacticalRifle 30 shots starting 0.06 deg below the 89 deg limit, then full recovery, ends 4.94 deg below the start (88.94 -> 84.00). Bounded by max_climb_deg.
   Fix: have apply_view_kick return the applied pitch, and subtract the clamped remainder from `outstanding[1]` (new `RecoilState::clip_outstanding`).

9. scenario.rs:4858 (finding g): confirmed, details below.

10. drills/overwatch.rs:371 (finding d): confirmed, details below.

11. drills/peeks.rs:110-117: with no real (non-bait) styles, `pick` returns index 0, which may be a bait. BaitPunish with bait_share>0 and no bait styles picks a real style. Validation does not require at least one real and one bait style.
   Fix: validate both in profile.rs peek section.

12. sens_finder.rs:735: "matches baseline / X% slower" compares rec_mult with 1.0. When the base cm/360 is outside [5, 160], trial 0 itself runs at clamp(1.0) != 1, so the text is off.
   Fix: compare against `self.trials[0].multiplier`.

13. sensitivity.rs:654-662: `cm_per_360` uses in_game_sens and ignores sens_x. The sens finder (safe_base_cm, multiplier_bounds) uses it as the base while it scales sens_x/sens_y. When sens_x != in_game_sens, the bounds and the reported cm are for the wrong axis.

14. drills ProjectileLead L10: perfect autopilot accuracy 22.6% (lead error 0.3 deg). The bot strafe-flips during the ~0.6 s flight at 25 m. This is a design ceiling, not a code bug, but the plan's target score may be unreachable at L10.

15. drills ScopedDuel L10: perfect autopilot head 58%, first-shot head 46.7%, exposures punished 80%. Likely an autopilot limit (it falls back to body points when the head is blocked, and 0.2 s reaction against poke exposures of 0.25-0.45 s x 0.6). Not proven to be a metric bug.

No problems found in: hit.rs (sphere/AABB/capsule maths, zone priority), camera.rs (FILMS hor+/vert/diag maths, focal-length and monitor-distance zoom scale, pitch clamp), benchmarks.rs (piecewise energy and sub-tier interpolation, harmonic mean), scenario.rs NaN guards (every division by samples/shots/secs in the stats code is guarded by >0 or sanitize_finite), scenario.rs reset (every runtime field of ScenarioEngine is reset; only config fields such as override_rules/custom_rules/kinematic_sample_rate_hz are kept), or the formula parser (fuzz, 0 panics).

## Round 3d open findings: verdicts

a) CONFIRMED. profile.rs:279-284 serialises `peek`/`ow` whenever they are Some. default_for (profile.rs:406) parses the embedded JSON, which contains both blocks, so every loaded default has them as Some, and save (profile.rs:586-590) writes them out in full. peek_params/ow_params (profile.rs:507-516) fall back to the built-in data only when the field is None. After one save, built-in data changes never reach the user.

b) CONFIRMED. profile.rs:495-501: the weapon is checked only `if let Some(o) = &self.ow`. With ow=None any name passes. Harmless: drills fall back to `ow_params()` and the drill default.
   Fix: check against `self.ow_params()`.

c) CONFIRMED (mechanism). aim_app/src/menu/drills.rs:125-131: set_weapon calls save_profiles(), which (drills.rs:158-173) saves BOTH `self.profiles` entries. Settings > Game profiles (drills.rs:482-530, draw_profiles_card) edits `dui.profiles` in place through DragValue/Slider, with no draft copy. So a weapon change also persists any in-progress sens/DPI/FOV edit for either game. Whether those edits are otherwise saved on close was not traced, so the harm is low and unproven.
   Fix: save only `profiles[game_idx(game)]`.

d) CONFIRMED. overwatch.rs:371: `y = -35 + 70*(slot+0.5)/4` assumes slots 0-3. Slot 4 gives 43.75 deg and slot 5 gives 61.25 deg, outside the +-35 deg arc. slots() (overwatch.rs:291-303) clamps the level knob to [lo, hi] of brawl_bots, so brawl_bots [5,8] in data gives 5+ bots. validate_ow (profile.rs:385-387) only checks 1 <= min <= max.
   Fix: reject hi > 4, or divide by the slot count.

e) CONFIRMED (scripted runs only). mod.rs:1597-1599 sets visible_since only when it is None. It is cleared only in end_engagement (mod.rs:1215). OW peek hide (overwatch.rs:816-821) clears o.exposed but not b.visible_since, so the autopilot's 0.2 s reaction gate (mod.rs:2015-2018) is already met on later exposures. Player metrics are not affected: the OW reaction clock is react_from, which is cleared at overwatch.rs:836-844.

f) CONFIRMED. weapon.rs:311 adds pitch to `outstanding` before apply_view_kick (weapon.rs:367-368) clamps the camera, and nothing removes the clamped part. Probe: the view ends 4.94 deg below the spray start. Bounded by max_climb_deg.

g) CONFIRMED. scenario.rs:4858 draws `cruise = random_range(cruise_range)` every tick in the Glider branch. Effect: the 1.6/s low-pass averages it to the mean of the range, so the range acts as a single speed. RNG draws per tick also make the path tick-rate dependent. The drag check at :4875 uses cruise_range[1], not the rolled value.
   Fix: store the speed in the motion state on waypoint or burst change.

h) CONFIRMED. aim_app/src/config.rs:209 `weapon: WeaponKind` inside a `#[serde(default)]` struct. load_user_prefs (config.rs:273-277) returns `from_str(...).ok()`, so one bad enum value gives None and ALL prefs reset. Probe: `{"dpi":1600,"weapon":"Shotgun"}` with a mirror struct gives Err("unknown variant `Shotgun`, expected one of `no_recoil`, ..."). The same applies to the other enum fields in UserPrefs: ui_scale (UiScaleSetting) and hud_mode (HudMode). AdsConfig has no enum fields.
   Fix: deserialize enum fields with a lenient helper (`deserialize_with` that falls back to the default on error), or parse as serde_json::Value and merge field by field.

## Not checked
- scenario.rs (~7.4k lines): read only the Glider motion branch, reset(), the sens-finder mode rules, the stats divisions (grep) and is_tracking. The other motion types, spawn logic and scoring formulas per mode are not reviewed.
- drills/mod.rs: read partially (metrics build, autopilot, spawn, placement hookup). Most per-drill update code is unread. Autopilot-only shortfalls (ProjectileLead, ScopedDuel, ReactiveStrafe smoothness 18-24 deg/s) are not root-caused.
- Cs2ZoomRatio using zoom_hfov/90: possible 4:3 vs 16:9 mix-up, unsure. Aimlabs mean pulled up by >4 extrapolation on one task: I don't know the real rule.
- The probe binaries (debug and release) were built into the repo's target/ directory to reuse the compiled getrandom. Nothing in target/ was deleted; the owner can `cargo clean` if wanted.

## Unit
A2 | done | confidence: high | evidence: cargo test -p aim_core 153 pass; probe runs (sens finder: random-sign player 96.1% conf rec 2.0x, impossible player 97.0%, all players sent to 0.29x/3.3-4.0x by round 4; recoil ends 4.94 deg below start; prefs unknown variant Err; drills autopilot CoverDance first-shot head 48.6%, ElevationPreAim chest 59.4%); file:line refs above
