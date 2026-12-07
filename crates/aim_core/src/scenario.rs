//! Clean-room training scenario engine, bot archetypes, spawners, movement primitives,
//! and fixed-capacity Aim Lab scorecard/analytics telemetry.
//!
//! Clean-room provenance:
//! - `Gridshot`, `Sixshot`, `Spidershot`, `OneWallOneTarget` (`1w1t`), `Multiclick`,
//!   `SmoothPill`, and `TargetSwitch`, along with scorecard fields (`kill_total`,
//!   `headshots`, `bodyshots`, 8-sector `acc_b0..7`/`rt_b0..7`, `FlickError`, and
//!   `TrackingMetrics`), are clean-room Rust implementations informed by observed local
//!   Aim Lab Creator Studio / `Replay/*.json` / `Klutch.bytes` schemas (`AimLab_tb.exe` absent).
//! - `Controlstrafes` is a clean-room KovaaK's `"Amare Controlstrafe"`-inspired preset
//!   (`FPSAimTrainer.exe` absent).

use glam::DVec3;
use rand::{RngExt, SeedableRng, rngs::SmallRng};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

use crate::hit::{Collider, HitZone, Ray, raycast_target_zones, raycast_targets};

pub const HIT_FLASH_DURATION_SECS: f32 = 0.12;
pub const MAX_SCENARIO_TARGETS: usize = 16;
pub const FLICK_RING_CAP: usize = 256;

/// Humanoid geometry proportions matching `aim_render::arena::build_humanoid_mesh_with_parts` 1:1.
pub const HUMANOID_TORSO_RADIUS_RATIO: f64 = 0.34;
pub const HUMANOID_TORSO_Y_BOT_RATIO: f64 = -0.66;
pub const HUMANOID_TORSO_Y_TOP_RATIO: f64 = 0.20;
pub const HUMANOID_HEAD_RADIUS_RATIO: f64 = 0.24;
pub const HUMANOID_HEAD_Y_CENTER_RATIO: f64 = 0.76;

const GRID_XS: [f64; 3] = [-1.1, 0.0, 1.1];
const GRID_YS: [f64; 3] = [0.65, 1.6, 2.55];
const GRIDSHOT_Z: f64 = -10.0;
const GRIDSHOT_RADIUS: f64 = 0.38;

const FLICK_ANCHOR: DVec3 = DVec3::new(0.0, 1.6, -10.0);
const FLICK_RADIUS: f64 = 0.35;

const MICROSHOT_CENTER: DVec3 = DVec3::new(0.0, 1.6, -11.0);
const MICROSHOT_RADIUS: f64 = 0.16;

const TRACKING_START: DVec3 = DVec3::new(0.0, 1.6, -10.5);
const TRACKING_RADIUS: f64 = 0.40;
const TRACKING_MIN_X: f64 = -3.2;
const TRACKING_MAX_X: f64 = 3.2;
const TRACKING_MIN_Y: f64 = 0.85;
const TRACKING_MAX_Y: f64 = 2.55;

const SIXSHOT_RADIUS: f64 = 0.12;
const SPIDERSHOT_RADIUS: f64 = 0.28;
const ONE_WALL_ONE_TARGET_RADIUS: f64 = 0.24;
const CONTROLSTRAFES_RADIUS: f64 = 0.65;
const SMOOTH_PILL_RADIUS: f64 = 0.52;
const MULTICLICK_RADIUS: f64 = 0.62;
const TARGET_SWITCH_RADIUS: f64 = 0.28;
const MOTIONSHOT_RADIUS: f64 = 0.30;
const STRAFETRACK_RADIUS: f64 = 0.34;
const SPHERETRACK_RADIUS: f64 = 0.30;
const SPEEDTRACK_RADIUS: f64 = 0.32;
const SWITCHTRACK_RADIUS: f64 = 0.24;
const HEADSHOT_RADIUS: f64 = 0.55;
const BLINKSHOT_RADIUS: f64 = 0.30;

const DEFAULT_EYE_ORIGIN: DVec3 = DVec3::new(0.0, 1.6, 0.0);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScenarioCategory {
    Flick,
    Track,
    Switch,
}

impl ScenarioCategory {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Flick => "Flick",
            Self::Track => "Track",
            Self::Switch => "Switch",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArenaDepthConfig {
    pub arena_bounds_min: [f32; 3],
    pub arena_bounds_max: [f32; 3],
    pub nominal_distance_m: f64,
    pub depth_range_m: [f64; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScenarioKind {
    Gridshot,
    Flick,
    Microshot,
    Tracking,
    Sixshot,
    Spidershot,
    OneWallOneTarget,
    Controlstrafes,
    SmoothPill,
    Multiclick,
    TargetSwitch,
    Motionshot,
    Strafetrack,
    Spheretrack,
    Speedtrack,
    Switchtrack,
    Headshot,
    Blinkshot,
}

impl ScenarioKind {
    pub const BASELINE_ALL: [Self; 4] =
        [Self::Gridshot, Self::Flick, Self::Microshot, Self::Tracking];

    pub const ALL: [Self; 18] = [
        Self::Gridshot,
        Self::Flick,
        Self::Microshot,
        Self::Tracking,
        Self::Sixshot,
        Self::Spidershot,
        Self::OneWallOneTarget,
        Self::Controlstrafes,
        Self::SmoothPill,
        Self::Multiclick,
        Self::TargetSwitch,
        Self::Motionshot,
        Self::Strafetrack,
        Self::Spheretrack,
        Self::Speedtrack,
        Self::Switchtrack,
        Self::Headshot,
        Self::Blinkshot,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Gridshot => "gridshot",
            Self::Flick => "flick",
            Self::Microshot => "microshot",
            Self::Tracking => "tracking",
            Self::Sixshot => "sixshot",
            Self::Spidershot => "spidershot",
            Self::OneWallOneTarget => "1w1t",
            Self::Controlstrafes => "controlstrafes",
            Self::SmoothPill => "smooth_pill",
            Self::Multiclick => "multiclick",
            Self::TargetSwitch => "target_switch",
            Self::Motionshot => "motionshot",
            Self::Strafetrack => "strafetrack",
            Self::Spheretrack => "spheretrack",
            Self::Speedtrack => "speedtrack",
            Self::Switchtrack => "switchtrack",
            Self::Headshot => "headshot",
            Self::Blinkshot => "blinkshot",
        }
    }

    pub fn category(self) -> ScenarioCategory {
        match self {
            Self::Gridshot
            | Self::Flick
            | Self::Microshot
            | Self::Sixshot
            | Self::Spidershot
            | Self::OneWallOneTarget
            | Self::Motionshot
            | Self::Headshot
            | Self::Blinkshot => ScenarioCategory::Flick,
            Self::Tracking
            | Self::Controlstrafes
            | Self::SmoothPill
            | Self::Strafetrack
            | Self::Spheretrack
            | Self::Speedtrack => ScenarioCategory::Track,
            Self::Multiclick | Self::TargetSwitch | Self::Switchtrack => ScenarioCategory::Switch,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Gridshot => "Gridshot",
            Self::Flick => "Flick",
            Self::Microshot => "Microshot",
            Self::Tracking => "Tracking",
            Self::Sixshot => "Sixshot",
            Self::Spidershot => "Spidershot",
            Self::OneWallOneTarget => "1w1t Moving",
            Self::Controlstrafes => "Controlstrafes",
            Self::SmoothPill => "Smooth Pill",
            Self::Multiclick => "Multiclick",
            Self::TargetSwitch => "Target Switch",
            Self::Motionshot => "Motionshot",
            Self::Strafetrack => "Strafetrack",
            Self::Spheretrack => "Spheretrack",
            Self::Speedtrack => "Speedtrack",
            Self::Switchtrack => "Switchtrack",
            Self::Headshot => "Headshot",
            Self::Blinkshot => "Blinkshot",
        }
    }

    pub fn summary(self) -> &'static str {
        match self {
            Self::Gridshot => "3x3 grid speed clicking with instant respawn",
            Self::Flick => "Center anchor alternating with wide peripheral flicks",
            Self::Microshot => "Tight cluster micro-flicks for fine adjustment",
            Self::Tracking => "Continuous lateral strafe tracking with time-weighted scoring",
            Self::Sixshot => "6 tiny precision targets across a far 20.5m wall",
            Self::Spidershot => "Center reset at 12m alternating with fast radial flicks",
            Self::OneWallOneTarget => "Single moving strafer at 12.5m with 2.2s lifetime",
            Self::Controlstrafes => "Humanoid strafer with 2x headshot tracking bonus",
            Self::SmoothPill => "Far 32m elliptical orbit for smooth continuous control",
            Self::Multiclick => "4-HP strafing humanoid with multi-hit & 2x headshots",
            Self::TargetSwitch => "4 multi-HP static targets across a deep 18m volume",
            Self::Motionshot => "Single moving click-timing target in bounded 3D space",
            Self::Strafetrack => "High-cadence reactive 3D strafe tracking at 14m",
            Self::Spheretrack => "Organic 3D continuous path tracking at 16m",
            Self::Speedtrack => "Close-range 8m high-velocity reactive tracking",
            Self::Switchtrack => "3 moving 3-HP targets across a deep 22m volume",
            Self::Headshot => "2 tactical humanoid targets at 15.8m with 2x headshots",
            Self::Blinkshot => "Deep 26m 3D random-path chaining with 2.6s lifetime",
        }
    }

    pub fn arena_depth(self) -> ArenaDepthConfig {
        match self {
            Self::Gridshot | Self::Flick => ArenaDepthConfig {
                arena_bounds_min: [-8.0, 0.0, -13.0],
                arena_bounds_max: [8.0, 7.0, 6.0],
                nominal_distance_m: 10.0,
                depth_range_m: [-10.0, -10.0],
            },
            Self::Microshot => ArenaDepthConfig {
                arena_bounds_min: [-8.0, 0.0, -14.0],
                arena_bounds_max: [8.0, 7.0, 6.0],
                nominal_distance_m: 11.0,
                depth_range_m: [-11.0, -11.0],
            },
            Self::Tracking | Self::Controlstrafes => ArenaDepthConfig {
                arena_bounds_min: [-8.0, 0.0, -14.0],
                arena_bounds_max: [8.0, 7.0, 6.0],
                nominal_distance_m: 10.5,
                depth_range_m: [-10.5, -10.5],
            },
            Self::Sixshot => ArenaDepthConfig {
                arena_bounds_min: [-10.0, 0.0, -24.0],
                arena_bounds_max: [10.0, 8.0, 6.0],
                nominal_distance_m: 20.5,
                depth_range_m: [-20.5, -20.5],
            },
            Self::Spidershot | Self::Multiclick => ArenaDepthConfig {
                arena_bounds_min: [-9.0, 0.0, -16.0],
                arena_bounds_max: [9.0, 7.0, 6.0],
                nominal_distance_m: 12.0,
                depth_range_m: [-12.0, -12.0],
            },
            Self::OneWallOneTarget => ArenaDepthConfig {
                arena_bounds_min: [-9.0, 0.0, -16.0],
                arena_bounds_max: [9.0, 7.0, 6.0],
                nominal_distance_m: 12.5,
                depth_range_m: [-12.5, -12.5],
            },
            Self::SmoothPill => ArenaDepthConfig {
                arena_bounds_min: [-14.0, 0.0, -36.0],
                arena_bounds_max: [14.0, 10.0, 6.0],
                nominal_distance_m: 32.0,
                depth_range_m: [-32.0, -32.0],
            },
            Self::TargetSwitch => ArenaDepthConfig {
                arena_bounds_min: [-10.0, 0.0, -23.0],
                arena_bounds_max: [10.0, 8.0, 6.0],
                nominal_distance_m: 18.0,
                depth_range_m: [-20.0, -16.0],
            },
            Self::Motionshot => ArenaDepthConfig {
                arena_bounds_min: [-10.0, 0.0, -20.0],
                arena_bounds_max: [10.0, 8.0, 6.0],
                nominal_distance_m: 14.0,
                depth_range_m: [-16.5, -11.5],
            },
            Self::Strafetrack => ArenaDepthConfig {
                arena_bounds_min: [-10.0, 0.0, -19.0],
                arena_bounds_max: [10.0, 8.0, 6.0],
                nominal_distance_m: 14.0,
                depth_range_m: [-16.0, -12.0],
            },
            Self::Spheretrack => ArenaDepthConfig {
                arena_bounds_min: [-11.0, 0.0, -23.0],
                arena_bounds_max: [11.0, 9.0, 6.0],
                nominal_distance_m: 16.0,
                depth_range_m: [-19.5, -12.5],
            },
            Self::Speedtrack => ArenaDepthConfig {
                arena_bounds_min: [-8.0, 0.0, -12.0],
                arena_bounds_max: [8.0, 7.0, 6.0],
                nominal_distance_m: 8.0,
                depth_range_m: [-9.5, -6.5],
            },
            Self::Switchtrack => ArenaDepthConfig {
                arena_bounds_min: [-12.0, 0.0, -28.0],
                arena_bounds_max: [12.0, 9.0, 6.0],
                nominal_distance_m: 22.0,
                depth_range_m: [-25.0, -19.0],
            },
            Self::Headshot => ArenaDepthConfig {
                arena_bounds_min: [-10.0, 0.0, -20.0],
                arena_bounds_max: [10.0, 8.0, 6.0],
                nominal_distance_m: 15.8,
                depth_range_m: [-17.0, -14.5],
            },
            Self::Blinkshot => ArenaDepthConfig {
                arena_bounds_min: [-14.0, 0.0, -35.0],
                arena_bounds_max: [14.0, 10.0, 6.0],
                nominal_distance_m: 26.0,
                depth_range_m: [-31.0, -21.0],
            },
        }
    }

    pub fn is_tracking(self) -> bool {
        matches!(
            self,
            Self::Tracking
                | Self::SmoothPill
                | Self::Controlstrafes
                | Self::Strafetrack
                | Self::Spheretrack
                | Self::Speedtrack
        )
    }

    pub fn rules(self) -> ScenarioRules {
        match self {
            Self::Gridshot => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::Grid {
                    cols: 3,
                    rows: 3,
                    origin: DVec3::new(-1.1, 0.65, GRIDSHOT_Z),
                    step_x: 1.1,
                    step_y: 0.95,
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Static,
                target_count: 3,
                target_radius: GRIDSHOT_RADIUS,
                max_hp: 1,
                score_hit: 0,
                score_kill: 100,
                score_miss: 25,
                headshot_multiplier: 1.0,
            },
            Self::Flick => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::AlternatingAnchor {
                    anchor: FLICK_ANCHOR,
                    min_dist: 1.8,
                    max_dist: 3.4,
                    bounds_x: [-3.4, 3.4],
                    bounds_y: [0.65, 3.2],
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Static,
                target_count: 1,
                target_radius: FLICK_RADIUS,
                max_hp: 1,
                score_hit: 0,
                score_kill: 100,
                score_miss: 25,
                headshot_multiplier: 1.0,
            },
            Self::Microshot => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::Area {
                    min: DVec3::new(-1.05, 0.55, MICROSHOT_CENTER.z),
                    max: DVec3::new(1.05, 2.65, MICROSHOT_CENTER.z),
                    min_separation: 0.40,
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Static,
                target_count: 1,
                target_radius: MICROSHOT_RADIUS,
                max_hp: 1,
                score_hit: 0,
                score_kill: 100,
                score_miss: 25,
                headshot_multiplier: 1.0,
            },
            Self::Tracking => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::FixedPoint {
                    pos: TRACKING_START,
                    radius: TRACKING_RADIUS,
                },
                respawn: RespawnPolicy::Persistent,
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Strafer {
                    speed_range: [1.6, 3.6],
                    interval_range: [0.55, 1.45],
                    dampener: 1.0,
                    reverse_on_hit: false,
                    bounds_min: DVec3::new(TRACKING_MIN_X, TRACKING_MIN_Y, TRACKING_START.z),
                    bounds_max: DVec3::new(TRACKING_MAX_X, TRACKING_MAX_Y, TRACKING_START.z),
                },
                target_count: 1,
                target_radius: TRACKING_RADIUS,
                max_hp: 1,
                score_hit: 1000,
                score_kill: 0,
                score_miss: 200,
                headshot_multiplier: 1.0,
            },
            Self::Sixshot => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::Area {
                    min: DVec3::new(-6.5, 0.9, -20.5),
                    max: DVec3::new(6.5, 5.2, -20.5),
                    min_separation: 0.70,
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Static,
                target_count: 6,
                target_radius: SIXSHOT_RADIUS,
                max_hp: 1,
                score_hit: 0,
                score_kill: 100,
                score_miss: 25,
                headshot_multiplier: 1.0,
            },
            Self::Spidershot => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::AlternatingAnchor {
                    anchor: DVec3::new(0.0, 1.6, -12.0),
                    min_dist: 1.8,
                    max_dist: 4.0,
                    bounds_x: [-4.2, 4.2],
                    bounds_y: [0.7, 3.6],
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Static,
                target_count: 1,
                target_radius: SPIDERSHOT_RADIUS,
                max_hp: 1,
                score_hit: 0,
                score_kill: 100,
                score_miss: 25,
                headshot_multiplier: 1.0,
            },
            Self::OneWallOneTarget => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::Area {
                    min: DVec3::new(-2.8, 0.9, -12.5),
                    max: DVec3::new(2.8, 2.5, -12.5),
                    min_separation: 0.60,
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: Some(2.2),
                    despawn_penalty: 50,
                },
                motion: MotionProfile::Strafer {
                    speed_range: [1.8, 3.2],
                    interval_range: [0.45, 1.1],
                    dampener: 0.85,
                    reverse_on_hit: false,
                    bounds_min: DVec3::new(-3.2, 0.8, -12.5),
                    bounds_max: DVec3::new(3.2, 2.6, -12.5),
                },
                target_count: 1,
                target_radius: ONE_WALL_ONE_TARGET_RADIUS,
                max_hp: 1,
                score_hit: 0,
                score_kill: 150,
                score_miss: 30,
                headshot_multiplier: 1.0,
            },
            Self::Controlstrafes => ScenarioRules {
                archetype: BotArchetype::Headshot { head_scale: 1.0 },
                spawner: SpawnerKind::FixedPoint {
                    pos: DVec3::new(0.0, 1.35, -10.5),
                    radius: CONTROLSTRAFES_RADIUS,
                },
                respawn: RespawnPolicy::Persistent,
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Strafer {
                    speed_range: [1.4, 2.8],
                    interval_range: [0.25, 0.75],
                    dampener: 0.75,
                    reverse_on_hit: false,
                    bounds_min: DVec3::new(-2.8, 1.15, -10.5),
                    bounds_max: DVec3::new(2.8, 1.65, -10.5),
                },
                target_count: 1,
                target_radius: CONTROLSTRAFES_RADIUS,
                max_hp: 1,
                score_hit: 1000,
                score_kill: 0,
                score_miss: 200,
                headshot_multiplier: 2.0,
            },
            Self::SmoothPill => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::FixedPoint {
                    pos: DVec3::new(0.0, 2.4, -32.0),
                    radius: SMOOTH_PILL_RADIUS,
                },
                respawn: RespawnPolicy::Persistent,
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::CircleTrack {
                    center: DVec3::new(0.0, 2.4, -32.0),
                    radius_x: 5.5,
                    radius_y: 1.4,
                    angular_speed: 1.6,
                },
                target_count: 1,
                target_radius: SMOOTH_PILL_RADIUS,
                max_hp: 1,
                score_hit: 1000,
                score_kill: 0,
                score_miss: 200,
                headshot_multiplier: 1.0,
            },
            Self::Multiclick => ScenarioRules {
                archetype: BotArchetype::Headshot { head_scale: 1.0 },
                spawner: SpawnerKind::Area {
                    min: DVec3::new(-2.2, 1.15, -12.0),
                    max: DVec3::new(2.2, 1.75, -12.0),
                    min_separation: 0.80,
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: Some(4.5),
                    despawn_penalty: 50,
                },
                motion: MotionProfile::Strafer {
                    speed_range: [2.0, 3.6],
                    interval_range: [0.4, 1.0],
                    dampener: 0.90,
                    reverse_on_hit: true,
                    bounds_min: DVec3::new(-3.0, 1.1, -12.0),
                    bounds_max: DVec3::new(3.0, 1.85, -12.0),
                },
                target_count: 1,
                target_radius: MULTICLICK_RADIUS,
                max_hp: 4,
                score_hit: 50,
                score_kill: 150,
                score_miss: 25,
                headshot_multiplier: 2.0,
            },
            Self::TargetSwitch => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::Area {
                    min: DVec3::new(-4.8, 0.85, -20.0),
                    max: DVec3::new(4.8, 3.6, -16.0),
                    min_separation: 0.80,
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Static,
                target_count: 4,
                target_radius: TARGET_SWITCH_RADIUS,
                max_hp: 3,
                score_hit: 40,
                score_kill: 150,
                score_miss: 20,
                headshot_multiplier: 1.0,
            },
            Self::Motionshot => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::Area {
                    min: DVec3::new(-4.2, 0.9, -16.5),
                    max: DVec3::new(4.2, 3.2, -11.5),
                    min_separation: 0.60,
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::RandomPath {
                    speed_range: [2.0, 3.8],
                    turn_interval_range: [0.5, 1.2],
                    steering_rate: 6.0,
                    bounds_min: DVec3::new(-4.2, 0.9, -16.5),
                    bounds_max: DVec3::new(4.2, 3.2, -11.5),
                },
                target_count: 1,
                target_radius: MOTIONSHOT_RADIUS,
                max_hp: 1,
                score_hit: 0,
                score_kill: 150,
                score_miss: 25,
                headshot_multiplier: 1.0,
            },
            Self::Strafetrack => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::FixedPoint {
                    pos: DVec3::new(0.0, 1.6, -14.0),
                    radius: STRAFETRACK_RADIUS,
                },
                respawn: RespawnPolicy::Persistent,
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::RandomPath {
                    speed_range: [3.2, 5.8],
                    turn_interval_range: [0.35, 0.95],
                    steering_rate: 8.5,
                    bounds_min: DVec3::new(-4.4, 1.0, -16.0),
                    bounds_max: DVec3::new(4.4, 2.8, -12.0),
                },
                target_count: 1,
                target_radius: STRAFETRACK_RADIUS,
                max_hp: 1,
                score_hit: 1000,
                score_kill: 0,
                score_miss: 200,
                headshot_multiplier: 1.0,
            },
            Self::Spheretrack => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::FixedPoint {
                    pos: DVec3::new(0.0, 1.8, -16.0),
                    radius: SPHERETRACK_RADIUS,
                },
                respawn: RespawnPolicy::Persistent,
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::RandomPath {
                    speed_range: [2.4, 4.4],
                    turn_interval_range: [0.55, 1.35],
                    steering_rate: 6.5,
                    bounds_min: DVec3::new(-4.6, 0.9, -19.5),
                    bounds_max: DVec3::new(4.6, 3.5, -12.5),
                },
                target_count: 1,
                target_radius: SPHERETRACK_RADIUS,
                max_hp: 1,
                score_hit: 1000,
                score_kill: 0,
                score_miss: 200,
                headshot_multiplier: 1.0,
            },
            Self::Speedtrack => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::FixedPoint {
                    pos: DVec3::new(0.0, 1.6, -8.0),
                    radius: SPEEDTRACK_RADIUS,
                },
                respawn: RespawnPolicy::Persistent,
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::RandomPath {
                    speed_range: [4.2, 7.2],
                    turn_interval_range: [0.25, 0.75],
                    steering_rate: 10.0,
                    bounds_min: DVec3::new(-3.4, 0.85, -9.5),
                    bounds_max: DVec3::new(3.4, 2.6, -6.5),
                },
                target_count: 1,
                target_radius: SPEEDTRACK_RADIUS,
                max_hp: 1,
                score_hit: 1000,
                score_kill: 0,
                score_miss: 200,
                headshot_multiplier: 1.0,
            },
            Self::Switchtrack => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::Area {
                    min: DVec3::new(-5.5, 1.0, -25.0),
                    max: DVec3::new(5.5, 3.6, -19.0),
                    min_separation: 0.85,
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::RandomPath {
                    speed_range: [2.2, 4.0],
                    turn_interval_range: [0.5, 1.25],
                    steering_rate: 6.5,
                    bounds_min: DVec3::new(-5.5, 1.0, -25.0),
                    bounds_max: DVec3::new(5.5, 3.6, -19.0),
                },
                target_count: 3,
                target_radius: SWITCHTRACK_RADIUS,
                max_hp: 3,
                score_hit: 40,
                score_kill: 150,
                score_miss: 20,
                headshot_multiplier: 1.0,
            },
            Self::Headshot => ScenarioRules {
                archetype: BotArchetype::Headshot { head_scale: 0.85 },
                spawner: SpawnerKind::Area {
                    min: DVec3::new(-4.0, 1.2, -17.0),
                    max: DVec3::new(4.0, 2.6, -14.5),
                    min_separation: 1.1,
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Strafer {
                    speed_range: [0.9, 1.8],
                    interval_range: [0.35, 0.95],
                    dampener: 0.85,
                    reverse_on_hit: false,
                    bounds_min: DVec3::new(-4.2, 1.2, -17.0),
                    bounds_max: DVec3::new(4.2, 2.6, -14.5),
                },
                target_count: 2,
                target_radius: HEADSHOT_RADIUS,
                max_hp: 1,
                score_hit: 0,
                score_kill: 100,
                score_miss: 25,
                headshot_multiplier: 2.0,
            },
            Self::Blinkshot => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::Area {
                    min: DVec3::new(-6.0, 1.0, -31.0),
                    max: DVec3::new(6.0, 4.2, -21.0),
                    min_separation: 0.90,
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: Some(2.6),
                    despawn_penalty: 50,
                },
                motion: MotionProfile::RandomPath {
                    speed_range: [3.0, 5.2],
                    turn_interval_range: [0.45, 1.1],
                    steering_rate: 7.5,
                    bounds_min: DVec3::new(-6.0, 1.0, -31.0),
                    bounds_max: DVec3::new(6.0, 4.2, -21.0),
                },
                target_count: 1,
                target_radius: BLINKSHOT_RADIUS,
                max_hp: 1,
                score_hit: 0,
                score_kill: 160,
                score_miss: 25,
                headshot_multiplier: 1.0,
            },
        }
    }
}

