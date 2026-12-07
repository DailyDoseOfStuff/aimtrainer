# Aimlabs Reverse-Engineering & Map Parity Research

This document records reverse-engineering findings, web-researched Aimlabs task specifications, and clean-room design choices for `aimtrainer` (`aim_core`, `aim_render`, `aim_app`). It complements [`CLEAN_ROOM_PROVENANCE.md`](./CLEAN_ROOM_PROVENANCE.md) and separates empirical local observations from public specification research and clean-room Rust implementation.

---

## 1. Provenance Classification

Every parameter and mechanic in this project falls into one of three explicit categories:

1. **Observed Local Artifacts**: Directly inspected data files, level/bot ES3 schemas, replay telemetry, and SQLite tables under:
   - `C:\Program Files (x86)\Steam\steamapps\common\Aim Lab\sqlite3.dll` (1.89 MB SQLite runtime; `AimLab_tb.exe`, `GameAssembly.dll`, and `global-metadata.dat` are **absent**).
   - `C:\Users\allen\AppData\LocalLow\Statespace\aimlab_tb\CreatorStudio\Levels\*\level.es3` + `level.mrle` (18 unpacked levels decoded via base64 MRLE transform extraction).
   - `C:\Users\allen\AppData\LocalLow\Statespace\aimlab_tb\CreatorStudio\Bots\*\bot.es3` and `AcademyTasks\*\Bots\*\bot.es3` (40+ bot configuration files).
   - `C:\Users\allen\AppData\LocalLow\Statespace\aimlab_tb\Users\C3367D437A9DEC5C\Replay\*.json` (36 recorded session replays).
   - `C:\Users\allen\AppData\LocalLow\Statespace\aimlab_tb\Users\C3367D437A9DEC5C\LocalDB\Klutch.bytes` (SQLite task, sensitivity, and analytics database).
   - `C:\Users\allen\AppData\LocalLow\Statespace\aimlab_tb\Users\C3367D437A9DEC5C\Settings\WindowsPlayer_PlayerSettingsData.json`.
2. **Web-Researched Specs**: Publicly documented Aimlabs task formats, target angular diameters, arena proportions, scoring conventions, and Universal Sensitivity Finder workflow.
3. **Clean-Room Design Choices**: Original Rust math, 3D bounding volumes, smooth random-path steering, Bayesian sensitivity posterior, WGSL shaders, and Calibre `egui` interface authored from scratch.

---

## 2. Target Movement & Lifecycle Mechanics

### 2.1 Observed Local ES3 Bot & Level Schemas

Unpacked `level.es3` / `level.mrle` files define `PlayerStartPosition` alongside `GridSpawner`, `AreaSpawner`, `PointSpawner`, and `Waypoint` transforms (`pos`, `rot`, `scale`) enclosed in `Hollow Cube 2` or `Hollow Cylinder` arena shells. Observed camera-to-spawner depths (`|spawner.z - player.z|`) and replay `performanceData.avgDist` span from close-range to long-range:

