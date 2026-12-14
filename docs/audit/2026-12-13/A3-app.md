# Unit A3: bug audit of aim_app and aim_render (app side)

Method: static reading only. Nothing compiled, run or tested. Paths relative to `crates/`.
Coverage: app.rs, config.rs (persistence + validation), menu/{mod,modals,drills,settings}.rs, audio.rs, raw_input.rs read closely. crosshair.rs, hub.rs, programs.rs, sens_finder.rs, hud.rs, monitor.rs, pacing.rs, scripted.rs, renderer.rs read in parts. arena.rs grepped plus the `pts[..]` indexing read (fixed [_;4] array, no panic path found); memory.rs read (no issue found).

## HIGH

H1. Surface loss never recovers.
aim_app/src/app.rs:2062-2066 handles `SurfaceLost` with `renderer.resize(current w, h)`. aim_render/src/renderer.rs:2083-2085 returns early when size is unchanged. No other `surface.configure` is reachable for Lost (only 1999, 2088, 2120, 2244). Result: every later frame returns Lost, window frozen/black.
Fix: add `Renderer::reconfigure()` that configures unconditionally (recreate the surface if still lost).

H2. Ghost drill cover in later rounds.
app.rs:1897-1898 passes `world_brushes: None` when the list is empty. renderer.rs:2291-2294 updates only on `Some`, `brush_index_count` keeps its old value, renderer.rs:1749-1756 keeps drawing. After a cover drill, its boxes stay visible in free play, sens finder and no-cover drills, and they do not block shots.
Second defect: cache key is `(ptr, len)` (renderer.rs:1212). A new drill's Vec can reuse the freed address, so old geometry stays while hit tests use the new one.
Fix: call `renderer.set_world_brushes(&self.world_brushes)` in start_drill and end_drill (handles empty at renderer.rs:1265-1267 and resets the key).

H3. Applied sens-finder result is not saved.
app.rs:1266-1279 (Apply, FinishPhase1AndApply, Test Recommended) never call `save_user_prefs_if_configured`; sens_finder.rs sets no `*_changed` flag. UI says "Applied to Settings", value is lost on restart unless some other setting is changed first.
Fix: save at end of `apply_finder_recommendation`.

H4. Sens finder can overwrite the user's saved sens and round duration.
During a finder round `sens_cfg` is the trial value (app.rs:1240) and `duration_secs` the finder length (app.rs:1243). Pause > Settings: Video, HUD, Audio stay editable (settings.rs:248, 289, 299). Any edit saves (app.rs:1984-1986 -> 845-858). Only drills are protected (`drill_saved`).
Fix: when `finder_session` is Some, persist `finder.base_sens_cfg` (unless applied) and `saved_normal_duration_secs`.

H5. Sens pill escapes a paused run / finder screens without cleanup.
menu/mod.rs:681-685 sets phase MainMenu directly; not gated by `can_switch_tabs`; top bar is drawn in pause-Settings and all finder phases. app.rs:1621-1624 ends only drills. Finder session stays alive: trial sens stays active, sensitivity + Reset All stay locked, finder duration stays in scenario_cfg. Starting a drill then snapshots the trial sens as "user sens" (app.rs:881-887).
Fix: make the pill emit a UiAction that runs the BackToMainMenu cleanup (then select the Settings tab).

H6. Crosshair code can brick startup.
aim_render/src/config.rs:223 takes `color` unchecked (all other fields are clamped). A pasted code (menu/crosshair.rs:219-224, 312-315) with a channel >1 or <0 is applied and autosaved. Next launch: config.rs:1692 `validate_color` errors, main.rs exits 1. Same class: any out-of-range value in user_config.json (dpi 0, unknown game, duration <= 0) at config.rs:1494-1574 is fatal every launch, message only on stderr.
Fix: clamp color in the deserializer; for values that came from prefs, fall back to defaults instead of erroring.