impl fmt::Display for ScenarioKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ScenarioKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "gridshot" | "grid" => Ok(Self::Gridshot),
            "flick" => Ok(Self::Flick),
            "microshot" | "micro" => Ok(Self::Microshot),
            "tracking" | "track" => Ok(Self::Tracking),
            "sixshot" | "6shot" => Ok(Self::Sixshot),
            "spidershot" | "reflexshot" => Ok(Self::Spidershot),
            "1w1t" | "one_wall_one_target" | "one-wall-one-target" => Ok(Self::OneWallOneTarget),
            "controlstrafes" | "controlstrafe" => Ok(Self::Controlstrafes),
            "smooth_pill" | "smooth-pill" | "circle_track" | "circle-track" => Ok(Self::SmoothPill),
            "multiclick" | "hs_strafe_multiclick" | "hs-strafe-multiclick" => Ok(Self::Multiclick),
            "target_switch" | "target-switch" | "dot_ts" | "static_ts" => Ok(Self::TargetSwitch),
            "motionshot" => Ok(Self::Motionshot),
            "strafetrack" | "strafe_track" | "strafe-track" => Ok(Self::Strafetrack),
            "spheretrack" | "sphere_track" | "sphere-track" => Ok(Self::Spheretrack),
            "speedtrack" | "speed_track" | "speed-track" => Ok(Self::Speedtrack),
            "switchtrack" | "switch_track" | "switch-track" => Ok(Self::Switchtrack),
            "headshot" | "headshot_precision" | "headshot-precision" => Ok(Self::Headshot),
            "blinkshot" | "pulseshot" => Ok(Self::Blinkshot),
            _ => Err(format!("unknown scenario: '{s}'")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ScenarioConfig {
    pub kind: ScenarioKind,
    pub duration_secs: f64,
    pub seed: u64,
}

impl Default for ScenarioConfig {
    fn default() -> Self {
        Self {
            kind: ScenarioKind::Gridshot,
            duration_secs: 30.0,
            seed: 42,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BotArchetype {
    #[default]
    Sphere,
    Headshot {
        head_scale: f64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SpawnerKind {
    Grid {
        cols: usize,
        rows: usize,
        origin: DVec3,
        step_x: f64,
        step_y: f64,
    },
    Area {
        min: DVec3,
        max: DVec3,
        min_separation: f64,
    },
    FixedPoint {
        pos: DVec3,
        radius: f64,
    },
    AlternatingAnchor {
        anchor: DVec3,
        min_dist: f64,
        max_dist: f64,
        bounds_x: [f64; 2],
        bounds_y: [f64; 2],
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RespawnPolicy {
    OnDeath { delay_secs: f64 },
    Persistent,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LifetimePolicy {
    pub lifetime_secs: Option<f64>,
    pub despawn_penalty: i64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum MotionProfile {
    Static,
    Strafer {
        speed_range: [f64; 2],
        interval_range: [f64; 2],
        dampener: f64,
        reverse_on_hit: bool,
        bounds_min: DVec3,
        bounds_max: DVec3,
    },
    Vertical {
        speed_range: [f64; 2],
        interval_range: [f64; 2],
        bounds_y: [f64; 2],
    },
    ForwardBack {
        speed_range: [f64; 2],
        interval_range: [f64; 2],
        bounds_z: [f64; 2],
    },
    Jumper {
        jump_vel_range: [f64; 2],
        gravity: f64,
        interval_range: [f64; 2],
        floor_y: f64,
        max_y: f64,
    },
    Chasing {
        orbit_speed: f64,
        dist_range: [f64; 2],
        anchor: DVec3,
    },
    CircleTrack {
        center: DVec3,
        radius_x: f64,
        radius_y: f64,
        angular_speed: f64,
    },
    RandomPath {
        speed_range: [f64; 2],
        turn_interval_range: [f64; 2],
        steering_rate: f64,
        bounds_min: DVec3,
        bounds_max: DVec3,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScenarioRules {
    pub archetype: BotArchetype,
    pub spawner: SpawnerKind,
    pub respawn: RespawnPolicy,
    pub lifetime: LifetimePolicy,
    pub motion: MotionProfile,
    pub target_count: usize,
    pub target_radius: f64,
    pub max_hp: u32,
    pub score_hit: i64,
    pub score_kill: i64,
    pub score_miss: i64,
    pub headshot_multiplier: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TargetState {
    pub id: u64,
    pub collider: Collider,
    pub is_anchor: bool,
    pub hit_flash_secs: f32,
    #[serde(default)]
    pub archetype: BotArchetype,
    #[serde(default)]
    pub head_flash_secs: f32,
    #[serde(default = "default_hp_one")]
    pub hp: u32,
    #[serde(default = "default_hp_one")]
    pub max_hp: u32,
    #[serde(default)]
    pub yaw_rad: f32,
    #[serde(default)]
    pub remaining_lifetime_secs: Option<f64>,
}

fn default_hp_one() -> u32 {
    1
}

impl Default for TargetState {
    fn default() -> Self {
        Self {
            id: 0,
            collider: Collider::Sphere {
                center: DVec3::ZERO,
                radius: 0.35,
            },
            is_anchor: false,
            hit_flash_secs: 0.0,
            archetype: BotArchetype::Sphere,
            head_flash_secs: 0.0,
            hp: 1,
            max_hp: 1,
            yaw_rad: 0.0,
            remaining_lifetime_secs: None,
        }
    }
}

impl TargetState {
    pub fn center(&self) -> DVec3 {
        match self.collider {
            Collider::Sphere { center, .. } => center,
            Collider::Aabb { min, max } => (min + max) * 0.5,
            Collider::Capsule { a, b, .. } => (a + b) * 0.5,
        }
    }

    pub fn body_collider(&self) -> Collider {
        match self.archetype {
            BotArchetype::Sphere => self.collider,
            BotArchetype::Headshot { .. } => {
                if let Collider::Sphere { center, radius } = self.collider {
                    Collider::Capsule {
                        a: center + DVec3::new(0.0, HUMANOID_TORSO_Y_BOT_RATIO * radius, 0.0),
                        b: center + DVec3::new(0.0, HUMANOID_TORSO_Y_TOP_RATIO * radius, 0.0),
                        radius: HUMANOID_TORSO_RADIUS_RATIO * radius,
                    }
                } else {
                    self.collider
                }
            }
        }
    }

    pub fn head_collider(&self) -> Option<Collider> {
        match self.archetype {
            BotArchetype::Sphere => None,
            BotArchetype::Headshot { head_scale } => {
                if let Collider::Sphere { center, radius } = self.collider {
                    let scale = if head_scale.is_finite() && head_scale > 0.0 {
                        head_scale
                    } else {
                        1.0
                    };
                    Some(Collider::Sphere {
                        center: center
                            + DVec3::new(0.0, HUMANOID_HEAD_Y_CENTER_RATIO * radius, 0.0),
                        radius: HUMANOID_HEAD_RADIUS_RATIO * radius * scale,
                    })
                } else {
                    None
                }
            }
        }
    }

    pub fn aim_point(&self) -> DVec3 {
        if let Some(Collider::Sphere { center, .. }) = self.head_collider() {
            center
        } else {
            self.center()
        }
    }

    pub fn health_ratio_for_render(&self) -> f32 {
        if self.max_hp <= 1 {
            -1.0
        } else {
            (self.hp as f32 / self.max_hp as f32).clamp(0.0, 1.0)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ShotOutcome {
    Hit { target_id: u64, distance: f64 },
    Miss,
    Ignored,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct SessionStats {
    pub hits: u64,
    pub misses: u64,
    pub shots: u64,
    pub score: i64,
    pub streak: u32,
    pub best_streak: u32,
    pub accuracy_pct: f64,
    pub elapsed_secs: f64,
    pub duration_secs: f64,
    pub mean_ttk_ms: f64,
    #[serde(default)]
    pub kill_total: u64,
    #[serde(default)]
    pub headshots: u64,
    #[serde(default)]
    pub bodyshots: u64,
    #[serde(default)]
    pub despawns: u64,
    #[serde(default)]
    pub time_per_kill_ms: f64,
    #[serde(default)]
    pub kills_per_sec: f64,
}

impl SessionStats {
    fn new(duration_secs: f64) -> Self {
        Self {
            duration_secs,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MissSectorCounts {
    pub right: u64,
    pub up_right: u64,
    pub up: u64,
    pub up_left: u64,
    pub left: u64,
    pub down_left: u64,
    pub down: u64,
    pub down_right: u64,
}

impl MissSectorCounts {
    fn increment_sector(&mut self, sector: usize) {
        match sector % 8 {
            0 => self.right += 1,
            1 => self.up_right += 1,
            2 => self.up += 1,
            3 => self.up_left += 1,
            4 => self.left += 1,
            5 => self.down_left += 1,
            6 => self.down += 1,
            _ => self.down_right += 1,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct FlickSample {
    /// `-1` = undershoot, `0` = on-target, `+1` = overshoot.
    pub classification: i8,
    pub error_deg: f64,
    pub distance_deg: f64,
    pub shot_time_ms: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct FlickErrorSummary {
    pub sample_count: u64,
    pub undershoots: u64,
    pub on_targets: u64,
    pub overshoots: u64,
    pub mean_error_deg: f64,
    pub mean_abs_error_deg: f64,
    pub mean_distance_deg: f64,
    pub mean_shot_time_ms: f64,
    pub recent_samples_count: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct TrackingMetrics {
    pub otr: f64,
    pub avg_time_on_ms: f64,
    pub avg_time_off_ms: f64,
    pub max_time_on_ms: f64,
    pub max_time_off_ms: f64,
    pub smoothness: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct ScorecardMetrics {
    pub kill_total: u64,
    pub headshots: u64,
    pub bodyshots: u64,
    pub despawns: u64,
    pub time_per_kill_ms: f64,
    pub kills_per_sec: f64,
    pub acc_sectors: [f64; 8],
    pub rt_sectors_ms: [f64; 8],
    pub miss_sectors: MissSectorCounts,
    pub flick_error: FlickErrorSummary,
    pub tracking: TrackingMetrics,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct TargetMotionState {
    vel: DVec3,
    target_vel: DVec3,
    waypoint: DVec3,
    reversal_timer: f64,
    phase_rad: f64,
    orbit_dir: f64,
    spawn_ns: Option<u64>,
    spawn_elapsed_secs: f64,
}

impl Default for TargetMotionState {
    fn default() -> Self {
        Self {
            vel: DVec3::ZERO,
            target_vel: DVec3::ZERO,
            waypoint: DVec3::ZERO,
            reversal_timer: 0.0,
            phase_rad: 0.0,
            orbit_dir: 1.0,
            spawn_ns: None,
            spawn_elapsed_secs: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct PendingRespawn {
    active: bool,
    remaining_secs: f64,
    slot_idx: usize,
}

#[derive(Debug, Clone)]
struct FixedFlickRing {
    buf: [FlickSample; FLICK_RING_CAP],
    head: usize,
    len: usize,
}

impl Default for FixedFlickRing {
    fn default() -> Self {
        Self {
            buf: [FlickSample::default(); FLICK_RING_CAP],
            head: 0,
            len: 0,
        }
    }
}

impl FixedFlickRing {
    fn clear(&mut self) {
        self.head = 0;
        self.len = 0;
    }

    fn push(&mut self, sample: FlickSample) {
        self.buf[self.head] = sample;
        self.head = (self.head + 1) % FLICK_RING_CAP;
        if self.len < FLICK_RING_CAP {
            self.len += 1;
        }
    }
}

#[derive(Debug, Clone)]
pub struct ScenarioEngine {
    config: ScenarioConfig,
    rng: SmallRng,
    targets: Vec<TargetState>,
    occupied_slots: [usize; MAX_SCENARIO_TARGETS],
    motion_states: [TargetMotionState; MAX_SCENARIO_TARGETS],
    pending_respawns: [PendingRespawn; MAX_SCENARIO_TARGETS],
    next_target_id: u64,
    stats: SessionStats,
    last_hit_ns: Option<u64>,
    last_shot_ns: Option<u64>,
    total_ttk_ns: u128,
    ttk_samples: u64,
    total_kill_ns: u128,
    kill_time_samples: u64,
    tracking_vel: DVec3,
    tracking_reversal_timer: f64,
    tracking_firing_secs: f64,
    tracking_hit_secs: f64,
    tracking_head_hit_secs: f64,
    tracking_body_hit_secs: f64,
    // Scorecard & analytics accumulators (zero unbounded Vec growth)
    prev_aim_dir: DVec3,
    prev_tracking_aim_dir: Option<DVec3>,
    sector_shots: [u64; 8],
    sector_hits: [u64; 8],
    sector_rt_sum_ns: [u128; 8],
    sector_rt_samples: [u64; 8],
    miss_sectors: MissSectorCounts,
    flick_ring: FixedFlickRing,
    flick_samples_total: u64,
    flick_undershoots: u64,
    flick_on_targets: u64,
    flick_overshoots: u64,
    flick_err_sum_deg: f64,
    flick_abs_err_sum_deg: f64,
    flick_dist_sum_deg: f64,
    flick_time_sum_ms: f64,
    // Tracking streak & smoothness accumulators
    current_on_secs: f64,
    current_off_secs: f64,
    on_streak_count: u64,
    off_streak_count: u64,
    total_on_secs: f64,
    total_off_secs: f64,
    max_on_secs: f64,
    max_off_secs: f64,
    smoothness_weighted_sum: f64,
    smoothness_weight_secs: f64,
}

impl ScenarioEngine {
    pub fn new(mut config: ScenarioConfig) -> Self {
        config.duration_secs = if config.duration_secs.is_finite() {
            config.duration_secs.max(0.0)
        } else {
            0.0
        };
        let mut engine = Self {
            config,
            rng: SmallRng::seed_from_u64(config.seed),
            targets: Vec::with_capacity(MAX_SCENARIO_TARGETS),
            occupied_slots: [0; MAX_SCENARIO_TARGETS],
            motion_states: [TargetMotionState::default(); MAX_SCENARIO_TARGETS],
            pending_respawns: [PendingRespawn::default(); MAX_SCENARIO_TARGETS],
            next_target_id: 1,
            stats: SessionStats::new(config.duration_secs),
            last_hit_ns: None,
            last_shot_ns: None,
            total_ttk_ns: 0,
            ttk_samples: 0,
            total_kill_ns: 0,
            kill_time_samples: 0,
            tracking_vel: DVec3::ZERO,
            tracking_reversal_timer: 0.0,
            tracking_firing_secs: 0.0,
            tracking_hit_secs: 0.0,
            tracking_head_hit_secs: 0.0,
            tracking_body_hit_secs: 0.0,
            prev_aim_dir: DVec3::new(0.0, 0.0, -1.0),
            prev_tracking_aim_dir: None,
            sector_shots: [0; 8],
            sector_hits: [0; 8],
            sector_rt_sum_ns: [0; 8],
            sector_rt_samples: [0; 8],
            miss_sectors: MissSectorCounts::default(),
            flick_ring: FixedFlickRing::default(),
            flick_samples_total: 0,
            flick_undershoots: 0,
            flick_on_targets: 0,
            flick_overshoots: 0,
            flick_err_sum_deg: 0.0,
            flick_abs_err_sum_deg: 0.0,
            flick_dist_sum_deg: 0.0,
            flick_time_sum_ms: 0.0,
            current_on_secs: 0.0,
            current_off_secs: 0.0,
            on_streak_count: 0,
            off_streak_count: 0,
            total_on_secs: 0.0,
            total_off_secs: 0.0,
            max_on_secs: 0.0,
            max_off_secs: 0.0,
            smoothness_weighted_sum: 0.0,
            smoothness_weight_secs: 0.0,
        };
        engine.spawn_initial_targets();
        engine
    }

    pub fn config(&self) -> &ScenarioConfig {
        &self.config
    }

    pub fn targets(&self) -> &[TargetState] {
        &self.targets
    }

    pub fn stats(&self) -> &SessionStats {
        &self.stats
    }

    pub fn is_finished(&self) -> bool {
        self.stats.elapsed_secs >= self.stats.duration_secs
    }

    pub fn recent_flick_samples(&self) -> &[FlickSample] {
        &self.flick_ring.buf[..self.flick_ring.len]
    }

    pub fn scorecard(&self) -> ScorecardMetrics {
        let mut acc_sectors = [0.0_f64; 8];
        let mut rt_sectors_ms = [0.0_f64; 8];
        for i in 0..8 {
            if self.sector_shots[i] > 0 {
                acc_sectors[i] = sanitize_finite(
                    (self.sector_hits[i] as f64 / self.sector_shots[i] as f64) * 100.0,
                );
            }
            if self.sector_rt_samples[i] > 0 {
                rt_sectors_ms[i] = sanitize_finite(
                    (self.sector_rt_sum_ns[i] as f64 / self.sector_rt_samples[i] as f64)
                        / 1_000_000.0,
                );
            }
        }

        let flick_error = if self.flick_samples_total > 0 {
            let n = self.flick_samples_total as f64;
            FlickErrorSummary {
                sample_count: self.flick_samples_total,
                undershoots: self.flick_undershoots,
                on_targets: self.flick_on_targets,
                overshoots: self.flick_overshoots,
                mean_error_deg: sanitize_finite(self.flick_err_sum_deg / n),
                mean_abs_error_deg: sanitize_finite(self.flick_abs_err_sum_deg / n),
                mean_distance_deg: sanitize_finite(self.flick_dist_sum_deg / n),
                mean_shot_time_ms: sanitize_finite(self.flick_time_sum_ms / n),
                recent_samples_count: self.flick_ring.len,
            }
        } else {
            FlickErrorSummary {
                recent_samples_count: self.flick_ring.len,
                ..FlickErrorSummary::default()
            }
        };

        // Finalize open tracking on/off streaks non-destructively for scorecard readout
        let mut total_on = self.total_on_secs;
        let mut count_on = self.on_streak_count;
        let mut max_on = self.max_on_secs;
        if self.current_on_secs > 0.0 {
            total_on += self.current_on_secs;
            count_on += 1;
            max_on = max_on.max(self.current_on_secs);
        }
        let mut total_off = self.total_off_secs;
        let mut count_off = self.off_streak_count;
        let mut max_off = self.max_off_secs;
        if self.current_off_secs > 0.0 {
            total_off += self.current_off_secs;
            count_off += 1;
            max_off = max_off.max(self.current_off_secs);
        }

        let otr = if self.tracking_firing_secs > 0.0 {
            sanitize_finite((self.tracking_hit_secs / self.tracking_firing_secs).clamp(0.0, 1.0))
        } else {
            0.0
        };
        let avg_time_on_ms = if count_on > 0 {
            sanitize_finite((total_on / count_on as f64) * 1000.0)
        } else {
            0.0
        };
        let avg_time_off_ms = if count_off > 0 {
            sanitize_finite((total_off / count_off as f64) * 1000.0)
        } else {
            0.0
        };
        let smoothness = if self.smoothness_weight_secs > 0.0 {
            sanitize_finite(
                (self.smoothness_weighted_sum / self.smoothness_weight_secs).clamp(0.0, 1.0),
            )
        } else {
            0.0
        };

        ScorecardMetrics {
            kill_total: self.stats.kill_total,
            headshots: self.stats.headshots,
            bodyshots: self.stats.bodyshots,
            despawns: self.stats.despawns,
            time_per_kill_ms: self.stats.time_per_kill_ms,
            kills_per_sec: self.stats.kills_per_sec,
            acc_sectors,
            rt_sectors_ms,
            miss_sectors: self.miss_sectors,
            flick_error,
            tracking: TrackingMetrics {
                otr,
                avg_time_on_ms,
                avg_time_off_ms,
                max_time_on_ms: sanitize_finite(max_on * 1000.0),
                max_time_off_ms: sanitize_finite(max_off * 1000.0),
                smoothness,
            },
        }
    }

    pub fn reset(&mut self) {
        self.rng = SmallRng::seed_from_u64(self.config.seed);
        self.targets.clear();
        self.occupied_slots = [0; MAX_SCENARIO_TARGETS];
        self.motion_states = [TargetMotionState::default(); MAX_SCENARIO_TARGETS];
        self.pending_respawns = [PendingRespawn::default(); MAX_SCENARIO_TARGETS];
        self.next_target_id = 1;
        self.stats = SessionStats::new(self.config.duration_secs);
        self.last_hit_ns = None;
        self.last_shot_ns = None;
        self.total_ttk_ns = 0;
        self.ttk_samples = 0;
        self.total_kill_ns = 0;
        self.kill_time_samples = 0;
        self.tracking_vel = DVec3::ZERO;
        self.tracking_reversal_timer = 0.0;
        self.tracking_firing_secs = 0.0;
        self.tracking_hit_secs = 0.0;
        self.tracking_head_hit_secs = 0.0;
        self.tracking_body_hit_secs = 0.0;
        self.prev_aim_dir = DVec3::new(0.0, 0.0, -1.0);
        self.prev_tracking_aim_dir = None;
        self.sector_shots = [0; 8];
        self.sector_hits = [0; 8];
        self.sector_rt_sum_ns = [0; 8];
        self.sector_rt_samples = [0; 8];
        self.miss_sectors = MissSectorCounts::default();
        self.flick_ring.clear();
        self.flick_samples_total = 0;
        self.flick_undershoots = 0;
        self.flick_on_targets = 0;
        self.flick_overshoots = 0;
        self.flick_err_sum_deg = 0.0;
        self.flick_abs_err_sum_deg = 0.0;
        self.flick_dist_sum_deg = 0.0;
        self.flick_time_sum_ms = 0.0;
        self.current_on_secs = 0.0;
        self.current_off_secs = 0.0;
        self.on_streak_count = 0;
        self.off_streak_count = 0;
        self.total_on_secs = 0.0;
        self.total_off_secs = 0.0;
        self.max_on_secs = 0.0;
        self.max_off_secs = 0.0;
        self.smoothness_weighted_sum = 0.0;
        self.smoothness_weight_secs = 0.0;
        self.spawn_initial_targets();
    }

    pub fn tick(&mut self, dt_secs: f64) {
        if !dt_secs.is_finite() || dt_secs <= 0.0 {
            return;
        }
        let dt_f32 = dt_secs as f32;
        for target in &mut self.targets {
            target.hit_flash_secs = (target.hit_flash_secs - dt_f32).max(0.0);
            target.head_flash_secs = (target.head_flash_secs - dt_f32).max(0.0);
        }
        if self.is_finished() {
            return;
        }
        let prev = self.stats.elapsed_secs;
        self.stats.elapsed_secs = (prev + dt_secs).min(self.stats.duration_secs);
        let effective_dt = self.stats.elapsed_secs - prev;
        if effective_dt <= 0.0 {
            return;
        }

        // Update kills_per_sec cleanly
        if self.stats.elapsed_secs > 0.0 {
            self.stats.kills_per_sec =
                sanitize_finite(self.stats.kill_total as f64 / self.stats.elapsed_secs);
        }

        if self.config.kind == ScenarioKind::Tracking {
            self.advance_tracking(effective_dt);
            return;
        }

        self.advance_motion_and_lifetimes(effective_dt);
    }

    pub fn handle_shot(&mut self, ray: &Ray, now_ns: u64) -> ShotOutcome {
        if self.is_finished() {
            return ShotOutcome::Ignored;
        }
        let rules = self.config.kind.rules();
        self.stats.shots += 1;

        let unit_dir = ray.normalized_dir().unwrap_or(DVec3::new(0.0, 0.0, -1.0));
        let nearest_target = self.nearest_target_info(ray.origin, unit_dir);
        let sector_idx = nearest_target
            .map(|(_, dir)| sector_from_displacement(self.prev_aim_dir, dir))
            .unwrap_or(0);
        self.sector_shots[sector_idx] += 1;

        let shot_dt_ms = match self.last_shot_ns {
            Some(prev) if now_ns >= prev => (now_ns - prev) as f64 / 1_000_000.0,
            _ => 0.0,
        };

        // Check zone-aware hit for Headshot bots vs simple sphere/AABB hit
        let zone_hit = if matches!(rules.archetype, BotArchetype::Headshot { .. }) {
            let mut best_zone = None;
            let mut best_dist = f64::INFINITY;
            for t in &self.targets {
                let body = t.body_collider();
                let head = t.head_collider();
                if let Some(hit) = raycast_target_zones(ray, [(t.id, &body, head.as_ref())])
                    && (hit.distance < best_dist
                        || (hit.distance == best_dist && best_zone.is_none()))
                {
                    best_dist = hit.distance;
                    best_zone = Some(hit);
                }
            }
            best_zone
        } else {
            raycast_targets(ray, self.targets.iter().map(|t| (t.id, &t.collider))).map(|h| {
                crate::hit::ZoneHitResult {
                    target_id: h.target_id,
                    distance: h.distance,
                    point: h.point,
                    zone: HitZone::Body,
                }
            })
        };

        match zone_hit {
            Some(hit_res) => {
                self.stats.hits += 1;
                self.stats.streak += 1;
                self.stats.best_streak = self.stats.best_streak.max(self.stats.streak);

                if hit_res.zone == HitZone::Head {
                    self.stats.headshots += 1;
                } else {
                    self.stats.bodyshots += 1;
                }

                self.sector_hits[sector_idx] += 1;
                if let Some(prev) = self.last_shot_ns
                    && now_ns >= prev
                {
                    self.sector_rt_sum_ns[sector_idx] += (now_ns - prev) as u128;
                    self.sector_rt_samples[sector_idx] += 1;
                }

                if let Some((t_center, _)) = nearest_target {
                    self.record_flick_sample(ray.origin, unit_dir, t_center, true, shot_dt_ms);
                }

                if let Some(prev_ns) = self.last_hit_ns
                    && now_ns >= prev_ns
                {
                    self.total_ttk_ns += (now_ns - prev_ns) as u128;
                    self.ttk_samples += 1;
                    self.stats.mean_ttk_ms = sanitize_finite(
                        (self.total_ttk_ns as f64 / self.ttk_samples as f64) / 1_000_000.0,
                    );
                }
                self.last_hit_ns = Some(now_ns);
                self.last_shot_ns = Some(now_ns);
                self.prev_aim_dir = unit_dir;
                self.stats.accuracy_pct =
                    sanitize_finite((self.stats.hits as f64 / self.stats.shots as f64) * 100.0);

                // Apply damage / scoring / respawn
                self.apply_hit_to_target(hit_res.target_id, hit_res.zone, now_ns, rules);

                if self.stats.elapsed_secs > 0.0 {
                    self.stats.kills_per_sec =
                        sanitize_finite(self.stats.kill_total as f64 / self.stats.elapsed_secs);
                }

                ShotOutcome::Hit {
                    target_id: hit_res.target_id,
                    distance: hit_res.distance,
                }
            }
            None => {
                self.stats.misses += 1;
                self.stats.streak = 0;
                self.stats.score -= rules.score_miss;
                self.stats.accuracy_pct =
                    sanitize_finite((self.stats.hits as f64 / self.stats.shots as f64) * 100.0);

                if let Some((t_center, t_dir)) = nearest_target {
                    let (right_u, up_u) = screen_basis(t_dir);
                    let ex = unit_dir.dot(right_u);
                    let ey = unit_dir.dot(up_u);
                    self.miss_sectors.increment_sector(sector_from_xy(ex, ey));
                    self.record_flick_sample(ray.origin, unit_dir, t_center, false, shot_dt_ms);
                }
                self.last_shot_ns = Some(now_ns);
                self.prev_aim_dir = unit_dir;
                ShotOutcome::Miss
            }
        }
    }

    pub fn handle_tracking_sample(&mut self, ray: &Ray, dt_secs: f64, firing: bool) {
        if !firing
            || self.is_finished()
            || !self.config.kind.is_tracking()
            || !dt_secs.is_finite()
            || dt_secs <= 0.0
        {
            return;
        }
        self.tracking_firing_secs += dt_secs;
        self.stats.shots += 1;

        let rules = self.config.kind.rules();
        let unit_dir = ray.normalized_dir().unwrap_or(DVec3::new(0.0, 0.0, -1.0));

        let hit_zone = if matches!(rules.archetype, BotArchetype::Headshot { .. }) {
            let mut found = None;
            for t in &self.targets {
                let body = t.body_collider();
                let head = t.head_collider();
                if let Some(res) = raycast_target_zones(ray, [(t.id, &body, head.as_ref())]) {
                    found = Some(res.zone);
                    break;
                }
            }
            found
        } else if raycast_targets(ray, self.targets.iter().map(|t| (t.id, &t.collider))).is_some() {
            Some(HitZone::Body)
        } else {
            None
        };

        if let Some(zone) = hit_zone {
            self.tracking_hit_secs += dt_secs;
            self.stats.hits += 1;
            self.stats.streak += 1;
            self.stats.best_streak = self.stats.best_streak.max(self.stats.streak);

            if zone == HitZone::Head {
                self.tracking_head_hit_secs += dt_secs;
                self.stats.headshots += 1;
                if let Some(target) = self.targets.first_mut() {
                    target.head_flash_secs = 0.06;
                }
            } else {
                self.tracking_body_hit_secs += dt_secs;
                self.stats.bodyshots += 1;
                if let Some(target) = self.targets.first_mut() {
                    target.hit_flash_secs = 0.06;
                }
            }

            // Update on/off streak durations
            if self.current_off_secs > 0.0 {
                self.total_off_secs += self.current_off_secs;
                self.off_streak_count += 1;
                self.max_off_secs = self.max_off_secs.max(self.current_off_secs);
                self.current_off_secs = 0.0;
            }
            self.current_on_secs += dt_secs;
        } else {
            self.stats.misses += 1;
            self.stats.streak = 0;

            if self.current_on_secs > 0.0 {
                self.total_on_secs += self.current_on_secs;
                self.on_streak_count += 1;
                self.max_on_secs = self.max_on_secs.max(self.current_on_secs);
                self.current_on_secs = 0.0;
            }
            self.current_off_secs += dt_secs;
        }

        // Smoothness: compare player angular velocity vs target angular velocity
        if let Some(prev_dir) = self.prev_tracking_aim_dir
            && let Some(target) = self.targets.first()
        {
            let target_center = target.aim_point();
            let to_target = target_center - ray.origin;
            let dist = to_target.length();
            if dist > 0.1 {
                let target_dir = to_target / dist;
                let target_vel = if self.config.kind == ScenarioKind::Tracking {
                    self.tracking_vel
                } else {
                    self.motion_states[0].vel
                };
                let omega_player = (unit_dir - prev_dir) / dt_secs;
                let omega_target =
                    (target_vel - target_dir * target_vel.dot(target_dir)) / dist.max(0.1);
                let rel_err =
                    (omega_player - omega_target).length() / omega_target.length().max(0.1);
                let sample_smooth = (-rel_err).exp().clamp(0.0, 1.0);
                if sample_smooth.is_finite() {
                    self.smoothness_weighted_sum += sample_smooth * dt_secs;
                    self.smoothness_weight_secs += dt_secs;
                }
            }
        }
        self.prev_tracking_aim_dir = Some(unit_dir);
        self.prev_aim_dir = unit_dir;

        self.stats.accuracy_pct =
            sanitize_finite((self.tracking_hit_secs / self.tracking_firing_secs) * 100.0);
        let miss_secs = self.tracking_firing_secs - self.tracking_hit_secs;
        let hit_score = self.tracking_body_hit_secs * (rules.score_hit as f64)
            + self.tracking_head_hit_secs * (rules.score_hit as f64) * rules.headshot_multiplier;
        self.stats.score =
            hit_score.round() as i64 - (miss_secs * (rules.score_miss as f64)).round() as i64;
    }

    fn alloc_target_id(&mut self) -> u64 {
        let id = self.next_target_id;
        self.next_target_id += 1;
        id
    }

    fn grid_slot_pos(slot: usize) -> DVec3 {
        let col = slot % 3;
        let row = slot / 3;
        DVec3::new(GRID_XS[col], GRID_YS[row], GRIDSHOT_Z)
    }

    fn spawn_initial_targets(&mut self) {
        self.targets.clear();
        self.motion_states = [TargetMotionState::default(); MAX_SCENARIO_TARGETS];
        self.pending_respawns = [PendingRespawn::default(); MAX_SCENARIO_TARGETS];

        match self.config.kind {
            ScenarioKind::Gridshot => {
                let mut pool = [0_usize, 1, 2, 3, 4, 5, 6, 7, 8];
                for i in 0..3 {
                    let j = self.rng.random_range(i..9);
                    pool.swap(i, j);
                    let slot = pool[i];
                    self.occupied_slots[i] = slot;
                    let id = self.alloc_target_id();
                    self.targets.push(TargetState {
                        id,
                        collider: Collider::Sphere {
                            center: Self::grid_slot_pos(slot),
                            radius: GRIDSHOT_RADIUS,
                        },
                        is_anchor: false,
                        hit_flash_secs: 0.0,
                        ..TargetState::default()
                    });
                }
            }
            ScenarioKind::Flick => {
                let id = self.alloc_target_id();
                self.targets.push(TargetState {
                    id,
                    collider: Collider::Sphere {
                        center: FLICK_ANCHOR,
                        radius: FLICK_RADIUS,
                    },
                    is_anchor: true,
                    hit_flash_secs: 0.0,
                    ..TargetState::default()
                });
            }
            ScenarioKind::Microshot => {
                let id = self.alloc_target_id();
                self.targets.push(TargetState {
                    id,
                    collider: Collider::Sphere {
                        center: MICROSHOT_CENTER,
                        radius: MICROSHOT_RADIUS,
                    },
                    is_anchor: false,
                    hit_flash_secs: 0.0,
                    ..TargetState::default()
                });
            }
            ScenarioKind::Tracking => {
                let dir_sign = if self.rng.random_bool(0.5) { 1.0 } else { -1.0 };
                let vy = self.rng.random_range(-0.4..0.4);
                self.tracking_vel = DVec3::new(dir_sign * 2.4, vy, 0.0);
                self.tracking_reversal_timer = self.rng.random_range(0.6..1.5);
                let id = self.alloc_target_id();
                self.targets.push(TargetState {
                    id,
                    collider: Collider::Sphere {
                        center: TRACKING_START,
                        radius: TRACKING_RADIUS,
                    },
                    is_anchor: false,
                    hit_flash_secs: 0.0,
                    ..TargetState::default()
                });
            }
            kind => {
                let rules = kind.rules();
                let count = rules.target_count.min(MAX_SCENARIO_TARGETS);
                for slot_idx in 0..count {
                    let (pos, is_anchor) = if let SpawnerKind::AlternatingAnchor { anchor, .. } =
                        rules.spawner
                        && slot_idx == 0
                    {
                        (anchor, true)
                    } else {
                        (
                            self.sample_area_pos(rules.spawner, rules.target_radius, None, None),
                            false,
                        )
                    };
                    let id = self.alloc_target_id();
                    let yaw = face_origin_yaw(pos, DEFAULT_EYE_ORIGIN);
                    let mut target = TargetState {
                        id,
                        collider: Collider::Sphere {
                            center: pos,
                            radius: rules.target_radius,
                        },
                        is_anchor,
                        hit_flash_secs: 0.0,
                        archetype: rules.archetype,
                        head_flash_secs: 0.0,
                        hp: rules.max_hp,
                        max_hp: rules.max_hp,
                        yaw_rad: yaw,
                        remaining_lifetime_secs: rules.lifetime.lifetime_secs,
                    };
                    self.init_motion_slot(slot_idx, rules.motion, &mut target);
                    self.targets.push(target);
                }
            }
        }
    }

    fn init_motion_slot(
        &mut self,
        slot_idx: usize,
        motion: MotionProfile,
        target: &mut TargetState,
    ) {
        let mut st = TargetMotionState {
            spawn_ns: None,
            spawn_elapsed_secs: self.stats.elapsed_secs,
            ..TargetMotionState::default()
        };
        match motion {
            MotionProfile::Static => {}
            MotionProfile::Strafer {
                speed_range,
                interval_range,
                ..
            } => {
                let sign = if self.rng.random_bool(0.5) { 1.0 } else { -1.0 };
                let spd = self.rng.random_range(speed_range[0]..=speed_range[1]);
                st.vel = DVec3::new(sign * spd, 0.0, 0.0);
                st.target_vel = st.vel;
                st.reversal_timer = self.rng.random_range(interval_range[0]..=interval_range[1]);
            }
            MotionProfile::Vertical {
                speed_range,
                interval_range,
                ..
            } => {
                let sign = if self.rng.random_bool(0.5) { 1.0 } else { -1.0 };
                let spd = self.rng.random_range(speed_range[0]..=speed_range[1]);
                st.vel = DVec3::new(0.0, sign * spd, 0.0);
                st.target_vel = st.vel;
                st.reversal_timer = self.rng.random_range(interval_range[0]..=interval_range[1]);
            }
            MotionProfile::ForwardBack {
                speed_range,
                interval_range,
                ..
            } => {
                let sign = if self.rng.random_bool(0.5) { 1.0 } else { -1.0 };
                let spd = self.rng.random_range(speed_range[0]..=speed_range[1]);
                st.vel = DVec3::new(0.0, 0.0, sign * spd);
                st.target_vel = st.vel;
                st.reversal_timer = self.rng.random_range(interval_range[0]..=interval_range[1]);
            }
            MotionProfile::Jumper { interval_range, .. } => {
                st.reversal_timer = self.rng.random_range(interval_range[0]..=interval_range[1]);
            }
            MotionProfile::Chasing { orbit_speed, .. } => {
                st.orbit_dir = if self.rng.random_bool(0.5) { 1.0 } else { -1.0 };
                st.phase_rad = self.rng.random_range(0.0..std::f64::consts::TAU);
                st.vel = DVec3::new(orbit_speed * st.orbit_dir, 0.0, 0.0);
            }
            MotionProfile::CircleTrack {
                center,
                radius_x,
                radius_y,
                angular_speed,
            } => {
                st.phase_rad = self.rng.random_range(0.0..std::f64::consts::TAU);
                st.orbit_dir = if self.rng.random_bool(0.5) { 1.0 } else { -1.0 };
                let pos = DVec3::new(
                    center.x + radius_x * st.phase_rad.cos(),
                    center.y + radius_y * st.phase_rad.sin(),
                    center.z,
                );
                let omega = angular_speed * st.orbit_dir;
                st.vel = DVec3::new(
                    -radius_x * omega * st.phase_rad.sin(),
                    radius_y * omega * st.phase_rad.cos(),
                    0.0,
                );
                if let Collider::Sphere { radius, .. } = target.collider {
                    target.collider = Collider::Sphere {
                        center: pos,
                        radius,
                    };
                }
            }
            MotionProfile::RandomPath {
                speed_range,
                turn_interval_range,
                bounds_min,
                bounds_max,
                ..
            } => {
                let center = target.center();
                st.waypoint = sample_random_waypoint(&mut self.rng, center, bounds_min, bounds_max);
                let spd = self.rng.random_range(speed_range[0]..=speed_range[1]);
                st.target_vel = (st.waypoint - center).normalize_or_zero() * spd;
                st.vel = st.target_vel * 0.5;
                st.reversal_timer = self
                    .rng
                    .random_range(turn_interval_range[0]..=turn_interval_range[1]);
            }
        }
        if slot_idx < MAX_SCENARIO_TARGETS {
            self.motion_states[slot_idx] = st;
        }
    }

    fn apply_hit_to_target(
        &mut self,
        hit_target_id: u64,
        zone: HitZone,
        now_ns: u64,
        rules: ScenarioRules,
    ) {
        // Legacy baseline scenarios preserve exact M1-M3 behavior & RNG sequence
        match self.config.kind {
            ScenarioKind::Gridshot
            | ScenarioKind::Flick
            | ScenarioKind::Microshot
            | ScenarioKind::Tracking => {
                let streak_bonus = (self.stats.streak.min(10) as i64 - 1) * 10;
                self.stats.score += 100 + streak_bonus;
                if self.config.kind != ScenarioKind::Tracking {
                    self.record_kill_timing(hit_target_id, now_ns);
                    self.stats.kill_total += 1;
                }
                self.respawn_after_hit(hit_target_id, now_ns);
                return;
            }
            _ => {}
        }

        let Some(idx) = self.targets.iter().position(|t| t.id == hit_target_id) else {
            return;
        };

        if matches!(rules.respawn, RespawnPolicy::Persistent) {
            // Tracking / Controlstrafes when clicked directly
            let hit_pts = if zone == HitZone::Head {
                self.targets[idx].head_flash_secs = HIT_FLASH_DURATION_SECS;
                (100.0 * rules.headshot_multiplier).round() as i64
            } else {
                self.targets[idx].hit_flash_secs = HIT_FLASH_DURATION_SECS;
                100
            };
            self.stats.score += hit_pts;
            return;
        }

        let dmg = if zone == HitZone::Head && rules.headshot_multiplier >= 1.5 {
            2_u32
        } else {
            1_u32
        };

        let remaining_hp = self.targets[idx].hp.saturating_sub(dmg);
        self.targets[idx].hp = remaining_hp;

        if remaining_hp > 0 {
            if zone == HitZone::Head {
                self.targets[idx].head_flash_secs = HIT_FLASH_DURATION_SECS;
                self.stats.score +=
                    (rules.score_hit as f64 * rules.headshot_multiplier).round() as i64;
            } else {
                self.targets[idx].hit_flash_secs = HIT_FLASH_DURATION_SECS;
                self.stats.score += rules.score_hit;
            }
            if let MotionProfile::Strafer {
                reverse_on_hit: true,
                ..
            } = rules.motion
            {
                self.motion_states[idx].vel.x = -self.motion_states[idx].vel.x;
                self.motion_states[idx].target_vel.x = -self.motion_states[idx].target_vel.x;
            }
        } else {
            // Lethal hit -> kill + respawn
            if rules.max_hp > 1 && rules.score_hit > 0 {
                let hit_pts = if zone == HitZone::Head {
                    (rules.score_hit as f64 * rules.headshot_multiplier).round() as i64
                } else {
                    rules.score_hit
                };
                self.stats.score += hit_pts;
            }
            let streak_bonus = (self.stats.streak.min(10) as i64 - 1) * 10;
            self.stats.score += rules.score_kill + streak_bonus;
            self.record_kill_timing(hit_target_id, now_ns);
            self.stats.kill_total += 1;
            self.respawn_slot_with_flash(idx, Some(zone), Some(now_ns), rules);
        }
    }

    fn record_kill_timing(&mut self, target_id: u64, now_ns: u64) {
        let motion_state = self
            .targets
            .iter()
            .position(|t| t.id == target_id)
            .map(|idx| self.motion_states[idx]);
        let kill_dur_ns = match motion_state {
            Some(st) => match st.spawn_ns {
                Some(s_ns) if now_ns >= s_ns => Some((now_ns - s_ns) as u128),
                None => {
                    if self.stats.elapsed_secs > st.spawn_elapsed_secs
                        || st.spawn_elapsed_secs > 0.0
                    {
                        let secs = (self.stats.elapsed_secs - st.spawn_elapsed_secs).max(0.0);
                        Some((secs * 1_000_000_000.0).round() as u128)
                    } else {
                        None
                    }
                }
                Some(_) => {
                    if self.stats.elapsed_secs > st.spawn_elapsed_secs
                        || st.spawn_elapsed_secs > 0.0
                    {
                        let secs = (self.stats.elapsed_secs - st.spawn_elapsed_secs).max(0.0);
                        Some((secs * 1_000_000_000.0).round() as u128)
                    } else {
                        None
                    }
                }
            },
            None => None,
        };
        if let Some(dur) = kill_dur_ns {
            self.total_kill_ns += dur;
            self.kill_time_samples += 1;
            self.stats.time_per_kill_ms = sanitize_finite(
                (self.total_kill_ns as f64 / self.kill_time_samples as f64) / 1_000_000.0,
            );
        }
    }

    fn respawn_after_hit(&mut self, hit_target_id: u64, now_ns: u64) {
        match self.config.kind {
            ScenarioKind::Gridshot => {
                let Some(idx) = self.targets.iter().position(|t| t.id == hit_target_id) else {
                    return;
                };
                let mut free_slots = [0_usize; 6];
                let mut free_count = 0_usize;
                for slot in 0..9 {
                    if !self.occupied_slots[..3].contains(&slot) {
                        free_slots[free_count] = slot;
                        free_count += 1;
                    }
                }
                if free_count == 0 {
                    return;
                }
                let chosen = free_slots[self.rng.random_range(0..free_count)];
                self.occupied_slots[idx] = chosen;
                let new_id = self.alloc_target_id();
                self.targets[idx] = TargetState {
                    id: new_id,
                    collider: Collider::Sphere {
                        center: Self::grid_slot_pos(chosen),
                        radius: GRIDSHOT_RADIUS,
                    },
                    is_anchor: false,
                    hit_flash_secs: HIT_FLASH_DURATION_SECS,
                    ..TargetState::default()
                };
                self.motion_states[idx].spawn_ns = Some(now_ns);
                self.motion_states[idx].spawn_elapsed_secs = self.stats.elapsed_secs;
            }
            ScenarioKind::Flick => {
                let was_anchor = self.targets.first().is_some_and(|t| t.is_anchor);
                let new_id = self.alloc_target_id();
                if was_anchor {
                    let pos = self.sample_flick_peripheral();
                    self.targets[0] = TargetState {
                        id: new_id,
                        collider: Collider::Sphere {
                            center: pos,
                            radius: FLICK_RADIUS,
                        },
                        is_anchor: false,
                        hit_flash_secs: HIT_FLASH_DURATION_SECS,
                        ..TargetState::default()
                    };
                } else {
                    self.targets[0] = TargetState {
                        id: new_id,
                        collider: Collider::Sphere {
                            center: FLICK_ANCHOR,
                            radius: FLICK_RADIUS,
                        },
                        is_anchor: true,
                        hit_flash_secs: HIT_FLASH_DURATION_SECS,
                        ..TargetState::default()
                    };
                }
                self.motion_states[0].spawn_ns = Some(now_ns);
                self.motion_states[0].spawn_elapsed_secs = self.stats.elapsed_secs;
            }
            ScenarioKind::Microshot => {
                let prev_pos = match self.targets.first().map(|t| t.collider) {
                    Some(Collider::Sphere { center, .. }) => center,
                    _ => MICROSHOT_CENTER,
                };
                let new_pos = self.sample_microshot_pos(prev_pos);
                let new_id = self.alloc_target_id();
                self.targets[0] = TargetState {
                    id: new_id,
                    collider: Collider::Sphere {
                        center: new_pos,
                        radius: MICROSHOT_RADIUS,
                    },
                    is_anchor: false,
                    hit_flash_secs: HIT_FLASH_DURATION_SECS,
                    ..TargetState::default()
                };
                self.motion_states[0].spawn_ns = Some(now_ns);
                self.motion_states[0].spawn_elapsed_secs = self.stats.elapsed_secs;
            }
            ScenarioKind::Tracking => {
                if let Some(target) = self.targets.first_mut() {
                    target.hit_flash_secs = HIT_FLASH_DURATION_SECS;
                }
            }
            _ => {}
        }
    }

    fn respawn_slot_with_flash(
        &mut self,
        idx: usize,
        flash_zone: Option<HitZone>,
        spawn_ns: Option<u64>,
        rules: ScenarioRules,
    ) {
        let prev_center = self.targets[idx].center();
        let was_anchor = self.targets[idx].is_anchor;
        let (new_pos, new_anchor) = match rules.spawner {
            SpawnerKind::AlternatingAnchor {
                anchor,
                min_dist,
                max_dist,
                bounds_x,
                bounds_y,
            } => {
                if was_anchor {
                    (
                        self.sample_ring_peripheral(anchor, min_dist, max_dist, bounds_x, bounds_y),
                        false,
                    )
                } else {
                    (anchor, true)
                }
            }
            _ => (
                self.sample_area_pos(
                    rules.spawner,
                    rules.target_radius,
                    Some(idx),
                    Some(prev_center),
                ),
                false,
            ),
        };

        let new_id = self.alloc_target_id();
        let yaw = face_origin_yaw(new_pos, DEFAULT_EYE_ORIGIN);
        let mut new_target = TargetState {
            id: new_id,
            collider: Collider::Sphere {
                center: new_pos,
                radius: rules.target_radius,
            },
            is_anchor: new_anchor,
            hit_flash_secs: if flash_zone == Some(HitZone::Body) {
                HIT_FLASH_DURATION_SECS
            } else {
                0.0
            },
            archetype: rules.archetype,
            head_flash_secs: if flash_zone == Some(HitZone::Head) {
                HIT_FLASH_DURATION_SECS
            } else {
                0.0
            },
            hp: rules.max_hp,
            max_hp: rules.max_hp,
            yaw_rad: yaw,
            remaining_lifetime_secs: rules.lifetime.lifetime_secs,
        };
        self.init_motion_slot(idx, rules.motion, &mut new_target);
        self.motion_states[idx].spawn_ns = spawn_ns;
        self.targets[idx] = new_target;
    }

    fn sample_area_pos(
        &mut self,
        spawner: SpawnerKind,
        radius: f64,
        exclude_idx: Option<usize>,
        prev_pos: Option<DVec3>,
    ) -> DVec3 {
        match spawner {
            SpawnerKind::Area {
                min,
                max,
                min_separation,
            } => {
                let mut best_candidate = (min + max) * 0.5;
                let mut best_min_dist = -1.0_f64;

                for _ in 0..32 {
                    let x = if (max.x - min.x).abs() > 1e-6 {
                        self.rng.random_range(min.x..=max.x)
                    } else {
                        min.x
                    };
                    let y = if (max.y - min.y).abs() > 1e-6 {
                        self.rng.random_range(min.y..=max.y)
                    } else {
                        min.y
                    };
                    let z = if (max.z - min.z).abs() > 1e-6 {
                        self.rng.random_range(min.z..=max.z)
                    } else {
                        min.z
                    };
                    let candidate = DVec3::new(x, y, z);

                    let mut ok = true;
                    let mut nearest = f64::INFINITY;
                    if let Some(prev) = prev_pos {
                        let d = (candidate - prev).length();
                        nearest = nearest.min(d);
                        if d < min_separation {
                            ok = false;
                        }
                    }
                    for (i, t) in self.targets.iter().enumerate() {
                        if Some(i) == exclude_idx {
                            continue;
                        }
                        if let Collider::Sphere {
                            center,
                            radius: r_j,
                        } = t.collider
                        {
                            let d = (candidate - center).length();
                            nearest = nearest.min(d - (radius + r_j));
                            if d <= radius + r_j + min_separation {
                                ok = false;
                            }
                        }
                    }
                    if ok {
                        return candidate;
                    }
                    if nearest > best_min_dist {
                        best_min_dist = nearest;
                        best_candidate = candidate;
                    }
                }

                // Deterministic grid-scan fallback
                for gx in 0..5 {
                    for gy in 0..4 {
                        let fx = gx as f64 / 4.0;
                        let fy = gy as f64 / 3.0;
                        let candidate = DVec3::new(
                            min.x + (max.x - min.x) * fx,
                            min.y + (max.y - min.y) * fy,
                            (min.z + max.z) * 0.5,
                        );
                        let mut ok = true;
                        for (i, t) in self.targets.iter().enumerate() {
                            if Some(i) == exclude_idx {
                                continue;
                            }
                            if let Collider::Sphere {
                                center,
                                radius: r_j,
                            } = t.collider
                                && (candidate - center).length() <= radius + r_j + min_separation
                            {
                                ok = false;
                                break;
                            }
                        }
                        if ok {
                            return candidate;
                        }
                    }
                }
                best_candidate
            }
            SpawnerKind::FixedPoint { pos, .. } => pos,
            SpawnerKind::AlternatingAnchor { anchor, .. } => anchor,
            SpawnerKind::Grid {
                cols,
                origin,
                step_x,
                step_y,
                ..
            } => {
                let c = exclude_idx.unwrap_or(0) % cols.max(1);
                let r = exclude_idx.unwrap_or(0) / cols.max(1);
                DVec3::new(
                    origin.x + c as f64 * step_x,
                    origin.y + r as f64 * step_y,
                    origin.z,
                )
            }
        }
    }

    fn sample_ring_peripheral(
        &mut self,
        anchor: DVec3,
        min_dist: f64,
        max_dist: f64,
        bounds_x: [f64; 2],
        bounds_y: [f64; 2],
    ) -> DVec3 {
        for _ in 0..32 {
            let angle = self.rng.random_range(0.0..std::f64::consts::TAU);
            let radius = self.rng.random_range(min_dist..max_dist);
            let x = (anchor.x + radius * angle.cos()).clamp(bounds_x[0], bounds_x[1]);
            let y = (anchor.y + radius * angle.sin()).clamp(bounds_y[0], bounds_y[1]);
            let dist_sq = (x - anchor.x).powi(2) + (y - anchor.y).powi(2);
            if dist_sq >= min_dist * min_dist {
                return DVec3::new(x, y, anchor.z);
            }
        }
        let sign = if self.rng.random_bool(0.5) { 1.0 } else { -1.0 };
        let radius = self.rng.random_range(min_dist..max_dist);
        DVec3::new(
            (anchor.x + sign * radius).clamp(bounds_x[0], bounds_x[1]),
            anchor.y,
            anchor.z,
        )
    }

    fn sample_flick_peripheral(&mut self) -> DVec3 {
        self.sample_ring_peripheral(FLICK_ANCHOR, 1.8, 3.4, [-3.4, 3.4], [0.65, 3.2])
    }

    fn sample_microshot_pos(&mut self, prev_pos: DVec3) -> DVec3 {
        for _ in 0..32 {
            let angle = self.rng.random_range(0.0..std::f64::consts::TAU);
            let r = self.rng.random_range(0.35..1.05);
            let candidate = DVec3::new(
                MICROSHOT_CENTER.x + r * angle.cos(),
                MICROSHOT_CENTER.y + r * angle.sin(),
                MICROSHOT_CENTER.z,
            );
            if (candidate - prev_pos).length() >= 0.40 {
                return candidate;
            }
        }
        let offset = prev_pos - MICROSHOT_CENTER;
        let dir = if offset.length() > 1e-6 {
            -offset.normalize()
        } else {
            DVec3::X
        };
        MICROSHOT_CENTER + dir * 0.75
    }

    fn advance_tracking(&mut self, effective_dt: f64) {
        let Some(target) = self.targets.first_mut() else {
            return;
        };
        let Collider::Sphere { mut center, .. } = target.collider else {
            return;
        };
        center += self.tracking_vel * effective_dt;

        if center.x <= TRACKING_MIN_X {
            center.x = TRACKING_MIN_X;
            self.tracking_vel.x = self.tracking_vel.x.abs();
        } else if center.x >= TRACKING_MAX_X {
            center.x = TRACKING_MAX_X;
            self.tracking_vel.x = -self.tracking_vel.x.abs();
        }

        if center.y <= TRACKING_MIN_Y {
            center.y = TRACKING_MIN_Y;
            self.tracking_vel.y = self.tracking_vel.y.abs();
        } else if center.y >= TRACKING_MAX_Y {
            center.y = TRACKING_MAX_Y;
            self.tracking_vel.y = -self.tracking_vel.y.abs();
        }

        self.tracking_reversal_timer -= effective_dt;
        if self.tracking_reversal_timer <= 0.0 {
            let speed_x = self.rng.random_range(1.6..3.6);
            let new_sign = -self.tracking_vel.x.signum();
            let vy = self.rng.random_range(-0.7..0.7);
            self.tracking_vel = DVec3::new(new_sign * speed_x, vy, 0.0);
            self.tracking_reversal_timer = self.rng.random_range(0.55..1.45);
        }

        target.collider = Collider::Sphere {
            center,
            radius: TRACKING_RADIUS,
        };
    }

    fn advance_motion_and_lifetimes(&mut self, effective_dt: f64) {
        let rules = self.config.kind.rules();
        self.advance_motion_and_lifetimes_with_rules(effective_dt, rules);
    }

    fn advance_motion_and_lifetimes_with_rules(&mut self, effective_dt: f64, rules: ScenarioRules) {
        let target_len = self.targets.len().min(MAX_SCENARIO_TARGETS);

        for idx in 0..target_len {
            // Advance motion
            let Collider::Sphere { mut center, radius } = self.targets[idx].collider else {
                continue;
            };
            let st = &mut self.motion_states[idx];
            match rules.motion {
                MotionProfile::Static => {}
                MotionProfile::Strafer {
                    speed_range,
                    interval_range,
                    dampener,
                    bounds_min,
                    bounds_max,
                    ..
                } => {
                    let blend = (dampener.clamp(0.05, 1.0) * (effective_dt * 12.0)).clamp(0.0, 1.0);
                    st.vel = st.vel.lerp(st.target_vel, blend);
                    center += st.vel * effective_dt;

                    if center.x <= bounds_min.x {
                        center.x = bounds_min.x;
                        st.vel.x = st.vel.x.abs();
                        st.target_vel.x = st.target_vel.x.abs();
                    } else if center.x >= bounds_max.x {
                        center.x = bounds_max.x;
                        st.vel.x = -st.vel.x.abs();
                        st.target_vel.x = -st.target_vel.x.abs();
                    }
                    center.y = center.y.clamp(bounds_min.y, bounds_max.y);
                    center.z = center.z.clamp(bounds_min.z, bounds_max.z);

                    st.reversal_timer -= effective_dt;
                    if st.reversal_timer <= 0.0 {
                        let spd = self.rng.random_range(speed_range[0]..=speed_range[1]);
                        let new_sign = -st.target_vel.x.signum();
                        let sign = if new_sign == 0.0 { 1.0 } else { new_sign };
                        st.target_vel = DVec3::new(sign * spd, 0.0, 0.0);
                        st.reversal_timer =
                            self.rng.random_range(interval_range[0]..=interval_range[1]);
                    }
                }
                MotionProfile::Vertical {
                    speed_range,
                    interval_range,
                    bounds_y,
                } => {
                    center += st.vel * effective_dt;
                    if center.y <= bounds_y[0] {
                        center.y = bounds_y[0];
                        st.vel.y = st.vel.y.abs();
                    } else if center.y >= bounds_y[1] {
                        center.y = bounds_y[1];
                        st.vel.y = -st.vel.y.abs();
                    }
                    st.reversal_timer -= effective_dt;
                    if st.reversal_timer <= 0.0 {
                        let spd = self.rng.random_range(speed_range[0]..=speed_range[1]);
                        st.vel.y = -st.vel.y.signum() * spd;
                        st.reversal_timer =
                            self.rng.random_range(interval_range[0]..=interval_range[1]);
                    }
                }
                MotionProfile::ForwardBack {
                    speed_range,
                    interval_range,
                    bounds_z,
                } => {
                    center += st.vel * effective_dt;
                    if center.z <= bounds_z[0] {
                        center.z = bounds_z[0];
                        st.vel.z = st.vel.z.abs();
                    } else if center.z >= bounds_z[1] {
                        center.z = bounds_z[1];
                        st.vel.z = -st.vel.z.abs();
                    }
                    st.reversal_timer -= effective_dt;
                    if st.reversal_timer <= 0.0 {
                        let spd = self.rng.random_range(speed_range[0]..=speed_range[1]);
                        st.vel.z = -st.vel.z.signum() * spd;
                        st.reversal_timer =
                            self.rng.random_range(interval_range[0]..=interval_range[1]);
                    }
                }
                MotionProfile::Jumper {
                    jump_vel_range,
                    gravity,
                    interval_range,
                    floor_y,
                    max_y,
                } => {
                    st.vel.y -= gravity * effective_dt;
                    center += st.vel * effective_dt;
                    if center.y <= floor_y {
                        center.y = floor_y;
                        st.vel.y = 0.0;
                    } else if center.y >= max_y {
                        center.y = max_y;
                        st.vel.y = -st.vel.y.abs();
                    }
                    st.reversal_timer -= effective_dt;
                    if st.reversal_timer <= 0.0 && (center.y - floor_y).abs() < 0.05 {
                        st.vel.y = self.rng.random_range(jump_vel_range[0]..=jump_vel_range[1]);
                        st.reversal_timer =
                            self.rng.random_range(interval_range[0]..=interval_range[1]);
                    }
                }
                MotionProfile::Chasing {
                    orbit_speed,
                    dist_range,
                    anchor,
                } => {
                    let omega = orbit_speed * st.orbit_dir;
                    st.phase_rad += omega * effective_dt;
                    let r = (dist_range[0] + dist_range[1]) * 0.5;
                    center = DVec3::new(
                        anchor.x + r * st.phase_rad.cos(),
                        anchor.y,
                        anchor.z + r * st.phase_rad.sin(),
                    );
                    st.vel = DVec3::new(
                        -r * omega * st.phase_rad.sin(),
                        0.0,
                        r * omega * st.phase_rad.cos(),
                    );
                }
                MotionProfile::CircleTrack {
                    center: orbit_center,
                    radius_x,
                    radius_y,
                    angular_speed,
                } => {
                    let omega = angular_speed * st.orbit_dir;
                    st.phase_rad =
                        (st.phase_rad + omega * effective_dt).rem_euclid(std::f64::consts::TAU);
                    center = DVec3::new(
                        orbit_center.x + radius_x * st.phase_rad.cos(),
                        orbit_center.y + radius_y * st.phase_rad.sin(),
                        orbit_center.z,
                    );
                    st.vel = DVec3::new(
                        -radius_x * omega * st.phase_rad.sin(),
                        radius_y * omega * st.phase_rad.cos(),
                        0.0,
                    );
                }
                MotionProfile::RandomPath {
                    speed_range,
                    turn_interval_range,
                    steering_rate,
                    bounds_min,
                    bounds_max,
                } => {
                    st.reversal_timer -= effective_dt;
                    let spd = if st.reversal_timer <= 0.0 || (st.waypoint - center).length() <= 0.35
                    {
                        st.waypoint =
                            sample_random_waypoint(&mut self.rng, center, bounds_min, bounds_max);
                        st.reversal_timer = self
                            .rng
                            .random_range(turn_interval_range[0]..=turn_interval_range[1]);
                        self.rng.random_range(speed_range[0]..=speed_range[1])
                    } else {
                        let cur = st.target_vel.length();
                        if cur > 1e-6 {
                            cur.clamp(speed_range[0], speed_range[1])
                        } else {
                            self.rng.random_range(speed_range[0]..=speed_range[1])
                        }
                    };
                    st.target_vel = (st.waypoint - center).normalize_or_zero() * spd;
                    let alpha = (steering_rate * effective_dt).clamp(0.0, 1.0);
                    st.vel = st.vel.lerp(st.target_vel, alpha);
                    center += st.vel * effective_dt;

                    for axis in 0..3 {
                        if center[axis] <= bounds_min[axis] {
                            center[axis] = bounds_min[axis];
                            st.vel[axis] = st.vel[axis].abs();
                            st.target_vel[axis] = st.target_vel[axis].abs();
                            st.waypoint[axis] = (bounds_min[axis]
                                + (st.waypoint[axis] - bounds_min[axis]).abs())
                            .clamp(bounds_min[axis], bounds_max[axis]);
                        } else if center[axis] >= bounds_max[axis] {
                            center[axis] = bounds_max[axis];
                            st.vel[axis] = -st.vel[axis].abs();
                            st.target_vel[axis] = -st.target_vel[axis].abs();
                            st.waypoint[axis] = (bounds_max[axis]
                                - (bounds_max[axis] - st.waypoint[axis]).abs())
                            .clamp(bounds_min[axis], bounds_max[axis]);
                        }
                    }
                }
            }

            self.targets[idx].collider = Collider::Sphere { center, radius };
            self.targets[idx].yaw_rad = face_origin_yaw(center, DEFAULT_EYE_ORIGIN);

            // Check LifeTimeDespawn
            if let Some(rem) = self.targets[idx].remaining_lifetime_secs.as_mut() {
                *rem -= effective_dt;
                if *rem <= 0.0 {
                    self.stats.despawns += 1;
                    self.stats.score -= rules.lifetime.despawn_penalty;
                    self.stats.streak = 0;
                    self.respawn_slot_with_flash(idx, None, None, rules);
                }
            }
        }
    }

    fn nearest_target_info(&self, origin: DVec3, unit_dir: DVec3) -> Option<(DVec3, DVec3)> {
        let mut best: Option<(f64, DVec3, DVec3)> = None;
        for t in &self.targets {
            let c = t.aim_point();
            let v = c - origin;
            let len = v.length();
            if len > 1e-6 {
                let d = v / len;
                let cos_ang = unit_dir.dot(d).clamp(-1.0, 1.0);
                let ang = cos_ang.acos();
                if best.is_none_or(|(b_ang, _, _)| ang < b_ang) {
                    best = Some((ang, c, d));
                }
            }
        }
        best.map(|(_, c, d)| (c, d))
    }

    fn record_flick_sample(
        &mut self,
        origin: DVec3,
        aim_dir: DVec3,
        target_center: DVec3,
        is_hit: bool,
        shot_time_ms: f64,
    ) {
        let to_target = target_center - origin;
        let len = to_target.length();
        if len <= 1e-6 {
            return;
        }
        let target_dir = to_target / len;
        let start_dir = self.prev_aim_dir.normalize_or_zero();
        let distance_deg = start_dir
            .dot(target_dir)
            .clamp(-1.0, 1.0)
            .acos()
            .to_degrees();

        let n = start_dir.cross(target_dir);
        let (signed_error_rad, degenerate_aligned) = if n.length_squared() > 1e-18 {
            let n_hat = n.normalize();
            let t_at_target = n_hat.cross(target_dir).normalize();
            (
                aim_dir.dot(t_at_target).atan2(aim_dir.dot(target_dir)),
                false,
            )
        } else {
            let err = aim_dir.dot(target_dir).clamp(-1.0, 1.0).acos();
            (err, true)
        };
        let error_deg = signed_error_rad.to_degrees();
        let classification = if is_hit {
            0
        } else if degenerate_aligned || signed_error_rad >= -1e-4 {
            1
        } else {
            -1
        };

        let sample = FlickSample {
            classification,
            error_deg: sanitize_finite(error_deg),
            distance_deg: sanitize_finite(distance_deg),
            shot_time_ms: sanitize_finite(shot_time_ms),
        };
        self.flick_ring.push(sample);
        self.flick_samples_total += 1;
        match classification {
            -1 => self.flick_undershoots += 1,
            1 => self.flick_overshoots += 1,
            _ => self.flick_on_targets += 1,
        }
        self.flick_err_sum_deg += sample.error_deg;
        self.flick_abs_err_sum_deg += sample.error_deg.abs();
        self.flick_dist_sum_deg += sample.distance_deg;
        self.flick_time_sum_ms += sample.shot_time_ms;
    }
}

fn sanitize_finite(v: f64) -> f64 {
    if v.is_finite() { v } else { 0.0 }
}

fn sample_box_point(rng: &mut SmallRng, bounds_min: DVec3, bounds_max: DVec3) -> DVec3 {
    let mut p = DVec3::ZERO;
    for axis in 0..3 {
        let lo = bounds_min[axis];
        let hi = bounds_max[axis];
        p[axis] = if hi - lo > 1e-6 {
            rng.random_range(lo..=hi)
        } else {
            lo
        };
    }
    p
}

fn sample_random_waypoint(
    rng: &mut SmallRng,
    center: DVec3,
    bounds_min: DVec3,
    bounds_max: DVec3,
) -> DVec3 {
    let mut best = sample_box_point(rng, bounds_min, bounds_max);
    let mut best_dist = (best - center).length();
    if best_dist >= 0.5 {
        return best;
    }
    for _ in 0..7 {
        let cand = sample_box_point(rng, bounds_min, bounds_max);
        let dist = (cand - center).length();
        if dist >= 0.5 {
            return cand;
        }
        if dist > best_dist {
            best = cand;
            best_dist = dist;
        }
    }
    best
}

fn face_origin_yaw(pos: DVec3, origin: DVec3) -> f32 {
    let to_cam = origin - pos;
    to_cam.x.atan2(to_cam.z) as f32
}

fn screen_basis(forward: DVec3) -> (DVec3, DVec3) {
    let right = forward.cross(DVec3::Y);
    let right_u = if right.length_squared() > 1e-12 {
        right.normalize()
    } else {
        DVec3::X
    };
    let up_u = right_u.cross(forward).normalize();
    (right_u, up_u)
}

fn sector_from_xy(x: f64, y: f64) -> usize {
    if !x.is_finite() || !y.is_finite() || (x.abs() < 1e-12 && y.abs() < 1e-12) {
        return 0;
    }
    let deg = y.atan2(x).to_degrees();
    (((deg + 22.5).rem_euclid(360.0)) / 45.0).floor() as usize % 8
}

fn sector_from_displacement(from_dir: DVec3, to_dir: DVec3) -> usize {
    let (right_u, up_u) = screen_basis(from_dir);
    sector_from_xy(to_dir.dot(right_u), to_dir.dot(up_u))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sphere_center_and_radius(c: Collider) -> (DVec3, f64) {
        match c {
            Collider::Sphere { center, radius } => (center, radius),
            Collider::Aabb { .. } | Collider::Capsule { .. } => {
                panic!("expected sphere collider")
            }
        }
    }

    fn ray_at_target(origin: DVec3, target: &TargetState) -> Ray {
        let center = target.aim_point();
        Ray::new(origin, center - origin)
    }

    #[test]
    fn deterministic_seed_and_reset_all_modes() {
        let origin = DVec3::new(0.0, 1.6, 0.0);
        for kind in ScenarioKind::ALL {
            let cfg_a = ScenarioConfig {
                kind,
                duration_secs: 30.0,
                seed: 777,
            };
            let cfg_b = ScenarioConfig {
                kind,
                duration_secs: 30.0,
                seed: 777,
            };
            let cfg_other = ScenarioConfig {
                kind,
                duration_secs: 30.0,
                seed: 778,
            };

            let mut eng_a = ScenarioEngine::new(cfg_a);
            let mut eng_b = ScenarioEngine::new(cfg_b);
            let mut eng_other = ScenarioEngine::new(cfg_other);
            assert_eq!(eng_a.targets(), eng_b.targets());

            let initial_snapshot = eng_a.targets().to_vec();
            for step in 1..=5_u64 {
                eng_a.tick(0.05);
                eng_b.tick(0.05);
                eng_other.tick(0.05);
                let ray_a = ray_at_target(origin, &eng_a.targets()[0]);
                let ray_b = ray_at_target(origin, &eng_b.targets()[0]);
                let ray_other = ray_at_target(origin, &eng_other.targets()[0]);
                eng_a.handle_shot(&ray_a, step * 100_000_000);
                eng_b.handle_shot(&ray_b, step * 100_000_000);
                eng_other.handle_shot(&ray_other, step * 100_000_000);
            }
            assert_eq!(eng_a.targets(), eng_b.targets());
            assert_eq!(eng_a.stats(), eng_b.stats());

            if !kind.is_tracking() {
                assert_ne!(eng_a.targets(), eng_other.targets());
            } else {
                let mut tr_a = ScenarioEngine::new(cfg_a);
                let mut tr_c = ScenarioEngine::new(ScenarioConfig {
                    kind,
                    duration_secs: 30.0,
                    seed: 99999,
                });
                let mut diverged = false;
                for _ in 0..20 {
                    tr_a.tick(0.1);
                    tr_c.tick(0.1);
                    if tr_a.targets() != tr_c.targets() {
                        diverged = true;
                        break;
                    }
                }
                assert!(diverged, "tracking scenario {kind} should diverge by seed");
            }

            let post_run_targets = eng_a.targets().to_vec();
            eng_a.reset();
            assert_eq!(eng_a.targets(), initial_snapshot.as_slice());
            assert_eq!(eng_a.stats().shots, 0);
            for step in 1..=5_u64 {
                eng_a.tick(0.05);
                let ray_a = ray_at_target(origin, &eng_a.targets()[0]);
                eng_a.handle_shot(&ray_a, step * 100_000_000);
            }
            assert_eq!(eng_a.targets(), post_run_targets.as_slice());
        }
    }

    #[test]
    fn gridshot_3_non_overlapping_and_free_slot_respawn() {
        let origin = DVec3::new(0.0, 1.6, 0.0);
        let mut eng = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Gridshot,
            duration_secs: 30.0,
            seed: 42,
        });
        assert_eq!(eng.targets().len(), 3);

        for i in 0..3 {
            for j in (i + 1)..3 {
                let (ci, ri) = sphere_center_and_radius(eng.targets()[i].collider);
                let (cj, rj) = sphere_center_and_radius(eng.targets()[j].collider);
                assert!((ci - cj).length() > ri + rj);
            }
        }

        let before_positions: Vec<DVec3> = eng
            .targets()
            .iter()
            .map(|t| sphere_center_and_radius(t.collider).0)
            .collect();
        let hit_id = eng.targets()[0].id;
        let ray = ray_at_target(origin, &eng.targets()[0]);
        let outcome = eng.handle_shot(&ray, 1_000_000);
        assert!(matches!(outcome, ShotOutcome::Hit { target_id, .. } if target_id == hit_id));
        assert_eq!(eng.stats().hits, 1);
        assert_eq!(eng.stats().shots, 1);
        assert_eq!(eng.stats().streak, 1);
        assert_eq!(eng.stats().score, 100);
        assert!(eng.targets()[0].hit_flash_secs > 0.0);
        assert_ne!(eng.targets()[0].id, hit_id);

        let new_pos = sphere_center_and_radius(eng.targets()[0].collider).0;
        assert!(!before_positions.contains(&new_pos));

        let miss_ray = Ray::new(origin, DVec3::new(0.0, 1.0, 0.0));
        assert_eq!(eng.handle_shot(&miss_ray, 2_000_000), ShotOutcome::Miss);
        assert_eq!(eng.stats().streak, 0);
        assert_eq!(eng.stats().best_streak, 1);
        assert_eq!(eng.stats().score, 75);
        assert_eq!(eng.stats().misses, 1);
        assert_eq!(eng.stats().shots, 2);
    }

    #[test]
    fn flick_alternates_anchor_and_peripheral() {
        let origin = DVec3::new(0.0, 1.6, 0.0);
        let mut eng = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Flick,
            duration_secs: 30.0,
            seed: 123,
        });
        assert_eq!(eng.targets().len(), 1);
        assert!(eng.targets()[0].is_anchor);

        for i in 0..10 {
            let expected_anchor = i % 2 == 0;
            assert_eq!(eng.targets()[0].is_anchor, expected_anchor);
            let (center, _) = sphere_center_and_radius(eng.targets()[0].collider);
            if !expected_anchor {
                let xy_dist = ((center.x - FLICK_ANCHOR.x).powi(2)
                    + (center.y - FLICK_ANCHOR.y).powi(2))
                .sqrt();
                assert!(xy_dist >= 1.8 - 1e-9, "peripheral too close: {xy_dist}");
            }
            let ray = ray_at_target(origin, &eng.targets()[0]);
            assert!(matches!(
                eng.handle_shot(&ray, (i as u64 + 1) * 100_000),
                ShotOutcome::Hit { .. }
            ));
        }
    }

    #[test]
    fn microshot_tight_cluster_and_min_jump() {
        let origin = DVec3::new(0.0, 1.6, 0.0);
        let mut eng = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Microshot,
            duration_secs: 30.0,
            seed: 99,
        });
        assert_eq!(eng.targets().len(), 1);

        let mut prev = sphere_center_and_radius(eng.targets()[0].collider).0;
        for step in 1..=25_u64 {
            let ray = ray_at_target(origin, &eng.targets()[0]);
            assert!(matches!(
                eng.handle_shot(&ray, step * 50_000_000),
                ShotOutcome::Hit { .. }
            ));
            let (center, radius) = sphere_center_and_radius(eng.targets()[0].collider);
            assert_eq!(radius, MICROSHOT_RADIUS);
            assert!((center - MICROSHOT_CENTER).length() <= 1.05 + 1e-9);
            assert!((center - prev).length() >= 0.40 - 1e-9);
            prev = center;
        }
    }

    #[test]
    fn tracking_bounded_motion_and_time_weighted_stats() {
        let origin = DVec3::new(0.0, 1.6, 0.0);
        let mut eng = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Tracking,
            duration_secs: 20.0,
            seed: 7,
        });
        for _ in 0..500 {
            eng.tick(0.016);
            let (center, _) = sphere_center_and_radius(eng.targets()[0].collider);
            assert!(center.x >= TRACKING_MIN_X && center.x <= TRACKING_MAX_X);
            assert!(center.y >= TRACKING_MIN_Y && center.y <= TRACKING_MAX_Y);
        }

        let hit_ray = ray_at_target(origin, &eng.targets()[0]);
        eng.handle_tracking_sample(&hit_ray, 0.1, false);
        assert_eq!(eng.stats().shots, 0);

        let miss_ray = Ray::new(origin, DVec3::new(0.0, 1.0, 0.0));
        eng.handle_tracking_sample(&hit_ray, 0.3, true);
        eng.handle_tracking_sample(&miss_ray, 0.1, true);
        assert_eq!(eng.stats().shots, 2);
        assert_eq!(eng.stats().hits, 1);
        assert_eq!(eng.stats().misses, 1);
        assert!((eng.stats().accuracy_pct - 75.0).abs() <= 1e-9);
        assert_eq!(eng.stats().score, 280);

        let sc = eng.scorecard();
        assert!((sc.tracking.otr - 0.75).abs() <= 1e-9);
        assert!((sc.tracking.avg_time_on_ms - 300.0).abs() <= 1e-9);
        assert!((sc.tracking.avg_time_off_ms - 100.0).abs() <= 1e-9);
    }

    #[test]
    fn post_finish_ignored_and_flash_decay_and_ttk() {
        let origin = DVec3::new(0.0, 1.6, 0.0);
        let mut eng = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Flick,
            duration_secs: 2.0,
            seed: 1,
        });

        let r1 = ray_at_target(origin, &eng.targets()[0]);
        assert!(matches!(
            eng.handle_shot(&r1, 1_000_000_000),
            ShotOutcome::Hit { .. }
        ));
        assert!(eng.targets()[0].hit_flash_secs > 0.0);

        eng.tick(0.5);
        assert_eq!(eng.targets()[0].hit_flash_secs, 0.0);

        let r2 = ray_at_target(origin, &eng.targets()[0]);
        assert!(matches!(
            eng.handle_shot(&r2, 1_200_000_000),
            ShotOutcome::Hit { .. }
        ));

        let r3 = ray_at_target(origin, &eng.targets()[0]);
        assert!(matches!(
            eng.handle_shot(&r3, 1_500_000_000),
            ShotOutcome::Hit { .. }
        ));

        assert!((eng.stats().mean_ttk_ms - 250.0).abs() <= 1e-9);

        eng.tick(5.0);
        assert_eq!(eng.stats().elapsed_secs, 2.0);
        assert!(eng.is_finished());

        let snapshot_stats = *eng.stats();
        let r4 = ray_at_target(origin, &eng.targets()[0]);
        assert_eq!(eng.handle_shot(&r4, 3_000_000_000), ShotOutcome::Ignored);
        assert_eq!(*eng.stats(), snapshot_stats);
    }

    #[test]
    fn new_presets_sixshot_spidershot_1w1t_multiclick_controlstrafes_smoothpill_targetswitch() {
        let origin = DVec3::new(0.0, 1.6, 0.0);

        // FromStr migration: "spidershot" -> Spidershot, "flick" -> Flick
        assert_eq!(
            ScenarioKind::from_str("spidershot").unwrap(),
            ScenarioKind::Spidershot
        );
        assert_eq!(
            ScenarioKind::from_str("flick").unwrap(),
            ScenarioKind::Flick
        );
        assert_eq!(
            ScenarioKind::from_str("1w1t").unwrap(),
            ScenarioKind::OneWallOneTarget
        );
        assert_eq!(
            ScenarioKind::from_str("smooth_pill").unwrap(),
            ScenarioKind::SmoothPill
        );

        // Sixshot: 6 non-overlapping small spheres
        let six = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Sixshot,
            duration_secs: 10.0,
            seed: 1,
        });
        assert_eq!(six.targets().len(), 6);
        for i in 0..6 {
            for j in (i + 1)..6 {
                let (ci, ri) = sphere_center_and_radius(six.targets()[i].collider);
                let (cj, rj) = sphere_center_and_radius(six.targets()[j].collider);
                assert!((ci - cj).length() > ri + rj);
            }
        }

        // 1w1t: lifetime despawn penalty
        let mut one = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::OneWallOneTarget,
            duration_secs: 10.0,
            seed: 2,
        });
        one.tick(2.3);
        assert_eq!(one.stats().despawns, 1);
        assert_eq!(one.stats().score, -50);

        // Multiclick: 4 HP Headshot bot, head hit deals 2 dmg + 2x score + reverses strafe
        let mut multi = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Multiclick,
            duration_secs: 10.0,
            seed: 3,
        });
        assert_eq!(multi.targets()[0].hp, 4);
        assert!(matches!(
            multi.targets()[0].archetype,
            BotArchetype::Headshot { .. }
        ));
        let vel_before = multi.motion_states[0].vel.x;
        let head_ray = Ray::new(origin, multi.targets()[0].aim_point() - origin);
        assert!(matches!(
            multi.handle_shot(&head_ray, 100_000_000),
            ShotOutcome::Hit { .. }
        ));
        assert_eq!(multi.targets()[0].hp, 2);
        assert_eq!(multi.stats().headshots, 1);
        assert_eq!(multi.stats().score, 100);
        assert_eq!(multi.motion_states[0].vel.x, -vel_before);

        // Second headshot kills (hp 2 -> 0) and respawns with hp 4
        let head_ray2 = Ray::new(origin, multi.targets()[0].aim_point() - origin);
        assert!(matches!(
            multi.handle_shot(&head_ray2, 200_000_000),
            ShotOutcome::Hit { .. }
        ));
        assert_eq!(multi.stats().kill_total, 1);
        assert_eq!(multi.targets()[0].hp, 4);

        // Controlstrafes: tracking mode + 2x headshot multiplier + handle_shot support
        let mut ctrl = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Controlstrafes,
            duration_secs: 10.0,
            seed: 4,
        });
        assert!(ctrl.config().kind.is_tracking());
        let c_head = Ray::new(origin, ctrl.targets()[0].aim_point() - origin);
        ctrl.handle_tracking_sample(&c_head, 0.5, true);
        assert_eq!(ctrl.stats().headshots, 1);
        assert_eq!(ctrl.stats().score, 1000); // 0.5 * 1000 * 2.0
        let c_body_pt = ctrl.targets()[0].center();
        let c_body = Ray::new(origin, c_body_pt - origin);
        assert!(matches!(
            ctrl.handle_shot(&c_body, 300_000_000),
            ShotOutcome::Hit { .. }
        ));

        // TargetSwitch: 4 targets, 3 HP each
        let mut ts = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::TargetSwitch,
            duration_secs: 10.0,
            seed: 5,
        });
        assert_eq!(ts.targets().len(), 4);
        let first_id = ts.targets()[0].id;
        for s in 1..=3_u64 {
            let t_pos = ts.targets()[0].center();
            let r = Ray::new(origin, t_pos - origin);
            ts.handle_shot(&r, s * 50_000_000);
        }
        assert_eq!(ts.stats().kill_total, 1);
        assert_ne!(ts.targets()[0].id, first_id);
    }

    #[test]
    fn scorecard_8_sectors_and_flick_error_sign() {
        let origin = DVec3::new(0.0, 1.6, 0.0);
        let mut eng = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Flick,
            duration_secs: 30.0,
            seed: 7,
        });
        // Anchor is straight ahead at (0, 1.6, -10). Start aiming slightly right (+X).
        // Undershoot: stop early to the right of target (x = +1.0)
        eng.prev_aim_dir = DVec3::new(0.2, 0.0, -1.0).normalize();
        let undershoot_ray = Ray::new(origin, DVec3::new(1.0, 0.0, -10.0));
        assert_eq!(
            eng.handle_shot(&undershoot_ray, 200_000_000),
            ShotOutcome::Miss
        );

        // Overshoot: aim from +X past target to x = -1.0
        eng.prev_aim_dir = DVec3::new(0.2, 0.0, -1.0).normalize();
        let overshoot_ray = Ray::new(origin, DVec3::new(-1.0, 0.0, -10.0));
        assert_eq!(
            eng.handle_shot(&overshoot_ray, 300_000_000),
            ShotOutcome::Miss
        );

        // On-target hit
        let hit_ray = ray_at_target(origin, &eng.targets()[0]);
        assert!(matches!(
            eng.handle_shot(&hit_ray, 400_000_000),
            ShotOutcome::Hit { .. }
        ));

        let sc = eng.scorecard();
        assert_eq!(sc.flick_error.undershoots, 1);
        assert_eq!(sc.flick_error.overshoots, 1);
        assert_eq!(sc.flick_error.on_targets, 1);
        assert_eq!(sc.flick_error.sample_count, 3);
        assert!(sc.miss_sectors.right >= 1);
        assert!(sc.miss_sectors.left >= 1);
    }

    #[test]
    fn one_wall_one_target_lifetime_despawn_clears_flash_and_preserves_ttk() {
        let origin = DVec3::new(0.0, 1.6, 0.0);
        let mut eng = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::OneWallOneTarget,
            duration_secs: 15.0,
            seed: 42,
        });

        // Tick 45 * 0.05 = 2.25s to trigger 1w1t LifeTimeDespawn (lifetime = 2.2s)
        for _ in 0..45 {
            eng.tick(0.05);
        }
        assert_eq!(eng.stats().despawns, 1);
        assert_eq!(eng.targets()[0].hit_flash_secs, 0.0);
        assert_eq!(eng.targets()[0].head_flash_secs, 0.0);

        // Tick 5 * 0.05 = 0.25s more, then kill replacement target at t = 2.5s
        for _ in 0..5 {
            eng.tick(0.05);
        }
        let ray = ray_at_target(origin, &eng.targets()[0]);
        assert!(matches!(
            eng.handle_shot(&ray, 2_500_000_000),
            ShotOutcome::Hit { .. }
        ));
        assert_eq!(eng.stats().kill_total, 1);
        assert!(
            (eng.stats().time_per_kill_ms - 250.0).abs() <= 1e-6,
            "expected ~250.0 ms after despawn, got {}",
            eng.stats().time_per_kill_ms
        );

        // Now verify prior last_hit_ns does not corrupt TTK after a subsequent despawn:
        // Replacement target spawned at 2.5s; let it despawn after 2.25s (at t = 4.75s)
        for _ in 0..45 {
            eng.tick(0.05);
        }
        assert_eq!(eng.stats().despawns, 2);
        assert_eq!(eng.targets()[0].hit_flash_secs, 0.0);
        for _ in 0..5 {
            eng.tick(0.05);
        }
        let ray2 = ray_at_target(origin, &eng.targets()[0]);
        assert!(matches!(
            eng.handle_shot(&ray2, 5_000_000_000),
            ShotOutcome::Hit { .. }
        ));
        assert_eq!(eng.stats().kill_total, 2);
        assert!(
            (eng.stats().time_per_kill_ms - 250.0).abs() <= 1e-6,
            "expected mean time_per_kill_ms ~250.0 ms, got {}",
            eng.stats().time_per_kill_ms
        );
    }

    #[test]
    fn motion_profiles_vertical_forward_back_jumper_chasing_bounded_and_finite() {
        let base_rules = ScenarioKind::OneWallOneTarget.rules();
        let profiles = [
            (
                "Vertical",
                MotionProfile::Vertical {
                    speed_range: [1.5, 3.0],
                    interval_range: [0.3, 0.8],
                    bounds_y: [0.8, 2.8],
                },
            ),
            (
                "ForwardBack",
                MotionProfile::ForwardBack {
                    speed_range: [1.5, 3.0],
                    interval_range: [0.3, 0.8],
                    bounds_z: [-14.0, -7.0],
                },
            ),
            (
                "Jumper",
                MotionProfile::Jumper {
                    jump_vel_range: [4.0, 6.5],
                    gravity: 9.8,
                    interval_range: [0.2, 0.6],
                    floor_y: 0.7,
                    max_y: 3.2,
                },
            ),
            (
                "Chasing",
                MotionProfile::Chasing {
                    orbit_speed: 1.8,
                    dist_range: [2.0, 4.0],
                    anchor: DVec3::new(0.0, 1.6, -10.0),
                },
            ),
        ];

        for (label, motion) in profiles {
            let mut eng = ScenarioEngine::new(ScenarioConfig {
                kind: ScenarioKind::OneWallOneTarget,
                duration_secs: 20.0,
                seed: 101,
            });
            let mut rules = base_rules;
            rules.motion = motion;
            rules.lifetime.lifetime_secs = None;
            eng.targets[0].remaining_lifetime_secs = None;
            eng.targets[0].collider = Collider::Sphere {
                center: DVec3::new(0.0, 1.6, -10.0),
                radius: 0.3,
            };
            let mut target_copy = eng.targets[0];
            eng.init_motion_slot(0, motion, &mut target_copy);
            eng.targets[0] = target_copy;

            let mut moved = false;
            let initial_pos = eng.targets[0].center();
            let mut jumper_airborne = false;

            for _ in 0..400 {
                eng.advance_motion_and_lifetimes_with_rules(0.016, rules);
                let (c, _) = sphere_center_and_radius(eng.targets[0].collider);
                let v = eng.motion_states[0].vel;
                assert!(
                    c.is_finite() && v.is_finite(),
                    "{label}: non-finite state c={c:?}, v={v:?}"
                );
                if (c - initial_pos).length() > 1e-3 {
                    moved = true;
                }
                match motion {
                    MotionProfile::Vertical { bounds_y, .. } => {
                        assert!(
                            c.y >= bounds_y[0] - 1e-9 && c.y <= bounds_y[1] + 1e-9,
                            "Vertical y out of bounds: {}",
                            c.y
                        );
                    }
                    MotionProfile::ForwardBack { bounds_z, .. } => {
                        assert!(
                            c.z >= bounds_z[0] - 1e-9 && c.z <= bounds_z[1] + 1e-9,
                            "ForwardBack z out of bounds: {}",
                            c.z
                        );
                    }
                    MotionProfile::Jumper { floor_y, max_y, .. } => {
                        assert!(
                            c.y >= floor_y - 1e-9 && c.y <= max_y + 1e-9,
                            "Jumper y out of bounds: {}",
                            c.y
                        );
                        if c.y > floor_y + 0.1 {
                            jumper_airborne = true;
                        }
                    }
                    MotionProfile::Chasing {
                        dist_range, anchor, ..
                    } => {
                        let expected_r = (dist_range[0] + dist_range[1]) * 0.5;
                        let offset = c - anchor;
                        assert!(
                            (offset.length() - expected_r).abs() <= 1e-6,
                            "Chasing orbit radius mismatch: {}",
                            offset.length()
                        );
                        assert!(v.length() > 0.1, "Chasing velocity should be non-zero");
                        assert!(
                            v.dot(offset).abs() <= 1e-6,
                            "Chasing velocity should be tangential: {}",
                            v.dot(offset)
                        );
                    }
                    _ => unreachable!(),
                }
            }
            assert!(moved, "{label}: target did not move");
            if matches!(motion, MotionProfile::Jumper { .. }) {
                assert!(jumper_airborne, "Jumper never jumped above floor_y");
            }
        }
    }

    #[test]
    fn all_18_scenarios_match_aimlabs_parity_and_depth_bounds() {
        assert_eq!(ScenarioKind::ALL.len(), 18);

        struct ParityRow {
            kind: ScenarioKind,
            slug: &'static str,
            cat: ScenarioCategory,
            count: usize,
            radius: f64,
            dist: f64,
            depth_range: [f64; 2],
            amin: [f32; 3],
            amax: [f32; 3],
            hp: u32,
            tracking: bool,
        }
        let r = |kind, slug, cat, count, radius, dist, depth_range, amin, amax, hp, tracking| {
            ParityRow {
                kind,
                slug,
                cat,
                count,
                radius,
                dist,
                depth_range,
                amin,
                amax,
                hp,
                tracking,
            }
        };
        let expected = [
            r(
                ScenarioKind::Gridshot,
                "gridshot",
                ScenarioCategory::Flick,
                3,
                0.38,
                10.0,
                [-10.0, -10.0],
                [-8.0, 0.0, -13.0],
                [8.0, 7.0, 6.0],
                1,
                false,
            ),
            r(
                ScenarioKind::Flick,
                "flick",
                ScenarioCategory::Flick,
                1,
                0.35,
                10.0,
                [-10.0, -10.0],
                [-8.0, 0.0, -13.0],
                [8.0, 7.0, 6.0],
                1,
                false,
            ),
            r(
                ScenarioKind::Microshot,
                "microshot",
                ScenarioCategory::Flick,
                1,
                0.16,
                11.0,
                [-11.0, -11.0],
                [-8.0, 0.0, -14.0],
                [8.0, 7.0, 6.0],
                1,
                false,
            ),
            r(
                ScenarioKind::Tracking,
                "tracking",
                ScenarioCategory::Track,
                1,
                0.40,
                10.5,
                [-10.5, -10.5],
                [-8.0, 0.0, -14.0],
                [8.0, 7.0, 6.0],
                1,
                true,
            ),
            r(
                ScenarioKind::Sixshot,
                "sixshot",
                ScenarioCategory::Flick,
                6,
                0.12,
                20.5,
                [-20.5, -20.5],
                [-10.0, 0.0, -24.0],
                [10.0, 8.0, 6.0],
                1,
                false,
            ),
            r(
                ScenarioKind::Spidershot,
                "spidershot",
                ScenarioCategory::Flick,
                1,
                0.28,
                12.0,
                [-12.0, -12.0],
                [-9.0, 0.0, -16.0],
                [9.0, 7.0, 6.0],
                1,
                false,
            ),
            r(
                ScenarioKind::OneWallOneTarget,
                "1w1t",
                ScenarioCategory::Flick,
                1,
                0.24,
                12.5,
                [-12.5, -12.5],
                [-9.0, 0.0, -16.0],
                [9.0, 7.0, 6.0],
                1,
                false,
            ),
            r(
                ScenarioKind::Controlstrafes,
                "controlstrafes",
                ScenarioCategory::Track,
                1,
                0.65,
                10.5,
                [-10.5, -10.5],
                [-8.0, 0.0, -14.0],
                [8.0, 7.0, 6.0],
                1,
                true,
            ),
            r(
                ScenarioKind::SmoothPill,
                "smooth_pill",
                ScenarioCategory::Track,
                1,
                0.52,
                32.0,
                [-32.0, -32.0],
                [-14.0, 0.0, -36.0],
                [14.0, 10.0, 6.0],
                1,
                true,
            ),
            r(
                ScenarioKind::Multiclick,
                "multiclick",
                ScenarioCategory::Switch,
                1,
                0.62,
                12.0,
                [-12.0, -12.0],
                [-9.0, 0.0, -16.0],
                [9.0, 7.0, 6.0],
                4,
                false,
            ),
            r(
                ScenarioKind::TargetSwitch,
                "target_switch",
                ScenarioCategory::Switch,
                4,
                0.28,
                18.0,
                [-20.0, -16.0],
                [-10.0, 0.0, -23.0],
                [10.0, 8.0, 6.0],
                3,
                false,
            ),
            r(
                ScenarioKind::Motionshot,
                "motionshot",
                ScenarioCategory::Flick,
                1,
                0.30,
                14.0,
                [-16.5, -11.5],
                [-10.0, 0.0, -20.0],
                [10.0, 8.0, 6.0],
                1,
                false,
            ),
            r(
                ScenarioKind::Strafetrack,
                "strafetrack",
                ScenarioCategory::Track,
                1,
                0.34,
                14.0,
                [-16.0, -12.0],
                [-10.0, 0.0, -19.0],
                [10.0, 8.0, 6.0],
                1,
                true,
            ),
            r(
                ScenarioKind::Spheretrack,
                "spheretrack",
                ScenarioCategory::Track,
                1,
                0.30,
                16.0,
                [-19.5, -12.5],
                [-11.0, 0.0, -23.0],
                [11.0, 9.0, 6.0],
                1,
                true,
            ),
            r(
                ScenarioKind::Speedtrack,
                "speedtrack",
                ScenarioCategory::Track,
                1,
                0.32,
                8.0,
                [-9.5, -6.5],
                [-8.0, 0.0, -12.0],
                [8.0, 7.0, 6.0],
                1,
                true,
            ),
            r(
                ScenarioKind::Switchtrack,
                "switchtrack",
                ScenarioCategory::Switch,
                3,
                0.24,
                22.0,
                [-25.0, -19.0],
                [-12.0, 0.0, -28.0],
                [12.0, 9.0, 6.0],
                3,
                false,
            ),
            r(
                ScenarioKind::Headshot,
                "headshot",
                ScenarioCategory::Flick,
                2,
                0.55,
                15.8,
                [-17.0, -14.5],
                [-10.0, 0.0, -20.0],
                [10.0, 8.0, 6.0],
                1,
                false,
            ),
            r(
                ScenarioKind::Blinkshot,
                "blinkshot",
                ScenarioCategory::Flick,
                1,
                0.30,
                26.0,
                [-31.0, -21.0],
                [-14.0, 0.0, -35.0],
                [14.0, 10.0, 6.0],
                1,
                false,
            ),
        ];

        for ParityRow {
            kind,
            slug,
            cat,
            count,
            radius,
            dist,
            depth_range,
            amin,
            amax,
            hp,
            tracking,
        } in expected
        {
            assert!(ScenarioKind::ALL.contains(&kind));
            assert_eq!(kind.as_str(), slug);
            assert_eq!(ScenarioKind::from_str(slug).unwrap(), kind);
            assert_eq!(kind.category(), cat);
            assert!(!kind.display_name().is_empty());
            assert!(!kind.summary().is_empty());
            assert_eq!(kind.is_tracking(), tracking);

            let depth = kind.arena_depth();
            assert_eq!(depth.arena_bounds_min, amin);
            assert_eq!(depth.arena_bounds_max, amax);
            assert!((depth.nominal_distance_m - dist).abs() < 1e-9);
            assert_eq!(depth.depth_range_m, depth_range);

            let rules = kind.rules();
            assert_eq!(rules.target_count, count);
            assert!((rules.target_radius - radius).abs() < 1e-9);
            assert_eq!(rules.max_hp, hp);

            let min_allowed = DVec3::new(
                amin[0] as f64 + radius,
                amin[1] as f64 + radius,
                amin[2] as f64 + radius,
            );
            let max_allowed = DVec3::new(
                amax[0] as f64 - radius,
                amax[1] as f64 - radius,
                (amax[2] as f64 - radius).min(-2.0),
            );

            let eng = ScenarioEngine::new(ScenarioConfig {
                kind,
                duration_secs: 30.0,
                seed: 42,
            });
            assert_eq!(eng.targets().len(), count);
            for t in eng.targets() {
                let (c, r) = sphere_center_and_radius(t.collider);
                assert!((r - radius).abs() < 1e-9);
                for axis in 0..3 {
                    assert!(
                        c[axis] >= min_allowed[axis] - 1e-9 && c[axis] <= max_allowed[axis] + 1e-9,
                        "{kind} target axis {axis} out of arena bounds: {} not in [{}, {}]",
                        c[axis],
                        min_allowed[axis],
                        max_allowed[axis]
                    );
                }
                assert!(
                    c.z >= depth.depth_range_m[0] - 1e-9 && c.z <= depth.depth_range_m[1] + 1e-9,
                    "{kind} z={} outside depth_range {:?}",
                    c.z,
                    depth.depth_range_m
                );
            }
        }

        // Alias coverage
        for (alias, expected_kind) in [
            ("motionshot", ScenarioKind::Motionshot),
            ("strafetrack", ScenarioKind::Strafetrack),
            ("strafe_track", ScenarioKind::Strafetrack),
            ("spheretrack", ScenarioKind::Spheretrack),
            ("sphere_track", ScenarioKind::Spheretrack),
            ("speedtrack", ScenarioKind::Speedtrack),
            ("speed_track", ScenarioKind::Speedtrack),
            ("switchtrack", ScenarioKind::Switchtrack),
            ("switch_track", ScenarioKind::Switchtrack),
            ("headshot", ScenarioKind::Headshot),
            ("headshot_precision", ScenarioKind::Headshot),
            ("blinkshot", ScenarioKind::Blinkshot),
            ("pulseshot", ScenarioKind::Blinkshot),
        ] {
            assert_eq!(ScenarioKind::from_str(alias).unwrap(), expected_kind);
        }
    }

    #[test]
    fn random_path_stays_strictly_bounded_and_moves_across_seeds() {
        let modes = [
            ScenarioKind::Motionshot,
            ScenarioKind::Strafetrack,
            ScenarioKind::Spheretrack,
            ScenarioKind::Speedtrack,
            ScenarioKind::Switchtrack,
            ScenarioKind::Blinkshot,
        ];

        for kind in modes {
            let rules = kind.rules();
            let depth = kind.arena_depth();
            let MotionProfile::RandomPath {
                bounds_min,
                bounds_max,
                ..
            } = rules.motion
            else {
                panic!("{kind} expected RandomPath");
            };

            let arena_min = DVec3::from_array(depth.arena_bounds_min.map(f64::from))
                + DVec3::splat(rules.target_radius);
            let arena_max = DVec3::from_array(depth.arena_bounds_max.map(f64::from))
                - DVec3::splat(rules.target_radius);

            for seed in 1..=10_u64 {
                let mut eng = ScenarioEngine::new(ScenarioConfig {
                    kind,
                    duration_secs: 60.0,
                    seed,
                });
                let initial: Vec<DVec3> = eng.targets().iter().map(|t| t.center()).collect();
                let mut max_disp = vec![0.0_f64; initial.len()];
                let mut z_span_min = vec![f64::INFINITY; initial.len()];
                let mut z_span_max = vec![f64::NEG_INFINITY; initial.len()];

                for _ in 0..1200 {
                    eng.tick(0.016);
                    for (i, t) in eng.targets().iter().enumerate() {
                        let c = t.center();
                        assert!(c.is_finite(), "{kind} seed {seed}: non-finite center");
                        for axis in 0..3 {
                            assert!(
                                c[axis] >= bounds_min[axis] - 1e-9
                                    && c[axis] <= bounds_max[axis] + 1e-9,
                                "{kind} seed {seed} axis {axis} out of RandomPath bounds: {} not in [{}, {}]",
                                c[axis],
                                bounds_min[axis],
                                bounds_max[axis]
                            );
                            assert!(
                                c[axis] >= arena_min[axis] - 1e-9
                                    && c[axis] <= arena_max[axis] + 1e-9,
                                "{kind} seed {seed} axis {axis} out of arena bounds"
                            );
                        }
                        assert!(c.z <= -2.0 + 1e-9, "{kind} crossed camera plane z={}", c.z);
                        max_disp[i] = max_disp[i].max((c - initial[i]).length());
                        z_span_min[i] = z_span_min[i].min(c.z);
                        z_span_max[i] = z_span_max[i].max(c.z);
                    }
                }

                for (i, d) in max_disp.iter().enumerate() {
                    assert!(*d > 0.5, "{kind} seed {seed} target {i} barely moved: {d}");
                    if kind != ScenarioKind::Blinkshot {
                        assert!(
                            z_span_max[i] - z_span_min[i] > 0.2,
                            "{kind} seed {seed} target {i} lacked 3D depth movement"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn spidershot_anchor_at_12m_flick_at_10m_and_new_mode_mechanics() {
        let origin = DVec3::new(0.0, 1.6, 0.0);

        let flick = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Flick,
            duration_secs: 20.0,
            seed: 1,
        });
        assert_eq!(flick.targets()[0].center(), DVec3::new(0.0, 1.6, -10.0));

        let mut spider = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Spidershot,
            duration_secs: 20.0,
            seed: 1,
        });
        assert!(spider.targets()[0].is_anchor);
        assert_eq!(spider.targets()[0].center(), DVec3::new(0.0, 1.6, -12.0));
        let r_anchor = ray_at_target(origin, &spider.targets()[0]);
        assert!(matches!(
            spider.handle_shot(&r_anchor, 100_000_000),
            ShotOutcome::Hit { .. }
        ));
        assert!(!spider.targets()[0].is_anchor);
        assert!((spider.targets()[0].center().z - (-12.0)).abs() < 1e-9);

        // Headshot: 2 humanoid targets with 2x headshot multiplier
        let mut hs = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Headshot,
            duration_secs: 20.0,
            seed: 5,
        });
        assert_eq!(hs.targets().len(), 2);
        assert!(matches!(
            hs.targets()[0].archetype,
            BotArchetype::Headshot { head_scale } if (head_scale - 0.85).abs() < 1e-9
        ));
        let hs_ray = Ray::new(origin, hs.targets()[0].aim_point() - origin);
        assert!(matches!(
            hs.handle_shot(&hs_ray, 100_000_000),
            ShotOutcome::Hit { .. }
        ));
        assert_eq!(hs.stats().headshots, 1);
        assert_eq!(hs.stats().kill_total, 1);

        // Blinkshot: 2.6s lifetime despawn with -50 penalty
        let mut blink = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Blinkshot,
            duration_secs: 20.0,
            seed: 9,
        });
        blink.tick(2.65);
        assert_eq!(blink.stats().despawns, 1);
        assert_eq!(blink.stats().score, -50);

        // Switchtrack: 3 moving 3-HP targets
        let mut sw = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Switchtrack,
            duration_secs: 20.0,
            seed: 11,
        });
        assert_eq!(sw.targets().len(), 3);
        let first_id = sw.targets()[0].id;
        for s in 1..=3_u64 {
            let r = ray_at_target(origin, &sw.targets()[0]);
            sw.handle_shot(&r, s * 50_000_000);
        }
        assert_eq!(sw.stats().kill_total, 1);
        assert_ne!(sw.targets()[0].id, first_id);
        assert_eq!(sw.stats().score, 40 * 3 + 150 + 20); // 3 hits (120) + kill (150) + streak bonus (20 for 3rd hit)
    }
}