| Observed Local Task / Replay | Source | Observed Depth / AvgDist (m) | Spawner / Arena Notes |
|---|---|---|---|
| `gridshot 3x3 10 sec` | `level.es3` & `Replay` | `6.927 – 6.938 m` | `2.0 × 2.0 m` `GridSpawner` |
| `rA Minishot` | `Replay` | `7.252 – 7.260 m` | Close micro-flick cluster |
| `Arenatrack (Summer 2025)` | `Replay` | `7.263 m` | Close-range high-velocity tracking |
| `VT Controlstrafes` | `level.es3` | `11.58 m` | Lateral humanoid strafer |
| `VT 1w1t VALORANT Easy` | `level.es3` & `Replay` | `12.39 – 12.85 m` | `6.25 × 2.0 × 12.5` spawner |
| `VT Peektrack VALORANT Easy` | `level.es3` & `Replay` | `9.7 – 20.7 m` (`13.62 – 14.40 m` avg) | Waypoint corridor depth |
| `CG Adjust Click Micro` | `level.es3` | `14.57 m` | `3.5 × 3.5 m` area spawner |
| `Fivewide TE` | `level.es3` | `15.0 m` | Horizontal area spawner |
| `staticclick` | `level.es3` | `15.5 m` | Medium-far static area |
| `VT Adjustshot VALORANT` | `Replay` | `15.75 – 15.79 m` | Precision micro/headshot range |
| `staticTS_v5` | `Replay` | `18.016 m` | Multi-target static switching |
| `rA Sixshot Easy` | `Replay` | `20.64 – 21.03 m` | Far precision 6-target wall |
| `VT DotTS VALORANT Easy` | `Replay` | `20.74 – 22.66 m` | Far multi-target switching |
| `Omniswitch (Summer 2025)` | `Replay` | `23.47 – 23.69 m` | Wide/deep 3D target switching |
| `Peekshot (Summer 2025)` | `Replay` | `24.11 – 26.44 m` | Far chaining / blink-timing |
| `VT Pulseshot Precision` | `level.es3` | `32.52 m` | `20 × 20 m` deep wall |
| `Smooth Pill Voltaic Easy` | `Replay` | `45.10 – 50.96 m` | Far-distance smooth tracking |

Inspected `bot.es3` components establish the following movement and lifecycle primitives:

- **Archetypes**: `Sphere`, `Headshot` (`Scaler.width`, `Scaler.height`, `Scaler.depth`, `Scaler.headScale`), `Valorant` (`DamageAreas` with head/body multipliers), and `Cube`.
- **`Strafer`**: Lateral velocity driven by `speed {x: min, y: max}`, direction-change `interval {x: min, y: max}`, and momentum `dampener` (`0..100`, observed values `60`, `65`, `80`, `90`, `100` where lower values produce smoother acceleration/deceleration across reversals).
- **`Vertical`**: Vertical oscillation with `speed`, `interval`, and `dampener`.
- **`ForwardBack`**: Depth-axis oscillation (`spee` key in ES3 schema, `interval`, `dampener`).
- **`CircleTrack`**: Continuous elliptical/orbital motion parameterized by center, horizontal/vertical radii, and angular velocity.
- **`Chasing`**: 3D pursuit/orbit motion with `moveSpeed`, `targetDist {x: 6, y: 12}`, `flyMode`, `recomputeTime`, and `accelerationOverride`.
- **`Jumper`**: Gravity-coupled vertical impulse with `power {x: 2, y: 5}` and jump `interval`.
- **Lifecycle rules**:
  - `OnDeathRespawn { delay, delayRange }`
  - `LifeTimeDespawn { lifeTime, scoreOnDespawn }`
  - `ScaleOverTime { scaleStart, scaleEnd, time }`
  - `OnSpawnOffset`

### 2.2 Clean-Room 3D `RandomPath` & Depth Architecture

Because `AimLab_tb.exe` and `GameAssembly.dll` are absent, freeform 3D wandering in moving Aimlabs modes (`Motionshot`, `Strafetrack`, `Spheretrack`, `Speedtrack`, `Switchtrack`, `Blinkshot`) is implemented in `aim_core::scenario` as `MotionProfile::RandomPath`:

