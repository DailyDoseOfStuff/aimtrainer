# Build spec: remaining work (T15-T23)

Written for a small model. Every choice is already made. Follow it in order. Do not redesign.

History and status are in [HANDOFF.md](HANDOFF.md). Background (why) is in [plan.md](plan.md), `docs/research/` and `docs/audit/2026-12-13/`. **Where this file and plan.md differ, this file wins.**

## 0. Rules

- Repo: `C:\Users\allen\123Code\aimtrainer`, Windows, PowerShell. Branch: `work/integration`.
- Never touch `main`. No rebase, no force push, no `git stash`, no branch switching. Do not push unless the owner asks.
- One task step = one commit. Message: `<area>: <what> (plan T<n>)`.
- No new dependencies. No image files for UI. Do not copy maps, names or art from any game or trainer.
- Line numbers go stale. Find code by name: `git grep -n <name>` (`rg` is not installed).
- After each task, add one row to the task table in `HANDOFF.md`.
- If a step does not match the code you see, or a test cannot be made to pass without changing a number in this file, stop and write that in `HANDOFF.md`. Do not invent a workaround.

### Checks (run all three before every commit)

```powershell
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace -- --skip raw_input_manager_disabled
```

Baseline at commit `562ce52`: 310 tests pass (103 aim_app, 174 aim_core, 33 aim_render).

### End-to-end tests (run at the end of each phase)

They run `target\release\aimtrainer.exe`, so build first or you test an old program. Takes about 6 minutes.

```powershell
cargo build --release --workspace
cd e2e; cargo test; cd ..
```

### Layout

| Crate | Contents |
|---|---|
| `crates/aim_core` | No GPU. `scenario.rs` (maps), `sens_finder.rs`, `sensitivity.rs` (`GameId`), `profile.rs` (`Game`, `GameProfile`), `history.rs` (drill history), `drills/` |
| `crates/aim_render` | wgpu. `renderer.rs`, `config.rs`, `shaders/*.wgsl` |
| `crates/aim_app` | `app.rs`, `config.rs` (`UserPrefs`), `theme.rs`, `menu/*.rs` |
| `e2e` | Separate workspace |

### Checklist: adding a scenario

1. `scenario.rs`: add the `ScenarioKind` variant; add it to `ALL` and raise the array length.
2. `scenario.rs`: add an arm for it in every `match` the compiler reports (slug, `from_str`, category, `category_group`, `display_name`, `summary`, `training_purpose`, `arena_depth`, `rules`). Add to `is_tracking()` if it is a tracking map.
3. `aim_app/src/config.rs`: add the slug to `help_text()`; raise the `ScenarioKind::ALL.len()` test number.
4. `e2e/src/schema.rs`: add the slug to `ALL_SCENARIO_SLUGS`, raise its length.
5. `e2e/tests/tier5_aimlabs_parity.rs`: raise the length assert.

## Task order

T15 → T16 → T21 → T17 → T22 → T20 → T18 steps 1-3 → **T19** → T18 step 4 → T23.
(T21 is earlier because T18 and T19 need saved scores. T19 comes before the tabs are removed, so there is never a build with no way to pick a map.)

---

## T15. Sensitivity finder per game

**Goal:** Valorant and Overwatch each get their own prior, round list and saved result. All other games behave as today.

**Files:** `aim_core/src/scenario.rs`, `aim_core/src/sens_finder.rs`, `aim_core/src/profile.rs`, `aim_app/src/menu/sens_finder.rs`, `aim_app/src/app.rs`.

**Which game:** the finder uses the game picked in Settings (`sens_cfg.game`, a `GameId`). No new picker. Show the game name on the setup card. Mapping to `profile::Game`: `GameId::Valorant` → `Game::Valorant`, `GameId::Overwatch` → `Game::Overwatch`, every other `GameId` has no profile (nothing extra is saved).

**Already exists:** `FINDER_MODE_CYCLE` (4 modes), `SensFinderSession` (its `base_sens_cfg.game` is a `GameId`), `eval_h4_model` (starts the estimate with `u_kf` and `p_kf`; `u` means ln(cm/360)), maps `Microshot`, `FarMicroWall`, `WideWall`, `OneWallOneTarget`, `Controlstrafes`, `Turn180Flick`, `VerticalArcFlyer`, `DashBlinkTarget`, `CloseSpinTracking`.

### Step 1: new map `WideSwingFlick`

