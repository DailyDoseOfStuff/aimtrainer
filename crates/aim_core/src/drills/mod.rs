//! Valorant / Overwatch drills: realistic movement, isolated duel scenarios, one
//! difficulty knob each. Pure logic; the app renders `targets()` + `cover_meshes()`.
//!
//! App usage (one run):
//! ```ignore
//! let mut d = Drill::new(DrillKind::CounterStrafeClick, profile.clone(), level, seed, 60.0);
//! camera.position = d.eye();                       // every frame, after tick
//! d.tick(dt, &DrillInput { forward, back, left, right, jump, fire: lmb_held, aim: camera.ray() });
//! if lmb_pressed { let _zone: Option<HitZone> = d.shoot(camera.ray()); }
//! render d.targets() (&[TargetState]) and d.cover_meshes() (world_brushes)
//! if d.is_finished() { let m = d.metrics(); history.record(d.kind(), &m); }
//! ```
//! Smoke runs/tests: `let a = d.autopilot();` then `tick(dt, &a.input)` and `shoot(a.input.aim)`
//! when `a.shoot`; `look_angles(a.input.aim.dir)` gives camera yaw/pitch.
//! Coordinates: player starts at the origin facing -z, eye height `EYE_HEIGHT`, forward =
//! (sin yaw cos pitch, sin pitch, -cos yaw cos pitch). Each bot = two TargetStates: body
//! (id, `BotArchetype::Pill`) and head (id + 1, `BotArchetype::Sphere`), sized from the
//! profile hitbox, so what renders is what is hit-tested.

use std::collections::VecDeque;

use glam::{DVec2, DVec3};
use rand::{RngExt, SeedableRng, rngs::SmallRng};
use serde::{Deserialize, Serialize};

use crate::formats::BrushMesh;
use crate::hit::{Collider, HitZone, Ray, intersect_aabb, intersect_capsule, intersect_sphere};
use crate::movement::Mover;
use crate::profile::{Game, GameProfile, Hitbox, PeekParams};
use crate::scenario::{BotArchetype, CategoryGroup, PlayerBoundsMode, TargetState};

pub const EYE_HEIGHT: f64 = 1.6;
pub const MAX_LEVEL: u8 = 10;
/// Focused practice-lane half-extent box (x, z) around the origin (used in `PlayerBoundsMode::WalledZone`).
pub const PLAYER_BOX: DVec2 = DVec2::new(3.0, 2.0);
/// Visible arena room bounds for drills (`[min, max]` in metres).
pub const DRILL_ARENA_MIN: [f32; 3] = [-30.0, 0.0, -34.0];
pub const DRILL_ARENA_MAX: [f32; 3] = [30.0, 10.0, 8.0];
/// Player collision radius against arena walls and cover boxes (m).
const DRILL_PLAYER_RADIUS: f64 = 0.35;

/// Runtime customization options applied to any drill.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrillCustomConfig {
    pub strafe_speed_scale: f64,
    pub target_size_scale: f64,
    pub bounds_mode: PlayerBoundsMode,
    pub show_boundary_walls: bool,
}

impl Default for DrillCustomConfig {
    fn default() -> Self {
        Self {
            strafe_speed_scale: 1.0,
            target_size_scale: 1.0,
            bounds_mode: PlayerBoundsMode::OpenArena,
            show_boundary_walls: true,
        }
    }
}

impl DrillCustomConfig {
    pub fn sanitized_strafe_speed_scale(&self) -> f64 {
        if self.strafe_speed_scale.is_finite() {
            self.strafe_speed_scale.clamp(0.25, 3.0)
        } else {
            1.0
        }
    }

    pub fn sanitized_target_size_scale(&self) -> f64 {
        if self.target_size_scale.is_finite() {
            self.target_size_scale.clamp(0.35, 2.5)
        } else {
            1.0
        }
    }
}
// shortcut: one fixed fire interval for all hitscan drills; move to profile if weapons matter.
const HITSCAN_INTERVAL: f64 = 0.1;
const MULTI_TAP_WAVE: usize = 3;
/// Player speed (m/s) above which a shot counts as a moving shot in the jump-strafe duel.
const MOVING_SPEED: f64 = 1.0;
const AUTOPILOT_REACTION: f64 = 0.2;

mod overwatch;
mod peeks;

/// Menu category a drill sits under, inside its game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DrillCategory {
    PeeksAndHolds,
    TakingFights,
    CrosshairPlacement,
    FlicksAndTaps,
    Tracking,
    FlickAndTrack,
    OwPeeks,
    Projectiles,
}

impl DrillCategory {
    pub fn name(self) -> &'static str {
        match self {
            Self::PeeksAndHolds => "Peeks & angle holds",
            Self::TakingFights => "Taking fights",
            Self::CrosshairPlacement => "Crosshair placement",
            Self::FlicksAndTaps => "Flicks & taps",
            Self::Tracking => "Tracking",
            Self::FlickAndTrack => "Reacquire & switch",
            Self::OwPeeks => "Peeks & high ground",
            Self::Projectiles => "Projectiles",
        }
    }

    /// Categories of one game's drills, in menu order (first appearance in `DrillKind::ALL`).
    pub fn for_game(game: Game) -> Vec<DrillCategory> {
        let mut v = Vec::new();
        for k in DrillKind::for_game(game) {
            if !v.contains(&k.category()) {
                v.push(k.category());
            }
        }
        v
    }
}

/// Menu tag: the game a drill is built for, or General for drills that suit both.
/// General drills run with whichever game profile the player has selected.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DrillTag {
    Valorant,
    Overwatch,
    General,
}

impl DrillTag {
    pub const ALL: [DrillTag; 3] = [Self::Valorant, Self::Overwatch, Self::General];

    pub fn name(self) -> &'static str {
        match self {
            Self::Valorant => "Valorant",
            Self::Overwatch => "Overwatch",
            Self::General => "General",
        }
    }

    /// This tag's playlist, warm-up first: aim basics, then movement and tracking, then
    /// full fights.
    pub fn playlist(self) -> &'static [DrillKind] {
        use DrillKind::*;
        match self {
            Self::Valorant => &[
                CounterStrafeClick,
                PreAimWalk,
                ElevationPreAim,
                CorridorPeek,
                WallPeek,
                SliceThePie,
                JiggleDuel,
                PeekersAdvantage,
                DefenderHold,
                BaitPunish,
            ],
            Self::Overwatch => &[
                ReactiveStrafe,
                AerialTrack,
                BlinkReacquire,
                JumpStrafeDuel,
                TargetSwitch,
                CoverDance,
                HighGround,
                ScopedDuel,
                ProjectileLead,
            ],
            Self::General => &[MicroFlick, FlickTrack, MultiTap],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DrillKind {
    // Valorant
    DefenderHold,
    CorridorPeek,
    WallPeek,
    SliceThePie,
    PeekersAdvantage,
    BaitPunish,
    CounterStrafeClick,
    MicroFlick,
    JiggleDuel,
    PreAimWalk,
    ElevationPreAim,
    MultiTap,
    // Overwatch
    ReactiveStrafe,
    AerialTrack,
    BlinkReacquire,
    FlickTrack,
    TargetSwitch,
    JumpStrafeDuel,
    CoverDance,
    HighGround,
    ScopedDuel,
    ProjectileLead,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Style {
    Click,
    Track,
    FlickTrack,
    Projectile,
}

struct KindInfo {
    slug: &'static str,
    name: &'static str,
    purpose: &'static str,
    score_label: &'static str,
    target: f64,
    knob: &'static str,
    /// Knob value at level 1 and at MAX_LEVEL.
    knob_range: (f64, f64),
    style: Style,
}

const PTS: &str = "points/min (head 2, body 1)";

impl DrillKind {
    pub const ALL: [DrillKind; 22] = [
        DrillKind::DefenderHold,
        DrillKind::CorridorPeek,
        DrillKind::WallPeek,
        DrillKind::SliceThePie,
        DrillKind::PeekersAdvantage,
        DrillKind::BaitPunish,
        DrillKind::CounterStrafeClick,
        DrillKind::MicroFlick,
        DrillKind::JiggleDuel,
        DrillKind::PreAimWalk,
        DrillKind::ElevationPreAim,
        DrillKind::MultiTap,
        DrillKind::ReactiveStrafe,
        DrillKind::AerialTrack,
        DrillKind::BlinkReacquire,
        DrillKind::FlickTrack,
        DrillKind::TargetSwitch,
        DrillKind::JumpStrafeDuel,
        DrillKind::CoverDance,
        DrillKind::HighGround,
        DrillKind::ScopedDuel,
        DrillKind::ProjectileLead,
    ];

    fn info(self) -> KindInfo {
        use DrillKind::*;
        let (slug, name, purpose, score_label, target, knob, knob_range, style) = match self {
            DefenderHold => (
                "defender_hold",
                "Defender hold",
                "Hold one corner against a mix of jiggle, shoulder, tight, wide and crouch peeks. Real peeks shoot back.",
                "real-peek kill %",
                60.0,
                "bot reaction (s)",
                (0.6, 0.25),
                Style::Click,
            ),
            CorridorPeek => (
                "corridor_peek",
                "Corridor dual-angle",
                "Two corners face each other across a corridor; peeks come from either side. Reset to the centre.",
                "real-peek kill %",
                55.0,
                "bot reaction (s)",
                (0.6, 0.25),
                Style::Click,
            ),
            WallPeek => (
                "wall_peek",
                "Offensive wall peek",
                "Peek out from cover against one holder. Stop under the deadzone speed before you shoot.",
                "duel win %",
                60.0,
                "holder reaction (s)",
                (0.7, 0.25),
                Style::Click,
            ),
            SliceThePie => (
                "slice_the_pie",
                "Slice the pie",
                "Clear 4 to 6 held angles one at a time; being seen by two at once is flagged.",
                "duel win %",
                50.0,
                "holder reaction (s)",
                (0.7, 0.25),
                Style::Click,
            ),
            PeekersAdvantage => (
                "peekers_advantage",
                "Peeker's advantage",
                "Wide swings with a synthetic view delay. Hold a gap off the corner; the bot reacts on real time.",
                "real-peek kill %",
                50.0,
                "view delay (s)",
                (0.0, 0.08),
                Style::Click,
            ),
            BaitPunish => (
                "bait_punish",
                "Bait and punish",
                "Most peeks are shoulder or jiggle baits: don't shoot those, kill the committed swings.",
                "kill % x (1 - false-positive share)",
                50.0,
                "bot reaction (s)",
                (0.6, 0.25),
                Style::Click,
            ),
            CounterStrafeClick => (
                "counter_strafe_click",
                "Counter-strafe click",
                "Strafe, counter-strafe to a stop, then click: hits only count once you are still.",
                "still points/min (head 2, body 1)",
                60.0,
                "target lifetime (s)",
                (2.5, 0.9),
                Style::Click,
            ),
            MicroFlick => (
                "micro_flick",
                "Micro-flick heads",
                "Heads appear 2 to 10 degrees from your crosshair: small, exact flicks.",
                "head kills/min",
                40.0,
                "target lifetime (s)",
                (1.5, 0.5),
                Style::Click,
            ),
            JiggleDuel => (
                "jiggle_duel",
                "Jiggle duel",
                "A bot ADAD-jiggles off a wall edge with real acceleration; hit the short exposures.",
                PTS,
                25.0,
                "peek-out time (s)",
                (0.6, 0.2),
                Style::Click,
            ),
            PreAimWalk => (
                "pre_aim_walk",
                "Pre-aim walk",
                "Keep your crosshair on the corners at head height; bots step out there. Placement is graded.",
                "pre-aim score (100 - 10 x error deg, kills only)",
                70.0,
                "corners",
                (2.0, 5.0),
                Style::Click,
            ),
            ElevationPreAim => (
                "elevation_pre_aim",
                "Elevation pre-aim",
                "Corners sit on ledges at two heights; pre-aim each ledge's head height before the bot steps out.",
                "pre-aim score (100 - 10 x error deg, kills only)",
                60.0,
                "corners",
                (2.0, 5.0),
                Style::Click,
            ),
            MultiTap => (
                "multi_tap",
                "Multi-target tap",
                "Tap a wave of heads before it vanishes; recoil kicks per shot and recovers.",
                PTS,
                80.0,
                "wave time limit (s)",
                (3.0, 1.2),
                Style::Click,
            ),
            ReactiveStrafe => (
                "reactive_strafe",
                "Reactive strafe",
                "Hold fire on a bot that A-D strafes with no momentum, crouching at random; follow each reversal at once.",
                "time on target %",
                50.0,
                "strafe leg scale (x data)",
                (1.5, 0.8),
                Style::Track,
            ),
            AerialTrack => (
                "aerial_track",
                "Aerial tracking",
                "Track flyers, air-jumpers and wall-riders through 3D arcs and speed bursts.",
                "time on target %",
                40.0,
                "flight / move speed scale",
                (0.7, 1.25),
                Style::Track,
            ),
            BlinkReacquire => (
                "blink_reacquire",
                "Blink reacquire",
                "A close-range flanker strafes and blinks sideways or through you; get back on it fast.",
                "time on target %",
                40.0,
                "blink interval scale (x data)",
                (1.5, 0.6),
                Style::Track,
            ),
            TargetSwitch => (
                "target_switch",
                "Brawl target switch",
                "Several mixed bots with real health; finish one, switch to the next.",
                "kills/min",
                15.0,
                "bots at once",
                (3.0, 4.0),
                Style::Track,
            ),
            CoverDance => (
                "cover_dance",
                "Cover dance",
                "Mid range: one bot peeks a wall corner, one weaves round a pillar; punish every exposure.",
                "exposures punished %",
                60.0,
                "exposure hold scale",
                (1.5, 0.6),
                Style::Click,
            ),
            HighGround => (
                "high_ground",
                "High-ground peeks",
                "Bots head-glitch over a ledge (only the head shows) or drop down; keep your pitch on the lip.",
                "exposures punished %",
                60.0,
                "glitch hold scale",
                (1.5, 0.6),
                Style::Click,
            ),
            ScopedDuel => (
                "scoped_duel",
                "Scoped long-range duel",
                "Long range: a bot jiggles a corner; pre-aim the edge and land the first scoped shot.",
                "exposures punished %",
                60.0,
                "peek hold scale",
                (1.3, 0.6),
                Style::Click,
            ),
            FlickTrack => (
                "flick_track",
                "Flick and track",
                "Flick-click a bot off to the side, then track it for 1.5 s.",
                "(flick hit % + time on target %) / 2",
                50.0,
                "max flick angle (deg)",
                (20.0, 65.0),
                Style::FlickTrack,
            ),
            ProjectileLead => (
                "projectile_lead",
                "Projectile lead",
                "Lead a strafing bot with a projectile (speed from the profile).",
                PTS,
                20.0,
                "distance (m)",
                (10.0, 25.0),
                Style::Projectile,
            ),
            JumpStrafeDuel => (
                "jump_strafe_duel",
                "Jump-strafe duel",
                "A bot jump-strafes with air control; 3 damage kills (head 2, body 1).",
                "kills/min",
                15.0,
                "min strafe change interval (s)",
                (1.0, 0.3),
                Style::Click,
            ),
        };
        KindInfo {
            slug,
            name,
            purpose,
            score_label,
            target,
            knob,
            knob_range,
            style,
        }
    }

    pub fn for_game(game: Game) -> impl Iterator<Item = DrillKind> {
        Self::ALL.into_iter().filter(move |k| k.game() == game)
    }

    pub fn from_slug(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.slug() == s)
    }

    /// Menu grouping: game first, then this category.
    pub fn category(self) -> DrillCategory {
        use DrillCategory::*;
        use DrillKind::*;
        match self {
            DefenderHold | CorridorPeek | PeekersAdvantage | BaitPunish | JiggleDuel => {
                PeeksAndHolds
            }
            WallPeek | SliceThePie | CounterStrafeClick => TakingFights,
            PreAimWalk | ElevationPreAim => CrosshairPlacement,
            MicroFlick | MultiTap => FlicksAndTaps,
            ReactiveStrafe | AerialTrack => Tracking,
            BlinkReacquire | FlickTrack | TargetSwitch | JumpStrafeDuel => FlickAndTrack,
            CoverDance | HighGround | ScopedDuel => OwPeeks,
            ProjectileLead => Projectiles,
        }
    }

    pub fn slug(self) -> &'static str {
        self.info().slug
    }

    pub fn game(self) -> Game {
        use DrillKind::*;
        match self {
            ReactiveStrafe | AerialTrack | BlinkReacquire | FlickTrack | TargetSwitch
            | JumpStrafeDuel | CoverDance | HighGround | ScopedDuel | ProjectileLead => {
                Game::Overwatch
            }
            _ => Game::Valorant,
        }
    }

    /// Menu tag. Plain flicks, taps and flick-tracking suit both games.
    pub fn tag(self) -> DrillTag {
        use DrillKind::*;
        match self {
            MicroFlick | MultiTap | FlickTrack => DrillTag::General,
            k if k.game() == Game::Overwatch => DrillTag::Overwatch,
            _ => DrillTag::Valorant,
        }
    }

    /// The profile (sens, FOV, hitbox, history) a run uses: the drill's own game, or the
    /// player's selected game for General drills.
    pub fn profile_game(self, selected: Game) -> Game {
        if self.tag() == DrillTag::General {
            selected
        } else {
            self.game()
        }
    }

    /// Two-category group (`Precision` vs `Movement`). General drills follow `selected_game`.
    pub fn category_group(self, selected_game: Game) -> CategoryGroup {
        match self.profile_game(selected_game) {
            Game::Valorant => CategoryGroup::Precision,
            Game::Overwatch => CategoryGroup::Movement,
        }
    }

    pub fn name(self) -> &'static str {
        self.info().name
    }

    /// One-line purpose for the drill list.
    pub fn purpose(self) -> &'static str {
        self.info().purpose
    }

    /// What `metrics().score` measures (higher is better).
    pub fn score_label(self) -> &'static str {
        self.info().score_label
    }

    /// Score at/over which a run counts toward the next level.
    pub fn target_score(self) -> f64 {
        self.info().target
    }

    /// Name of the single difficulty knob that `level` drives.
    pub fn knob(self) -> &'static str {
        self.info().knob
    }

    /// Knob value at `level` (1..=MAX_LEVEL, linear; counts rounded).
    pub fn knob_value(self, level: u8) -> f64 {
        let t = f64::from(level.clamp(1, MAX_LEVEL) - 1) / f64::from(MAX_LEVEL - 1);
        let (a, b) = self.info().knob_range;
        let v = a + (b - a) * t;
        if self.is_placement() || self == DrillKind::TargetSwitch {
            v.round()
        } else {
            v
        }
    }

    fn style(self) -> Style {
        self.info().style
    }

    /// Bots swing out from behind a corner (peek state machine).
    fn is_peek(self) -> bool {
        use DrillKind::*;
        matches!(
            self,
            DefenderHold | CorridorPeek | PeekersAdvantage | BaitPunish
        )
    }

    /// The player peeks static holders.
    fn is_holder(self) -> bool {
        matches!(self, DrillKind::WallPeek | DrillKind::SliceThePie)
    }

    /// Crosshair placement is graded against corner head heights.
    fn is_placement(self) -> bool {
        matches!(self, DrillKind::PreAimWalk | DrillKind::ElevationPreAim)
    }
}

