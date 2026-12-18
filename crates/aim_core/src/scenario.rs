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
use std::collections::VecDeque;
use std::f64::consts::{FRAC_PI_2, TAU};
use std::fmt;
use std::str::FromStr;

use crate::formats::BrushMesh;
use crate::hit::{Collider, HitZone, Ray, intersect_aabb, raycast_target_zones, raycast_targets};
use crate::movement::Mover;
use crate::physics::{HAMMER_UNIT_TO_METERS, pm_accelerate, pm_friction};
use crate::profile::MovementParams;
use crate::telemetry::{KINEMATIC_SAMPLE_CAPACITY, KinematicInsights};

pub const HIT_FLASH_DURATION_SECS: f32 = 0.12;
pub const MAX_SCENARIO_TARGETS: usize = 16;
pub const FLICK_RING_CAP: usize = 256;
pub const MIN_ANGULAR_DIAMETER_DEG: f64 = 0.3;

/// Computes angular diameter in degrees (`2 * atan(r / d)`) for a sphere of radius `radius_m`
/// at distance `distance_m` from the eye.
pub fn angular_diameter_deg(radius_m: f64, distance_m: f64) -> f64 {
    if !radius_m.is_finite() || radius_m <= 0.0 || !distance_m.is_finite() || distance_m <= 1e-6 {
        return 0.0;
    }
    2.0 * (radius_m / distance_m).atan().to_degrees()
}

/// Derives world target radius in meters from `distance_m` and `angular_deg` (`r = d * tan(theta / 2)`),
/// clamping `angular_deg` to at least `MIN_ANGULAR_DIAMETER_DEG` (`0.3°`).
pub fn radius_for_angular_diameter(distance_m: f64, angular_deg: f64) -> f64 {
    let theta = if angular_deg.is_finite() {
        angular_deg.max(MIN_ANGULAR_DIAMETER_DEG)
    } else {
        MIN_ANGULAR_DIAMETER_DEG
    };
    let d = if distance_m.is_finite() && distance_m > 1e-3 {
        distance_m
    } else {
        1.0
    };
    d * (theta.to_radians() * 0.5).tan()
}

/// Clamps a world radius at spawn `distance_m` so its angular diameter is never `< 0.3°`.
pub fn clamp_radius_min_angular(base_radius_m: f64, distance_m: f64) -> f64 {
    let min_r = radius_for_angular_diameter(distance_m, MIN_ANGULAR_DIAMETER_DEG);
    if base_radius_m.is_finite() && base_radius_m > 0.0 {
        base_radius_m.max(min_r)
    } else {
        min_r
    }
}

/// Humanoid geometry proportions matching `aim_render::arena::build_humanoid_mesh_with_parts` 1:1.
pub const HUMANOID_TORSO_RADIUS_RATIO: f64 = 0.34;
pub const HUMANOID_TORSO_Y_BOT_RATIO: f64 = -0.66;
pub const HUMANOID_TORSO_Y_TOP_RATIO: f64 = 0.20;
pub const HUMANOID_HEAD_RADIUS_RATIO: f64 = 0.24;
pub const HUMANOID_HEAD_Y_CENTER_RATIO: f64 = 0.76;

const GRID_XS: [f64; 3] = [-1.1, 0.0, 1.1];
const GRID_YS: [f64; 3] = [0.65, 1.6, 2.55];
const GRIDSHOT_Z: f64 = -10.0;
const GRIDSHOT_ANGULAR_DEG: f64 = 1.5;
const GRIDSHOT_RADIUS: f64 = 0.130_907_38; // 10.0 * tan(1.5 deg / 2)
const GRIDSHOT_SMALL_ANGULAR_DEG: f64 = 0.85;
const GRIDSHOT_SMALL_RADIUS: f64 = 0.074_177_84; // 10.0 * tan(0.85 deg / 2)
const GRIDSHOT_BIG_ANGULAR_DEG: f64 = 4.6;
const GRIDSHOT_BIG_RADIUS: f64 = 0.401_648_16; // 10.0 * tan(4.6 deg / 2)
const GRIDSHOT_VAL_LONG_DIST_MIN: f64 = 60.0;
const GRIDSHOT_VAL_LONG_DIST_MAX: f64 = 85.0;
const GRIDSHOT_VAL_LONG_NOMINAL: f64 = 72.5;
const GRIDSHOT_VAL_LONG_RADIUS: f64 = 0.26; // ~0.41 deg at 72.5m (0.35 deg at 85m, 0.50 deg at 60m)
const VARIED_SIZE_MULTIPLIERS: [f64; 5] = [0.55, 0.80, 1.0, 1.40, 1.85];

const FLICK_ANCHOR: DVec3 = DVec3::new(0.0, 1.6, -10.0);
const FLICK_RADIUS: f64 = 0.35;

const MICROSHOT_CENTER: DVec3 = DVec3::new(0.0, 1.6, -11.0);
const MICROSHOT_ANGULAR_DEG: f64 = 0.64;
const MICROSHOT_RADIUS: f64 = 0.061_436_12; // 11.0 * tan(0.64 deg / 2)

const TRACKING_START: DVec3 = DVec3::new(0.0, 1.6, -10.5);
const TRACKING_RADIUS: f64 = 0.40;
const TRACKING_MIN_X: f64 = -3.2;
const TRACKING_MAX_X: f64 = 3.2;
const TRACKING_MIN_Y: f64 = 0.85;
const TRACKING_MAX_Y: f64 = 2.55;

const SIXSHOT_ANGULAR_DEG: f64 = 0.45;
const SIXSHOT_RADIUS: f64 = 0.080_503_85; // 20.5 * tan(0.45 deg / 2)
const PINPOINT_CHAIN_ANGULAR_DEG: f64 = 0.45;
const PINPOINT_CHAIN_RADIUS: f64 = 0.054_978_24; // 14.0 * tan(0.45 deg / 2)
const SPIDERSHOT_RADIUS: f64 = 0.28;
const ONE_WALL_ONE_TARGET_RADIUS: f64 = 0.24;
const CONTROLSTRAFES_ANGULAR_DEG: f64 = 3.5;
const CONTROLSTRAFES_RADIUS: f64 = 0.320_792_41; // 10.5 * tan(3.5 deg / 2)
const CLOSE_ORBIT_ANGULAR_DEG: f64 = 3.5;
const CLOSE_ORBIT_RADIUS: f64 = 0.122_206_63; // 4.0 * tan(3.5 deg / 2)
const CLOSE_SPIN_ANGULAR_DEG: f64 = 3.5;
const CLOSE_SPIN_RADIUS: f64 = 0.122_206_63; // 4.0 * tan(3.5 deg / 2)
const FAR_MICRO_WALL_ANGULAR_DEG: f64 = 0.44;
const FAR_MICRO_WALL_RADIUS: f64 = 0.115_192_30; // 30.0 * tan(0.44 deg / 2)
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
pub const SCENARIO_EYE_HEIGHT: f64 = 1.6;
pub const SCENARIO_CROUCH_EYE_HEIGHT: f64 = 1.15;
pub const COUNTER_STRAFE_STILL_SPEED: f64 = 1.485;
const SCENARIO_PLAYER_RADIUS: f64 = 0.35;

const ANGLE_PEEK_COVER: [([f64; 3], [f64; 3]); 2] = [
    ([-4.8, 0.0, -6.6], [-0.25, 2.8, -5.8]),
    ([3.2, 0.0, -14.0], [5.5, 2.8, -13.0]),
];

const JIGGLE_PEEK_COVER: [([f64; 3], [f64; 3]); 2] = [
    ([-6.0, 0.0, -7.0], [-0.35, 2.8, -6.2]),
    ([0.75, 0.0, -7.0], [6.0, 2.8, -6.2]),
];

const CROUCH_PEEK_COVER: [([f64; 3], [f64; 3]); 4] = [
    ([-5.5, 0.0, -6.4], [-2.2, 2.8, -5.6]),
    ([2.2, 0.0, -6.4], [5.5, 2.8, -5.6]),
    ([-2.2, 0.0, -6.4], [2.2, 0.75, -5.6]),
    ([-2.2, 1.32, -6.4], [2.2, 2.8, -5.6]),
];

const COUNTER_STRAFE_COVER: [([f64; 3], [f64; 3]); 1] = [([-0.8, 0.0, -6.8], [0.8, 2.6, -6.0])];

const HEAD_HOLD_COVER: [([f64; 3], [f64; 3]); 2] = [
    ([-5.5, 0.0, -12.6], [-1.15, 2.8, -11.6]),
    ([1.15, 0.0, -12.6], [5.5, 2.8, -11.6]),
];

const FAR_MICRO_WALL_COVER: [([f64; 3], [f64; 3]); 3] = [
    ([-5.5, 0.0, -8.0], [-3.2, 2.6, -7.2]),
    ([3.2, 0.0, -8.0], [5.5, 2.6, -7.2]),
    ([-3.2, 0.0, -7.8], [3.2, 0.72, -7.4]),
];

const PRECISION_MOVEMENT: MovementParams = MovementParams {
    run_speed: 5.4,
    accel: 40.0,
    stop_time: 0.15,
    jump_speed: 4.5,
    gravity: 13.5,
    air_control: 0.3,
    decay: Some([3.3, 28.6]),
};

const MOVEMENT_MOVEMENT: MovementParams = MovementParams {
    run_speed: 5.5,
    accel: 500.0,
    stop_time: 0.03,
    jump_speed: 5.0,
    gravity: 17.5,
    air_control: 0.4,
    decay: None,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CategoryGroup {
    Precision,
    Movement,
}

impl CategoryGroup {
    pub fn label(self) -> &'static str {
        match self {
            Self::Precision => "Precision",
            Self::Movement => "Movement",
        }
    }
}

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

/// Linear RGB colours for one map family's arena (floor, walls, grid lines, ceiling and fog).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MapTheme {
    pub floor: [f32; 3],
    pub wall: [f32; 3],
    pub grid: [f32; 3],
    pub sky: [f32; 3],
}

impl MapTheme {
    /// Slate: maps with no movement, cover or air.
    pub const STILL: Self = Self {
        floor: [0.040, 0.050, 0.066],
        wall: [0.034, 0.040, 0.056],
        grid: [0.130, 0.180, 0.260],
        sky: [0.022, 0.028, 0.040],
    };
    /// Dark sand: cover and peek maps.
    pub const PEEK: Self = Self {
        floor: [0.065, 0.052, 0.038],
        wall: [0.045, 0.040, 0.034],
        grid: [0.230, 0.180, 0.110],
        sky: [0.034, 0.028, 0.022],
    };
    /// Deep teal: Movement maps.
    pub const OPEN: Self = Self {
        floor: [0.024, 0.062, 0.058],
        wall: [0.022, 0.046, 0.046],
        grid: [0.080, 0.260, 0.230],
        sky: [0.016, 0.038, 0.040],
    };
    /// Indigo: airborne targets.
    pub const AIR: Self = Self {
        floor: [0.048, 0.036, 0.078],
        wall: [0.036, 0.030, 0.062],
        grid: [0.200, 0.140, 0.340],
        sky: [0.028, 0.022, 0.052],
    };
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
    WideWall,
    Pasu,
    Popcorn,
    Bounce180,
    Centering,
    CloseFastStrafes,
    AirAether,
    GroundPlaza,
    Pokeball,
    VoxTargetSwitch,
    KinTS,
    ValorantHeadPeek,
    Cs2AngleHold,
    ReflexFlick,
    Decisionshot,
    Audiospatial,
    Skyglider,
    ChaosTrack,
    PinpointChain,
    CloseOrbit,
    SprayControl,
    HandCannon,
    AnglePeek,
    JigglePeek,
    CrouchPeek,
    CounterStrafeTap,
    HeadLevelAngleHold,
    FarMicroWall,
    VerticalArcFlyer,
    Orbit360Tracking,
    DashBlinkTarget,
    Turn180Flick,
    WallRiderArcs,
    CloseSpinTracking,
    WideSwingFlick,
    GridshotBig,
    GridshotSmall,
    GridshotMultiSize,
    GridshotLongRange,
    SlowStrafes,
    MediumStrafes,
    RapidStrafes,
}

impl ScenarioKind {
    pub const BASELINE_ALL: [Self; 4] =
        [Self::Gridshot, Self::Flick, Self::Microshot, Self::Tracking];

    pub const PARITY_18: [Self; 18] = [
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

    pub const ALL: [Self; 60] = [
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
        Self::WideWall,
        Self::Pasu,
        Self::Popcorn,
        Self::Bounce180,
        Self::Centering,
        Self::CloseFastStrafes,
        Self::AirAether,
        Self::GroundPlaza,
        Self::Pokeball,
        Self::VoxTargetSwitch,
        Self::KinTS,
        Self::ValorantHeadPeek,
        Self::Cs2AngleHold,
        Self::ReflexFlick,
        Self::Decisionshot,
        Self::Audiospatial,
        Self::Skyglider,
        Self::ChaosTrack,
        Self::PinpointChain,
        Self::CloseOrbit,
        Self::SprayControl,
        Self::HandCannon,
        Self::AnglePeek,
        Self::JigglePeek,
        Self::CrouchPeek,
        Self::CounterStrafeTap,
        Self::HeadLevelAngleHold,
        Self::FarMicroWall,
        Self::VerticalArcFlyer,
        Self::Orbit360Tracking,
        Self::DashBlinkTarget,
        Self::Turn180Flick,
        Self::WallRiderArcs,
        Self::CloseSpinTracking,
        Self::WideSwingFlick,
        Self::GridshotBig,
        Self::GridshotSmall,
        Self::GridshotMultiSize,
        Self::GridshotLongRange,
        Self::SlowStrafes,
        Self::MediumStrafes,
        Self::RapidStrafes,
    ];

    /// Recoil practice: each one plays with a fixed recoil profile.
    pub const RECOIL_PACK: [Self; 2] = [Self::SprayControl, Self::HandCannon];

    /// Fun pack scenarios added Dec 2026 (our own designs, generic names).
    pub const FUN_PACK: [Self; 4] = [
        Self::Skyglider,
        Self::ChaosTrack,
        Self::PinpointChain,
        Self::CloseOrbit,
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
            Self::WideWall => "wide_wall",
            Self::Pasu => "pasu",
            Self::Popcorn => "popcorn",
            Self::Bounce180 => "bounce180",
            Self::Centering => "centering",
            Self::CloseFastStrafes => "close_fast_strafes",
            Self::AirAether => "air_aether",
            Self::GroundPlaza => "ground_plaza",
            Self::Pokeball => "pokeball",
            Self::VoxTargetSwitch => "vox_target_switch",
            Self::KinTS => "kin_ts",
            Self::ValorantHeadPeek => "valorant_head_peek",
            Self::Cs2AngleHold => "cs2_angle_hold",
            Self::ReflexFlick => "reflex_flick",
            Self::Decisionshot => "decisionshot",
            Self::Audiospatial => "audiospatial",
            Self::Skyglider => "skyglider",
            Self::ChaosTrack => "chaos_track",
            Self::PinpointChain => "pinpoint_chain",
            Self::CloseOrbit => "close_orbit",
            Self::SprayControl => "spray_control",
            Self::HandCannon => "hand_cannon",
            Self::AnglePeek => "angle_peek",
            Self::JigglePeek => "jiggle_peek",
            Self::CrouchPeek => "crouch_peek",
            Self::CounterStrafeTap => "counter_strafe_tap",
            Self::HeadLevelAngleHold => "head_level_angle_hold",
            Self::FarMicroWall => "far_micro_wall",
            Self::VerticalArcFlyer => "vertical_arc_flyer",
            Self::Orbit360Tracking => "orbit_360_tracking",
            Self::DashBlinkTarget => "dash_blink_target",
            Self::Turn180Flick => "turn_180_flick",
            Self::WallRiderArcs => "wall_rider_arcs",
            Self::CloseSpinTracking => "close_spin_tracking",
            Self::WideSwingFlick => "wide_swing_flick",
            Self::GridshotBig => "gridshot_big",
            Self::GridshotSmall => "gridshot_small",
            Self::GridshotMultiSize => "gridshot_multi_size",
            Self::GridshotLongRange => "gridshot_60_85m",
            Self::SlowStrafes => "slow_strafes",
            Self::MediumStrafes => "medium_strafes",
            Self::RapidStrafes => "rapid_strafes",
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
            | Self::Blinkshot
            | Self::WideWall
            | Self::Pasu
            | Self::Popcorn
            | Self::Bounce180
            | Self::ValorantHeadPeek
            | Self::Cs2AngleHold
            | Self::ReflexFlick
            | Self::Decisionshot
            | Self::Audiospatial
            | Self::PinpointChain
            | Self::SprayControl
            | Self::HandCannon
            | Self::AnglePeek
            | Self::JigglePeek
            | Self::CrouchPeek
            | Self::CounterStrafeTap
            | Self::HeadLevelAngleHold
            | Self::FarMicroWall
            | Self::Turn180Flick
            | Self::WideSwingFlick
            | Self::GridshotBig
            | Self::GridshotSmall
            | Self::GridshotMultiSize
            | Self::GridshotLongRange => ScenarioCategory::Flick,
            Self::Tracking
            | Self::Controlstrafes
            | Self::SmoothPill
            | Self::Strafetrack
            | Self::Spheretrack
            | Self::Speedtrack
            | Self::Centering
            | Self::CloseFastStrafes
            | Self::AirAether
            | Self::GroundPlaza
            | Self::Skyglider
            | Self::ChaosTrack
            | Self::CloseOrbit
            | Self::VerticalArcFlyer
            | Self::Orbit360Tracking
            | Self::DashBlinkTarget
            | Self::WallRiderArcs
            | Self::CloseSpinTracking
            | Self::SlowStrafes
            | Self::MediumStrafes
            | Self::RapidStrafes => ScenarioCategory::Track,
            Self::Multiclick
            | Self::TargetSwitch
            | Self::Switchtrack
            | Self::Pokeball
            | Self::VoxTargetSwitch
            | Self::KinTS => ScenarioCategory::Switch,
        }
    }

    pub fn category_group(self) -> CategoryGroup {
        match self {
            Self::Speedtrack
            | Self::CloseFastStrafes
            | Self::Bounce180
            | Self::Popcorn
            | Self::GroundPlaza
            | Self::AirAether
            | Self::ChaosTrack
            | Self::Strafetrack
            | Self::CloseOrbit
            | Self::Skyglider
            | Self::VerticalArcFlyer
            | Self::Orbit360Tracking
            | Self::DashBlinkTarget
            | Self::Turn180Flick
            | Self::WideSwingFlick
            | Self::WallRiderArcs
            | Self::CloseSpinTracking
            | Self::SlowStrafes
            | Self::MediumStrafes
            | Self::RapidStrafes => CategoryGroup::Movement,
            Self::Gridshot
            | Self::Flick
            | Self::Microshot
            | Self::Tracking
            | Self::Sixshot
            | Self::Spidershot
            | Self::OneWallOneTarget
            | Self::Controlstrafes
            | Self::SmoothPill
            | Self::Multiclick
            | Self::TargetSwitch
            | Self::Motionshot
            | Self::Spheretrack
            | Self::Switchtrack
            | Self::Headshot
            | Self::Blinkshot
            | Self::WideWall
            | Self::Pasu
            | Self::Centering
            | Self::Pokeball
            | Self::VoxTargetSwitch
            | Self::KinTS
            | Self::ValorantHeadPeek
            | Self::Cs2AngleHold
            | Self::ReflexFlick
            | Self::Decisionshot
            | Self::Audiospatial
            | Self::PinpointChain
            | Self::SprayControl
            | Self::HandCannon
            | Self::AnglePeek
            | Self::JigglePeek
            | Self::CrouchPeek
            | Self::CounterStrafeTap
            | Self::HeadLevelAngleHold
            | Self::FarMicroWall
            | Self::GridshotBig
            | Self::GridshotSmall
            | Self::GridshotMultiSize
            | Self::GridshotLongRange => CategoryGroup::Precision,
        }
    }

    /// Arena colours for this map's family. First match wins: Air, Peek, Open, Still.
    pub fn map_theme(self) -> MapTheme {
        match self {
            Self::VerticalArcFlyer
            | Self::WallRiderArcs
            | Self::Skyglider
            | Self::AirAether
            | Self::Popcorn
            | Self::Bounce180 => MapTheme::AIR,
            Self::ValorantHeadPeek | Self::Cs2AngleHold => MapTheme::PEEK,
            _ if !self.rules().cover_boxes.is_empty() => MapTheme::PEEK,
            _ if self.category_group() == CategoryGroup::Movement => MapTheme::OPEN,
            _ => MapTheme::STILL,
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
            Self::WideWall => "Wide Wall",
            Self::Pasu => "Pasu",
            Self::Popcorn => "Popcorn",
            Self::Bounce180 => "Bounce 180",
            Self::Centering => "Centering",
            Self::CloseFastStrafes => "Close Fast Strafes",
            Self::AirAether => "Air Aether",
            Self::GroundPlaza => "Ground Plaza",
            Self::Pokeball => "Pokeball",
            Self::VoxTargetSwitch => "Vox Target Switch",
            Self::KinTS => "KinTS",
            Self::ValorantHeadPeek => "Head Peek",
            Self::Cs2AngleHold => "Angle Hold",
            Self::ReflexFlick => "Reflex Flick",
            Self::Decisionshot => "Decisionshot",
            Self::Audiospatial => "Audiospatial",
            Self::Skyglider => "Skyglider",
            Self::ChaosTrack => "Chaos Track",
            Self::PinpointChain => "Pinpoint Chain",
            Self::CloseOrbit => "Close Orbit",
            Self::SprayControl => "Spray Control",
            Self::HandCannon => "Hand Cannon",
            Self::AnglePeek => "Angle Peek",
            Self::JigglePeek => "Jiggle Peek",
            Self::CrouchPeek => "Crouch Peek",
            Self::CounterStrafeTap => "Counter-Strafe Tap",
            Self::HeadLevelAngleHold => "Head-Level Angle Hold",
            Self::FarMicroWall => "Far Micro Wall",
            Self::VerticalArcFlyer => "Vertical Arc Flyer",
            Self::Orbit360Tracking => "360 Orbit Tracking",
            Self::DashBlinkTarget => "Dash & Blink Target",
            Self::Turn180Flick => "180 Turn-Around Flick",
            Self::WallRiderArcs => "Wall-Rider Arcs",
            Self::CloseSpinTracking => "Close-Range Spin Tracking",
            Self::WideSwingFlick => "Wide Swing Flick",
            Self::GridshotBig => "Gridshot Big",
            Self::GridshotSmall => "Gridshot Small",
            Self::GridshotMultiSize => "Gridshot Multi-Size",
            Self::GridshotLongRange => "Gridshot 60-85m (VAL)",
            Self::SlowStrafes => "Slow Strafes",
            Self::MediumStrafes => "Medium Strafes",
            Self::RapidStrafes => "Rapid Strafes",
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
            Self::SmoothPill => "Far 32m elliptical pill orbit for smooth continuous control",
            Self::Multiclick => "4-HP strafing humanoid with multi-hit & 2x headshots",
            Self::TargetSwitch => "4 multi-HP static targets across a deep 18m volume",
            Self::Motionshot => "Single moving click-timing target in bounded 3D space",
            Self::Strafetrack => "High-cadence reactive 3D strafe tracking at 14m",
            Self::Spheretrack => "Organic 3D continuous path tracking at 16m",
            Self::Speedtrack => "Close-range 8m high-velocity reactive tracking",
            Self::Switchtrack => "3 moving 3-HP targets across a deep 22m volume",
            Self::Headshot => "2 tactical humanoid targets at 15.8m with 2x headshots",
            Self::Blinkshot => "Deep 26m 3D random-path chaining with 2.6s lifetime",
            Self::WideWall => "5 small static targets spread across a wide 18m wall",
            Self::Pasu => "Dynamic small wall-moving click-timing orbs",
            Self::Popcorn => "Parabolic gravity-arcing targets for vertical prediction",
            Self::Bounce180 => "Wide-FOV bouncing targets requiring rapid horizontal arcs",
            Self::Centering => "Long steady pill strafes for smooth crosshair centering",
            Self::CloseFastStrafes => "Close-range rapid Source-physics reactive pill strafing",
            Self::AirAether => "Full 3D aerial Source-physics tracking target",
            Self::GroundPlaza => "Fast reactive ground pill tracking with Source acceleration",
            Self::Pokeball => "Auto-fire target switching with regenerating orb health",
            Self::VoxTargetSwitch => "Multi-target strafing pills for rapid target switching",
            Self::KinTS => "Evasive 3D target switching with health regeneration",
            Self::ValorantHeadPeek => "5.4 m/s tactical head-peek 1-taps (r=0.11m head)",
            Self::Cs2AngleHold => "Angle-hold 1-taps (r=0.105m head)",
            Self::ReflexFlick => "Single short-TTL (350-600ms) timed-decay reflex flick",
            Self::Decisionshot => {
                "Cue color followed by 2 choice orbs; match kills, wrong penalizes"
            }
            Self::Audiospatial => "360-degree ring target spawns with spatial audio cues",
            Self::Skyglider => "Floaty airborne flier that glides, hovers and bursts upward",
            Self::ChaosTrack => "Erratic tracking: snap direction changes and surprise dashes",
            Self::PinpointChain => "Tiny targets that each spawn a hair away from the last",
            Self::CloseOrbit => "Close-range orbiter that speeds up, reverses and bobs",
            Self::SprayControl => {
                "Hold fire on a drifting target with the tactical rifle and pull down"
            }
            Self::HandCannon => "Heavy revolver: one big kick per shot, re-center and fire",
            Self::AnglePeek => "Corner cover peek lane with WASD against head-height targets",
            Self::JigglePeek => "Narrow gap jiggle-peek to spot and tap targets behind cover",
            Self::CrouchPeek => "Overhead cover window requiring crouch to clear the sightline",
            Self::CounterStrafeTap => "Center cover peek with moving inaccuracy; stop to 1-tap",
            Self::HeadLevelAngleHold => {
                "Hold a head-height angle beside cover as targets swing out"
            }
            Self::FarMicroWall => "Long-range 30m precision wall with sub-0.5 degree targets",
            Self::VerticalArcFlyer => "High-ceiling open arena with soaring vertical arc flyers",
            Self::Orbit360Tracking => "Full 360-degree continuous orbital tracking with reversals",
            Self::DashBlinkTarget => "Open arena strafer executing high-speed dash-blink bursts",
            Self::Turn180Flick => "Targets spawn 180 degrees behind you to train rapid turn flicks",
            Self::WallRiderArcs => "Wide arena with curved high-speed wall-skimming arcs",
            Self::CloseSpinTracking => "Close-range 4m high-angular-velocity 360 spin tracking",
            Self::WideSwingFlick => {
                "Targets spawn 40 to 120 degrees to either side to train wide swing flicks"
            }
            Self::GridshotBig => "3x3 grid speed clicking with large targets and instant respawn",
            Self::GridshotSmall => "3x3 grid precision clicking with small 0.85° targets",
            Self::GridshotMultiSize => "3x3 grid with mixed small, medium, and large target sizes",
            Self::GridshotLongRange => "VALORANT long-range 3x3 grid at 60-85m distance",
            Self::SlowStrafes => "Open-arena slow smooth strafe tracking with free WASD movement",
            Self::MediumStrafes => "Open-arena mid-tempo reactive strafe tracking with free WASD movement",
            Self::RapidStrafes => "Open-arena rapid high-speed ADAD strafe tracking with free WASD movement",
        }
    }

    /// Returns `(training_purpose, target_goal)` explaining the skill each mode isolates.
    pub fn training_purpose(self) -> (&'static str, &'static str) {
        match self {
            Self::Gridshot => (
                "Raw click cadence & rhythmic multi-target cursor pathing",
                "Push KPS · Keep >=90% acc",
            ),
            Self::Flick => (
                "Large-angle initial acquisition & clean center resets",
                "Low overshoot · <300ms TTK",
            ),
            Self::Microshot => (
                "Fingertip micro-adjustments inside tight target clusters",
                "Precision · >=94% acc",
            ),
            Self::Tracking => (
                "Foundational horizontal target matching without predictive jerks",
                "OTR >=70% · Long on-target streaks",
            ),
            Self::Sixshot => (
                "Sub-degree static precision & minimal-overshoot micro-corrections",
                "Accuracy >=92% at 20.5m",
            ),
            Self::Spidershot => (
                "Fast radial 180/peripheral flicks paired with anchor re-centering",
                "Zero bounce on anchor resets",
            ),
            Self::OneWallOneTarget => (
                "Dynamic click timing on laterally moving targets under pressure",
                "Zero despawns · Clean intercept",
            ),
            Self::Controlstrafes => (
                "Head-level humanoid tracking under frequent mid-range reversals",
                "Maximize HS OTR %",
            ),
            Self::SmoothPill => (
                "Long-range wrist/arm smoothness along predictable orbital curves",
                "Smoothness >=0.85 at 32m",
            ),
            Self::Multiclick => (
                "Multi-shot burst control & hit-confirm reversal tracking",
                "2x headshots · Fast TTK",
            ),
            Self::TargetSwitch => (
                "Rapid target acquisition & stopping power across 4 static multi-HP orbs",
                "Minimize transition downtime",
            ),
            Self::Motionshot => (
                "3D depth-aware click timing on smoothly steering targets",
                "Read velocity before clicking",
            ),
            Self::Strafetrack => (
                "Mid-range 3D direction-change reaction without over-predicting",
                "Fast direction-read recovery",
            ),
            Self::Spheretrack => (
                "Continuous 3D elevation + depth matching along organic curved paths",
                "OTR >=65% · Low tremor",
            ),
            Self::Speedtrack => (
                "Wide-FOV close-range arm speed & fast target re-acquisition",
                "Keep up at 8m high velocity",
            ),
            Self::Switchtrack => (
                "Track moving multi-HP targets then cleanly snap to the next",
                "Smooth tracking + crisp switch",
            ),
            Self::Headshot => (
                "Mid-range tactical head-height discipline on strafing humanoids",
                "High HS% · Avoid body shots",
            ),
            Self::Blinkshot => (
                "Long-range fast chaining across 3D depth before 2.6s timeout",
                "Zero despawns · Deep depth read",
            ),
            Self::WideWall => (
                "Wide-angle horizontal flick chaining across 5 small targets",
                "Fast pathing · >=90% acc",
            ),
            Self::Pasu => (
                "Dynamic click timing across small moving targets without guessing",
                "Confirm crosshair on orb before click",
            ),
            Self::Popcorn => (
                "Vertical arc tracking & parabolic apex click timing",
                "Smooth Y-axis velocity matching",
            ),
            Self::Bounce180 => (
                "Wide-FOV horizontal snaps onto bouncing targets",
                "High-speed arm flicks + apex hits",
            ),
            Self::Centering => (
                "Pure mouse-control steadiness on long predictable horizontal passes",
                "OTR >=85% · Eliminate jitter",
            ),
            Self::CloseFastStrafes => (
                "Close-range reactive tracking on high-acceleration Source strafes",
                "React to reversals, don't predict",
            ),
            Self::AirAether => (
                "Full 3D aerial velocity reading with low-friction arc momentum",
                "Continuous vertical + depth track",
            ),
            Self::GroundPlaza => (
                "Sustained ground-level reactive strafe tracking under acceleration",
                "Hold crosshair center-mass",
            ),
            Self::Pokeball => (
                "Hold-to-fire path efficiency & stopping power on regenerating orbs",
                "Zero wasted dwell between kills",
            ),
            Self::VoxTargetSwitch => (
                "Multi-target switching onto moving strafing pill silhouettes",
                "Fast snap + track finish",
            ),
            Self::KinTS => (
                "Evasive 3D target switching while holding auto-fire through HP regen",
                "Finish kills before regen kicks in",
            ),
            Self::ValorantHeadPeek => (
                "5.4 m/s counter-strafe timing & 0.11m head-height 1-taps",
                "First-shot headshot precision",
            ),
            Self::Cs2AngleHold => (
                "Angle-hold reaction & 0.105m head placement",
                "Micro-react on peek · 1-tap HS",
            ),
            Self::ReflexFlick => (
                "Split-second raw reaction flicks before 350-600ms target decay",
                "Beat decay · Zero hesitation",
            ),
            Self::Decisionshot => (
                "Visual color-cue discrimination & impulse control under pressure",
                "Zero wrong-color penalty shots",
            ),
            Self::Audiospatial => (
                "360-degree spatial sound localization & blind-angle flick turns",
                "Locate audio azimuth · Fast 180 turn",
            ),
            Self::Skyglider => (
                "Reading a floaty airborne flier: slow glides, hovers and sudden upward bursts",
                "Stay on it through the burst",
            ),
            Self::ChaosTrack => (
                "Pure reactive tracking against snap direction changes and surprise dashes",
                "React, don't predict",
            ),
            Self::PinpointChain => (
                "Micro-adjustment chaining on tiny targets placed a hair from the last kill",
                "Small, calm corrections",
            ),
            Self::CloseOrbit => (
                "High angular-speed close-range tracking with reversals and height changes",
                "Match its turn speed",
            ),
            Self::SprayControl => (
                "Recoil control: steady downward pull against a full-auto climb",
                "Keep the whole spray on the target",
            ),
            Self::HandCannon => (
                "Recovering the crosshair after a heavy kick before the next shot",
                "Reset, then fire",
            ),
            Self::AnglePeek => (
                "Slicing and peeking around a hard corner with WASD positioning",
                "Clear the angle · 1-tap heads",
            ),
            Self::JigglePeek => (
                "Quick A/D jiggle-peeks across a narrow corridor slit",
                "Spot fast · Clean micro-tap",
            ),
            Self::CrouchPeek => (
                "Dropping eye height under overhead cover to open the shot line",
                "Crouch-peek cleanly · Hit headshots",
            ),
            Self::CounterStrafeTap => (
                "Stopping horizontal velocity before firing around cover",
                "Zero moving shots · 1-tap heads",
            ),
            Self::HeadLevelAngleHold => (
                "Pre-aiming head height beside a doorway as strafers swing out",
                "Minimal adjustment · Fast reaction",
            ),
            Self::FarMicroWall => (
                "Long-range sub-0.5 degree micro-precision across a 30m range",
                "Steady grip · >=90% acc at 30m",
            ),
            Self::VerticalArcFlyer => (
                "Full vertical pitch tracking on high-arcing airborne targets",
                "Smooth climb & fall · High OTR",
            ),
            Self::Orbit360Tracking => (
                "Uninterrupted 360-degree mouse reset and wraparound tracking",
                "Stay centered through full spins",
            ),
            Self::DashBlinkTarget => (
                "Rapid re-acquisition after high-velocity dash bursts",
                "Snap back on target after bursts",
            ),
            Self::Turn180Flick => (
                "Fast 180-degree turns and immediate rear target acquisition",
                "Clean 180 stop · Low under-rotation",
            ),
            Self::WallRiderArcs => (
                "Sweeping curved arc tracking with vertical wall climbs",
                "Match curved speed & elevation",
            ),
            Self::CloseSpinTracking => (
                "High angular-velocity close-quarters tracking around your position",
                "Keep up at 4m 360 spin speeds",
            ),
            Self::WideSwingFlick => (
                "Wide sideways swings and a clean stop on the target",
                "Clean stop · Low under-rotation",
            ),
            Self::GridshotBig => (
                "High-tempo click timing and rhythmic target transitions on large 3x3 orbs",
                "High KPM · Smooth pathing · 95%+ accuracy",
            ),
            Self::GridshotSmall => (
                "Precision micro-flicking on compact 3x3 grid targets",
                "Crisp stopping accuracy · Clean micro-corrections",
            ),
            Self::GridshotMultiSize => (
                "Dynamic size adaptation across mixed small, medium, and large 3x3 targets",
                "Scale flick speed to target size · High accuracy across all sizes",
            ),
            Self::GridshotLongRange => (
                "Extreme long-range VALORANT sightline clicking across 60-85m distances",
                "Clean micro-adjustments at 60-85m (Breeze/Abyss range) without over-flicking",
            ),
            Self::SlowStrafes => (
                "Smooth low-speed tracking and crosshair matching while moving freely",
                "Continuous center-mass contact · Low jitter",
            ),
            Self::MediumStrafes => (
                "Balanced mid-speed reactive tracking and strafe mirroring in open space",
                "Fast reacquire on direction changes · High OTR",
            ),
            Self::RapidStrafes => (
                "High-speed ADAD strafe reactivity and fast reversal reading in open space",
                "Composed reversal snaps · Sustained tracking under speed",
            ),
        }
    }

