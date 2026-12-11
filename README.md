# Calibre (`aimtrainer`)

Low-latency 3D first-person aim trainer written in Rust (`wgpu` + `egui` + `winit`), featuring Aimlabs-aligned scenarios, mode-dependent arena depth, bounded 3D random-path target steering, a two-phase Bayesian AI sensitivity finder, and a Calibre dark UI.

---

## 1. Research & Reverse-Engineering Summary

Full findings, provenance boundaries, and per-map specifications are documented in:
- [`docs/AIMLABS_RESEARCH.md`](docs/AIMLABS_RESEARCH.md) — Aimlabs reverse-engineering notes, Universal Sensitivity Finder mechanics, and 18-scenario parameter parity table.
- [`docs/CLEAN_ROOM_PROVENANCE.md`](docs/CLEAN_ROOM_PROVENANCE.md) — Clean-room separation between inspected local/public specs and original Rust/WGSL implementation.

### Key Findings Applied
- **Observed Local Aimlabs Schemas**: Inspected unpacked Creator Studio `level.es3` / `level.mrle` and `bot.es3` configs, 36 session replays (`Replay/*.json`), `WindowsPlayer_PlayerSettingsData.json`, and `LocalDB/Klutch.bytes` (`TaskData`, `SensData`, `MetricsData`, `CircleTrackData`, `StrafeTrackData`, `MotionShotData`, `DecisionShotData`, etc.). Executable binaries (`AimLab_tb.exe`, `GameAssembly.dll`) were absent, so all runtime math and rendering were authored clean-room in Rust and WGSL.
- **Target Depth, Distance & Size**: Real Aimlabs tasks span close-range (`7–8 m`, e.g., `Arenatrack` / `Speedtrack`) through medium (`10–16 m`, `Gridshot` / `1w1t` / `Motionshot` / `Headshot`) to deep arenas (`20–32+ m`, `Sixshot` / `Switchtrack` / `Blinkshot` / `Smooth Pill`). Angular diameters are matched via world radius and nominal Z-depth (`2 * atan(r / d)`).
- **Movement Primitives**: `Strafer` (lateral speed range, turn interval, momentum dampener), `CircleTrack` (elliptical orbit), `Vertical`, `ForwardBack`, `Chasing`, `Jumper`, plus clean-room `MotionProfile::RandomPath` for smooth 3D waypoint steering strictly clamped/reflected inside per-mode `[bounds_min, bounds_max]`.
- **Universal Sensitivity Finder Mechanics**: Models Aimlabs' multi-mode assessment and kinematic error tracking (`m_FlickingError` undershoot/overshoot ratio, angular miss distance, tracking `OTR`, and velocity smoothness) to adjust sensitivity without requiring a user-specified round count.

---

## 2. What's Built

Workspace structure (`edition = "2024"`, `resolver = "3"`):

### `crates/aim_core` (Zero-GPU Deterministic Core)
- **34 Training Scenarios (`scenario.rs`)**:
  - **Flick**: `gridshot`, `flick`, `microshot`, `sixshot`, `spidershot`, `1w1t` (`OneWallOneTarget`), `motionshot`, `headshot`, `blinkshot`, `wide_wall`, `pasu`, `popcorn`, `bounce180`, `valorant_head_peek`, `cs2_angle_hold`, `reflex_flick`, `decisionshot`, `audiospatial`
  - **Track**: `tracking`, `controlstrafes`, `smooth_pill`, `strafetrack`, `spheretrack`, `speedtrack`, `centering`, `close_fast_strafes`, `air_aether`, `ground_plaza`
  - **Switch**: `multiclick`, `target_switch`, `switchtrack`, `pokeball`, `vox_target_switch`, `kin_ts`