/// Per-frame input. `aim` is the camera ray (origin should be `Drill::eye()`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrillInput {
    pub forward: bool,
    pub back: bool,
    pub left: bool,
    pub right: bool,
    pub jump: bool,
    pub crouch: bool,
    /// Fire button held (tracking drills score time on target only while held).
    pub fire: bool,
    pub aim: Ray,
}

/// Autopilot decision: feed `input` to `tick`, and call `shoot(input.aim)` if `shoot`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AutoAction {
    pub input: DrillInput,
    pub shoot: bool,
}

/// Run results. `None` = not applicable to this drill (show "-").
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct DrillMetrics {
    pub level: u8,
    pub score: f64,
    pub shots: u32,
    pub hits: u32,
    pub reaction_ms: Option<f64>,
    pub accuracy: Option<f64>,
    pub head_pct: Option<f64>,
    pub time_on_target_pct: Option<f64>,
    pub overshoot_pct: Option<f64>,
    pub moving_shots: Option<u32>,
    pub first_shot_head_pct: Option<f64>,
    pub stop_to_shot_ms: Option<f64>,
    pub preaim_error_deg: Option<f64>,
    pub reacquire_ms: Option<f64>,
    /// Vertical tracking: mean pitch distance from crosshair to the bot's height span.
    #[serde(default)]
    pub vertical_error_deg: Option<f64>,
    /// Projectile lead: mean angle between each shot and the ideal lead at fire time.
    #[serde(default)]
    pub lead_error_deg: Option<f64>,
    /// Jump-strafe duel: hit % of shots taken while moving or airborne.
    #[serde(default)]
    pub moving_accuracy_pct: Option<f64>,
    /// Peek drills: times a bot shot you first.
    #[serde(default)]
    pub deaths: Option<u32>,
    /// Peeker's advantage: mean |crosshair gap off the corner - ideal gap| at first sight.
    #[serde(default)]
    pub hold_gap_error_deg: Option<f64>,
    /// Bait and punish: % of baits you fired at.
    #[serde(default)]
    pub false_positive_pct: Option<f64>,
    /// Slice the pie: rounds in which two or more uncleared angles saw you at once.
    #[serde(default)]
    pub multi_exposures: Option<u32>,
    /// Placement drills: mean |crosshair pitch - corner head height|.
    #[serde(default)]
    pub head_plane_error_deg: Option<f64>,
    /// Placement drills: % of time the crosshair sat below crouched head height (floor).
    #[serde(default)]
    pub floor_pct: Option<f64>,
    /// Placement drills: % of time the crosshair sat at chest height.
    #[serde(default)]
    pub chest_pct: Option<f64>,
    /// Placement drills: RMS angle from crosshair to the nearest corner's head point.
    #[serde(default)]
    pub corner_glue_rms_deg: Option<f64>,
    /// Overwatch tracking: mean time from a target reversal to the crosshair following.
    #[serde(default)]
    pub reversal_ms: Option<f64>,
    /// Overwatch tracking: RMS of crosshair minus target angular velocity while firing.
    #[serde(default)]
    pub smoothness_deg_s: Option<f64>,
    /// Overwatch peek drills: % of exposures with at least one hit.
    #[serde(default)]
    pub exposure_hit_pct: Option<f64>,
    /// Brawl: mean time from a kill to the first hit on the next bot.
    #[serde(default)]
    pub switch_ms: Option<f64>,
    /// Overwatch hitscan weapon used.
    #[serde(default)]
    pub weapon: Option<String>,
}

impl DrillMetrics {
    /// Label/value rows for a results panel; not-applicable values are "-".
    pub fn rows(&self) -> Vec<(&'static str, String)> {
        let f = |v: Option<f64>| v.map_or("-".to_string(), |v| format!("{v:.1}"));
        vec![
            ("Score", format!("{:.1}", self.score)),
            ("Level", self.level.to_string()),
            ("Reaction ms", f(self.reaction_ms)),
            ("Accuracy %", f(self.accuracy)),
            ("Head %", f(self.head_pct)),
            ("Time on target %", f(self.time_on_target_pct)),
            ("Overshoot %", f(self.overshoot_pct)),
            (
                "Moving shots",
                self.moving_shots.map_or("-".to_string(), |v| v.to_string()),
            ),
            ("First-shot head %", f(self.first_shot_head_pct)),
            ("Stop-to-shot ms", f(self.stop_to_shot_ms)),
            ("Pre-aim error deg", f(self.preaim_error_deg)),
            ("Reacquire ms", f(self.reacquire_ms)),
            ("Vertical error deg", f(self.vertical_error_deg)),
            ("Lead error deg", f(self.lead_error_deg)),
            ("Moving accuracy %", f(self.moving_accuracy_pct)),
            (
                "Deaths",
                self.deaths.map_or("-".to_string(), |v| v.to_string()),
            ),
            ("Hold-gap error deg", f(self.hold_gap_error_deg)),
            ("False positives %", f(self.false_positive_pct)),
            (
                "Seen by 2+ angles",
                self.multi_exposures
                    .map_or("-".to_string(), |v| v.to_string()),
            ),
            ("Head-plane error deg", f(self.head_plane_error_deg)),
            ("Floor-aim %", f(self.floor_pct)),
            ("Chest-aim %", f(self.chest_pct)),
            ("Corner glue RMS deg", f(self.corner_glue_rms_deg)),
            ("Reversal reaction ms", f(self.reversal_ms)),
            ("Tracking smoothness deg/s", f(self.smoothness_deg_s)),
            ("Exposures punished %", f(self.exposure_hit_pct)),
            ("Switch time ms", f(self.switch_ms)),
            (
                "Weapon",
                self.weapon.clone().unwrap_or_else(|| "-".to_string()),
            ),
        ]
    }
}

