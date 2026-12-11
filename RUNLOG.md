# RUNLOG

## aim_core builder (Valorant + Overwatch drills)
- Steps committed in user's order: profiles + cm/360 (`profile.rs`, `profiles/*.json`); movement (`movement.rs`); drill engine + counter-strafe click + strafe tracking (`drills.rs`); history (`history.rs`); other 10 drills.
- Deviations from spec: `GameProfile.zoom` holds VAL zoom multiplier or OW relative zoom %; OW hero class picks the *bot* hitbox; recoil only in multi-tap (per spec "Recoil (multi-tap)"); overshoot is None for multi-tap (several targets make "approach direction" ambiguous); fixed fire interval 0.1 s hitscan / 0.45 s projectile (constants, not profile); bots do not shoot back in the duel drills; projectiles are drawn as tinted sphere TargetStates in `targets()`; tracking time-on-target counts only while fire is held.
- Errors hit: counter-strafe autopilot oscillated at x=0 (fixed: keep strafe direction from velocity); borrow of rng in spawn (local var); scratchpad was wiped mid-run (rewrote temp splice file).
- Verified: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` all clean.