- **Mode-Dependent Depth (`ArenaDepthConfig`)**: Every `ScenarioKind` configures distinct `nominal_distance_m`, `depth_range_m`, `target_radius`, and `[arena_bounds_min, arena_bounds_max]` (`-12 m` to `-36 m` Z-depth).
- **Bounded 3D `RandomPath`**: Targets sample interior waypoints inside configured `[bounds_min, bounds_max]` volumes, steer smoothly via `steering_rate`, and clamp/reflect inward on all three axes (`x`, `y`, `z`) on boundary contact.
- **Two-Phase Bayesian AI Sensitivity Finder (`sens_finder.rs`)**:
  - Automatically cycles across 4 distinct modes (`OneWallOneTarget`, `Microshot`, `Spheretrack`, `Switchtrack`) with no user round-count input.
  - Evaluates a normalized 81-point log-multiplier posterior grid (`[0.25x, 4.0x]`, clamped to `5.0–160.0 cm/360°`) from accuracy, TTK/kills-per-sec, flick undershoot/overshoot bias, tracking OTR, and smoothness.
  - **Phase 1 (`Phase1Discovery`)**: Runs across all 4 modes until `confidence_pct >= 90.0%` (safety cap 12 rounds), then transitions to `Phase1Prompt` to ask the user whether to **Apply & Stop** or **Keep Tuning (96–97%)**.
  - **Phase 2 (`Phase2Refinement`)**: Probes tight local candidates around the posterior mean until `confidence_pct` reaches `96.0–97.0%` (safety cap 20 total rounds).
- **Sensitivity, Camera, Hit Detection & Telemetry (`sensitivity.rs`, `camera.rs`, `hit.rs`, `telemetry.rs`)**:
  - 10 game presets (`valorant`, `overwatch`, `cs2`, `apex`, `quake`, `cod`, `fortnite`, `r6s`, `raw`, `aimlab`) with true `cm/360°` parity, independent X/Y sens, focal-length ADS zoom scaling, optional Gaussian sensitivity randomizer, analytical ray-sphere/AABB/capsule hit detection, 8-sector accuracy/RT scorecards, and zero-allocation ring telemetry.

### `crates/aim_render` (`wgpu` + WGSL GPU Renderer)
- **Dynamic Arena Depth & Bounds (`arena.rs`, `renderer.rs`, `shaders/arena.wgsl`)**: Rebuilds/updates the enclosed 3D training room mesh dynamically when switching modes (`set_arena_bounds`), scaling floor/wall grid tiling and fog/depth lighting with room size.
- **Compute & Render Pipelines**: Device-local `wgpu` rendering for spheres and humanoid (`body` + `head`) targets, GPU compute particle/tracer simulation (`sim_compute.wgsl`, `particle.wgsl`), target healthbars (`healthbar.wgsl`), hitmarkers/crosshair overlay (`overlay.wgsl`), optional post-FX (`post_fx.wgsl`), and `egui-wgpu` UI compositing with zero hot-path GPU readbacks.

### `crates/aim_app` (Desktop Application & Calibre UI)
- **Calibre UI Revamp (`theme.rs`, `menu.rs`)**: Dark `egui` interface matching the Calibre design palette (`#131412` surface, `#FFB68E` primary amber, `#B7C4FF` secondary cobalt, `#9FCAFF` tertiary, `#4ADE80` success), persistent top command bar (`Play`, `Programs`, `Crosshair`, `Settings`, `AI Sens`, live `CM/360` readout), Hub with Precision Warm-up & 7-day/recent-session telemetry, filterable 18-scenario Programs & Maps browser with depth schematic preview, live Crosshair builder, and Settings tabs.
- **Audio, Monitor Guard & Scripted Runner (`audio.rs`, `monitor.rs`, `scripted.rs`, `config.rs`, `app.rs`)**: Lock-free `winmm` hit/elimination audio with headless no-op safety, multi-monitor / background-test window safeguards (`--monitor laptop --background-test`), JSON config loading, and deterministic scripted test driver (`--scripted-run`).

### `e2e/` (5-Tier Verification Suite)
- `tier1_features.rs` — CLI, sensitivity math, camera linearity, telemetry schema, VRAM/low-latency, F13 features.
- `tier2_boundaries.rs` — Edge cases and invalid input guards.
- `tier3_pairwise.rs` — Cross-feature interaction matrix.
- `tier4_realworld.rs` — End-to-end realistic runs.
- `tier5_aimlabs_parity.rs` — 18-scenario CLI normalization, Aimlabs parity runs, and deep random-path mixed analytics.

---

## 3. Building, Running & Testing

### Prerequisites
- Windows (x64) with DX12 or Vulkan GPU adapter (or `--force-warp` WARP software fallback)
- Rust toolchain (`rustc` / `cargo` supporting `edition = "2024"`)

### Build
```powershell
# Debug workspace build
cargo build --workspace

# Release workspace build (required for E2E binary tests)
cargo build --release --workspace
```

### Run Interactive Trainer
```powershell
cargo run --release -p aim_app
```
Or launch with custom options (see `aimtrainer --help` for full flags):
```powershell
.\target\release\aimtrainer.exe --game aimlab --sens 0.42 --dpi 800 --scenario motionshot --fov 103
```