    pub fn arena_depth(self) -> ArenaDepthConfig {
        match self {
            Self::Skyglider => ArenaDepthConfig {
                arena_bounds_min: [-12.0, 0.0, -22.0],
                arena_bounds_max: [12.0, 12.0, 6.0],
                nominal_distance_m: 13.0,
                depth_range_m: [-18.0, -9.0],
            },
            Self::ChaosTrack => ArenaDepthConfig {
                arena_bounds_min: [-10.0, 0.0, -16.0],
                arena_bounds_max: [10.0, 8.0, 6.0],
                nominal_distance_m: 11.0,
                depth_range_m: [-13.0, -9.0],
            },
            Self::PinpointChain => ArenaDepthConfig {
                arena_bounds_min: [-8.0, 0.0, -17.0],
                arena_bounds_max: [8.0, 7.0, 6.0],
                nominal_distance_m: 14.0,
                depth_range_m: [-15.0, -13.0],
            },
            Self::CloseOrbit => ArenaDepthConfig {
                arena_bounds_min: [-10.0, 0.0, -10.0],
                arena_bounds_max: [10.0, 7.0, 6.0],
                nominal_distance_m: 4.0,
                depth_range_m: [-6.0, -2.0],
            },
            Self::SprayControl => ArenaDepthConfig {
                arena_bounds_min: [-9.0, 0.0, -15.0],
                arena_bounds_max: [9.0, 8.0, 6.0],
                nominal_distance_m: 12.0,
                depth_range_m: [-12.0, -12.0],
            },
            Self::HandCannon => ArenaDepthConfig {
                arena_bounds_min: [-9.0, 0.0, -15.0],
                arena_bounds_max: [9.0, 8.0, 6.0],
                nominal_distance_m: 12.0,
                depth_range_m: [-13.5, -10.5],
            },
            Self::GridshotLongRange => ArenaDepthConfig {
                arena_bounds_min: [-24.0, 0.0, -92.0],
                arena_bounds_max: [24.0, 18.0, 8.0],
                nominal_distance_m: GRIDSHOT_VAL_LONG_NOMINAL,
                depth_range_m: [-GRIDSHOT_VAL_LONG_DIST_MAX, -GRIDSHOT_VAL_LONG_DIST_MIN],
            },
            Self::Gridshot
            | Self::GridshotBig
            | Self::GridshotSmall
            | Self::GridshotMultiSize
            | Self::Flick
            | Self::Decisionshot => ArenaDepthConfig {
                arena_bounds_min: [-8.0, 0.0, -13.0],
                arena_bounds_max: [8.0, 7.0, 6.0],
                nominal_distance_m: 10.0,
                depth_range_m: [-10.0, -10.0],
            },
            Self::Microshot => ArenaDepthConfig {
                arena_bounds_min: [-8.0, 0.0, -14.0],
                arena_bounds_max: [8.0, 7.0, 6.0],
                nominal_distance_m: 11.0,
                depth_range_m: [-12.0, -10.0],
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
                depth_range_m: [-22.0, -19.0],
            },
            Self::Spidershot | Self::Multiclick | Self::Bounce180 => ArenaDepthConfig {
                arena_bounds_min: [-9.0, 0.0, -16.0],
                arena_bounds_max: [9.0, 7.0, 6.0],
                nominal_distance_m: 12.0,
                depth_range_m: [-12.0, -12.0],
            },
            Self::ReflexFlick => ArenaDepthConfig {
                arena_bounds_min: [-9.0, 0.0, -16.0],
                arena_bounds_max: [9.0, 7.0, 6.0],
                nominal_distance_m: 12.0,
                depth_range_m: [-13.5, -10.5],
            },
            Self::OneWallOneTarget => ArenaDepthConfig {
                arena_bounds_min: [-9.0, 0.0, -16.0],
                arena_bounds_max: [9.0, 7.0, 6.0],
                nominal_distance_m: 12.5,
                depth_range_m: [-14.0, -11.0],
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
            Self::WideWall | Self::KinTS => ArenaDepthConfig {
                arena_bounds_min: [-11.0, 0.0, -23.0],
                arena_bounds_max: [11.0, 8.0, 6.0],
                nominal_distance_m: 18.0,
                depth_range_m: [-20.0, -16.0],
            },
            Self::Motionshot | Self::Pokeball => ArenaDepthConfig {
                arena_bounds_min: [-10.0, 0.0, -20.0],
                arena_bounds_max: [10.0, 8.0, 6.0],
                nominal_distance_m: 14.0,
                depth_range_m: [-16.5, -11.5],
            },
            Self::Strafetrack | Self::Popcorn => ArenaDepthConfig {
                arena_bounds_min: [-10.0, 0.0, -19.0],
                arena_bounds_max: [10.0, 8.0, 6.0],
                nominal_distance_m: 14.0,
                depth_range_m: [-16.0, -12.0],
            },
            Self::Spheretrack | Self::Centering | Self::VoxTargetSwitch => ArenaDepthConfig {
                arena_bounds_min: [-11.0, 0.0, -23.0],
                arena_bounds_max: [11.0, 9.0, 6.0],
                nominal_distance_m: 16.0,
                depth_range_m: [-19.5, -12.5],
            },
            Self::Speedtrack | Self::CloseFastStrafes => ArenaDepthConfig {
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
            Self::Pasu
            | Self::ValorantHeadPeek
            | Self::Cs2AngleHold
            | Self::AnglePeek
            | Self::JigglePeek
            | Self::CrouchPeek
            | Self::CounterStrafeTap
            | Self::HeadLevelAngleHold => ArenaDepthConfig {
                arena_bounds_min: [-10.0, 0.0, -20.0],
                arena_bounds_max: [10.0, 8.0, 6.0],
                nominal_distance_m: 15.0,
                depth_range_m: [-16.0, -14.0],
            },
            Self::FarMicroWall => ArenaDepthConfig {
                arena_bounds_min: [-12.0, 0.0, -35.0],
                arena_bounds_max: [12.0, 9.0, 6.0],
                nominal_distance_m: 30.0,
                depth_range_m: [-32.0, -28.0],
            },
            Self::AirAether => ArenaDepthConfig {
                arena_bounds_min: [-10.0, 0.0, -20.0],
                arena_bounds_max: [10.0, 9.0, 6.0],
                nominal_distance_m: 12.0,
                depth_range_m: [-16.0, -8.0],
            },
            Self::GroundPlaza => ArenaDepthConfig {
                arena_bounds_min: [-9.0, 0.0, -15.0],
                arena_bounds_max: [9.0, 7.0, 6.0],
                nominal_distance_m: 11.0,
                depth_range_m: [-12.0, -10.0],
            },
            Self::Audiospatial | Self::Turn180Flick | Self::WideSwingFlick => ArenaDepthConfig {
                arena_bounds_min: [-18.0, 0.0, -18.0],
                arena_bounds_max: [18.0, 12.0, 18.0],
                nominal_distance_m: 12.0,
                depth_range_m: [-14.0, 14.0],
            },
            Self::VerticalArcFlyer => ArenaDepthConfig {
                arena_bounds_min: [-16.0, 0.0, -28.0],
                arena_bounds_max: [16.0, 18.0, 10.0],
                nominal_distance_m: 16.0,
                depth_range_m: [-22.0, -10.0],
            },
            Self::Orbit360Tracking => ArenaDepthConfig {
                arena_bounds_min: [-16.0, 0.0, -16.0],
                arena_bounds_max: [16.0, 12.0, 16.0],
                nominal_distance_m: 9.5,
                depth_range_m: [-12.0, 12.0],
            },
            Self::SlowStrafes | Self::MediumStrafes | Self::RapidStrafes => ArenaDepthConfig {
                arena_bounds_min: [-20.0, 0.0, -24.0],
                arena_bounds_max: [20.0, 9.0, 10.0],
                nominal_distance_m: 12.0,
                depth_range_m: [-14.0, -10.0],
            },
            Self::DashBlinkTarget => ArenaDepthConfig {
                arena_bounds_min: [-16.0, 0.0, -26.0],
                arena_bounds_max: [16.0, 12.0, 10.0],
                nominal_distance_m: 15.0,
                depth_range_m: [-22.0, -8.0],
            },
            Self::WallRiderArcs => ArenaDepthConfig {
                arena_bounds_min: [-16.0, 0.0, -24.0],
                arena_bounds_max: [16.0, 12.0, 8.0],
                nominal_distance_m: 14.0,
                depth_range_m: [-20.0, -8.0],
            },
            Self::CloseSpinTracking => ArenaDepthConfig {
                arena_bounds_min: [-12.0, 0.0, -12.0],
                arena_bounds_max: [12.0, 9.0, 12.0],
                nominal_distance_m: 4.0,
                depth_range_m: [-5.0, 5.0],
            },
        }
    }

    /// Recoil profile this scenario always plays with, whatever the player picked.
    pub fn forced_weapon(self) -> Option<crate::weapon::WeaponKind> {
        match self {
            Self::SprayControl => Some(crate::weapon::WeaponKind::TacticalRifle),
            Self::HandCannon => Some(crate::weapon::WeaponKind::Revolver),
            _ => None,
        }
    }

    /// Arena depth configuration adjusted for a custom target distance override (in meters, 3..=90m).
    pub fn arena_depth_with_distance(self, distance_override_m: Option<f64>) -> ArenaDepthConfig {
        let mut depth = self.arena_depth();
        if let Some(raw_d) = distance_override_m
            && raw_d.is_finite()
        {
            let d = raw_d.clamp(3.0, 90.0);
            let df = d as f32;
            let half_x = (df * 0.34).max(depth.arena_bounds_max[0]).max(8.0);
            let max_y = (df * 0.24).max(depth.arena_bounds_max[1]).max(7.0);
            let back_z = depth.arena_bounds_min[2].min(-(df + 7.0));
            depth.arena_bounds_min = [-half_x, depth.arena_bounds_min[1], back_z];
            depth.arena_bounds_max = [half_x, max_y, depth.arena_bounds_max[2].max(6.0)];
            depth.nominal_distance_m = d;
            depth.depth_range_m = [-d, -d];
        }
        depth
    }

    pub fn supports_size_tier(self) -> bool {
        !self.is_tracking() && matches!(self.rules().archetype, BotArchetype::Sphere)
    }

    pub fn effective_angular_diameter_deg(self, tier: TargetSizeTier) -> f64 {
        let rules = self.rules();
        if self.supports_size_tier()
            && let Some(deg) = tier.angular_diameter_deg()
        {
            return deg.max(MIN_ANGULAR_DIAMETER_DEG);
        }
        if let Some(deg) = rules.angular_diameter_deg {
            return deg.max(MIN_ANGULAR_DIAMETER_DEG);
        }
        let d = self.arena_depth().nominal_distance_m;
        angular_diameter_deg(rules.target_radius, d).max(MIN_ANGULAR_DIAMETER_DEG)
    }

    pub fn effective_radius(self, tier: TargetSizeTier) -> f64 {
        let rules = self.rules();
        let d = self.arena_depth().nominal_distance_m;
        if self.supports_size_tier()
            && let Some(deg) = tier.angular_diameter_deg()
        {
            return radius_for_angular_diameter(d, deg);
        }
        clamp_radius_min_angular(rules.target_radius, d)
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
                | Self::Centering
                | Self::CloseFastStrafes
                | Self::AirAether
                | Self::GroundPlaza
                | Self::Skyglider
                | Self::ChaosTrack
                | Self::CloseOrbit
                | Self::VerticalArcFlyer
                | Self::Orbit360Tracking
                | Self::DashBlinkTarget
                | Self::WallRiderArcs
                | Self::CloseSpinTracking
                | Self::SlowStrafes
                | Self::MediumStrafes
                | Self::RapidStrafes
        )
    }

    pub fn rules(self) -> ScenarioRules {
        match self {
            Self::Skyglider => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::FixedPoint {
                    pos: DVec3::new(0.0, 3.0, -13.0),
                    radius: 0.34,
                },
                respawn: RespawnPolicy::Persistent,
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Glider {
                    cruise_range: [1.8, 3.4],
                    boost_speed: 9.5,
                    boost_interval_range: [1.1, 2.4],
                    gravity: 2.2,
                    hover_y: 3.2,
                    bounds_min: DVec3::new(-6.0, 1.2, -18.0),
                    bounds_max: DVec3::new(6.0, 7.5, -9.0),
                },
                health_rule: HealthRule::PureTracking,
                auto_fire: false,
                target_count: 1,
                target_radius: 0.34,
                max_hp: 3500,
                score_hit: 1000,
                score_kill: 0,
                score_miss: 200,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
            },
            Self::ChaosTrack => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::FixedPoint {
                    pos: DVec3::new(0.0, 1.8, -11.0),
                    radius: 0.32,
                },
                respawn: RespawnPolicy::Persistent,
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Chaos {
                    speed_range: [2.5, 6.5],
                    flip_interval_range: [0.10, 0.45],
                    dash_chance: 0.22,
                    dash_speed: 11.0,
                    snap_rate: 22.0,
                    bounds_min: DVec3::new(-5.0, 0.9, -13.0),
                    bounds_max: DVec3::new(5.0, 3.6, -9.0),
                },
                health_rule: HealthRule::PureTracking,
                auto_fire: false,
                target_count: 1,
                target_radius: 0.32,
                max_hp: 3500,
                score_hit: 1000,
                score_kill: 0,
                score_miss: 200,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
            },
            Self::SprayControl => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::Area {
                    min: DVec3::new(-3.0, 1.2, -12.0),
                    max: DVec3::new(3.0, 2.4, -12.0),
                    min_separation: 0.0,
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Strafer {
                    speed_range: [0.3, 0.9],
                    interval_range: [0.8, 1.8],
                    dampener: 1.0,
                    reverse_on_hit: false,
                    bounds_min: DVec3::new(-3.5, 1.2, -12.0),
                    bounds_max: DVec3::new(3.5, 2.4, -12.0),
                },
                health_rule: HealthRule::StaticClicking,
                auto_fire: false,
                target_count: 1,
                target_radius: 0.40,
                max_hp: 14,
                score_hit: 10,
                score_kill: 150,
                score_miss: 15,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
            },
            Self::HandCannon => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::Area {
                    min: DVec3::new(-4.0, 0.8, -13.5),
                    max: DVec3::new(4.0, 3.2, -10.5),
                    min_separation: 1.4,
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Static,
                health_rule: HealthRule::StaticClicking,
                auto_fire: false,
                target_count: 3,
                target_radius: 0.24,
                max_hp: 1,
                score_hit: 0,
                score_kill: 100,
                score_miss: 30,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
            },
            Self::PinpointChain => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::Chain {
                    min: DVec3::new(-2.4, 0.9, -15.0),
                    max: DVec3::new(2.4, 2.9, -13.0),
                    step_range: [0.18, 0.75],
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Static,
                health_rule: HealthRule::StaticClicking,
                auto_fire: false,
                target_count: 1,
                target_radius: PINPOINT_CHAIN_RADIUS,
                max_hp: 1,
                score_hit: 0,
                score_kill: 100,
                score_miss: 25,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: Some(PINPOINT_CHAIN_ANGULAR_DEG),
            },
            Self::CloseOrbit => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::FixedPoint {
                    pos: DVec3::new(0.0, 1.7, -4.0),
                    radius: CLOSE_ORBIT_RADIUS,
                },
                respawn: RespawnPolicy::Persistent,
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Whirl {
                    anchor: DEFAULT_EYE_ORIGIN,
                    radius_range: [3.2, 5.0],
                    angular_speed_range: [0.6, 1.8],
                    arc_half_rad: 1.2,
                    flip_interval_range: [0.6, 1.6],
                    bob_amp: 0.7,
                    base_y: 1.7,
                },
                health_rule: HealthRule::PureTracking,
                auto_fire: false,
                target_count: 1,
                target_radius: CLOSE_ORBIT_RADIUS,
                max_hp: 3500,
                score_hit: 1000,
                score_kill: 0,
                score_miss: 200,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: Some(CLOSE_ORBIT_ANGULAR_DEG),
            },
            Self::Gridshot => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::Grid {
                    cols: 3,
                    rows: 3,
                    origin: DVec3::new(-1.1, 0.65, GRIDSHOT_Z),
                    step_x: 1.1,
                    step_y: 0.95,
                    z_range: None,
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Static,
                health_rule: HealthRule::StaticClicking,
                auto_fire: false,
                target_count: 3,
                target_radius: GRIDSHOT_RADIUS,
                max_hp: 1,
                score_hit: 0,
                score_kill: 100,
                score_miss: 25,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: Some(GRIDSHOT_ANGULAR_DEG),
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
                health_rule: HealthRule::StaticClicking,
                auto_fire: false,
                target_count: 1,
                target_radius: FLICK_RADIUS,
                max_hp: 1,
                score_hit: 0,
                score_kill: 100,
                score_miss: 25,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
            },
            Self::Microshot => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::Area {
                    min: DVec3::new(-1.05, 0.55, -12.0),
                    max: DVec3::new(1.05, 2.65, -10.0),
                    min_separation: 0.40,
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Static,
                health_rule: HealthRule::StaticClicking,
                auto_fire: false,
                target_count: 1,
                target_radius: MICROSHOT_RADIUS,
                max_hp: 1,
                score_hit: 0,
                score_kill: 100,
                score_miss: 25,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: Some(MICROSHOT_ANGULAR_DEG),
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
                health_rule: HealthRule::PureTracking,
                auto_fire: false,
                target_count: 1,
                target_radius: TRACKING_RADIUS,
                max_hp: 1,
                score_hit: 1000,
                score_kill: 0,
                score_miss: 200,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
            },
            Self::Sixshot => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::Area {
                    min: DVec3::new(-6.5, 0.9, -22.0),
                    max: DVec3::new(6.5, 5.2, -19.0),
                    min_separation: 0.70,
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Static,
                health_rule: HealthRule::StaticClicking,
                auto_fire: false,
                target_count: 6,
                target_radius: SIXSHOT_RADIUS,
                max_hp: 1,
                score_hit: 0,
                score_kill: 100,
                score_miss: 25,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: Some(SIXSHOT_ANGULAR_DEG),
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
                health_rule: HealthRule::StaticClicking,
                auto_fire: false,
                target_count: 1,
                target_radius: SPIDERSHOT_RADIUS,
                max_hp: 1,
                score_hit: 0,
                score_kill: 100,
                score_miss: 25,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
            },
            Self::OneWallOneTarget => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::Area {
                    min: DVec3::new(-2.8, 0.9, -14.0),
                    max: DVec3::new(2.8, 2.5, -11.0),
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
                    bounds_min: DVec3::new(-3.2, 0.8, -14.0),
                    bounds_max: DVec3::new(3.2, 2.6, -11.0),
                },
                health_rule: HealthRule::StaticClicking,
                auto_fire: false,
                target_count: 1,
                target_radius: ONE_WALL_ONE_TARGET_RADIUS,
                max_hp: 1,
                score_hit: 0,
                score_kill: 150,
                score_miss: 30,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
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
                health_rule: HealthRule::PureTracking,
                auto_fire: false,
                target_count: 1,
                target_radius: CONTROLSTRAFES_RADIUS,
                max_hp: 1,
                score_hit: 1000,
                score_kill: 0,
                score_miss: 200,
                headshot_multiplier: 2.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: Some(CONTROLSTRAFES_ANGULAR_DEG),
            },
            Self::SmoothPill => ScenarioRules {
                archetype: BotArchetype::Pill {
                    radius: SMOOTH_PILL_RADIUS,
                    height: 1.75,
                },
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
                health_rule: HealthRule::PureTracking,
                auto_fire: false,
                target_count: 1,
                target_radius: SMOOTH_PILL_RADIUS,
                max_hp: 1,
                score_hit: 1000,
                score_kill: 0,
                score_miss: 200,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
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
                health_rule: HealthRule::StaticClicking,
                auto_fire: false,
                target_count: 1,
                target_radius: MULTICLICK_RADIUS,
                max_hp: 4,
                score_hit: 50,
                score_kill: 150,
                score_miss: 25,
                headshot_multiplier: 2.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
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
                health_rule: HealthRule::StaticClicking,
                auto_fire: false,
                target_count: 4,
                target_radius: TARGET_SWITCH_RADIUS,
                max_hp: 3,
                score_hit: 40,
                score_kill: 150,
                score_miss: 20,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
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
                health_rule: HealthRule::StaticClicking,
                auto_fire: false,
                target_count: 1,
                target_radius: MOTIONSHOT_RADIUS,
                max_hp: 1,
                score_hit: 0,
                score_kill: 150,
                score_miss: 25,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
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
                health_rule: HealthRule::PureTracking,
                auto_fire: false,
                target_count: 1,
                target_radius: STRAFETRACK_RADIUS,
                max_hp: 1,
                score_hit: 1000,
                score_kill: 0,
                score_miss: 200,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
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
                health_rule: HealthRule::PureTracking,
                auto_fire: false,
                target_count: 1,
                target_radius: SPHERETRACK_RADIUS,
                max_hp: 1,
                score_hit: 1000,
                score_kill: 0,
                score_miss: 200,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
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
                health_rule: HealthRule::PureTracking,
                auto_fire: false,
                target_count: 1,
                target_radius: SPEEDTRACK_RADIUS,
                max_hp: 1,
                score_hit: 1000,
                score_kill: 0,
                score_miss: 200,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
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
                health_rule: HealthRule::StaticClicking,
                auto_fire: false,
                target_count: 3,
                target_radius: SWITCHTRACK_RADIUS,
                max_hp: 3,
                score_hit: 40,
                score_kill: 150,
                score_miss: 20,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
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
                health_rule: HealthRule::StaticClicking,
                auto_fire: false,
                target_count: 2,
                target_radius: HEADSHOT_RADIUS,
                max_hp: 1,
                score_hit: 0,
                score_kill: 100,
                score_miss: 25,
                headshot_multiplier: 2.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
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
                health_rule: HealthRule::StaticClicking,
                auto_fire: false,
                target_count: 1,
                target_radius: BLINKSHOT_RADIUS,
                max_hp: 1,
                score_hit: 0,
                score_kill: 160,
                score_miss: 25,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
            },
            Self::WideWall => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::Area {
                    min: DVec3::new(-8.0, 0.9, -20.0),
                    max: DVec3::new(8.0, 4.0, -16.0),
                    min_separation: 0.85,
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Static,
                health_rule: HealthRule::StaticClicking,
                auto_fire: false,
                target_count: 5,
                target_radius: 0.16,
                max_hp: 1,
                score_hit: 0,
                score_kill: 110,
                score_miss: 25,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
            },
            Self::Pasu => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::Area {
                    min: DVec3::new(-5.2, 0.9, -15.5),
                    max: DVec3::new(5.2, 3.6, -14.5),
                    min_separation: 0.75,
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::RandomPath {
                    speed_range: [2.2, 3.8],
                    turn_interval_range: [0.55, 1.3],
                    steering_rate: 5.5,
                    bounds_min: DVec3::new(-5.4, 0.8, -16.0),
                    bounds_max: DVec3::new(5.4, 3.8, -14.0),
                },
                health_rule: HealthRule::StaticClicking,
                auto_fire: false,
                target_count: 3,
                target_radius: 0.19,
                max_hp: 1,
                score_hit: 0,
                score_kill: 130,
                score_miss: 25,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
            },
            Self::Popcorn => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::Area {
                    min: DVec3::new(-4.5, 0.9, -15.0),
                    max: DVec3::new(4.5, 2.0, -13.0),
                    min_separation: 0.80,
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Jumper {
                    jump_vel_range: [5.5, 8.5],
                    gravity: 9.8,
                    interval_range: [0.15, 0.45],
                    floor_y: 0.75,
                    max_y: 4.5,
                },
                health_rule: HealthRule::StaticClicking,
                auto_fire: false,
                target_count: 4,
                target_radius: 0.24,
                max_hp: 1,
                score_hit: 0,
                score_kill: 130,
                score_miss: 25,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
            },
            Self::Bounce180 => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::Area {
                    min: DVec3::new(-6.5, 0.9, -12.0),
                    max: DVec3::new(6.5, 2.2, -12.0),
                    min_separation: 1.1,
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Jumper {
                    jump_vel_range: [5.0, 7.6],
                    gravity: 9.8,
                    interval_range: [0.10, 0.35],
                    floor_y: 0.80,
                    max_y: 4.2,
                },
                health_rule: HealthRule::StaticClicking,
                auto_fire: false,
                target_count: 2,
                target_radius: 0.25,
                max_hp: 1,
                score_hit: 0,
                score_kill: 140,
                score_miss: 25,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
            },
            Self::Centering => ScenarioRules {
                archetype: BotArchetype::Pill {
                    radius: 0.28,
                    height: 1.65,
                },
                spawner: SpawnerKind::FixedPoint {
                    pos: DVec3::new(0.0, 1.6, -16.0),
                    radius: 0.28,
                },
                respawn: RespawnPolicy::Persistent,
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Strafer {
                    speed_range: [2.4, 2.9],
                    interval_range: [1.8, 3.0],
                    dampener: 0.95,
                    reverse_on_hit: false,
                    bounds_min: DVec3::new(-5.5, 1.6, -16.0),
                    bounds_max: DVec3::new(5.5, 1.6, -16.0),
                },
                health_rule: HealthRule::PureTracking,
                auto_fire: false,
                target_count: 1,
                target_radius: 0.28,
                max_hp: 1,
                score_hit: 1000,
                score_kill: 0,
                score_miss: 200,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
            },
            Self::CloseFastStrafes => ScenarioRules {
                archetype: BotArchetype::Pill {
                    radius: 0.30,
                    height: 1.75,
                },
                spawner: SpawnerKind::FixedPoint {
                    pos: DVec3::new(0.0, 1.6, -8.0),
                    radius: 0.30,
                },
                respawn: RespawnPolicy::Persistent,
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::SourceStrafe {
                    speed_range: [5.5, 7.5],
                    interval_range: [0.18, 0.48],
                    accelerate: 18.0,
                    friction: 7.0,
                    stop_speed: 1.5,
                    is_3d: false,
                    bounds_min: DVec3::new(-3.4, 1.2, -9.0),
                    bounds_max: DVec3::new(3.4, 2.0, -7.0),
                },
                health_rule: HealthRule::PureTracking,
                auto_fire: false,
                target_count: 1,
                target_radius: 0.30,
                max_hp: 1,
                score_hit: 1000,
                score_kill: 0,
                score_miss: 200,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
            },
            Self::AirAether => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::FixedPoint {
                    pos: DVec3::new(0.0, 2.4, -12.0),
                    radius: 0.34,
                },
                respawn: RespawnPolicy::Persistent,
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::SourceStrafe {
                    speed_range: [4.0, 6.8],
                    interval_range: [0.35, 0.90],
                    accelerate: 10.0,
                    friction: 2.5,
                    stop_speed: 1.0,
                    is_3d: true,
                    bounds_min: DVec3::new(-5.0, 1.0, -16.0),
                    bounds_max: DVec3::new(5.0, 4.8, -8.0),
                },
                health_rule: HealthRule::PureTracking,
                auto_fire: false,
                target_count: 1,
                target_radius: 0.34,
                max_hp: 3500,
                score_hit: 1000,
                score_kill: 0,
                score_miss: 200,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
            },
            Self::GroundPlaza => ScenarioRules {
                archetype: BotArchetype::Pill {
                    radius: 0.32,
                    height: 1.75,
                },
                spawner: SpawnerKind::FixedPoint {
                    pos: DVec3::new(0.0, 1.5, -11.0),
                    radius: 0.32,
                },
                respawn: RespawnPolicy::Persistent,
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::SourceStrafe {
                    speed_range: [4.2, 6.4],
                    interval_range: [0.22, 0.65],
                    accelerate: 12.0,
                    friction: 6.0,
                    stop_speed: 1.5,
                    is_3d: false,
                    bounds_min: DVec3::new(-4.5, 1.3, -12.0),
                    bounds_max: DVec3::new(4.5, 1.8, -10.0),
                },
                health_rule: HealthRule::PureTracking,
                auto_fire: false,
                target_count: 1,
                target_radius: 0.32,
                max_hp: 4000,
                score_hit: 1000,
                score_kill: 0,
                score_miss: 200,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
            },
            Self::Pokeball => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::Area {
                    min: DVec3::new(-4.8, 0.9, -16.5),
                    max: DVec3::new(4.8, 3.4, -11.5),
                    min_separation: 0.85,
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Static,
                health_rule: HealthRule::Pokeball {
                    regen_per_sec: 2.0,
                    regen_delay_secs: 0.45,
                },
                auto_fire: true,
                target_count: 4,
                target_radius: 0.24,
                max_hp: 4,
                score_hit: 35,
                score_kill: 150,
                score_miss: 15,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
            },
            Self::VoxTargetSwitch => ScenarioRules {
                archetype: BotArchetype::Pill {
                    radius: 0.28,
                    height: 1.65,
                },
                spawner: SpawnerKind::Area {
                    min: DVec3::new(-5.2, 1.1, -18.5),
                    max: DVec3::new(5.2, 2.5, -13.5),
                    min_separation: 1.0,
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Strafer {
                    speed_range: [2.2, 3.8],
                    interval_range: [0.45, 1.1],
                    dampener: 0.85,
                    reverse_on_hit: false,
                    bounds_min: DVec3::new(-5.8, 1.0, -19.5),
                    bounds_max: DVec3::new(5.8, 2.8, -12.5),
                },
                health_rule: HealthRule::StaticClicking,
                auto_fire: false,
                target_count: 4,
                target_radius: 0.28,
                max_hp: 3,
                score_hit: 40,
                score_kill: 150,
                score_miss: 20,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
            },
            Self::KinTS => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::Area {
                    min: DVec3::new(-5.5, 1.0, -20.0),
                    max: DVec3::new(5.5, 3.6, -16.0),
                    min_separation: 0.90,
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::RandomPath {
                    speed_range: [2.6, 4.4],
                    turn_interval_range: [0.4, 1.0],
                    steering_rate: 7.0,
                    bounds_min: DVec3::new(-5.5, 1.0, -20.0),
                    bounds_max: DVec3::new(5.5, 3.6, -16.0),
                },
                health_rule: HealthRule::Pokeball {
                    regen_per_sec: 1.5,
                    regen_delay_secs: 0.50,
                },
                auto_fire: true,
                target_count: 3,
                target_radius: 0.26,
                max_hp: 4,
                score_hit: 40,
                score_kill: 160,
                score_miss: 20,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
            },
            Self::ValorantHeadPeek => ScenarioRules {
                archetype: BotArchetype::Headshot {
                    head_scale: 0.11 / (HUMANOID_HEAD_RADIUS_RATIO * 0.55),
                },
                spawner: SpawnerKind::Area {
                    min: DVec3::new(-4.0, 1.2, -16.0),
                    max: DVec3::new(4.0, 2.2, -14.0),
                    min_separation: 1.2,
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::SourceStrafe {
                    speed_range: [5.4, 5.4],
                    interval_range: [0.35, 0.85],
                    accelerate: 14.0,
                    friction: 8.5,
                    stop_speed: 1.485,
                    is_3d: false,
                    bounds_min: DVec3::new(-4.5, 1.2, -16.0),
                    bounds_max: DVec3::new(4.5, 2.2, -14.0),
                },
                health_rule: HealthRule::StaticClicking,
                auto_fire: false,
                target_count: 2,
                target_radius: 0.55,
                max_hp: 1,
                score_hit: 0,
                score_kill: 120,
                score_miss: 25,
                headshot_multiplier: 2.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
            },
            Self::Cs2AngleHold => ScenarioRules {
                archetype: BotArchetype::Headshot {
                    head_scale: 0.105 / (HUMANOID_HEAD_RADIUS_RATIO * 0.55),
                },
                spawner: SpawnerKind::Area {
                    min: DVec3::new(-3.5, 1.25, -15.5),
                    max: DVec3::new(3.5, 2.1, -14.5),
                    min_separation: 1.0,
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::SourceStrafe {
                    speed_range: [215.0 * HAMMER_UNIT_TO_METERS, 215.0 * HAMMER_UNIT_TO_METERS],
                    interval_range: [0.40, 0.90],
                    accelerate: 5.5,
                    friction: 5.2,
                    stop_speed: 80.0 * HAMMER_UNIT_TO_METERS,
                    is_3d: false,
                    bounds_min: DVec3::new(-4.2, 1.2, -15.5),
                    bounds_max: DVec3::new(4.2, 2.1, -14.5),
                },
                health_rule: HealthRule::StaticClicking,
                auto_fire: false,
                target_count: 1,
                target_radius: 0.55,
                max_hp: 1,
                score_hit: 0,
                score_kill: 130,
                score_miss: 25,
                headshot_multiplier: 2.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
            },
            Self::ReflexFlick => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::Area {
                    min: DVec3::new(-3.8, 0.85, -13.5),
                    max: DVec3::new(3.8, 3.0, -10.5),
                    min_separation: 0.90,
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: Some(0.475),
                    despawn_penalty: 40,
                },
                motion: MotionProfile::Static,
                health_rule: HealthRule::ReflexTimedDecay { decay_per_sec: 1.5 },
                auto_fire: false,
                target_count: 1,
                target_radius: 0.26,
                max_hp: 1,
                score_hit: 0,
                score_kill: 180,
                score_miss: 25,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
            },
            Self::Decisionshot => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::Area {
                    min: DVec3::new(-3.0, 0.9, -10.0),
                    max: DVec3::new(3.0, 2.6, -10.0),
                    min_separation: 1.2,
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Static,
                health_rule: HealthRule::StaticClicking,
                auto_fire: false,
                target_count: 2,
                target_radius: 0.34,
                max_hp: 1,
                score_hit: 0,
                score_kill: 150,
                score_miss: 50,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
            },
            Self::Audiospatial => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::Ring360 {
                    center: DEFAULT_EYE_ORIGIN,
                    radius_range: [10.0, 14.0],
                    height_range: [1.0, 2.5],
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Static,
                health_rule: HealthRule::StaticClicking,
                auto_fire: false,
                target_count: 1,
                target_radius: 0.32,
                max_hp: 1,
                score_hit: 0,
                score_kill: 150,
                score_miss: 25,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
            },
            Self::AnglePeek => ScenarioRules {
                archetype: BotArchetype::Headshot {
                    head_scale: 0.12 / (HUMANOID_HEAD_RADIUS_RATIO * 0.55),
                },
                spawner: SpawnerKind::Area {
                    min: DVec3::new(-2.4, 1.18, -16.0),
                    max: DVec3::new(2.4, 1.22, -14.0),
                    min_separation: 0.0,
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Strafer {
                    speed_range: [1.6, 2.6],
                    interval_range: [0.6, 1.4],
                    dampener: 1.0,
                    reverse_on_hit: false,
                    bounds_min: DVec3::new(-2.6, 1.18, -16.0),
                    bounds_max: DVec3::new(2.6, 1.22, -14.0),
                },
                health_rule: HealthRule::StaticClicking,
                auto_fire: false,
                target_count: 1,
                target_radius: 0.55,
                max_hp: 1,
                score_hit: 0,
                score_kill: 130,
                score_miss: 25,
                headshot_multiplier: 2.0,
                player_movement: true,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &ANGLE_PEEK_COVER,
                angular_diameter_deg: None,
            },
            Self::JigglePeek => ScenarioRules {
                archetype: BotArchetype::Headshot {
                    head_scale: 0.11 / (HUMANOID_HEAD_RADIUS_RATIO * 0.55),
                },
                spawner: SpawnerKind::Area {
                    min: DVec3::new(-1.6, 1.18, -16.0),
                    max: DVec3::new(1.8, 1.22, -14.5),
                    min_separation: 0.0,
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Static,
                health_rule: HealthRule::StaticClicking,
                auto_fire: false,
                target_count: 1,
                target_radius: 0.55,
                max_hp: 1,
                score_hit: 0,
                score_kill: 140,
                score_miss: 25,
                headshot_multiplier: 2.0,
                player_movement: true,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &JIGGLE_PEEK_COVER,
                angular_diameter_deg: None,
            },
            Self::CrouchPeek => ScenarioRules {
                archetype: BotArchetype::Headshot {
                    head_scale: 0.12 / (HUMANOID_HEAD_RADIUS_RATIO * 0.55),
                },
                spawner: SpawnerKind::Area {
                    min: DVec3::new(-2.0, 0.80, -15.5),
                    max: DVec3::new(2.0, 0.86, -14.5),
                    min_separation: 0.0,
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Strafer {
                    speed_range: [1.4, 2.2],
                    interval_range: [0.6, 1.3],
                    dampener: 1.0,
                    reverse_on_hit: false,
                    bounds_min: DVec3::new(-2.2, 0.80, -15.5),
                    bounds_max: DVec3::new(2.2, 0.86, -14.5),
                },
                health_rule: HealthRule::StaticClicking,
                auto_fire: false,
                target_count: 1,
                target_radius: 0.55,
                max_hp: 1,
                score_hit: 0,
                score_kill: 140,
                score_miss: 25,
                headshot_multiplier: 2.0,
                player_movement: true,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &CROUCH_PEEK_COVER,
                angular_diameter_deg: None,
            },
            Self::CounterStrafeTap => ScenarioRules {
                archetype: BotArchetype::Headshot {
                    head_scale: 0.11 / (HUMANOID_HEAD_RADIUS_RATIO * 0.55),
                },
                spawner: SpawnerKind::Area {
                    min: DVec3::new(-3.2, 1.18, -16.0),
                    max: DVec3::new(3.2, 1.22, -14.0),
                    min_separation: 0.0,
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Strafer {
                    speed_range: [2.0, 3.2],
                    interval_range: [0.5, 1.1],
                    dampener: 1.0,
                    reverse_on_hit: false,
                    bounds_min: DVec3::new(-3.6, 1.18, -16.0),
                    bounds_max: DVec3::new(3.6, 1.22, -14.0),
                },
                health_rule: HealthRule::StaticClicking,
                auto_fire: false,
                target_count: 1,
                target_radius: 0.55,
                max_hp: 1,
                score_hit: 0,
                score_kill: 150,
                score_miss: 30,
                headshot_multiplier: 2.0,
                player_movement: true,
                moving_inaccuracy_deg: 4.5,
                cover_boxes: &COUNTER_STRAFE_COVER,
                angular_diameter_deg: None,
            },
            Self::HeadLevelAngleHold => ScenarioRules {
                archetype: BotArchetype::Headshot {
                    head_scale: 0.11 / (HUMANOID_HEAD_RADIUS_RATIO * 0.55),
                },
                spawner: SpawnerKind::Area {
                    min: DVec3::new(-1.0, 1.18, -15.2),
                    max: DVec3::new(1.0, 1.22, -14.6),
                    min_separation: 0.0,
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Strafer {
                    speed_range: [3.6, 5.4],
                    interval_range: [0.45, 0.85],
                    dampener: 1.0,
                    reverse_on_hit: false,
                    bounds_min: DVec3::new(-2.6, 1.18, -15.2),
                    bounds_max: DVec3::new(2.6, 1.22, -14.6),
                },
                health_rule: HealthRule::StaticClicking,
                auto_fire: false,
                target_count: 1,
                target_radius: 0.55,
                max_hp: 1,
                score_hit: 0,
                score_kill: 140,
                score_miss: 25,
                headshot_multiplier: 2.0,
                player_movement: true,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &HEAD_HOLD_COVER,
                angular_diameter_deg: None,
            },
            Self::FarMicroWall => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::Area {
                    min: DVec3::new(-2.8, 1.1, -32.0),
                    max: DVec3::new(2.8, 2.4, -28.0),
                    min_separation: 0.8,
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Static,
                health_rule: HealthRule::StaticClicking,
                auto_fire: false,
                target_count: 4,
                target_radius: FAR_MICRO_WALL_RADIUS,
                max_hp: 1,
                score_hit: 0,
                score_kill: 150,
                score_miss: 25,
                headshot_multiplier: 1.0,
                player_movement: true,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &FAR_MICRO_WALL_COVER,
                angular_diameter_deg: Some(FAR_MICRO_WALL_ANGULAR_DEG),
            },
            Self::VerticalArcFlyer => ScenarioRules {
                archetype: BotArchetype::Pill {
                    radius: 0.36,
                    height: 1.75,
                },
                spawner: SpawnerKind::FixedPoint {
                    pos: DVec3::new(0.0, 6.0, -16.0),
                    radius: 0.36,
                },
                respawn: RespawnPolicy::Persistent,
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Glider {
                    cruise_range: [5.5, 8.5],
                    boost_speed: 14.5,
                    boost_interval_range: [0.7, 1.5],
                    gravity: 6.0,
                    hover_y: 8.5,
                    bounds_min: DVec3::new(-11.0, 2.0, -22.0),
                    bounds_max: DVec3::new(11.0, 15.0, -10.0),
                },
                health_rule: HealthRule::PureTracking,
                auto_fire: false,
                target_count: 1,
                target_radius: 0.36,
                max_hp: 3500,
                score_hit: 1000,
                score_kill: 0,
                score_miss: 200,
                headshot_multiplier: 1.0,
                player_movement: true,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
            },
            Self::Orbit360Tracking => ScenarioRules {
                archetype: BotArchetype::Pill {
                    radius: 0.36,
                    height: 1.75,
                },
                spawner: SpawnerKind::FixedPoint {
                    pos: DVec3::new(0.0, 2.6, -9.5),
                    radius: 0.36,
                },
                respawn: RespawnPolicy::Persistent,
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Whirl {
                    anchor: DEFAULT_EYE_ORIGIN,
                    radius_range: [7.5, 11.5],
                    angular_speed_range: [1.0, 1.8],
                    arc_half_rad: std::f64::consts::PI,
                    flip_interval_range: [0.8, 2.0],
                    bob_amp: 1.8,
                    base_y: 2.6,
                },
                health_rule: HealthRule::PureTracking,
                auto_fire: false,
                target_count: 1,
                target_radius: 0.36,
                max_hp: 3500,
                score_hit: 1000,
                score_kill: 0,
                score_miss: 200,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
            },
            Self::DashBlinkTarget => ScenarioRules {
                archetype: BotArchetype::Pill {
                    radius: 0.34,
                    height: 1.70,
                },
                spawner: SpawnerKind::FixedPoint {
                    pos: DVec3::new(0.0, 2.0, -15.0),
                    radius: 0.34,
                },
                respawn: RespawnPolicy::Persistent,
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Chaos {
                    speed_range: [4.5, 6.5],
                    flip_interval_range: [0.35, 0.75],
                    dash_chance: 0.35,
                    dash_speed: 24.0,
                    snap_rate: 32.0,
                    bounds_min: DVec3::new(-12.0, 1.2, -22.0),
                    bounds_max: DVec3::new(12.0, 8.0, -8.0),
                },
                health_rule: HealthRule::PureTracking,
                auto_fire: false,
                target_count: 1,
                target_radius: 0.34,
                max_hp: 3500,
                score_hit: 1000,
                score_kill: 0,
                score_miss: 200,
                headshot_multiplier: 1.0,
                player_movement: true,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
            },
            Self::Turn180Flick | Self::WideSwingFlick => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::Ring360 {
                    center: DEFAULT_EYE_ORIGIN,
                    radius_range: [9.0, 13.5],
                    height_range: [1.1, 3.2],
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Static,
                health_rule: HealthRule::StaticClicking,
                auto_fire: false,
                target_count: 1,
                target_radius: 0.36,
                max_hp: 1,
                score_hit: 0,
                score_kill: 170,
                score_miss: 25,
                headshot_multiplier: 1.0,
                player_movement: true,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
            },
            Self::WallRiderArcs => ScenarioRules {
                archetype: BotArchetype::Pill {
                    radius: 0.36,
                    height: 1.75,
                },
                spawner: SpawnerKind::FixedPoint {
                    pos: DVec3::new(0.0, 4.5, -18.5),
                    radius: 0.36,
                },
                respawn: RespawnPolicy::Persistent,
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Whirl {
                    anchor: DVec3::new(0.0, 1.6, -6.0),
                    radius_range: [11.0, 14.0],
                    angular_speed_range: [0.85, 1.35],
                    arc_half_rad: 1.45,
                    flip_interval_range: [0.8, 1.8],
                    bob_amp: 3.4,
                    base_y: 4.5,
                },
                health_rule: HealthRule::PureTracking,
                auto_fire: false,
                target_count: 1,
                target_radius: 0.36,
                max_hp: 3500,
                score_hit: 1000,
                score_kill: 0,
                score_miss: 200,
                headshot_multiplier: 1.0,
                player_movement: true,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
            },
            Self::CloseSpinTracking => ScenarioRules {
                archetype: BotArchetype::Pill {
                    radius: CLOSE_SPIN_RADIUS,
                    height: 1.60,
                },
                spawner: SpawnerKind::FixedPoint {
                    pos: DVec3::new(0.0, 1.75, -4.0),
                    radius: CLOSE_SPIN_RADIUS,
                },
                respawn: RespawnPolicy::Persistent,
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Whirl {
                    anchor: DEFAULT_EYE_ORIGIN,
                    radius_range: [3.2, 4.8],
                    angular_speed_range: [2.2, 3.8],
                    arc_half_rad: std::f64::consts::PI,
                    flip_interval_range: [0.45, 1.15],
                    bob_amp: 1.1,
                    base_y: 1.75,
                },
                health_rule: HealthRule::PureTracking,
                auto_fire: false,
                target_count: 1,
                target_radius: CLOSE_SPIN_RADIUS,
                max_hp: 3500,
                score_hit: 1000,
                score_kill: 0,
                score_miss: 200,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: Some(CLOSE_SPIN_ANGULAR_DEG),
            },
            Self::GridshotBig => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::Grid {
                    cols: 3,
                    rows: 3,
                    origin: DVec3::new(-1.15, 0.65, GRIDSHOT_Z),
                    step_x: 1.15,
                    step_y: 1.05,
                    z_range: None,
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Static,
                health_rule: HealthRule::StaticClicking,
                auto_fire: false,
                target_count: 3,
                target_radius: GRIDSHOT_BIG_RADIUS,
                max_hp: 1,
                score_hit: 0,
                score_kill: 100,
                score_miss: 25,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: Some(GRIDSHOT_BIG_ANGULAR_DEG),
            },
            Self::GridshotSmall => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::Grid {
                    cols: 3,
                    rows: 3,
                    origin: DVec3::new(-0.95, 0.80, GRIDSHOT_Z),
                    step_x: 0.95,
                    step_y: 0.80,
                    z_range: None,
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Static,
                health_rule: HealthRule::StaticClicking,
                auto_fire: false,
                target_count: 3,
                target_radius: GRIDSHOT_SMALL_RADIUS,
                max_hp: 1,
                score_hit: 0,
                score_kill: 100,
                score_miss: 25,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: Some(GRIDSHOT_SMALL_ANGULAR_DEG),
            },
            Self::GridshotMultiSize => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::Grid {
                    cols: 3,
                    rows: 3,
                    origin: DVec3::new(-1.15, 0.65, GRIDSHOT_Z),
                    step_x: 1.15,
                    step_y: 1.0,
                    z_range: None,
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Static,
                health_rule: HealthRule::StaticClicking,
                auto_fire: false,
                target_count: 3,
                target_radius: GRIDSHOT_RADIUS * 1.45,
                max_hp: 1,
                score_hit: 0,
                score_kill: 100,
                score_miss: 25,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: Some(2.15),
            },
            Self::GridshotLongRange => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::Grid {
                    cols: 3,
                    rows: 3,
                    origin: DVec3::new(-5.2, 1.6, -GRIDSHOT_VAL_LONG_NOMINAL),
                    step_x: 5.2,
                    step_y: 2.4,
                    z_range: Some([-GRIDSHOT_VAL_LONG_DIST_MAX, -GRIDSHOT_VAL_LONG_DIST_MIN]),
                },
                respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Static,
                health_rule: HealthRule::StaticClicking,
                auto_fire: false,
                target_count: 3,
                target_radius: GRIDSHOT_VAL_LONG_RADIUS,
                max_hp: 1,
                score_hit: 0,
                score_kill: 100,
                score_miss: 25,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: Some(0.41),
            },
            Self::SlowStrafes => ScenarioRules {
                archetype: BotArchetype::Pill {
                    radius: 0.36,
                    height: 1.75,
                },
                spawner: SpawnerKind::FixedPoint {
                    pos: DVec3::new(0.0, 1.15, -12.0),
                    radius: 0.36,
                },
                respawn: RespawnPolicy::Persistent,
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Strafer {
                    speed_range: [1.4, 2.2],
                    interval_range: [0.9, 1.8],
                    dampener: 0.9,
                    reverse_on_hit: false,
                    bounds_min: DVec3::new(-8.5, 1.10, -14.0),
                    bounds_max: DVec3::new(8.5, 1.20, -10.0),
                },
                health_rule: HealthRule::PureTracking,
                auto_fire: false,
                target_count: 1,
                target_radius: 0.36,
                max_hp: 3000,
                score_hit: 1000,
                score_kill: 0,
                score_miss: 200,
                headshot_multiplier: 1.0,
                player_movement: true,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
            },
            Self::MediumStrafes => ScenarioRules {
                archetype: BotArchetype::Pill {
                    radius: 0.34,
                    height: 1.75,
                },
                spawner: SpawnerKind::FixedPoint {
                    pos: DVec3::new(0.0, 1.15, -12.0),
                    radius: 0.34,
                },
                respawn: RespawnPolicy::Persistent,
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Strafer {
                    speed_range: [3.2, 4.8],
                    interval_range: [0.45, 1.0],
                    dampener: 1.0,
                    reverse_on_hit: false,
                    bounds_min: DVec3::new(-9.0, 1.10, -14.0),
                    bounds_max: DVec3::new(9.0, 1.20, -10.0),
                },
                health_rule: HealthRule::PureTracking,
                auto_fire: false,
                target_count: 1,
                target_radius: 0.34,
                max_hp: 3000,
                score_hit: 1000,
                score_kill: 0,
                score_miss: 200,
                headshot_multiplier: 1.0,
                player_movement: true,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
            },
            Self::RapidStrafes => ScenarioRules {
                archetype: BotArchetype::Pill {
                    radius: 0.34,
                    height: 1.75,
                },
                spawner: SpawnerKind::FixedPoint {
                    pos: DVec3::new(0.0, 1.15, -12.0),
                    radius: 0.34,
                },
                respawn: RespawnPolicy::Persistent,
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Strafer {
                    speed_range: [6.2, 8.8],
                    interval_range: [0.18, 0.48],
                    dampener: 1.0,
                    reverse_on_hit: false,
                    bounds_min: DVec3::new(-9.5, 1.10, -14.0),
                    bounds_max: DVec3::new(9.5, 1.20, -10.0),
                },
                health_rule: HealthRule::PureTracking,
                auto_fire: false,
                target_count: 1,
                target_radius: 0.34,
                max_hp: 3000,
                score_hit: 1000,
                score_kill: 0,
                score_miss: 200,
                headshot_multiplier: 1.0,
                player_movement: true,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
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
            "controlstrafes" | "controlstrafe" | "control_sphere" | "controlsphere"
            | "vt_controlsphere" => Ok(Self::Controlstrafes),
            "smooth_pill" | "smooth-pill" | "circle_track" | "circle-track" | "smoothbot"
            | "vt_smoothbot" | "vt-smoothbot" => Ok(Self::SmoothPill),
            "multiclick" | "hs_strafe_multiclick" | "hs-strafe-multiclick" => Ok(Self::Multiclick),
            "target_switch" | "target-switch" | "dot_ts" | "static_ts" => Ok(Self::TargetSwitch),
            "motionshot" => Ok(Self::Motionshot),
            "strafetrack" | "strafe_track" | "strafe-track" => Ok(Self::Strafetrack),
            "spheretrack" | "sphere_track" | "sphere-track" | "precise_orb" | "preciseorb"
            | "vt_preciseorb" => Ok(Self::Spheretrack),
            "speedtrack" | "speed_track" | "speed-track" => Ok(Self::Speedtrack),
            "switchtrack" | "switch_track" | "switch-track" => Ok(Self::Switchtrack),
            "headshot" | "headshot_precision" | "headshot-precision" => Ok(Self::Headshot),
            "blinkshot" | "pulseshot" => Ok(Self::Blinkshot),
            "wide_wall" | "wide-wall" | "widewall" | "1w4ts" | "vt_1w3ts" | "vt-1w3ts"
            | "1w3ts" | "vt_ww5t" | "vt-ww5t" | "ww5t" => Ok(Self::WideWall),
            "pasu" | "vt_pasu" | "vt-pasu" | "pasu_reload" => Ok(Self::Pasu),
            "popcorn" | "vt_popcorn" | "vt-popcorn" => Ok(Self::Popcorn),
            "bounce180" | "bounce_180" | "bounce-180" | "bounceshot" | "vt_bounceshot" => {
                Ok(Self::Bounce180)
            }
            "centering" | "centering_180" | "centering-180" => Ok(Self::Centering),
            "close_fast_strafes" | "close-fast-strafes" | "closefaststrafes" | "fast_strafes"
            | "reactivetrack" | "reactive_track" => Ok(Self::CloseFastStrafes),
            "air_aether" | "air-aether" | "airaether" | "air" | "vt_air" | "vt_aether"
            | "vt-aether" => Ok(Self::AirAether),
            "ground_plaza" | "ground-plaza" | "groundplaza" | "plaza" | "vt_plaza"
            | "vt_ground" | "vt-ground" => Ok(Self::GroundPlaza),
            "pokeball" | "pokeball_1w4ts" | "vt_pokeball" => Ok(Self::Pokeball),
            "vox_target_switch" | "vox-target-switch" | "voxtargetswitch" | "voxts"
            | "pattargetswitch" | "pat_target_switch" | "patts" | "vt_patts" => {
                Ok(Self::VoxTargetSwitch)
            }
            "kin_ts" | "kin-ts" | "kints" | "vt_kints" => Ok(Self::KinTS),
            "valorant_head_peek" | "valorant-head-peek" | "valorantheadpeek" | "val_peek" => {
                Ok(Self::ValorantHeadPeek)
            }
            "cs2_angle_hold" | "cs2-angle-hold" | "cs2anglehold" | "cs_angle_hold" => {
                Ok(Self::Cs2AngleHold)
            }
            "reflex_flick" | "reflex-flick" | "reflexflick" => Ok(Self::ReflexFlick),
            "decisionshot" | "decision_shot" | "decision-shot" => Ok(Self::Decisionshot),
            "audiospatial" | "audio_spatial" | "audio-spatial" | "audiospatial_8" => {
                Ok(Self::Audiospatial)
            }
            "skyglider" | "sky_glider" | "sky-glider" | "glider" => Ok(Self::Skyglider),
            "chaos_track" | "chaos-track" | "chaostrack" | "chaos" => Ok(Self::ChaosTrack),
            "pinpoint_chain" | "pinpoint-chain" | "pinpointchain" | "pinpoint" => {
                Ok(Self::PinpointChain)
            }
            "close_orbit" | "close-orbit" | "closeorbit" | "orbit" => Ok(Self::CloseOrbit),
            "spray_control" | "spray-control" | "spraycontrol" | "spray" => Ok(Self::SprayControl),
            "hand_cannon" | "hand-cannon" | "handcannon" | "cannon" => Ok(Self::HandCannon),
            "angle_peek" | "angle-peek" | "anglepeek" => Ok(Self::AnglePeek),
            "jiggle_peek" | "jiggle-peek" | "jigglepeek" => Ok(Self::JigglePeek),
            "crouch_peek" | "crouch-peek" | "crouchpeek" => Ok(Self::CrouchPeek),
            "counter_strafe_tap" | "counter-strafe-tap" | "counterstrafetap" => {
                Ok(Self::CounterStrafeTap)
            }
            "head_level_angle_hold" | "head-level-angle-hold" | "headlevelanglehold" => {
                Ok(Self::HeadLevelAngleHold)
            }
            "far_micro_wall" | "far-micro-wall" | "farmicrowall" => Ok(Self::FarMicroWall),
            "vertical_arc_flyer" | "vertical-arc-flyer" | "verticalarcflyer" => {
                Ok(Self::VerticalArcFlyer)
            }
            "orbit_360_tracking" | "orbit-360-tracking" | "orbit360tracking" => {
                Ok(Self::Orbit360Tracking)
            }
            "dash_blink_target" | "dash-blink-target" | "dashblinktarget" => {
                Ok(Self::DashBlinkTarget)
            }
            "turn_180_flick" | "turn-180-flick" | "turn180flick" => Ok(Self::Turn180Flick),
            "wall_rider_arcs" | "wall-rider-arcs" | "wallriderarcs" => Ok(Self::WallRiderArcs),
            "close_spin_tracking" | "close-spin-tracking" | "closespintracking" => {
                Ok(Self::CloseSpinTracking)
            }
            "wide_swing_flick" | "wide-swing-flick" | "wideswingflick" => Ok(Self::WideSwingFlick),
            "gridshot_big" | "gridshot-big" | "gridshotbig" | "big_gridshot" | "big-gridshot"
            | "gridshot_ultimate" | "gridshot-ultimate" => Ok(Self::GridshotBig),
            "gridshot_small" | "gridshot-small" | "gridshotsmall" | "small_gridshot"
            | "small-gridshot" | "gridshot_precision" => Ok(Self::GridshotSmall),
            "gridshot_multi_size" | "gridshot-multi-size" | "gridshotmultisize"
            | "gridshot_multi" | "gridshot-multi" | "multi_size_gridshot" => {
                Ok(Self::GridshotMultiSize)
            }
            "gridshot_60_85m" | "gridshot-60-85m" | "gridshot_long_range"
            | "gridshot-long-range" | "gridshot_val_long" | "gridshot_long"
            | "valorant_60_85m" => Ok(Self::GridshotLongRange),
            "slow_strafes" | "slow-strafes" | "slowstrafes" | "strafe_slow" | "strafe-slow" => {
                Ok(Self::SlowStrafes)
            }
            "medium_strafes" | "medium-strafes" | "mediumstrafes" | "strafe_medium"
            | "strafe-medium" => Ok(Self::MediumStrafes),
            "rapid_strafes" | "rapid-strafes" | "rapidstrafes" | "strafe_fast" | "strafe-fast"
            | "hyper_strafes" | "hyper-strafes" => Ok(Self::RapidStrafes),
            _ => Err(format!("unknown scenario: '{s}'")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetSizeTier {
    #[default]
    Default,
    Micro,
    FarMicro,
    Small,
    Standard,
    Large,
    Giant,
}

impl TargetSizeTier {
    pub const ALL: [Self; 7] = [
        Self::Default,
        Self::Micro,
        Self::FarMicro,
        Self::Small,
        Self::Standard,
        Self::Large,
        Self::Giant,
    ];
    pub const CLICK_TIERS: [Self; 3] = [Self::Standard, Self::Small, Self::FarMicro];

    pub fn angular_diameter_deg(self) -> Option<f64> {
        match self {
            Self::Default => None,
            Self::Micro => Some(0.35),
            Self::FarMicro => Some(0.45),
            Self::Small => Some(0.64),
            Self::Standard => Some(1.0),
            Self::Large => Some(2.2),
            Self::Giant => Some(4.6),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Default => "Default",
            Self::Micro => "Micro (0.35°)",
            Self::FarMicro => "Far Micro (0.45°)",
            Self::Small => "Small (0.64°)",
            Self::Standard => "Standard (1.0°)",
            Self::Large => "Large (2.2°)",
            Self::Giant => "Giant (4.6°)",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Default => "Default",
            Self::Micro => "0.35°",
            Self::FarMicro => "0.45°",
            Self::Small => "0.64°",
            Self::Standard => "1.0°",
            Self::Large => "2.2°",
            Self::Giant => "4.6°",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlayerBoundsMode {
    /// Player can move freely across the full visible arena room (colliding with actual walls/cover).
    #[default]
    OpenArena,
    /// Player is confined to a practice lane with visible perimeter boundary walls.
    WalledZone,
}

impl PlayerBoundsMode {
    pub const ALL: [Self; 2] = [Self::OpenArena, Self::WalledZone];

    pub fn label(self) -> &'static str {
        match self {
            Self::OpenArena => "Open Arena (Free Roam)",
            Self::WalledZone => "Walled Practice Zone",
        }
    }
}

fn default_scale_one() -> f64 {
    1.0
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ScenarioConfig {
    pub kind: ScenarioKind,
    pub duration_secs: f64,
    pub seed: u64,
    #[serde(default)]
    pub size_tier: TargetSizeTier,
    #[serde(default = "default_scale_one")]
    pub target_size_scale: f64,
    #[serde(default = "default_scale_one")]
    pub strafe_speed_scale: f64,
    #[serde(default)]
    pub allow_free_movement: bool,
    #[serde(default)]
    pub target_count_override: Option<usize>,
    #[serde(default)]
    pub bounds_mode: PlayerBoundsMode,
    #[serde(default)]
    pub varied_target_sizes: bool,
    /// Optional custom target distance in meters (VALORANT 1:1 meter units, clamped to 3..=90m).
    #[serde(default)]
    pub distance_override_m: Option<f64>,
}

impl ScenarioConfig {
    pub fn sanitized_target_size_scale(&self) -> f64 {
        if self.target_size_scale.is_finite() {
            self.target_size_scale.clamp(0.35, 2.5)
        } else {
            1.0
        }
    }

    pub fn sanitized_strafe_speed_scale(&self) -> f64 {
        if self.strafe_speed_scale.is_finite() {
            self.strafe_speed_scale.clamp(0.25, 3.0)
        } else {
            1.0
        }
    }

    pub fn sanitized_distance_override_m(&self) -> Option<f64> {
        self.distance_override_m
            .filter(|d| d.is_finite())
            .map(|d| d.clamp(3.0, 90.0))
    }
}

impl Default for ScenarioConfig {
    fn default() -> Self {
        Self {
            kind: ScenarioKind::Gridshot,
            duration_secs: 30.0,
            seed: 42,
            size_tier: TargetSizeTier::Default,
            target_size_scale: 1.0,
            strafe_speed_scale: 1.0,
            allow_free_movement: false,
            target_count_override: None,
            bounds_mode: PlayerBoundsMode::OpenArena,
            varied_target_sizes: false,
            distance_override_m: None,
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
    Pill {
        radius: f64,
        height: f64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum HealthRule {
    #[default]
    StaticClicking,
    Pokeball {
        regen_per_sec: f64,
        regen_delay_secs: f64,
    },
    ReflexTimedDecay {
        decay_per_sec: f64,
    },
    PureTracking,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SpawnerKind {
    Grid {
        cols: usize,
        rows: usize,
        origin: DVec3,
        step_x: f64,
        step_y: f64,
        z_range: Option<[f64; 2]>,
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
    Ring360 {
        center: DVec3,
        radius_range: [f64; 2],
        height_range: [f64; 2],
    },
    /// Each new target spawns `step_range` metres from the previous one (in the
    /// x/y wall plane), clamped to the `min..max` box.
    Chain {
        min: DVec3,
        max: DVec3,
        step_range: [f64; 2],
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
    SourceStrafe {
        speed_range: [f64; 2],
        interval_range: [f64; 2],
        accelerate: f64,
        friction: f64,
        stop_speed: f64,
        is_3d: bool,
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
    /// Floaty flier: slow steering toward waypoints, soft gravity with a hover
    /// floor, and periodic fast bursts (mostly upward) that bleed off with drag.
    Glider {
        cruise_range: [f64; 2],
        boost_speed: f64,
        boost_interval_range: [f64; 2],
        gravity: f64,
        hover_y: f64,
        bounds_min: DVec3,
        bounds_max: DVec3,
    },
    /// Erratic mover: snaps to a new random direction every flip interval, with
    /// a chance of a short high-speed dash.
    Chaos {
        speed_range: [f64; 2],
        flip_interval_range: [f64; 2],
        dash_chance: f64,
        dash_speed: f64,
        snap_rate: f64,
        bounds_min: DVec3,
        bounds_max: DVec3,
    },
    /// Close orbiter around `anchor` inside a front arc of +/- `arc_half_rad`,
    /// with changing angular speed, reversals, breathing radius and height bob.
    Whirl {
        anchor: DVec3,
        radius_range: [f64; 2],
        angular_speed_range: [f64; 2],
        arc_half_rad: f64,
        flip_interval_range: [f64; 2],
        bob_amp: f64,
        base_y: f64,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScenarioRules {
    pub archetype: BotArchetype,
    pub spawner: SpawnerKind,
    pub respawn: RespawnPolicy,
    pub lifetime: LifetimePolicy,
    pub motion: MotionProfile,
    pub health_rule: HealthRule,
    pub auto_fire: bool,
    pub target_count: usize,
    pub target_radius: f64,
    pub max_hp: u32,
    pub score_hit: i64,
    pub score_kill: i64,
    pub score_miss: i64,
    pub headshot_multiplier: f64,
    pub player_movement: bool,
    pub moving_inaccuracy_deg: f64,
    pub cover_boxes: &'static [([f64; 3], [f64; 3])],
    pub angular_diameter_deg: Option<f64>,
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
    #[serde(default)]
    pub mesh_tint: Option<[f32; 4]>,
    #[serde(default)]
    pub color_role: Option<u8>,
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
            mesh_tint: None,
            color_role: None,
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
            BotArchetype::Pill { radius, height } => {
                let center = self.center();
                let r = if radius.is_finite() && radius > 0.0 {
                    radius
                } else {
                    0.35
                };
                let half_seg = if height.is_finite() && height > 2.0 * r {
                    (height - 2.0 * r) * 0.5
                } else {
                    0.0
                };
                Collider::Capsule {
                    a: center - DVec3::new(0.0, half_seg, 0.0),
                    b: center + DVec3::new(0.0, half_seg, 0.0),
                    radius: r,
                }
            }
        }
    }

    pub fn head_collider(&self) -> Option<Collider> {
        match self.archetype {
            BotArchetype::Sphere | BotArchetype::Pill { .. } => None,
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

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SpatialAudioCue {
    pub target_id: u64,
    pub azimuth_rad: f64,
    pub elevation_rad: f64,
    pub distance_m: f64,
    pub world_pos: DVec3,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    OnTargetDamaged,
    OnTimer { interval_secs: f64 },
    OnDistance { max_distance_m: f64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum Condition {
    #[default]
    Always,
    HpBelowRatio(f64),
    DistanceBelow(f64),
    DistanceAbove(f64),
    ElapsedAboveSecs(f64),
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Overrides {
    pub horizontal_speed: Option<f64>,
    pub strafe_frequency: Option<f64>,
    pub mesh_tint: Option<[f32; 4]>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CreatorOverrideRule {
    pub trigger: Trigger,
    pub condition: Condition,
    pub overrides: Overrides,
    pub inherit_speed: f64,
    pub spawn_at_full_speed: bool,
    pub fakeout_chance: f64,
}

impl Default for CreatorOverrideRule {
    fn default() -> Self {
        Self {
            trigger: Trigger::OnTargetDamaged,
            condition: Condition::Always,
            overrides: Overrides::default(),
            inherit_speed: 0.0,
            spawn_at_full_speed: false,
            fakeout_chance: 0.0,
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
    hp_exact: f64,
    time_since_hit_secs: f64,
    speed_scale: f64,
    freq_scale: f64,
    applied_overrides_mask: u64,
    /// Whirl: current signed angular speed (rad/s) and radius (m).
    ang_speed: f64,
    orbit_radius: f64,
    /// Secondary oscillator phase (Glider bob, Whirl height/radius breathing).
    bob_phase: f64,
    /// Glider: cruise speed rolled per waypoint/burst segment.
    cruise_speed: f64,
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
            hp_exact: 1.0,
            time_since_hit_secs: 0.0,
            speed_scale: 1.0,
            freq_scale: 1.0,
            applied_overrides_mask: 0,
            ang_speed: 0.0,
            orbit_radius: 0.0,
            bob_phase: 0.0,
            cruise_speed: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct PendingRespawn {
    active: bool,
    remaining_secs: f64,
    slot_idx: usize,
    was_anchor: bool,
    prev_center: DVec3,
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

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ScenarioPlayerInput {
    pub forward: bool,
    pub back: bool,
    pub left: bool,
    pub right: bool,
    pub jump: bool,
    pub crouch: bool,
    pub aim_dir: DVec3,
}

#[derive(Debug, Clone)]
pub struct ScenarioEngine {
    config: ScenarioConfig,
    rng: SmallRng,
    player: Mover,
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
    // Kinematic insights & trajectory rings
    kinematic_insights: KinematicInsights,
    aim_path_deg: VecDeque<[f64; 2]>,
    aim_speed_deg_s: VecDeque<f64>,
    aim_vel_signed: VecDeque<f64>,
    target_vel_signed: VecDeque<f64>,
    tracking_err_deg: VecDeque<f64>,
    flick_path_deg: Vec<[f64; 2]>,
    flick_speed_deg_s: Vec<f64>,
    prev_aim_angles_deg: Option<[f64; 2]>,
    kinematic_sample_rate_hz: f64,
    // Creator Studio conditional overrides, audio cues, decisionshot & auto-fire
    override_rules: Vec<CreatorOverrideRule>,
    override_timer_accum: Vec<f64>,
    pending_audio_cues: Vec<SpatialAudioCue>,
    decision_cue_role: u8,
    decision_in_cue: bool,
    auto_fire_cooldown_secs: f64,
    last_dead_vel: DVec3,
    custom_rules: Option<ScenarioRules>,
}

const DECISION_BLUE_TINT: [f32; 4] = [0.18, 0.68, 0.98, 1.0];
const DECISION_RED_TINT: [f32; 4] = [0.98, 0.30, 0.22, 1.0];
const AUTO_FIRE_INTERVAL_SECS: f64 = 0.06;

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
            player: Mover::new(DVec3::ZERO),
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
            kinematic_insights: KinematicInsights::new(),
            aim_path_deg: VecDeque::with_capacity(KINEMATIC_SAMPLE_CAPACITY),
            aim_speed_deg_s: VecDeque::with_capacity(KINEMATIC_SAMPLE_CAPACITY),
            aim_vel_signed: VecDeque::with_capacity(KINEMATIC_SAMPLE_CAPACITY),
            target_vel_signed: VecDeque::with_capacity(KINEMATIC_SAMPLE_CAPACITY),
            tracking_err_deg: VecDeque::with_capacity(KINEMATIC_SAMPLE_CAPACITY),
            flick_path_deg: Vec::with_capacity(128),
            flick_speed_deg_s: Vec::with_capacity(128),
            prev_aim_angles_deg: None,
            kinematic_sample_rate_hz: 60.0,
            override_rules: Vec::new(),
            override_timer_accum: Vec::new(),
            pending_audio_cues: Vec::with_capacity(16),
            decision_cue_role: 1,
            decision_in_cue: false,
            auto_fire_cooldown_secs: 0.0,
            last_dead_vel: DVec3::ZERO,
            custom_rules: None,
        };
        engine.spawn_initial_targets();
        engine
    }

    pub fn effective_arena_depth(&self) -> ArenaDepthConfig {
        self.config
            .kind
            .arena_depth_with_distance(self.config.sanitized_distance_override_m())
    }

    pub fn active_rules(&self) -> ScenarioRules {
        let mut rules = self
            .custom_rules
            .unwrap_or_else(|| self.config.kind.rules());
        if let Some(dist_m) = self.config.sanitized_distance_override_m() {
            let base_dist = self.config.kind.arena_depth().nominal_distance_m.max(1.0);
            let z_scale = (dist_m / base_dist).clamp(0.25, 12.0);
            let y_scale = (0.45 + 0.55 * z_scale).min(z_scale).clamp(0.45, 5.0);
            let shift_box = |bmin: DVec3, bmax: DVec3| -> (DVec3, DVec3) {
                let half_z = ((bmax.z - bmin.z) * 0.5).abs().min(dist_m * 0.15);
                let new_min = DVec3::new(
                    bmin.x * z_scale,
                    bmin.y.max(0.55),
                    (-dist_m - half_z).min(-2.5),
                );
                let new_max = DVec3::new(
                    bmax.x * z_scale,
                    (bmin.y.max(0.55) + (bmax.y - bmin.y).max(0.1) * y_scale).max(bmax.y),
                    (-dist_m + half_z).min(-2.0),
                );
                (new_min, new_max)
            };
            rules.spawner = match rules.spawner {
                SpawnerKind::Grid {
                    cols,
                    rows,
                    origin,
                    step_x,
                    step_y,
                    ..
                } => SpawnerKind::Grid {
                    cols,
                    rows,
                    origin: DVec3::new(origin.x * z_scale, origin.y.max(0.65), -dist_m),
                    step_x: step_x * z_scale,
                    step_y: step_y * y_scale,
                    z_range: None,
                },
                SpawnerKind::Area {
                    min,
                    max,
                    min_separation,
                } => {
                    let (nmin, nmax) = shift_box(min, max);
                    SpawnerKind::Area {
                        min: nmin,
                        max: nmax,
                        min_separation: min_separation * z_scale.min(3.0),
                    }
                }
                SpawnerKind::FixedPoint { pos, radius } => SpawnerKind::FixedPoint {
                    pos: DVec3::new(pos.x * z_scale, pos.y, -dist_m),
                    radius,
                },
                SpawnerKind::AlternatingAnchor {
                    anchor,
                    min_dist,
                    max_dist,
                    bounds_x,
                    bounds_y,
                } => SpawnerKind::AlternatingAnchor {
                    anchor: DVec3::new(anchor.x * z_scale, anchor.y, -dist_m),
                    min_dist: min_dist * z_scale,
                    max_dist: max_dist * z_scale,
                    bounds_x: [bounds_x[0] * z_scale, bounds_x[1] * z_scale],
                    bounds_y,
                },
                SpawnerKind::Ring360 {
                    center,
                    radius_range,
                    height_range,
                } => {
                    let span = ((radius_range[1] - radius_range[0]) * 0.5).abs().min(dist_m * 0.25);
                    SpawnerKind::Ring360 {
                        center,
                        radius_range: [(dist_m - span).max(2.5), dist_m + span],
                        height_range,
                    }
                }
                SpawnerKind::Chain {
                    min,
                    max,
                    step_range,
                } => {
                    let (nmin, nmax) = shift_box(min, max);
                    SpawnerKind::Chain {
                        min: nmin,
                        max: nmax,
                        step_range: [step_range[0] * z_scale, step_range[1] * z_scale],
                    }
                }
            };
            rules.motion = match rules.motion {
                MotionProfile::Static => MotionProfile::Static,
                MotionProfile::Strafer {
                    speed_range,
                    interval_range,
                    dampener,
                    reverse_on_hit,
                    bounds_min,
                    bounds_max,
                } => {
                    let (nmin, nmax) = shift_box(bounds_min, bounds_max);
                    MotionProfile::Strafer {
                        speed_range,
                        interval_range,
                        dampener,
                        reverse_on_hit,
                        bounds_min: nmin,
                        bounds_max: nmax,
                    }
                }
                MotionProfile::SourceStrafe {
                    speed_range,
                    accelerate,
                    friction,
                    stop_speed,
                    interval_range,
                    is_3d,
                    bounds_min,
                    bounds_max,
                } => {
                    let (nmin, nmax) = shift_box(bounds_min, bounds_max);
                    MotionProfile::SourceStrafe {
                        speed_range,
                        accelerate,
                        friction,
                        stop_speed,
                        interval_range,
                        is_3d,
                        bounds_min: nmin,
                        bounds_max: nmax,
                    }
                }
                MotionProfile::CircleTrack {
                    center,
                    radius_x,
                    radius_y,
                    angular_speed,
                } => MotionProfile::CircleTrack {
                    center: DVec3::new(center.x * z_scale, center.y, -dist_m),
                    radius_x: radius_x * z_scale,
                    radius_y: radius_y * y_scale,
                    angular_speed,
                },
                MotionProfile::RandomPath {
                    speed_range,
                    turn_interval_range,
                    steering_rate,
                    bounds_min,
                    bounds_max,
                } => {
                    let (nmin, nmax) = shift_box(bounds_min, bounds_max);
                    MotionProfile::RandomPath {
                        speed_range,
                        turn_interval_range,
                        steering_rate,
                        bounds_min: nmin,
                        bounds_max: nmax,
                    }
                }
                MotionProfile::ForwardBack {
                    speed_range,
                    interval_range,
                    bounds_z,
                } => {
                    let span = ((bounds_z[1] - bounds_z[0]) * 0.5).abs().min(dist_m * 0.35);
                    MotionProfile::ForwardBack {
                        speed_range,
                        interval_range,
                        bounds_z: [(-dist_m - span).min(-2.5), (-dist_m + span).min(-2.0)],
                    }
                }
                MotionProfile::Chasing {
                    orbit_speed,
                    dist_range,
                    anchor,
                } => {
                    let span = ((dist_range[1] - dist_range[0]) * 0.5).abs().min(dist_m * 0.25);
                    MotionProfile::Chasing {
                        orbit_speed,
                        dist_range: [(dist_m - span).max(2.5), dist_m + span],
                        anchor,
                    }
                }
                MotionProfile::Glider {
                    cruise_range,
                    boost_speed,
                    boost_interval_range,
                    gravity,
                    hover_y,
                    bounds_min,
                    bounds_max,
                } => {
                    let (nmin, nmax) = shift_box(bounds_min, bounds_max);
                    MotionProfile::Glider {
                        cruise_range,
                        boost_speed,
                        boost_interval_range,
                        gravity,
                        hover_y,
                        bounds_min: nmin,
                        bounds_max: nmax,
                    }
                }
                MotionProfile::Chaos {
                    speed_range,
                    flip_interval_range,
                    dash_chance,
                    dash_speed,
                    snap_rate,
                    bounds_min,
                    bounds_max,
                } => {
                    let (nmin, nmax) = shift_box(bounds_min, bounds_max);
                    MotionProfile::Chaos {
                        speed_range,
                        flip_interval_range,
                        dash_chance,
                        dash_speed,
                        snap_rate,
                        bounds_min: nmin,
                        bounds_max: nmax,
                    }
                }
                MotionProfile::Whirl {
                    anchor,
                    radius_range,
                    angular_speed_range,
                    arc_half_rad,
                    flip_interval_range,
                    bob_amp,
                    base_y,
                } => {
                    let span = ((radius_range[1] - radius_range[0]) * 0.5).abs().min(dist_m * 0.25);
                    MotionProfile::Whirl {
                        anchor,
                        radius_range: [(dist_m - span).max(2.5), dist_m + span],
                        angular_speed_range,
                        arc_half_rad,
                        flip_interval_range,
                        bob_amp,
                        base_y,
                    }
                }
                other => other,
            };
        }
        if self.config.allow_free_movement {
            rules.player_movement = true;
        }
        if let Some(count) = self.config.target_count_override {
            let max_allowed = match rules.spawner {
                SpawnerKind::Grid { cols, rows, .. } => {
                    (cols * rows).saturating_sub(1).clamp(1, MAX_SCENARIO_TARGETS)
                }
                _ => MAX_SCENARIO_TARGETS.min(12),
            };
            rules.target_count = count.clamp(1, max_allowed);
        }
        let speed_scale = self.config.sanitized_strafe_speed_scale();
        if (speed_scale - 1.0).abs() > 1e-9 {
            rules.motion = match rules.motion {
                MotionProfile::Static => MotionProfile::Static,
                MotionProfile::Strafer {
                    speed_range,
                    interval_range,
                    dampener,
                    reverse_on_hit,
                    bounds_min,
                    bounds_max,
                } => MotionProfile::Strafer {
                    speed_range: [speed_range[0] * speed_scale, speed_range[1] * speed_scale],
                    interval_range,
                    dampener,
                    reverse_on_hit,
                    bounds_min,
                    bounds_max,
                },
                MotionProfile::SourceStrafe {
                    speed_range,
                    accelerate,
                    friction,
                    stop_speed,
                    interval_range,
                    is_3d,
                    bounds_min,
                    bounds_max,
                } => MotionProfile::SourceStrafe {
                    speed_range: [speed_range[0] * speed_scale, speed_range[1] * speed_scale],
                    accelerate: accelerate * speed_scale,
                    friction,
                    stop_speed,
                    interval_range,
                    is_3d,
                    bounds_min,
                    bounds_max,
                },
                MotionProfile::CircleTrack {
                    center,
                    radius_x,
                    radius_y,
                    angular_speed,
                } => MotionProfile::CircleTrack {
                    center,
                    radius_x,
                    radius_y,
                    angular_speed: angular_speed * speed_scale,
                },
                MotionProfile::RandomPath {
                    speed_range,
                    turn_interval_range,
                    steering_rate,
                    bounds_min,
                    bounds_max,
                } => MotionProfile::RandomPath {
                    speed_range: [speed_range[0] * speed_scale, speed_range[1] * speed_scale],
                    turn_interval_range,
                    steering_rate: steering_rate * speed_scale,
                    bounds_min,
                    bounds_max,
                },
                MotionProfile::Vertical {
                    speed_range,
                    interval_range,
                    bounds_y,
                } => MotionProfile::Vertical {
                    speed_range: [speed_range[0] * speed_scale, speed_range[1] * speed_scale],
                    interval_range,
                    bounds_y,
                },
                MotionProfile::ForwardBack {
                    speed_range,
                    interval_range,
                    bounds_z,
                } => MotionProfile::ForwardBack {
                    speed_range: [speed_range[0] * speed_scale, speed_range[1] * speed_scale],
                    interval_range,
                    bounds_z,
                },
                MotionProfile::Jumper {
                    jump_vel_range,
                    gravity,
                    interval_range,
                    floor_y,
                    max_y,
                } => MotionProfile::Jumper {
                    jump_vel_range: [
                        jump_vel_range[0] * speed_scale.sqrt(),
                        jump_vel_range[1] * speed_scale.sqrt(),
                    ],
                    gravity,
                    interval_range,
                    floor_y,
                    max_y,
                },
                MotionProfile::Chasing {
                    orbit_speed,
                    dist_range,
                    anchor,
                } => MotionProfile::Chasing {
                    orbit_speed: orbit_speed * speed_scale,
                    dist_range,
                    anchor,
                },
                MotionProfile::Glider {
                    cruise_range,
                    boost_speed,
                    boost_interval_range,
                    gravity,
                    hover_y,
                    bounds_min,
                    bounds_max,
                } => MotionProfile::Glider {
                    cruise_range: [cruise_range[0] * speed_scale, cruise_range[1] * speed_scale],
                    boost_speed: boost_speed * speed_scale,
                    boost_interval_range,
                    gravity,
                    hover_y,
                    bounds_min,
                    bounds_max,
                },
                MotionProfile::Chaos {
                    speed_range,
                    flip_interval_range,
                    dash_chance,
                    dash_speed,
                    snap_rate,
                    bounds_min,
                    bounds_max,
                } => MotionProfile::Chaos {
                    speed_range: [speed_range[0] * speed_scale, speed_range[1] * speed_scale],
                    flip_interval_range,
                    dash_chance,
                    dash_speed: dash_speed * speed_scale,
                    snap_rate: snap_rate * speed_scale,
                    bounds_min,
                    bounds_max,
                },
                MotionProfile::Whirl {
                    anchor,
                    radius_range,
                    angular_speed_range,
                    arc_half_rad,
                    flip_interval_range,
                    bob_amp,
                    base_y,
                } => MotionProfile::Whirl {
                    anchor,
                    radius_range,
                    angular_speed_range: [
                        angular_speed_range[0] * speed_scale,
                        angular_speed_range[1] * speed_scale,
                    ],
                    arc_half_rad,
                    flip_interval_range,
                    bob_amp,
                    base_y,
                },
            };
        }
        rules
    }

    pub fn config(&self) -> &ScenarioConfig {
        &self.config
    }

    pub fn targets(&self) -> &[TargetState] {
        &self.targets
    }

    pub fn eye(&self) -> DVec3 {
        if self.active_rules().player_movement {
            self.player.pos
                + DVec3::Y
                    * self
                        .player
                        .eye_height(SCENARIO_EYE_HEIGHT, SCENARIO_CROUCH_EYE_HEIGHT)
        } else {
            DEFAULT_EYE_ORIGIN
        }
    }

    pub fn player_speed(&self) -> f64 {
        if self.active_rules().player_movement {
            self.player.horizontal_speed()
        } else {
            0.0
        }
    }

    pub fn is_crouched(&self) -> bool {
        self.active_rules().player_movement && self.player.crouched
    }

    pub fn cover_meshes(&self) -> Vec<BrushMesh> {
        self.active_rules()
            .cover_boxes
            .iter()
            .map(|&(mn, mx)| crate::drills::box_mesh(DVec3::from_array(mn), DVec3::from_array(mx)))
            .collect()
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

    pub fn kinematic_insights(&self) -> &KinematicInsights {
        &self.kinematic_insights
    }

    pub fn set_override_rules(&mut self, rules: Vec<CreatorOverrideRule>) {
        self.override_timer_accum.resize(rules.len(), 0.0);
        self.override_timer_accum.fill(0.0);
        self.override_rules = rules;
        for st in &mut self.motion_states {
            st.applied_overrides_mask = 0;
        }
    }

    pub fn pending_audio_cues(&self) -> &[SpatialAudioCue] {
        &self.pending_audio_cues
    }

    pub fn take_audio_cues(&mut self) -> Vec<SpatialAudioCue> {
        std::mem::take(&mut self.pending_audio_cues)
    }

    pub fn decision_cue_role(&self) -> Option<u8> {
        if self.config.kind == ScenarioKind::Decisionshot {
            Some(self.decision_cue_role)
        } else {
            None
        }
    }

    pub fn record_aim_frame(&mut self, ray: &Ray, dt_secs: f64) {
        if !dt_secs.is_finite() || dt_secs <= 0.0 || self.is_finished() {
            return;
        }
        let unit_dir = ray.normalized_dir().unwrap_or(DVec3::new(0.0, 0.0, -1.0));
        let raw_yaw = unit_dir.x.atan2(-unit_dir.z).to_degrees();
        let pitch = unit_dir.y.clamp(-1.0, 1.0).asin().to_degrees();
        let (yaw, d_yaw, d_pitch) = if let Some([prev_y, prev_p]) = self.prev_aim_angles_deg {
            let mut dy = (raw_yaw - prev_y).rem_euclid(360.0);
            if dy > 180.0 {
                dy -= 360.0;
            }
            let dp = pitch - prev_p;
            (prev_y + dy, dy, dp)
        } else {
            (raw_yaw, 0.0, 0.0)
        };
        let sample_rate = (1.0 / dt_secs).clamp(1.0, 4000.0);
        self.kinematic_sample_rate_hz = sample_rate;
        let speed = d_yaw.hypot(d_pitch) / dt_secs;
        let vel_yaw = d_yaw / dt_secs;

        push_bounded(
            &mut self.aim_path_deg,
            [yaw, pitch],
            KINEMATIC_SAMPLE_CAPACITY,
        );
        push_bounded(&mut self.aim_speed_deg_s, speed, KINEMATIC_SAMPLE_CAPACITY);
        push_bounded(&mut self.aim_vel_signed, vel_yaw, KINEMATIC_SAMPLE_CAPACITY);

        if self.flick_path_deg.len() < KINEMATIC_SAMPLE_CAPACITY {
            self.flick_path_deg.push([yaw, pitch]);
            self.flick_speed_deg_s.push(speed);
        }

        if let Some(target) = self.targets.first() {
            let to_t = target.aim_point() - ray.origin;
            let dist = to_t.length();
            let err_deg = if dist > 1e-6 {
                unit_dir
                    .dot(to_t / dist)
                    .clamp(-1.0, 1.0)
                    .acos()
                    .to_degrees()
            } else {
                0.0
            };
            let t_vel = if self.config.kind == ScenarioKind::Tracking {
                self.tracking_vel
            } else {
                self.motion_states[0].vel
            };
            let right = DVec3::new(unit_dir.z, 0.0, -unit_dir.x)
                .try_normalize()
                .unwrap_or(DVec3::X);
            let t_ang_vel = if dist > 0.1 {
                (t_vel.dot(-right) / dist).to_degrees()
            } else {
                0.0
            };
            push_bounded(
                &mut self.target_vel_signed,
                t_ang_vel,
                KINEMATIC_SAMPLE_CAPACITY,
            );
            push_bounded(
                &mut self.tracking_err_deg,
                err_deg,
                KINEMATIC_SAMPLE_CAPACITY,
            );
        }

        self.prev_aim_angles_deg = Some([yaw, pitch]);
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
        self.player = Mover::new(DVec3::ZERO);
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
        self.kinematic_insights.clear();
        self.aim_path_deg.clear();
        self.aim_speed_deg_s.clear();
        self.aim_vel_signed.clear();
        self.target_vel_signed.clear();
        self.tracking_err_deg.clear();
        self.flick_path_deg.clear();
        self.flick_speed_deg_s.clear();
        self.prev_aim_angles_deg = None;
        self.override_timer_accum.fill(0.0);
        self.pending_audio_cues.clear();
        self.decision_cue_role = 1;
        self.decision_in_cue = false;
        self.auto_fire_cooldown_secs = 0.0;
        self.last_dead_vel = DVec3::ZERO;
        self.spawn_initial_targets();
    }

    pub fn tick(&mut self, dt_secs: f64) {
        self.step_with_input(dt_secs, &ScenarioPlayerInput::default());
    }

    pub fn step_with_input(&mut self, dt_secs: f64, input: &ScenarioPlayerInput) {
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

        if self.config.kind == ScenarioKind::Tracking && self.custom_rules.is_none() {
            self.advance_tracking(effective_dt);
            return;
        }

        let rules = self.active_rules();
        if rules.player_movement {
            let flat_dir = glam::DVec2::new(input.aim_dir.x, input.aim_dir.z);
            let f = if flat_dir.length_squared() > 1e-12 {
                flat_dir.normalize()
            } else {
                glam::DVec2::new(0.0, -1.0)
            };
            let r = glam::DVec2::new(-f.y, f.x);
            let axis = |p: bool, n: bool| f64::from(u8::from(p)) - f64::from(u8::from(n));
            let wish = f * axis(input.forward, input.back) + r * axis(input.right, input.left);
            let mv_params = match self.config.kind.category_group() {
                CategoryGroup::Precision => PRECISION_MOVEMENT,
                CategoryGroup::Movement => MOVEMENT_MOVEMENT,
            };
            self.player
                .step_with_crouch(effective_dt, wish, input.jump, input.crouch, &mv_params);
            self.clamp_player_to_arena_and_cover(&rules);
        } else {
            self.player = Mover::new(DVec3::ZERO);
        }
        self.process_pending_respawns(effective_dt, rules);
        self.evaluate_tick_overrides(effective_dt);
        self.advance_motion_and_lifetimes_with_rules(effective_dt, rules);
    }

    fn clamp_player_to_arena_and_cover(&mut self, rules: &ScenarioRules) {
        let depth = self.effective_arena_depth();
        let pad = SCENARIO_PLAYER_RADIUS;
        let min_x = (f64::from(depth.arena_bounds_min[0]) + pad).min(0.0);
        let max_x = (f64::from(depth.arena_bounds_max[0]) - pad).max(0.0);
        let min_z = (f64::from(depth.arena_bounds_min[2]) + pad).min(0.0);
        let max_z = (f64::from(depth.arena_bounds_max[2]) - pad).max(0.0);
        if self.player.pos.x < min_x || self.player.pos.x > max_x {
            self.player.pos.x = self.player.pos.x.clamp(min_x, max_x);
            self.player.vel.x = 0.0;
        }
        if self.player.pos.z < min_z || self.player.pos.z > max_z {
            self.player.pos.z = self.player.pos.z.clamp(min_z, max_z);
            self.player.vel.z = 0.0;
        }
        let max_y = (f64::from(depth.arena_bounds_max[1]) - SCENARIO_EYE_HEIGHT).max(0.0);
        if self.player.pos.y > max_y {
            self.player.pos.y = max_y;
            self.player.vel.y = self.player.vel.y.min(0.0);
        }

        for &(mn, mx) in rules.cover_boxes {
            if self.player.pos.y + SCENARIO_EYE_HEIGHT < mn[1] || self.player.pos.y > mx[1] {
                continue;
            }
            let min_bx = mn[0] - pad;
            let max_bx = mx[0] + pad;
            let min_bz = mn[2] - pad;
            let max_bz = mx[2] + pad;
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
    }

    pub fn handle_auto_fire(
        &mut self,
        ray: &Ray,
        dt_secs: f64,
        firing: bool,
        now_ns: u64,
    ) -> Option<ShotOutcome> {
        let rules = self.active_rules();
        if !rules.auto_fire
            || !firing
            || self.is_finished()
            || !dt_secs.is_finite()
            || dt_secs <= 0.0
        {
            return None;
        }
        self.auto_fire_cooldown_secs -= dt_secs;
        if self.auto_fire_cooldown_secs <= 0.0 {
            self.auto_fire_cooldown_secs = AUTO_FIRE_INTERVAL_SECS;
            Some(self.handle_shot(ray, now_ns))
        } else {
            None
        }
    }

    pub fn is_target_visible_from(&self, eye: DVec3, target_idx: usize) -> bool {
        let Some(target) = self.targets.get(target_idx) else {
            return false;
        };
        let pt = target.aim_point();
        let delta = pt - eye;
        let dist = delta.length();
        if dist <= 1e-6 {
            return true;
        }
        self.cover_hit_distance(&Ray::new(eye, delta / dist), dist)
            .is_none()
    }

    pub fn is_target_visible(&self, target_idx: usize) -> bool {
        self.is_target_visible_from(self.eye(), target_idx)
    }

    fn apply_moving_inaccuracy(&mut self, ray: &Ray, rules: &ScenarioRules) -> Ray {
        if rules.moving_inaccuracy_deg <= 0.0
            || self.player.horizontal_speed() <= COUNTER_STRAFE_STILL_SPEED
        {
            return *ray;
        }
        let Some(dir) = ray.normalized_dir() else {
            return *ray;
        };
        let (right, up) = screen_basis(dir);
        let max_rad = rules.moving_inaccuracy_deg.to_radians();
        let defl = self.rng.random_range(0.35..=1.0) * max_rad;
        let phi = self.rng.random_range(0.0..TAU);
        let spread_dir =
            (dir * defl.cos() + (right * phi.cos() + up * phi.sin()) * defl.sin()).normalize();
        Ray::new(ray.origin, spread_dir)
    }

    fn cover_hit_distance(&self, ray: &Ray, max_dist: f64) -> Option<f64> {
        let dir = ray.normalized_dir()?;
        let mut best = None;
        for &(mn, mx) in self.active_rules().cover_boxes {
            if let Some(t) = intersect_aabb(
                ray.origin,
                dir,
                DVec3::from_array(mn),
                DVec3::from_array(mx),
            ) && t >= 0.0
                && t < max_dist - 1e-6
                && best.is_none_or(|b| t < b)
            {
                best = Some(t);
            }
        }
        best
    }

    fn raycast_best_zone(
        &self,
        ray: &Ray,
        archetype: BotArchetype,
    ) -> Option<crate::hit::ZoneHitResult> {
        let hit = if !matches!(archetype, BotArchetype::Sphere) {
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
        hit.filter(|h| self.cover_hit_distance(ray, h.distance).is_none())
    }

    pub fn handle_shot(&mut self, ray: &Ray, now_ns: u64) -> ShotOutcome {
        if self.is_finished() {
            return ShotOutcome::Ignored;
        }
        let rules = self.active_rules();
        if rules.auto_fire {
            self.auto_fire_cooldown_secs = AUTO_FIRE_INTERVAL_SECS;
        }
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

        let shot_ray = self.apply_moving_inaccuracy(ray, &rules);
        let zone_hit = self.raycast_best_zone(&shot_ray, rules.archetype);

        // Shooting the cue orb only reveals the choice targets and must not count as a scored shot.
        if self.config.kind == ScenarioKind::Decisionshot
            && self.decision_in_cue
            && zone_hit.is_some()
        {
            self.stats.shots = self.stats.shots.saturating_sub(1);
            self.sector_shots[sector_idx] = self.sector_shots[sector_idx].saturating_sub(1);
            self.spawn_decisionshot_choices(rules);
            return ShotOutcome::Ignored;
        }

        let wrong_decision_hit = self.config.kind == ScenarioKind::Decisionshot
            && !self.decision_in_cue
            && zone_hit.is_some_and(|hit_res| {
                self.targets
                    .iter()
                    .find(|t| t.id == hit_res.target_id)
                    .is_some_and(|hit_t| hit_t.color_role != Some(self.decision_cue_role))
            });

        match zone_hit {
            Some(hit_res) if !wrong_decision_hit => {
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

                if let Some((t_center, t_dir)) = nearest_target {
                    self.record_flick_sample(ray.origin, unit_dir, t_center, true, shot_dt_ms);
                    self.record_kinematic_shot(ray.origin, unit_dir, t_center, t_dir, true);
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
            _ => {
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
                    self.record_kinematic_shot(ray.origin, unit_dir, t_center, t_dir, false);
                }
                self.last_shot_ns = Some(now_ns);
                self.prev_aim_dir = unit_dir;
                if wrong_decision_hit {
                    self.spawn_decisionshot_cue(rules);
                }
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
        self.record_aim_frame(ray, dt_secs);
        self.tracking_firing_secs += dt_secs;
        self.stats.shots += 1;

        let rules = self.active_rules();
        let unit_dir = ray.normalized_dir().unwrap_or(DVec3::new(0.0, 0.0, -1.0));

        let shot_ray = self.apply_moving_inaccuracy(ray, &rules);
        let zone_hit = self.raycast_best_zone(&shot_ray, rules.archetype);

        if let Some(hit) = zone_hit {
            self.tracking_hit_secs += dt_secs;
            self.stats.hits += 1;
            self.stats.streak += 1;
            self.stats.best_streak = self.stats.best_streak.max(self.stats.streak);

            let hit_target = self.targets.iter_mut().find(|t| t.id == hit.target_id);
            if hit.zone == HitZone::Head {
                self.tracking_head_hit_secs += dt_secs;
                self.stats.headshots += 1;
                if let Some(target) = hit_target {
                    target.head_flash_secs = 0.06;
                }
            } else {
                self.tracking_body_hit_secs += dt_secs;
                self.stats.bodyshots += 1;
                if let Some(target) = hit_target {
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

        // Smoothness & kinematic tracking insights
        if let Some(target) = self.targets.first() {
            let target_center = target.aim_point();
            let to_target = target_center - ray.origin;
            let dist = to_target.length();
            if dist > 0.1 {
                let target_dir = to_target / dist;
                let (right_u, up_u) = screen_basis(target_dir);
                let dyaw_deg = unit_dir
                    .dot(right_u)
                    .atan2(unit_dir.dot(target_dir))
                    .to_degrees();
                let dpitch_deg = unit_dir
                    .dot(up_u)
                    .atan2(unit_dir.dot(target_dir))
                    .to_degrees();
                let target_vel = if self.config.kind == ScenarioKind::Tracking {
                    self.tracking_vel
                } else {
                    self.motion_states[0].vel
                };
                let along_err = if target_vel.length_squared() > 1e-9 {
                    let t_hat = target_vel.normalize();
                    (unit_dir - target_dir).dot(t_hat).to_degrees()
                } else {
                    dyaw_deg
                };
                self.kinematic_insights.record_tracking_sample(
                    dyaw_deg,
                    dpitch_deg,
                    zone_hit.is_some(),
                    along_err,
                );

                if let Some(prev_dir) = self.prev_tracking_aim_dir {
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
        }
        if self.aim_vel_signed.len() >= 4 {
            let cv: Vec<f64> = self.aim_vel_signed.iter().copied().collect();
            let tv: Vec<f64> = self.target_vel_signed.iter().copied().collect();
            let sp: Vec<f64> = self.aim_speed_deg_s.iter().copied().collect();
            let er: Vec<f64> = self.tracking_err_deg.iter().copied().collect();
            self.kinematic_insights.evaluate_tracking_trace(
                &cv,
                &tv,
                &sp,
                &er,
                self.kinematic_sample_rate_hz,
            );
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

    fn record_kinematic_shot(
        &mut self,
        origin: DVec3,
        unit_dir: DVec3,
        target_center: DVec3,
        target_dir: DVec3,
        is_hit: bool,
    ) {
        let (right_u, up_u) = screen_basis(target_dir);
        let dyaw = unit_dir
            .dot(right_u)
            .atan2(unit_dir.dot(target_dir))
            .to_degrees();
        let dpitch = unit_dir
            .dot(up_u)
            .atan2(unit_dir.dot(target_dir))
            .to_degrees();
        let flick_err = self
            .flick_ring
            .buf
            .get((self.flick_ring.head + FLICK_RING_CAP - 1) % FLICK_RING_CAP)
            .filter(|_| self.flick_ring.len > 0)
            .map_or(0.0, |s| s.error_deg);
        self.kinematic_insights
            .record_flick_sample(dyaw, dpitch, is_hit, flick_err);

        let yaw_deg = unit_dir.x.atan2(-unit_dir.z).to_degrees();
        let pitch_deg = unit_dir.y.clamp(-1.0, 1.0).asin().to_degrees();
        let t_yaw = target_dir.x.atan2(-target_dir.z).to_degrees();
        let t_pitch = target_dir.y.clamp(-1.0, 1.0).asin().to_degrees();
        if self.flick_path_deg.len() < 2 {
            let prev_yaw = self.prev_aim_dir.x.atan2(-self.prev_aim_dir.z).to_degrees();
            let prev_pitch = self.prev_aim_dir.y.clamp(-1.0, 1.0).asin().to_degrees();
            self.flick_path_deg.clear();
            self.flick_path_deg.push([prev_yaw, prev_pitch]);
            self.flick_path_deg.push([yaw_deg, pitch_deg]);
            self.flick_speed_deg_s.clear();
            self.flick_speed_deg_s.push(0.0);
            self.flick_speed_deg_s
                .push((yaw_deg - prev_yaw).hypot(pitch_deg - prev_pitch) * 10.0);
        }
        let dist = (target_center - origin).length().max(0.5);
        let rules = self.active_rules();
        let eff_r = self.spawn_radius_for(target_center, &rules);
        let r_deg = (eff_r / dist).atan().to_degrees();
        self.kinematic_insights.evaluate_flick_trajectory(
            &self.flick_path_deg,
            &self.flick_speed_deg_s,
            [t_yaw, t_pitch],
            r_deg,
            self.kinematic_sample_rate_hz,
        );
        self.flick_path_deg.clear();
        self.flick_speed_deg_s.clear();
        self.flick_path_deg.push([yaw_deg, pitch_deg]);
        self.flick_speed_deg_s.push(0.0);
    }

    fn spawn_radius_for(&self, spawn_pos: DVec3, rules: &ScenarioRules) -> f64 {
        let d = (spawn_pos - self.eye()).length();
        let scale = self.config.sanitized_target_size_scale();
        if self.custom_rules.is_none()
            && self.config.kind.supports_size_tier()
            && let Some(tier_deg) = self.config.size_tier.angular_diameter_deg()
        {
            return clamp_radius_min_angular(radius_for_angular_diameter(d, tier_deg) * scale, d);
        }
        clamp_radius_min_angular(rules.target_radius * scale, d)
    }

    fn uses_varied_target_sizes(&self) -> bool {
        self.config.varied_target_sizes || self.config.kind == ScenarioKind::GridshotMultiSize
    }

    fn pick_varied_size_multiplier(&mut self) -> f64 {
        let len = VARIED_SIZE_MULTIPLIERS.len();
        // Guarantee immediate size variety across the initial wave (e.g. small, medium, large),
        // then sample freely across all 5 size tiers on subsequent respawns.
        let idx = if self.next_target_id <= len as u64 {
            let order = [0_usize, 2, 4, 1, 3];
            order[((self.next_target_id.saturating_sub(1)) as usize) % len]
        } else {
            self.rng.random_range(0..len)
        };
        VARIED_SIZE_MULTIPLIERS[idx]
    }

    fn apply_spawn_radius(&mut self, target: &mut TargetState, rules: &ScenarioRules) {
        let center = target.center();
        let d = (center - self.eye()).length();
        let size_mult = if self.uses_varied_target_sizes() {
            self.pick_varied_size_multiplier()
        } else {
            1.0
        };
        let radius = clamp_radius_min_angular(self.spawn_radius_for(center, rules) * size_mult, d);
        if let Collider::Sphere { .. } = target.collider {
            target.collider = Collider::Sphere { center, radius };
        }
        if let BotArchetype::Pill {
            radius: pill_r,
            height,
        } = target.archetype
        {
            let scale = self.config.sanitized_target_size_scale() * size_mult;
            target.archetype = BotArchetype::Pill {
                radius: (pill_r * scale).max(radius),
                height: (height * scale).max(2.0 * (pill_r * scale).max(radius)),
            };
        }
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

        if self.custom_rules.is_none()
            && self.config.target_count_override.is_none()
            && !self.config.varied_target_sizes
            && self.config.distance_override_m.is_none()
        {
            let rules = self.active_rules();
            match self.config.kind {
                ScenarioKind::Gridshot => {
                    let mut pool = [0_usize, 1, 2, 3, 4, 5, 6, 7, 8];
                    for i in 0..3 {
                        let j = self.rng.random_range(i..9);
                        pool.swap(i, j);
                        let slot = pool[i];
                        self.occupied_slots[i] = slot;
                        let id = self.alloc_target_id();
                        let pos = Self::grid_slot_pos(slot);
                        let radius = self.spawn_radius_for(pos, &rules);
                        self.targets.push(TargetState {
                            id,
                            collider: Collider::Sphere {
                                center: pos,
                                radius,
                            },
                            is_anchor: false,
                            hit_flash_secs: 0.0,
                            ..TargetState::default()
                        });
                    }
                    return;
                }
                ScenarioKind::Flick => {
                    let id = self.alloc_target_id();
                    let radius = self.spawn_radius_for(FLICK_ANCHOR, &rules);
                    self.targets.push(TargetState {
                        id,
                        collider: Collider::Sphere {
                            center: FLICK_ANCHOR,
                            radius,
                        },
                        is_anchor: true,
                        hit_flash_secs: 0.0,
                        ..TargetState::default()
                    });
                    return;
                }
                ScenarioKind::Microshot => {
                    let id = self.alloc_target_id();
                    let depth_range = ScenarioKind::Microshot.arena_depth().depth_range_m;
                    let z = if (depth_range[1] - depth_range[0]).abs() > 1e-6 {
                        self.rng.random_range(depth_range[0]..=depth_range[1])
                    } else {
                        MICROSHOT_CENTER.z
                    };
                    let pos = DVec3::new(MICROSHOT_CENTER.x, MICROSHOT_CENTER.y, z);
                    let radius = self.spawn_radius_for(pos, &rules);
                    self.targets.push(TargetState {
                        id,
                        collider: Collider::Sphere {
                            center: pos,
                            radius,
                        },
                        is_anchor: false,
                        hit_flash_secs: 0.0,
                        ..TargetState::default()
                    });
                    return;
                }
                ScenarioKind::Tracking => {
                    let dir_sign = if self.rng.random_bool(0.5) { 1.0 } else { -1.0 };
                    let vy = self.rng.random_range(-0.4..0.4);
                    self.tracking_vel = DVec3::new(dir_sign * 2.4, vy, 0.0);
                    self.tracking_reversal_timer = self.rng.random_range(0.6..1.5);
                    let id = self.alloc_target_id();
                    let radius = self.spawn_radius_for(TRACKING_START, &rules);
                    self.targets.push(TargetState {
                        id,
                        collider: Collider::Sphere {
                            center: TRACKING_START,
                            radius,
                        },
                        is_anchor: false,
                        hit_flash_secs: 0.0,
                        ..TargetState::default()
                    });
                    return;
                }
                ScenarioKind::Decisionshot => {
                    self.spawn_decisionshot_cue(rules);
                    return;
                }
                _ => {}
            }
        }

        let rules = self.active_rules();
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
            let lifetime = if self.config.kind == ScenarioKind::ReflexFlick {
                Some(self.rng.random_range(0.35..=0.60))
            } else {
                rules.lifetime.lifetime_secs
            };
            let mut target = TargetState {
                id,
                collider: Collider::Sphere {
                    center: pos,
                    radius: self.spawn_radius_for(pos, &rules),
                },
                is_anchor,
                hit_flash_secs: 0.0,
                archetype: rules.archetype,
                head_flash_secs: 0.0,
                hp: rules.max_hp,
                max_hp: rules.max_hp,
                yaw_rad: yaw,
                remaining_lifetime_secs: lifetime,
                mesh_tint: None,
                color_role: None,
            };
            self.init_motion_slot(slot_idx, rules.motion, &mut target);
            self.apply_spawn_radius(&mut target, &rules);
            self.maybe_emit_audio_cue(&target);
            self.targets.push(target);
        }
    }

    fn spawn_decisionshot_cue(&mut self, rules: ScenarioRules) {
        self.targets.clear();
        self.decision_cue_role = if self.rng.random_bool(0.5) { 1 } else { 2 };
        self.decision_in_cue = true;
        let tint = if self.decision_cue_role == 1 {
            DECISION_BLUE_TINT
        } else {
            DECISION_RED_TINT
        };
        let pos = DVec3::new(0.0, 1.6, -10.0);
        let id = self.alloc_target_id();
        let mut target = TargetState {
            id,
            collider: Collider::Sphere {
                center: pos,
                radius: self.spawn_radius_for(pos, &rules),
            },
            is_anchor: true,
            hit_flash_secs: 0.0,
            archetype: rules.archetype,
            head_flash_secs: 0.0,
            hp: 1,
            max_hp: 1,
            yaw_rad: face_origin_yaw(pos, DEFAULT_EYE_ORIGIN),
            remaining_lifetime_secs: Some(0.35),
            mesh_tint: Some(tint),
            color_role: Some(0),
        };
        self.init_motion_slot(0, MotionProfile::Static, &mut target);
        self.targets.push(target);
    }

    fn spawn_decisionshot_choices(&mut self, rules: ScenarioRules) {
        self.targets.clear();
        self.decision_in_cue = false;
        let matching_role = self.decision_cue_role;
        let other_role = if matching_role == 1 { 2 } else { 1 };
        for (slot_idx, role) in [matching_role, other_role].into_iter().enumerate() {
            let pos = self.sample_area_pos(rules.spawner, rules.target_radius, None, None);
            let tint = if role == 1 {
                DECISION_BLUE_TINT
            } else {
                DECISION_RED_TINT
            };
            let id = self.alloc_target_id();
            let mut target = TargetState {
                id,
                collider: Collider::Sphere {
                    center: pos,
                    radius: self.spawn_radius_for(pos, &rules),
                },
                is_anchor: false,
                hit_flash_secs: 0.0,
                archetype: rules.archetype,
                head_flash_secs: 0.0,
                hp: 1,
                max_hp: 1,
                yaw_rad: face_origin_yaw(pos, DEFAULT_EYE_ORIGIN),
                remaining_lifetime_secs: None,
                mesh_tint: Some(tint),
                color_role: Some(role),
            };
            self.init_motion_slot(slot_idx, rules.motion, &mut target);
            self.targets.push(target);
        }
    }

    fn maybe_emit_audio_cue(&mut self, target: &TargetState) {
        if self.config.kind != ScenarioKind::Audiospatial {
            return;
        }
        let delta = target.center() - DEFAULT_EYE_ORIGIN;
        let dist = delta.length();
        if dist <= 1e-6 {
            return;
        }
        let azimuth_rad = delta.x.atan2(-delta.z);
        let elevation_rad = (delta.y / dist).clamp(-1.0, 1.0).asin();
        if self.pending_audio_cues.len() >= 32 {
            self.pending_audio_cues.remove(0);
        }
        self.pending_audio_cues.push(SpatialAudioCue {
            target_id: target.id,
            azimuth_rad,
            elevation_rad,
            distance_m: dist,
            world_pos: target.center(),
        });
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
            hp_exact: target.max_hp as f64,
            time_since_hit_secs: 0.0,
            speed_scale: 1.0,
            freq_scale: 1.0,
            ..TargetMotionState::default()
        };
        let full_speed = self.override_rules.iter().any(|r| r.spawn_at_full_speed);
        let inherit_factor = self
            .override_rules
            .iter()
            .map(|r| r.inherit_speed)
            .fold(0.0_f64, f64::max);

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
            MotionProfile::SourceStrafe {
                speed_range,
                interval_range,
                is_3d,
                bounds_min,
                bounds_max,
                ..
            } => {
                let spd = self.rng.random_range(speed_range[0]..=speed_range[1]);
                if is_3d {
                    let center = target.center();
                    st.waypoint =
                        sample_random_waypoint(&mut self.rng, center, bounds_min, bounds_max);
                    st.target_vel = (st.waypoint - center).normalize_or_zero() * spd;
                } else {
                    let sign = if self.rng.random_bool(0.5) { 1.0 } else { -1.0 };
                    st.target_vel = DVec3::new(sign * spd, 0.0, 0.0);
                }
                st.vel = if full_speed {
                    st.target_vel
                } else {
                    st.target_vel * 0.5
                };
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
            MotionProfile::Jumper {
                jump_vel_range,
                interval_range,
                ..
            } => {
                st.vel.y = self.rng.random_range(jump_vel_range[0]..=jump_vel_range[1]) * 0.65;
                st.reversal_timer = self.rng.random_range(interval_range[0]..=interval_range[1]);
            }
            MotionProfile::Chasing { orbit_speed, .. } => {
                st.orbit_dir = if self.rng.random_bool(0.5) { 1.0 } else { -1.0 };
                st.phase_rad = self.rng.random_range(0.0..TAU);
                st.vel = DVec3::new(orbit_speed * st.orbit_dir, 0.0, 0.0);
            }
            MotionProfile::CircleTrack {
                center,
                radius_x,
                radius_y,
                angular_speed,
            } => {
                st.phase_rad = self.rng.random_range(0.0..TAU);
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
            MotionProfile::Glider {
                cruise_range,
                boost_interval_range,
                bounds_min,
                bounds_max,
                ..
            } => {
                let center = target.center();
                st.waypoint = sample_random_waypoint(&mut self.rng, center, bounds_min, bounds_max);
                let spd = self.rng.random_range(cruise_range[0]..=cruise_range[1]);
                st.cruise_speed = spd;
                st.vel = (st.waypoint - center).normalize_or_zero() * spd;
                st.target_vel = st.vel;
                st.reversal_timer = self
                    .rng
                    .random_range(boost_interval_range[0]..=boost_interval_range[1]);
                st.bob_phase = self.rng.random_range(0.0..TAU);
            }
            MotionProfile::Chaos {
                speed_range,
                flip_interval_range,
                ..
            } => {
                st.target_vel = chaos_direction(&mut self.rng)
                    * self.rng.random_range(speed_range[0]..=speed_range[1]);
                st.vel = if full_speed {
                    st.target_vel
                } else {
                    st.target_vel * 0.5
                };
                st.reversal_timer = self
                    .rng
                    .random_range(flip_interval_range[0]..=flip_interval_range[1]);
            }
            MotionProfile::Whirl {
                anchor,
                radius_range,
                angular_speed_range,
                arc_half_rad,
                flip_interval_range,
                base_y,
                ..
            } => {
                // Straight ahead (-Z) is phase -PI/2; start somewhere in the front arc.
                st.phase_rad = -FRAC_PI_2 + self.rng.random_range(-0.5..=0.5) * arc_half_rad;
                st.orbit_dir = if self.rng.random_bool(0.5) { 1.0 } else { -1.0 };
                st.ang_speed = st.orbit_dir
                    * self
                        .rng
                        .random_range(angular_speed_range[0]..=angular_speed_range[1]);
                st.orbit_radius = (radius_range[0] + radius_range[1]) * 0.5;
                st.bob_phase = self.rng.random_range(0.0..TAU);
                st.reversal_timer = self
                    .rng
                    .random_range(flip_interval_range[0]..=flip_interval_range[1]);
                let pos = DVec3::new(
                    anchor.x + st.orbit_radius * st.phase_rad.cos(),
                    base_y,
                    anchor.z + st.orbit_radius * st.phase_rad.sin(),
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
                st.vel = if full_speed {
                    st.target_vel
                } else {
                    st.target_vel * 0.5
                };
                st.reversal_timer = self
                    .rng
                    .random_range(turn_interval_range[0]..=turn_interval_range[1]);
            }
        }
        if inherit_factor > 0.0 && self.last_dead_vel.length_squared() > 1e-9 {
            st.vel = self.last_dead_vel * inherit_factor;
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
        if self.custom_rules.is_none()
            && self.config.target_count_override.is_none()
            && !self.config.varied_target_sizes
            && self.config.distance_override_m.is_none()
        {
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
                ScenarioKind::Decisionshot => {
                    if self.decision_in_cue {
                        self.spawn_decisionshot_choices(rules);
                        return;
                    }
                    let streak_bonus = (self.stats.streak.min(10) as i64 - 1) * 10;
                    self.stats.score += rules.score_kill + streak_bonus;
                    self.record_kill_timing(hit_target_id, now_ns);
                    self.stats.kill_total += 1;
                    self.spawn_decisionshot_cue(rules);
                    return;
                }
                _ => {}
            }
        }

        let Some(idx) = self.targets.iter().position(|t| t.id == hit_target_id) else {
            return;
        };

        if matches!(rules.respawn, RespawnPolicy::Persistent)
            || matches!(rules.health_rule, HealthRule::PureTracking)
        {
            let hit_pts = if zone == HitZone::Head {
                self.targets[idx].head_flash_secs = HIT_FLASH_DURATION_SECS;
                (100.0 * rules.headshot_multiplier).round() as i64
            } else {
                self.targets[idx].hit_flash_secs = HIT_FLASH_DURATION_SECS;
                100
            };
            self.stats.score += hit_pts;
            self.evaluate_target_damaged_overrides(idx);
            return;
        }

        let dmg = if zone == HitZone::Head && rules.headshot_multiplier >= 1.5 {
            2_u32
        } else {
            1_u32
        };

        self.motion_states[idx].time_since_hit_secs = 0.0;
        self.motion_states[idx].hp_exact = (self.motion_states[idx].hp_exact - dmg as f64).max(0.0);
        let remaining_hp = self.motion_states[idx].hp_exact.ceil().max(0.0) as u32;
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
            self.evaluate_target_damaged_overrides(idx);
        } else {
            // Lethal hit -> kill + respawn (instant or delayed via PendingRespawn)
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
            self.last_dead_vel = self.motion_states[idx].vel;

            match rules.respawn {
                RespawnPolicy::OnDeath { delay_secs } if delay_secs > 1e-6 => {
                    self.schedule_delayed_respawn(idx, delay_secs);
                }
                _ => {
                    self.respawn_slot_with_flash(idx, Some(zone), Some(now_ns), rules);
                }
            }
        }
    }

    fn schedule_delayed_respawn(&mut self, idx: usize, delay_secs: f64) {
        let prev_center = self.targets[idx].center();
        let was_anchor = self.targets[idx].is_anchor;
        self.targets.remove(idx);
        let new_len = self.targets.len();
        for j in idx..new_len {
            self.motion_states[j] = self.motion_states[j + 1];
        }
        self.motion_states[new_len] = TargetMotionState::default();
        if let Some(slot) = self.pending_respawns.iter_mut().find(|p| !p.active) {
            *slot = PendingRespawn {
                active: true,
                remaining_secs: delay_secs,
                slot_idx: idx,
                was_anchor,
                prev_center,
            };
        }
    }

    fn process_pending_respawns(&mut self, effective_dt: f64, rules: ScenarioRules) {
        for slot_i in 0..MAX_SCENARIO_TARGETS {
            if !self.pending_respawns[slot_i].active {
                continue;
            }
            self.pending_respawns[slot_i].remaining_secs -= effective_dt;
            if self.pending_respawns[slot_i].remaining_secs <= 0.0 {
                let pending = self.pending_respawns[slot_i];
                self.pending_respawns[slot_i] = PendingRespawn::default();
                if self.targets.len() >= MAX_SCENARIO_TARGETS {
                    continue;
                }
                let (new_pos, new_anchor) = match rules.spawner {
                    SpawnerKind::AlternatingAnchor {
                        anchor,
                        min_dist,
                        max_dist,
                        bounds_x,
                        bounds_y,
                    } => {
                        if pending.was_anchor {
                            (
                                self.sample_ring_peripheral(
                                    anchor, min_dist, max_dist, bounds_x, bounds_y,
                                ),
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
                            None,
                            Some(pending.prev_center),
                        ),
                        false,
                    ),
                };
                let new_id = self.alloc_target_id();
                let lifetime = if self.config.kind == ScenarioKind::ReflexFlick {
                    Some(self.rng.random_range(0.35..=0.60))
                } else {
                    rules.lifetime.lifetime_secs
                };
                let mut new_target = TargetState {
                    id: new_id,
                    collider: Collider::Sphere {
                        center: new_pos,
                        radius: self.spawn_radius_for(new_pos, &rules),
                    },
                    is_anchor: new_anchor,
                    hit_flash_secs: 0.0,
                    archetype: rules.archetype,
                    head_flash_secs: 0.0,
                    hp: rules.max_hp,
                    max_hp: rules.max_hp,
                    yaw_rad: face_origin_yaw(new_pos, DEFAULT_EYE_ORIGIN),
                    remaining_lifetime_secs: lifetime,
                    mesh_tint: None,
                    color_role: None,
                };
                let idx = self.targets.len();
                self.init_motion_slot(idx, rules.motion, &mut new_target);
                self.apply_spawn_radius(&mut new_target, &rules);
                self.maybe_emit_audio_cue(&new_target);
                self.targets.push(new_target);
            }
        }
    }

    fn condition_matches(&self, cond: Condition, target_idx: usize) -> bool {
        let Some(target) = self.targets.get(target_idx) else {
            return false;
        };
        let dist = (target.center() - DEFAULT_EYE_ORIGIN).length();
        let hp_ratio = if target.max_hp > 0 {
            self.motion_states[target_idx].hp_exact / target.max_hp as f64
        } else {
            1.0
        };
        match cond {
            Condition::Always => true,
            Condition::HpBelowRatio(r) => hp_ratio <= r + 1e-9,
            Condition::DistanceBelow(d) => dist <= d + 1e-9,
            Condition::DistanceAbove(d) => dist >= d - 1e-9,
            Condition::ElapsedAboveSecs(t) => self.stats.elapsed_secs >= t - 1e-9,
        }
    }

    fn apply_override_to_target(&mut self, r_idx: usize, overrides: Overrides, target_idx: usize) {
        if target_idx >= self.targets.len() {
            return;
        }
        if r_idx < 64 {
            let bit = 1_u64 << r_idx;
            if (self.motion_states[target_idx].applied_overrides_mask & bit) != 0 {
                return;
            }
            self.motion_states[target_idx].applied_overrides_mask |= bit;
        }
        if let Some(spd) = overrides.horizontal_speed
            && spd.is_finite()
            && spd > 0.0
        {
            let prev_scale = self.motion_states[target_idx].speed_scale.max(1e-6);
            self.motion_states[target_idx].speed_scale = spd;
            self.motion_states[target_idx].vel.x *= spd / prev_scale;
        }
        if let Some(freq) = overrides.strafe_frequency
            && freq.is_finite()
            && freq > 0.0
        {
            let prev_freq = self.motion_states[target_idx].freq_scale.max(1e-6);
            self.motion_states[target_idx].freq_scale = freq;
            self.motion_states[target_idx].reversal_timer =
                (self.motion_states[target_idx].reversal_timer * (prev_freq / freq)).max(0.01);
        }
        if let Some(tint) = overrides.mesh_tint {
            self.targets[target_idx].mesh_tint = Some(tint);
        }
    }

    fn evaluate_target_damaged_overrides(&mut self, target_idx: usize) {
        for r_idx in 0..self.override_rules.len() {
            let rule = self.override_rules[r_idx].clone();
            if matches!(rule.trigger, Trigger::OnTargetDamaged)
                && self.condition_matches(rule.condition, target_idx)
            {
                self.apply_override_to_target(r_idx, rule.overrides, target_idx);
            }
        }
    }

    fn evaluate_tick_overrides(&mut self, effective_dt: f64) {
        for r_idx in 0..self.override_rules.len() {
            let rule = self.override_rules[r_idx].clone();
            match rule.trigger {
                Trigger::OnTargetDamaged => {}
                Trigger::OnTimer { interval_secs } => {
                    if interval_secs.is_finite() && interval_secs > 0.0 {
                        self.override_timer_accum[r_idx] += effective_dt;
                        if self.override_timer_accum[r_idx] >= interval_secs {
                            self.override_timer_accum[r_idx] %= interval_secs;
                            for idx in 0..self.targets.len() {
                                if self.condition_matches(rule.condition, idx) {
                                    self.apply_override_to_target(r_idx, rule.overrides, idx);
                                }
                            }
                        }
                    }
                }
                Trigger::OnDistance { max_distance_m } => {
                    for idx in 0..self.targets.len() {
                        let dist = (self.targets[idx].center() - DEFAULT_EYE_ORIGIN).length();
                        if dist <= max_distance_m + 1e-9
                            && self.condition_matches(rule.condition, idx)
                        {
                            self.apply_override_to_target(r_idx, rule.overrides, idx);
                        }
                    }
                }
            }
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
                // Either no spawn timestamp was recorded, or the wall-clock timestamp is
                // ahead of the current sample: fall back to elapsed scenario time.
                None | Some(_) => {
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
        let rules = self.active_rules();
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
                let pos = Self::grid_slot_pos(chosen);
                let radius = self.spawn_radius_for(pos, &rules);
                self.targets[idx] = TargetState {
                    id: new_id,
                    collider: Collider::Sphere {
                        center: pos,
                        radius,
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
                    let radius = self.spawn_radius_for(pos, &rules);
                    self.targets[0] = TargetState {
                        id: new_id,
                        collider: Collider::Sphere {
                            center: pos,
                            radius,
                        },
                        is_anchor: false,
                        hit_flash_secs: HIT_FLASH_DURATION_SECS,
                        ..TargetState::default()
                    };
                } else {
                    let radius = self.spawn_radius_for(FLICK_ANCHOR, &rules);
                    self.targets[0] = TargetState {
                        id: new_id,
                        collider: Collider::Sphere {
                            center: FLICK_ANCHOR,
                            radius,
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
                let radius = self.spawn_radius_for(new_pos, &rules);
                self.targets[0] = TargetState {
                    id: new_id,
                    collider: Collider::Sphere {
                        center: new_pos,
                        radius,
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
        let lifetime = if self.config.kind == ScenarioKind::ReflexFlick {
            Some(self.rng.random_range(0.35..=0.60))
        } else {
            rules.lifetime.lifetime_secs
        };
        let mut new_target = TargetState {
            id: new_id,
            collider: Collider::Sphere {
                center: new_pos,
                radius: self.spawn_radius_for(new_pos, &rules),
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
            remaining_lifetime_secs: lifetime,
            mesh_tint: None,
            color_role: None,
        };
        self.init_motion_slot(idx, rules.motion, &mut new_target);
        self.apply_spawn_radius(&mut new_target, &rules);
        self.motion_states[idx].spawn_ns = spawn_ns;
        self.maybe_emit_audio_cue(&new_target);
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
            SpawnerKind::Chain {
                min,
                max,
                step_range,
            } => {
                let clamp_box = |p: DVec3| p.clamp(min, max);
                let Some(prev) = prev_pos else {
                    let z = if (max.z - min.z).abs() > 1e-6 {
                        self.rng.random_range(min.z..=max.z)
                    } else {
                        (min.z + max.z) * 0.5
                    };
                    return clamp_box(DVec3::new((min.x + max.x) * 0.5, (min.y + max.y) * 0.5, z));
                };
                for _ in 0..24 {
                    let ang = self.rng.random_range(0.0..TAU);
                    let dist = self.rng.random_range(step_range[0]..=step_range[1]);
                    let dz = if (max.z - min.z).abs() > 1e-6 {
                        let max_dz = (dist * 0.45).min((max.z - min.z) * 0.5);
                        self.rng.random_range(-max_dz..=max_dz)
                    } else {
                        0.0
                    };
                    let xy_dist = (dist * dist - dz * dz).max(0.0).sqrt();
                    let cand = DVec3::new(
                        prev.x + xy_dist * ang.cos(),
                        prev.y + xy_dist * ang.sin(),
                        prev.z + dz,
                    );
                    if cand.cmpge(min).all() && cand.cmple(max).all() {
                        return cand;
                    }
                }
                // Near a wall: step back toward the middle of the box instead.
                let to_mid = ((min + max) * 0.5 - prev).normalize_or_zero();
                clamp_box(prev + to_mid * step_range[1])
            }
            SpawnerKind::FixedPoint { pos, .. } => pos,
            SpawnerKind::AlternatingAnchor { anchor, .. } => anchor,
            SpawnerKind::Grid {
                cols,
                rows,
                origin,
                step_x,
                step_y,
                z_range,
            } => {
                let cols = cols.max(1);
                let rows = rows.max(1);
                let total = cols * rows;
                let mut free_slots = Vec::with_capacity(total);
                let eps_sq = (step_x.abs().min(step_y.abs()) * 0.25).max(0.05).powi(2);
                for slot in 0..total {
                    let c = slot % cols;
                    let r = slot / cols;
                    let cand = DVec3::new(
                        origin.x + c as f64 * step_x,
                        origin.y + r as f64 * step_y,
                        origin.z,
                    );
                    let occupied = self.targets.iter().enumerate().any(|(idx, t)| {
                        let tc = t.center();
                        // When z_range is active, project X back onto origin.z to test slot occupancy.
                        let proj = if z_range.is_some() && tc.z.abs() > 1e-6 && origin.z.abs() > 1e-6 {
                            let scale = origin.z / tc.z;
                            DVec3::new(tc.x * scale, tc.y, origin.z)
                        } else {
                            tc
                        };
                        let _ = idx == exclude_idx.unwrap_or(usize::MAX);
                        (proj - cand).length_squared() < eps_sq
                    });
                    if !occupied {
                        free_slots.push(cand);
                    }
                }
                let base = if !free_slots.is_empty() {
                    let pick = self.rng.random_range(0..free_slots.len());
                    free_slots[pick]
                } else {
                    let slot = self.rng.random_range(0..total);
                    let c = slot % cols;
                    let r = slot / cols;
                    DVec3::new(
                        origin.x + c as f64 * step_x,
                        origin.y + r as f64 * step_y,
                        origin.z,
                    )
                };
                if let Some([z_lo, z_hi]) = z_range {
                    let (lo, hi) = if z_lo <= z_hi { (z_lo, z_hi) } else { (z_hi, z_lo) };
                    let z = if (hi - lo).abs() < 1e-9 {
                        lo
                    } else {
                        self.rng.random_range(lo..=hi)
                    };
                    let x_scale = if origin.z.abs() > 1e-6 {
                        z / origin.z
                    } else {
                        1.0
                    };
                    DVec3::new(base.x * x_scale, base.y, z)
                } else {
                    base
                }
            }
            SpawnerKind::Ring360 {
                center,
                radius_range,
                height_range,
            } => {
                let az = if self.config.kind == ScenarioKind::Turn180Flick {
                    let cur_yaw = self.prev_aim_dir.x.atan2(-self.prev_aim_dir.z);
                    cur_yaw
                        + std::f64::consts::PI
                        + self.rng.random_range(
                            -std::f64::consts::FRAC_PI_4..=std::f64::consts::FRAC_PI_4,
                        )
                } else if self.config.kind == ScenarioKind::WideSwingFlick {
                    let cur_yaw = self.prev_aim_dir.x.atan2(-self.prev_aim_dir.z);
                    let sign = if self.rng.random_bool(0.5) { 1.0 } else { -1.0 };
                    cur_yaw
                        + sign
                            * self
                                .rng
                                .random_range(40f64.to_radians()..=120f64.to_radians())
                } else {
                    self.rng.random_range(0.0..TAU)
                };
                let c = if matches!(
                    self.config.kind,
                    ScenarioKind::Turn180Flick | ScenarioKind::WideSwingFlick
                ) {
                    let eye = self.eye();
                    DVec3::new(eye.x, center.y, eye.z)
                } else {
                    center
                };
                let r = self.rng.random_range(radius_range[0]..=radius_range[1]);
                let y = self.rng.random_range(height_range[0]..=height_range[1]);
                DVec3::new(c.x + r * az.sin(), y, c.z - r * az.cos())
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
            let angle = self.rng.random_range(0.0..TAU);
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
        let depth_range = ScenarioKind::Microshot.arena_depth().depth_range_m;
        let has_depth_band = (depth_range[1] - depth_range[0]).abs() > 1e-6;
        for _ in 0..32 {
            let angle = self.rng.random_range(0.0..TAU);
            let r = self.rng.random_range(0.35..1.05);
            let z = if has_depth_band {
                self.rng.random_range(depth_range[0]..=depth_range[1])
            } else {
                MICROSHOT_CENTER.z
            };
            let candidate = DVec3::new(
                MICROSHOT_CENTER.x + r * angle.cos(),
                MICROSHOT_CENTER.y + r * angle.sin(),
                z,
            );
            if (candidate.x - prev_pos.x).hypot(candidate.y - prev_pos.y) >= 0.40 {
                return candidate;
            }
        }
        let offset_x = prev_pos.x - MICROSHOT_CENTER.x;
        let offset_y = prev_pos.y - MICROSHOT_CENTER.y;
        let len_xy = offset_x.hypot(offset_y);
        let (dx, dy) = if len_xy > 1e-6 {
            (-offset_x / len_xy, -offset_y / len_xy)
        } else {
            (1.0, 0.0)
        };
        let z = if has_depth_band {
            self.rng.random_range(depth_range[0]..=depth_range[1])
        } else {
            MICROSHOT_CENTER.z
        };
        DVec3::new(
            MICROSHOT_CENTER.x + dx * 0.75,
            MICROSHOT_CENTER.y + dy * 0.75,
            z,
        )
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

    fn advance_motion_and_lifetimes_with_rules(&mut self, effective_dt: f64, rules: ScenarioRules) {
        let fakeout_prob = self
            .override_rules
            .iter()
            .map(|r| r.fakeout_chance)
            .fold(0.0_f64, f64::max)
            .clamp(0.0, 1.0);
        let target_len = self.targets.len().min(MAX_SCENARIO_TARGETS);

        for idx in 0..target_len {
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
                    let scaled_target = DVec3::new(
                        st.target_vel.x * st.speed_scale,
                        st.target_vel.y,
                        st.target_vel.z,
                    );
                    st.vel = st.vel.lerp(scaled_target, blend);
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
                        let mut next_iv =
                            self.rng.random_range(interval_range[0]..=interval_range[1])
                                / st.freq_scale.max(0.1);
                        if fakeout_prob > 0.0 && self.rng.random_bool(fakeout_prob) {
                            next_iv *= 0.35;
                        }
                        st.reversal_timer = next_iv;
                    }
                }
                MotionProfile::SourceStrafe {
                    speed_range,
                    interval_range,
                    accelerate,
                    friction,
                    stop_speed,
                    is_3d,
                    bounds_min,
                    bounds_max,
                } => {
                    let wish_dir = st.target_vel.normalize_or_zero();
                    let wish_speed = st.target_vel.length() * st.speed_scale;
                    pm_friction(&mut st.vel, friction, stop_speed, effective_dt);
                    pm_accelerate(&mut st.vel, wish_dir, wish_speed, accelerate, effective_dt);
                    center += st.vel * effective_dt;

                    for axis in 0..3 {
                        if center[axis] <= bounds_min[axis] {
                            center[axis] = bounds_min[axis];
                            st.vel[axis] = st.vel[axis].abs();
                            st.target_vel[axis] = st.target_vel[axis].abs();
                        } else if center[axis] >= bounds_max[axis] {
                            center[axis] = bounds_max[axis];
                            st.vel[axis] = -st.vel[axis].abs();
                            st.target_vel[axis] = -st.target_vel[axis].abs();
                        }
                    }

                    st.reversal_timer -= effective_dt;
                    if st.reversal_timer <= 0.0 {
                        let spd = self.rng.random_range(speed_range[0]..=speed_range[1]);
                        if is_3d {
                            st.waypoint = sample_random_waypoint(
                                &mut self.rng,
                                center,
                                bounds_min,
                                bounds_max,
                            );
                            st.target_vel = (st.waypoint - center).normalize_or_zero() * spd;
                        } else {
                            let new_sign = -st.target_vel.x.signum();
                            let sign = if new_sign == 0.0 { 1.0 } else { new_sign };
                            st.target_vel = DVec3::new(sign * spd, 0.0, 0.0);
                        }
                        let mut next_iv =
                            self.rng.random_range(interval_range[0]..=interval_range[1])
                                / st.freq_scale.max(0.1);
                        if fakeout_prob > 0.0 && self.rng.random_bool(fakeout_prob) {
                            next_iv *= 0.35;
                        }
                        st.reversal_timer = next_iv;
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
                    st.phase_rad = (st.phase_rad + omega * effective_dt).rem_euclid(TAU);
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
                MotionProfile::Glider {
                    cruise_range,
                    boost_speed,
                    boost_interval_range,
                    gravity,
                    hover_y,
                    bounds_min,
                    bounds_max,
                } => {
                    st.bob_phase = (st.bob_phase + 2.1 * effective_dt).rem_euclid(TAU);
                    st.reversal_timer -= effective_dt;
                    if st.reversal_timer <= 0.0 {
                        // Burst: new waypoint, biased upward, launched at boost speed.
                        st.waypoint =
                            sample_random_waypoint(&mut self.rng, center, bounds_min, bounds_max);
                        let mut dir = (st.waypoint - center).normalize_or_zero();
                        dir.y = dir.y.max(0.0) + self.rng.random_range(0.35..=0.9);
                        st.vel = dir.normalize_or_zero() * boost_speed;
                        st.cruise_speed = self.rng.random_range(cruise_range[0]..=cruise_range[1]);
                        st.reversal_timer = self
                            .rng
                            .random_range(boost_interval_range[0]..=boost_interval_range[1]);
                    } else if (st.waypoint - center).length() <= 0.6 {
                        st.waypoint =
                            sample_random_waypoint(&mut self.rng, center, bounds_min, bounds_max);
                        st.cruise_speed = self.rng.random_range(cruise_range[0]..=cruise_range[1]);
                    }
                    if !(cruise_range[0]..=cruise_range[1]).contains(&st.cruise_speed) {
                        st.cruise_speed = self.rng.random_range(cruise_range[0]..=cruise_range[1]);
                    }
                    let cruise = st.cruise_speed;
                    let desired = (st.waypoint - center).normalize_or_zero() * cruise;
                    st.target_vel = desired;
                    // Floaty horizontal steering.
                    let alpha = (1.6 * effective_dt).clamp(0.0, 1.0);
                    st.vel.x += (desired.x - st.vel.x) * alpha;
                    st.vel.z += (desired.z - st.vel.z) * alpha;
                    // Soft gravity, lift below the hover height, gentle bob.
                    let lift = if center.y < hover_y {
                        gravity * (1.0 + (hover_y - center.y))
                    } else {
                        0.0
                    };
                    st.vel.y += (lift - gravity + 0.9 * st.bob_phase.sin()) * effective_dt;
                    // Drag bleeds burst speed back toward cruise.
                    let speed = st.vel.length();
                    if speed > cruise {
                        st.vel *= (-1.8 * effective_dt).exp();
                    }
                    st.vel.y *= (-0.6 * effective_dt).exp();
                    center += st.vel * effective_dt;
                    bounce_in_box(&mut center, &mut st.vel, bounds_min, bounds_max);
                }
                MotionProfile::Chaos {
                    speed_range,
                    flip_interval_range,
                    dash_chance,
                    dash_speed,
                    snap_rate,
                    bounds_min,
                    bounds_max,
                } => {
                    st.reversal_timer -= effective_dt;
                    if st.reversal_timer <= 0.0 {
                        let dashing = self.rng.random_bool(dash_chance.clamp(0.0, 1.0));
                        let spd = if dashing {
                            dash_speed
                        } else {
                            self.rng.random_range(speed_range[0]..=speed_range[1])
                        };
                        st.target_vel = chaos_direction(&mut self.rng) * spd;
                        let interval = self
                            .rng
                            .random_range(flip_interval_range[0]..=flip_interval_range[1]);
                        // Dashes are short so the target can't leave the play box.
                        st.reversal_timer = if dashing { interval * 0.6 } else { interval };
                    }
                    let alpha = (snap_rate * effective_dt).clamp(0.0, 1.0);
                    st.vel = st.vel.lerp(st.target_vel, alpha);
                    center += st.vel * effective_dt;
                    let before = st.vel;
                    bounce_in_box(&mut center, &mut st.vel, bounds_min, bounds_max);
                    if before != st.vel {
                        // Keep the commanded direction in sync with the bounce.
                        for axis in 0..3 {
                            if before[axis].signum() != st.vel[axis].signum() {
                                st.target_vel[axis] = -st.target_vel[axis];
                            }
                        }
                    }
                }
                MotionProfile::Whirl {
                    anchor,
                    radius_range,
                    angular_speed_range,
                    arc_half_rad,
                    flip_interval_range,
                    bob_amp,
                    base_y,
                } => {
                    st.reversal_timer -= effective_dt;
                    if st.reversal_timer <= 0.0 {
                        let mag = self
                            .rng
                            .random_range(angular_speed_range[0]..=angular_speed_range[1]);
                        // 55% chance to reverse, otherwise just change speed.
                        if self.rng.random_bool(0.55) {
                            st.orbit_dir = -st.orbit_dir;
                        }
                        st.ang_speed = st.orbit_dir * mag;
                        st.reversal_timer = self
                            .rng
                            .random_range(flip_interval_range[0]..=flip_interval_range[1]);
                    }
                    st.phase_rad += st.ang_speed * effective_dt;
                    if arc_half_rad >= std::f64::consts::PI - 1e-6 {
                        st.phase_rad = (st.phase_rad + std::f64::consts::PI).rem_euclid(TAU)
                            - std::f64::consts::PI;
                    } else {
                        let lo = -FRAC_PI_2 - arc_half_rad;
                        let hi = -FRAC_PI_2 + arc_half_rad;
                        if st.phase_rad < lo {
                            st.phase_rad = lo;
                            st.orbit_dir = 1.0;
                            st.ang_speed = st.ang_speed.abs();
                        } else if st.phase_rad > hi {
                            st.phase_rad = hi;
                            st.orbit_dir = -1.0;
                            st.ang_speed = -st.ang_speed.abs();
                        }
                    }
                    st.bob_phase = (st.bob_phase + 1.7 * effective_dt).rem_euclid(TAU);
                    let mid_r = (radius_range[0] + radius_range[1]) * 0.5;
                    let half_r = (radius_range[1] - radius_range[0]) * 0.5;
                    st.orbit_radius = mid_r + half_r * (0.6 * st.bob_phase).sin();
                    let new_center = DVec3::new(
                        anchor.x + st.orbit_radius * st.phase_rad.cos(),
                        (base_y + bob_amp * st.bob_phase.sin()).max(0.4),
                        anchor.z + st.orbit_radius * st.phase_rad.sin(),
                    );
                    if effective_dt > 0.0 {
                        st.vel = (new_center - center) / effective_dt;
                    }
                    center = new_center;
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

            // Health paradigm updates (Pokeball regen & ReflexTimedDecay)
            let mut decayed_to_zero = false;
            match rules.health_rule {
                HealthRule::Pokeball {
                    regen_per_sec,
                    regen_delay_secs,
                } => {
                    let st = &mut self.motion_states[idx];
                    st.time_since_hit_secs += effective_dt;
                    if st.time_since_hit_secs >= regen_delay_secs
                        && st.hp_exact < rules.max_hp as f64
                    {
                        st.hp_exact =
                            (st.hp_exact + regen_per_sec * effective_dt).min(rules.max_hp as f64);
                        self.targets[idx].hp = st.hp_exact.ceil().max(1.0) as u32;
                    }
                }
                HealthRule::ReflexTimedDecay { decay_per_sec } => {
                    let st = &mut self.motion_states[idx];
                    st.hp_exact = (st.hp_exact - decay_per_sec * effective_dt).max(0.0);
                    self.targets[idx].hp = st.hp_exact.ceil().max(0.0) as u32;
                    if st.hp_exact <= 0.0 {
                        decayed_to_zero = true;
                    }
                }
                HealthRule::StaticClicking | HealthRule::PureTracking => {}
            }

            // Check LifeTimeDespawn (or Decisionshot cue timer)
            let mut expired = decayed_to_zero;
            if let Some(rem) = self.targets[idx].remaining_lifetime_secs.as_mut() {
                *rem -= effective_dt;
                if *rem <= 0.0 {
                    expired = true;
                }
            }
            if expired {
                if self.config.kind == ScenarioKind::Decisionshot && self.decision_in_cue {
                    self.spawn_decisionshot_choices(rules);
                    return;
                }
                self.stats.despawns += 1;
                self.stats.score -= rules.lifetime.despawn_penalty;
                self.stats.streak = 0;
                self.respawn_slot_with_flash(idx, None, None, rules);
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

fn push_bounded<T>(buf: &mut VecDeque<T>, val: T, cap: usize) {
    if buf.len() >= cap {
        buf.pop_front();
    }
    buf.push_back(val);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BatteryPhase {
    Washout,
    PhaseAMicroClick,
    PhaseBWideSwitch,
    PhaseCReactiveStrafe,
    InterProbeReset,
}

impl BatteryPhase {
    pub fn duration_secs(self) -> f64 {
        match self {
            Self::Washout => 0.0,
            Self::PhaseAMicroClick => 6.0,
            Self::PhaseBWideSwitch => 6.0,
            Self::PhaseCReactiveStrafe => 6.0,
            Self::InterProbeReset => 2.5,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WashoutGate {
    pub required_clicks: u32,
    pub required_secs: f64,
    pub clicks_discarded: u32,
    pub elapsed_secs: f64,
}

impl WashoutGate {
    pub fn for_step_ratio(step_ratio: f64) -> Self {
        let pct = if step_ratio.is_finite() {
            step_ratio.abs() * 100.0
        } else {
            0.0
        };
        if pct <= 1e-6 {
            return Self {
                required_clicks: 0,
                required_secs: 0.0,
                clicks_discarded: 0,
                elapsed_secs: 0.0,
            };
        }
        if pct <= 15.0 {
            let t = (pct / 15.0).clamp(0.0, 1.0);
            Self {
                required_clicks: (4.0 + 2.0 * t).round() as u32,
                required_secs: 3.5 + 1.5 * t,
                clicks_discarded: 0,
                elapsed_secs: 0.0,
            }
        } else {
            let t = ((pct - 15.0) / 20.0).clamp(0.0, 1.0);
            Self {
                required_clicks: (8.0 + 4.0 * t).round() as u32,
                required_secs: 6.0 + 2.0 * t,
                clicks_discarded: 0,
                elapsed_secs: 0.0,
            }
        }
    }

    pub fn record_click(&mut self) {
        self.clicks_discarded = self.clicks_discarded.saturating_add(1);
    }

    pub fn advance(&mut self, dt_secs: f64) {
        if dt_secs.is_finite() && dt_secs > 0.0 {
            self.elapsed_secs += dt_secs;
        }
    }

    pub fn is_complete(&self) -> bool {
        self.clicks_discarded >= self.required_clicks && self.elapsed_secs >= self.required_secs
    }

    pub fn is_sample_discarded(&self) -> bool {
        !self.is_complete()
    }
}

#[derive(Debug, Clone)]
pub struct CalibrationBattery {
    seed: u64,
    phase: BatteryPhase,
    next_after_reset: Option<BatteryPhase>,
    phase_elapsed_secs: f64,
    active_probe_elapsed_secs: f64,
    washout: WashoutGate,
    engine: ScenarioEngine,
    complete: bool,
}

impl CalibrationBattery {
    pub const ACTIVE_PROBE_DURATION_SECS: f64 = 18.0;

    pub fn new(step_ratio: f64, seed: u64) -> Self {
        let washout = WashoutGate::for_step_ratio(step_ratio);
        let start_phase = if washout.is_complete() {
            BatteryPhase::PhaseAMicroClick
        } else {
            BatteryPhase::Washout
        };
        let mut battery = Self {
            seed,
            phase: start_phase,
            next_after_reset: None,
            phase_elapsed_secs: 0.0,
            active_probe_elapsed_secs: 0.0,
            washout,
            engine: ScenarioEngine::new(ScenarioConfig {
                kind: ScenarioKind::Microshot,
                duration_secs: 6.0,
                seed,
                ..ScenarioConfig::default()
            }),
            complete: false,
        };
        battery.configure_engine_for_phase(start_phase);
        battery
    }

    pub fn phase(&self) -> BatteryPhase {
        self.phase
    }

    pub fn washout(&self) -> &WashoutGate {
        &self.washout
    }

    pub fn phase_elapsed_secs(&self) -> f64 {
        self.phase_elapsed_secs
    }

    pub fn active_probe_elapsed_secs(&self) -> f64 {
        self.active_probe_elapsed_secs
    }

    pub fn is_complete(&self) -> bool {
        self.complete
    }

    pub fn targets(&self) -> &[TargetState] {
        self.engine.targets()
    }

    pub fn stats(&self) -> &SessionStats {
        self.engine.stats()
    }

    pub fn scorecard(&self) -> ScorecardMetrics {
        self.engine.scorecard()
    }

    pub fn kinematic_insights(&self) -> &KinematicInsights {
        self.engine.kinematic_insights()
    }

    fn rules_for_phase(phase: BatteryPhase) -> ScenarioRules {
        match phase {
            BatteryPhase::Washout | BatteryPhase::InterProbeReset => ScenarioRules {
                archetype: BotArchetype::Sphere,
                spawner: SpawnerKind::FixedPoint {
                    pos: DVec3::new(0.0, 1.6, -15.0),
                    radius: 0.14,
                },
                respawn: RespawnPolicy::Persistent,
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::Static,
                health_rule: HealthRule::StaticClicking,
                auto_fire: false,
                target_count: 0,
                target_radius: 0.14,
                max_hp: 1,
                score_hit: 0,
                score_kill: 0,
                score_miss: 0,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
            },
            BatteryPhase::PhaseAMicroClick => {
                let d = 15.0_f64;
                let min_x = d * 6.0_f64.to_radians().tan();
                let max_x = d * 18.0_f64.to_radians().tan();
                ScenarioRules {
                    archetype: BotArchetype::Sphere,
                    spawner: SpawnerKind::AlternatingAnchor {
                        anchor: DVec3::new(0.0, 1.6, -d),
                        min_dist: min_x,
                        max_dist: max_x,
                        bounds_x: [-max_x, max_x],
                        bounds_y: [1.6 - max_x * 0.5, 1.6 + max_x * 0.5],
                    },
                    respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                    lifetime: LifetimePolicy {
                        lifetime_secs: None,
                        despawn_penalty: 0,
                    },
                    motion: MotionProfile::Static,
                    health_rule: HealthRule::StaticClicking,
                    auto_fire: false,
                    target_count: 1,
                    target_radius: 0.14,
                    max_hp: 1,
                    score_hit: 0,
                    score_kill: 100,
                    score_miss: 25,
                    headshot_multiplier: 1.0,
                    player_movement: false,
                    moving_inaccuracy_deg: 0.0,
                    cover_boxes: &[],
                    angular_diameter_deg: None,
                }
            }
            BatteryPhase::PhaseBWideSwitch => {
                let d = 14.0_f64;
                let min_x = d * 90.0_f64.min(75.0).to_radians().tan();
                ScenarioRules {
                    archetype: BotArchetype::Sphere,
                    spawner: SpawnerKind::Ring360 {
                        center: DEFAULT_EYE_ORIGIN,
                        radius_range: [d, d],
                        height_range: [1.2, 2.0],
                    },
                    respawn: RespawnPolicy::OnDeath { delay_secs: 0.0 },
                    lifetime: LifetimePolicy {
                        lifetime_secs: None,
                        despawn_penalty: 0,
                    },
                    motion: MotionProfile::Static,
                    health_rule: HealthRule::StaticClicking,
                    auto_fire: false,
                    target_count: 2.max((min_x * 0.0) as usize + 2),
                    target_radius: 0.45,
                    max_hp: 1,
                    score_hit: 0,
                    score_kill: 120,
                    score_miss: 25,
                    headshot_multiplier: 1.0,
                    player_movement: false,
                    moving_inaccuracy_deg: 0.0,
                    cover_boxes: &[],
                    angular_diameter_deg: None,
                }
            }
            BatteryPhase::PhaseCReactiveStrafe => ScenarioRules {
                archetype: BotArchetype::Pill {
                    radius: 0.30,
                    height: 1.75,
                },
                spawner: SpawnerKind::FixedPoint {
                    pos: DVec3::new(0.0, 1.6, -9.0),
                    radius: 0.30,
                },
                respawn: RespawnPolicy::Persistent,
                lifetime: LifetimePolicy {
                    lifetime_secs: None,
                    despawn_penalty: 0,
                },
                motion: MotionProfile::SourceStrafe {
                    speed_range: [7.0, 7.0],
                    interval_range: [0.25, 0.70],
                    accelerate: 90.0 / 7.0,
                    friction: 6.0,
                    stop_speed: 1.5,
                    is_3d: false,
                    bounds_min: DVec3::new(-4.5, 1.3, -9.0),
                    bounds_max: DVec3::new(4.5, 1.9, -9.0),
                },
                health_rule: HealthRule::PureTracking,
                auto_fire: false,
                target_count: 1,
                target_radius: 0.30,
                max_hp: 1,
                score_hit: 1000,
                score_kill: 0,
                score_miss: 200,
                headshot_multiplier: 1.0,
                player_movement: false,
                moving_inaccuracy_deg: 0.0,
                cover_boxes: &[],
                angular_diameter_deg: None,
            },
        }
    }

    fn configure_engine_for_phase(&mut self, phase: BatteryPhase) {
        let kind = match phase {
            BatteryPhase::PhaseAMicroClick => ScenarioKind::Microshot,
            BatteryPhase::PhaseBWideSwitch => ScenarioKind::WideWall,
            BatteryPhase::PhaseCReactiveStrafe => ScenarioKind::CloseFastStrafes,
            BatteryPhase::Washout | BatteryPhase::InterProbeReset => ScenarioKind::Microshot,
        };
        let mut eng = ScenarioEngine::new(ScenarioConfig {
            kind,
            duration_secs: phase.duration_secs().max(6.0),
            seed: self.seed.wrapping_add(phase as u64 + 1),
            ..ScenarioConfig::default()
        });
        let rules = Self::rules_for_phase(phase);
        eng.custom_rules = Some(rules);
        eng.spawn_initial_targets();
        if phase == BatteryPhase::PhaseBWideSwitch {
            // Position wide-switch targets at +/-90..120 deg at D=14m, r=0.45m
            let az_a = 105.0_f64.to_radians();
            let az_b = -105.0_f64.to_radians();
            for (t, az) in eng.targets.iter_mut().zip([az_a, az_b]) {
                let p = DVec3::new(14.0 * az.sin(), 1.6, -14.0 * az.cos());
                t.collider = Collider::Sphere {
                    center: p,
                    radius: 0.45,
                };
                t.yaw_rad = face_origin_yaw(p, DEFAULT_EYE_ORIGIN);
            }
        }
        self.engine = eng;
        self.phase_elapsed_secs = 0.0;
    }

    pub fn tick(&mut self, dt_secs: f64) {
        if self.complete || !dt_secs.is_finite() || dt_secs <= 0.0 {
            return;
        }
        match self.phase {
            BatteryPhase::Washout => {
                self.washout.advance(dt_secs);
                if self.washout.is_complete() {
                    self.phase = BatteryPhase::PhaseAMicroClick;
                    self.configure_engine_for_phase(BatteryPhase::PhaseAMicroClick);
                }
            }
            BatteryPhase::InterProbeReset => {
                self.phase_elapsed_secs += dt_secs;
                if self.phase_elapsed_secs >= BatteryPhase::InterProbeReset.duration_secs() {
                    if let Some(next) = self.next_after_reset.take() {
                        self.phase = next;
                        self.configure_engine_for_phase(next);
                    } else {
                        self.complete = true;
                    }
                }
            }
            BatteryPhase::PhaseAMicroClick
            | BatteryPhase::PhaseBWideSwitch
            | BatteryPhase::PhaseCReactiveStrafe => {
                let dur = self.phase.duration_secs();
                let step = dt_secs.min((dur - self.phase_elapsed_secs).max(0.0));
                self.phase_elapsed_secs += step;
                self.active_probe_elapsed_secs += step;
                self.engine.tick(step);
                if self.phase_elapsed_secs >= dur - 1e-9 {
                    match self.phase {
                        BatteryPhase::PhaseAMicroClick => {
                            self.phase = BatteryPhase::InterProbeReset;
                            self.next_after_reset = Some(BatteryPhase::PhaseBWideSwitch);
                            self.configure_engine_for_phase(BatteryPhase::InterProbeReset);
                        }
                        BatteryPhase::PhaseBWideSwitch => {
                            self.phase = BatteryPhase::InterProbeReset;
                            self.next_after_reset = Some(BatteryPhase::PhaseCReactiveStrafe);
                            self.configure_engine_for_phase(BatteryPhase::InterProbeReset);
                        }
                        BatteryPhase::PhaseCReactiveStrafe => {
                            self.complete = true;
                        }
                        _ => {}
                    }
                }
            }
        }
    }

    pub fn handle_shot(&mut self, ray: &Ray, now_ns: u64) -> ShotOutcome {
        if self.complete || self.phase == BatteryPhase::InterProbeReset {
            return ShotOutcome::Ignored;
        }
        if self.phase == BatteryPhase::Washout {
            self.washout.record_click();
            if self.washout.is_complete() {
                self.phase = BatteryPhase::PhaseAMicroClick;
                self.configure_engine_for_phase(BatteryPhase::PhaseAMicroClick);
            }
            return ShotOutcome::Ignored;
        }
        self.engine.handle_shot(ray, now_ns)
    }

    pub fn handle_tracking_sample(&mut self, ray: &Ray, dt_secs: f64, firing: bool) {
        if self.complete || self.phase != BatteryPhase::PhaseCReactiveStrafe {
            return;
        }
        self.engine.handle_tracking_sample(ray, dt_secs, firing);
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

/// Random direction for chaos tracking: mostly horizontal, some vertical, a little depth.
fn chaos_direction(rng: &mut SmallRng) -> DVec3 {
    let x: f64 = if rng.random_bool(0.5) { 1.0 } else { -1.0 } * rng.random_range(0.55..=1.0);
    let y: f64 = rng.random_range(-0.7..=0.7);
    let z: f64 = rng.random_range(-0.35..=0.35);
    DVec3::new(x, y, z).normalize_or_zero()
}

/// Clamp `center` inside the box and reflect the velocity on any wall it touched.
fn bounce_in_box(center: &mut DVec3, vel: &mut DVec3, bounds_min: DVec3, bounds_max: DVec3) {
    for axis in 0..3 {
        if center[axis] <= bounds_min[axis] {
            center[axis] = bounds_min[axis];
            vel[axis] = vel[axis].abs();
        } else if center[axis] >= bounds_max[axis] {
            center[axis] = bounds_max[axis];
            vel[axis] = -vel[axis].abs();
        }
    }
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

    #[test]
    fn every_scenario_has_a_map_theme_and_the_four_themes_differ() {
        let themes = [
            MapTheme::STILL,
            MapTheme::PEEK,
            MapTheme::OPEN,
            MapTheme::AIR,
        ];
        for kind in ScenarioKind::ALL {
            assert!(themes.contains(&kind.map_theme()), "{kind:?}");
        }
        for (i, a) in themes.iter().enumerate() {
            for b in &themes[i + 1..] {
                assert_ne!(a, b);
            }
        }
        assert_eq!(ScenarioKind::Skyglider.map_theme(), MapTheme::AIR);
        assert_eq!(ScenarioKind::Cs2AngleHold.map_theme(), MapTheme::PEEK);
        assert_eq!(ScenarioKind::Turn180Flick.map_theme(), MapTheme::OPEN);
        assert_eq!(ScenarioKind::Gridshot.map_theme(), MapTheme::STILL);
    }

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

    // ---- Fun pack scenarios (Skyglider, Chaos Track, Pinpoint Chain, Close Orbit) ----

    fn run_track(kind: ScenarioKind, secs: f64, seed: u64) -> Vec<(DVec3, DVec3)> {
        let mut eng = ScenarioEngine::new(ScenarioConfig {
            kind,
            duration_secs: secs + 5.0,
            seed,
            ..ScenarioConfig::default()
        });
        let dt = 1.0 / 240.0;
        let mut out = Vec::new();
        for _ in 0..(secs / dt) as usize {
            eng.tick(dt);
            let t = &eng.targets()[0];
            let (c, _) = sphere_center_and_radius(t.collider);
            out.push((c, eng.motion_states[0].vel));
        }
        out
    }

    #[test]
    fn fun_pack_kinds_round_trip_and_are_listed() {
        for kind in ScenarioKind::FUN_PACK {
            assert!(ScenarioKind::ALL.contains(&kind));
            assert_eq!(kind.as_str().parse::<ScenarioKind>().unwrap(), kind);
            assert!(!kind.summary().is_empty());
            let r = kind.rules();
            assert!(r.target_radius > 0.0 && r.target_count == 1);
        }
        assert!(ScenarioKind::Skyglider.is_tracking());
        assert!(ScenarioKind::ChaosTrack.is_tracking());
        assert!(ScenarioKind::CloseOrbit.is_tracking());
        assert!(!ScenarioKind::PinpointChain.is_tracking());
        assert_eq!(
            "glider".parse::<ScenarioKind>().unwrap(),
            ScenarioKind::Skyglider
        );
    }

    #[test]
    fn recoil_pack_forces_its_weapon_and_spray_target_soaks_a_burst() {
        use crate::weapon::WeaponKind;
        for kind in ScenarioKind::RECOIL_PACK {
            assert!(ScenarioKind::ALL.contains(&kind));
            assert_eq!(kind.as_str().parse::<ScenarioKind>().unwrap(), kind);
            assert!(!kind.is_tracking());
            assert!(kind.forced_weapon().is_some());
        }
        assert_eq!(
            ScenarioKind::SprayControl.forced_weapon(),
            Some(WeaponKind::TacticalRifle)
        );
        assert_eq!(
            ScenarioKind::HandCannon.forced_weapon(),
            Some(WeaponKind::Revolver)
        );
        assert_eq!(ScenarioKind::Gridshot.forced_weapon(), None);

        // Spray Control's target takes a whole burst (max_hp hits) to go down.
        let hp = ScenarioKind::SprayControl.rules().max_hp as u64;
        let origin = DVec3::new(0.0, 1.6, 0.0);
        let mut eng = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::SprayControl,
            duration_secs: 60.0,
            seed: 5,
            ..ScenarioConfig::default()
        });
        eng.tick(1.0 / 240.0);
        let mut now = 1_000_000;
        for i in 0..hp {
            let ray = ray_at_target(origin, &eng.targets()[0]);
            now += 100_000_000;
            assert!(matches!(
                eng.handle_shot(&ray, now),
                ShotOutcome::Hit { .. }
            ));
            let expect = if i + 1 < hp { 0 } else { 1 };
            assert_eq!(eng.stats().kill_total, expect, "after {} hits", i + 1);
            eng.tick(1.0 / 240.0);
        }
    }

    #[test]
    fn skyglider_stays_in_box_floats_and_bursts_upward() {
        let MotionProfile::Glider {
            bounds_min,
            bounds_max,
            boost_speed,
            ..
        } = ScenarioKind::Skyglider.rules().motion
        else {
            panic!("skyglider must use Glider motion");
        };
        for seed in [1, 7, 99] {
            let samples = run_track(ScenarioKind::Skyglider, 30.0, seed);
            let mut max_up = 0.0_f64;
            let mut min_y = f64::INFINITY;
            let mut max_y = f64::NEG_INFINITY;
            for (c, v) in &samples {
                assert!(c.is_finite() && v.is_finite());
                for a in 0..3 {
                    assert!(c[a] >= bounds_min[a] - 1e-9 && c[a] <= bounds_max[a] + 1e-9);
                }
                max_up = max_up.max(v.y);
                min_y = min_y.min(c.y);
                max_y = max_y.max(c.y);
            }
            // Bursts happen and are mostly upward.
            assert!(
                max_up > boost_speed * 0.3,
                "seed {seed}: no upward burst ({max_up})"
            );
            // It actually travels vertically (a flier, not a strafer).
            assert!(
                max_y - min_y > 1.5,
                "seed {seed}: vertical span {}",
                max_y - min_y
            );
        }
    }

    #[test]
    fn chaos_track_changes_direction_often_and_dashes() {
        let MotionProfile::Chaos {
            bounds_min,
            bounds_max,
            speed_range,
            ..
        } = ScenarioKind::ChaosTrack.rules().motion
        else {
            panic!("chaos track must use Chaos motion");
        };
        let samples = run_track(ScenarioKind::ChaosTrack, 30.0, 5);
        let mut flips = 0;
        let mut top_speed = 0.0_f64;
        for w in samples.windows(2) {
            let (_, v0) = w[0];
            let (c1, v1) = w[1];
            for a in 0..3 {
                assert!(c1[a] >= bounds_min[a] - 1e-9 && c1[a] <= bounds_max[a] + 1e-9);
            }
            if v0.x.signum() != v1.x.signum() {
                flips += 1;
            }
            top_speed = top_speed.max(v1.length());
        }
        // Flip interval is 0.10..0.45 s, so far more reversals than a normal strafer.
        assert!(flips >= 40, "only {flips} horizontal reversals in 30 s");
        assert!(top_speed > speed_range[1], "never dashed (top {top_speed})");
    }

    #[test]
    fn pinpoint_chain_spawns_next_target_close_to_last_kill() {
        let SpawnerKind::Chain {
            min,
            max,
            step_range,
        } = ScenarioKind::PinpointChain.rules().spawner
        else {
            panic!("pinpoint chain must use Chain spawner");
        };
        let origin = DVec3::new(0.0, 1.6, 0.0);
        let mut eng = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::PinpointChain,
            duration_secs: 60.0,
            seed: 11,
            ..ScenarioConfig::default()
        });
        eng.tick(1.0 / 240.0);
        let mut prev = eng.targets()[0].center();
        let mut now = 1_000_000;
        for _ in 0..60 {
            let ray = ray_at_target(origin, &eng.targets()[0]);
            now += 50_000_000;
            let out = eng.handle_shot(&ray, now);
            assert!(matches!(out, ShotOutcome::Hit { .. }), "{out:?}");
            eng.tick(1.0 / 240.0);
            let next = eng.targets()[0].center();
            let d = (next - prev).length();
            assert!(next.cmpge(min - DVec3::splat(1e-9)).all());
            assert!(next.cmple(max + DVec3::splat(1e-9)).all());
            assert!(d > 1e-6, "target did not move");
            assert!(d <= step_range[1] + 1e-6, "step {d} too far");
            prev = next;
        }
        assert!(ScenarioKind::PinpointChain.rules().target_radius < 0.1);
    }

    #[test]
    fn close_orbit_stays_in_front_arc_at_close_range() {
        let MotionProfile::Whirl {
            anchor,
            radius_range,
            arc_half_rad,
            ..
        } = ScenarioKind::CloseOrbit.rules().motion
        else {
            panic!("close orbit must use Whirl motion");
        };
        let samples = run_track(ScenarioKind::CloseOrbit, 30.0, 3);
        let mut reversals = 0;
        let mut last_sign = 0.0;
        for (c, v) in samples.iter().skip(1) {
            let flat = DVec3::new(c.x - anchor.x, 0.0, c.z - anchor.z);
            let r = flat.length();
            assert!(
                r >= radius_range[0] - 1e-6 && r <= radius_range[1] + 1e-6,
                "r={r}"
            );
            // Angle from straight ahead (-Z).
            let off = flat.x.atan2(-flat.z).abs();
            assert!(off <= arc_half_rad + 1e-6, "left front arc: {off}");
            let s = v.x.signum();
            if last_sign != 0.0 && s != last_sign {
                reversals += 1;
            }
            last_sign = s;
        }
        assert!(reversals >= 5, "only {reversals} reversals");
    }

    #[test]
    fn deterministic_seed_and_reset_all_modes() {
        let origin = DVec3::new(0.0, 1.6, 0.0);
        for kind in ScenarioKind::ALL {
            let cfg_a = ScenarioConfig {
                kind,
                duration_secs: 30.0,
                seed: 777,
                ..ScenarioConfig::default()
            };
            let cfg_b = ScenarioConfig {
                kind,
                duration_secs: 30.0,
                seed: 777,
                ..ScenarioConfig::default()
            };
            let cfg_other = ScenarioConfig {
                kind,
                duration_secs: 30.0,
                seed: 778,
                ..ScenarioConfig::default()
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
                let ray_a = eng_a
                    .targets()
                    .first()
                    .map(|t| ray_at_target(origin, t))
                    .unwrap_or_else(|| Ray::new(origin, DVec3::new(0.0, 0.0, -1.0)));
                let ray_b = eng_b
                    .targets()
                    .first()
                    .map(|t| ray_at_target(origin, t))
                    .unwrap_or_else(|| Ray::new(origin, DVec3::new(0.0, 0.0, -1.0)));
                let ray_other = eng_other
                    .targets()
                    .first()
                    .map(|t| ray_at_target(origin, t))
                    .unwrap_or_else(|| Ray::new(origin, DVec3::new(0.0, 0.0, -1.0)));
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
                    ..ScenarioConfig::default()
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
                let ray_a = eng_a
                    .targets()
                    .first()
                    .map(|t| ray_at_target(origin, t))
                    .unwrap_or_else(|| Ray::new(origin, DVec3::new(0.0, 0.0, -1.0)));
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
            ..ScenarioConfig::default()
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
            ..ScenarioConfig::default()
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
            ..ScenarioConfig::default()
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
            assert!((radius - MICROSHOT_RADIUS).abs() < 1e-9);
            assert!((-12.0..=-10.0).contains(&center.z));
            assert!(
                (center.x - MICROSHOT_CENTER.x).hypot(center.y - MICROSHOT_CENTER.y) <= 1.05 + 1e-9
            );
            assert!((center.x - prev.x).hypot(center.y - prev.y) >= 0.40 - 1e-9);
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
            ..ScenarioConfig::default()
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
            ..ScenarioConfig::default()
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
            ..ScenarioConfig::default()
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
            ..ScenarioConfig::default()
        });
        one.tick(2.3);
        assert_eq!(one.stats().despawns, 1);
        assert_eq!(one.stats().score, -50);

        // Multiclick: 4 HP Headshot bot, head hit deals 2 dmg + 2x score + reverses strafe
        let mut multi = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Multiclick,
            duration_secs: 10.0,
            seed: 3,
            ..ScenarioConfig::default()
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
            ..ScenarioConfig::default()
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
            ..ScenarioConfig::default()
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
            ..ScenarioConfig::default()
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
            ..ScenarioConfig::default()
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
                ..ScenarioConfig::default()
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
        assert_eq!(ScenarioKind::PARITY_18.len(), 18);
        assert_eq!(ScenarioKind::ALL.len(), 60);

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
                GRIDSHOT_RADIUS,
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
                MICROSHOT_RADIUS,
                11.0,
                [-12.0, -10.0],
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
                SIXSHOT_RADIUS,
                20.5,
                [-22.0, -19.0],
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
                [-14.0, -11.0],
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
                CONTROLSTRAFES_RADIUS,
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
                ..ScenarioConfig::default()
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
                    ..ScenarioConfig::default()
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
            ..ScenarioConfig::default()
        });
        assert_eq!(flick.targets()[0].center(), DVec3::new(0.0, 1.6, -10.0));

        let mut spider = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Spidershot,
            duration_secs: 20.0,
            seed: 1,
            ..ScenarioConfig::default()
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
            ..ScenarioConfig::default()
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
            ..ScenarioConfig::default()
        });
        blink.tick(2.65);
        assert_eq!(blink.stats().despawns, 1);
        assert_eq!(blink.stats().score, -50);

        // Switchtrack: 3 moving 3-HP targets
        let mut sw = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Switchtrack,
            duration_secs: 20.0,
            seed: 11,
            ..ScenarioConfig::default()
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

    #[test]
    fn pending_respawn_delay_hides_target_until_timer_expires() {
        let origin = DVec3::new(0.0, 1.6, 0.0);
        let mut eng = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Microshot,
            duration_secs: 10.0,
            seed: 42,
            ..ScenarioConfig::default()
        });
        let mut rules = ScenarioKind::Microshot.rules();
        rules.respawn = RespawnPolicy::OnDeath { delay_secs: 0.30 };
        eng.custom_rules = Some(rules);
        eng.reset();

        assert_eq!(eng.targets().len(), 1);
        let ray = ray_at_target(origin, &eng.targets()[0]);
        assert!(matches!(
            eng.handle_shot(&ray, 100_000_000),
            ShotOutcome::Hit { .. }
        ));
        assert_eq!(eng.stats().kill_total, 1);
        assert!(eng.targets().is_empty());

        eng.tick(0.20);
        assert!(eng.targets().is_empty());

        eng.tick(0.15);
        assert_eq!(eng.targets().len(), 1);
    }

    #[test]
    fn pill_archetype_capsule_and_health_paradigms_work() {
        let origin = DVec3::new(0.0, 1.6, 0.0);
        let pill = TargetState {
            id: 1,
            collider: Collider::Sphere {
                center: DVec3::new(0.0, 1.6, -10.0),
                radius: 0.30,
            },
            archetype: BotArchetype::Pill {
                radius: 0.30,
                height: 1.75,
            },
            ..TargetState::default()
        };
        assert!(matches!(pill.body_collider(), Collider::Capsule { .. }));
        assert!(pill.head_collider().is_none());
        let ray_top = Ray::new(origin, DVec3::new(0.0, 1.6 + 0.50, -10.0) - origin);
        assert!(pill.body_collider().intersect(&ray_top).is_some());

        // Pokeball regen + auto_fire
        let mut pb = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Pokeball,
            duration_secs: 10.0,
            seed: 7,
            ..ScenarioConfig::default()
        });
        assert!(pb.active_rules().auto_fire);
        let r = ray_at_target(origin, &pb.targets()[0]);
        pb.handle_shot(&r, 100_000_000);
        assert_eq!(pb.targets()[0].hp, 3);
        pb.tick(0.30); // < 0.45s delay -> no regen yet
        assert_eq!(pb.targets()[0].hp, 3);
        pb.tick(0.70); // past delay -> regenerates back to 4
        assert_eq!(pb.targets()[0].hp, 4);

        // Auto-fire kills on hold
        for step in 1..=8_u64 {
            let r_hold = ray_at_target(origin, &pb.targets()[0]);
            pb.handle_auto_fire(&r_hold, 0.06, true, step * 60_000_000);
        }
        assert!(pb.stats().kill_total >= 1);

        // ReflexFlick: TTL in 350..600ms and ReflexTimedDecay drains HP
        let mut rf = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::ReflexFlick,
            duration_secs: 10.0,
            seed: 12,
            ..ScenarioConfig::default()
        });
        let ttl = rf.targets()[0].remaining_lifetime_secs.unwrap();
        assert!((0.35..=0.60).contains(&ttl));
        rf.tick(0.65);
        assert_eq!(rf.stats().despawns, 1);
    }

    #[test]
    fn full_matrix_aliases_tactical_physics_decisionshot_and_audiospatial() {
        let origin = DVec3::new(0.0, 1.6, 0.0);

        for (alias, expected) in [
            ("1w4ts", ScenarioKind::WideWall),
            ("vt_1w3ts", ScenarioKind::WideWall),
            ("vt_ww5t", ScenarioKind::WideWall),
            ("smoothbot", ScenarioKind::SmoothPill),
            ("precise_orb", ScenarioKind::Spheretrack),
            ("control_sphere", ScenarioKind::Controlstrafes),
            ("reactivetrack", ScenarioKind::CloseFastStrafes),
            ("pattargetswitch", ScenarioKind::VoxTargetSwitch),
            ("vt_pasu", ScenarioKind::Pasu),
            ("vt_popcorn", ScenarioKind::Popcorn),
            ("vt_aether", ScenarioKind::AirAether),
            ("vt_ground", ScenarioKind::GroundPlaza),
            ("kints", ScenarioKind::KinTS),
            ("valorant_head_peek", ScenarioKind::ValorantHeadPeek),
            ("cs2_angle_hold", ScenarioKind::Cs2AngleHold),
            ("reflex_flick", ScenarioKind::ReflexFlick),
            ("decisionshot", ScenarioKind::Decisionshot),
            ("audiospatial", ScenarioKind::Audiospatial),
        ] {
            assert_eq!(ScenarioKind::from_str(alias).unwrap(), expected, "{alias}");
        }

        // ValorantHeadPeek & Cs2AngleHold head radii and 1-tap
        let val = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::ValorantHeadPeek,
            duration_secs: 10.0,
            seed: 1,
            ..ScenarioConfig::default()
        });
        if let Some(Collider::Sphere { radius, .. }) = val.targets()[0].head_collider() {
            assert!((radius - 0.11).abs() < 1e-9);
        } else {
            panic!("expected ValorantHeadPeek head collider");
        }
        assert_eq!(val.targets()[0].max_hp, 1);

        let cs2 = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Cs2AngleHold,
            duration_secs: 10.0,
            seed: 1,
            ..ScenarioConfig::default()
        });
        if let Some(Collider::Sphere { radius, .. }) = cs2.targets()[0].head_collider() {
            assert!((radius - 0.105).abs() < 1e-9);
        } else {
            panic!("expected Cs2AngleHold head collider");
        }

        // AirAether (3000-4500 HP) & GroundPlaza (pill, 3000-5000 HP)
        let air_hp = ScenarioKind::AirAether.rules().max_hp;
        assert!((3000..=4500).contains(&air_hp));
        let gp_rules = ScenarioKind::GroundPlaza.rules();
        assert!((3000..=5000).contains(&gp_rules.max_hp));
        assert!(matches!(gp_rules.archetype, BotArchetype::Pill { .. }));

        // Decisionshot: cue -> 2 colored orbs -> match kills / wrong penalizes
        let mut ds = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Decisionshot,
            duration_secs: 15.0,
            seed: 5,
            ..ScenarioConfig::default()
        });
        assert_eq!(ds.targets().len(), 1);
        assert_eq!(ds.targets()[0].color_role, Some(0));
        ds.tick(0.40);
        assert_eq!(ds.targets().len(), 2);
        let cue = ds.decision_cue_role().unwrap();
        let wrong_t = ds
            .targets()
            .iter()
            .find(|t| t.color_role != Some(cue))
            .copied()
            .unwrap();
        let wrong_ray = ray_at_target(origin, &wrong_t);
        assert_eq!(ds.handle_shot(&wrong_ray, 500_000_000), ShotOutcome::Miss);
        assert_eq!(ds.stats().kill_total, 0);
        assert!(ds.stats().score < 0);

        ds.tick(0.40);
        let cue2 = ds.decision_cue_role().unwrap();
        let right_t = ds
            .targets()
            .iter()
            .find(|t| t.color_role == Some(cue2))
            .copied()
            .unwrap();
        let right_ray = ray_at_target(origin, &right_t);
        assert!(matches!(
            ds.handle_shot(&right_ray, 1_000_000_000),
            ShotOutcome::Hit { .. }
        ));
        assert_eq!(ds.stats().kill_total, 1);

        // Audiospatial: 360 ring spawns + pending_audio_cues
        let mut audio_eng = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Audiospatial,
            duration_secs: 10.0,
            seed: 9,
            ..ScenarioConfig::default()
        });
        assert_eq!(audio_eng.pending_audio_cues().len(), 1);
        let r_a = ray_at_target(origin, &audio_eng.targets()[0]);
        audio_eng.handle_shot(&r_a, 100_000_000);
        assert_eq!(audio_eng.take_audio_cues().len(), 2);
        assert!(audio_eng.pending_audio_cues().is_empty());
    }

    #[test]
    fn creator_override_rules_and_kinematic_insights_wiring() {
        let origin = DVec3::new(0.0, 1.6, 0.0);
        let mut eng = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::TargetSwitch,
            duration_secs: 10.0,
            seed: 3,
            ..ScenarioConfig::default()
        });
        eng.set_override_rules(vec![CreatorOverrideRule {
            trigger: Trigger::OnTargetDamaged,
            condition: Condition::HpBelowRatio(0.75),
            overrides: Overrides {
                horizontal_speed: Some(9.5),
                strafe_frequency: Some(2.0),
                mesh_tint: Some([0.1, 0.9, 0.2, 1.0]),
            },
            inherit_speed: 0.5,
            spawn_at_full_speed: true,
            fakeout_chance: 0.2,
        }]);
        let r = ray_at_target(origin, &eng.targets()[0]);
        eng.record_aim_frame(&Ray::new(origin, DVec3::new(0.1, 0.0, -1.0)), 0.016);
        eng.record_aim_frame(&r, 0.016);
        eng.handle_shot(&r, 100_000_000);
        assert_eq!(eng.targets()[0].hp, 2); // 2/3 <= 0.75 -> triggers tint override!
        assert_eq!(eng.targets()[0].mesh_tint, Some([0.1, 0.9, 0.2, 1.0]));
        assert!(eng.kinematic_insights().sample_count() >= 1);
        assert!(eng.kinematic_insights().path_efficiency > 0.0);
    }

    #[test]
    fn calibration_battery_3_phases_and_washout_gate() {
        let small = WashoutGate::for_step_ratio(0.10);
        assert!((4..=6).contains(&small.required_clicks));
        assert!((3.5..=5.0).contains(&small.required_secs));

        let large = WashoutGate::for_step_ratio(0.30);
        assert!((8..=12).contains(&large.required_clicks));
        assert!((6.0..=8.0).contains(&large.required_secs));

        let mut bat = CalibrationBattery::new(0.10, 42);
        assert_eq!(bat.phase(), BatteryPhase::Washout);
        let dummy = Ray::new(DVec3::new(0.0, 1.6, 0.0), DVec3::new(0.0, 0.0, -1.0));
        for i in 0..small.required_clicks {
            assert_eq!(
                bat.handle_shot(&dummy, i as u64 * 100_000_000),
                ShotOutcome::Ignored
            );
        }
        bat.tick(small.required_secs + 0.1);
        assert_eq!(bat.phase(), BatteryPhase::PhaseAMicroClick);

        // Phase A (6s) -> InterProbeReset (2.5s) -> Phase B (6s) -> InterProbeReset (2.5s) -> Phase C (6s)
        for _ in 0..60 {
            bat.tick(0.1);
        }
        assert_eq!(bat.phase(), BatteryPhase::InterProbeReset);
        for _ in 0..25 {
            bat.tick(0.1);
        }
        assert_eq!(bat.phase(), BatteryPhase::PhaseBWideSwitch);
        for _ in 0..60 {
            bat.tick(0.1);
        }
        assert_eq!(bat.phase(), BatteryPhase::InterProbeReset);
        for _ in 0..25 {
            bat.tick(0.1);
        }
        assert_eq!(bat.phase(), BatteryPhase::PhaseCReactiveStrafe);
        assert!(matches!(
            bat.targets()[0].archetype,
            BotArchetype::Pill { radius, height } if (radius - 0.30).abs() < 1e-9 && (height - 1.75).abs() < 1e-9
        ));
        for _ in 0..60 {
            bat.tick(0.1);
        }
        assert!(bat.is_complete());
        assert!((bat.active_probe_elapsed_secs() - 18.0).abs() < 1e-6);
    }

    #[test]
    fn override_idempotency_no_speed_squaring_and_autofire_no_double_fire() {
        let origin = DVec3::new(0.0, 1.6, 0.0);

        // 1. OnDistance override with horizontal_speed=2.0 & strafe_frequency=2.0 on Strafer
        //    must apply once per target (never square speed or collapse reversal_timer).
        let mut strafe_eng = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Centering,
            duration_secs: 10.0,
            seed: 42,
            ..ScenarioConfig::default()
        });
        let base_timer = strafe_eng.motion_states[0].reversal_timer;
        strafe_eng.set_override_rules(vec![CreatorOverrideRule {
            trigger: Trigger::OnDistance {
                max_distance_m: 30.0,
            },
            condition: Condition::Always,
            overrides: Overrides {
                horizontal_speed: Some(2.0),
                strafe_frequency: Some(2.0),
                mesh_tint: None,
            },
            inherit_speed: 0.0,
            spawn_at_full_speed: false,
            fakeout_chance: 0.0,
        }]);
        for _ in 0..10 {
            strafe_eng.tick(0.01);
        }
        // Speed should stay bounded by 2.0 * max_base_speed (2.9 * 2.0 = 5.8), never squared!
        assert!(
            strafe_eng.motion_states[0].vel.x.abs() <= 5.8 + 1e-6,
            "speed compounded/squared: {}",
            strafe_eng.motion_states[0].vel.x
        );
        // Timer was halved once (base_timer / 2.0) minus 0.10s elapsed, NOT divided 10 times!
        let expected_timer = (base_timer / 2.0) - 0.10;
        assert!(
            (strafe_eng.motion_states[0].reversal_timer - expected_timer).abs() <= 1e-6,
            "reversal_timer collapsed: {} vs expected {}",
            strafe_eng.motion_states[0].reversal_timer,
            expected_timer
        );

        // 2. Pokeball: handle_shot resets auto_fire_cooldown_secs so same-frame handle_auto_fire does not double-fire
        let mut pb = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Pokeball,
            duration_secs: 10.0,
            seed: 7,
            ..ScenarioConfig::default()
        });
        let r = ray_at_target(origin, &pb.targets()[0]);
        assert!(matches!(
            pb.handle_shot(&r, 100_000_000),
            ShotOutcome::Hit { .. }
        ));
        assert!(pb.handle_auto_fire(&r, 0.016, true, 116_000_000).is_none());
        assert_eq!(pb.stats().shots, 1);

        // 3. ReflexFlick keeps hp == 1 until TTL expires
        let mut rf = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::ReflexFlick,
            duration_secs: 10.0,
            seed: 12,
            ..ScenarioConfig::default()
        });
        let ttl = rf.targets()[0].remaining_lifetime_secs.unwrap();
        rf.tick(ttl * 0.5);
        assert_eq!(rf.targets()[0].hp, 1);
        assert_eq!(rf.stats().despawns, 0);
    }

    #[test]
    fn decisionshot_cue_hit_ignored_and_wrong_choice_records_miss_telemetry() {
        let origin = DVec3::new(0.0, 1.6, 0.0);
        let mut ds = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Decisionshot,
            duration_secs: 15.0,
            seed: 5,
            ..ScenarioConfig::default()
        });
        let cue_ray = ray_at_target(origin, &ds.targets()[0]);
        assert_eq!(ds.handle_shot(&cue_ray, 100_000_000), ShotOutcome::Ignored);
        assert_eq!(ds.targets().len(), 2);
        assert_eq!(ds.stats().shots, 0);
        assert_eq!(ds.stats().hits, 0);
        assert_eq!(ds.stats().streak, 0);
        assert_eq!(ds.stats().bodyshots, 0);
        assert_eq!(ds.sector_shots.iter().sum::<u64>(), 0);
        assert_eq!(ds.flick_samples_total, 0);

        let cue = ds.decision_cue_role().unwrap();
        let wrong_t = ds
            .targets()
            .iter()
            .find(|t| t.color_role != Some(cue))
            .copied()
            .unwrap();
        let wrong_ray = ray_at_target(origin, &wrong_t);
        assert_eq!(ds.handle_shot(&wrong_ray, 300_000_000), ShotOutcome::Miss);
        assert_eq!(ds.stats().misses, 1);
        let ms = ds.miss_sectors;
        assert_eq!(
            ms.right
                + ms.up_right
                + ms.up
                + ms.up_left
                + ms.left
                + ms.down_left
                + ms.down
                + ms.down_right,
            1
        );
        assert_eq!(ds.flick_samples_total, 1);
        assert_eq!(ds.kinematic_insights().sample_count(), 1);
    }

    #[test]
    fn tracking_multi_target_flashes_nearest_hit_target() {
        let origin = DVec3::new(0.0, 1.6, 0.0);
        let mut eng = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Controlstrafes,
            duration_secs: 10.0,
            seed: 1,
            ..ScenarioConfig::default()
        });
        let mut rules = eng.active_rules();
        rules.archetype = BotArchetype::Headshot { head_scale: 1.0 };
        eng.custom_rules = Some(rules);

        let far = TargetState {
            id: 101,
            collider: Collider::Sphere {
                center: DVec3::new(0.0, 1.6, -15.0),
                radius: 0.5,
            },
            archetype: rules.archetype,
            ..TargetState::default()
        };
        let near = TargetState {
            id: 102,
            collider: Collider::Sphere {
                center: DVec3::new(0.0, 1.6, -8.0),
                radius: 0.5,
            },
            archetype: rules.archetype,
            ..TargetState::default()
        };
        eng.targets = vec![far, near];

        let head = eng.targets[1].head_collider().unwrap();
        let head_center = match head {
            Collider::Sphere { center, .. } => center,
            _ => unreachable!(),
        };
        let head_ray = Ray::new(origin, head_center - origin);
        eng.handle_tracking_sample(&head_ray, 0.05, true);
        assert_eq!(eng.targets[0].head_flash_secs, 0.0);
        assert!(eng.targets[1].head_flash_secs > 0.0);

        // Sphere archetype hits second target only -> flashes second target, not first
        let mut sphere_eng = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Tracking,
            duration_secs: 10.0,
            seed: 2,
            ..ScenarioConfig::default()
        });
        let mut s_rules = sphere_eng.active_rules();
        s_rules.archetype = BotArchetype::Sphere;
        sphere_eng.custom_rules = Some(s_rules);
        sphere_eng.targets = vec![
            TargetState {
                id: 201,
                collider: Collider::Sphere {
                    center: DVec3::new(-4.0, 1.6, -10.0),
                    radius: 0.4,
                },
                ..TargetState::default()
            },
            TargetState {
                id: 202,
                collider: Collider::Sphere {
                    center: DVec3::new(2.0, 1.6, -10.0),
                    radius: 0.4,
                },
                ..TargetState::default()
            },
        ];
        let hit_second = ray_at_target(origin, &sphere_eng.targets[1]);
        sphere_eng.handle_tracking_sample(&hit_second, 0.05, true);
        assert_eq!(sphere_eng.targets[0].hit_flash_secs, 0.0);
        assert!(sphere_eng.targets[1].hit_flash_secs > 0.0);
    }

    #[test]
    fn arena_depth_bounds_valid_for_all_40_scenarios() {
        assert_eq!(ScenarioKind::ALL.len(), 60);
        for kind in ScenarioKind::ALL {
            let depth = kind.arena_depth();
            for axis in 0..3 {
                assert!(
                    depth.arena_bounds_min[axis] < depth.arena_bounds_max[axis],
                    "{kind} axis {axis} invalid arena bounds"
                );
            }
            assert!(
                depth.nominal_distance_m.is_finite() && depth.nominal_distance_m > 0.0,
                "{kind} invalid nominal_distance_m"
            );
            assert!(
                depth.depth_range_m[0] <= depth.depth_range_m[1],
                "{kind} inverted depth_range_m"
            );
            assert!(
                depth.depth_range_m[0] >= depth.arena_bounds_min[2] as f64 - 1e-9
                    && depth.depth_range_m[1] <= depth.arena_bounds_max[2] as f64 + 1e-9,
                "{kind} depth_range_m outside Z arena bounds"
            );
            let (purpose, goal) = kind.training_purpose();
            assert!(!purpose.is_empty(), "{kind} empty purpose");
            assert!(!goal.is_empty(), "{kind} empty goal");
        }
        assert!(matches!(
            ScenarioKind::ReflexFlick.rules().health_rule,
            HealthRule::ReflexTimedDecay { .. }
        ));
    }

    #[test]
    fn t7_9_glider_cruise_speed_stays_constant_within_segment() {
        let mut engine = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Skyglider,
            duration_secs: 10.0,
            seed: 42,
            ..ScenarioConfig::default()
        });
        // Ensure target starts far from waypoint and not about to burst.
        engine.motion_states[0].reversal_timer = 5.0;
        engine.motion_states[0].waypoint = DVec3::new(10.0, 4.0, -18.0);
        engine.tick(0.01);
        let spd0 = engine.motion_states[0].target_vel.length();
        for _ in 0..8 {
            engine.tick(0.01);
            let spd = engine.motion_states[0].target_vel.length();
            assert!(
                (spd - spd0).abs() < 1e-9,
                "Glider cruise speed must stay constant within segment ({spd0} vs {spd})"
            );
        }
    }

    #[test]
    fn t9_every_scenario_has_expected_category_group() {
        let movement = [
            ScenarioKind::Speedtrack,
            ScenarioKind::CloseFastStrafes,
            ScenarioKind::Bounce180,
            ScenarioKind::Popcorn,
            ScenarioKind::GroundPlaza,
            ScenarioKind::AirAether,
            ScenarioKind::ChaosTrack,
            ScenarioKind::Strafetrack,
            ScenarioKind::CloseOrbit,
            ScenarioKind::Skyglider,
            ScenarioKind::VerticalArcFlyer,
            ScenarioKind::Orbit360Tracking,
            ScenarioKind::DashBlinkTarget,
            ScenarioKind::Turn180Flick,
            ScenarioKind::WallRiderArcs,
            ScenarioKind::CloseSpinTracking,
            ScenarioKind::WideSwingFlick,
            ScenarioKind::SlowStrafes,
            ScenarioKind::MediumStrafes,
            ScenarioKind::RapidStrafes,
        ];
        for kind in ScenarioKind::ALL {
            let group = kind.category_group();
            let expected = if movement.contains(&kind) {
                CategoryGroup::Movement
            } else {
                CategoryGroup::Precision
            };
            assert_eq!(group, expected, "unexpected category_group for {kind:?}");
            assert!(matches!(group.label(), "Precision" | "Movement"));
        }
        assert_eq!(
            ScenarioKind::ValorantHeadPeek.category_group(),
            CategoryGroup::Precision
        );
        assert_eq!(
            ScenarioKind::Cs2AngleHold.category_group(),
            CategoryGroup::Precision
        );
    }

    #[test]
    fn wide_swing_spawns_40_to_120_degrees_from_aim() {
        let mut eng = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::WideSwingFlick,
            duration_secs: 600.0,
            seed: 11,
            ..ScenarioConfig::default()
        });
        for i in 0..200_u64 {
            let eye = eng.eye();
            let tgt = eng.targets()[0].center();
            let to_tgt = DVec3::new(tgt.x - eye.x, 0.0, tgt.z - eye.z).normalize();
            let fwd = DVec3::new(eng.prev_aim_dir.x, 0.0, eng.prev_aim_dir.z).normalize();
            let ang = to_tgt.dot(fwd).clamp(-1.0, 1.0).acos().to_degrees();
            assert!(
                (40.0 - 1e-6..=120.0 + 1e-6).contains(&ang),
                "WideSwingFlick spawn {i} at {ang:.2} deg from aim"
            );
            let ray = Ray::new(eye, (tgt - eye).normalize());
            assert!(matches!(
                eng.handle_shot(&ray, (i + 1) * 100_000_000),
                ShotOutcome::Hit { .. }
            ));
        }
    }

    #[test]
    fn t10_stationary_scenarios_ignore_movement_and_movement_enabled_moves_jumps_and_crouches() {
        let move_input = ScenarioPlayerInput {
            forward: false,
            back: false,
            left: false,
            right: true,
            jump: false,
            crouch: true,
            aim_dir: DVec3::NEG_Z,
        };
        let mut static_eng = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Gridshot,
            duration_secs: 10.0,
            seed: 1,
            ..ScenarioConfig::default()
        });
        for _ in 0..30 {
            static_eng.step_with_input(1.0 / 60.0, &move_input);
        }
        assert_eq!(static_eng.eye(), DEFAULT_EYE_ORIGIN);
        assert_eq!(static_eng.player_speed(), 0.0);

        let mut mv_eng = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Gridshot,
            duration_secs: 10.0,
            seed: 1,
            ..ScenarioConfig::default()
        });
        let mut custom = mv_eng.active_rules();
        custom.player_movement = true;
        mv_eng.custom_rules = Some(custom);
        for _ in 0..30 {
            mv_eng.step_with_input(1.0 / 60.0, &move_input);
        }
        assert!(mv_eng.eye().x > 0.5, "moved x={}", mv_eng.eye().x);
        assert!(
            mv_eng.eye().y < SCENARIO_EYE_HEIGHT - 0.3,
            "crouched eye y={}",
            mv_eng.eye().y
        );
        assert!(mv_eng.is_crouched());
        assert!(mv_eng.player_speed() > 0.5);

        let jump_input = ScenarioPlayerInput {
            jump: true,
            crouch: false,
            ..Default::default()
        };
        mv_eng.step_with_input(1.0 / 60.0, &jump_input);
        assert!(
            mv_eng.eye().y > SCENARIO_CROUCH_EYE_HEIGHT,
            "jumped eye y={}",
            mv_eng.eye().y
        );
    }

    #[test]
    fn t11_precision_maps_have_cover_occlusion_crouch_peek_counter_strafe_and_far_micro() {
        let new_precision = [
            ScenarioKind::AnglePeek,
            ScenarioKind::JigglePeek,
            ScenarioKind::CrouchPeek,
            ScenarioKind::CounterStrafeTap,
            ScenarioKind::HeadLevelAngleHold,
            ScenarioKind::FarMicroWall,
        ];
        for kind in new_precision {
            assert_eq!(kind.category_group(), CategoryGroup::Precision);
            let rules = kind.rules();
            assert!(rules.player_movement, "{kind} must enable player_movement");
            assert!(!rules.cover_boxes.is_empty(), "{kind} needs cover_boxes");
            let eng = ScenarioEngine::new(ScenarioConfig {
                kind,
                duration_secs: 15.0,
                seed: 7,
                ..ScenarioConfig::default()
            });
            assert_eq!(eng.cover_meshes().len(), rules.cover_boxes.len());
            assert!(!eng.targets().is_empty(), "{kind} must spawn targets");
            assert_eq!(ScenarioKind::from_str(kind.as_str()).unwrap(), kind);
        }

        // Cover blocks shots through AABBs on AnglePeek
        let mut angle_eng = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::AnglePeek,
            duration_secs: 10.0,
            seed: 1,
            ..ScenarioConfig::default()
        });
        angle_eng.targets[0].collider = Collider::Sphere {
            center: DVec3::new(-1.8, 1.2, -15.0),
            radius: 0.55,
        };
        let blocked_ray = Ray::new(
            angle_eng.eye(),
            (angle_eng.targets[0].aim_point() - angle_eng.eye()).normalize(),
        );
        assert!(!angle_eng.is_target_visible(0));
        assert_eq!(
            angle_eng.handle_shot(&blocked_ray, 10_000_000),
            ShotOutcome::Miss
        );
        // Peeking right clears the corner
        let peek_input = ScenarioPlayerInput {
            right: true,
            aim_dir: DVec3::NEG_Z,
            ..Default::default()
        };
        for _ in 0..40 {
            angle_eng.step_with_input(1.0 / 60.0, &peek_input);
        }
        assert!(angle_eng.is_target_visible(0));
        let clear_ray = Ray::new(
            angle_eng.eye(),
            (angle_eng.targets[0].aim_point() - angle_eng.eye()).normalize(),
        );
        assert!(matches!(
            angle_eng.handle_shot(&clear_ray, 20_000_000),
            ShotOutcome::Hit { .. }
        ));

        // CrouchPeek blocks standing eye height and clears when crouched
        let mut crouch_eng = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::CrouchPeek,
            duration_secs: 10.0,
            seed: 2,
            ..ScenarioConfig::default()
        });
        assert!(
            !crouch_eng.is_target_visible(0),
            "standing ray should be blocked by overhead lintel"
        );
        let crouch_input = ScenarioPlayerInput {
            crouch: true,
            aim_dir: DVec3::NEG_Z,
            ..Default::default()
        };
        for _ in 0..20 {
            crouch_eng.step_with_input(1.0 / 60.0, &crouch_input);
        }
        assert!(crouch_eng.eye().y < 1.25);
        assert!(
            crouch_eng.is_target_visible(0),
            "crouched ray should clear overhead lintel"
        );
        let crouch_ray = Ray::new(
            crouch_eng.eye(),
            (crouch_eng.targets[0].aim_point() - crouch_eng.eye()).normalize(),
        );
        assert!(matches!(
            crouch_eng.handle_shot(&crouch_ray, 30_000_000),
            ShotOutcome::Hit { .. }
        ));

        // CounterStrafeTap penalizes shots while running
        let mut cs_eng = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::CounterStrafeTap,
            duration_secs: 10.0,
            seed: 3,
            ..ScenarioConfig::default()
        });
        let run_input = ScenarioPlayerInput {
            right: true,
            aim_dir: DVec3::NEG_Z,
            ..Default::default()
        };
        for _ in 0..30 {
            cs_eng.step_with_input(1.0 / 60.0, &run_input);
        }
        cs_eng.targets[0].collider = Collider::Sphere {
            center: DVec3::new(cs_eng.eye().x, 1.18, -15.0),
            radius: 0.55,
        };
        assert!(cs_eng.player_speed() > COUNTER_STRAFE_STILL_SPEED);
        let mut moving_hits = 0;
        for i in 0..20_u64 {
            let aim = cs_eng.targets[0].aim_point();
            let ray = Ray::new(cs_eng.eye(), (aim - cs_eng.eye()).normalize());
            if matches!(
                cs_eng.handle_shot(&ray, (40 + i) * 1_000_000),
                ShotOutcome::Hit { .. }
            ) {
                moving_hits += 1;
            }
        }
        assert!(
            moving_hits < 10,
            "moving inaccuracy should cause missed headshots, got {moving_hits}/20 hits"
        );

        // FarMicroWall targets sit at <= 0.5 deg and >= 0.3 deg angular diameter
        let far_eng = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::FarMicroWall,
            duration_secs: 10.0,
            seed: 4,
            ..ScenarioConfig::default()
        });
        for t in far_eng.targets() {
            let Collider::Sphere { center, radius } = t.collider else {
                panic!("expected sphere");
            };
            let dist = (center - far_eng.eye()).length();
            let ang_deg = 2.0 * (radius / dist).atan().to_degrees();
            assert!(
                (0.3..=0.5).contains(&ang_deg),
                "FarMicroWall angular diameter {ang_deg:.4} deg out of [0.3, 0.5]"
            );
        }
    }

    #[test]
    fn t12_movement_maps_spawn_in_large_arenas_and_satisfy_motion_contracts() {
        let movement_maps = [
            ScenarioKind::VerticalArcFlyer,
            ScenarioKind::Orbit360Tracking,
            ScenarioKind::DashBlinkTarget,
            ScenarioKind::Turn180Flick,
            ScenarioKind::WallRiderArcs,
            ScenarioKind::CloseSpinTracking,
        ];
        for kind in movement_maps {
            assert_eq!(kind.category_group(), CategoryGroup::Movement);
            assert_eq!(ScenarioKind::from_str(kind.as_str()).unwrap(), kind);
            let depth = kind.arena_depth();
            assert!(
                depth.arena_bounds_max[0] - depth.arena_bounds_min[0] >= 24.0,
                "{kind} arena too narrow"
            );
            let mut eng = ScenarioEngine::new(ScenarioConfig {
                kind,
                duration_secs: 15.0,
                seed: 11,
                ..ScenarioConfig::default()
            });
            assert!(!eng.targets().is_empty(), "{kind} must spawn target");
            let mut max_speed = 0.0_f64;
            let mut max_y = 0.0_f64;
            let mut min_y = f64::INFINITY;
            for i in 0..240 {
                eng.tick(1.0 / 60.0);
                let c = eng.targets()[0].center();
                assert!(
                    c.x >= f64::from(depth.arena_bounds_min[0]) - 0.1
                        && c.x <= f64::from(depth.arena_bounds_max[0]) + 0.1
                        && c.y >= f64::from(depth.arena_bounds_min[1]) - 0.1
                        && c.y <= f64::from(depth.arena_bounds_max[1]) + 0.1
                        && c.z >= f64::from(depth.arena_bounds_min[2]) - 0.1
                        && c.z <= f64::from(depth.arena_bounds_max[2]) + 0.1,
                    "{kind} step {i} escaped arena: {c:?}"
                );
                max_speed = max_speed.max(eng.motion_states[0].vel.length());
                max_y = max_y.max(c.y);
                min_y = min_y.min(c.y);
            }
            if kind == ScenarioKind::VerticalArcFlyer {
                assert!(
                    max_y - min_y >= 2.0,
                    "VerticalArcFlyer should arc vertically ({min_y}..{max_y})"
                );
            }
            if kind == ScenarioKind::DashBlinkTarget {
                assert!(
                    max_speed >= 15.0,
                    "DashBlinkTarget should burst >= 15 m/s, got {max_speed}"
                );
            }
        }

        // Turn180Flick spawns behind current facing (180 +/- 45 deg)
        let mut turn_eng = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Turn180Flick,
            duration_secs: 20.0,
            seed: 5,
            ..ScenarioConfig::default()
        });
        for i in 0..6_u64 {
            let eye = turn_eng.eye();
            let tgt = turn_eng.targets()[0].center();
            let to_tgt = DVec3::new(tgt.x - eye.x, 0.0, tgt.z - eye.z).normalize();
            let prev_fwd =
                DVec3::new(turn_eng.prev_aim_dir.x, 0.0, turn_eng.prev_aim_dir.z).normalize();
            let cos_ang = to_tgt.dot(prev_fwd);
            assert!(
                cos_ang <= (-135.0_f64.to_radians().cos() + 1e-6),
                "Turn180Flick target {i} did not spawn behind player (cos={cos_ang})"
            );
            let ray = Ray::new(eye, (tgt - eye).normalize());
            assert!(matches!(
                turn_eng.handle_shot(&ray, (i + 1) * 100_000_000),
                ShotOutcome::Hit { .. }
            ));
        }

        // Orbit360Tracking and CloseSpinTracking wrap continuously past 180 deg
        for (kind, max_r) in [
            (ScenarioKind::Orbit360Tracking, 12.0),
            (ScenarioKind::CloseSpinTracking, 5.2),
        ] {
            let mut eng = ScenarioEngine::new(ScenarioConfig {
                kind,
                duration_secs: 20.0,
                seed: 9,
                ..ScenarioConfig::default()
            });
            let mut saw_front = false;
            let mut saw_back = false;
            for _ in 0..600 {
                eng.tick(1.0 / 60.0);
                let c = eng.targets()[0].center();
                let horiz = ((c.x - eng.eye().x).powi(2) + (c.z - eng.eye().z).powi(2)).sqrt();
                assert!(horiz <= max_r, "{kind} radius {horiz} > {max_r}");
                if c.z < -0.5 {
                    saw_front = true;
                }
                if c.z > 0.5 {
                    saw_back = true;
                }
            }
            assert!(
                saw_front && saw_back,
                "{kind} should orbit full 360 (front={saw_front}, back={saw_back})"
            );
        }
    }

    #[test]
    fn t13_angular_diameter_bounds_tiers_depth_variation_and_tracking_caps() {
        // 1. Every scenario in ScenarioKind::ALL spawns targets with angular diameter >= 0.3 deg.
        for kind in ScenarioKind::ALL {
            for seed in [1_u64, 7, 42] {
                let eng = ScenarioEngine::new(ScenarioConfig {
                    kind,
                    duration_secs: 20.0,
                    seed,
                    ..ScenarioConfig::default()
                });
                assert!(!eng.targets().is_empty(), "{kind} must spawn targets");
                for t in eng.targets() {
                    let (center, radius) = sphere_center_and_radius(t.collider);
                    let dist = (center - eng.eye()).length();
                    let deg = angular_diameter_deg(radius, dist);
                    assert!(
                        deg >= MIN_ANGULAR_DIAMETER_DEG - 1e-6,
                        "{kind} seed {seed} spawned below floor: {deg:.4} deg < {MIN_ANGULAR_DIAMETER_DEG}"
                    );
                    if kind.is_tracking() {
                        assert!(
                            deg <= 5.0 + 1e-6,
                            "tracking map {kind} exceeded 5.0 deg: {deg:.4} deg"
                        );
                    }
                }
            }
        }

        // 2. FarMicroWall reaches <= 0.5 deg (and >= 0.3 deg).
        let far_eng = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::FarMicroWall,
            duration_secs: 20.0,
            seed: 5,
            ..ScenarioConfig::default()
        });
        for t in far_eng.targets() {
            let (center, radius) = sphere_center_and_radius(t.collider);
            let deg = angular_diameter_deg(radius, (center - far_eng.eye()).length());
            assert!(
                (MIN_ANGULAR_DIAMETER_DEG..=0.5).contains(&deg),
                "FarMicroWall angular diameter {deg:.4} deg out of [0.3, 0.5]"
            );
        }

        // 3. Microshot default ~0.64 deg (0.55..=0.72), varies depth across runs, and supports tiers.
        let mut micro_eng = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Microshot,
            duration_secs: 30.0,
            seed: 12,
            ..ScenarioConfig::default()
        });
        let mut seen_z = Vec::new();
        for step in 0..16_u64 {
            let (c, r) = sphere_center_and_radius(micro_eng.targets()[0].collider);
            let deg = angular_diameter_deg(r, (c - micro_eng.eye()).length());
            assert!(
                (0.55..=0.72).contains(&deg),
                "Microshot default angular diameter {deg:.4} deg out of [0.55, 0.72]"
            );
            seen_z.push(c.z);
            let ray = ray_at_target(micro_eng.eye(), &micro_eng.targets()[0]);
            assert!(matches!(
                micro_eng.handle_shot(&ray, (step + 1) * 50_000_000),
                ShotOutcome::Hit { .. }
            ));
        }
        let z_min = seen_z.iter().copied().fold(f64::INFINITY, f64::min);
        let z_max = seen_z.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        assert!(
            z_max - z_min > 0.3,
            "Microshot should randomize spawn depth over band, got {z_min}..{z_max}"
        );

        for (tier, expected_deg) in [
            (TargetSizeTier::Standard, 1.0),
            (TargetSizeTier::Small, 0.64),
            (TargetSizeTier::FarMicro, 0.45),
        ] {
            let eng = ScenarioEngine::new(ScenarioConfig {
                kind: ScenarioKind::Microshot,
                duration_secs: 20.0,
                seed: 3,
                size_tier: tier,
                ..ScenarioConfig::default()
            });
            let (c, r) = sphere_center_and_radius(eng.targets()[0].collider);
            let deg = angular_diameter_deg(r, (c - eng.eye()).length());
            assert!(
                (deg - expected_deg).abs() < 0.02,
                "Microshot tier {tier:?} expected ~{expected_deg} deg, got {deg:.4}"
            );
        }

        // 4. Gridshot in 1.3..=1.7 deg with 3x3 grid intact.
        let grid_eng = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Gridshot,
            duration_secs: 20.0,
            seed: 42,
            ..ScenarioConfig::default()
        });
        for t in grid_eng.targets() {
            let (c, r) = sphere_center_and_radius(t.collider);
            assert!((c.z - GRIDSHOT_Z).abs() < 1e-9);
            let deg = angular_diameter_deg(r, (c - grid_eng.eye()).length());
            assert!(
                (1.3..=1.7).contains(&deg),
                "Gridshot angular diameter {deg:.4} deg out of [1.3, 1.7]"
            );
        }

        // 5. Sixshot and PinpointChain in 0.4..=0.5 deg.
        for kind in [ScenarioKind::Sixshot, ScenarioKind::PinpointChain] {
            let mut eng = ScenarioEngine::new(ScenarioConfig {
                kind,
                duration_secs: 20.0,
                seed: 8,
                ..ScenarioConfig::default()
            });
            for step in 0..8_u64 {
                for t in eng.targets() {
                    let (c, r) = sphere_center_and_radius(t.collider);
                    let deg = angular_diameter_deg(r, (c - eng.eye()).length());
                    assert!(
                        (0.4..=0.5).contains(&deg),
                        "{kind} angular diameter {deg:.4} deg out of [0.4, 0.5]"
                    );
                }
                let ray = ray_at_target(eng.eye(), &eng.targets()[0]);
                let _ = eng.handle_shot(&ray, (step + 1) * 50_000_000);
            }
        }

        // 6. Previously > 5.0 deg tracking maps are reduced into 3.0..=4.0 deg.
        for kind in [
            ScenarioKind::CloseOrbit,
            ScenarioKind::Controlstrafes,
            ScenarioKind::CloseSpinTracking,
        ] {
            let nom_d = kind.arena_depth().nominal_distance_m;
            let nom_deg = angular_diameter_deg(kind.rules().target_radius, nom_d);
            assert!(
                (3.0..=4.0).contains(&nom_deg),
                "{kind} nominal angular diameter {nom_deg:.4} deg out of [3.0, 4.0]"
            );
        }

        // 7. Hard 0.3 deg floor clamps sub-floor custom rules at spawn.
        let mut tiny_eng = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::WideWall,
            duration_secs: 10.0,
            seed: 1,
            ..ScenarioConfig::default()
        });
        let mut tiny_rules = ScenarioKind::WideWall.rules();
        tiny_rules.target_radius = 0.001;
        tiny_eng.custom_rules = Some(tiny_rules);
        tiny_eng.reset();
        for t in tiny_eng.targets() {
            let (c, r) = sphere_center_and_radius(t.collider);
            let deg = angular_diameter_deg(r, (c - tiny_eng.eye()).length());
            assert!(
                deg >= MIN_ANGULAR_DIAMETER_DEG - 1e-6,
                "clamped target angular diameter {deg:.4} deg < 0.3"
            );
        }
    }

    #[test]
    fn gridshot_big_has_large_targets_and_spawns_three_non_overlapping_targets() {
        let cfg_big = ScenarioConfig {
            kind: ScenarioKind::GridshotBig,
            seed: 42,
            ..ScenarioConfig::default()
        };
        let cfg_std = ScenarioConfig {
            kind: ScenarioKind::Gridshot,
            seed: 42,
            ..ScenarioConfig::default()
        };
        let mut big = ScenarioEngine::new(cfg_big);
        let std_eng = ScenarioEngine::new(cfg_std);
        assert_eq!(big.targets().len(), 3);
        let collider_r = |c: Collider| match c {
            Collider::Sphere { radius, .. } | Collider::Capsule { radius, .. } => radius,
            Collider::Aabb { min, max } => (max.x - min.x) * 0.5,
        };
        let r_big = collider_r(big.targets()[0].collider);
        let r_std = collider_r(std_eng.targets()[0].collider);
        assert!(
            r_big > r_std * 1.4,
            "GridshotBig targets should be substantially larger than standard Gridshot ({r_big} vs {r_std})"
        );
        // Ensure all 3 spawned grid targets occupy distinct slots
        for i in 0..3 {
            for j in (i + 1)..3 {
                assert!(
                    big.targets()[i].center().distance(big.targets()[j].center()) > 0.5,
                    "GridshotBig targets must not overlap"
                );
            }
        }
        // Shoot target 0 and confirm instant respawn onto a free slot
        let hit_pos = big.targets()[0].center();
        let ray = Ray::new(DVec3::ZERO, (hit_pos - DVec3::ZERO).normalize());
        let outcome = big.handle_shot(&ray, 1_000_000);
        assert!(matches!(outcome, ShotOutcome::Hit { .. }));
        assert_eq!(big.targets().len(), 3);
    }

    #[test]
    fn strafe_speed_scenarios_have_distinct_speeds_and_open_movement() {
        let slow = ScenarioKind::SlowStrafes.rules();
        let med = ScenarioKind::MediumStrafes.rules();
        let rapid = ScenarioKind::RapidStrafes.rules();
        let speed_of = |r: ScenarioRules| match r.motion {
            MotionProfile::Strafer { speed_range, .. } => speed_range,
            other => panic!("expected Strafer motion, got {other:?}"),
        };
        let [_s_lo, s_hi] = speed_of(slow);
        let [m_lo, m_hi] = speed_of(med);
        let [r_lo, _r_hi] = speed_of(rapid);
        assert!(s_hi < m_lo && m_hi < r_lo, "expected Slow < Medium < Rapid speeds");
        assert!(slow.player_movement && med.player_movement && rapid.player_movement);
        for kind in [
            ScenarioKind::SlowStrafes,
            ScenarioKind::MediumStrafes,
            ScenarioKind::RapidStrafes,
        ] {
            let depth = kind.arena_depth();
            assert!(depth.arena_bounds_max[0] >= 18.0);
        }
    }

    #[test]
    fn custom_scenario_config_scales_size_speed_count_and_free_movement() {
        // Target size scale + count override + free movement on Gridshot
        let base_eng = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Gridshot,
            seed: 7,
            ..ScenarioConfig::default()
        });
        let custom_eng = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Gridshot,
            seed: 7,
            target_size_scale: 1.75,
            target_count_override: Some(5),
            allow_free_movement: true,
            ..ScenarioConfig::default()
        });
        assert_eq!(custom_eng.targets().len(), 5);
        let collider_r = |c: Collider| match c {
            Collider::Sphere { radius, .. } | Collider::Capsule { radius, .. } => radius,
            Collider::Aabb { min, max } => (max.x - min.x) * 0.5,
        };
        assert!(
            (collider_r(custom_eng.targets()[0].collider)
                / collider_r(base_eng.targets()[0].collider)
                - 1.75)
                .abs()
                < 0.01,
            "target_size_scale should scale spawned radius"
        );
        assert!(custom_eng.active_rules().player_movement);

        // Strafe speed scale on MediumStrafes
        let slow_cfg = ScenarioConfig {
            kind: ScenarioKind::MediumStrafes,
            strafe_speed_scale: 0.5,
            ..ScenarioConfig::default()
        };
        let fast_cfg = ScenarioConfig {
            kind: ScenarioKind::MediumStrafes,
            strafe_speed_scale: 2.0,
            ..ScenarioConfig::default()
        };
        let slow_spd = match ScenarioEngine::new(slow_cfg).active_rules().motion {
            MotionProfile::Strafer { speed_range, .. } => speed_range,
            _ => unreachable!(),
        };
        let fast_spd = match ScenarioEngine::new(fast_cfg).active_rules().motion {
            MotionProfile::Strafer { speed_range, .. } => speed_range,
            _ => unreachable!(),
        };
        assert!((fast_spd[0] / slow_spd[0] - 4.0).abs() < 1e-6);
        assert!((fast_spd[1] / slow_spd[1] - 4.0).abs() < 1e-6);
    }

    #[test]
    fn gridshot_long_range_spawns_in_60_to_85m_valorant_units() {
        let mut engine = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::GridshotLongRange,
            duration_secs: 60.0,
            seed: 77,
            ..ScenarioConfig::default()
        });
        assert_eq!(engine.targets().len(), 3);
        let depth = ScenarioKind::GridshotLongRange.arena_depth();
        assert!((depth.depth_range_m[0] - (-85.0)).abs() < 1e-6);
        assert!((depth.depth_range_m[1] - (-60.0)).abs() < 1e-6);

        let mut min_dist = f64::INFINITY;
        let mut max_dist = 0.0_f64;
        for _ in 0..30 {
            for t in engine.targets() {
                let c = t.center();
                let z_dist = -c.z;
                assert!(
                    (60.0..=85.0).contains(&z_dist),
                    "target z-distance {z_dist}m outside 60-85m VALORANT range"
                );
                min_dist = min_dist.min(z_dist);
                max_dist = max_dist.max(z_dist);
                if let Collider::Sphere { radius, .. } = t.collider {
                    let ang = angular_diameter_deg(radius, (c - engine.eye()).length());
                    assert!(
                        ang >= MIN_ANGULAR_DIAMETER_DEG - 1e-6,
                        "angular diameter {ang} below minimum"
                    );
                }
            }
            // Kill first target to trigger respawn at a new 60-85m depth
            let c = engine.targets()[0].center();
            let dir = (c - engine.eye()).normalize();
            let ray = Ray::new(engine.eye(), dir);
            let _ = engine.handle_shot(&ray, 1_000_000);
        }
        assert!(
            max_dist - min_dist > 5.0,
            "expected targets to span across 60-85m range, got {min_dist:.2}m..{max_dist:.2}m"
        );
    }

    #[test]
    fn multiple_target_sizes_variants_tiers_and_varied_mode() {
        let small = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::GridshotSmall,
            seed: 10,
            ..ScenarioConfig::default()
        });
        let std = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Gridshot,
            seed: 10,
            ..ScenarioConfig::default()
        });
        let big = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::GridshotBig,
            seed: 10,
            ..ScenarioConfig::default()
        });
        let r_of = |e: &ScenarioEngine| match e.targets()[0].collider {
            Collider::Sphere { radius, .. } => radius,
            _ => panic!("expected sphere"),
        };
        assert!(r_of(&small) < r_of(&std));
        assert!(r_of(&std) < r_of(&big));

        // TargetSizeTier has 7 tiers in strictly increasing angular size (excluding Default)
        assert_eq!(TargetSizeTier::ALL.len(), 7);
        let tiers = [
            TargetSizeTier::Micro,
            TargetSizeTier::FarMicro,
            TargetSizeTier::Small,
            TargetSizeTier::Standard,
            TargetSizeTier::Large,
            TargetSizeTier::Giant,
        ];
        for w in tiers.windows(2) {
            assert!(w[0].angular_diameter_deg().unwrap() < w[1].angular_diameter_deg().unwrap());
        }

        // GridshotMultiSize spawns 3 distinct target radii simultaneously
        let multi = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::GridshotMultiSize,
            seed: 42,
            ..ScenarioConfig::default()
        });
        assert_eq!(multi.targets().len(), 3);
        let mut radii: Vec<f64> = multi
            .targets()
            .iter()
            .map(|t| match t.collider {
                Collider::Sphere { radius, .. } => radius,
                _ => panic!("expected sphere"),
            })
            .collect();
        radii.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert!(
            radii[2] > radii[0] * 1.5,
            "expected distinct target sizes in GridshotMultiSize, got {radii:?}"
        );

        // varied_target_sizes toggle also works on standard Gridshot
        let varied = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::Gridshot,
            seed: 42,
            varied_target_sizes: true,
            ..ScenarioConfig::default()
        });
        let mut v_radii: Vec<f64> = varied
            .targets()
            .iter()
            .map(|t| match t.collider {
                Collider::Sphere { radius, .. } => radius,
                _ => panic!("expected sphere"),
            })
            .collect();
        v_radii.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert!(
            v_radii[2] > v_radii[0] * 1.5,
            "expected varied target sizes when varied_target_sizes=true, got {v_radii:?}"
        );
    }

    #[test]
    fn distance_override_scales_gridshot_and_tracking_from_5m_to_80m() {
        for dist_m in [5.0_f64, 25.0, 60.0, 80.0] {
            let engine = ScenarioEngine::new(ScenarioConfig {
                kind: ScenarioKind::Gridshot,
                seed: 12,
                distance_override_m: Some(dist_m),
                size_tier: TargetSizeTier::Large,
                ..ScenarioConfig::default()
            });
            assert_eq!(engine.targets().len(), 3);
            let depth = engine.effective_arena_depth();
            assert!((depth.nominal_distance_m - dist_m).abs() < 1e-6);
            assert!(depth.arena_bounds_min[2] <= -(dist_m as f32 + 5.0));
            for t in engine.targets() {
                let z_dist = -t.center().z;
                assert!(
                    (z_dist - dist_m).abs() < 1e-6,
                    "expected Gridshot target at {dist_m}m, got {z_dist}m"
                );
            }
        }
        // Tracking scenario also shifts cleanly to custom distance
        let track = ScenarioEngine::new(ScenarioConfig {
            kind: ScenarioKind::SlowStrafes,
            seed: 5,
            distance_override_m: Some(45.0),
            ..ScenarioConfig::default()
        });
        assert!((-track.targets()[0].center().z - 45.0).abs() < 1e-6);
    }
}
