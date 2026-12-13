# Shrink the micro targets, split the finder

The app's "micro" targets are the size of other trainers' *normal* targets, and its sensitivity finder treats every game as the same problem. Measured from KovaaK's own scenario files, a mainstream far-micro wall scenario ("1 Wall 6 Targets Micro Small") puts targets at about **0.64° angular diameter**, while the app's standard Microshot target is **1.67°**, about the size of Aimlabs' *Gridshot* (1.3–1.7°). The fix is a ladder of roughly 1.0° / 0.64° / 0.4–0.5°, with a floor near 0.3° (about 4 px at 1080p and 103° FOV). On sensitivity, the market has moved from one-off test runs to passive, error-direction scoring: Aimlabs' finder counts over- and underflicks and tracking speed-match across up to 100 sessions. The best lab evidence (NVIDIA) finds a broad optimum of 20–80 cm/360, with small far targets pulling toward lower sens and large near ones toward higher. That maps directly onto per-game priors: Valorant pros sit near 60 cm/360, Overwatch pros roughly 24–45 cm/360 in a small, dated, unverified sample. For the UI, the lesson from Aimlabs 2.0's poorly received redesign is restraint: a small top level, always-visible search, colour-coded skill chips and a short results screen with advanced charts behind an expander. On movement labels, no product ships an explicit "low/high movement" badge, but benchmark vocabulary (Static/Precise vs Dynamic/Reactive/Evasive) already encodes it. A movement tag would therefore set the app apart, not copy anyone. The numbered recommendations at the end tie each of these to `profile.rs`, `scenario.rs` and `sens_finder.rs`.

Scope note: the app's current values below (radii, depths, FOVs, finder design) come from the brief describing commit 621b5b7 of `DailyDoseOfStuff/aimtrainer`, not from research. Everything else cites a source. Lines marked **Judgment:** are the researchers' or this report's opinion, not sourced fact. All research was gathered November–December 2026.

## 1. Clean UI means fewer entry points, visible search, and optional depth

### Every current trainer opens on "what do I play next"

Home screens across the field are built around a next action rather than a catalogue. Aiming.pro's 2024 redesign uses a **card-based dashboard** with quick access to Benchmarks, Weekly Challenges and Browse Drills. A separate Aim Coach page carries a training-goal dropdown, daily workouts with timing, rank progress, a weekly calendar, "What's Next?" suggestions and a speed/precision/tracking skill chart. The stated aim was "more intuitive and engaging" ([Aiming.pro](https://aiming.pro/new-user-interface)). Aimlabs 2.0, shipped as a surprise replacement on 3 September 2026, added a **"For You" page** with recommendations from your latest task plus focused weakness training ([SteamDB, Aimlabs 2.0 Results Screen](https://steamdb.info/patchnotes/25352985/)). Its patch notes promised a "cleaner, streamlined" UI with themes and personalisation ([SteamDB 2.0 notes](https://steamdb.info/patchnotes/25111841/)).

