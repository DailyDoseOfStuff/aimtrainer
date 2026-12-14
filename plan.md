# Plan: Valorant and Overwatch aim trainer pass

> T1-T14 are built. For T15-T23 follow [BUILD_SPEC.md](BUILD_SPEC.md); it replaces the Phase 5-6 text below.

Date: 2026-12-13. Base: `work/integration` (all feature branches already in `origin/main` at 621b5b7, plus competitor research).

Read first: [docs/research/competitive-aim-trainers.md](docs/research/competitive-aim-trainers.md) and `docs/audit/2026-12-13/` (A1 build, A2 core bugs, A3 app bugs, A4 finder and sizes, A5 UI). Finding IDs below point at those files.

## Rules for the builder

- Work only on branch `work/integration`. **Never push. Never touch `main`.** No branch switching, no rebase, no `git stash`.
- Do not run any setup or onboarding step. Do not ask questions: pick the simplest option that satisfies the task and write the choice in `HANDOFF.md`.
- One commit per task, message `<area>: <what> (plan T<n>)`.
- Before every commit all three must pass:
  - `cargo fmt --all -- --check`
  - `cargo clippy --workspace --all-targets -- -D warnings`
  - `cargo test --workspace -- --skip raw_input_manager_disabled`
- **Bug tasks:** first write a failing regression test. If it cannot be made to fail, mark the finding "not reproduced" in `HANDOFF.md` and skip it. Do not change code for it.
- Append to `HANDOFF.md` under "Errors and fixes": every error you hit and how you fixed it.
- Original content only. Do not copy maps, names, art or assets from Valorant, Overwatch or any trainer. Use the games only for the kind of movement and distances.
- No new dependencies unless a task cannot be done without one.

## Order

Do the phases in order. Phase 1 must land before anything adds a new setting or profile field.

## Phase 1: stop data loss and launch failures

- **T1** Lenient preference loading: one bad enum or field falls back to its default, the rest are kept (A2 h, `aim_app/src/config.rs:276`).
- **T2** Atomic preference writes with a `.bak`; a parse error must not be followed by a save that wipes the file (A3, `config.rs:269`). Reuse `write_atomic` from `aim_core/src/profile.rs`.
- **T3** A bad crosshair colour or out-of-range preference value is clamped or defaulted, never fatal at launch (A3, `aim_render/src/config.rs:223`).
- **T4** Profile layering: do not save `peek` / `ow` blocks that equal the built-in data, so later built-in updates reach users (A2 a). Also validate `weapon` without `ow` (A2 b), save only the edited profile (A2 c), and reject `brawl_bots` > 4 (A2 d).
- **T5** Fix the clippy lint at `aim_render/src/renderer.rs:4481`, then re-run clippy and fix anything it was hiding.

## Phase 2: remaining bugs

- **T6** All other HIGH and MED items in A3: frozen screen after surface loss, stale cover boxes after a drill, finder Apply not saved, trial sensitivity saved as the user's, top-bar pill leaving a live finder session, audio dead after device change, busy loop when minimized, settings edits discarded during drills, dead "Back" button, drill profile edits lost.
- **T7** All HIGH, MED and LOW items in A2 not covered above, starting with `drills/overwatch.rs:686`, `drills/peeks.rs:364`, `weapon.rs:311`, `scenario.rs:4858`.
- **T8** LOW items in A3 that are a few lines each.

## Phase 3: two categories, Precision and Movement

Every map and drill carries exactly one of two labels:

- **Precision** (Valorant / CS style): small targets, little target movement, peeking and holding angles.
- **Movement** (Overwatch style): open arenas, fast and wide movement, arcs, vertical, 180 and 360 turns.

- **T9** Add `ScenarioKind::category_group()` (name it to fit the code) and the same for drills, with a test that every entry has one. Starting assignment:
  - Movement: Speedtrack, CloseFastStrafes, Bounce180, Popcorn, GroundPlaza, AirAether, ChaosTrack, Strafetrack, CloseOrbit, Skyglider, all Overwatch drills.
  - Precision: every other scenario, ValorantHeadPeek, Cs2AngleHold, all Valorant drills.
  - General drills follow the selected profile.
