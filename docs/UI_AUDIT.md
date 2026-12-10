# UI / UX Audit — Calibre (aimtrainer)

Date: 2026-12-09
Scope: everything drawn with egui — `crates/aim_app/src/menu.rs` (3.8k lines, all screens), `crates/aim_app/src/theme.rs` (tokens + widgets), `crates/aim_render/src/ui.rs` (egui overlay), plus the in-game crosshair in `crates/aim_render/src/renderer.rs` (`build_overlay_uniforms`, ~line 3080).
Method: code read. App was **not** run for this audit, so items marked *(likely)* should be confirmed with a screenshot at the sizes in §1.

Severity: **P0** = broken / wrong output, **P1** = clearly visible layout or UX problem, **P2** = polish / revamp.

---

## 1. Responsive layout & sizing

The app has no shared layout system. Every page computes its own breakpoints and column widths with magic numbers, in egui *points* (so they also shift with Windows display scaling).

| # | Sev | Where | Problem | Fix |
|---|-----|-------|---------|-----|
| L1 | P1 | `menu.rs` — 980 (top bar), 960 (HUD), 860 (hub, settings), 820 (programs), 780 (crosshair), 640 (margins) | Six different breakpoints. Between ~780 and ~980 pt pages disagree: the top bar is compact while some pages are still 2-column, others stacked. | One `Breakpoint` enum (`Compact < 720`, `Medium < 1100`, `Wide`) computed once per frame from `ctx.content_rect()` and passed down. Every page switches on it. |
| L2 | P1 | `app.rs:1489/1502` | No `with_min_inner_size`. Window can be shrunk to near-zero; pages clamp widths with `.max(260.0)` etc., so content overflows past the right edge instead of reflowing. | Set a min inner size (e.g. 960×600 logical). Keep the `.max()` guards but derive them from the breakpoint. |
| L3 | P1 | Fonts in `theme.rs` (38/28/22/18/14/12/11 px fixed) | Text does not scale with window size, only with OS DPI. 1366×768 @125% = 1093×614 pt → cramped; 4K @100% → tiny UI on a huge canvas, max content width capped at 1560 pt so large side gutters. | Add a **UI Scale** setting (0.75–1.5, default "Auto") applied with `ctx.set_zoom_factor`. Auto = clamp(content_height / 900, 0.85, 1.35). Persist in config. |
| L4 | P1 | `draw_active_hud` `menu.rs:1932-1940` | *(likely)* Meta/telemetry panel at `fixed_pos(14,12)` uses `left_slot` computed from `bar_w + 90`, but the scoreboard's real width is driven by 17 px label text ("Score … Accuracy: 85.2% (123/145) … Time: 23.4s / 60s" ≈ 500+ pt). At 1280–1600 wide, the two panels overlap/touch. | Measure the scoreboard (store its rect from `Area::show` response in memory) and place meta under or beside it based on actual size, or move telemetry to bottom-left. |
| L5 | P1 | HUD meta lines | Single wrapped line with 6–7 `|`-separated fields. Wraps unpredictably and reflows every frame as numbers change width (FPS, ms, MB). | Fixed-width monospace number formats (`{:>5.0}`), and a 2-column grid instead of pipe strings. |
| L6 | P1 | `draw_hub_page` quick-start cards `menu.rs:665-684` | Card widths come from `left_w` (outer column), but are laid out *inside* the hub; `set_min_height(155)` with variable-length purpose/goal text → uneven card heights in a row, buttons not bottom-aligned. | Compute card width from `ui.available_width()` at the call site; give cards equal height per row (measure tallest, or use fixed text line clamp) and pin the "Play" row to the bottom. |
| L7 | P1 | `metric_tile` `menu.rs:925` | `tile_w = (avail-10)/2 .max(90)` then sets min **and** max width. On narrow right column the `mono_lg` (24 px) value wraps to two lines ("Valorant 0.35"), tiles in the same row get different heights. | Let the grid size cells; use `mono_md` for long values; truncate with `Label::truncate()` + hover text. |
| L8 | P2 | `draw_programs_page` | Split mode only when `avail.x >= 820` but the inner function re-checks `total_w < 820` with a different width (after margins). Near 820 the outer takes the split path and the inner stacks → page with no scroll area *and* stacked content → bottom gets clipped. | Decide once (from L1 breakpoint) and pass `stacked` in. |
| L9 | P2 | `draw_ui` margins `menu.rs:313-314` | Margins jump 24→12 at one threshold; card inner margin always 20; gaps 12/14/16/18 used interchangeably. | Spacing scale in `theme.rs`: `SP_XS=4, SP_S=8, SP_M=12, SP_L=16, SP_XL=24`. Replace literals. |
| L10 | P2 | Modals (pause, round complete, playlist complete, countdown) | Width clamps differ (360/560/640/720); no dim backdrop, so the 3D arena shows through busy; result windows use egui's default title bar style, which doesn't match the cards. | One `modal()` helper: dim full-screen layer (`Area` + `rect_filled` black α≈160), centered card, title rendered as `headline_md` inside the frame, `title_bar(false)`. |
| L11 | P2 | Recent sessions / playlist results grids | Horizontal `ScrollArea` inside a card inside a vertical scroll; on narrow widths user gets a nested horizontal scrollbar. | Drop low-value columns at Compact breakpoint (e.g. TTK, FPS) instead of scrolling. |