3D Aim Trainer splits into Quick Play, a 130+-level "Fundamental Aim Academy", an assessment, per-skill routines, a Sensitivity Finder and a profile ([Steam](https://store.steampowered.com/app/1600530/3D_Aim_Trainer)). Aimbeast is organised around scenarios, three-scenario weekly challenges, ranked playlists (clicking, tracking, switching; Bronze to Grandmaster), routines and per-scenario leaderboards ([Steam](https://store.steampowered.com/app/1100990/Aimbeast/)).

**Judgment:** the common denominator is 3–5 top-level entries (Play/Browse, Benchmarks or Ranked, a daily or weekly challenge, Routines/Playlists, Progress), with one prominent card answering "what now?". No source confirmed whether Aimlabs 2.0 uses a sidebar or top tabs, and no primary source describes KovaaK's current menu hierarchy.

### The loudest recent lesson is a redesign that went wrong

The founder described Aimlabs 2.0 as meant to feel **"novel, but familiar"** ([GamesBeat](https://gamesbeat.com/state-space-labs-launches-aimlabs-2-0-with-multiplayer-modes-and-overhauled-user-experience-exclusive/)). The reception says it missed. An aggregated Steam-review summary shows the app at **48% positive**. The top complaint is the 2.0 UI redesign, called "scattered and cluttered, and harder to navigate than before" (about 20 mentions). About 11 mentions say favourites, playlists, settings and tasks were wiped, and about 9 say settings are hard to find. Paywall and upsell complaints (about 22 and 12) and crashes or lag follow. Even so, about 12 mentions still call the interface "intuitive and clean" ([Vaporlens](https://vaporlens.app/app/714010/aimlabs)). **These counts come from a third-party AI summary site and are approximate.**

Before the redesign, users complained that adding tasks to a playlist meant browsing categories "with no regular search bar", and the Aimlabs team replied that the redesign would add search ([r/aimlab, Feb 2025](https://axebps-redlib.hf.space/r/aimlab/comments/1itw6al/user_experience_is_kinda_garbage)). The same community praised analysis features precisely because they were optional ([r/aimlab, Jan 2025](https://axebps-redlib.hf.space/r/aimlab/comments/1ia8v7t/ui_design/ma4jz9m/?context=3)). For comparison, the smaller, customisation-first trainers rate well: Aimbeast is **93% positive of 1,381** reviews and markets that "everything in the game is easily customizable" ([Steam](https://store.steampowered.com/app/1100990/Aimbeast/)); 3D Aim Trainer is **85% of 1,996** ([Steam](https://store.steampowered.com/app/1600530/3D_Aim_Trainer)).

### Select screens: search, aim-type filters, difficulty colour, favourites, thumbnails

KovaaK's 3.3.0 added a playlist browser that searches by **name, author and aim type**, with playlist pages showing a scenario breakdown by type and total time. It also colours the difficulty indicator **from red to green** ([SteamDB, KovaaK's 3.3.0](https://steamdb.info/patchnotes/12218293)). Users wanted more than that: a third-party "Kovaak's Plus" companion app exists to add **tags, notes, favourites and thumbnails**, hover previews, auto-tagging by aim type and difficulty, and per-scenario settings presets ([GitHub, kovaaks-plus](https://github.com/Izunalol/kovaaks-plus)). The gap is inferred from the features; the README does not complain about KovaaK's directly.

The Voltaic benchmark document colour-codes skills (Clicking red, Tracking blue, Switching purple) with a shade per subcategory ([Voltaic doc](https://docs.google.com/document/d/1vHiQRZMBJlmI69-SgHm3i0eS5ALfq2hEu-ZPyvC6ycE/mobilebasic)). That gives a scan cue that needs no imagery at all.

**Judgment:** for the owner's "iffy map visuals" complaint, colour-coded category chips do most of a thumbnail's work and cost nothing in egui. If thumbnails stay, they should be consistent: same camera, same framing and same palette per card, so the grid reads as one system rather than a mix of screenshots. No source showed what Aimlabs 2.0's or KovaaK's own browser grids look like, so there is no direct model to copy.

### HUD and results: minimal during the run, diagnostic after it

KovaaK's treats the HUD as toggleable widgets: timer-only or stats-only session panels, **smaller** Clock and FPS fonts, and popups that appear only while paused ([SteamDB, KovaaK's 3.3.0](https://steamdb.info/patchnotes/12218293)). Aimlabs argues that trainers use high-contrast, stripped-down scenes to isolate the trained skill ([Aimlabs](https://aimlabs.com/articles/?p=4623)).

Results screens have converged on score plus context. KovaaK's anchors its score graph to leaderboard percentiles (25th/50th/75th/90th) ([SteamDB, KovaaK's 3.3.0](https://steamdb.info/patchnotes/12218293)). Aimlabs 2.0 shows score, accuracy, trends, leaderboard placement and the distance to the next milestone in one place, plus a replay, a "Score Momentum" timeline and an Insights page naming weaknesses such as inconsistent aim in one direction. Advanced charts cover Pace, Path Efficiency, Direction Errors and **Under/Overflicks** ([SteamDB, Aimlabs 2.0 Results Screen](https://steamdb.info/patchnotes/25352985/)). 3D Aim Trainer also surfaces over/undershoot ([Steam](https://store.steampowered.com/app/1600530/3D_Aim_Trainer)).

**Judgment:** keep the first view of the results screen to five things. Show a big score with its delta against your PB, accuracy plus one stat specific to the skill, a sparkline with PB and percentile lines, one sentence of insight ("overflicking right"), and Play Again / Next. Advanced charts go behind an expander.

On visual language, sources confirm only the direction: cleaner UIs, themes, a user-set accent ("Primary Color" in KovaaK's), red→green semantic difficulty and smaller HUD type. **No public palette, typeface or spacing spec exists for any of the five products.** **Judgment:** a near-black neutral base, one or two raised surface greys, a single user-configurable accent, semantic colour only for difficulty and good/bad deltas, one sans typeface at 3–4 sizes, and generous padding.

## 2. Far micro targets sit near 0.6°, less than half the app's micro

### How the numbers were derived

Angular diameter is θ = 2·atan(r/d). For a rectilinear projection at screen centre, size in pixels ≈ 2·(W/2)/tan(HFOV/2)·tan(θ/2). At **1920 px and 103° HFOV** that works out to about **13.3 px per degree** near the centre. The naive W/HFOV estimate (18.6 px/°) overstates this by about 40%. Targets off-centre look larger, because perspective stretches them. (These formulas are derived in the research notes, not sourced.)

### KovaaK's scenario files

KovaaK's `.sce` files are plain text. Each gives a bot's `MainBBRadius`, a `MapScale` and spawn coordinates for the player and targets in an embedded map, so angular size can be computed directly. The figures below come from the community repository ([fvolpe83/Scenarios](https://github.com/fvolpe83/Scenarios); field reference at [SalziCantAim/Documentation-for-Kovaaks-Scenarios](https://github.com/SalziCantAim/Documentation-for-Kovaaks-Scenarios)):

| Scenario (source file) | Radius (units) | Distance (units) | θ | ≈ px @1920/103° |
|---|---|---|---|---|
| [1 Wall 6 Targets Micro Small](https://github.com/fvolpe83/Scenarios/blob/master/1%20Wall%206%20Targets%20Micro%20Small.sce) | 55 | 9,880–9,951 | **0.63–0.64°** | ~8.5 |
| [1 Wall 6 Targets Micro Medium](https://github.com/fvolpe83/Scenarios/blob/master/1%20Wall%206%20Targets%20Micro%20Medium.sce) | 88 | 9,880–9,951 | 1.01–1.02° | ~13.6 |
| [1wall2targets small reload](https://github.com/fvolpe83/Scenarios/blob/master/1wall2targets%20small%20reload.sce) | 60 | 6,720–8,230 | 0.84–1.02° | ~11–14 |
| [1wall2targets_smallflicks 60s](https://github.com/fvolpe83/Scenarios/blob/master/1wall2targets_smallflicks%2060s%20dentr.sce) | 15 | 516–1,827 | 0.94–3.33° | ~13–44 |
| [1wall5targets_pasu v2 Reload](https://github.com/fvolpe83/Scenarios/blob/master/1wall5targets_pasu%20v2%20Reload.sce) | 60 | 2,890–3,439 | 2.0–2.4° | ~27–32 |
| [5 boxes extra small, small distance](https://github.com/fvolpe83/Scenarios/blob/master/5%20boxes%20extra%20small,%20small%20distance.sce) | 3.5 (cuboid) | 4,940–4,976 | 0.08° | ~1 |
| *App: standard Microshot* (brief) | 0.16 m | 11 m | **1.67°** | ~22 |
| *App: smallest target* (brief) | 0.085 m | 14 m | **0.70°** | ~9.3 |

Two patterns matter. First, Micro Small and Micro Medium are **the same file with only the bot radius changed** (55 vs 88, a 1.6× step in diameter). KovaaK's builds difficulty variants by scaling radius on a fixed map. Second, smallflicks keeps the radius fixed but randomises spawn distance, so **angular size varies about 3.5× inside one scenario**. That is size variation with no new mechanics.

**Uncertainty, the KovaaK's unit assumption:** the angles above assume that `MainBBRadius` and the MapScale-scaled map coordinates share one unit system. No official KovaaK's documentation confirming this was found; the [KovaaK's wiki](https://wiki.kovaaks.com/en/home/KovaaK's/ScenarioCreation/Intro) returned only metadata. It is also unknown how a Spheroid uses `MainBBHeight` when that exceeds twice the radius, and the repository holds community copies that may differ from the current Steam versions. The 0.08° "extra small" result is an outlier and may be miscomputed. The micro files also set `FOVScale=Overwatch` with `FOVOverride=72.099998`. Because θ is a visual angle it does not depend on FOV, but pixel size does. The pixel column assumes 103° for comparison with the app.

### Aimlabs

The only hard Aimlabs figure is from a peer-reviewed study: Gridshot targets are **1.3–1.7°** of visual angle, a range that reflects assumed viewing distances and FOVs ([Frontiers in Human Neuroscience 2022, PMC9744923](https://pmc.ncbi.nlm.nih.gov/articles/PMC9744923)). The same paper says Sixshot targets are "approximately **14% the size** of Gridshot targets". That is **about 0.18–0.24° if it means diameter, or about 0.49–0.64° if it means area**; the text is ambiguous. Adaptive Reflexshot uses three target sizes ([PMC9744923](https://pmc.ncbi.nlm.nih.gov/articles/PMC9744923)). No published Microshot or Microflex sizes were found.

The conclusion holds either way: **the app's standard micro (1.67°) is Gridshot-sized, and Sixshot is at or below the app's smallest target**. The owner's complaint is correct.

### Real-game heads and the display floor

No reliable published head hitbox size exists for Valorant or Overwatch. Articles and forum threads are qualitative ([Dexerto](https://www.dexerto.com/valorant/valorant-players-uncover-shocking-headshot-hitbox-size-1361645/); [Blizzard forums](https://us.forums.blizzard.com/en/overwatch/t/head-hitbox-for-each-hero/851590)). **Judgment, using an unsourced assumption of a 0.20 m head:** a head is about 1.15° at 10 m, 0.57° at 20 m, 0.38° at 30 m and 0.29° at 40 m, which is roughly 15, 7.6, 5.1 and 3.8 px at 1920/103°. On that assumption KovaaK's Micro Small (0.64°) is a head at about 18 m, and the app's standard micro is a head at about 7 m, a close-range shot. Treat these figures as scale only.

NVIDIA calls the small targets in its aiming study proxies for "mid-to-long distance headshots in games like Valorant, CS:GO or PUBG". At 1080p they are "so small that you can barely see them", and moving from 1080p 24.5" to 1440p 27" cut aiming time by 111 ms (12 participants, 900 trials) ([NVIDIA Developer blog](https://developer.nvidia.com/blog/improving-aiming-time-on-small-fps-targets-with-higher-resolutions-and-larger-screen-sizes/)). Below a few pixels, the trainer tests the monitor rather than the aim. **Judgment:** a floor near 0.3° (about 4 px at 1080p/103°) is sensible.

Benchmarks confirm that tiers are separate parameter variants. Voltaic S5 says "the exact numbers used varies between the scenarios and each difficulty", but **publishes no per-tier sizes** ([Voltaic S5](https://voltaic.gg/news/announcing-the-voltaic-season-5-aiming-benchmarks-beta-for-kovaaks)).

## 3. Sensitivity finders score error direction, and games want different priors

### Aimlabs abandoned the test-run model

Aimlabs replaced its opt-in "Universal Sensitivity Finder", which ran you through a set of tasks, with the **Mouselabs** finder in July 2025. The article says the old process "could take a while" to reach a confident answer. Mouselabs runs **passively during normal training**. It scores **under- and overflicks** for flicking and **how well you match the speed of moving targets** for tracking. It recalibrates **every seven minutes of task play**, considers **up to the last 100 sessions**, and lets you revert an applied suggestion ([Aimlabs, Mouselabs explained](https://aimlabs.com/articles/aimlabs/aimlabs-mouselabs-explained-smarter-sensitivity-finder-better-results/)). The weighting between flicking and tracking is undisclosed ([ThreePointZero](https://threepointzero.gg/pages/let-a-sensitivity-finder-choose-your-mouse-sens)). No source describes the old USF's tasks, round count or narrowing rule.

The older manual alternative, the PSA method, brackets around a 360-across-the-pad sens and averages ([ProSettings](https://prosettings.net/blog/how-to-find-the-best-sensitivity)). Its weakness is noise. One Overwatch player's six PSA trials ranged from **2.95 to 4.68**, about 1.6× apart ([Blizzard forums](https://us.forums.blizzard.com/en/overwatch/t/how-to-find-the-perfect-sensitivity-with-trials-of-the-psa-method/248387)).

**Judgment:** the app's Bayesian log-multiplier posterior with a GP fit is the principled answer to exactly that noise. Signed overshoot and undershoot are a natural likelihood term. The app should borrow Aimlabs' long memory: keep updating across sessions rather than concluding after one sitting.

### What the evidence says about 180s, tracking and micro-adjustment

NVIDIA's study (13 analysed subjects; stationary flick-and-click targets of 0.57°–9.15° at 7–25° away; sens 5–160 cm/360) found an optimum of **0.45–1.8°/mm, or 20–80 cm/360**, where completion time and its variance were lowest. Many subjects preferred about 30 cm/360. **Small or distant (high-ID) targets did better at lower sens, and large or near (low-ID) targets at higher sens.** The mechanism: low sens slows the initial rotation, high sens adds corrective submovements. The authors note that large turns may need special consideration. **Tracking and 180° turns were not tested** ([arXiv 2203.12050](https://ar5iv.labs.arxiv.org/html/2203.12050)). Changing sens across sessions had no significant average effect on muscle memory (same source).

The community supplies the missing constraint for large turns. ProSettings treats being able to **do a 180 without lifting the mouse** as the baseline, and says games with more flicking and spinning have higher pro sens while angle-holding games have lower ([ProSettings](https://prosettings.net/blog/how-to-find-the-best-sensitivity)). Older Aimlabs guidance similarly sized sens so a 180° turn spans the mousepad ([Dot Esports](https://dotesports.com/general/news/using-aimlabs-to-find-your-sensitivity-your-true-sensitivity-explained)).

**Judgment:** these pull in opposite directions, and the finder should combine them inside one posterior rather than averaging two separate "best" values. Micro-correction error on small far heads pushes toward lower sens. Lag on fast, wide tracking pushes toward higher sens once hand speed caps out. A pad-width constraint (cm/180 = cm/360 ÷ 2 must fit the usable pad) caps how low sens can go. Corrective submovements, counted as re-crossings of the target edge, are a direct "too high" signal, following NVIDIA's mechanism.

### Game constants and pro ranges

Valorant turns **0.07° per count** at sens 1 and Overwatch 2 turns **0.0066°**, so Valorant sens × 10.61 = OW2 sens at the same DPI ([SteamDB Valorant converter](https://steamdb.com/en/tools/sens-converter/valorant); [SteamDB OW2 converter](https://steamdb.com/en/tools/sens-converter/overwatch-2)). The conversion is cm/360 = 360 / (yaw × sens × DPI) × 2.54, which reproduces the cited Valorant median. OW2's FOV slider runs **80–103** ([Dot Esports](https://dotesports.com/overwatch/news/how-to-change-fov-overwatch-2)); console players report being stuck at 80 ([Blizzard forums](https://us.forums.blizzard.com/en/overwatch/t/console-fov-stuck-at-80-%E2%80%94-crossplay-unplayable/981735)). **Valorant's fixed 103° horizontal FOV, which the app forces, was not confirmed by a fetched source,** and neither was whether OW's slider value is horizontal FOV at 16:9.

| | Valorant | Overwatch 2 |
|---|---|---|
| Pro median | **60.5 cm/360**, middle half 46.7–72.9 ([SteamDB](https://steamdb.com/en/tools/sens-converter/valorant)); eDPI 216 over 247 pros as of 1 Dec 2026 ([SteamDB pro settings](https://steamdb.com/en/tools/valorant-pro-settings)) | **~23.5–44.8 cm/360, median ~37**, derived from a handful of reader-comment values 4–5 years old ([ProSettings OW2](https://prosettings.net/lists/overwatch-2/)). **Unverified.** |
| Role split | n/a | None sourced |

**Uncertainty, the Overwatch pro range:** the ProSettings OW2 list returned blank sensitivity columns when fetched. The Overwatch range rests on about five anecdotal pro values, so it is directional only (roughly 1.5–2.5× faster than Valorant). The community belief that tracking hitscans run higher sens than Widowmaker/Ashe players is unsourced.

Converting between games or FOVs is a separate problem from finding a sens. Within one game at one FOV, cm/360 is exact. Across FOVs or zoom levels, monitor-distance matching applies. **0%** (crosshair-anchored) is argued best for accuracy and tracking, and is the only method independent of monitor dimensions. **56.25%** (1/aspect for 16:9) is a common compromise, and **100%** preserves feel at the screen edge. 360-distance matching across different FOVs is called "detrimental to aim in the long run" ([mouse-sensitivity.com thread 4486](https://mouse-sensitivity.com/topic/4486-why-0-match-is-best-for-tracking-and-100-match-best-for-flick)). This matters for Overwatch players who use anything other than 103.

### Proposed per-game finder mixes

**Judgment (no published per-game finder mix exists; the percentages are design choices, not data):**

| | Valorant profile | Overwatch profile |
|---|---|---|
| Prior centre / range | ~60 cm/360, ~35–90 | ~35 cm/360, ~20–60 |
| Micro-flicks to head-sized targets (~0.5–1.2°), 2–15° away | ~45% | ~15% (medium-size targets) |
| Medium/wide flicks | ~25% (15–60°, peeks) | ~25% (40–120°) |
| Tracking | ~20% slow, narrow, horizontal ADAD | ~30% fast, erratic, with vertical motion |
| 90–180° turns | ~10% checks | ~20% turn-arounds to a target behind, scored on time-to-acquire and under-rotation |
| Close-range spin tracking | — | ~10% |

## 4. Movement intensity is already in the benchmark vocabulary, but nobody labels it

### The 3 × N grid

Benchmarks settled on three skills, each split along a movement or predictability axis. Voltaic Season 4 has Clicking (Static vs Dynamic), Tracking (Precise vs Reactive) and Switching (Speed vs Evasive), plus a separate Strafe group of movement-aiming scenarios ([Voltaic doc](https://docs.google.com/document/d/1vHiQRZMBJlmI69-SgHm3i0eS5ALfq2hEu-ZPyvC6ycE/mobilebasic)). That subcategory mapping is partly inferred from scenario names, so treat it as likely rather than confirmed. Voltaic S5 adds a third, control-type subcategory per skill: Clicking gets Linear, Tracking gets Control, and Switching gets Stability. It keeps Novice/Intermediate/Advanced tiers ([Voltaic S5](https://voltaic.gg/news/announcing-the-voltaic-season-5-aiming-benchmarks-beta-for-kovaaks)).

The Voltaic doc describes difficulty qualitatively. Pasu has "unpredictable direction changes", PreciseOrb tall fast leaps, and Bounceshot mid-high arcs. It also recommends a **wider FOV (115–125 OW) for switching** because bots go past peripheral vision ([Voltaic doc](https://docs.google.com/document/d/1vHiQRZMBJlmI69-SgHm3i0eS5ALfq2hEu-ZPyvC6ycE/mobilebasic)). Aimlabs' official benchmarks use tapping, tracking and switching, each with four subcategories, across Entry, Intermediate and Elite tiers of 24 tasks each ([Aimlabs](https://aimlabs.com/articles/aimlabs/the-aimlabs-official-benchmarks-first-season-is-now-live/)). Neither publishes the speed or size numbers that separate tiers.

**Judgment:** Static, Precise and Speed read as low or predictable movement; Dynamic, Reactive and Evasive as high or unpredictable; Linear, Control and Stability as a middle band about consistency. That is a ready-made Low / Mid / High vocabulary.

On display, the documented conventions are colour only: Voltaic's skill and subcategory colours, and KovaaK's red→green difficulty ([SteamDB, KovaaK's 3.3.0](https://steamdb.info/patchnotes/12218293)). Tiers are often carried in the scenario name itself ("VT ww5t Intermediate S5") ([Voltaic S5](https://voltaic.gg/news/announcing-the-voltaic-season-5-aiming-benchmarks-beta-for-kovaaks)). **No product was found that explicitly labels scenarios "low movement" or "high movement".**

### Per-game content in the market is conversion and map recreation, not movement-tuned scenarios

Aimlabs' Valorant depth comes through Riot: it is the "official training and coaching platform of VALORANT esports" ([Riot Games](https://www.riotgames.com/en/news/aim-lab-and-riot-headed-to-the-next-level)), and Aimlabs Pro offers 1:1 Valorant map recreations for crosshair placement and peeks ([Corsair](https://www.corsair.com/fr/en/explorer/gamer/mice/what-is-aimlabs-pro/)). No Aimlabs Overwatch-specific tasks were found. KovaaK's markets benchmarks "tailored for top games like VALORANT, Apex Legends, Fortnite, Overwatch" but documents no per-game structure ([Steam](https://store.steampowered.com/app/824270/KovaaKs/)). Its browser filters primarily by aim type, with game secondary ([SteamDB, KovaaK's 3.3.0](https://steamdb.info/patchnotes/12218293)).

### The numbers behind "Overwatch has more movement"

Base speeds are close. Valorant runs **6.75 m/s** with the knife out, and guns slow you by an unquantified amount ([Valorant wiki](https://valorant.fandom.com/wiki/Melee)). Most Overwatch heroes run **5.5 m/s** (Genji and Tracer 6), crouch at 3 m/s and jump 0.98 m ([Overwatch wiki](https://overwatch.fandom.com/wiki/Character)). Cross-engine unit comparisons are unreliable ([vlr.gg](https://www.vlr.gg/416153/is-valorant-movement-slower-than-cs2)).

The gap is ability movement. Genji's Swift Strike dashes **15 m at 50 m/s**, and he wall-climbs at 7.8 m/s ([Overwatch wiki, Genji](https://overwatch.fandom.com/wiki/Genji)). Tracer's Blink covers **7.8 m** with three charges, a value from an archive wiki that may predate OW2 ([archive wiki](https://overwatch-archive.fandom.com/wiki/Blink)). Lúcio has +25% / +60% speed auras and wall-ride jumps reaching **9.12 m/s vertical** ([Overwatch wiki, Lúcio](https://overwatch.fandom.com/wiki/L%C3%BAcio)). No sourced Valorant walk, crouch, counter-strafe or jump values were found.

**Judgment:** "Low movement" should mean ground-plane strafes, short ADAD reversals, target speeds near 5–7 m/s, little vertical motion and small heads. "High movement" should add bursts at several times base speed, vertical travel, targets behind the player and larger bodies tracked continuously.

## 5. Recommendations for this app

All of these are **Judgment:** syntheses of the evidence above. Numbers not attributed to a source are computed with θ = 2·atan(r/d) and 13.3 px/° (1920 px, 103°).

1. **Shrink the micro ladder in `crates/aim_core/src/scenario.rs`.** Replace the single Microshot size with three tiers in angular terms. Standard about **1.0°** (KovaaK's Micro Medium) is r ≈ 0.096 m at the current 11 m. Small about **0.64°** (Micro Small) is r ≈ 0.061 m at 11 m, or r ≈ 0.078 m at 14 m. Far micro about **0.4–0.5°** is r ≈ 0.049–0.061 m at 14 m, about 5–7 px at 1080p/103°. Clamp the smallest at **~0.3°** (r ≈ 0.037 m at 14 m, about 4 px), per the NVIDIA resolution finding. Model each tier as a radius multiplier on the same scenario, the way KovaaK's Micro Small/Medium differ only in radius.
2. **Specify target size as angular diameter, not metres.** Store θ and compute the radius from depth at spawn. Sizes then stay comparable across profiles and FOVs, and the finder's evidence becomes comparable across scenarios too. Also audit the other radii against the market: Gridshot (0.38 m) should land near Aimlabs Gridshot's 1.3–1.7°, and Sixshot (0.12 m) near Aimlabs Sixshot's 0.18–0.64° range, which is ambiguous. Their depths were not in the brief, so this needs checking in code.
3. **Vary size within a run.** Randomise spawn depth over a band (KovaaK's smallflicks spans 0.94–3.33° at a fixed radius) or draw radius from a per-tier range. For Overwatch profiles, use a wider range than for Valorant, since hero heads differ. NVIDIA's 0.57°–9.15° study span is a reasonable outer envelope for the whole app.
4. **Make the sens finder per game in `crates/aim_core/src/sens_finder.rs`.** Keep a separate posterior per game profile, never one global value. Seed the Valorant prior near **60 cm/360** (range ~35–90) and the Overwatch prior near **35 cm/360** (range ~20–60). Widen the Overwatch prior's variance, because its pro data is thin and unverified.
5. **Add evidence families the finder does not yet weight by game.** Signed over/undershoot on micro-flicks; lag or lead against target angular velocity in tracking; under-rotation and time-to-acquire on **180° turn-arounds**; and corrective-submovement counts as a "too high" signal. Weight them with the per-profile mixes in section 3. For Overwatch that means fast erratic tracking with vertical motion, wide 40–120° flicks and 180s; for Valorant, heavy micro-flicks and slow horizontal ADAD tracking.
6. **Constrain the finder with pad width.** Ask once for usable pad width, then reject or penalise multipliers whose cm/180 exceeds it. For Overwatch, also penalise any value at which a 180 takes more than one comfortable swipe. This turns the community's "180 without lifting" rule into a prior.
7. **Make the finder continuous.** Following Mouselabs, update the posterior from normal play across sessions, not only from a dedicated test. Show the recommendation with a confidence band, and make applying and reverting one click.
8. **Respect FOV per profile in `crates/aim_core/src/profile.rs`.** Keep Valorant at 103 (unverified as Valorant's actual value; confirm it). Honour Overwatch's 80–103 slider. Convert hipfire by cm/360 using the exact yaws (0.07 and 0.0066). Default cross-FOV and scoped conversion to **0% monitor distance**, with 56.25% as an option.
9. **Label every map with a movement tag.** Use Low / Mid / High, with Voltaic-style subcategory words as the visible chip: Static/Precise for low, Linear/Control for mid, Dynamic/Reactive/Evasive for high. "High" maps should include vertical travel, burst moves (Genji-style 15 m dashes) and targets behind the player. Each game profile then filters or weights maps by tag. No competitor ships this, so it is the clearest differentiator available.
10. **Rebuild the select screen around scan cues, not imagery.** An always-visible search box; skill colour (click red, track blue, switch purple, as Voltaic does); the movement chip; a tier label; a red→green difficulty badge; a favourite star; and one-click add-to-playlist. If map thumbnails stay, render them with one fixed camera and palette so the grid looks uniform.
11. **Keep the top level small and the home screen action-first.** Use 3–5 entries (Play, Sens Finder, Playlists/Routines, Progress, Settings), with one "next up" card on home. Make settings searchable and grouped. **Never drop favourites, playlists or settings across a UI change**; that was among the most cited Aimlabs 2.0 complaints.
12. **Strip the HUD and shorten the results screen.** During a run, show a small timer and score with nothing moving and no popups. After it, show the five-item results view from section 1, with under/overflick and direction-error charts behind an expander. Those are the same metrics the finder uses, so the screen doubles as an explanation of the recommendation.
13. **Visual style.** Near-black base, one or two surface greys, one user-configurable accent, semantic colour reserved for difficulty and deltas, one sans typeface at 3–4 sizes, and generous padding. There is no competitor spec to copy; restraint is the evidence-backed direction.

### Known gaps to check before relying on the numbers

The KovaaK's angles depend on the unconfirmed unit assumption, and Voltaic micro benchmark files were not read. Aimlabs Microshot sizes and the Sixshot diameter-vs-area meaning are unknown. Head hitbox sizes are an assumption. The Overwatch pro range rests on about five dated reader comments. The Vaporlens review counts are AI-aggregated and approximate. Valorant's 103° FOV is unconfirmed. No study has tested 180s or fast tracking against sensitivity. The finder mixes and the movement-tag scheme are design choices, not findings.

## Conclusion

The two complaints that sound like taste, "micro targets too big" and "the finder doesn't understand Overwatch", turn out to be measurable. The app's smallest targets sit where other trainers' ordinary ones start. Its finder also lacks the one input that separates the games: Overwatch asks for large, fast turns that the only rigorous sens study never tested, so a pad-width constraint and turn-around scoring have to stand in for missing data. Expressing every size in degrees and every movement profile as a tag makes both problems tunable from one place, instead of being hard-coded per scenario.

The UI evidence points the other way from what "make it look professional" usually prompts. The best-reviewed trainers here are the plain, customisable ones, and the most visible redesign in the field lost users by moving and wiping things. So the professional look should come from consistency and fewer choices, not added visuals. The movement-intensity label is the one feature where the app can lead rather than follow, because the vocabulary already exists and no competitor uses it.
