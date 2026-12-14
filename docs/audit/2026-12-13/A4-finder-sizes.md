# A4: sensitivity finder map and target sizes

## Finder (`crates/aim_core/src/sens_finder.rs`)
- Modes, both phases, fixed rotation: 1w1t, Microshot, Spheretrack, Switchtrack (`:18-23`, `:180`). All small-angle.
- Round 12 s (8-30), Phase 1 needs >=4 trials and conf >=90 or 12 trials (`:278-284`); Phase 2 conf >=96 or 20 (`:295-299`).
- Posterior `:314-474`; multiplier bounds 0.25-4.0, 5-160 cm/360 (`:9-12`, `:1046`).
- Metrics: accuracy, kills/s, angular error, over/undershoot, tracking OTR, smoothness, kinematic insights (`:913-1028`).
- No per-game logic at all. Game only enters through the base sens config.

## Target angular diameter (2*atan(r/d)), scenarios, smallest first
Radii and depths: `scenario.rs:571-733` (`arena_depth`), `:762-1892` (`rules`).

| mode | r (m) | d (m) | deg | motion |
|---|---|---|---|---|
| sixshot | 0.12 | 20.5 | 0.67 | static |
| pinpoint_chain | 0.085 | 14 | 0.70 | static |
| wide_wall | 0.16 | 18 | 1.02 | static |
| switchtrack | 0.24 | 22 | 1.25 | random path |
| blinkshot | 0.30 | 26 | 1.32 | random path |
| pasu | 0.19 | 15 | 1.45 | random path |
| kin_ts | 0.26 | 18 | 1.66 | random path |
| microshot | 0.16 | 11 | 1.67 | static |
| target_switch | 0.28 | 18 | 1.78 | static |
| smooth_pill | 0.52 | 32 | 1.86 | circle |
| pokeball / popcorn | 0.24 | 14 | 1.96 | static / jumper |
| centering / vox_ts | 0.28 | 16 | 2.01 | strafer |
| spheretrack | 0.30 | 16 | 2.15 | random path |
| 1w1t | 0.24 | 12.5 | 2.20 | strafer |
| hand_cannon | 0.24 | 12 | 2.29 | static |
| bounce180 | 0.25 | 12 | 2.39 | jumper |
| motionshot | 0.30 | 14 | 2.46 | random path |
| reflex_flick | 0.26 | 12 | 2.48 | static |
| spidershot | 0.28 | 12 | 2.67 | static |
| strafetrack | 0.34 | 14 | 2.78 | random path |
| skyglider | 0.34 | 13 | 3.00 | glider |
| audiospatial | 0.32 | 12 | 3.06 | static |
| air_aether | 0.34 | 12 | 3.25 | strafe |
| chaos_track / ground_plaza | 0.32 | 11 | 3.33 | chaos / strafe |
| spray_control | 0.40 | 12 | 3.82 | strafer |
| decisionshot | 0.34 | 10 | 3.89 | static |
| headshot | 0.55 | 15.8 | 3.99 | strafer |
| flick | 0.35 | 10 | 4.01 | static |
| cs2_angle_hold / valorant_head_peek | 0.55 | 15 | 4.20 | strafe |
| close_fast_strafes | 0.30 | 8 | 4.30 | strafe |
| gridshot | 0.38 | 10 | 4.35 | static |
| tracking | 0.40 | 10.5 | 4.36 | strafer |
| speedtrack | 0.32 | 8 | 4.58 | random path |
| multiclick | 0.62 | 12 | 5.92 | strafer |
| controlstrafes | 0.65 | 10.5 | 7.08 | strafer |
| close_orbit | 0.30 | 4 | 8.58 | whirl |

Drill bots use per-game hitboxes (`profile.rs:78`, `profiles/*.json`). Smallest drill head: Valorant at 20 m = 0.74 deg; Overwatch flanker at 50 m = 0.32 deg. Overwatch hitbox values are unverified placeholders.