Follow the scenario checklist. Slug `wide_swing_flick`, name "Wide Swing Flick", category Flick, group Movement, not tracking.
Copy the `Turn180Flick` rules and arena depth exactly. The only difference is the spawn angle: in the `SpawnerKind::Ring360` branch, for `WideSwingFlick` use `cur_yaw + sign * random(40°..=120°)`, where `sign` is +1 or -1 at random, and the same eye-centred `c` that `Turn180Flick` uses.
Test `wide_swing_spawns_40_to_120_degrees_from_aim`: over 200 spawns the angle from current aim is between 40° and 120°.

### Step 2: per-game round list

In `sens_finder.rs` add `pub fn mode_cycle(game: GameId) -> &'static [ScenarioKind]`.

`GameId::Valorant` (20 rounds; M=Microshot, F=FarMicroWall, W=WideWall, O=OneWallOneTarget, C=Controlstrafes, T=Turn180Flick):

`M,W,C,F,O,T,M,C,F,W,M,C,F,O,M,W,C,F,M,T`

`GameId::Overwatch` (m=Microshot, s=WideSwingFlick, V=VerticalArcFlyer, D=DashBlinkTarget, T=Turn180Flick, K=CloseSpinTracking):

`s,V,T,m,D,K,s,T,V,s,D,m,T,s,V,D,K,s,m,T`

Every other `GameId`: today's `FINDER_MODE_CYCLE`.

Then replace **every** use of `FINDER_MODE_CYCLE` (find with `git grep -n FINDER_MODE_CYCLE`: `new`, `current_scenario_kind`, `distinct_modes_tested` (it uses a fixed array `[false; FINDER_MODE_CYCLE.len()]`; count the distinct kinds in the cycle that appear in `trials` instead), `record_trial_with_insights`, both `diversity` lines, `menu/sens_finder.rs` mode chips, `app.rs` fallback) with the session's cycle. "Number of modes" means the number of **different** maps in the cycle (6 for Valorant and Overwatch, 4 otherwise), not the cycle length. Menu chips show each different map once.
If you miss one use, confidence is silently wrong.

Existing finder tests use `GameId::Valorant` and expect 4 modes. Change those tests to `GameId::Cs2`. Do not delete them.
Tests: `valorant_cycle_counts` (9 M+F, 5 W+O, 4 C, 2 T), `overwatch_cycle_counts` (3 m, 5 s, 6 V+D, 4 T, 2 K), `other_games_keep_four_modes`.

### Step 3: per-game starting estimate

In `eval_h4_model`, replace the two starting values of `u_kf` and `p_kf`:

| Game | `u_kf` start | `p_kf` start |
|---|---|---|
| Valorant | ln(60) | (ln(90/35)/4)² |
| Overwatch | ln(35) | (ln(60/20)/4)² |
| other | unchanged | unchanged |

Clamp the new `u_kf` start to `[u_min, u_max]`.
This is a soft starting guess only. Do **not** change `multiplier_bounds` or the 0.25x-4x and 5-160 cm limits.
Test `valorant_prior_pulls_toward_60`: base 40 cm/360, four rounds with no hits; recommended cm/360 is closer to 60 than to 40. If this fails, report it; do not tune constants.

### Step 4: score turn rounds

In `evaluate_trial`, for `Turn180Flick` and `WideSwingFlick` only, pass the map kind in and replace the fitness formula:

`fitness = acc*0.42 + 58.0*exp(-(time_per_kill_ms/1000)/2.0)`, clamped 0-100. If `time_per_kill_ms` is 0, fitness is 0.

Keep the existing `bias` (it already counts undershoot, which is under-rotation).
Test: the same accuracy with a shorter time per kill gives a higher fitness.

### Step 5: save the result per game

In `profile.rs` add to `GameProfile`:

```rust
#[serde(default, skip_serializing_if = "Option::is_none")]
pub finder: Option<FinderResult>,
```

with `pub struct FinderResult { pub cm_per_360: f64, pub confidence_pct: f64 }` (derive the same traits as `Hitbox` plus serde). Fix every `GameProfile { .. }` literal with `finder: None`.
In `app.rs` `apply_finder_recommendation`, keep what it does today (sets the free-play sens). Then, if the game maps to a `Game`, take that profile (`self.ui_state.drill.profiles[game_idx(game)]`), and:
- set `finder = Some(FinderResult { cm_per_360: rec.recommended_cm_per_360, confidence_pct: rec.confidence_pct })`;
- set its `sens` so drills feel the same, using the **profile's own DPI**: `sens = 360.0 * 2.54 / (yaw * profile.dpi * cm_per_360)`, yaw = 0.07 for Valorant, 0.0066 for Overwatch;
- call `self.ui_state.drill.save_profile(game)`.