- **Bounded Interior Waypoint Steering**: Each target holds an explicit `waypoint: DVec3` sampled uniformly inside `[bounds_min, bounds_max]` with a minimum `0.5 m` separation from its current center when span permits.
- **Velocity Smoothing**: Every tick, `target_vel = (waypoint - center).normalize_or_zero() * spd`, and `vel = vel.lerp(target_vel, (steering_rate * dt).clamp(0.0, 1.0))`. Waypoints resample when `reversal_timer <= 0` or distance to waypoint drops to `<= 0.35 m`.
- **Strict Boundary Clamping & Reflection**: On all three axes (`x`, `y`, `z`), crossing `bounds_min[i]` or `bounds_max[i]` clamps the target center strictly onto the boundary, reflects `vel[i]` and `target_vel[i]` inward, and mirrors `waypoint[i]` back inside the box.
- **Mode-Dependent Depth (`ArenaDepthConfig`)**: Every `ScenarioKind` exposes `arena_bounds_min`, `arena_bounds_max`, `nominal_distance_m`, and `depth_range_m`, ensuring all spawner and movement boxes sit strictly inside `[arena_bounds_min + r, arena_bounds_max - r]` with `z <= -2.0`.

---

## 3. Aimlabs Universal Sensitivity Finder Mechanics

### 3.1 Observed Local `Klutch.bytes` Schemas

Inspection of `Klutch.bytes` (SQLite) reveals how Aimlabs stores and evaluates sensitivity calibration data:

- **`TaskData`**: Contains `fsareflexshot` (Finder Sensitivity Assessment, modes 1 and 2, ~30 s alternating rounds) alongside `gridshot`, `spidershot`, `decisionmaker`, and Creator Studio tasks.
- **`SensData`** (42 rows): Stores `FOV`, `DPI`, `Hipfire {x, y}`, `ADS {x, y}`, an 8-sector `Values` vector (directional error/bias per octant) and `Weights` vector (sample weight per octant), plus `AnalysisWeight` and `Duration`.
- **`MetricsData`** (28 rows): Records per-flick kinematic error `m_FlickingError` (`-1.0` = undershoot, `0.0` = on-target, `+1.0` = overshoot), angular miss distance `m_Distance`, `m_TimeRange`, `m_SmoothnessValues`, `m_PlayerVelocities`, `m_BotVelocities`, and `m_PredictionValues`.
- **Task-specific analytics tables**: `CircleTrackData` (`OTR`, `avgTimeOn`, `avgTimeOff`, `maxTimeOn`, `maxTimeOff`), `StrafeTrackData`, `ReflexShotData`, `SpiderShotData`, `MicroShotData`, `MotionShotData`, and `DecisionShotData`.

### 3.2 Web-Researched Universal Sensitivity Finder Behavior

Publicly documented Aimlabs Universal Sensitivity Finder / Mouselabs behavior pairs dynamic sensitivity shifts across multiple aim mechanics (flicking, micro-adjustment, tracking, switching) with kinematic error tracking:

- Overshooting (`+1`) and high tracking jitter indicate excessive sensitivity and push probes slower.
- Undershooting (`-1`), slow target acquisition, and lagging behind moving targets indicate insufficient sensitivity and push probes faster.
- Confidence rises dynamically as trials across distinct aim mechanics converge on a consistent optimal sensitivity band, allowing users to either lock in an initial recommendation or continue refining for tighter convergence.

### 3.3 Clean-Room Two-Phase Finder Design (`aim_core::sens_finder`)

Our clean-room implementation models this workflow without requiring any user-specified round count:

1. **Automatic 4-Mode Rotation**: Cycles continuously across `[OneWallOneTarget, Microshot, Spheretrack, Switchtrack]` so dynamic flicking, precision micro-flicking, 3D continuous tracking, and moving multi-target switching all inform the posterior.
2. **Bayesian Log-Multiplier Grid (`GRID_N = 81`)**: Evaluates trial fitness and kinematic bias (`m_FlickingError` undershoot/overshoot ratio + angular error for clicking/switching; `OTR` + velocity `smoothness` for tracking) to update a normalized probability distribution over `[0.25x, 4.0x]` clamped to `[5.0, 160.0] cm/360°`.
3. **Two-Phase Confidence Gate**:
   - **Phase 1 (`Phase1Discovery`)**: Runs automatically across all 4 mode categories until `trials.len() >= 4` and `confidence_pct >= 90.0` (safety cap 12 rounds), then transitions to `Phase1Prompt`.
   - **User Decision (`Phase1Prompt`)**: User chooses **Apply & Stop** (`Complete`) or **Keep Tuning** (`Phase2Refinement`).
   - **Phase 2 (`Phase2Refinement`)**: Probes tight local candidates around the posterior mean until `confidence_pct` reaches `96.0–97.0%` (capped at `97.0%`, safety cap 20 total rounds), then transitions to `Complete`.