/// Camera yaw/pitch (rad) looking along `dir`.
pub fn look_angles(dir: DVec3) -> (f64, f64) {
    let d = dir.normalize_or(DVec3::NEG_Z);
    (d.x.atan2(-d.z), d.y.clamp(-1.0, 1.0).asin())
}

pub fn dir_from_angles(yaw: f64, pitch: f64) -> DVec3 {
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    DVec3::new(sy * cp, sp, -cy * cp)
}

fn wrap_pi(a: f64) -> f64 {
    (a + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI
}

/// Axis-aligned box as a renderable brush (outward CCW faces).
pub fn box_mesh(min: DVec3, max: DVec3) -> BrushMesh {
    let c = (min + max) * 0.5;
    let h = (max - min) * 0.5;
    let mut m = BrushMesh::default();
    for (n, u, v) in [
        (DVec3::X, DVec3::Y, DVec3::Z),
        (DVec3::NEG_X, DVec3::Z, DVec3::Y),
        (DVec3::Y, DVec3::Z, DVec3::X),
        (DVec3::NEG_Y, DVec3::X, DVec3::Z),
        (DVec3::Z, DVec3::X, DVec3::Y),
        (DVec3::NEG_Z, DVec3::Y, DVec3::X),
    ] {
        let base = m.vertices.len() as u32;
        for (su, sv) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let p = c + (n + u * su + v * sv) * h;
            m.vertices.push(p.as_vec3().to_array());
            m.normals.push(n.as_vec3().to_array());
        }
        m.indices
            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    m
}

#[derive(Debug, Clone)]
struct Bot {
    id: u64,
    mover: Mover,
    hp: u32,
    /// Despawn time (elapsed seconds).
    expires: f64,
    visible_since: Option<f64>,
    shot_at: bool,
    approach: Option<DVec2>,
    overshot: bool,
    wish: DVec2,
    /// Script countdown.
    timer: f64,
    phase: u8,
    /// Hide / strafe-center position.
    home: DVec3,
    /// Pre-aim corner the bot steps out to.
    aux: DVec3,
    /// Blinked: start a reacquire measurement.
    dash_ended: bool,
    lost_at: Option<f64>,
    preaim_err: Option<f64>,
    flash: f32,
    crouch: bool,
    /// Peek drills: lane state.
    peek: Option<peeks::PeekRun>,
    /// When this bot (by real, undelayed position) first saw the player this engagement.
    seen_at: Option<f64>,
    /// Pose the player sees and hits (delayed in the peeker's advantage drill).
    shown: DVec3,
    shown_crouch: bool,
    /// Recent (time, feet, crouch) poses for the view delay.
    hist: VecDeque<(f64, DVec3, bool)>,
    /// Overwatch hitscan drills: archetype, health, ability and lane state.
    ow: Option<overwatch::OwBot>,
}

#[derive(Debug, Clone, Copy)]
struct Projectile {
    pos: DVec3,
    vel: DVec3,
    life: f64,
}

#[derive(Debug, Clone, Default)]
struct Stats {
    shots: u32,
    hits: u32,
    head_hits: u32,
    moving_shots: u32,
    points: f64,
    reaction: Vec<f64>,
    overshoot_engagements: u32,
    overshoots: u32,
    track_time: f64,
    on_target: f64,
    stop_to_shot: Vec<f64>,
    peeks: u32,
    first_heads: u32,
    preaim_err: Vec<f64>,
    preaim_score: Vec<f64>,
    flicks: u32,
    flick_hits: u32,
    reacquire: Vec<f64>,
    vert_err: f64,
    lead_err: Vec<f64>,
    move_shots: u32,
    move_hits: u32,
    deaths: u32,
    real_peeks: u32,
    real_kills: u32,
    baits: u32,
    bait_shot: u32,
    hold_gap_err: Vec<f64>,
    holder_kills: u32,
    multi_exposed: u32,
    place_time: f64,
    pitch_err: f64,
    floor_time: f64,
    chest_time: f64,
    glue_sq: f64,
    reversal: Vec<f64>,
    smooth_sq: f64,
    smooth_t: f64,
    exposures: u32,
    exposures_hit: u32,
    switch_t: Vec<f64>,
    kills: u32,
    last_kill: Option<f64>,
    vis_time: f64,
}

#[derive(Debug, Clone)]
pub struct Drill {
    kind: DrillKind,
    profile: GameProfile,
    hitbox: Hitbox,
    level: u8,
    rng: SmallRng,
    duration: f64,
    elapsed: f64,
    player: Mover,
    bots: Vec<Bot>,
    projectiles: Vec<Projectile>,
    targets: Vec<TargetState>,
    cover: Vec<(DVec3, DVec3)>,
    corners: Vec<(DVec3, f64)>,
    last_corner: usize,
    respawn_at: f64,
    next_id: u64,
    last_shot: f64,
    last_aim: Ray,
    /// Recoil offset applied to shots (yaw, pitch) in degrees.
    recoil: DVec2,
    /// Valorant: player exceeded the still threshold since the current target spawned.
    moved_since_spawn: bool,
    /// Valorant: elapsed time when speed last dropped under the still threshold.
    still_since: Option<f64>,
    /// Pending reaction start (target became visible, no shot / on-target yet).
    react_from: Option<f64>,
    /// Angle hold: next shot is the first of this peek.
    first_pending: bool,
    /// Fixed-step time not yet simulated.
    acc: f64,
    peek_params: Option<PeekParams>,
    /// Slice the pie: this round already flagged two angles seeing the player.
    multi_flagged: bool,
    /// Overwatch hitscan drills: data, weapon and arena.
    ow: Option<overwatch::OwState>,
    custom: DrillCustomConfig,
    stats: Stats,
}

/// Head centre height and body capsule height for a standing or crouched bot.
fn hb_heights(h: Hitbox, crouch: bool) -> (f64, f64) {
    match h.crouch_head_y {
        Some(cy) if crouch => (cy, h.body_height * cy / h.head_y),
        _ => (h.head_y, h.body_height),
    }
}

fn mean(v: &[f64]) -> Option<f64> {
    (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
}

fn pct(n: f64, d: f64) -> Option<f64> {
    (d > 0.0).then(|| 100.0 * n / d)
}

fn ground_at(yaw_deg: f64, dist: f64) -> DVec3 {
    let y = yaw_deg.to_radians();
    DVec3::new(dist * y.sin(), 0.0, -dist * y.cos())
}

fn flat(v: DVec3) -> DVec2 {
    DVec2::new(v.x, v.z)
}

/// Flip strafe direction on timer or when too far from home. Returns true on a flip.
fn strafe(b: &mut Bot, rng: &mut SmallRng, lo: f64, hi: f64, range: f64) -> bool {
    let mut flipped = false;
    if b.timer <= 0.0 {
        b.wish = DVec2::new(if b.wish.x > 0.0 { -1.0 } else { 1.0 }, 0.0);
        b.timer = rng.random_range(lo..=hi);
        flipped = true;
    }
    let off = b.mover.pos.x - b.home.x;
    if off.abs() > range && off * b.wish.x >= 0.0 {
        b.wish = DVec2::new(-off.signum(), 0.0);
        flipped = true;
    }
    flipped
}

const JIGGLE_HIDE_X: f64 = 1.0;
const PROJECTILE_RADIUS: f64 = 0.1;
const PROJECTILE_INTERVAL: f64 = 0.45;

impl Drill {
    /// `level` is clamped to 1..=MAX_LEVEL; `duration` in seconds (min 5).
    pub fn new(kind: DrillKind, profile: GameProfile, level: u8, seed: u64, duration: f64) -> Self {
        let level = level.clamp(1, MAX_LEVEL);
        let eye = DVec3::new(0.0, EYE_HEIGHT, 0.0);
        let mut d = Self {
            kind,
            hitbox: profile.hitbox(),
            profile,
            level,
            rng: SmallRng::seed_from_u64(seed),
            duration: if duration.is_finite() {
                duration.max(5.0)
            } else {
                60.0
            },
            elapsed: 0.0,
            player: Mover::new(DVec3::ZERO),
            bots: Vec::new(),
            projectiles: Vec::new(),
            targets: Vec::new(),
            cover: Vec::new(),
            corners: Vec::new(),
            last_corner: usize::MAX,
            respawn_at: 0.5,
            next_id: 1,
            last_shot: f64::NEG_INFINITY,
            last_aim: Ray::new(eye, DVec3::NEG_Z),
            recoil: DVec2::ZERO,
            moved_since_spawn: false,
            still_since: Some(0.0),
            react_from: None,
            first_pending: false,
            acc: 0.0,
            peek_params: None,
            multi_flagged: false,
            ow: None,
            custom: DrillCustomConfig::default(),
            stats: Stats::default(),
        };
        d.peek_params = d.profile.peek_params();
        d.init_ow();
        d.build_cover();
        d.rebuild_targets();
        d
    }

    fn build_cover(&mut self) {
        let wall = |x0: f64, x1: f64, z0: f64, z1: f64| {
            (
                DVec3::new(x0.min(x1), 0.0, z0.min(z1)),
                DVec3::new(x0.max(x1), 2.5, z0.max(z1)),
            )
        };
        match self.kind {
            k if k.is_peek() || k.is_holder() || k == DrillKind::ElevationPreAim => {
                self.build_peek_cover();
            }
            k if k.is_ow() => self.build_ow_cover(),
            DrillKind::JiggleDuel => self.cover = vec![wall(0.5, 6.0, -16.0, -12.0)],
            DrillKind::PreAimWalk => {
                let n = self.kind.knob_value(self.level) as usize;
                for i in 0..n {
                    let yaw = -30.0 + 60.0 * i as f64 / (n - 1).max(1) as f64;
                    let c = ground_at(yaw, 16.0);
                    let s = if yaw >= 0.0 { 1.0 } else { -1.0 };
                    self.cover
                        .push(wall(c.x + s * 0.6, c.x + s * 2.8, c.z + 0.4, c.z + 2.4));
                    self.corners.push((c, s));
                }
            }
            _ => {}
        }
    }

    pub fn kind(&self) -> DrillKind {
        self.kind
    }
    pub fn level(&self) -> u8 {
        self.level
    }
    pub fn profile(&self) -> &GameProfile {
        &self.profile
    }
    /// Game whose profile this run uses (differs from `kind().game()` for General drills).
    pub fn game(&self) -> Game {
        self.profile.game
    }
    pub fn elapsed(&self) -> f64 {
        self.elapsed
    }
    pub fn duration(&self) -> f64 {
        self.duration
    }
    pub fn is_finished(&self) -> bool {
        self.elapsed >= self.duration
    }
    /// Player eye (camera position).
    pub fn eye(&self) -> DVec3 {
        let crouch_y = self.hitbox.crouch_head_y.unwrap_or(1.15);
        self.player.pos + DVec3::Y * self.player.eye_height(EYE_HEIGHT, crouch_y)
    }
    pub fn player_speed(&self) -> f64 {
        self.player.horizontal_speed()
    }
    /// Current recoil offset of shots vs crosshair, degrees (yaw, pitch). Multi-tap only.
    pub fn recoil_offset_deg(&self) -> DVec2 {
        self.recoil
    }
    /// Bots as render/hit-test targets (body id + head id+1 per bot), plus in-flight
    /// projectiles as small tinted spheres (ids from u64::MAX down; draw only).
    pub fn targets(&self) -> &[TargetState] {
        &self.targets
    }
    /// Cover boxes (min, max); shots and visibility respect them.
    pub fn cover(&self) -> &[(DVec3, DVec3)] {
        &self.cover
    }
    /// Apply runtime customization (strafe speed, target size, movement bounds & boundary walls).
    pub fn with_custom(mut self, custom: DrillCustomConfig) -> Self {
        self.custom = custom;
        self.rebuild_targets();
        self
    }

    pub fn set_custom(&mut self, custom: DrillCustomConfig) {
        self.custom = custom;
        self.rebuild_targets();
    }

    pub fn custom(&self) -> DrillCustomConfig {
        self.custom
    }

    /// Visible room bounds `[min, max]` for the renderer, matching the player's OpenArena limits.
    pub fn arena_bounds(&self) -> ([f32; 3], [f32; 3]) {
        (DRILL_ARENA_MIN, DRILL_ARENA_MAX)
    }

    /// Visible boundary walls for `WalledZone` mode so the player never hits an invisible barrier.
    fn boundary_wall_boxes(&self) -> Vec<(DVec3, DVec3)> {
        if self.custom.bounds_mode != PlayerBoundsMode::WalledZone
            || !self.custom.show_boundary_walls
        {
            return Vec::new();
        }
        let (lo, hi) = self.player_box();
        let pad = DRILL_PLAYER_RADIUS;
        let t = 0.16;
        let x0 = lo.x - pad;
        let x1 = hi.x + pad;
        let z0 = lo.y - pad;
        let z1 = hi.y + pad;
        let side_h = 2.4;
        let front_rail_h = 0.95; // low rail on the target-facing side so bots remain visible
        vec![
            // Left boundary wall
            (DVec3::new(x0 - t, 0.0, z0 - t), DVec3::new(x0, side_h, z1 + t)),
            // Right boundary wall
            (DVec3::new(x1, 0.0, z0 - t), DVec3::new(x1 + t, side_h, z1 + t)),
            // Back boundary wall (+z)
            (DVec3::new(x0, 0.0, z1), DVec3::new(x1, side_h, z1 + t)),
            // Front low rail (-z)
            (DVec3::new(x0, 0.0, z0 - t), DVec3::new(x1, front_rail_h, z0)),
        ]
    }

    pub fn cover_meshes(&self) -> Vec<BrushMesh> {
        let mut meshes: Vec<BrushMesh> = self.cover.iter().map(|&(a, b)| box_mesh(a, b)).collect();
        for (a, b) in self.boundary_wall_boxes() {
            meshes.push(box_mesh(a, b));
        }
        meshes
    }

    fn is_valorant(&self) -> bool {
        self.profile.moving_penalty.is_some()
    }

    /// Head centre height and body capsule height for a standing or crouched bot.
    fn heights(&self, crouch: bool) -> (f64, f64) {
        hb_heights(self.hitbox, crouch)
    }
    fn head(&self, b: &Bot) -> DVec3 {
        b.shown + DVec3::Y * hb_heights(self.hb(b), b.shown_crouch).0
    }
    fn body_center(&self, b: &Bot) -> DVec3 {
        b.shown + DVec3::Y * (hb_heights(self.hb(b), b.shown_crouch).1 * 0.5)
    }

    /// Where a projectile fired now meets the bot's body centre at its current velocity.
    fn lead_point(&self, b: &Bot) -> DVec3 {
        let speed = self.profile.projectile_speed.unwrap_or(40.0);
        let eye = self.eye();
        let mut p = self.body_center(b);
        for _ in 0..4 {
            let t = (p - eye).length() / speed;
            p = self.body_center(b) + b.mover.vel * t;
        }
        p
    }

    fn blocked(&self, from: DVec3, to: DVec3) -> bool {
        let d = to - from;
        let len = d.length();
        self.cover
            .iter()
            .any(|&(mn, mx)| intersect_aabb(from, d, mn, mx).is_some_and(|t| t < len - 1e-6))
    }

    /// Any of the head or body centre or their left/right edges (as seen from `from`) is
    /// in line of sight, so a body edge past a corner counts as visible.
    fn sees(&self, from: DVec3, feet: DVec3, crouch: bool) -> bool {
        self.sees_points(from, feet, crouch, true)
    }

    /// `edges = false`: head or body centre only (a holder noticing a peeker).
    fn sees_points(&self, from: DVec3, feet: DVec3, crouch: bool, edges: bool) -> bool {
        self.sees_hb(from, feet, crouch, edges, self.hitbox)
    }

    fn sees_hb(&self, from: DVec3, feet: DVec3, crouch: bool, edges: bool, h: Hitbox) -> bool {
        let (hy, bh) = hb_heights(h, crouch);
        let side = flat(feet - from).perp().normalize_or_zero();
        let side = DVec3::new(side.x, 0.0, side.y);
        [
            (hy, 0.0),
            (hy, h.head_radius * 0.9),
            (hy, -h.head_radius * 0.9),
            (bh * 0.5, 0.0),
            (bh * 0.6, h.body_radius * 0.9),
            (bh * 0.6, -h.body_radius * 0.9),
        ]
        .iter()
        .filter(|p| edges || p.1 == 0.0)
        .any(|&(y, off)| !self.blocked(from, feet + DVec3::Y * y + side * off))
    }

    fn visible(&self, b: &Bot) -> bool {
        self.sees_hb(self.eye(), b.shown, b.shown_crouch, true, self.hb(b))
    }

    /// Nearest bot hit by the ray within `max_t` (cover-aware), radii inflated by `pad`.
    fn raycast_padded(&self, ray: &Ray, pad: f64, max_t: f64) -> Option<(usize, HitZone)> {
        let mut best: Option<(usize, HitZone, f64)> = None;
        for (i, b) in self.bots.iter().enumerate() {
            let h = self.hb(b);
            let head = intersect_sphere(ray.origin, ray.dir, self.head(b), h.head_radius + pad)
                .map(|t| (HitZone::Head, t));
            let bh = hb_heights(h, b.shown_crouch).1;
            let body = intersect_capsule(
                ray.origin,
                ray.dir,
                b.shown + DVec3::Y * h.body_radius,
                b.shown + DVec3::Y * (bh - h.body_radius),
                h.body_radius + pad,
            )
            .map(|t| (HitZone::Body, t));
            let hit = match (head, body) {
                (Some(a), Some(b)) => Some(if a.1 <= b.1 { a } else { b }),
                (a, b) => a.or(b),
            };
            if let Some((zone, t)) = hit
                && t <= max_t
                && best.is_none_or(|(_, _, bt)| t < bt)
            {
                best = Some((i, zone, t));
            }
        }
        let (i, zone, t) = best?;
        let blocked = self
            .cover
            .iter()
            .any(|&(mn, mx)| intersect_aabb(ray.origin, ray.dir, mn, mx).is_some_and(|c| c < t));
        (!blocked).then_some((i, zone))
    }

    fn raycast(&self, ray: &Ray) -> Option<(usize, HitZone)> {
        self.raycast_padded(ray, 0.0, f64::INFINITY)
    }

    fn new_bot(&mut self, feet: DVec3, life: f64) -> Bot {
        let id = self.next_id;
        self.next_id += 2;
        Bot {
            id,
            mover: Mover::on_floor(feet),
            hp: 1,
            expires: self.elapsed + life,
            visible_since: None,
            shot_at: false,
            approach: None,
            overshot: false,
            wish: DVec2::ZERO,
            timer: 0.0,
            phase: 0,
            home: feet,
            aux: feet,
            dash_ended: false,
            lost_at: None,
            preaim_err: None,
            flash: 0.0,
            crouch: false,
            peek: None,
            seen_at: None,
            shown: feet,
            shown_crouch: false,
            hist: VecDeque::new(),
            ow: None,
        }
    }

    /// Engagement over (kill, timeout, retreat): fold per-engagement stats.
    fn end_engagement(&mut self, i: usize) {
        let b = &mut self.bots[i];
        if b.approach.is_some() {
            self.stats.overshoot_engagements += 1;
            self.stats.overshoots += u32::from(b.overshot);
        }
        // First-shot head % is per real peek: a bait should not be shot at all.
        let bait = b.peek.as_ref().is_some_and(|r| r.bait);
        if b.visible_since.is_some() && self.kind.is_peek() && !bait {
            self.stats.peeks += 1;
        }
        if let Some(run) = &mut b.peek {
            if run.seen {
                if run.bait {
                    self.stats.baits += 1;
                    self.stats.bait_shot += u32::from(run.shot_at_bait);
                } else {
                    self.stats.real_peeks += 1;
                }
            }
            run.seen = false;
            run.shot_at_bait = false;
        }
        b.seen_at = None;
        if b.preaim_err.take().is_some() {
            self.stats.preaim_score.push(0.0); // appeared but not killed
        }
        b.approach = None;
        b.overshot = false;
        b.visible_since = None;
        b.shot_at = false;
        self.first_pending = false;
    }

    fn remove_bot(&mut self, i: usize, gap: f64) {
        self.end_engagement(i);
        self.bots.remove(i);
        if self.bots.is_empty() {
            self.respawn_at = self.elapsed + gap;
            self.react_from = None;
        }
    }

    pub fn tick(&mut self, dt: f64, input: &DrillInput) {
        if self.is_finished() || !(dt.is_finite() && dt > 0.0) {
            return;
        }
        let dt = dt.min(0.1);
        self.last_aim = input.aim;
        match self.profile.tick_hz {
            Some(hz) => {
                let h = 1.0 / hz;
                self.acc += dt;
                while self.acc >= h && !self.is_finished() {
                    self.acc -= h;
                    self.step(h, input);
                }
            }
            None => self.step(dt, input),
        }
        self.observe(dt, input);
        self.rebuild_targets();
    }

    /// One simulation step (fixed at `tick_hz` when the profile sets one).
    fn step(&mut self, dt: f64, input: &DrillInput) {
        self.elapsed += dt;
        // Player movement, keys relative to aim yaw.
        let f = flat(input.aim.dir).normalize_or(DVec2::NEG_Y);
        let r = DVec2::new(-f.y, f.x);
        let axis = |p: bool, n: bool| f64::from(u8::from(p)) - f64::from(u8::from(n));
        let wish = f * axis(input.forward, input.back) + r * axis(input.right, input.left);
        let jump = input.jump && self.kind.game() == Game::Overwatch;
        self.player
            .step_with_crouch(dt, wish, jump, input.crouch, &self.profile.movement);
        let (lo, hi) = self.player_box();
        for (p, v, lo, hi) in [
            (&mut self.player.pos.x, &mut self.player.vel.x, lo.x, hi.x),
            (&mut self.player.pos.z, &mut self.player.vel.z, lo.y, hi.y),
        ] {
            if *p < lo || *p > hi {
                *p = p.clamp(lo, hi);
                *v = 0.0;
            }
        }
        // Resolve solid AABB collision against cover walls so the player slides along them
        // instead of clipping through cover in OpenArena mode.
        let pad = DRILL_PLAYER_RADIUS;
        for &(mn, mx) in &self.cover {
            if self.player.pos.y + EYE_HEIGHT < mn.y || self.player.pos.y > mx.y {
                continue;
            }
            let min_bx = mn.x - pad;
            let max_bx = mx.x + pad;
            let min_bz = mn.z - pad;
            let max_bz = mx.z + pad;
            if self.player.pos.x > min_bx
                && self.player.pos.x < max_bx
                && self.player.pos.z > min_bz
                && self.player.pos.z < max_bz
            {
                let dx_lo = self.player.pos.x - min_bx;
                let dx_hi = max_bx - self.player.pos.x;
                let dz_lo = self.player.pos.z - min_bz;
                let dz_hi = max_bz - self.player.pos.z;
                let min_pen = dx_lo.min(dx_hi).min(dz_lo).min(dz_hi);
                if (min_pen - dx_lo).abs() < 1e-12 {
                    self.player.pos.x = min_bx;
                    self.player.vel.x = self.player.vel.x.min(0.0);
                } else if (min_pen - dx_hi).abs() < 1e-12 {
                    self.player.pos.x = max_bx;
                    self.player.vel.x = self.player.vel.x.max(0.0);
                } else if (min_pen - dz_lo).abs() < 1e-12 {
                    self.player.pos.z = min_bz;
                    self.player.vel.z = self.player.vel.z.min(0.0);
                } else {
                    self.player.pos.z = max_bz;
                    self.player.vel.z = self.player.vel.z.max(0.0);
                }
            }
        }
        if let Some(mp) = self.profile.moving_penalty {
            if self.player.horizontal_speed() > mp.still_speed {
                self.moved_since_spawn = true;
                self.still_since = None;
            } else if self.still_since.is_none() {
                self.still_since = Some(self.elapsed);
            }
        }
        if let Some(rc) = self.profile.recoil {
            self.recoil *= (-rc.recovery_per_s * dt).exp();
        }

        self.update_bots(dt);
        self.fire_held(dt, input);
        self.step_projectiles(dt);
        self.sync_shown();
    }

    /// Player feet limits (min, max) on the ground plane (x, z).
    pub fn player_box(&self) -> (DVec2, DVec2) {
        match self.custom.bounds_mode {
            PlayerBoundsMode::OpenArena => {
                let pad = DRILL_PLAYER_RADIUS;
                (
                    DVec2::new(f64::from(DRILL_ARENA_MIN[0]) + pad, f64::from(DRILL_ARENA_MIN[2]) + pad),
                    DVec2::new(f64::from(DRILL_ARENA_MAX[0]) - pad, f64::from(DRILL_ARENA_MAX[2]) - pad),
                )
            }
            PlayerBoundsMode::WalledZone => {
                if self.kind.is_holder() {
                    (DVec2::new(-0.3, -0.8), DVec2::new(3.0, 1.0))
                } else {
                    (-PLAYER_BOX, PLAYER_BOX)
                }
            }
        }
    }

    /// Record poses and pick what the player sees: `delay` seconds old in the peeker's
    /// advantage drill, current otherwise.
    fn sync_shown(&mut self) {
        let delay = self.view_delay();
        let now = self.elapsed;
        for b in &mut self.bots {
            if delay <= 0.0 {
                b.shown = b.mover.pos;
                b.shown_crouch = b.crouch;
                continue;
            }
            b.hist.push_back((now, b.mover.pos, b.crouch));
            while b.hist.len() > 1 && b.hist[1].0 <= now - delay {
                b.hist.pop_front();
            }
            let (_, pos, crouch) = b.hist[0];
            b.shown = pos;
            b.shown_crouch = crouch;
        }
    }

    fn view_delay(&self) -> f64 {
        if self.kind == DrillKind::PeekersAdvantage {
            self.kind.knob_value(self.level)
        } else {
            0.0
        }
    }

    fn update_bots(&mut self, dt: f64) {
        for b in &mut self.bots {
            b.flash = (b.flash - dt as f32).max(0.0);
        }
        let mut i = 0;
        while i < self.bots.len() {
            if self.elapsed >= self.bots[i].expires {
                self.remove_bot(i, 0.4);
            } else {
                i += 1;
            }
        }
        if self.bots.is_empty() && self.elapsed >= self.respawn_at {
            self.spawn();
        }
        if self.kind.is_peek() {
            self.update_peekers(dt);
            return;
        }
        if self.kind.is_ow() {
            self.update_ow(dt);
            return;
        }
        if self.kind.is_holder() {
            self.update_holders(dt);
            return;
        }
        let m = self.profile.movement;
        let knob = self.kind.knob_value(self.level);
        let mut gone = Vec::new();
        let mut hid = Vec::new();
        for i in 0..self.bots.len() {
            let rng = &mut self.rng;
            let b = &mut self.bots[i];
            b.timer -= dt;
            let mut params = m;
            params.run_speed *= self.custom.sanitized_strafe_speed_scale();
            let (wish, jump) = match self.kind {
                DrillKind::CounterStrafeClick | DrillKind::MicroFlick | DrillKind::MultiTap => {
                    (DVec2::ZERO, false)
                }
                DrillKind::ProjectileLead => {
                    strafe(b, rng, 0.5, 1.2, 5.0);
                    (b.wish, false)
                }
                DrillKind::FlickTrack => {
                    strafe(b, rng, 0.5, 1.1, 4.0);
                    (b.wish, false)
                }
                DrillKind::JumpStrafeDuel => {
                    let flipped = strafe(b, rng, knob, knob * 2.0, 4.0);
                    (b.wish, flipped && rng.random_bool(0.5))
                }
                DrillKind::JiggleDuel => {
                    let x = b.mover.pos.x;
                    let w = match b.phase {
                        0 => {
                            if b.timer <= 0.0 {
                                b.phase = 1;
                                b.timer = knob * rng.random_range(0.8..1.2);
                            }
                            DVec2::ZERO
                        }
                        1 => {
                            if b.timer <= 0.0 || x < -1.5 {
                                b.phase = 2;
                            }
                            DVec2::NEG_X
                        }
                        _ => {
                            if x >= JIGGLE_HIDE_X {
                                b.phase = 0;
                                b.timer = rng.random_range(0.15..0.6);
                                hid.push(i);
                                DVec2::ZERO
                            } else {
                                DVec2::X
                            }
                        }
                    };
                    (w, false)
                }
                DrillKind::PreAimWalk | DrillKind::ElevationPreAim => {
                    let pos = b.mover.pos;
                    let to = |p: DVec3| flat(p - pos);
                    let w = match b.phase {
                        0 => {
                            if b.timer <= 0.0 {
                                b.phase = 1;
                            }
                            DVec2::ZERO
                        }
                        1 => {
                            if to(b.aux).length() < 0.35 {
                                b.phase = 2;
                                b.timer = 1.5;
                                DVec2::ZERO
                            } else {
                                to(b.aux).normalize()
                            }
                        }
                        2 => {
                            if b.timer <= 0.0 {
                                b.phase = 3;
                            }
                            DVec2::ZERO
                        }
                        _ => {
                            if to(b.home).length() < 0.3 {
                                gone.push(i);
                                DVec2::ZERO
                            } else {
                                to(b.home).normalize()
                            }
                        }
                    };
                    (w, false)
                }
                _ => (DVec2::ZERO, false),
            };
            b.mover.step(dt, wish, jump, &params);
        }
        // A jiggle back behind cover ends that engagement: the next peek starts a fresh
        // reaction and overshoot, not one left running while it hid.
        for i in hid {
            self.end_engagement(i);
            self.react_from = None;
        }
        for i in gone.into_iter().rev() {
            let gap = self.rng.random_range(0.4..1.2);
            self.remove_bot(i, gap);
        }
    }

    fn spawn(&mut self) {
        let knob = self.kind.knob_value(self.level);
        let (ay, _) = look_angles(self.last_aim.dir);
        let ay = ay.to_degrees();
        // Flick angles are measured from the player, who may have strafed off the origin.
        let here = DVec3::new(self.player.pos.x, 0.0, self.player.pos.z);
        let side = if self.rng.random_bool(0.5) { 1.0 } else { -1.0 };
        match self.kind {
            DrillKind::CounterStrafeClick => {
                let feet = ground_at(
                    self.rng.random_range(-20.0..20.0),
                    self.rng.random_range(12.0..18.0),
                );
                let b = self.new_bot(feet, knob);
                self.bots.push(b);
                self.moved_since_spawn = false;
            }
            DrillKind::MicroFlick => {
                let mut yaw = ay + side * self.rng.random_range(2.0..10.0);
                if yaw.abs() > 40.0 {
                    yaw = 2.0 * ay - yaw; // flip to the other side to stay in front
                }
                let feet = ground_at(yaw, self.rng.random_range(12.0..20.0)) + here;
                let b = self.new_bot(feet, knob);
                self.bots.push(b);
            }
            DrillKind::MultiTap => {
                // Fixed wave size; the knob shrinks the time to clear it. More targets per
                // wave would raise points/min as the level rises (less respawn idle).
                let n = MULTI_TAP_WAVE;
                for i in 0..n {
                    let yaw = -25.0
                        + 50.0 * i as f64 / (n - 1).max(1) as f64
                        + self.rng.random_range(-3.0..3.0);
                    let feet = ground_at(yaw, self.rng.random_range(14.0..20.0));
                    let b = self.new_bot(feet, knob);
                    self.bots.push(b);
                }
            }
            DrillKind::JiggleDuel => {
                let mut b = self.new_bot(DVec3::new(JIGGLE_HIDE_X, 0.0, -17.0), f64::INFINITY);
                b.timer = self.rng.random_range(0.3..1.0);
                self.bots.push(b);
            }
            k if k.is_peek() => self.spawn_peeker(),
            k if k.is_holder() => self.spawn_holders(),
            DrillKind::PreAimWalk | DrillKind::ElevationPreAim => {
                let n = self.corners.len();
                let mut k = self.rng.random_range(0..n);
                if k == self.last_corner && n > 1 {
                    k = (k + 1) % n;
                }
                self.last_corner = k;
                let (c, s) = self.corners[k];
                let mut b = self.new_bot(c + DVec3::new(s * 1.7, 0.0, -0.6), f64::INFINITY);
                b.aux = c;
                b.timer = self.rng.random_range(0.6..1.8);
                self.bots.push(b);
            }
            k if k.is_ow() => self.spawn_ow(),
            DrillKind::FlickTrack => {
                let mut yaw = ay + side * self.rng.random_range(10.0..knob.max(12.0));
                if yaw.abs() > 60.0 {
                    yaw = 2.0 * ay - yaw;
                }
                let feet = ground_at(yaw, self.rng.random_range(10.0..14.0)) + here;
                let b = self.new_bot(feet, 2.5);
                self.bots.push(b);
                self.stats.flicks += 1;
            }
            DrillKind::ProjectileLead => {
                let feet = ground_at(self.rng.random_range(-20.0..20.0), knob) + here;
                let b = self.new_bot(feet, f64::INFINITY);
                self.bots.push(b);
            }
            DrillKind::JumpStrafeDuel => {
                let feet = ground_at(
                    self.rng.random_range(-15.0..15.0),
                    self.rng.random_range(10.0..14.0),
                );
                let mut b = self.new_bot(feet, f64::INFINITY);
                b.hp = 3;
                self.bots.push(b);
            }
            _ => {}
        }
    }

    fn step_projectiles(&mut self, dt: f64) {
        let mut k = 0;
        while k < self.projectiles.len() {
            let p = self.projectiles[k];
            let len = p.vel.length() * dt;
            let ray = Ray::new(p.pos, p.vel);
            let wall = self
                .cover
                .iter()
                .filter_map(|&(mn, mx)| intersect_aabb(p.pos, p.vel, mn, mx))
                .fold(f64::INFINITY, f64::min);
            if let Some((i, zone)) = self.raycast_padded(&ray, PROJECTILE_RADIUS, len.min(wall)) {
                self.projectiles.swap_remove(k);
                self.register_hit(i, zone);
                self.stats.points += if zone == HitZone::Head { 2.0 } else { 1.0 };
                self.remove_bot(i, 0.5);
                continue;
            }
            let pr = &mut self.projectiles[k];
            pr.life -= dt;
            if wall <= len || pr.life <= 0.0 || pr.pos.y < 0.0 {
                self.projectiles.swap_remove(k);
                continue;
            }
            pr.pos += pr.vel * dt;
            k += 1;
        }
    }

    /// Per tick after movement: visibility, reaction start, tracking, overshoot.
    fn observe(&mut self, dt: f64, input: &DrillInput) {
        let eye = self.eye();
        let (ay, ap) = look_angles(input.aim.dir);
        let on = self.raycast(&input.aim).map(|(i, _)| i);
        let style = self.kind.style();
        let overshoot_on = self.kind != DrillKind::MultiTap;
        if self.kind.is_placement() {
            self.grade_placement(dt, input);
        }
        // Tracking time counts once per tick, however many bots are in view (brawl).
        let mut tracked = false;
        for i in 0..self.bots.len() {
            let vis = self.visible(&self.bots[i]);
            let head = self.head(&self.bots[i]);
            let hb = self.hb(&self.bots[i]);
            let (head_r, head_y) = (hb.head_radius, hb.head_y);
            let b = &mut self.bots[i];
            if !vis {
                continue;
            }
            if b.visible_since.is_none() {
                b.visible_since = Some(self.elapsed);
                if self.react_from.is_none() {
                    self.react_from = Some(self.elapsed);
                }
                if let Some(run) = &mut b.peek {
                    run.seen = true;
                    if let Some(g) = run.ideal_gap {
                        // Crosshair gap off the corner edge, positive into the open side.
                        let (cy, _) = look_angles(run.corner - eye);
                        let gap = wrap_pi(cy - ay) * run.side;
                        self.stats.hold_gap_err.push((gap - g).abs().to_degrees());
                    }
                }
                match self.kind {
                    k if k.is_peek() => self.first_pending = true,
                    DrillKind::PreAimWalk | DrillKind::ElevationPreAim => {
                        let err = input.aim.dir.angle_between(head - eye).to_degrees();
                        b.preaim_err = Some(err);
                        self.stats.preaim_err.push(err);
                    }
                    _ => {}
                }
            }
            let tracking = style == Style::Track || (style == Style::FlickTrack && b.phase == 1);
            if tracking {
                if !std::mem::replace(&mut tracked, true) {
                    self.stats.track_time += dt;
                }
                if self.kind == DrillKind::AerialTrack {
                    let pitch = |y: f64| look_angles(b.shown + DVec3::Y * y - eye).1;
                    let (lo, hi) = (pitch(0.0), pitch(head_y + head_r));
                    let err = (lo - ap).max(ap - hi).max(0.0);
                    self.stats.vert_err += err.to_degrees() * dt;
                }
                if on == Some(i) {
                    if input.fire {
                        self.stats.on_target += dt;
                    }
                    if style == Style::Track
                        && let Some(t) = self.react_from.take()
                    {
                        self.stats.reaction.push(self.elapsed - t);
                    }
                }
            }
            if b.dash_ended {
                b.dash_ended = false;
                if on == Some(i) {
                    self.stats.reacquire.push(0.0);
                } else {
                    b.lost_at = Some(self.elapsed);
                }
            } else if on == Some(i)
                && let Some(t) = b.lost_at.take()
            {
                self.stats.reacquire.push(self.elapsed - t);
            }
            let flicking = style == Style::Click || (style == Style::FlickTrack && b.phase == 0);
            if flicking && overshoot_on && !b.shot_at {
                let (ty, tp) = look_angles(head - eye);
                let d = DVec2::new(wrap_pi(ty - ay), tp - ap);
                let rad = (head_r / (head - eye).length().max(0.1)).atan();
                match b.approach {
                    None if d.length() > rad => b.approach = Some(d.normalize()),
                    Some(a) if d.dot(a) < -rad => b.overshot = true,
                    _ => {}
                }
            }
        }
        self.observe_ow(dt, input, on);
    }

    fn can_fire(&self) -> bool {
        let since = self.elapsed - self.last_shot + 1e-9;
        if let Some(w) = self.ow_weapon() {
            return since >= 1.0 / w.rate.max(1e-3);
        }
        match self.kind.style() {
            Style::Click => since >= HITSCAN_INTERVAL,
            Style::FlickTrack => {
                since >= HITSCAN_INTERVAL && self.bots.first().is_some_and(|b| b.phase == 0)
            }
            Style::Projectile => since >= PROJECTILE_INTERVAL,
            Style::Track => false,
        }
    }

    fn register_hit(&mut self, i: usize, zone: HitZone) {
        self.stats.hits += 1;
        if zone == HitZone::Head {
            self.stats.head_hits += 1;
        }
        self.bots[i].flash = 0.15;
        self.bots[i].shot_at = true;
    }

    /// Fire one shot along `aim`. Returns the zone hit (None = miss, ignored or cooldown;
    /// always None for projectiles, which resolve in later ticks).
    pub fn shoot(&mut self, aim: Ray) -> Option<HitZone> {
        if self.is_finished() || !self.can_fire() {
            return None;
        }
        if self.ow_weapon().is_some() {
            return self.shoot_ow(aim);
        }
        self.last_shot = self.elapsed;
        self.stats.shots += 1;
        if let Some(t) = self.react_from.take() {
            self.stats.reaction.push(self.elapsed - t);
        }
        let mut ray = aim;
        let mut still = true;
        let moving = self.kind == DrillKind::JumpStrafeDuel
            && (self.player.horizontal_speed() > MOVING_SPEED || !self.player.grounded);
        self.stats.move_shots += u32::from(moving);
        if let Some(mp) = self.profile.moving_penalty
            && self.player.horizontal_speed() > mp.still_speed
        {
            still = false;
            self.stats.moving_shots += 1;
            let (y, p) = look_angles(ray.dir);
            let ang = self.rng.random_range(0.0..std::f64::consts::TAU);
            let r = mp.spread_deg.to_radians() * self.rng.random_range(0.0_f64..1.0).sqrt();
            ray.dir = dir_from_angles(y + r * ang.cos(), p + r * ang.sin());
        }
        if self.kind == DrillKind::MultiTap
            && let Some(rc) = self.profile.recoil
        {
            let (y, p) = look_angles(ray.dir);
            ray.dir = dir_from_angles(
                y + self.recoil.x.to_radians(),
                p + self.recoil.y.to_radians(),
            );
            self.recoil.y += rc.pitch_kick_deg;
            if rc.yaw_jitter_deg > 0.0 {
                self.recoil.x += self
                    .rng
                    .random_range(-rc.yaw_jitter_deg..=rc.yaw_jitter_deg);
            }
        }
        if self.kind.style() == Style::Projectile {
            if let Some(b) = self.bots.first() {
                let ideal = self.lead_point(b) - self.eye();
                self.stats
                    .lead_err
                    .push(aim.dir.angle_between(ideal).to_degrees());
            }
            let speed = self.profile.projectile_speed.unwrap_or(40.0);
            self.projectiles.push(Projectile {
                pos: ray.origin,
                vel: ray.dir.normalize_or(DVec3::NEG_Z) * speed,
                life: 3.0,
            });
            return None;
        }
        let first = std::mem::take(&mut self.first_pending);
        if self.kind == DrillKind::BaitPunish {
            // Firing while a bait is out counts against trigger discipline.
            for k in 0..self.bots.len() {
                if self.visible(&self.bots[k])
                    && let Some(run) = &mut self.bots[k].peek
                    && run.bait
                {
                    run.shot_at_bait = true;
                }
            }
        }
        let (i, zone) = self.raycast(&ray)?;
        self.register_hit(i, zone);
        self.stats.move_hits += u32::from(moving);
        let head = zone == HitZone::Head;
        let pts = if head { 2.0 } else { 1.0 };
        match self.kind {
            DrillKind::CounterStrafeClick => {
                // Only a stopped shot after moving scores and kills.
                if !(still && self.moved_since_spawn) {
                    return Some(zone);
                }
                if let Some(t) = self.still_since {
                    self.stats.stop_to_shot.push(self.elapsed - t);
                }
                self.stats.points += pts;
                self.remove_bot(i, 0.4);
            }
            k if k.is_peek() => {
                let bait = self.bots[i].peek.as_ref().is_some_and(|r| r.bait);
                if bait && k == DrillKind::BaitPunish {
                    return Some(zone); // a hit bait is a false positive, not a kill
                }
                if !bait {
                    self.stats.first_heads += u32::from(first && head);
                    self.stats.real_kills += 1;
                }
                self.stats.points += pts;
                self.remove_bot(i, 0.8);
            }
            k if k.is_holder() => {
                if let Some(t) = self.still_since {
                    self.stats.stop_to_shot.push(self.elapsed - t);
                }
                self.stats.holder_kills += 1;
                self.stats.points += pts;
                self.remove_bot(i, 0.8);
            }
            DrillKind::MicroFlick => {
                self.stats.points += f64::from(u8::from(head));
                self.remove_bot(i, 0.25);
            }
            DrillKind::JiggleDuel => {
                self.stats.points += pts;
                self.remove_bot(i, 0.8);
            }
            DrillKind::MultiTap => {
                self.stats.points += pts;
                self.remove_bot(i, 0.6);
            }
            DrillKind::PreAimWalk | DrillKind::ElevationPreAim => {
                if let Some(err) = self.bots[i].preaim_err.take() {
                    self.stats
                        .preaim_score
                        .push((100.0 - 10.0 * err).clamp(0.0, 100.0));
                }
                self.stats.points += pts;
                let gap = self.rng.random_range(0.4..1.2);
                self.remove_bot(i, gap);
            }
            DrillKind::FlickTrack => {
                let b = &mut self.bots[i];
                b.phase = 1;
                b.expires = self.elapsed + 1.5;
                self.stats.flick_hits += 1;
            }
            DrillKind::JumpStrafeDuel => {
                let b = &mut self.bots[i];
                b.hp = b.hp.saturating_sub(if head { 2 } else { 1 });
                if b.hp == 0 {
                    self.stats.points += 1.0;
                    self.remove_bot(i, 0.8);
                }
            }
            _ => {}
        }
        Some(zone)
    }

    pub fn metrics(&self) -> DrillMetrics {
        let s = &self.stats;
        let style = self.kind.style();
        let shots = style != Style::Track || self.ow_weapon().is_some();
        let tracks = matches!(style, Style::Track | Style::FlickTrack);
        let ms = |v: &[f64]| mean(v).map(|x| x * 1000.0);
        let per_min = s.points * 60.0 / self.elapsed.max(1.0);
        let tot = pct(s.on_target, s.track_time);
        let only = |k: DrillKind, v: Option<f64>| if self.kind == k { v } else { None };
        let kill_pct = pct(f64::from(s.real_kills), f64::from(s.real_peeks));
        let fp = pct(f64::from(s.bait_shot), f64::from(s.baits));
        let duel = pct(
            f64::from(s.holder_kills),
            f64::from(s.holder_kills + s.deaths),
        );
        let place = |v: f64| (s.place_time > 0.0).then(|| v / s.place_time);
        let placement = |v: Option<f64>| if self.kind.is_placement() { v } else { None };
        let ow_peek = self.kind.is_ow_peek();
        let exposed = pct(f64::from(s.exposures_hit), f64::from(s.exposures));
        let ow_track = self.kind.is_ow() && style == Style::Track;
        let score = match self.kind {
            DrillKind::BaitPunish => kill_pct.unwrap_or(0.0) * (1.0 - fp.unwrap_or(0.0) / 100.0),
            k if k.is_peek() => kill_pct.unwrap_or(0.0),
            k if k.is_holder() => duel.unwrap_or(0.0),
            DrillKind::PreAimWalk | DrillKind::ElevationPreAim => {
                mean(&s.preaim_score).unwrap_or(0.0)
            }
            DrillKind::ReactiveStrafe | DrillKind::AerialTrack | DrillKind::BlinkReacquire => {
                tot.unwrap_or(0.0)
            }
            k if k.is_ow_peek() => exposed.unwrap_or(0.0),
            DrillKind::FlickTrack => {
                (pct(f64::from(s.flick_hits), f64::from(s.flicks)).unwrap_or(0.0)
                    + tot.unwrap_or(0.0))
                    / 2.0
            }
            _ => per_min,
        };
        DrillMetrics {
            level: self.level,
            score,
            shots: s.shots,
            hits: s.hits,
            reaction_ms: ms(&s.reaction),
            accuracy: if shots {
                pct(f64::from(s.hits), f64::from(s.shots))
            } else {
                None
            },
            head_pct: if shots {
                pct(f64::from(s.head_hits), f64::from(s.hits))
            } else {
                None
            },
            time_on_target_pct: if tracks { tot } else { None },
            // Not for Overwatch peeks: a bot crouching or strafing past a held crosshair
            // would read as the player's overshoot.
            overshoot_pct: if matches!(style, Style::Click | Style::FlickTrack)
                && self.kind != DrillKind::MultiTap
                && !ow_peek
            {
                pct(f64::from(s.overshoots), f64::from(s.overshoot_engagements))
            } else {
                None
            },
            moving_shots: self.is_valorant().then_some(s.moving_shots),
            first_shot_head_pct: if self.kind.is_peek() {
                pct(f64::from(s.first_heads), f64::from(s.peeks))
            } else if ow_peek {
                pct(f64::from(s.first_heads), f64::from(s.exposures))
            } else {
                None
            },
            stop_to_shot_ms: only(DrillKind::CounterStrafeClick, ms(&s.stop_to_shot)),
            preaim_error_deg: placement(mean(&s.preaim_err))
                .or(only(DrillKind::ScopedDuel, mean(&s.preaim_err))),
            reacquire_ms: only(DrillKind::BlinkReacquire, ms(&s.reacquire))
                .or(only(DrillKind::CoverDance, ms(&s.reacquire))),
            vertical_error_deg: only(
                DrillKind::AerialTrack,
                (s.track_time > 0.0).then(|| s.vert_err / s.track_time),
            )
            .or(only(
                DrillKind::HighGround,
                (s.vis_time > 0.0).then(|| s.vert_err / s.vis_time),
            )),
            lead_error_deg: only(DrillKind::ProjectileLead, mean(&s.lead_err)),
            moving_accuracy_pct: only(
                DrillKind::JumpStrafeDuel,
                pct(f64::from(s.move_hits), f64::from(s.move_shots)),
            ),
            deaths: (self.kind.is_peek() || self.kind.is_holder()).then_some(s.deaths),
            hold_gap_error_deg: only(DrillKind::PeekersAdvantage, mean(&s.hold_gap_err)),
            false_positive_pct: only(DrillKind::BaitPunish, fp),
            multi_exposures: (self.kind == DrillKind::SliceThePie).then_some(s.multi_exposed),
            head_plane_error_deg: placement(place(s.pitch_err)),
            floor_pct: placement(place(100.0 * s.floor_time)),
            chest_pct: placement(place(100.0 * s.chest_time)),
            corner_glue_rms_deg: placement(place(s.glue_sq).map(f64::sqrt)),
            reversal_ms: if ow_track { ms(&s.reversal) } else { None },
            smoothness_deg_s: if ow_track {
                (s.smooth_t > 0.0).then(|| (s.smooth_sq / s.smooth_t).sqrt())
            } else {
                None
            },
            exposure_hit_pct: if ow_peek { exposed } else { None },
            switch_ms: only(DrillKind::TargetSwitch, ms(&s.switch_t)),
            weapon: self.ow_weapon().map(|w| w.label.clone()),
        }
    }

    /// Ideal play for smoke runs/tests: aim point, keys, fire.
    pub fn autopilot(&self) -> AutoAction {
        if self.kind.is_peek() || self.kind.is_holder() {
            return self.autopilot_peeks();
        }
        let eye = self.eye();
        let style = self.kind.style();
        let target = if self.kind.is_ow_peek() {
            self.ow_target()
        } else if self.kind == DrillKind::MultiTap {
            self.bots.iter().min_by(|a, b| {
                let ang = |x: &Bot| self.last_aim.dir.angle_between(self.head(x) - eye);
                ang(a).total_cmp(&ang(b))
            })
        } else {
            self.bots.first()
        };
        let tracking =
            |b: &Bot| style == Style::Track || (style == Style::FlickTrack && b.phase == 1);
        let aim_point = target.map(|b| {
            if style == Style::Projectile {
                self.lead_point(b)
            } else if self.kind.is_ow_peek() {
                self.ow_aim_point(b)
            } else if tracking(b) && self.kind.is_ow() {
                self.track_point(b)
            } else if tracking(b) {
                self.body_center(b)
            } else {
                self.head(b)
            }
        });
        let dir = aim_point.map_or(self.last_aim.dir, |p| p - eye);
        let mut input = DrillInput {
            forward: false,
            back: false,
            left: false,
            right: false,
            jump: false,
            crouch: false,
            fire: target.is_some_and(tracking),
            aim: Ray::new(eye, dir),
        };
        let still = self
            .profile
            .moving_penalty
            .is_none_or(|mp| self.player.horizontal_speed() <= mp.still_speed);
        if self.kind == DrillKind::CounterStrafeClick && target.is_some() {
            if !self.moved_since_spawn {
                let v = self.player.vel.x;
                input.right = if v.abs() > 0.01 {
                    v > 0.0
                } else {
                    self.player.pos.x <= 0.0
                };
                input.left = !input.right;
            } else if !still {
                // Counter-strafe: press against current velocity.
                input.left = self.player.vel.x > 0.0;
                input.right = !input.left;
            }
        }
        let ready = target.is_some_and(|b| {
            self.visible(b)
                && b.visible_since
                    .is_some_and(|t| self.elapsed - t >= AUTOPILOT_REACTION)
        });
        let shoot = ready
            && self.can_fire()
            && still
            && self.recoil.length() < 0.15
            && (self.kind != DrillKind::CounterStrafeClick || self.moved_since_spawn)
            && (!self.kind.is_ow_peek() || self.raycast(&input.aim).is_some());
        AutoAction { input, shoot }
    }

    fn rebuild_targets(&mut self) {
        self.targets.clear();
        for b in &self.bots {
            let h = self.hb(b);
            let (hy, bh) = hb_heights(h, b.shown_crouch);
            let (hp, max_hp) = self.ow_hp(b).unwrap_or((
                b.hp,
                if self.kind == DrillKind::JumpStrafeDuel {
                    3
                } else {
                    1
                },
            ));
            self.targets.push(TargetState {
                id: b.id,
                collider: Collider::Sphere {
                    center: b.shown + DVec3::Y * (bh * 0.5),
                    radius: h.body_radius,
                },
                archetype: BotArchetype::Pill {
                    radius: h.body_radius,
                    height: bh,
                },
                hit_flash_secs: b.flash,
                hp,
                max_hp,
                ..TargetState::default()
            });
            self.targets.push(TargetState {
                id: b.id + 1,
                collider: Collider::Sphere {
                    center: b.shown + DVec3::Y * hy,
                    radius: h.head_radius,
                },
                archetype: BotArchetype::Sphere,
                hit_flash_secs: b.flash,
                ..TargetState::default()
            });
        }
        for (k, p) in self.projectiles.iter().enumerate() {
            self.targets.push(TargetState {
                id: u64::MAX - k as u64,
                collider: Collider::Sphere {
                    center: p.pos,
                    radius: PROJECTILE_RADIUS,
                },
                mesh_tint: Some([1.0, 0.8, 0.2, 1.0]),
                ..TargetState::default()
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(kind: DrillKind) -> GameProfile {
        GameProfile::default_for(kind.game())
    }

    #[test]
    fn categories_group_each_game_without_mixing() {
        for g in Game::ALL {
            let cats = DrillCategory::for_game(g);
            assert!(cats.len() >= 2, "{g:?} needs 2+ categories");
            let total: usize = cats
                .iter()
                .map(|&c| DrillKind::for_game(g).filter(|k| k.category() == c).count())
                .sum();
            assert_eq!(total, DrillKind::for_game(g).count());
            for c in cats {
                for o in Game::ALL.into_iter().filter(|&o| o != g) {
                    assert!(!DrillCategory::for_game(o).contains(&c), "{c:?} shared");
                }
                assert!(!c.name().is_empty());
            }
        }
    }

    #[test]
    fn tags_and_playlists_cover_every_drill_once() {
        let mut seen = Vec::new();
        for t in DrillTag::ALL {
            let list = t.playlist();
            assert!(!list.is_empty() && !t.name().is_empty());
            for &k in list {
                assert_eq!(k.tag(), t, "{} in the wrong playlist", k.slug());
                assert!(!seen.contains(&k), "{} twice", k.slug());
                seen.push(k);
            }
        }
        assert_eq!(
            seen.len(),
            DrillKind::ALL.len(),
            "a drill is in no playlist"
        );
    }

    #[test]
    fn general_drills_run_on_either_profile_and_others_keep_their_own() {
        for k in DrillKind::ALL {
            for g in Game::ALL {
                let want = if k.tag() == DrillTag::General {
                    g
                } else {
                    k.game()
                };
                assert_eq!(k.profile_game(g), want, "{}", k.slug());
            }
        }
        for &k in DrillTag::General.playlist() {
            for g in Game::ALL {
                let mut d = Drill::new(k, GameProfile::default_for(g), 1, 9, 30.0);
                assert_eq!(d.game(), g);
                let dt = 1.0 / 120.0;
                while !d.is_finished() {
                    let a = d.autopilot();
                    d.tick(dt, &a.input);
                    if a.shoot {
                        d.shoot(a.input.aim);
                    }
                }
                let m = d.metrics();
                sane(&m);
                assert!(m.score > 50.0, "{} on {g:?}: {m:?}", k.slug());
            }
        }
    }

    fn run_autopilot(kind: DrillKind, level: u8, seed: u64) -> DrillMetrics {
        let mut d = Drill::new(kind, profile(kind), level, seed, 30.0);
        let dt = 1.0 / 120.0;
        while !d.is_finished() {
            let a = d.autopilot();
            d.tick(dt, &a.input);
            if a.shoot {
                d.shoot(a.input.aim);
            }
        }
        d.metrics()
    }

    fn sane(m: &DrillMetrics) {
        for v in [
            m.accuracy,
            m.head_pct,
            m.time_on_target_pct,
            m.overshoot_pct,
        ]
        .into_iter()
        .flatten()
        {
            assert!((0.0..=100.0).contains(&v), "pct out of range: {m:?}");
        }
        if let Some(r) = m.reaction_ms {
            assert!((0.0..2000.0).contains(&r), "reaction {m:?}");
        }
        assert!(m.score.is_finite() && m.score > 0.0, "score {m:?}");
    }

    #[test]
    fn every_drill_playable_by_autopilot() {
        for kind in DrillKind::ALL {
            for level in [1, MAX_LEVEL] {
                let m = run_autopilot(kind, level, 7);
                sane(&m);
                assert!(
                    m.score >= kind.target_score() * 0.5,
                    "{} L{level} score {} target {}: {m:?}",
                    kind.slug(),
                    m.score,
                    kind.target_score()
                );
            }
        }
    }

    #[test]
    fn fresh_and_unplayed_drills_report_finite_metrics() {
        // No time, shots or tracking yet: every metric is None/0, never NaN or inf.
        for kind in DrillKind::ALL {
            let mut d = Drill::new(kind, profile(kind), 1, 1, 5.0);
            for m in [d.metrics(), {
                let idle = input(Ray::new(d.eye(), DVec3::Y), false);
                while !d.is_finished() {
                    d.tick(1.0 / 60.0, &idle);
                }
                d.metrics()
            }] {
                assert!(m.score.is_finite(), "{}: {m:?}", kind.slug());
                for (_, v) in m.rows() {
                    assert!(!v.contains("NaN") && !v.contains("inf"), "{}", kind.slug());
                }
            }
        }
    }

    #[test]
    fn jiggle_reaction_restarts_each_peek() {
        // Regression: the jiggle bot never despawns, so a peek nobody shot at left the
        // reaction clock running through the hide and into the next peek.
        let k = DrillKind::JiggleDuel;
        let mut d = Drill::new(k, profile(k), 1, 3, 60.0);
        let mut peeks = 0;
        let mut was_vis = false;
        while !d.is_finished() && d.stats.shots == 0 {
            let a = d.autopilot();
            d.tick(1.0 / 120.0, &input(a.input.aim, false));
            let vis = d.bots.first().is_some_and(|b| d.visible(b));
            peeks += usize::from(vis && !was_vis);
            was_vis = vis;
            // Let two peeks go by, then shoot on the third.
            if peeks >= 3 && a.shoot {
                d.shoot(a.input.aim);
            }
        }
        let r = d.stats.reaction.first().copied().expect("shot fired");
        assert!(r < 0.5, "reaction {r}");
    }

    #[test]
    fn kind_tables_consistent() {
        for g in Game::ALL {
            assert!(DrillKind::for_game(g).count() > 0);
        }
        for k in DrillKind::ALL {
            assert_eq!(DrillKind::from_slug(k.slug()), Some(k));
            assert!(k.knob_value(1).is_finite() && k.knob_value(MAX_LEVEL).is_finite());
            assert!(!k.name().is_empty() && !k.purpose().is_empty() && !k.knob().is_empty());
        }
    }

    #[test]
    fn box_mesh_faces_point_outward() {
        let m = box_mesh(DVec3::new(-1.0, 0.0, -3.0), DVec3::new(1.0, 2.0, -2.0));
        assert_eq!(m.indices.len(), 36);
        for tri in m.indices.chunks(3) {
            let p = |i: u32| DVec3::from(m.vertices[i as usize].map(f64::from));
            let n = (p(tri[1]) - p(tri[0])).cross(p(tri[2]) - p(tri[0]));
            let nn = DVec3::from(m.normals[tri[0] as usize].map(f64::from));
            assert!(n.dot(nn) > 0.0);
        }
    }

    fn still_drill() -> Drill {
        Drill::new(
            DrillKind::CounterStrafeClick,
            profile(DrillKind::CounterStrafeClick),
            1,
            3,
            60.0,
        )
    }

    fn input(aim: Ray, right: bool) -> DrillInput {
        DrillInput {
            forward: false,
            back: false,
            left: false,
            right,
            jump: false,
            crouch: false,
            fire: false,
            aim,
        }
    }

    #[test]
    fn moving_shot_penalized_still_shot_not() {
        // Moving: shots counted as moving shots and never score.
        let mut d = still_drill();
        let mut scored_moving = 0.0;
        for _ in 0..600 {
            let a = d.autopilot();
            d.tick(1.0 / 120.0, &input(a.input.aim, true));
            if d.player_speed() > 2.0 {
                let before = d.stats.points;
                d.shoot(a.input.aim);
                scored_moving += d.stats.points - before;
            }
        }
        assert!(d.stats.moving_shots > 0);
        assert_eq!(scored_moving, 0.0);
        // Still and never moved: no moving shots, hits but no points (must move first).
        let mut d = still_drill();
        for _ in 0..600 {
            let a = d.autopilot();
            d.tick(1.0 / 120.0, &input(a.input.aim, false));
            d.shoot(a.input.aim);
        }
        let m = d.metrics();
        assert_eq!(m.moving_shots, Some(0));
        assert!(m.hits > 0);
        assert_eq!(m.score, 0.0);
    }

    #[test]
    fn counter_strafe_records_stop_to_shot() {
        let m = run_autopilot(DrillKind::CounterStrafeClick, 1, 11);
        let s = m.stop_to_shot_ms.expect("stop-to-shot recorded");
        assert!((0.0..1000.0).contains(&s), "{m:?}");
        assert_eq!(m.moving_shots, Some(0));
    }

    #[test]
    fn reactive_strafe_bot_moves_and_tracking_scores() {
        let m = run_autopilot(DrillKind::ReactiveStrafe, 5, 2);
        assert!(m.time_on_target_pct.unwrap() > 80.0, "{m:?}");
        assert!(
            m.accuracy.is_some() && m.moving_shots.is_none(),
            "rifle shots count"
        );
        // Not holding fire scores nothing.
        let k = DrillKind::ReactiveStrafe;
        let mut d = Drill::new(k, profile(k), 1, 2, 10.0);
        let mut xs = Vec::new();
        while !d.is_finished() {
            let mut a = d.autopilot();
            a.input.fire = false;
            d.tick(1.0 / 60.0, &a.input);
            if let Some(t) = d.targets().first() {
                xs.push(t.center().x);
            }
        }
        assert_eq!(d.metrics().score, 0.0);
        let (lo, hi) = xs
            .iter()
            .fold((f64::MAX, f64::MIN), |(a, b), &x| (a.min(x), b.max(x)));
        assert!(hi - lo > 2.0, "bot strafes");
    }

    #[test]
    fn bots_spawn_in_front_at_sane_distance() {
        for kind in DrillKind::ALL {
            let mut d = Drill::new(kind, profile(kind), MAX_LEVEL, 5, 30.0);
            let mut seen = 0;
            while !d.is_finished() {
                let a = d.autopilot();
                d.tick(1.0 / 60.0, &a.input);
                if a.shoot {
                    d.shoot(a.input.aim);
                }
                for b in &d.bots {
                    let v = b.mover.pos - d.player.pos;
                    let yaw = v.x.atan2(-v.z).to_degrees();
                    let dist = flat(v).length();
                    assert!(yaw.abs() <= 70.0, "{} yaw {yaw}", kind.slug());
                    // Long-range duels reach 50 m; flyers and ledges sit up to ~8 m high.
                    assert!((2.0..=55.0).contains(&dist), "{} dist {dist}", kind.slug());
                    assert!((0.0..9.0).contains(&b.mover.pos.y), "{} y", kind.slug());
                    seen += usize::from(d.visible(b));
                }
            }
            assert!(seen > 0, "{} never visible", kind.slug());
        }
    }

    #[test]
    fn harder_level_never_scores_higher_for_ideal_play() {
        // Level-up needs runs over a fixed target, so the knob must not inflate the score.
        for k in DrillKind::ALL {
            let avg = |lvl| (0..2).map(|s| run_autopilot(k, lvl, s).score).sum::<f64>() / 2.0;
            let (lo, hi) = (avg(1), avg(MAX_LEVEL));
            assert!(hi <= lo + 1.0, "{} L1 {lo} L{MAX_LEVEL} {hi}", k.slug());
        }
    }

    #[test]
    fn plan_metrics_for_vertical_lead_and_moving_duel() {
        let m = run_autopilot(DrillKind::AerialTrack, 5, 4);
        assert!(m.vertical_error_deg.unwrap() < 0.5, "{m:?}");
        // Aiming flat at the horizon misses the jumping bot vertically.
        let k = DrillKind::AerialTrack;
        let mut d = Drill::new(k, profile(k), 5, 4, 10.0);
        while !d.is_finished() {
            let mut a = d.autopilot();
            a.input.aim = Ray::new(
                d.eye(),
                DVec3::new(a.input.aim.dir.x, -0.3, a.input.aim.dir.z),
            );
            d.tick(1.0 / 60.0, &a.input);
        }
        assert!(d.metrics().vertical_error_deg.unwrap() > 1.0);

        let m = run_autopilot(DrillKind::ProjectileLead, 1, 4);
        assert!(m.lead_error_deg.unwrap() < 0.5, "{m:?}");
        // Shooting straight at a moving bot (no lead) shows a lead error.
        let k = DrillKind::ProjectileLead;
        let mut d = Drill::new(k, profile(k), 1, 4, 10.0);
        while !d.is_finished() {
            let a = d.autopilot();
            d.tick(1.0 / 60.0, &a.input);
            if let Some(b) = d.bots.first()
                && b.mover.horizontal_speed() > 3.0
            {
                let at = d.body_center(b) - d.eye();
                d.shoot(Ray::new(d.eye(), at));
            }
        }
        assert!(d.metrics().lead_error_deg.unwrap() > 1.0);
        assert!(m.vertical_error_deg.is_none() && m.moving_accuracy_pct.is_none());

        // Jump-strafe duel: shots while strafing feed moving accuracy.
        let k = DrillKind::JumpStrafeDuel;
        let mut d = Drill::new(k, profile(k), 1, 4, 10.0);
        while !d.is_finished() {
            let a = d.autopilot();
            d.tick(1.0 / 120.0, &input(a.input.aim, true));
            if a.shoot {
                d.shoot(a.input.aim);
            }
        }
        let acc = d
            .metrics()
            .moving_accuracy_pct
            .expect("moving shots recorded");
        assert!(acc > 0.0, "{:?}", d.metrics());
    }

    #[test]
    fn flick_spawns_measured_from_player_not_origin() {
        // Player strafed 3 m right: the flick angle must still be 2..10 deg from the crosshair.
        for seed in 0..20 {
            let k = DrillKind::MicroFlick;
            let mut d = Drill::new(k, profile(k), 1, seed, 30.0);
            d.player.pos.x = PLAYER_BOX.x;
            let aim = Ray::new(d.eye(), DVec3::NEG_Z);
            while d.bots.is_empty() {
                d.tick(1.0 / 60.0, &input(aim, false));
            }
            let v = d.bots[0].mover.pos - d.player.pos;
            let yaw = v.x.atan2(-v.z).to_degrees().abs();
            assert!((1.99..=10.01).contains(&yaw), "seed {seed} yaw {yaw}");
        }
    }

    #[test]
    fn overshoot_detected_when_crosshair_passes_target() {
        let k = DrillKind::MicroFlick;
        let mut d = Drill::new(k, profile(k), 1, 9, 30.0);
        let eye = d.eye();
        let mut aim = Ray::new(eye, DVec3::NEG_Z);
        while d.bots.is_empty() {
            d.tick(1.0 / 60.0, &input(aim, false));
        }
        let (ty, tp) = look_angles(d.head(&d.bots[0]) - eye);
        let (ay, _) = look_angles(aim.dir);
        let side = (ty - ay).signum();
        // Approach from the start side, pass 3 deg beyond, come back and hit.
        for off in [-1.0_f64, 3.0, 0.0] {
            aim = Ray::new(eye, dir_from_angles(ty + side * off.to_radians(), tp));
            d.tick(1.0 / 60.0, &input(aim, false));
        }
        assert_eq!(d.shoot(aim), Some(HitZone::Head));
        assert_eq!(d.metrics().overshoot_pct, Some(100.0));
    }

    #[test]
    fn t9_every_drill_has_expected_category_group() {
        for kind in DrillKind::ALL {
            let val_group = kind.category_group(Game::Valorant);
            let ow_group = kind.category_group(Game::Overwatch);
            match kind.tag() {
                DrillTag::Valorant => {
                    assert_eq!(val_group, CategoryGroup::Precision, "{kind:?}");
                    assert_eq!(ow_group, CategoryGroup::Precision, "{kind:?}");
                }
                DrillTag::Overwatch => {
                    assert_eq!(val_group, CategoryGroup::Movement, "{kind:?}");
                    assert_eq!(ow_group, CategoryGroup::Movement, "{kind:?}");
                }
                DrillTag::General => {
                    assert_eq!(val_group, CategoryGroup::Precision, "{kind:?}");
                    assert_eq!(ow_group, CategoryGroup::Movement, "{kind:?}");
                }
            }
        }
    }

    #[test]
    fn t10_crouch_lowers_eye_and_slows_drill_player() {
        let mut stand = still_drill();
        let mut crouch = still_drill();
        let dt = 1.0 / 120.0;
        for _ in 0..60 {
            let mut si = input(Ray::new(stand.eye(), DVec3::NEG_Z), true);
            si.crouch = false;
            stand.tick(dt, &si);

            let mut ci = input(Ray::new(crouch.eye(), DVec3::NEG_Z), true);
            ci.crouch = true;
            crouch.tick(dt, &ci);
        }
        assert!(
            crouch.eye().y < stand.eye().y - 0.3,
            "crouch eye {} should be noticeably below stand {}",
            crouch.eye().y,
            stand.eye().y
        );
        assert!(
            crouch.player_speed() < stand.player_speed() * 0.7,
            "crouch speed {} should be slower than stand {}",
            crouch.player_speed(),
            stand.player_speed()
        );
    }

    #[test]
    fn open_arena_mode_allows_wide_movement_past_old_confined_box() {
        let profile = GameProfile::default_for(Game::Valorant);
        let mut drill = Drill::new(DrillKind::CorridorPeek, profile, 1, 99, 60.0);
        assert_eq!(drill.custom().bounds_mode, PlayerBoundsMode::OpenArena);
        let input = DrillInput {
            forward: false,
            back: false,
            left: false,
            right: true,
            jump: false,
            crouch: false,
            fire: false,
            aim: Ray::new(DVec3::ZERO, DVec3::NEG_Z),
        };
        // Strafe right for 2.5 seconds; old PLAYER_BOX clamped at x = 3.0m
        for _ in 0..250 {
            drill.tick(0.01, &input);
        }
        assert!(
            drill.eye().x > 5.0,
            "OpenArena should not lock player inside old 3m box; got x={}",
            drill.eye().x
        );
    }

    #[test]
    fn walled_zone_mode_emits_visible_perimeter_walls_around_clamp_box() {
        let profile = GameProfile::default_for(Game::Valorant);
        let base_drill = Drill::new(DrillKind::CounterStrafeClick, profile.clone(), 1, 7, 60.0);
        let base_meshes = base_drill.cover_meshes().len();

        let walled_drill = Drill::new(DrillKind::CounterStrafeClick, profile.clone(), 1, 7, 60.0)
            .with_custom(DrillCustomConfig {
                bounds_mode: PlayerBoundsMode::WalledZone,
                show_boundary_walls: true,
                ..DrillCustomConfig::default()
            });
        let walled_meshes = walled_drill.cover_meshes();
        assert_eq!(
            walled_meshes.len(),
            base_meshes + 4,
            "WalledZone with show_boundary_walls should emit 4 visible perimeter walls"
        );

        let hidden_walls =
            Drill::new(DrillKind::CounterStrafeClick, profile, 1, 7, 60.0).with_custom(
                DrillCustomConfig {
                    bounds_mode: PlayerBoundsMode::WalledZone,
                    show_boundary_walls: false,
                    ..DrillCustomConfig::default()
                },
            );
        assert_eq!(hidden_walls.cover_meshes().len(), base_meshes);
    }

    #[test]
    fn drill_custom_scales_bot_strafe_speed_and_hitbox_size() {
        let profile = GameProfile::default_for(Game::Overwatch);
        let mut slow = Drill::new(DrillKind::ReactiveStrafe, profile.clone(), 1, 123, 60.0)
            .with_custom(DrillCustomConfig {
                strafe_speed_scale: 0.5,
                target_size_scale: 1.0,
                ..DrillCustomConfig::default()
            });
        let mut fast = Drill::new(DrillKind::ReactiveStrafe, profile, 1, 123, 60.0).with_custom(
            DrillCustomConfig {
                strafe_speed_scale: 2.0,
                target_size_scale: 1.5,
                ..DrillCustomConfig::default()
            },
        );
        let idle = DrillInput {
            forward: false,
            back: false,
            left: false,
            right: false,
            jump: false,
            crouch: false,
            fire: false,
            aim: Ray::new(DVec3::ZERO, DVec3::NEG_Z),
        };
        for _ in 0..100 {
            if !slow.targets().is_empty() && !fast.targets().is_empty() {
                break;
            }
            slow.tick(0.02, &idle);
            fast.tick(0.02, &idle);
        }
        assert!(!slow.targets().is_empty() && !fast.targets().is_empty());
        let collider_r = |c: Collider| match c {
            Collider::Sphere { radius, .. } | Collider::Capsule { radius, .. } => radius,
            Collider::Aabb { min, max } => (max.x - min.x) * 0.5,
        };
        let r_base = collider_r(slow.targets()[0].collider);
        let r_big = collider_r(fast.targets()[0].collider);
        assert!(
            (r_big / r_base - 1.5).abs() < 0.05,
            "target_size_scale should scale Overwatch drill target radii ({r_base} -> {r_big})"
        );
        let p0_slow = slow.targets()[0].center();
        let p0_fast = fast.targets()[0].center();
        for _ in 0..30 {
            slow.tick(0.01, &idle);
            fast.tick(0.01, &idle);
        }
        let dist_slow = slow.targets()[0].center().distance(p0_slow);
        let dist_fast = fast.targets()[0].center().distance(p0_fast);
        assert!(
            dist_fast > dist_slow * 1.5,
            "2.0x strafe_speed_scale should move bot significantly farther than 0.5x ({dist_slow} vs {dist_fast})"
        );
    }
}
