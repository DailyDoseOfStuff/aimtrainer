# Clean-Room Provenance & Architectural Separation

This repository (`aimtrainer`) is a clean-room Rust implementation (`aim_core`, `aim_render`, `aim_app`) of a low-latency 3D first-person aim trainer.

## 1. Inspected Local Artifacts vs. Absent Binaries

During M3.5 investigation (`rea` CLI v6.7.0 + read-only data inspection):

- **Observed Local Aim Lab Runtime & Data Artifacts**:
  - `C:\Program Files (x86)\Steam\steamapps\common\Aim Lab\sqlite3.dll` (inspected metadata/PE resources via `rea`).
  - `C:\Users\allen\AppData\LocalLow\Statespace\aimlab_tb\`:
    - User settings schemas (`WindowsPlayer_PlayerSettingsData.json`) informing sensitivity X/Y, DPI, H/V FOV parity (`103.0°` horizontal 16:9 -> `70.5328°` vertical), ADS/zoom focal-length scaling, sensitivity randomizer bounds/interval, crosshair builder parameters, target/arena cosmetics, and low-latency render toggles (`maxQueuedFrames`, `fPSLimit`, `postProcessingFX`).
    - Creator Studio scenario & bot JSON specs (`CreatorStudio\Levels\*\level.es3`, `Bots\*\bot.es3`) informing `Sphere` and `Headshot` bot archetypes, `GridSpawner`, `AreaSpawner`, `OnDeathRespawn`, `LifeTimeDespawn`, `Strafer`/`CircleTrack` movement primitives, and scenario presets (`gridshot`, `sixshot`, `spidershot`, `1w1t`, `smooth_pill`, `multiclick`, `target_switch`).
    - Task replays & local SQLite records (`Replay\*.json`, `LocalDB\Klutch.bytes`) informing scorecard fields (`kill_total`, `headshots`, `bodyshots`, `time_per_kill_ms`, `kills_per_sec`), 8-direction sector accuracy/RT/miss buckets (`acc_b0..7`, `rt_b0..7`, `miss_sectors`), `FlickError` undershoot/on-target/overshoot analysis, and tracking metrics (`otr`, `avg_time_on_ms`, `avg_time_off_ms`, `max_time_on_ms`, `max_time_off_ms`, `smoothness`).
- **Absent Binaries**:
  - `AimLab_tb.exe`, `GameAssembly.dll`, and `global-metadata.dat` were not present on the machine.
  - KovaaK's Aim Trainer (`FPSAimTrainer.exe`) was not installed on the machine.

## 2. Clean-Room Implementation Scope

All code in `crates/aim_core`, `crates/aim_render`, and `crates/aim_app` was authored from scratch in Rust and WGSL:
- Sensitivity conversion math (`APP_YAW_DEG_PER_COUNT = 0.022`, `AIMLAB_YAW_DEG_PER_COUNT = 0.05`, focal-length tangent ratio `tan(zoom/2) / tan(hip/2)`, Box-Muller Gaussian randomizer).
- Analytical ray-sphere, ray-AABB, and ray-capsule hit detection (`aim_core::hit`) and `Controlstrafes` (clean-room preset inspired by KovaaK's `"Amare Controlstrafe"`).
- Device-local `wgpu` compute/render pipelines (`arena.wgsl`, `target.wgsl`, `sim_compute.wgsl`, `particle.wgsl`, `healthbar.wgsl`, `overlay.wgsl`, `post_fx.wgsl`) with zero hot-path GPU readbacks.
- Synthesized `winmm` `waveOut` audio mixer (`crates/aim_app/src/audio.rs`) with lock-free cue publishing and headless safety.
