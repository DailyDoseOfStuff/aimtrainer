# A5 audit: UI screens and map visuals (read-only, cargo not run, app not launched)

All findings come from reading code. Visual judgements (bland, contrast) are not screenshot-checked.
Paths: `menu/` = `crates/aim_app/src/menu/`.

## 0. docs/UI_AUDIT.md is stale

It cites one `menu.rs` (now split into `menu/*.rs`) and 34 scenarios (now 40, `crates/aim_core/src/scenario.rs:167`).
Already done in code: `Breakpoint` (`menu/mod.rs:35`), spacing scale (`theme.rs:25`), bundled Inter + JetBrains Mono (`theme.rs:115`),
`modal()` (`menu/modals.rs:7`), `slider_row` (`theme.rs:250`), search and sort (`menu/programs.rs:39`), HUD modes (`menu/hud.rs:134,238`),
`WARMUP_PACK.len()` (`menu/hub.rs:47`), outlined empty chart slots (`menu/hub.rs:573`).

## A5a. Screens

### Global look
- Colours `theme.rs:4-23`: near-black olive-grey surfaces (#131412, #1A1B19, #212220, #262725), peach PRIMARY #FFB68E, periwinkle SECONDARY, light-blue TERTIARY, pink-tan secondary text #DDC1B3 and outline #A48C7F.
- Type `theme.rs:31-113`: 36 / 28 / 22 / 18 / 14.5 / 13 / 12 (Inter); mono 24 / 16 / 13. Ad hoc 13, 13.5, 72 elsewhere.
- Card `theme.rs:208`: fill LOWEST, 1px OUTLINE_VARIANT, radius 12, padding 16. Pill buttons radius 20, height 32 (`theme.rs:218-248`).
- Radii in menu/: 8, 10, 12, 16, 20 all in use.
- Page frame `menu/mod.rs:390-535`: top bar + central panel, max width 1560, breakpoints <720 / <1100.

### Screens and draw functions

| Screen | Draw fn | Layout |
|---|---|---|
| Top nav | `menu/mod.rs:537` | logo, tab pill group: Drills (separator) Free play, Programs, Crosshair, Settings; right: sens pill, Quit |
| Drills (default tab) | `menu/drills.rs:326`; card `:240` | header + game chips + profile pill, weapon combo, help text, playlist pills, two chip rows, 1-3 column card grid by category |
| Free play (hub) | `menu/hub.rs:11` | 66/34 split: hero warm-up card, 3 quick-start cards, recent table; right: calibration 2x2, crosshair preview, accuracy bars |
| Programs (map select) | `menu/programs.rs:9` | left list (34-36% width), right detail + playlist queue |
| Settings | `menu/settings.rs:109`, sections `:194`, footer `:332` | 200px side list (7 sections) + one card |
| Crosshair | `menu/crosshair.rs:196`; preview `:663` | preview card + controls with collapsing sections |
| Sens finder setup | `menu/sens_finder.rs:9` | one card: badge, title, paragraph, mode chips, grid, buttons |
| Sens finder round / phase 1 / summary | `menu/sens_finder.rs:94 / 156 / 222` | card with headline, confidence bar (`:282`), trials table (`:326`) |
| Countdown / Pause | `menu/modals.rs:43 / 104` | centred modal over dim backdrop |
| Round / playlist results | `menu/modals.rs:245 / 305`; details `:147` | modal |
| Drill results | `menu/drills.rs:660` | modal |
| HUD | `menu/hud.rs:5` (scoreboard `:40`, meta panel `:134+`); drill HUD `menu/drills.rs:614` | top-centre scoreboard; SENS / MODE / FRAME meta unless Minimal; ENGINE only in Debug |

### Map select in detail (`menu/programs.rs`)
- Title "Programs & Maps" (`:37`), search + sort combo (`:39-54`), chips All/Flick/Track/Switch (`:56-75`).
- Row (`:156-190`): category badge, "PB x%" or "UNPLAYED", name (18px), `"{dist}m dist · r={radius}m · {n}x"`. No image, colour, summary or movement cue. Selected = peach 1.5px border.
- Detail (`:218-263`): pills Dist / Radius / Depth [min,max] / motion enum / HP; name 28px; summary; "Purpose:" and "Goal:" pills; depth schematic; "Play Now" + "Add to Playlist".
- Only per-map visual: `draw_depth_schematic` (`:429-511`): top-down box, player dot, depth band, one target dot, monospace "TOP-DOWN ARENA BOUNDS: X[..] Z[..]m". **No thumbnails exist.**
- `PreviewBg` (`menu/crosshair.rs:6`) is the crosshair preview background picker, unrelated to maps.
- Hero art on Free play (`menu/hub.rs:439`) is one generic animated sketch.
- Starting a map: Programs tab, click row (`:188`, only selects), Play Now (`:249`) -> `UiAction::StartPlaylist` (`app.rs:1110`) -> countdown. No double-click or per-row play. Shortcut: Free play quick-start "Play" (`menu/hub.rs:196`), only 3 maps.
- Queue card (`:267-399`): 7 hardcoded `small_button` presets, chips with `<` `>` (no per-chip remove), duration, Start Playlist. Duration is edited only here.

### UX problems
1. Three overlapping entry points: Drills, Free play, Programs. Free play calls scenarios "Quick-start drills" (`menu/hub.rs:102`) while Drills is a separate tab. App opens on Drills (`menu/mod.rs:245`).
2. Naming drift: tab "Programs" (`menu/mod.rs:591`), title "Programs & Maps" (`programs.rs:37`), link "View all 40 scenarios" (`hub.rs:108`), "mode" in code/HUD (`hud.rs:218`).
3. "PB" / "UNPLAYED" / "BEST ACC" are wrong labels: computed from `recent_sessions`, max 20 entries, not persisted (`menu/mod.rs:25,315-328`; only non-test writer is round finish, `app.rs:1074`). Resets each launch. Used at `programs.rs:169`, `hub.rs:185`. PB is accuracy, not score.
4. Jargon in map rows: `r=0.30m · 4x` (`programs.rs:178`).
5. Raw enum names shown: "SourceStrafe", "CircleTrack", "RandomPath 3D" (`programs.rs:203-216`). Depth pill shows negative numbers (`programs.rs:224-229`).
6. Walls of text: purpose and goal sentences inside pills (`programs.rs:241-244`); Drills page stacks six control/text rows before the first card (`drills.rs:346-451`); finder setup paragraph (`sens_finder.rs:26-34`).
7. Schematic carries debug text (`programs.rs:491-510`) and looks near-identical for similar rooms.
8. No movement label or filter anywhere.
9. Two sens sources visible on Drills: top-bar pill = free-play sens (`menu/mod.rs:669`), page pill = game profile sens (`drills.rs:339`), can disagree.
10. Settings slider mislabel: "Floor/Wall brightness" slider edits grid tile density (`menu/settings.rs:825-855`; `arena.wgsl:56,70,84`).
11. Arena look is buried under Settings > "Video & display" (`settings.rs:246-262`); Crosshair settings section is only a link.
12. Small cryptic text: "30S" (`hub.rs:161`), chart labels cut to 4 chars (`hub.rs:544`), `Met:` `Op:` prefixes (`menu/settings.rs:775,814`).
13. Peach used for selection, buttons, Flick category, values and pink-tan for all secondary text: likely reason it reads muddy/flat (opinion, not screenshot-checked). Type helpers also bypassed (`menu/mod.rs:620`).

## A5b. Arena visuals

### What differs per map today: only room size
- `kind.arena_depth()` (`scenario.rs:571`) -> bounds (`app.rs:1867`) -> box mesh rebuilt (`renderer.rs:1478`, `arena.rs:59`). Drills force +/-30 x 10 x -34..8 (`app.rs:1868-1872`).
- Global for all maps: base colours and grid pattern hardcoded per surface in `shaders/arena.wgsl:52-103`; lighting `:105-108`; fog colour `:113`; `light_dir` (`renderer.rs:1489`); clear colour (`renderer.rs:1723`); tints from the single user `ArenaTargetCosmetics` (`config.rs:734`, `renderer.rs:1503-1505`); drill cover brushes reuse arena surfaces (`renderer.rs:1218`).
- No `VisualTheme` type. "Skins" are weapon skins only (`WeaponSkin`), not arena.
- Result: every map is the same dark blue-slate grid box.

### Knobs that exist
| Knob | Effect |
|---|---|
| `floor_tint.xyz` / `wall_tint.xyz` | multiply surface colour, clamp 0..2 (wall covers target + side + back + cover) |
| `floor_tint.w` / `wall_tint.w` | grid tile density (`max(w,0.1)`) |
| `sky_tint.xyz` | ceiling AND fog colour |
| `sky_tint.w` | fog scale; factor = clamp((dist-6)/48, 0, .35) x w |

Not adjustable: base colours (linear ~0.02-0.3), grid line width, axis lines, grid fade 14-56 m, light direction, clear colour, pattern.

### Giving each map identity
- Zero-shader route: `fn arena_theme(kind) -> floor/wall/sky` and multiply into the user's cosmetics where `cosmetics_override: Some(self.cosmetics)` is built (`app.rs:1894`). Keeps user tints working. Limit: tinting near-black bases gives subtle differences (max 2x).
- Stronger route: move base/grid colours (and pattern id) into uniforms. `FrameUniforms` is declared in 4 shaders (arena, healthbar, particle, target); appending fields at the END should only require editing arena.wgsl and the Rust struct (not tested).
- Keep walls dark and cool/neutral: default target is red (0.95,0.24,0.22), warm walls cut contrast.
- Map-select cards can be painter-drawn from the same theme colours + bounds; no image assets needed.

### Movement label
- No field or helper. Only grouping: `ScenarioCategory` Flick/Track/Switch (`scenario.rs:73,266`), shown by `category_badge` (`theme.rs:327`). `is_tracking()` (`:743`) is not movement.
- Source of truth: `rules().motion` (`MotionProfile`, `scenario.rs:2070`).
- **Ambiguity for the user:** "movement" = target movement (free-play scenarios; player is stationary) or player movement (drills: WASD via `Mover`, `drills/mod.rs:1259`, jump Overwatch only). Ask which; table below is target movement only.

Proposed classification (my thresholds, not from code): angular speed = mid-range speed / nominal distance. High >= 0.3 rad/s. Raw m/s misleads (SmoothPill is fast in m/s but 32 m away).

- **High (12):** Speedtrack .71, CloseFastStrafes .81, Bounce180 .53*, Popcorn .50*, GroundPlaza .48, AirAether .45, ChaosTrack .41 (dash 1.0), ValorantHeadPeek .36, Cs2AngleHold .36, Strafetrack .32, CloseOrbit (0.6-1.8 rad/s about the eye), Skyglider (cruise .2, boost .73)
- **Low (15):** Tracking .25, Multiclick .23, Motionshot .21, Spheretrack .21, 1w1t .20, Controlstrafes .20, Pasu .20, KinTS .19, VoxTargetSwitch .19, SmoothPill ~.18 (estimated), Centering .17, Blinkshot .16, Switchtrack .14, Headshot .09, SprayControl .05
- **Static (13, fold into "lower" if only two labels):** Gridshot, Flick, Microshot, Sixshot, Spidershot, TargetSwitch, WideWall, Pokeball, ReflexFlick, Decisionshot, Audiospatial, PinpointChain, HandCannon

\* Jumper values use launch velocity, so they overstate mean speed. Values are from default `rules()`; runtime overrides not checked.
Simplest implementation: a `ScenarioKind::movement()` match next to `category()` with a unit test that `Static` motion maps to Static.