## 2. Crosshair editor (P0 accuracy issues first)

| # | Sev | Problem | Fix |
|---|-----|---------|-----|
| C1 | **P0** | **Preview ≠ in-game size.** `draw_crosshair_preview` draws in egui *points*; the renderer draws `*_px` in *physical pixels* (`renderer.rs` ~3096, `cx = width*0.5`). At 150% Windows scaling the preview is 1.5× larger than what you get in game. | In the preview divide every px value by `ui.ctx().pixels_per_point()` (and by zoom factor once L3 lands). Add a "1:1 pixel accurate" note in the UI. |
| C2 | **P0** | **Outline mismatch.** Preview uses `thickness + 2.0` strokes for outline and `r + 1.0` for dot; renderer uses its own quad outline logic (`outline_op`, `pad = half_thick + 2.5`). They don't match exactly. | Expose `outline_thickness_px` in `CrosshairBuilderConfig` (serde default 1.0) and use the *same* value in both preview and `push_crosshair_arms`. Ideally share one geometry function returning rects/circles that both the preview and renderer consume. |
| C3 | P1 | Inner reticle silently replaces the base arms when `inner_length_px > 0` (both preview and renderer). Users editing "Crosshair Arms (L/T/G)" see no change. | Make it explicit: either remove "inner" (base arms *are* the inner lines) or add "Inner lines: [on/off]" and grey out the base controls. Recommended: rename to **Inner lines** (= base) and **Outer lines** with an enable toggle each; migrate old configs (if `inner_length_px>0`, copy into base). |
| C4 | P1 | All controls are `DragValue`s packed 3 per row with cryptic prefixes (`L:`, `T:`, `G:`, `Out:`, `ErrGap:`). Hard to use, no visual feedback of range. | Replace with labelled **sliders + numeric box** (see §5 spec). |
| C5 | P1 | Crosshair page also hosts target colors, metallic, healthbar, arena fog — "Reticle & Arena Cosmetics". Crosshair editing is mixed with unrelated settings. | Crosshair tab = crosshair only. Move target/arena/viewmodel to a new **Visuals** section in Settings. |
| C6 | P1 | Missing standard features: no presets, no color swatches, no T-style (hide top arm), no outline on/off separate from opacity, no dot opacity, no reset-crosshair-only, no import/export code. | Add (see §5). |
| C7 | P2 | Preview shows one flat orange disc. Can't judge contrast on the real backgrounds. | Background picker in preview: Arena (dark), Sky (light), Target (color from cosmetics), Checker; plus zoom 1×/2×/4× with nearest-style pixel grid at 4×. |
| C8 | P2 | Preview summary text `D:1 · L:6 · T:2 · G:3` overlays the bottom of the preview and only reports base arms. | Remove; sliders already show values. |
| C9 | P2 | Values are fractional (`speed 0.25`) but the renderer snaps to pixels → half-pixel thickness looks blurry/uneven. | Integer step for length/gap/thickness (allow 0.5 only for thickness if renderer supports it); round on load. |