Check the result with `GameProfile::cm_per_360()`.
On the finder setup card show "Last result: 52.3 cm/360 (91%)" for the selected game, when present.
Test: after Apply, the profile's `cm_per_360()` equals the recommendation within 0.5%, also when the profile DPI differs from the free-play DPI.
Test: old profile JSON without `finder` still loads; a saved result survives reload.

**Done when:** all checks pass and e2e passes.

---

## T16. Fair scoring across maps, and mousepad width

**Files:** `aim_core/src/sens_finder.rs`, `aim_app/src/config.rs`, `aim_app/src/menu/sens_finder.rs`, `aim_app/src/app.rs`.

### Step 1: compare each round with its own map

In `eval_h4_model`, after filling `y_u`: for each map kind with **2 or more** trials in the window,
`y_u[i] = clamp(y_u[i] - mean_of_that_kind + mean_of_all, 0.0, 1.0)`.
Compute both means from the original values before changing any. Kinds with one trial stay as they are.
Test `hard_map_does_not_look_like_bad_sens`: two maps whose scores differ only by a constant 30 points give the same recommendation as with no offset (within 2%).

### Step 2: mousepad width

- Add `mousepad_cm: f64` to `UserPrefs`, default `0.0` (means unknown). `UserPrefs` has custom loading: add the field to `RawUserPrefs` too, and in `sanitize_user_prefs` set anything outside 0 or 15-120 back to 0.
- Add `pub mousepad_cm: f64` to `SensFinderConfig` (default 0.0).
- On the finder setup card add a number box "Usable mousepad width (cm), 0 = skip", range 0-120.
- In the grid loop of `eval_h4_model`, when `mousepad_cm > 0`:
  `let cm180 = u.exp() / 2.0; let room = mousepad_cm * k; lp -= 8.0 * (cm180 / room - 1.0).max(0.0).powi(2);`
  where `k` = 0.8 for Overwatch, 1.0 otherwise.

Test `small_pad_raises_sensitivity`: with a 20 cm pad the recommended cm/360 is at least 5% lower than with pad 0, for a player whose raw result is about 60 cm.

---

## T21. Save best score and history per map

**Goal:** "PB" survives restarting the app.

**Files:** new `aim_core/src/scenario_history.rs`, `aim_core/src/lib.rs`, `aim_app/src/app.rs`, `aim_app/src/menu/mod.rs`.

1. Copy the shape of `aim_core/src/history.rs`: `ScenarioHistory { maps: BTreeMap<String /* slug */, MapRecord> }`, `MapRecord { best_score: i64, best_accuracy: f64, runs: Vec<Run> }`, `Run { score: i64, accuracy_pct: f64, time_per_kill_ms: f64 }`. Keep the last 20 runs, oldest first.
2. `path(prefs_dir)` = `scenario_history.json`. `load` and `save` work exactly like `DrillHistory` (copy to `.json.bak` if corrupt; save with `write_atomic`).
3. Load it at startup from the same folder `DrillUi` uses (`prefs_dir`). When `prefs_dir` is `None`, read and write nothing.
4. In `app.rs` `on_interactive_round_finished`, in the branch that calls `push_recent_session` (not the finder branch), record the run and save.
5. `UiState::best_for_scenario` reads from this history.

Tests: record/save/load round trip; corrupt file gives a warning and a `.bak`; only 20 runs kept.

---

## T17. New theme colours

**File:** `aim_app/src/theme.rs`. Change **values only**. Keep every constant name.

| Constant | New value |
|---|---|
| `PRIMARY` (the one accent) | `#F5B942` |
| `ON_PRIMARY` | `#1A1200` |
| `PRIMARY_CONTAINER` | `#C8922B` |
| `SECONDARY` | `#A3A8B0` |
| `TERTIARY` | `#A3A8B0` |
| `SUCCESS` | `#4ADE80` |
| `ERROR` | `#F87171` |
| `SURFACE` | `#0E0F11` |
| `SURFACE_DIM` | `#0A0B0C` |
| `SURFACE_CONTAINER_LOWEST`, `SURFACE_CONTAINER_LOW` | `#16181B` |
| `SURFACE_CONTAINER`, `SURFACE_CONTAINER_HIGH`, `SURFACE_VARIANT` | `#1F2226` |
| `ON_SURFACE` | `#ECEDEF` |
| `ON_SURFACE_VARIANT` | `#A3A8B0` |
| `OUTLINE` | `#6B717A` |
| `OUTLINE_VARIANT` | `#2A2E33` |

