//! Clean-room sensitivity conversion, FOV parity, ADS focal-length scaling, and
//! sensitivity randomization primitives.
//!
//! Informed by observed Aim Lab runtime configuration schemas (`WindowsPlayer_PlayerSettingsData.json`,
//! `SensData` in `Klutch.bytes`; `AimLab_tb.exe` and KovaaK's `FPSAimTrainer.exe` binaries were absent).

use rand::rngs::SmallRng;
use rand::{RngExt, SeedableRng};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

pub use crate::camera::{AdsScalingMode, FilmsFov, FilmsScale, REFERENCE_ASPECT_4_3, ResolvedFov};

pub const APP_YAW_DEG_PER_COUNT: f64 = 0.022;
pub const AIMLAB_YAW_DEG_PER_COUNT: f64 = 0.05;
pub const R6S_DEFAULT_MULTIPLIER: f64 = 0.02;
pub const R6S_RAD_PER_COUNT_UNIT: f64 = 0.0001;
pub const CM_PER_INCH: f64 = 2.54;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum GameId {
    Valorant,
    Overwatch,
    Cs2,
    ApexLegends,
    Quake,
    CallOfDuty,
    Fortnite,
    RainbowSixSiege { multiplier: f64 },
    Raw,
    AimLab,
}

impl GameId {
    pub const LEGACY_PRESETS_9: [GameId; 9] = [
        GameId::Valorant,
        GameId::Overwatch,
        GameId::Cs2,
        GameId::ApexLegends,
        GameId::Quake,
        GameId::CallOfDuty,
        GameId::Fortnite,
        GameId::RainbowSixSiege {
            multiplier: R6S_DEFAULT_MULTIPLIER,
        },
        GameId::Raw,
    ];

    pub const ALL_PRESETS: [GameId; 10] = [
        GameId::Valorant,
        GameId::Overwatch,
        GameId::Cs2,
        GameId::ApexLegends,
        GameId::Quake,
        GameId::CallOfDuty,
        GameId::Fortnite,
        GameId::RainbowSixSiege {
            multiplier: R6S_DEFAULT_MULTIPLIER,
        },
        GameId::Raw,
        GameId::AimLab,
    ];

    pub fn yaw_deg_per_count(&self) -> f64 {
        match *self {
            GameId::Valorant => 0.07,
            GameId::Overwatch => 0.0066,
            GameId::CallOfDuty => 0.0066,
            GameId::Cs2 | GameId::ApexLegends | GameId::Quake | GameId::Raw => 0.022,
            GameId::Fortnite => 1.0 / 180.0,
            GameId::RainbowSixSiege { multiplier } => {
                if multiplier.is_finite() && multiplier > 0.0 {
                    (R6S_RAD_PER_COUNT_UNIT * 180.0 / std::f64::consts::PI)
                        * (multiplier / R6S_DEFAULT_MULTIPLIER)
                } else {
                    0.0
                }
            }
            GameId::AimLab => AIMLAB_YAW_DEG_PER_COUNT,
        }
    }

    pub fn conversion_factor(&self) -> f64 {
        self.yaw_deg_per_count() / APP_YAW_DEG_PER_COUNT
    }

    pub fn is_valid(&self) -> bool {
        !matches!(
            self,
            GameId::RainbowSixSiege { multiplier }
                if !multiplier.is_finite() || *multiplier <= 0.0
        )
    }

    pub fn cli_name(&self) -> &'static str {
        match self {
            GameId::Valorant => "valorant",
            GameId::Overwatch => "overwatch",
            GameId::Cs2 => "cs2",
            GameId::ApexLegends => "apex",
            GameId::Quake => "quake",
            GameId::CallOfDuty => "cod",
            GameId::Fortnite => "fortnite",
            GameId::RainbowSixSiege { .. } => "r6s",
            GameId::Raw => "raw",
            GameId::AimLab => "aimlab",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            GameId::Valorant => "Valorant",
            GameId::Overwatch => "Overwatch 2",
            GameId::Cs2 => "CS2",
            GameId::ApexLegends => "Apex Legends",
            GameId::Quake => "Quake",
            GameId::CallOfDuty => "Call of Duty",
            GameId::Fortnite => "Fortnite (%)",
            GameId::RainbowSixSiege { .. } => "Rainbow Six Siege",
            GameId::Raw => "Raw",
            GameId::AimLab => "Aim Lab",
        }
    }

    pub fn parse_cli(s: &str, r6_multiplier: Option<f64>) -> Result<Self, SensitivityError> {
        let normalized = s.trim().to_ascii_lowercase();
        match normalized.as_str() {
            "valorant" | "val" => Ok(GameId::Valorant),
            "overwatch" | "ow" | "ow2" | "overwatch2" => Ok(GameId::Overwatch),
            "cs2" | "csgo" | "cs" => Ok(GameId::Cs2),
            "apex" | "apexlegends" | "apex_legends" | "apex-legends" => Ok(GameId::ApexLegends),
            "quake" => Ok(GameId::Quake),
            "cod" | "callofduty" | "call_of_duty" | "call-of-duty" | "warzone" => {
                Ok(GameId::CallOfDuty)
            }
            "fortnite" | "fn" => Ok(GameId::Fortnite),
            "r6s" | "r6" | "rainbowsixsiege" | "rainbow_six_siege" | "rainbow-six-siege"
            | "siege" => {
                let mult = r6_multiplier.unwrap_or(R6S_DEFAULT_MULTIPLIER);
                if !mult.is_finite() || mult <= 0.0 {
                    return Err(SensitivityError::InvalidR6Multiplier(mult));
                }
                Ok(GameId::RainbowSixSiege { multiplier: mult })
            }
            "raw" | "native" => Ok(GameId::Raw),
            "aimlab" | "aim_lab" | "aim-lab" | "aimlabs" => Ok(GameId::AimLab),
            _ => Err(SensitivityError::UnknownGame(s.trim().to_string())),
        }
    }
}

impl FromStr for GameId {
    type Err = SensitivityError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse_cli(s, None)
    }
}

impl fmt::Display for GameId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GameId::RainbowSixSiege { multiplier }
                if (*multiplier - R6S_DEFAULT_MULTIPLIER).abs() > 1e-12 =>
            {
                write!(f, "Rainbow Six Siege (mult={multiplier})")
            }
            _ => f.write_str(self.display_name()),
        }
    }
}

fn default_zoom_fov_deg() -> f64 {
    70.0
}

fn default_true() -> bool {
    true
}

fn default_one() -> f64 {
    1.0
}

fn default_rand_std_dev() -> f64 {
    0.15
}

fn default_rand_min() -> f64 {
    0.5
}

fn default_rand_max() -> f64 {
    1.5
}

fn default_rand_interval() -> f64 {
    1.5
}

