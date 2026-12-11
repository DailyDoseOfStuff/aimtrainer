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