Then:
- `category_color`: Flick `#F87171` (red), Track `#60A5FA` (blue), Switch `#C084FC` (purple). These are used only for skill labels.
- Text sizes: only 28, 18, 14, 12 (36 and 28 → 28; 22 and 18 → 18; 14.5, 13.5, 13 → 14). Big numbers in results may stay large.
- Corner radius: 10 everywhere in `theme.rs` and `menu/*.rs` (today 8, 12, 16, 20).

---

## T22. Plain language

**Files:** `aim_app/src/menu/programs.rs`, `menu/settings.rs`, `menu/hub.rs`.

1. Replace the motion label `match` in `programs.rs` with these words:

| `MotionProfile` | Word |
|---|---|
| Static | Still |
| Strafer | Side to side |
| SourceStrafe | Strafing |
| Vertical | Up and down |
| ForwardBack | In and out |
| Jumper | Jumping |
| CircleTrack | Circling |
| RandomPath | Weaving |
| Chasing | Chasing |
| Glider | Gliding |
| Chaos | Erratic |
| Whirl | Orbiting |

2. Remove the "Radius" and "Depth [..]" pills and the `r=...m` text in the list rows. Keep distance and size in degrees.
3. Move "Purpose" and "Goal" out of pills into two normal wrapped lines.
4. Remove the debug caption ("TOP-DOWN ARENA BOUNDS ...") in `draw_depth_schematic`.
5. In `settings.rs` rename "Floor brightness & tint" to "Floor grid size & tint" and "Wall brightness & tint" to "Wall grid size & tint"; fix their hover text to say "grid size".

---

## T20. Each map family gets its own look

**Goal:** Maps are clearly different. Targets stay easy to see.

**Files:** `aim_core/src/scenario.rs`, `aim_render/src/renderer.rs`, `aim_render/src/shaders/{arena,healthbar,particle,target}.wgsl`, `aim_app/src/app.rs`.

1. In `scenario.rs` (no GPU types): `pub struct MapTheme { pub floor: [f32;3], pub wall: [f32;3], pub grid: [f32;3], pub sky: [f32;3] }` and `ScenarioKind::map_theme()`.
   Family, first match wins:
   - **Air:** `VerticalArcFlyer, WallRiderArcs, Skyglider, AirAether, Popcorn, Bounce180`
   - **Peek:** `!rules().cover_boxes.is_empty()`, or `ValorantHeadPeek, Cs2AngleHold`
   - **Open:** `category_group() == Movement`
   - **Still:** everything else

| Family | floor | wall | grid | sky |
|---|---|---|---|---|
| Still (slate) | .040 .050 .066 | .034 .040 .056 | .130 .180 .260 | .022 .028 .040 |
| Peek (dark sand) | .065 .052 .038 | .045 .040 .034 | .230 .180 .110 | .034 .028 .022 |
| Open (deep teal) | .024 .062 .058 | .022 .046 .046 | .080 .260 .230 | .016 .038 .040 |
| Air (indigo) | .048 .036 .078 | .036 .030 .062 | .200 .140 .340 | .028 .022 .052 |

2. Add four `vec4<f32>` fields `map_floor, map_wall, map_grid, map_sky` **at the end** of `FrameUniforms`: in the Rust struct in `renderer.rs` **and** in all four WGSL files, same order. All five must match or rendering breaks.
3. In `renderer.rs`: add a field `map_theme: MapTheme` to `struct SceneCore` (default = the Still colours), use it where `let frame_uniforms = FrameUniforms` is built, and add `pub fn set_map_theme(&mut self, theme: MapTheme)` on `Renderer` that writes that field. `aim_render` already depends on `aim_core`. Do not add a field to `FrameEffects`.
4. In `arena.wgsl` replace the hard-coded colours: floor base → `frame.map_floor.rgb`; all wall bases → `frame.map_wall.rgb`; ceiling base and fog colour → `frame.map_sky.rgb`; major grid and axis colours → `frame.map_grid.rgb`; minor grid → `mix(base, frame.map_grid.rgb, 0.4)`. Keep the user tint multiplications.
5. In `app.rs`, just before the `FrameEffects { .. }` literal (`git grep -n "FrameEffects {" -- crates/aim_app`), call `set_map_theme` on the renderer with the current map's theme. For drills: Precision → Peek theme, Movement → Open theme.