fn default_rand_seed() -> u64 {
    42
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct AdsConfig {
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_zoom_fov_deg")]
    pub zoom_fov_deg: f64,
    #[serde(default)]
    pub ads_sens_x: Option<f64>,
    #[serde(default)]
    pub ads_sens_y: Option<f64>,
    #[serde(default = "default_true")]
    pub focal_length_scaling: bool,
    #[serde(default = "default_one")]
    pub ads_multiplier: f64,
}

impl Default for AdsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            zoom_fov_deg: default_zoom_fov_deg(),
            ads_sens_x: None,
            ads_sens_y: None,
            focal_length_scaling: true,
            ads_multiplier: 1.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SensitivityRandomizerConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_rand_std_dev")]
    pub std_dev: f64,
    #[serde(default = "default_rand_min")]
    pub min_multiplier: f64,
    #[serde(default = "default_rand_max")]
    pub max_multiplier: f64,
    #[serde(default = "default_rand_interval")]
    pub interval_secs: f64,
    #[serde(default = "default_rand_seed")]
    pub seed: u64,
}

impl Default for SensitivityRandomizerConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            std_dev: default_rand_std_dev(),
            min_multiplier: default_rand_min(),
            max_multiplier: default_rand_max(),
            interval_secs: default_rand_interval(),
            seed: default_rand_seed(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct SensitivityRandomizer {
    config: SensitivityRandomizerConfig,
    rng: SmallRng,
    current_multiplier: f64,
    elapsed_in_interval_secs: f64,
}

impl SensitivityRandomizer {
    pub fn new(config: SensitivityRandomizerConfig) -> Self {
        let mut r = Self {
            config,
            rng: SmallRng::seed_from_u64(config.seed),
            current_multiplier: 1.0,
            elapsed_in_interval_secs: 0.0,
        };
        if r.config.enabled {
            r.sample_next();
        }
        r
    }

    pub fn config(&self) -> &SensitivityRandomizerConfig {
        &self.config
    }

    pub fn set_config(&mut self, config: SensitivityRandomizerConfig) {
        let seed_changed = self.config.seed != config.seed;
        let enabled_now = !self.config.enabled && config.enabled;
        self.config = config;
        if seed_changed {
            self.rng = SmallRng::seed_from_u64(config.seed);
            self.elapsed_in_interval_secs = 0.0;
        }
        if !self.config.enabled {
            self.current_multiplier = 1.0;
            self.elapsed_in_interval_secs = 0.0;
        } else if enabled_now || seed_changed {
            self.sample_next();
        } else {
            let (lo, hi) = self.sanitized_bounds();
            let base = if self.current_multiplier.is_finite() {
                self.current_multiplier
            } else {
                1.0
            };
            self.current_multiplier = base.clamp(lo, hi);
        }
    }

    pub fn reset(&mut self) {
        self.rng = SmallRng::seed_from_u64(self.config.seed);
        self.elapsed_in_interval_secs = 0.0;
        if self.config.enabled {
            self.sample_next();
        } else {
            self.current_multiplier = 1.0;
        }
    }

    pub fn current_multiplier(&self) -> f64 {
        if self.config.enabled {
            self.current_multiplier
        } else {
            1.0
        }
    }

    pub fn tick(&mut self, dt_secs: f64) -> f64 {
        if !self.config.enabled {
            return 1.0;
        }
        if !dt_secs.is_finite() || dt_secs <= 0.0 {
            return self.current_multiplier;
        }
        let interval = if self.config.interval_secs.is_finite() && self.config.interval_secs > 0.0 {
            self.config.interval_secs
        } else {
            default_rand_interval()
        };
        self.elapsed_in_interval_secs += dt_secs;
        if self.elapsed_in_interval_secs >= interval {
            self.elapsed_in_interval_secs %= interval;
            self.sample_next();
        }
        self.current_multiplier
    }

    fn sanitized_bounds(&self) -> (f64, f64) {
        let lo = if self.config.min_multiplier.is_finite() && self.config.min_multiplier > 0.0 {
            self.config.min_multiplier
        } else {
            default_rand_min()
        };
        let hi = if self.config.max_multiplier.is_finite() && self.config.max_multiplier >= lo {
            self.config.max_multiplier
        } else {
            lo.max(default_rand_max())
        };
        (lo, hi)
    }

    fn sample_next(&mut self) {
        let u1 = self.rng.random_range(1e-12_f64..1.0_f64);
        let u2 = self.rng.random_range(0.0_f64..std::f64::consts::TAU);
        let z = (-2.0 * u1.ln()).sqrt() * u2.cos();
        let (lo, hi) = self.sanitized_bounds();
        let std_dev = if self.config.std_dev.is_finite() && self.config.std_dev >= 0.0 {
            self.config.std_dev
        } else {
            default_rand_std_dev()
        };
        self.current_multiplier = (1.0 + z * std_dev).clamp(lo, hi);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SensitivityConfig {
    pub game: GameId,
    pub in_game_sens: f64,
    pub dpi: f64,
    /// Horizontal 16:9 FOV in degrees (matches Valorant/Overwatch 103.0 convention).
    pub fov_deg: f64,
    pub invert_y: bool,
    #[serde(default)]
    pub sens_x: Option<f64>,
    #[serde(default)]
    pub sens_y: Option<f64>,
    #[serde(default)]
    pub ads: AdsConfig,
    #[serde(default)]
    pub randomizer: SensitivityRandomizerConfig,
}

impl Default for SensitivityConfig {
    fn default() -> Self {
        Self {
            game: GameId::Valorant,
            in_game_sens: 0.35,
            dpi: 800.0,
            fov_deg: 103.0,
            invert_y: false,
            sens_x: None,
            sens_y: None,
            ads: AdsConfig::default(),
            randomizer: SensitivityRandomizerConfig::default(),
        }
    }
}

impl SensitivityConfig {
    pub fn try_new(
        game: GameId,
        in_game_sens: f64,
        dpi: f64,
        fov_deg: f64,
        invert_y: bool,
    ) -> Result<Self, SensitivityError> {
        let cfg = Self {
            game,
            in_game_sens,
            dpi,
            fov_deg,
            invert_y,
            ..Self::default()
        };
        cfg.validate()?;
        Ok(cfg)
    }

    pub fn validate(&self) -> Result<(), SensitivityError> {
        if let GameId::RainbowSixSiege { multiplier } = self.game
            && (!multiplier.is_finite() || multiplier <= 0.0)
        {
            return Err(SensitivityError::InvalidR6Multiplier(multiplier));
        }
        if !self.in_game_sens.is_finite() || self.in_game_sens <= 0.0 {
            return Err(SensitivityError::InvalidInGameSens(self.in_game_sens));
        }
        if let Some(sx) = self.sens_x
            && (!sx.is_finite() || sx <= 0.0)
        {
            return Err(SensitivityError::InvalidInGameSens(sx));
        }
        if let Some(sy) = self.sens_y
            && (!sy.is_finite() || sy <= 0.0)
        {
            return Err(SensitivityError::InvalidInGameSens(sy));
        }
        if !self.dpi.is_finite() || self.dpi <= 0.0 {
            return Err(SensitivityError::InvalidDpi(self.dpi));
        }
        if !self.fov_deg.is_finite() || self.fov_deg <= 0.0 || self.fov_deg >= 180.0 {
            return Err(SensitivityError::InvalidFovDeg(self.fov_deg));
        }
        if !self.ads.zoom_fov_deg.is_finite()
            || self.ads.zoom_fov_deg <= 0.0
            || self.ads.zoom_fov_deg >= 180.0
        {
            return Err(SensitivityError::InvalidFovDeg(self.ads.zoom_fov_deg));
        }
        if let Some(ax) = self.ads.ads_sens_x
            && (!ax.is_finite() || ax <= 0.0)
        {
            return Err(SensitivityError::InvalidInGameSens(ax));
        }
        if let Some(ay) = self.ads.ads_sens_y
            && (!ay.is_finite() || ay <= 0.0)
        {
            return Err(SensitivityError::InvalidInGameSens(ay));
        }
        if !self.ads.ads_multiplier.is_finite() || self.ads.ads_multiplier <= 0.0 {
            return Err(SensitivityError::InvalidAdsMultiplier(
                self.ads.ads_multiplier,
            ));
        }
        if !self.randomizer.std_dev.is_finite() || self.randomizer.std_dev < 0.0 {
            return Err(SensitivityError::InvalidRandomizer(format!(
                "invalid randomizer std_dev {}: must be finite and >= 0",
                self.randomizer.std_dev
            )));
        }
        if !self.randomizer.min_multiplier.is_finite() || self.randomizer.min_multiplier <= 0.0 {
            return Err(SensitivityError::InvalidRandomizer(format!(
                "invalid randomizer min_multiplier {}: must be finite and > 0",
                self.randomizer.min_multiplier
            )));
        }
        if !self.randomizer.max_multiplier.is_finite()
            || self.randomizer.max_multiplier < self.randomizer.min_multiplier
        {
            return Err(SensitivityError::InvalidRandomizer(format!(
                "invalid randomizer max_multiplier {}: must be >= min_multiplier",
                self.randomizer.max_multiplier
            )));
        }
        if !self.randomizer.interval_secs.is_finite() || self.randomizer.interval_secs <= 0.0 {
            return Err(SensitivityError::InvalidRandomizer(format!(
                "invalid randomizer interval_secs {}: must be finite and > 0",
                self.randomizer.interval_secs
            )));
        }
        Ok(())
    }

    pub fn conversion_factor(&self) -> f64 {
        self.game.conversion_factor()
    }

    pub fn vertical_fov_deg(&self) -> f64 {
        crate::camera::horizontal_fov_deg_to_vertical_deg(
            self.fov_deg,
            crate::camera::REFERENCE_ASPECT_16_9,
        )
    }

    pub fn active_fov_deg(&self, ads_active: bool) -> f64 {
        if ads_active && self.ads.enabled {
            self.ads.zoom_fov_deg
        } else {
            self.fov_deg
        }
    }

    pub fn effective_sens_x(&self) -> f64 {
        self.sens_x.unwrap_or(self.in_game_sens)
    }

    pub fn effective_sens_y(&self) -> f64 {
        self.sens_y.unwrap_or(self.in_game_sens)
    }

    pub fn app_sensitivity(&self) -> f64 {
        if self.in_game_sens.is_finite() && self.in_game_sens > 0.0 {
            self.in_game_sens * self.conversion_factor()
        } else {
            0.0
        }
    }

    pub fn app_sensitivity_x(&self) -> f64 {
        let sx = self.effective_sens_x();
        if sx.is_finite() && sx > 0.0 {
            sx * self.conversion_factor()
        } else {
            0.0
        }
    }

    pub fn app_sensitivity_y(&self) -> f64 {
        let sy = self.effective_sens_y();
        if sy.is_finite() && sy > 0.0 {
            sy * self.conversion_factor()
        } else {
            0.0
        }
    }

    pub fn app_sensitivity_xy(&self, ads_active: bool, randomizer_mult: f64) -> (f64, f64) {
        let mode = if self.ads.focal_length_scaling {
            Some(AdsScalingMode::FocalLength)
        } else {
            None
        };
        self.app_sensitivity_xy_with_mode(
            ads_active,
            randomizer_mult,
            mode,
            crate::camera::REFERENCE_ASPECT_16_9,
        )
    }

    pub fn app_sensitivity_xy_with_mode(
        &self,
        ads_active: bool,
        randomizer_mult: f64,
        mode: Option<AdsScalingMode>,
        aspect: f64,
    ) -> (f64, f64) {
        let mult = if randomizer_mult.is_finite() && randomizer_mult > 0.0 {
            randomizer_mult
        } else {
            1.0
        };
        let conv = self.conversion_factor();
        if !ads_active || !self.ads.enabled {
            let sx = self.effective_sens_x();
            let sy = self.effective_sens_y();
            let out_x = if sx.is_finite() && sx > 0.0 {
                sx * conv * mult
            } else {
                0.0
            };
            let out_y = if sy.is_finite() && sy > 0.0 {
                sy * conv * mult
            } else {
                0.0
            };
            return (out_x, out_y);
        }

        let sx = self
            .ads
            .ads_sens_x
            .unwrap_or_else(|| self.effective_sens_x());
        let sy = self
            .ads
            .ads_sens_y
            .unwrap_or_else(|| self.effective_sens_y());
        let zoom_scale = match mode {
            Some(m) => m.zoom_scale(self.fov_deg, self.ads.zoom_fov_deg, aspect),
            None => 1.0,
        };
        let ads_mult = if self.ads.ads_multiplier.is_finite() && self.ads.ads_multiplier > 0.0 {
            self.ads.ads_multiplier
        } else {
            1.0
        };
        let scale = conv * ads_mult * zoom_scale * mult;
        let out_x = if sx.is_finite() && sx > 0.0 {
            sx * scale
        } else {
            0.0
        };
        let out_y = if sy.is_finite() && sy > 0.0 {
            sy * scale
        } else {
            0.0
        };
        (out_x, out_y)
    }

    pub fn deg_per_count(&self) -> f64 {
        self.app_sensitivity() * APP_YAW_DEG_PER_COUNT
    }

    pub fn deg_per_count_xy(&self, ads_active: bool, randomizer_mult: f64) -> (f64, f64) {
        let (ax, ay) = self.app_sensitivity_xy(ads_active, randomizer_mult);
        (ax * APP_YAW_DEG_PER_COUNT, ay * APP_YAW_DEG_PER_COUNT)
    }

    pub fn rad_per_count(&self) -> f64 {
        self.deg_per_count().to_radians()
    }

    pub fn rad_per_count_xy(&self, ads_active: bool, randomizer_mult: f64) -> (f64, f64) {
        let (dx, dy) = self.deg_per_count_xy(ads_active, randomizer_mult);
        (dx.to_radians(), dy.to_radians())
    }

    pub fn cm_per_360(&self) -> f64 {
        self.cm_per_360_x()
    }

    pub fn cm_per_360_x(&self) -> f64 {
        let (dpc_x, _) = self.deg_per_count_xy(false, 1.0);
        if dpc_x > 0.0 && self.dpi.is_finite() && self.dpi > 0.0 {
            let result = (360.0 / (self.dpi * dpc_x)) * CM_PER_INCH;
            if result.is_finite() { result } else { 0.0 }
        } else {
            0.0
        }
    }

    pub fn cm_per_360_y(&self) -> f64 {
        let (_, dpc_y) = self.deg_per_count_xy(false, 1.0);
        if dpc_y > 0.0 && self.dpi.is_finite() && self.dpi > 0.0 {
            let result = (360.0 / (self.dpi * dpc_y)) * CM_PER_INCH;
            if result.is_finite() { result } else { 0.0 }
        } else {
            0.0
        }
    }

    pub fn try_cm_per_360(&self) -> Result<f64, SensitivityError> {
        self.validate()?;
        Ok(self.cm_per_360())
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OpticPreset {
    pub optic: &'static str,
    pub zoom_factor: f64,
    pub multiplier: f64,
}

pub const VALORANT_OPTIC_PRESETS: [OpticPreset; 6] = [
    OpticPreset {
        optic: "1.15x",
        zoom_factor: 1.15,
        multiplier: 0.908,
    },
    OpticPreset {
        optic: "1.25x",
        zoom_factor: 1.25,
        multiplier: 0.870,
    },
    OpticPreset {
        optic: "1.5x",
        zoom_factor: 1.5,
        multiplier: 0.815,
    },
    OpticPreset {
        optic: "2.5x",
        zoom_factor: 2.5,
        multiplier: 0.747,
    },
    OpticPreset {
        optic: "3.5x",
        zoom_factor: 3.5,
        multiplier: 0.731,
    },
    OpticPreset {
        optic: "5.0x",
        zoom_factor: 5.0,
        multiplier: 0.723,
    },
];

pub const OW2_OPTIC_PRESETS: [OpticPreset; 2] = [
    OpticPreset {
        optic: "Widow/Ana (30 vML)",
        zoom_factor: 30.0,
        multiplier: 37.89,
    },
    OpticPreset {
        optic: "Ashe (40 vML)",
        zoom_factor: 40.0,
        multiplier: 51.47,
    },
];

pub const FORTNITE_OPTIC_PRESETS: [OpticPreset; 2] = [
    OpticPreset {
        optic: "ScopedAR",
        zoom_factor: 0.5,
        multiplier: 0.5,
    },
    OpticPreset {
        optic: "Sniper",
        zoom_factor: 0.1875,
        multiplier: 0.1875,
    },
];

pub fn valorant_optic_multiplier(zoom_factor: f64) -> Option<f64> {
    VALORANT_OPTIC_PRESETS
        .iter()
        .find(|p| (p.zoom_factor - zoom_factor).abs() <= 1e-6)
        .map(|p| p.multiplier)
}

pub fn ow2_optic_relative_aim_pct(optic_or_vfov: &str) -> Option<f64> {
    let norm = optic_or_vfov.trim().to_ascii_lowercase();
    if norm.contains("widow") || norm.contains("ana") || norm.contains("30") {
        Some(37.89)
    } else if norm.contains("ashe") || norm.contains("40") {
        Some(51.47)
    } else {
        None
    }
}

pub fn fortnite_optic_multiplier(optic_name: &str) -> Option<f64> {
    let norm = optic_name
        .trim()
        .to_ascii_lowercase()
        .replace([' ', '_', '-'], "");
    if norm.contains("scopedar") {
        Some(0.5)
    } else if norm.contains("sniper") {
        Some(0.1875)
    } else {
        None
    }
}

pub fn verified_optic_presets(game: GameId) -> &'static [OpticPreset] {
    match game {
        GameId::Valorant => &VALORANT_OPTIC_PRESETS,
        GameId::Overwatch => &OW2_OPTIC_PRESETS,
        GameId::Fortnite => &FORTNITE_OPTIC_PRESETS,
        _ => &[],
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FovRuleConfig {
    #[serde(rename = "FILMS", alias = "films")]
    pub films: String,
    #[serde(rename = "SliderMin", alias = "slider_min", default)]
    pub slider_min: f64,
    #[serde(rename = "SliderMax", alias = "slider_max", default)]
    pub slider_max: f64,
}

impl FovRuleConfig {
    pub fn parse_films(&self) -> Result<FilmsFov, SensitivityError> {
        FilmsFov::parse(&self.films).map_err(SensitivityError::InvalidFilmsFov)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SensRuleConfig {
    #[serde(rename = "IncrementFormula", alias = "increment_formula")]
    pub increment_formula: String,
}

impl SensRuleConfig {
    pub fn eval(&self, sens: f64, fov: f64) -> Result<f64, SensitivityError> {
        eval_sens_formula(&self.increment_formula, sens, fov)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FovSensScaleConfig {
    #[serde(rename = "ScaleName", alias = "scale_name")]
    pub scale_name: String,
    #[serde(rename = "FOV", alias = "fov")]
    pub fov: FovRuleConfig,
    #[serde(rename = "Sens", alias = "sens")]
    pub sens: SensRuleConfig,
}

pub fn parse_fov_sens_config_personal(
    json: &str,
) -> Result<Vec<FovSensScaleConfig>, SensitivityError> {
    let val: serde_json::Value =
        serde_json::from_str(json).map_err(|e| SensitivityError::InvalidJson(e.to_string()))?;
    match val {
        serde_json::Value::Array(_) => {
            serde_json::from_value(val).map_err(|e| SensitivityError::InvalidJson(e.to_string()))
        }
        serde_json::Value::Object(ref map) => {
            if map.contains_key("ScaleName") || map.contains_key("scale_name") {
                let single: FovSensScaleConfig = serde_json::from_value(val)
                    .map_err(|e| SensitivityError::InvalidJson(e.to_string()))?;
                Ok(vec![single])
            } else if let Some(arr) = map.values().find(|v| v.is_array()) {
                serde_json::from_value(arr.clone())
                    .map_err(|e| SensitivityError::InvalidJson(e.to_string()))
            } else {
                Err(SensitivityError::InvalidJson(
                    "expected FovSensConfigPersonal object or array".to_string(),
                ))
            }
        }
        _ => Err(SensitivityError::InvalidJson(
            "expected JSON object or array".to_string(),
        )),
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum FormulaToken {
    Number(f64),
    Sens,
    Fov,
    Pi,
    Plus,
    Minus,
    Star,
    Slash,
    Caret,
    LParen,
    RParen,
}

fn tokenize_formula(input: &str) -> Result<Vec<FormulaToken>, SensitivityError> {
    let bytes = input.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        match b {
            b'+' => {
                tokens.push(FormulaToken::Plus);
                i += 1;
            }
            b'-' => {
                tokens.push(FormulaToken::Minus);
                i += 1;
            }
            b'*' => {
                tokens.push(FormulaToken::Star);
                i += 1;
            }
            b'/' => {
                tokens.push(FormulaToken::Slash);
                i += 1;
            }
            b'^' => {
                tokens.push(FormulaToken::Caret);
                i += 1;
            }
            b'(' => {
                tokens.push(FormulaToken::LParen);
                i += 1;
            }
            b')' => {
                tokens.push(FormulaToken::RParen);
                i += 1;
            }
            b'0'..=b'9' | b'.' => {
                let start = i;
                while i < bytes.len() && (bytes[i].is_ascii_digit() || bytes[i] == b'.') {
                    i += 1;
                }
                if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
                    i += 1;
                    if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
                        i += 1;
                    }
                    while i < bytes.len() && bytes[i].is_ascii_digit() {
                        i += 1;
                    }
                }
                let s = &input[start..i];
                let val = s.parse::<f64>().map_err(|_| {
                    SensitivityError::InvalidFormula(format!("invalid number '{s}'"))
                })?;
                tokens.push(FormulaToken::Number(val));
            }
            b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
                let start = i;
                while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                    i += 1;
                }
                let ident = &input[start..i];
                match ident.to_ascii_lowercase().as_str() {
                    "sens" => tokens.push(FormulaToken::Sens),
                    "fov" => tokens.push(FormulaToken::Fov),
                    "_pi" | "pi" => tokens.push(FormulaToken::Pi),
                    _ => {
                        return Err(SensitivityError::InvalidFormula(format!(
                            "unknown identifier '{ident}'"
                        )));
                    }
                }
            }
            _ => {
                return Err(SensitivityError::InvalidFormula(format!(
                    "unexpected character '{}'",
                    b as char
                )));
            }
        }
    }
    Ok(tokens)
}

const MAX_FORMULA_DEPTH: usize = 128;

struct FormulaParser<'a> {
    tokens: &'a [FormulaToken],
    pos: usize,
    depth: usize,
    sens: f64,
    fov: f64,
}

impl<'a> FormulaParser<'a> {
    fn peek(&self) -> Option<FormulaToken> {
        self.tokens.get(self.pos).copied()
    }

    fn parse_expr(&mut self) -> Result<f64, SensitivityError> {
        let mut lhs = self.parse_term()?;
        while let Some(tok) = self.peek() {
            match tok {
                FormulaToken::Plus => {
                    self.pos += 1;
                    lhs += self.parse_term()?;
                }
                FormulaToken::Minus => {
                    self.pos += 1;
                    lhs -= self.parse_term()?;
                }
                _ => break,
            }
        }
        Ok(lhs)
    }

    fn parse_term(&mut self) -> Result<f64, SensitivityError> {
        let mut lhs = self.parse_unary()?;
        while let Some(tok) = self.peek() {
            match tok {
                FormulaToken::Star => {
                    self.pos += 1;
                    lhs *= self.parse_unary()?;
                }
                FormulaToken::Slash => {
                    self.pos += 1;
                    let rhs = self.parse_unary()?;
                    if rhs == 0.0 {
                        return Err(SensitivityError::InvalidFormula(
                            "division by zero".to_string(),
                        ));
                    }
                    lhs /= rhs;
                }
                _ => break,
            }
        }
        Ok(lhs)
    }

    fn enter_depth(&mut self) -> Result<(), SensitivityError> {
        if self.depth >= MAX_FORMULA_DEPTH {
            return Err(SensitivityError::InvalidFormula(
                "formula recursion depth exceeded".to_string(),
            ));
        }
        self.depth += 1;
        Ok(())
    }

    fn parse_unary(&mut self) -> Result<f64, SensitivityError> {
        match self.peek() {
            Some(FormulaToken::Plus) => {
                self.enter_depth()?;
                self.pos += 1;
                let res = self.parse_unary();
                self.depth -= 1;
                res
            }
            Some(FormulaToken::Minus) => {
                self.enter_depth()?;
                self.pos += 1;
                let res = self.parse_unary()?;
                self.depth -= 1;
                Ok(-res)
            }
            _ => self.parse_power(),
        }
    }

    fn parse_power(&mut self) -> Result<f64, SensitivityError> {
        let base = self.parse_primary()?;
        if matches!(self.peek(), Some(FormulaToken::Caret)) {
            self.pos += 1;
            let exp = self.parse_unary()?;
            Ok(base.powf(exp))
        } else {
            Ok(base)
        }
    }

    fn parse_primary(&mut self) -> Result<f64, SensitivityError> {
        match self.peek() {
            Some(FormulaToken::Number(v)) => {
                self.pos += 1;
                Ok(v)
            }
            Some(FormulaToken::Sens) => {
                self.pos += 1;
                Ok(self.sens)
            }
            Some(FormulaToken::Fov) => {
                self.pos += 1;
                Ok(self.fov)
            }
            Some(FormulaToken::Pi) => {
                self.pos += 1;
                Ok(std::f64::consts::PI)
            }
            Some(FormulaToken::LParen) => {
                self.enter_depth()?;
                self.pos += 1;
                let inner = self.parse_expr()?;
                self.depth -= 1;
                if !matches!(self.peek(), Some(FormulaToken::RParen)) {
                    return Err(SensitivityError::InvalidFormula(
                        "missing closing ')'".to_string(),
                    ));
                }
                self.pos += 1;
                Ok(inner)
            }
            _ => Err(SensitivityError::InvalidFormula(
                "unexpected token in expression".to_string(),
            )),
        }
    }
}

pub fn eval_sens_formula(formula: &str, sens: f64, fov: f64) -> Result<f64, SensitivityError> {
    if !sens.is_finite() || !fov.is_finite() {
        return Err(SensitivityError::InvalidFormula(
            "Sens and FOV must be finite".to_string(),
        ));
    }
    let tokens = tokenize_formula(formula)?;
    if tokens.is_empty() {
        return Err(SensitivityError::InvalidFormula(
            "empty formula".to_string(),
        ));
    }
    let mut parser = FormulaParser {
        tokens: &tokens,
        pos: 0,
        depth: 0,
        sens,
        fov,
    };
    let val = parser.parse_expr()?;
    if parser.pos != tokens.len() {
        return Err(SensitivityError::InvalidFormula(
            "unexpected trailing tokens".to_string(),
        ));
    }
    if !val.is_finite() {
        return Err(SensitivityError::InvalidFormula(
            "formula evaluated to non-finite value".to_string(),
        ));
    }
    Ok(val)
}

#[derive(Debug, Clone, PartialEq)]
pub enum SensitivityError {
    InvalidInGameSens(f64),
    InvalidDpi(f64),
    InvalidFovDeg(f64),
    InvalidR6Multiplier(f64),
    InvalidAdsMultiplier(f64),
    InvalidRandomizer(String),
    UnknownGame(String),
    InvalidFilmsFov(String),
    InvalidFormula(String),
    InvalidJson(String),
}

impl fmt::Display for SensitivityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SensitivityError::InvalidInGameSens(v) => {
                write!(f, "invalid in-game sensitivity {v}: must be finite and > 0")
            }
            SensitivityError::InvalidDpi(v) => {
                write!(f, "invalid DPI {v}: must be finite and > 0")
            }
            SensitivityError::InvalidFovDeg(v) => {
                write!(f, "invalid FOV {v} deg: must be finite and in (0, 180)")
            }
            SensitivityError::InvalidR6Multiplier(v) => {
                write!(f, "invalid R6S multiplier {v}: must be finite and > 0")
            }
            SensitivityError::InvalidAdsMultiplier(v) => {
                write!(f, "invalid ADS multiplier {v}: must be finite and > 0")
            }
            SensitivityError::InvalidRandomizer(msg) => f.write_str(msg),
            SensitivityError::UnknownGame(s) => write!(f, "unknown game preset: '{s}'"),
            SensitivityError::InvalidFilmsFov(msg)
            | SensitivityError::InvalidFormula(msg)
            | SensitivityError::InvalidJson(msg) => f.write_str(msg),
        }
    }
}

impl std::error::Error for SensitivityError {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::Camera;
    use glam::DVec3;

    fn assert_close(actual: f64, expected: f64, tol: f64, ctx: &str) {
        assert!(
            (actual - expected).abs() <= tol,
            "{ctx}: expected {expected}, got {actual} (diff = {})",
            (actual - expected).abs()
        );
    }

    #[test]
    fn all_9_games_yaw_and_conversion_factors() {
        let r6s_default_yaw = R6S_RAD_PER_COUNT_UNIT * 180.0 / std::f64::consts::PI;
        let r6s_custom_mult = 0.00223;
        let r6s_custom_yaw = r6s_default_yaw * (r6s_custom_mult / R6S_DEFAULT_MULTIPLIER);

        let cases = [
            (GameId::Valorant, 0.07, 0.07 / APP_YAW_DEG_PER_COUNT),
            (GameId::Overwatch, 0.0066, 0.3),
            (GameId::CallOfDuty, 0.0066, 0.3),
            (GameId::Cs2, 0.022, 1.0),
            (GameId::ApexLegends, 0.022, 1.0),
            (GameId::Quake, 0.022, 1.0),
            (GameId::Raw, 0.022, 1.0),
            (
                GameId::Fortnite,
                1.0 / 180.0,
                (1.0 / 180.0) / APP_YAW_DEG_PER_COUNT,
            ),
            (
                GameId::RainbowSixSiege {
                    multiplier: R6S_DEFAULT_MULTIPLIER,
                },
                r6s_default_yaw,
                r6s_default_yaw / APP_YAW_DEG_PER_COUNT,
            ),
            (
                GameId::RainbowSixSiege {
                    multiplier: r6s_custom_mult,
                },
                r6s_custom_yaw,
                r6s_custom_yaw / APP_YAW_DEG_PER_COUNT,
            ),
            (
                GameId::AimLab,
                AIMLAB_YAW_DEG_PER_COUNT,
                AIMLAB_YAW_DEG_PER_COUNT / APP_YAW_DEG_PER_COUNT,
            ),
        ];

        for (game, exp_yaw, exp_factor) in cases {
            assert!(game.is_valid());
            assert_close(
                game.yaw_deg_per_count(),
                exp_yaw,
                1e-12,
                game.display_name(),
            );
            assert_close(
                game.conversion_factor(),
                exp_factor,
                1e-12,
                game.display_name(),
            );
        }
        assert_eq!(GameId::LEGACY_PRESETS_9.len(), 9);
        assert_eq!(GameId::ALL_PRESETS.len(), 10);
        assert_eq!(GameId::ALL_PRESETS[9], GameId::AimLab);
    }

    #[test]
    fn cm_per_360_reference_values() {
        let val = SensitivityConfig::try_new(GameId::Valorant, 0.3, 800.0, 103.0, false).unwrap();
        assert_close(
            val.cm_per_360(),
            54.42857142857143,
            1e-9,
            "Valorant 0.3 @ 800",
        );

        let ow = SensitivityConfig::try_new(GameId::Overwatch, 5.0, 800.0, 103.0, false).unwrap();
        assert_close(
            ow.cm_per_360(),
            34.63636363636363,
            1e-9,
            "Overwatch 5.0 @ 800",
        );

        let cs2 = SensitivityConfig::try_new(GameId::Cs2, 1.0, 800.0, 103.0, false).unwrap();
        assert_close(cs2.cm_per_360(), 51.95454545454545, 1e-9, "CS2 1.0 @ 800");

        let fn_cfg =
            SensitivityConfig::try_new(GameId::Fortnite, 10.0, 800.0, 103.0, false).unwrap();
        assert_close(fn_cfg.cm_per_360(), 20.574, 1e-9, "Fortnite 10% @ 800");
    }

    #[test]
    fn cross_game_equal_physical_displacement_invariance() {
        let r6s_default_yaw = R6S_RAD_PER_COUNT_UNIT * 180.0 / std::f64::consts::PI;
        let equivalents = [
            (GameId::Valorant, APP_YAW_DEG_PER_COUNT / 0.07),
            (GameId::Overwatch, APP_YAW_DEG_PER_COUNT / 0.0066),
            (GameId::CallOfDuty, APP_YAW_DEG_PER_COUNT / 0.0066),
            (GameId::Cs2, 1.0),
            (GameId::ApexLegends, 1.0),
            (GameId::Quake, 1.0),
            (GameId::Fortnite, APP_YAW_DEG_PER_COUNT * 180.0),
            (
                GameId::RainbowSixSiege {
                    multiplier: R6S_DEFAULT_MULTIPLIER,
                },
                APP_YAW_DEG_PER_COUNT / r6s_default_yaw,
            ),
            (GameId::Raw, 1.0),
        ];

        let expected_cm_360 = (360.0 / (800.0 * APP_YAW_DEG_PER_COUNT)) * CM_PER_INCH;
        let counts = 4000.0;
        let expected_yaw_deg = 88.0; // 4000 * 0.022

        for (game, in_game_sens) in equivalents {
            let cfg = SensitivityConfig::try_new(game, in_game_sens, 800.0, 103.0, false).unwrap();
            assert_close(cfg.app_sensitivity(), 1.0, 1e-12, game.cli_name());
            assert_close(
                cfg.deg_per_count(),
                APP_YAW_DEG_PER_COUNT,
                1e-12,
                game.cli_name(),
            );
            assert_close(
                cfg.rad_per_count(),
                APP_YAW_DEG_PER_COUNT.to_radians(),
                1e-12,
                game.cli_name(),
            );
            assert_close(
                cfg.try_cm_per_360().unwrap(),
                expected_cm_360,
                1e-9,
                game.cli_name(),
            );

            let mut cam = Camera::from_sensitivity_config(DVec3::new(0.0, 1.6, 0.0), &cfg);
            cam.apply_raw_mouse_delta(counts, 0.0, cfg.app_sensitivity());
            assert_close(
                cam.yaw_rad.to_degrees(),
                expected_yaw_deg,
                1e-9,
                game.cli_name(),
            );
        }
    }

    #[test]
    fn parse_cli_aliases_and_display() {
        assert_eq!(GameId::parse_cli("Val", None).unwrap(), GameId::Valorant);
        assert_eq!(GameId::parse_cli("ow2", None).unwrap(), GameId::Overwatch);
        assert_eq!(GameId::parse_cli("CSGO", None).unwrap(), GameId::Cs2);
        assert_eq!(
            GameId::parse_cli("apex-legends", None).unwrap(),
            GameId::ApexLegends
        );
        assert_eq!(GameId::parse_cli("quake", None).unwrap(), GameId::Quake);
        assert_eq!(
            GameId::parse_cli("warzone", None).unwrap(),
            GameId::CallOfDuty
        );
        assert_eq!(GameId::parse_cli("fn", None).unwrap(), GameId::Fortnite);
        assert_eq!(
            GameId::parse_cli("siege", Some(0.00223)).unwrap(),
            GameId::RainbowSixSiege {
                multiplier: 0.00223
            }
        );
        assert_eq!("native".parse::<GameId>().unwrap(), GameId::Raw);
        assert_eq!(GameId::Valorant.to_string(), "Valorant");
        assert!(
            GameId::RainbowSixSiege { multiplier: 0.01 }
                .to_string()
                .contains("0.01")
        );
        assert!(matches!(
            GameId::parse_cli("not_a_game", None),
            Err(SensitivityError::UnknownGame(_))
        ));
    }

    #[test]
    fn invalid_inputs_rejected_and_non_nan_accessors() {
        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(matches!(
                SensitivityConfig::try_new(GameId::Valorant, bad, 800.0, 103.0, false),
                Err(SensitivityError::InvalidInGameSens(_))
            ));
            assert!(matches!(
                SensitivityConfig::try_new(GameId::Valorant, 0.35, bad, 103.0, false),
                Err(SensitivityError::InvalidDpi(_))
            ));
            assert!(matches!(
                SensitivityConfig::try_new(
                    GameId::RainbowSixSiege { multiplier: bad },
                    10.0,
                    800.0,
                    103.0,
                    false
                ),
                Err(SensitivityError::InvalidR6Multiplier(_))
            ));
            assert!(matches!(
                GameId::parse_cli("r6s", Some(bad)),
                Err(SensitivityError::InvalidR6Multiplier(_))
            ));
        }

        for bad_fov in [0.0, -10.0, 180.0, 200.0, f64::NAN, f64::INFINITY] {
            assert!(matches!(
                SensitivityConfig::try_new(GameId::Valorant, 0.35, 800.0, bad_fov, false),
                Err(SensitivityError::InvalidFovDeg(_))
            ));
        }

        let invalid_cfg = SensitivityConfig {
            game: GameId::RainbowSixSiege {
                multiplier: f64::NAN,
            },
            in_game_sens: -2.0,
            dpi: f64::INFINITY,
            fov_deg: 0.0,
            invert_y: false,
            ..SensitivityConfig::default()
        };
        assert_eq!(invalid_cfg.conversion_factor(), 0.0);
        assert_eq!(invalid_cfg.app_sensitivity(), 0.0);
        assert_eq!(invalid_cfg.deg_per_count(), 0.0);
        assert_eq!(invalid_cfg.rad_per_count(), 0.0);
        assert_eq!(invalid_cfg.cm_per_360(), 0.0);
        assert!(invalid_cfg.try_cm_per_360().is_err());
    }

    #[test]
    fn aimlab_equivalence_xy_ads_focal_and_randomizer() {
        // Valorant 0.3 == Aim Lab 0.42 (0.07 / 0.05 = 1.4x)
        let val = SensitivityConfig::try_new(GameId::Valorant, 0.3, 800.0, 103.0, false).unwrap();
        let al = SensitivityConfig::try_new(GameId::AimLab, 0.42, 800.0, 103.0, false).unwrap();
        assert_close(val.cm_per_360(), al.cm_per_360(), 1e-9, "AimLab 1.4x match");
        assert_close(al.vertical_fov_deg(), 70.5328, 1e-3, "AimLab VFOV 16:9");

        // Independent X/Y sensitivity
        let mut xy_cfg = val;
        xy_cfg.sens_x = Some(0.4);
        xy_cfg.sens_y = Some(0.2);
        xy_cfg.validate().unwrap();
        let (ax, ay) = xy_cfg.app_sensitivity_xy(false, 1.0);
        assert_close(ax, 0.4 * val.conversion_factor(), 1e-12, "sens_x");
        assert_close(ay, 0.2 * val.conversion_factor(), 1e-12, "sens_y");
        let mut cam = Camera::from_sensitivity_config(DVec3::new(0.0, 1.6, 0.0), &xy_cfg);
        cam.apply_raw_mouse_delta_xy(100.0, -100.0, ax, ay);
        assert_close(cam.yaw_rad.to_degrees(), 100.0 * 0.4 * 0.07, 1e-9, "yaw X");
        assert_close(
            cam.pitch_rad.to_degrees(),
            100.0 * 0.2 * 0.07,
            1e-9,
            "pitch Y",
        );

        // ADS focal-length scaling
        xy_cfg.ads = AdsConfig {
            enabled: true,
            zoom_fov_deg: 60.0,
            ads_sens_x: Some(0.5),
            ads_sens_y: Some(0.5),
            focal_length_scaling: true,
            ads_multiplier: 1.0,
        };
        xy_cfg.validate().unwrap();
        let expected_focal = (30.0_f64.to_radians()).tan() / (51.5_f64.to_radians()).tan();
        let (ads_x, ads_y) = xy_cfg.app_sensitivity_xy(true, 1.0);
        assert_close(
            ads_x,
            0.5 * xy_cfg.conversion_factor() * expected_focal,
            1e-12,
            "ADS focal X",
        );
        assert_close(ads_x, ads_y, 1e-12, "ADS focal Y");

        // SensitivityRandomizer: off by default -> 1.0; enabled -> deterministic & bounded
        let mut rand_off = SensitivityRandomizer::new(SensitivityRandomizerConfig::default());
        assert_eq!(rand_off.current_multiplier(), 1.0);
        assert_eq!(rand_off.tick(5.0), 1.0);

        let rcfg = SensitivityRandomizerConfig {
            enabled: true,
            std_dev: 0.25,
            min_multiplier: 0.6,
            max_multiplier: 1.4,
            interval_secs: 0.5,
            seed: 1234,
        };
        let mut r1 = SensitivityRandomizer::new(rcfg);
        let mut r2 = SensitivityRandomizer::new(rcfg);
        for _ in 0..20 {
            let m1 = r1.tick(0.25);
            let m2 = r2.tick(0.25);
            assert_eq!(m1, m2);
            assert!((0.6..=1.4).contains(&m1), "multiplier out of bounds: {m1}");
        }
    }

    #[test]
    fn randomizer_set_config_handles_inverted_and_nan_bounds_without_panic() {
        let base_cfg = SensitivityRandomizerConfig {
            enabled: true,
            std_dev: 0.25,
            min_multiplier: 0.6,
            max_multiplier: 1.4,
            interval_secs: 0.5,
            seed: 12345,
        };
        let mut r = SensitivityRandomizer::new(base_cfg);

        // Inverted bounds while enabled and seed unchanged must not panic
        r.set_config(SensitivityRandomizerConfig {
            min_multiplier: 2.0,
            max_multiplier: 1.0,
            ..base_cfg
        });
        let m_inv = r.current_multiplier();
        assert!(m_inv.is_finite() && m_inv > 0.0);

        // NaN / Inf bounds while enabled and seed unchanged must not panic or yield NaN
        for (min_m, max_m) in [
            (f64::NAN, 1.2),
            (0.7, f64::NAN),
            (f64::NAN, f64::NAN),
            (f64::INFINITY, f64::NEG_INFINITY),
        ] {
            r.set_config(SensitivityRandomizerConfig {
                min_multiplier: min_m,
                max_multiplier: max_m,
                ..base_cfg
            });
            let m = r.current_multiplier();
            assert!(m.is_finite() && m > 0.0, "non-finite/non-pos mult: {m}");
            let ticked = r.tick(1.0);
            assert!(
                ticked.is_finite() && ticked > 0.0,
                "tick yielded invalid mult: {ticked}"
            );
        }
    }

    #[test]
    fn optic_tables_and_ads_scaling_mode_integration() {
        assert_close(
            valorant_optic_multiplier(1.15).unwrap(),
            0.908,
            1e-12,
            "val 1.15x",
        );
        assert_close(
            valorant_optic_multiplier(1.25).unwrap(),
            0.870,
            1e-12,
            "val 1.25x",
        );
        assert_close(
            valorant_optic_multiplier(1.5).unwrap(),
            0.815,
            1e-12,
            "val 1.5x",
        );
        assert_close(
            valorant_optic_multiplier(2.5).unwrap(),
            0.747,
            1e-12,
            "val 2.5x",
        );
        assert_close(
            valorant_optic_multiplier(3.5).unwrap(),
            0.731,
            1e-12,
            "val 3.5x",
        );
        assert_close(
            valorant_optic_multiplier(5.0).unwrap(),
            0.723,
            1e-12,
            "val 5.0x",
        );
        assert_eq!(ow2_optic_relative_aim_pct("Widow/Ana"), Some(37.89));
        assert_eq!(ow2_optic_relative_aim_pct("Ashe"), Some(51.47));
        assert_eq!(fortnite_optic_multiplier("ScopedAR"), Some(0.5));
        assert_eq!(fortnite_optic_multiplier("Sniper"), Some(0.1875));
        assert_eq!(verified_optic_presets(GameId::Valorant).len(), 6);

        let mut cfg = SensitivityConfig::try_new(GameId::Cs2, 2.0, 800.0, 90.0, false).unwrap();
        cfg.ads.zoom_fov_deg = 40.0;
        let (ax_zsr, _) = cfg.app_sensitivity_xy_with_mode(
            true,
            1.0,
            Some(AdsScalingMode::Cs2ZoomRatio(0.818933)),
            crate::camera::REFERENCE_ASPECT_16_9,
        );
        let (ax_md0, _) = cfg.app_sensitivity_xy_with_mode(
            true,
            1.0,
            Some(AdsScalingMode::MonitorDistanceV(0.0)),
            crate::camera::REFERENCE_ASPECT_16_9,
        );
        assert_close(ax_zsr, ax_md0, 1e-5, "CS2 ZSR 0.818933 matches MDV 0%");
    }

    #[test]
    fn fov_sens_config_personal_parser_and_formula_eval() {
        let json = r#"[
            {
                "ScaleName": "Valorant",
                "FOV": { "FILMS": "103 16MF9", "SliderMin": 70.0, "SliderMax": 120.0 },
                "Sens": { "IncrementFormula": "0.07 * Sens + (FOV - 103) * 0" }
            },
            {
                "ScaleName": "R6S",
                "FOV": { "FILMS": "90 vML", "SliderMin": 60.0, "SliderMax": 90.0 },
                "Sens": { "IncrementFormula": "0.0001 * (180 / _pi) * Sens" }
            }
        ]"#;
        let scales = parse_fov_sens_config_personal(json).unwrap();
        assert_eq!(scales.len(), 2);
        assert_eq!(scales[0].scale_name, "Valorant");
        let films = scales[0].fov.parse_films().unwrap();
        assert_eq!(films.scale, FilmsScale::SixteenByNineFill);
        assert_close(
            scales[0].sens.eval(0.5, 103.0).unwrap(),
            0.035,
            1e-12,
            "val formula",
        );

        let r6_deg = scales[1].sens.eval(10.0, 90.0).unwrap();
        assert_close(
            r6_deg,
            10.0 * 0.0001 * 180.0 / std::f64::consts::PI,
            1e-12,
            "r6s _pi",
        );

        // Precedence, unary -, power right-associativity, parens
        assert_close(
            eval_sens_formula("-2^2", 1.0, 90.0).unwrap(),
            -4.0,
            1e-12,
            "unary pow",
        );
        assert_close(
            eval_sens_formula("(-2)^2", 1.0, 90.0).unwrap(),
            4.0,
            1e-12,
            "paren pow",
        );
        assert_close(
            eval_sens_formula("2^3^2", 1.0, 90.0).unwrap(),
            512.0,
            1e-12,
            "right assoc pow",
        );
        assert_close(
            eval_sens_formula("2^-1 * Sens + FOV / 90", 4.0, 45.0).unwrap(),
            2.5,
            1e-12,
            "neg exp",
        );
        assert!(eval_sens_formula("Sens / 0", 1.0, 90.0).is_err());
        assert!(eval_sens_formula("UnknownVar * 2", 1.0, 90.0).is_err());

        // Deep parens capped cleanly instead of overflowing stack
        let deep = format!("{}Sens{}", "(".repeat(200), ")".repeat(200));
        assert!(matches!(
            eval_sens_formula(&deep, 2.0, 90.0),
            Err(SensitivityError::InvalidFormula(_))
        ));
    }

    #[test]
    fn cm_per_360_respects_sens_x_when_set() {
        let mut cfg =
            SensitivityConfig::try_new(GameId::Valorant, 0.35, 800.0, 103.0, false).unwrap();
        let base_cm = cfg.cm_per_360();
        cfg.sens_x = Some(0.70);
        cfg.sens_y = Some(0.35);
        assert_close(
            cfg.cm_per_360(),
            cfg.cm_per_360_x(),
            1e-9,
            "cm_per_360 uses sens_x",
        );
        assert_close(
            cfg.cm_per_360(),
            base_cm * 0.5,
            1e-9,
            "half cm at 2x sens_x",
        );
    }
}