### Fun pack: new modes, recoil and skins
- **New scenarios:** `--scenario skyglider` (a floaty flier that drifts and suddenly bursts upward; pure tracking), `chaos_track` (close, erratic strafes with sudden dashes), `pinpoint_chain` (tiny targets; each new one spawns a short hop from the last kill), `close_orbit` (a target circling close around you so you track sideways and up/down).
- **Recoil:** `--weapon <name>` or Settings → Video & display → Recoil. `classic` (default, the original feel: the model kicks, your aim doesn't), `no_recoil`, `tactical_rifle` (steady full-auto, small even climb with a slow side drift), `revolver` (one heavy shot about every half second, big kick that settles quickly), `pulse_smg` (fast full-auto, tiny kick, lots of side bounce). Full-auto guns fire while you hold the button. Pulling against the kick cancels it, so the gun never drags your aim past where you put it. Drills keep their own recoil. These are generic profiles that only match the general feel of those gun types.
- **Recoil practice:** `--scenario spray_control` (hold fire on a slowly drifting target with the tactical rifle; it takes a whole burst to drop) and `hand_cannon` (three targets, revolver: one heavy kick per shot, re-center before the next). These two always use their own gun; your Recoil pick comes back in every other scenario.
- **Weapon skins:** `--weapon-skin <name>` or Settings → Video & display → Weapon Skin: `stock`, `carbon`, `gold_rush`, `arctic_camo`, `neon_pulse` (animated glowing bands), `ember` (flickering glowing cracks), `prism` (colour shifts with angle and time). Both choices are saved with your settings.

### Valorant / Overwatch Drills
- **Settings → Game Profiles (Drills):** edit sens, DPI, FOV (Overwatch 80–103, Valorant fixed 103), zoom, and for Overwatch hero class + projectile speed. cm/360 = 360 / (dpi × sens × yaw) × 2.54 is shown for each. **Save profiles** writes them.
- **Drills tab:** one page for every drill. Each card is tagged Valorant, Overwatch or General; filter by tag and by skill. Valorant and Overwatch drills always use their own game profile and sens; General drills (micro-flick, flick and track, multi-target tap) use the profile picked at the top of the page. Three playlists (Valorant, Overwatch, General) run that tag's drills back to back: the results screen offers Next. Move with W/A/S/D, jump with Space (Overwatch drills), shoot with left mouse, ESC pauses. After a round: all metrics, best, average, Retry / Back. The level goes up after 3 runs over target.
- A drill uses that game's profile sensitivity/FOV only while it runs; your normal trainer sensitivity is restored afterwards and is never overwritten by it.
- **Files** (next to `user_config.json`, i.e. `%APPDATA%\Calibre\` on Windows): `profiles\valorant.json`, `profiles\overwatch.json`, `drill_history_valorant.json`, `drill_history_overwatch.json`. Valorant and Overwatch history are kept apart.
- **Headless:** `aimtrainer --drill <slug> --scripted-run --duration 3` plays the drill by autopilot with default profiles and prints metrics JSON to stdout; it writes no profiles or history. Slugs: `defender_hold corridor_peek wall_peek slice_the_pie peekers_advantage bait_punish counter_strafe_click micro_flick jiggle_duel pre_aim_walk elevation_pre_aim multi_tap` (Valorant), `reactive_strafe aerial_track blink_reacquire flick_track target_switch jump_strafe_duel cover_dance high_ground scoped_duel projectile_lead` (Overwatch).

### Run Tests (Headless / Background-Safe)
```powershell
# Workspace unit tests (aim_core, aim_render, aim_app)
cargo test --workspace

# E2E Aimlabs parity tests (runs backgrounded on laptop/non-primary guard)
cargo test --manifest-path e2e/Cargo.toml --test tier5_aimlabs_parity

# Full E2E suite (serialized GPU runs)
cargo test --manifest-path e2e/Cargo.toml -- --test-threads=1
```

### Verified Test Suite Coverage
- **Workspace unit tests (`cargo test --workspace`)**: 153 passed (`aim_app`: 54, `aim_core`: 75, `aim_render`: 24)
- **E2E suite (`e2e`)**: 138 passed (`aimtrainer_e2e` lib: 17, `tier1_features`: 53, `tier2_boundaries`: 39, `tier3_pairwise`: 16, `tier4_realworld`: 9, `tier5_aimlabs_parity`: 4)