## 3. Visual design / menu revamp

| # | Sev | Problem | Fix |
|---|-----|---------|-----|
| V1 | P1 | Only egui default fonts. Headings and body look generic; monospace (`label_sm`) used for every small label, which reads as debug output. | Bundle an OFL font pair via `include_bytes!` and `ctx.set_fonts` (e.g. **Inter** for UI, **JetBrains Mono** only for numbers). Labels → Inter caps with letter-spacing feel (`size 11, strong, ON_SURFACE_VARIANT`). |
| V2 | P1 | Small text sizes: chart labels 10 pt, badges 10.5 pt, `label_sm` 11 pt, `body_sm` 12 pt. Too small at 1080p from gaming distance. | Minimum 12 pt everywhere; captions 12, body 14–15, values 16+. |
| V3 | P1 | Top bar: brand + 4 tabs + "AI Sens" + 2 status pills + Quit in one row; wraps into 2–3 rows in compact mode. "AI Sens" duplicated in hero. Quit is a primary-level action placed prominently. | Left: logo + tabs (Play / Programs / Crosshair / Settings). Right: sens pill (click → Settings). Move "AI Sens Finder" into Play hub only, Quit into a small icon button or the pause/settings page. At Compact, collapse status pills. |
| V4 | P1 | HUD in-game shows engine telemetry (present mode, VRAM, RAM, conversion factor) at all times. Distracting during play. | Add **HUD options**: Minimal (score/acc/time) / Standard / Debug. Default Standard (no VRAM/RAM/present mode). |
| V5 | P2 | Hub hero art is a static hand-drawn painter sketch; "DAILY ROUTINE · 4 DRILLS" is a hard-coded string (should use `WARMUP_PACK.len()`). | Use `WARMUP_PACK.len()`; replace hero art with a subtle animated preview (targets fading in) or remove it at Compact. |
| V6 | P2 | Accuracy chart pads empty slots with fake 18% bars and labels them `R1…R7`. Looks like data. | Draw empty slots as outlined placeholders, no fill; label with scenario short name or session index; hover tooltip with score/acc. |
| V7 | P2 | No hover / press feedback on clickable scenario rows (Programs list uses a `Frame` + `interact`). No keyboard focus ring styling. | Hover fill `SURFACE_CONTAINER`, cursor `PointingHand`, focus stroke `SECONDARY`. |
| V8 | P2 | Programs: 34 scenarios, filter chips only, no search, no sort. | Search box (`TextEdit::singleline` with hint) + sort (Name / PB / Category). |
| V9 | P2 | Settings: plain `ui.label` keys with mixed jargon ("Max Queued Frames (1..=3)", "Conv:", "App Sens"), no tooltips, Viewmodel control duplicated in Crosshair page and Audio card. Duration edited in Programs **and** Settings. | Group into sections with headers (Sensitivity, ADS, Randomizer, Display/Performance, Audio, Visuals, HUD). Add `.on_hover_text` for each. Single home for each setting. |
| V10 | P2 | Arena "Flr/Wall/Fog" edits `*_tint[3]` (alpha channel used as brightness). Confusing labels and semantics. | Label as "Floor brightness / Wall brightness / Fog density" with sliders; full color pickers for tints. |
| V11 | P2 | Pause menu: window title "Paused (ESC to Resume)" + headline "Paused" duplicate; buttons same width but primary not visually separated. | Use modal helper (L10); "Resume" primary full-width, others secondary, Quit as text button. |
| V12 | P2 | Settings changes are applied live but there is no "saved" feedback, no per-section reset. | Toast "Saved" (fade-out label) after config write; "Reset section" text buttons. |

## 4. Minor bugs spotted while auditing

