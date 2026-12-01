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
        let focal = if self.ads.focal_length_scaling {
            crate::camera::focal_length_zoom_scale(self.fov_deg, self.ads.zoom_fov_deg)
        } else {
            1.0
        };
        let ads_mult = if self.ads.ads_multiplier.is_finite() && self.ads.ads_multiplier > 0.0 {
            self.ads.ads_multiplier
        } else {
            1.0
        };
        let scale = conv * ads_mult * focal * mult;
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
        let dpc = self.deg_per_count();
        if dpc > 0.0 && self.dpi.is_finite() && self.dpi > 0.0 {
            let result = (360.0 / (self.dpi * dpc)) * CM_PER_INCH;
            if result.is_finite() { result } else { 0.0 }
        } else {
            0.0
        }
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

#[derive(Debug, Clone, PartialEq)]
pub enum SensitivityError {
    InvalidInGameSens(f64),
    InvalidDpi(f64),
    InvalidFovDeg(f64),
    InvalidR6Multiplier(f64),
    InvalidAdsMultiplier(f64),
    InvalidRandomizer(String),
    UnknownGame(String),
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
}