- **T10** Player movement in scenarios: WASD, jump and crouch, reusing the drill movement code (`drills/mod.rs`, `Mover`, `app.rs` key handling). **Crouch does not exist yet**: add it (Ctrl and C, lowers eye height, slows movement) and make it work in drills too. Movement is on only for maps that need it; static click maps stay stationary.
- **T11** New Precision maps, with cover geometry to peek around, playable with WASD and crouch: angle peek, jiggle peek, crouch peek, counter-strafe tap (shots while moving are inaccurate), head-level angle hold, far micro wall.
- **T12** New Movement maps in large open arenas: vertical arc flyer, 360 orbit tracking, dash and blink target (short bursts several times base speed), 180 turn-around flick (targets spawn behind the player), wall-rider arcs, close-range spin tracking.

Every new map needs: scenario rules, arena depth, category, stats that perfect play can actually reach (check with the existing autopilot), and a test.

## Phase 4: target sizes

- **T13** Specify target size as angular diameter in degrees and derive the radius from depth at spawn (research §5.1-5.2).
  - Three click tiers: about **1.0°**, **0.64°**, **0.4-0.5°**. Hard floor **0.3°**.
  - Microshot's default drops from 1.67° to the 0.64° tier. Add a tier selector on the map screen.
  - Vary size within a run by randomising spawn depth over a band.
  - Gridshot stays in 1.3-1.7°. Sixshot and PinpointChain use the 0.4-0.5° tier.
  - Tracking maps keep their size unless above 5°; reduce those to 3-4°.
  - A test asserts no scenario target is below 0.3° and that the far-micro map reaches at most 0.5°.

## Phase 5: sensitivity finder, per game

- **T14** Fix the two probe-backed bugs before anything else (A2): confidence ignores how consistent the data is (`sens_finder.rs:344`, a random player reaches 96%), and the search jumps to the grid edges in rounds 2-4 (`:558`). Tests: a random player must stay below the Phase 1 threshold; no probe moves more than a fixed step from the current estimate.
  Also the perfect-tracking bias (`:997`), the delta text (`:735`) and `sens_x` (`sensitivity.rs:654`).
- **T15** Separate finder profile and saved result per game.

  | | Valorant | Overwatch |
  |---|---|---|
  | Prior cm/360 (range) | 60 (35-90) | 35 (20-60), wider variance |
  | Micro flicks 0.5-1.2°, 2-15° away | 45% | 15% |
  | Medium/wide flicks | 25% (15-60°) | 25% (40-120°) |
  | Tracking | 20%, slow horizontal strafes | 30%, fast, with vertical |
  | 90-180° turns | 10% | 20%, scored on time-to-acquire and under-rotation |
  | Close spin tracking | none | 10% |

  These mixes are design choices, not published data; keep them in one data table.
- **T16** Normalise fitness per mode so mode difficulty is not mistaken for sensitivity effect. Ask once for usable mousepad width and penalise sensitivities whose 180° does not fit.

## Phase 6: UI

Goal: clean, minimal, professional, and obvious on first launch. Research §5 and A5 have the detail.

- **T17** Theme: near-black neutral base, two surface greys, **one** accent, semantic colour only for good/bad and difficulty, 3-4 text sizes, one corner radius, consistent padding.
- **T18** Navigation: top level is **Play, Sens Finder, Progress, Settings**. Merge Drills, Free play and Programs into Play. Crosshair moves inside Settings. Never drop saved playlists or settings.
- **T19** Play (map select): two big category tabs, **Precision** and **Movement**; search box; chips for skill (click, track, switch) and game. A grid of cards, one per map, each with a painter-drawn preview from that map's own theme colours and layout (no image files), name, one-line plain description, category label, skill colour and best score. One click opens details; a Play button is on the card. No radius, depth or enum names on cards.
- **T20** Per-map visuals: give each map (or family) its own floor, wall and sky colours and grid style, moving base colours into shader uniforms so the difference is clearly visible. Keep targets high-contrast; keep walls dark and cool. User tint settings still apply on top.
- **T21** Persist best score and history per map so "PB" is true (A5 finding 3).
- **T22** Plain language: no raw enum names, no "r=0.30m", no negative depths, no paragraphs inside pills. Fix the mislabelled brightness slider (A5 finding 10).
- **T23** HUD shows only timer and score during a run. Results show score vs best, accuracy, one skill stat, a sparkline and one sentence of insight; details behind an expander.

## Done when

- The three checks above pass, plus the e2e suite (`cargo test` in `e2e`, 138 tests today; update expectations only where this plan changes behaviour).
- `cargo build --release --workspace` succeeds and `launch.bat` starts the app.
- `HANDOFF.md` lists, per task: done, not reproduced, or not done with the reason.
