use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

pub const APP_YAW_DEG_PER_COUNT: f64 = 0.022;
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
}

impl GameId {
    pub const ALL_PRESETS: [GameId; 9] = [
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

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SensitivityConfig {
    pub game: GameId,
    pub in_game_sens: f64,
    pub dpi: f64,
    /// Horizontal 16:9 FOV in degrees (matches Valorant/Overwatch 103.0 convention).
    pub fov_deg: f64,
    pub invert_y: bool,
}

impl Default for SensitivityConfig {
    fn default() -> Self {
        Self {
            game: GameId::Valorant,
            in_game_sens: 0.35,
            dpi: 800.0,
            fov_deg: 103.0,
            invert_y: false,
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
        if !self.dpi.is_finite() || self.dpi <= 0.0 {
            return Err(SensitivityError::InvalidDpi(self.dpi));
        }
        if !self.fov_deg.is_finite() || self.fov_deg <= 0.0 || self.fov_deg >= 180.0 {
            return Err(SensitivityError::InvalidFovDeg(self.fov_deg));
        }
        Ok(())
    }

    pub fn conversion_factor(&self) -> f64 {
        self.game.conversion_factor()
    }

    pub fn app_sensitivity(&self) -> f64 {
        if self.in_game_sens.is_finite() && self.in_game_sens > 0.0 {
            self.in_game_sens * self.conversion_factor()
        } else {
            0.0
        }
    }

    pub fn deg_per_count(&self) -> f64 {
        self.app_sensitivity() * APP_YAW_DEG_PER_COUNT
    }

    pub fn rad_per_count(&self) -> f64 {
        self.deg_per_count().to_radians()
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
        assert_eq!(GameId::ALL_PRESETS.len(), 9);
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
        };
        assert_eq!(invalid_cfg.conversion_factor(), 0.0);
        assert_eq!(invalid_cfg.app_sensitivity(), 0.0);
        assert_eq!(invalid_cfg.deg_per_count(), 0.0);
        assert_eq!(invalid_cfg.rad_per_count(), 0.0);
        assert_eq!(invalid_cfg.cm_per_360(), 0.0);
        assert!(invalid_cfg.try_cm_per_360().is_err());
    }
}