---

## 4. 18-Scenario Parameter Parity Table

Angular diameter is computed as `2 * atan(radius / nominal_distance_m)` in degrees. Provenance tags: **Local** (observed local `level.es3`/`Replay` dimensions), **Web** (public Aimlabs task spec), **Clean-Room** (bounds, steering rates, and scaled distances/radii authored in `aim_core`).

| # | Scenario | Slug | Cat | Count | Radius (m) | Nominal Dist (m) | Angular Diam | Z-Depth (m) | Arena Bounds `min -> max` (m) | Motion Profile | HP / Lifetime / Scoring | Provenance |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 1 | `Gridshot` | `gridshot` | Flick | 3 (3×3) | `0.38` | `10.0` | `4.35°` | `[-10.0, -10.0]` | `[-8,0,-13] -> [8,7,6]` | `Static` | 1 HP / none / +100 kill, -25 miss | Local + Web + Clean-Room |
| 2 | `Flick` | `flick` | Flick | 1 (anchor alt) | `0.35` | `10.0` | `4.01°` | `[-10.0, -10.0]` | `[-8,0,-13] -> [8,7,6]` | `Static` | 1 HP / none / +100 kill, -25 miss | Clean-Room baseline |
| 3 | `Microshot` | `microshot` | Flick | 1 (cluster) | `0.16` | `11.0` | `1.67°` | `[-11.0, -11.0]` | `[-8,0,-14] -> [8,7,6]` | `Static` | 1 HP / none / +100 kill, -25 miss | Web + Clean-Room |
| 4 | `Tracking` | `tracking` | Track | 1 | `0.40` | `10.5` | `4.36°` | `[-10.5, -10.5]` | `[-8,0,-14] -> [8,7,6]` | `Strafer` `[1.6, 3.6]` | Persistent / 1000/s hit, -200/s miss | Clean-Room baseline |
| 5 | `Sixshot` | `sixshot` | Flick | 6 | `0.12` | `20.5` | `0.67°` | `[-20.5, -20.5]` | `[-10,0,-24] -> [10,8,6]` | `Static` | 1 HP / none / +100 kill, -25 miss | Local (`rA Sixshot 20.6m`) + Web |
| 6 | `Spidershot` | `spidershot` | Flick | 1 (anchor alt) | `0.28` | `12.0` | `2.67°` | `[-12.0, -12.0]` | `[-9,0,-16] -> [9,7,6]` | `Static` | 1 HP / none / +100 kill, -25 miss | Local (`Klutch.bytes`) + Web |
| 7 | `OneWallOneTarget` | `1w1t` | Flick | 1 | `0.24` | `12.5` | `2.20°` | `[-12.5, -12.5]` | `[-9,0,-16] -> [9,7,6]` | `Strafer` `[1.8, 3.2]` | 1 HP / `2.2s` (-50) / +150 kill, -30 miss | Local (`VT 1w1t 12.4m`) + Clean-Room |
| 8 | `Controlstrafes` | `controlstrafes` | Track | 1 (Headshot) | `0.65` | `10.5` | `7.09°` body (`1.70°` head) | `[-10.5, -10.5]` | `[-8,0,-14] -> [8,7,6]` | `Strafer` `[1.4, 2.8]` | Persistent / `2.0x` HS / 1000/s hit | Local (`VT Controlstrafes 11.6m`) + Clean-Room |
| 9 | `SmoothPill` | `smooth_pill` | Track | 1 | `0.52` | `32.0` | `1.86°` | `[-32.0, -32.0]` | `[-14,0,-36] -> [14,10,6]` | `CircleTrack` (`rx=5.5, ry=1.4`) | Persistent / 1000/s hit, -200/s miss | Local (`Smooth Pill`, `Pulseshot 32.5m`) + Clean-Room |
| 10 | `Multiclick` | `multiclick` | Switch | 1 (Headshot) | `0.62` | `12.0` | `5.92°` body (`1.42°` head) | `[-12.0, -12.0]` | `[-9,0,-16] -> [9,7,6]` | `Strafer` `[2.0, 3.6]` (rev on hit) | 4 HP / `4.5s` (-50) / +50 hit, +150 kill, `2.0x` HS | Local (`bot.es3`) + Clean-Room |
| 11 | `TargetSwitch` | `target_switch` | Switch | 4 | `0.28` | `18.0` | `1.78°` | `[-20.0, -16.0]` | `[-10,0,-23] -> [10,8,6]` | `Static` | 3 HP / none / +40 hit, +150 kill, -20 miss | Local (`staticTS_v5 18.0m`) + Clean-Room |
| 12 | `Motionshot` | `motionshot` | Flick | 1 | `0.30` | `14.0` | `2.45°` | `[-16.5, -11.5]` | `[-10,0,-20] -> [10,8,6]` | `RandomPath` `[2.0, 3.8]` | 1 HP / none / +150 kill, -25 miss | Local (`MotionShotData`) + Web + Clean-Room |
| 13 | `Strafetrack` | `strafetrack` | Track | 1 | `0.34` | `14.0` | `2.78°` | `[-16.0, -12.0]` | `[-10,0,-19] -> [10,8,6]` | `RandomPath` `[3.2, 5.8]` | Persistent / 1000/s hit, -200/s miss | Local (`StrafeTrackData`) + Web + Clean-Room |
| 14 | `Spheretrack` | `spheretrack` | Track | 1 | `0.30` | `16.0` | `2.15°` | `[-19.5, -12.5]` | `[-11,0,-23] -> [11,9,6]` | `RandomPath` `[2.4, 4.4]` | Persistent / 1000/s hit, -200/s miss | Web + Clean-Room 3D pathing |
| 15 | `Speedtrack` | `speedtrack` | Track | 1 | `0.32` | `8.0` | `4.58°` | `[-9.5, -6.5]` | `[-8,0,-12] -> [8,7,6]` | `RandomPath` `[4.2, 7.2]` | Persistent / 1000/s hit, -200/s miss | Local (`Arenatrack 7.3m`) + Web + Clean-Room |
| 16 | `Switchtrack` | `switchtrack` | Switch | 3 | `0.24` | `22.0` | `1.25°` | `[-25.0, -19.0]` | `[-12,0,-28] -> [12,9,6]` | `RandomPath` `[2.2, 4.0]` | 3 HP / none / +40 hit, +150 kill, -20 miss | Local (`VT DotTS 20.7-22.7m`, `Omniswitch 23.5m`) + Web |
| 17 | `Headshot` | `headshot` | Flick | 2 (Headshot `hs=0.85`) | `0.55` | `15.8` | `0.81°` head (`0.224 m`) | `[-17.0, -14.5]` | `[-10,0,-20] -> [10,8,6]` | `Strafer` `[0.9, 1.8]` | 1 HP / none / +100 kill, `2.0x` HS, -25 miss | Local (`VT Adjustshot 15.8m`) + Web + Clean-Room |
| 18 | `Blinkshot` | `blinkshot` | Flick | 1 | `0.30` | `26.0` | `1.32°` | `[-31.0, -21.0]` | `[-14,0,-35] -> [14,10,6]` | `RandomPath` `[3.0, 5.2]` | 1 HP / `2.6s` (-50) / +160 kill, -25 miss | Local (`Peekshot 24.1-26.4m`) + Web + Clean-Room |