- `draw_settings_audio_timer_tab`: changing **FPS Limit** does not set `res.render_opts_changed` (other render options do). Works today because `app.rs:1370` reads it every frame, but config may not be persisted on that change — verify.
- Countdown overlay uses a hard-coded RGBA (`0x1A1B19, 230`) instead of a theme token.
- `theme.rs` has `ON_TERTIARY` `#[allow(dead_code)]` and duplicate near-identical surfaces (`SURFACE_DIM` vs `INVERSE_SURFACE`) — collapse during the token cleanup.

## 5. Crosshair editor spec (target state)

Layout (Wide): left 45% = sticky preview card; right 55% = scrollable controls in collapsible sections. Compact: preview on top (fixed 220 pt height), controls below.

Each numeric control = one row: `label (left) | Slider (fills) | DragValue box (56 pt) | ↺ reset icon`. Use `egui::Slider::new(..).show_value(false)` plus a separate `DragValue` sharing the same value so users can drag *or* type. Build this once as `theme::slider_row(ui, label, &mut f32, range, step, suffix, default)`.

Sections and controls:
1. **Presets** — chips: Default, Dot, Classic Cross, T-Shape, Circle-Dot, Tiny Pro. Buttons: *Copy code*, *Paste code* (serialize `CrosshairBuilderConfig` to compact base64 JSON via existing serde; clipboard via `ctx.copy_text` / paste event).
2. **Color** — swatches (white, green `#00FF00`, cyan, yellow, magenta, red) + custom RGBA picker; Opacity slider 0–1.
3. **Center dot** — toggle; size 1–10 px; opacity 0–1.
4. **Inner lines** — toggle; length 0–20; thickness 1–10; gap −5–20 (negative = overlap, if renderer supports; else 0–20); T-style toggle (hide top arm).
5. **Outer lines** — toggle; same sliders.
6. **Outline** — toggle; thickness 1–4; opacity 0–1.
7. **Circle** — toggle; radius 2–64; thickness 1–6.
8. **Dynamic** — bloom on miss/fire 0–24 (current `dynamic_error_gap_px`).
9. **Preview options** — background (Arena / Sky / Target / Checker), zoom (1×/2×/4×).
10. Footer: *Reset crosshair* (only crosshair fields).

New config fields need `#[serde(default)]` so existing user configs still load (pattern already used in `crates/aim_render/src/config.rs:86`). Renderer (`push_crosshair_arms`, circle quad) must implement the same new fields (T-style, outline thickness, dot opacity, circle thickness) so preview == game.

## 6. Acceptance checks

- Screenshots of Play, Programs, Crosshair, Settings, HUD, Pause, Round Complete at **1280×720, 1600×900, 1920×1080, 2560×1440, 3840×2160** and at Windows scaling 100% / 150%: no horizontal overflow, no clipped bottom content, no overlapping HUD panels, all text ≥ 12 pt effective.
- Crosshair: at 100% and 150% scaling, screenshot preview at 1× and in-game crosshair; pixel dimensions match within 1 px.
- Old `config` file from before the change loads without error and produces the same crosshair.
- Existing tests: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` (the headless egui test in `menu.rs` ~3520 and the multi-size test ~3704 must still pass; extend the size list with 1093×614 and 3840×2160).

---

## 7. Prompt for the implementing agent

```text
You are working in the Rust workspace at C:\Users\allen\123Code\aimtrainer (egui 0.37 + egui-wgpu +
winit, wgpu renderer). Read docs/UI_AUDIT.md first — it is the spec. All menu UI lives in
crates/aim_app/src/menu.rs, design tokens/widgets in crates/aim_app/src/theme.rs, crosshair config
in crates/aim_render/src/config.rs (CrosshairBuilderConfig), in-game crosshair drawing in
crates/aim_render/src/renderer.rs (build_overlay_uniforms / push_crosshair_arms, ~line 2897-3180).

Goal: revamp the menu UI so it adapts cleanly to every window size and DPI, looks polished, and
has a full slider-based crosshair editor whose preview matches the in-game crosshair pixel-for-pixel.

Do the work in this order, keeping the build green after each step
(cargo fmt --all; cargo clippy --workspace --all-targets -- -D warnings; cargo test --workspace):