Tests: every `ScenarioKind::ALL` returns a theme; the four themes differ. Then run the app and look at one map from each family.

---

## T18. Four tabs: Play, Sens Finder, Progress, Settings

**Files:** `aim_app/src/menu/mod.rs` (`NavTab`, `draw_top_command_bar`, `draw_ui`), `menu/settings.rs`.

One commit per step. Each must compile and pass tests.

1. Add `NavTab::Progress`: a page listing recent runs and, per map, best score and accuracy from `ScenarioHistory`, plus the accuracy chart from `hub.rs`.
2. Add `NavTab::SensFinder`: clicking it does what `UiAction::OpenSensFinderSetup` does.
3. Crosshair: the existing `SettingsSection::Crosshair` shows the full crosshair editor (`draw_crosshair_page`) instead of a link. Keep the top-bar tab until step 4.
4. **Only after T19 is committed.** Top bar shows exactly **Play, Sens Finder, Progress, Settings**. Default tab = `NavTab::Play`. Remove `Programs`, `Crosshair`, `Drills` from the bar. Delete an enum variant only after nothing uses it; update tests that name it.

Keep saved playlists, settings and drill profiles exactly as they are.

---

## T19. The Play page (map select)

**Files:** `aim_app/src/menu/programs.rs` (turn it into the Play page), `menu/mod.rs`.

Wiring: in `draw_ui`, `NavTab::Play` must draw this new page (not `hub.rs`), and the `is_split_page` match that lists `NavTab::Programs | NavTab::Crosshair` must include `NavTab::Play`.

1. Top: two large tabs labelled **Precision (Valorant style)** and **Movement (Overwatch style)**, from `category_group()`. Below: search box and chips `All / Click / Track / Switch`. No game chips (scenarios have no game field; the two tabs are the game split). Delete `ProgramSort` if nothing else uses it.
2. Below: a card grid: 3 columns, 2 when compact-medium, 1 when `Breakpoint::Compact`. Scenarios and drills both appear; drills follow the same category tab.
3. Card content, top to bottom: preview (120 px tall), name (18), one-line `summary()` (12), skill word in its colour, "Best 4210" or "Not played", a **Play** button.
4. Preview is drawn with `egui::Painter` from `map_theme()`: rectangle filled with `wall`; lower third filled with `floor`; 4 vertical and 2 horizontal lines in `grid`; cover boxes as darker rectangles; 1-3 circles in the accent for targets. Colours are linear: convert with `pow(x, 1/2.2)` before `Color32`.
5. Clicking a card (not Play) opens a details panel on the right with size tier picker, "Add to playlist" and the playlist queue (keep the existing queue code). Play starts that one map using the same code as today's "Play Now".
6. Drill playlists: three buttons above the grid, as on the old Drills page. Keep the drill profile editor in Settings > Profiles.
7. No radius, depth, or enum names anywhere on this page.

Tests: each card's category tab matches `category_group()`; the existing menu smoke test draws the page at all three widths.

---

## T23. Quiet HUD and short results

**Files:** `aim_app/src/menu/hud.rs`, `menu/modals.rs`, `menu/drills.rs`.

1. During a run show only timer and score. Keep the extra lines only when `HudMode` is Debug. Drill HUD may also keep the key hint during the countdown.
2. Results card shows, in order: score (large) with difference from best ("+120" green, "-80" red); accuracy; one skill stat (click: time per kill; track: time on target %); a small line chart of the last 20 scores; one sentence; buttons Retry and Next/Back. Everything else goes inside a collapsed "Details" section.
3. The sentence, first match wins. `over` = overshoots / flick samples, `under` = undershoots / flick samples:
   - tracking map and time on target < 50%: "Follow the target smoothly instead of flicking to it."
   - `over - under > 0.10`: "You are overshooting. Stop on the target before you click."
   - `under - over > 0.10`: "You are stopping short. Commit to the full flick."
   - accuracy < 70: "Slow down slightly and aim for accuracy."
   - otherwise: "Solid run. Push for more speed."

Test: one case for each sentence.

---

## Open bugs that could not be reproduced by tests

Do not change code for these unless someone reproduces them on real hardware. Steps are under "Needs your check" in `HANDOFF.md`.

## Final done check

1. Three checks and e2e pass.
2. `launch.bat` starts the app.
3. `HANDOFF.md` has a row for each task above.