H7. Prefs can be wiped silently.
config.rs:269 plain `fs::write` (not atomic), called every frame while a value is dragged (app.rs:1984-1986). config.rs:273-277 turns any read/parse error into `None`: defaults load, next change overwrites the file. No backup, no warning. One unknown enum value (newer build's weapon/skin) is enough.
Fix: reuse `write_atomic` (aim_core/src/profile.rs:607, make it pub); copy unparsable file to `.bak` as history.rs:66-90 does; debounce save to drag release.

## MEDIUM

M1. Audio dies for the session after default-device change/unplug. audio.rs:658-684 breaks the WASAPI loop, returns true; `worker` stays Some, so audio.rs:237 never restarts it (only Disable then Enable works). Fix: on error, re-init in the worker loop.
M2. 100% CPU while minimized/occluded. ControlFlow::Poll (app.rs:141) + request_redraw every about_to_wait (app.rs:2342-2348) + frame limiter only in the Ok branch (app.rs:1997-2003). Fix: sleep or ControlFlow::Wait on SurfaceOccluded.
M3. Sens/ADS/randomizer edits made in pause-Settings during a drill are thrown away (restored by end_drill app.rs:921-926, or overwritten by Restart app.rs:902) and not saved. Controls are enabled (settings.rs:381 gates only on finder). Game preset combo also shows the user's game, not the drill's. Fix: disable the Sensitivity section while a drill runs.
M4. "Reset All Defaults" does nothing during a drill: app.rs:1139-1141 returns; button disabled only for finder (settings.rs:356-360).
M5. "Back" on the Settings tab does nothing: settings.rs:352-355 -> app.rs:1129-1137 sets MainMenu while `nav_tab` stays Settings. Fix: hide it when not from pause (or switch nav_tab).
M6. Drill profile edits (Settings > Game profiles) are not autosaved, unlike every other setting; lost on quit unless "Save profiles" is clicked (drills.rs, draw_profiles_card).
M7. Changing the OW weapon can destroy a broken Valorant profile file: set_weapon (drills.rs:125) calls save_profiles (drills.rs:158), which writes both. load_or_default (profile.rs:567) keeps no backup.

## LOW

L1. Esc ignored on RoundComplete / PlaylistComplete (app.rs:427), though Controls says "Esc: Pause, or back out of a menu".
L2. `--export-replay/--export-perf`: buffers never cleared between sessions (app.rs:773-803 vs 456, 540); shot events use `run_start_instant` time that restarts each round, mouse deltas use QPC time. Replay timeline is inconsistent.
L3. `--telemetry-json` written at exit after Back to Main Menu reflects the reset (empty) engine (app.rs:1222, 1100).
L4. Failed prefs save gives no message (app.rs:868-870).
L5. H hand swap is not persisted (app.rs:2306-2310).
L6. "Reset All Defaults" leaves the recoil weapon pick unchanged (menu/mod.rs:777-801).
L7. Raw-input ring (2048) drops events silently on a long hitch (raw_input.rs:402); a dropped LeftUp leaves fire held.
L8. WM_INPUT returns without DefWindowProcW (raw_input.rs:505-507); Win32 docs require it when wParam is RIM_INPUT so the system can clean up.
L9. Quit of raw-input thread posts WM_QUIT with PostMessageW (raw_input.rs:332), which Win32 docs advise against; a failed post would hang the join. Init timeout path also joins a thread that may already be in its message loop (raw_input.rs:258-260).
L10. CSV export overwrites the same file name each time, in the CWD unless --telemetry-json is set (app.rs:1559-1567).
L11. `--config` silently turns off prefs load and save (config.rs:1419-1424).
L12. Raw capture takes over winit's mouse registration (winit registers at startup; raw_input.rs:343-356 replaces then removes it), so the DeviceEvent fallback (app.rs:2213-2225) is dead after the first capture cycle. Only matters if a later registration fails.

## Things to change

Confusing flows
- "Play", "Play Now", "Launch Warm-up", "Test Recommended" overwrite the user's built queue (hub.rs:66, 197; programs.rs:250; app.rs:1290).
- Settings reachable as nav tab and as a pause phase with different Back behaviour.
- Recent sessions / "BEST ACC" are memory only; reset every launch (drills persist history, scenarios do not).
- Drill profiles need an explicit Save; everything else autosaves.

Dead / unused
- `AppPhase::Settings { from_pause: false }` never constructed in production (only OpenSettings{true}).
- audio.rs:85 `decode_wav_mono_f32` (tests only); Reload/MbsBad/MbsOkay/MbsGood cues; app.rs:87 `build_miss_hit_effect` (test only).
- `FrameEffects.impulses` always `&[]`, `shot_vision` always None.

Duplicated
- Hit feedback: app.rs:491-511 vs 1722-1740.
- "Load finder trial" block x3: app.rs:1240-1245, 1249-1253, 1259-1263.
- Miss effect: app.rs:603-611 vs 956-962.
- Track/Click weapon name: app.rs:1502, 1548.
- CrosshairStyle from builder: app.rs:263, 1838.
- write_telemetry_json / write_bytes_with_parent: app.rs:2352-2373.
- Quit button twice: menu/mod.rs:650-661, 692-702.

Skills loaded: ponytail:ponytail (full), caveman:caveman (full), both via Skill tool.