1. Layout foundation (audit §1):
   - Add a Breakpoint enum (Compact <720pt, Medium <1100pt, Wide) computed once per frame in
     draw_ui and passed to every page; delete the per-page magic breakpoints (980/960/860/820/780/640).
   - Add spacing constants to theme.rs and replace literal add_space/gap/margin numbers.
   - Add a min window size in app.rs (with_min_inner_size, ~960x600 logical).
   - Add a persisted "UI Scale" setting (Auto + 0.75..1.5) applied via ctx.set_zoom_factor.
   - Fix the HUD overlap (L4/L5): position the telemetry panel from the scoreboard's measured rect,
     fixed-width number formatting, grid instead of "|" strings.
   - Fix hub card height/alignment (L6), metric tiles (L7), programs split decision (L8),
     nested horizontal scroll tables (L11).
   - Build one modal() helper (dim backdrop, centered themed card, no egui title bar) and use it for
     pause, countdown, round complete, playlist complete.

2. Visual revamp (audit §3):
   - Bundle OFL fonts (Inter for UI, JetBrains Mono for numbers) with include_bytes! + ctx.set_fonts;
     put the .ttf files and their OFL license under crates/aim_app/assets/fonts/.
   - Raise the type scale so nothing renders below 12pt; update theme.rs text helpers.
   - Simplify the top bar (logo + 4 tabs left, sens pill right; AI Sens Finder only on Play hub;
     Quit moved to a small icon/text button).
   - HUD modes Minimal/Standard/Debug (persisted); default Standard hides VRAM/RAM/present mode.
   - Programs: search box + sort; hover/press/focus states on scenario rows.
   - Settings: sectioned layout with tooltips, one home per setting (remove duplicated viewmodel and
     duration controls), saved-toast feedback, per-section reset.
   - Accuracy chart: no fake bars for missing data, tooltips; hero uses WARMUP_PACK.len().
   Keep the existing dark warm palette (theme.rs colors) unless contrast fails; it's the brand.

3. Crosshair editor (audit §2 and §5 — follow §5 exactly):
   - Add theme::slider_row(ui, label, value, range, step, suffix, default) = Slider (show_value
     false) + DragValue box + reset icon; use it for every numeric crosshair control.
   - Crosshair tab contains ONLY crosshair controls; move target/arena/viewmodel cosmetics to a
     Visuals section in Settings.
   - Add the new CrosshairBuilderConfig fields with #[serde(default...)] so old configs still load
     (outline_enabled, outline_thickness_px, dot_opacity, t_style, circle_thickness_px,
     inner/outer enable toggles). Resolve the confusing inner-vs-base arms (C3) with a config
     migration, not by breaking old files.
   - Implement every new field in BOTH the egui preview and renderer.rs so they match. Preferably
     extract one shared geometry function used by both.
   - Preview must convert physical px to points (divide by ctx.pixels_per_point()) so it is 1:1 with
     the game (C1). Add preview background (Arena/Sky/Target/Checker) and zoom (1x/2x/4x).
   - Presets chips and Copy/Paste crosshair code (serde JSON -> base64, clipboard through egui).
   - Integer steps for length/gap/thickness.

4. Tests and verification:
   - Extend the headless egui tests in menu.rs (~3520 and ~3704) to run all pages at
     640x480, 1093x614, 1280x720, 1920x1080, 2560x1440, 3840x2160 and at pixels_per_point 1.0
     and 1.5; assert no panic.
   - Add unit tests: config with only old crosshair fields deserializes and keeps its look;
     crosshair code round-trips; shared crosshair geometry gives the same rects for preview and
     renderer.
   - Build release and launch: target/release/aimtrainer.exe --monitor laptop --fps-limit 120.
     Take screenshots of each page at 1280x720 and 1920x1080 and check them against audit §6.
   - Update handoff.md with what changed and anything left undone.

Rules: no new crates except what is needed for base64 (check whether one is already in Cargo.lock
first). Keep changes inside the existing file structure; splitting menu.rs into
menu/{hub,programs,crosshair,settings,hud,modals}.rs is allowed and encouraged since it is 3.8k lines.
Do not change gameplay, scoring, sensitivity math, or input code. Do not commit unless asked.
```
