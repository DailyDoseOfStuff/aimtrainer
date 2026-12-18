use crate::audio::AudioConfig;
use crate::monitor::MonitorPreference;
use aim_core::drills::DrillKind;
use aim_core::formats::{
    BrushMesh, PaletteIni, VisualTheme, parse_palette_ini, parse_reflex_map, parse_sce,
    parse_visual_theme,
};
use aim_core::scenario::{PlayerBoundsMode, ScenarioConfig, ScenarioKind};
use std::collections::BTreeMap;
use aim_core::sensitivity::{
    AdsConfig, GameId, R6S_DEFAULT_MULTIPLIER, SensitivityConfig, SensitivityRandomizerConfig,
};
use aim_core::weapon::WeaponKind;
use aim_render::{
    ArenaTargetCosmetics, BackendPreference, CrosshairBuilderConfig, LowLatencyRenderOptions,
    PresentModePreference, RendererConfig, WeaponHand, WeaponSkin,
};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::str::FromStr;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CliMode {
    #[default]
    Run,
    ListGames,
    EvalSensJson,
    CalibrationBattery,
    Help,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ScriptedProfile {
    #[default]
    AimHits,
    Mixed,
    MissOnly,
    SensSweep,
    RapidTurn,
}

impl ScriptedProfile {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AimHits => "aim-hits",
            Self::Mixed => "mixed",
            Self::MissOnly => "miss-only",
            Self::SensSweep => "sens-sweep",
            Self::RapidTurn => "rapid-turn",
        }
    }
}

impl fmt::Display for ScriptedProfile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ScriptedProfile {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "aim-hits" | "aim_hits" => Ok(Self::AimHits),
            "mixed" => Ok(Self::Mixed),
            "miss-only" | "miss_only" => Ok(Self::MissOnly),
            "sens-sweep" | "sens_sweep" => Ok(Self::SensSweep),
            "rapid-turn" | "rapid_turn" => Ok(Self::RapidTurn),
            _ => Err(format!("unknown scripted profile: '{s}'")),
        }
    }
}

fn deserialize_opt_color<'de, D>(deserializer: D) -> Result<Option<[f32; 4]>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum ColorVal {
        Arr([f32; 4]),
        Str(String),
    }

    let opt = Option::<ColorVal>::deserialize(deserializer)?;
    match opt {
        None => Ok(None),
        Some(ColorVal::Arr(arr)) => Ok(Some(arr)),
        Some(ColorVal::Str(s)) => parse_color_str(&s)
            .map(Some)
            .map_err(serde::de::Error::custom),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum UiScaleSetting {
    #[default]
    Auto,
    Fixed(f32),
}

impl UiScaleSetting {
    pub fn resolved_zoom(self, base_logical_height: f32) -> f32 {
        match self {
            Self::Auto => {
                let h = if base_logical_height.is_finite() && base_logical_height > 0.0 {
                    base_logical_height
                } else {
                    720.0
                };
                (h / 900.0).clamp(0.85, 1.35)
            }
            Self::Fixed(v) => {
                if v.is_finite() {
                    v.clamp(0.75, 1.5)
                } else {
                    1.0
                }
            }
        }
    }
}

impl Serialize for UiScaleSetting {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match *self {
            Self::Auto => serializer.serialize_str("auto"),
            Self::Fixed(v) => serializer.serialize_f32(v.clamp(0.75, 1.5)),
        }
    }
}

impl<'de> Deserialize<'de> for UiScaleSetting {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            Str(String),
            Num(f32),
        }
        match Raw::deserialize(deserializer)? {
            Raw::Str(s) => {
                let trimmed = s.trim();
                if trimmed.eq_ignore_ascii_case("auto") {
                    Ok(Self::Auto)
                } else if let Ok(v) = trimmed.parse::<f32>()
                    && v.is_finite()
                {
                    Ok(Self::Fixed(v.clamp(0.75, 1.5)))
                } else {
                    Err(serde::de::Error::custom(format!(
                        "invalid ui_scale '{s}': expected 'auto' or 0.75..=1.5"
                    )))
                }
            }
            Raw::Num(v) => {
                if v.is_finite() {
                    Ok(Self::Fixed(v.clamp(0.75, 1.5)))
                } else {
                    Err(serde::de::Error::custom("ui_scale must be finite"))
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HudMode {
    Minimal,
    #[default]
    Standard,
    Debug,
}

impl HudMode {
    pub const ALL: [Self; 3] = [Self::Minimal, Self::Standard, Self::Debug];

    pub fn label(self) -> &'static str {
        match self {
            Self::Minimal => "Minimal",
            Self::Standard => "Standard",
            Self::Debug => "Debug",
        }
    }
}

/// Per-scenario persisted customization options (target size, distance 5-85m, speed, count, etc.).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModeOptions {
    pub size_tier: aim_core::scenario::TargetSizeTier,
    pub target_size_scale: f64,
    pub distance_override_m: Option<f64>,
    pub strafe_speed_scale: f64,
    pub duration_secs: Option<f64>,
    pub target_count_override: Option<usize>,
    pub varied_target_sizes: bool,
    pub allow_free_movement: bool,
}

impl Default for ModeOptions {
    fn default() -> Self {
        Self {
            size_tier: aim_core::scenario::TargetSizeTier::Default,
            target_size_scale: 1.0,
            distance_override_m: None,
            strafe_speed_scale: 1.0,
            duration_secs: None,
            target_count_override: None,
            varied_target_sizes: false,
            allow_free_movement: false,
        }
    }
}

impl ModeOptions {
    pub fn is_default(&self) -> bool {
        self.size_tier == aim_core::scenario::TargetSizeTier::Default
            && (self.target_size_scale - 1.0).abs() < 1e-6
            && self.distance_override_m.is_none()
            && (self.strafe_speed_scale - 1.0).abs() < 1e-6
            && self.duration_secs.is_none()
            && self.target_count_override.is_none()
            && !self.varied_target_sizes
            && !self.allow_free_movement
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameProfileEntry {
    pub in_game_sens: f64,
    #[serde(default)]
    pub sens_x: Option<f64>,
    #[serde(default)]
    pub sens_y: Option<f64>,
    pub dpi: f64,
    #[serde(default = "default_r6_mult")]
    pub r6_multiplier: f64,
    pub fov_deg: f64,
    #[serde(default)]
    pub invert_y: bool,
    #[serde(default)]
    pub ads: AdsConfig,
    #[serde(default)]
    pub weapon: WeaponKind,
    #[serde(default)]
    pub crosshair: Option<CrosshairBuilderConfig>,
}

fn default_r6_mult() -> f64 {
    R6S_DEFAULT_MULTIPLIER
}

impl GameProfileEntry {
    pub fn default_for_game(game: GameId) -> Self {
        let (in_game_sens, fov_deg) = match game {
            GameId::Valorant => (0.35, 103.0),
            GameId::Overwatch => (4.0, 103.0),
            GameId::Cs2 => (1.0, 90.0),
            GameId::ApexLegends => (1.5, 104.0),
            GameId::Fortnite => (6.0, 80.0),
            GameId::RainbowSixSiege { .. } => (10.0, 84.0),
            GameId::CallOfDuty => (4.5, 105.0),
            GameId::Quake => (2.0, 103.0),
            GameId::Raw => (1.0, 103.0),
            GameId::AimLab => (0.5, 103.0),
        };
        Self {
            in_game_sens,
            sens_x: None,
            sens_y: None,
            dpi: 800.0,
            r6_multiplier: R6S_DEFAULT_MULTIPLIER,
            fov_deg,
            invert_y: false,
            ads: AdsConfig::default(),
            weapon: WeaponKind::Classic,
            crosshair: None,
        }
    }

    pub fn from_active(
        sens: &SensitivityConfig,
        r6_multiplier: f64,
        weapon: WeaponKind,
        crosshair: CrosshairBuilderConfig,
    ) -> Self {
        Self {
            in_game_sens: sens.in_game_sens,
            sens_x: sens.sens_x,
            sens_y: sens.sens_y,
            dpi: sens.dpi,
            r6_multiplier,
            fov_deg: sens.fov_deg,
            invert_y: sens.invert_y,
            ads: sens.ads,
            weapon,
            crosshair: Some(crosshair),
        }
    }

    pub fn sanitized(mut self, game: GameId) -> Self {
        let def = Self::default_for_game(game);
        if !self.in_game_sens.is_finite() || self.in_game_sens <= 0.0 {
            self.in_game_sens = def.in_game_sens;
        }
        if let Some(sx) = self.sens_x
            && (!sx.is_finite() || sx <= 0.0)
        {
            self.sens_x = None;
        }
        if let Some(sy) = self.sens_y
            && (!sy.is_finite() || sy <= 0.0)
        {
            self.sens_y = None;
        }
        if !self.dpi.is_finite() || self.dpi <= 0.0 {
            self.dpi = def.dpi;
        }
        if !self.r6_multiplier.is_finite() || self.r6_multiplier <= 0.0 {
            self.r6_multiplier = def.r6_multiplier;
        }
        if !self.fov_deg.is_finite() || self.fov_deg <= 0.0 || self.fov_deg >= 180.0 {
            self.fov_deg = def.fov_deg;
        }
        if (SensitivityConfig {
            ads: self.ads,
            ..SensitivityConfig::default()
        })
        .validate()
        .is_err()
        {
            self.ads = def.ads;
        }
        self
    }

    pub fn apply_to(
        &self,
        game: GameId,
        sens: &mut SensitivityConfig,
        r6_mult: &mut f64,
        weapon: &mut WeaponKind,
        crosshair: &mut CrosshairBuilderConfig,
    ) {
        let resolved_game = match game {
            GameId::RainbowSixSiege { .. } => GameId::RainbowSixSiege {
                multiplier: self.r6_multiplier,
            },
            other => other,
        };
        sens.game = resolved_game;
        sens.in_game_sens = self.in_game_sens;
        sens.sens_x = self.sens_x;
        sens.sens_y = self.sens_y;
        sens.dpi = self.dpi;
        sens.fov_deg = self.fov_deg;
        sens.invert_y = self.invert_y;
        sens.ads = self.ads;
        *r6_mult = self.r6_multiplier;
        *weapon = self.weapon;
        if let Some(ch) = self.crosshair {
            *crosshair = ch;
        }
    }

    pub fn cm_per_360(&self, game: GameId) -> f64 {
        let resolved = match game {
            GameId::RainbowSixSiege { .. } => GameId::RainbowSixSiege {
                multiplier: self.r6_multiplier,
            },
            other => other,
        };
        SensitivityConfig {
            game: resolved,
            in_game_sens: self.in_game_sens,
            sens_x: self.sens_x,
            sens_y: self.sens_y,
            dpi: self.dpi,
            fov_deg: self.fov_deg,
            invert_y: self.invert_y,
            ads: self.ads,
            ..SensitivityConfig::default()
        }
        .cm_per_360()
    }
}

/// Persists `from_game`'s live settings into `profiles` and loads `to_game`'s saved profile
/// (creating it from sensible per-game defaults on first visit) so games never clobber each other.
pub fn switch_game_profile(
    profiles: &mut BTreeMap<String, GameProfileEntry>,
    from_game: GameId,
    to_game: GameId,
    sens: &mut SensitivityConfig,
    r6_mult: &mut f64,
    weapon: &mut WeaponKind,
    crosshair: &mut CrosshairBuilderConfig,
) {
    let from_key = from_game.cli_name().to_string();
    profiles.insert(
        from_key,
        GameProfileEntry::from_active(sens, *r6_mult, *weapon, *crosshair),
    );
    let to_key = to_game.cli_name().to_string();
    let entry = profiles
        .entry(to_key)
        .or_insert_with(|| GameProfileEntry::default_for_game(to_game))
        .clone();
    entry.apply_to(to_game, sens, r6_mult, weapon, crosshair);
}

#[derive(Debug, Clone, Serialize)]
pub struct UserPrefs {
    pub game: String,
    pub in_game_sens: f64,
    pub dpi: f64,
    pub r6_multiplier: f64,
    pub fov_deg: f64,
    pub invert_y: bool,
    pub ads: AdsConfig,
    pub randomizer: SensitivityRandomizerConfig,
    pub duration_secs: f64,
    pub countdown_secs: f64,
    pub crosshair: CrosshairBuilderConfig,
    pub cosmetics: ArenaTargetCosmetics,
    pub render_options: LowLatencyRenderOptions,
    pub audio: AudioConfig,
    pub ui_scale: UiScaleSetting,
    pub hud_mode: HudMode,
    pub weapon: WeaponKind,
    /// Usable mousepad width in cm for the sens finder; 0.0 means unknown.
    pub mousepad_cm: f64,
    /// Per-game persisted profiles keyed by `GameId::cli_name()` (e.g. `"valorant"`, `"overwatch2"`).
    pub game_profiles: BTreeMap<String, GameProfileEntry>,
    /// Global target size multiplier (`0.35..=2.5`, default `1.0`).
    pub target_size_scale: f64,
    /// Global strafe / bot speed multiplier (`0.25..=3.0`, default `1.0`).
    pub strafe_speed_scale: f64,
    /// Allow WASD movement even on normally stationary scenarios.
    pub allow_free_movement: bool,
    /// Optional target count override (`1..=12`).
    pub target_count_override: Option<usize>,
    /// Movement bounds mode for strafe & corner-peeking drills (`OpenArena` vs `WalledZone`).
    pub bounds_mode: PlayerBoundsMode,
    /// Render visible perimeter boundary walls when in `WalledZone` mode.
    pub show_boundary_walls: bool,
    /// Spawn mixed target sizes simultaneously in any scenario.
    pub varied_target_sizes: bool,
    /// Per-scenario saved customization options keyed by `ScenarioKind::as_str()`.
    pub mode_options: BTreeMap<String, ModeOptions>,
}

impl<'de> Deserialize<'de> for UserPrefs {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Default, Deserialize)]
        #[serde(default)]
        struct RawUserPrefs {
            game: Option<serde_json::Value>,
            in_game_sens: Option<serde_json::Value>,
            dpi: Option<serde_json::Value>,
            r6_multiplier: Option<serde_json::Value>,
            fov_deg: Option<serde_json::Value>,
            invert_y: Option<serde_json::Value>,
            ads: Option<serde_json::Value>,
            randomizer: Option<serde_json::Value>,
            duration_secs: Option<serde_json::Value>,
            countdown_secs: Option<serde_json::Value>,
            crosshair: Option<serde_json::Value>,
            cosmetics: Option<serde_json::Value>,
            render_options: Option<serde_json::Value>,
            audio: Option<serde_json::Value>,
            ui_scale: Option<serde_json::Value>,
            hud_mode: Option<serde_json::Value>,
            weapon: Option<serde_json::Value>,
            mousepad_cm: Option<serde_json::Value>,
            game_profiles: Option<serde_json::Value>,
            target_size_scale: Option<serde_json::Value>,
            strafe_speed_scale: Option<serde_json::Value>,
            allow_free_movement: Option<serde_json::Value>,
            target_count_override: Option<serde_json::Value>,
            bounds_mode: Option<serde_json::Value>,
            show_boundary_walls: Option<serde_json::Value>,
            varied_target_sizes: Option<serde_json::Value>,
            mode_options: Option<serde_json::Value>,
        }

        fn field_or<T: serde::de::DeserializeOwned>(
            val: Option<serde_json::Value>,
            fallback: T,
        ) -> T {
            val.and_then(|v| T::deserialize(v).ok()).unwrap_or(fallback)
        }

        let raw = RawUserPrefs::deserialize(deserializer)?;
        let def = Self::default();
        Ok(Self {
            game: field_or(raw.game, def.game),
            in_game_sens: field_or(raw.in_game_sens, def.in_game_sens),
            dpi: field_or(raw.dpi, def.dpi),
            r6_multiplier: field_or(raw.r6_multiplier, def.r6_multiplier),
            fov_deg: field_or(raw.fov_deg, def.fov_deg),
            invert_y: field_or(raw.invert_y, def.invert_y),
            ads: field_or(raw.ads, def.ads),
            randomizer: field_or(raw.randomizer, def.randomizer),
            duration_secs: field_or(raw.duration_secs, def.duration_secs),
            countdown_secs: field_or(raw.countdown_secs, def.countdown_secs),
            crosshair: field_or(raw.crosshair, def.crosshair),
            cosmetics: field_or(raw.cosmetics, def.cosmetics),
            render_options: field_or(raw.render_options, def.render_options),
            audio: field_or(raw.audio, def.audio),
            ui_scale: field_or(raw.ui_scale, def.ui_scale),
            hud_mode: field_or(raw.hud_mode, def.hud_mode),
            weapon: field_or(raw.weapon, def.weapon),
            mousepad_cm: field_or(raw.mousepad_cm, def.mousepad_cm),
            game_profiles: field_or(raw.game_profiles, def.game_profiles),
            target_size_scale: field_or(raw.target_size_scale, def.target_size_scale),
            strafe_speed_scale: field_or(raw.strafe_speed_scale, def.strafe_speed_scale),
            allow_free_movement: field_or(raw.allow_free_movement, def.allow_free_movement),
            target_count_override: field_or(raw.target_count_override, def.target_count_override),
            bounds_mode: field_or(raw.bounds_mode, def.bounds_mode),
            show_boundary_walls: field_or(raw.show_boundary_walls, def.show_boundary_walls),
            varied_target_sizes: field_or(raw.varied_target_sizes, def.varied_target_sizes),
            mode_options: field_or(raw.mode_options, def.mode_options),
        })
    }
}

impl Default for UserPrefs {
    fn default() -> Self {
        let sens = SensitivityConfig::default();
        let scenario = ScenarioConfig::default();
        Self {
            game: sens.game.cli_name().to_string(),
            in_game_sens: sens.in_game_sens,
            dpi: sens.dpi,
            r6_multiplier: R6S_DEFAULT_MULTIPLIER,
            fov_deg: sens.fov_deg,
            invert_y: sens.invert_y,
            ads: sens.ads,
            randomizer: sens.randomizer,
            duration_secs: scenario.duration_secs,
            countdown_secs: 3.0,
            crosshair: CrosshairBuilderConfig::default(),
            cosmetics: ArenaTargetCosmetics::default(),
            render_options: LowLatencyRenderOptions::default(),
            audio: AudioConfig::default(),
            ui_scale: UiScaleSetting::Auto,
            hud_mode: HudMode::Standard,
            weapon: WeaponKind::Classic,
            mousepad_cm: 0.0,
            game_profiles: BTreeMap::new(),
            target_size_scale: 1.0,
            strafe_speed_scale: 1.0,
            allow_free_movement: false,
            target_count_override: None,
            bounds_mode: PlayerBoundsMode::OpenArena,
            show_boundary_walls: true,
            varied_target_sizes: false,
            mode_options: BTreeMap::new(),
        }
    }
}

pub fn default_user_prefs_path() -> PathBuf {
    #[cfg(windows)]
    if let Some(appdata) = std::env::var_os("APPDATA")
        && !appdata.is_empty()
    {
        return PathBuf::from(appdata)
            .join("Calibre")
            .join("user_config.json");
    }
    #[cfg(not(windows))]
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME")
        && !xdg.is_empty()
    {
        return PathBuf::from(xdg).join("Calibre").join("user_config.json");
    }
    PathBuf::from("calibre_user_config.json")
}

pub fn save_user_prefs(path: &Path, prefs: &UserPrefs) -> Result<(), String> {
    let json = serde_json::to_string_pretty(prefs)
        .map_err(|e| format!("failed to serialize user prefs: {e}"))?;
    aim_core::profile::write_atomic(path, json.as_bytes())
        .map_err(|e| format!("failed to write user prefs '{}': {e}", path.display()))
}

fn sanitize_rgba(color: &mut [f32; 4], fallback: [f32; 4], max_channel: f32) {
    for (i, ch) in color.iter_mut().enumerate() {
        *ch = if ch.is_finite() {
            ch.clamp(0.0, max_channel)
        } else {
            fallback[i]
        };
    }
}

fn sanitize_user_prefs(mut prefs: UserPrefs) -> UserPrefs {
    let def = UserPrefs::default();
    if !prefs.r6_multiplier.is_finite() || prefs.r6_multiplier <= 0.0 {
        prefs.r6_multiplier = def.r6_multiplier;
    }
    if GameId::parse_cli(&prefs.game, Some(prefs.r6_multiplier)).is_err() {
        prefs.game = def.game.clone();
    }
    if !prefs.in_game_sens.is_finite() || prefs.in_game_sens <= 0.0 {
        prefs.in_game_sens = def.in_game_sens;
    }
    if !prefs.dpi.is_finite() || prefs.dpi <= 0.0 {
        prefs.dpi = def.dpi;
    }
    if !prefs.fov_deg.is_finite() || prefs.fov_deg <= 0.0 || prefs.fov_deg >= 180.0 {
        prefs.fov_deg = def.fov_deg;
    }
    if (SensitivityConfig {
        ads: prefs.ads,
        ..SensitivityConfig::default()
    })
    .validate()
    .is_err()
    {
        prefs.ads = def.ads;
    }
    if (SensitivityConfig {
        randomizer: prefs.randomizer,
        ..SensitivityConfig::default()
    })
    .validate()
    .is_err()
    {
        prefs.randomizer = def.randomizer;
    }
    if !prefs.duration_secs.is_finite() || prefs.duration_secs <= 0.0 {
        prefs.duration_secs = def.duration_secs;
    }
    prefs.countdown_secs = if prefs.countdown_secs.is_finite() {
        prefs.countdown_secs.clamp(0.0, 10.0)
    } else {
        def.countdown_secs
    };
    if !(prefs.mousepad_cm == 0.0 || (15.0..=120.0).contains(&prefs.mousepad_cm)) {
        prefs.mousepad_cm = 0.0;
    }
    sanitize_rgba(
        &mut prefs.cosmetics.target_color,
        def.cosmetics.target_color,
        1.0,
    );
    sanitize_rgba(
        &mut prefs.cosmetics.hit_target_color,
        def.cosmetics.hit_target_color,
        1.0,
    );
    sanitize_rgba(
        &mut prefs.cosmetics.miss_target_color,
        def.cosmetics.miss_target_color,
        1.0,
    );
    sanitize_rgba(
        &mut prefs.cosmetics.floor_tint,
        def.cosmetics.floor_tint,
        2.0,
    );
    sanitize_rgba(&mut prefs.cosmetics.wall_tint, def.cosmetics.wall_tint, 2.0);
    sanitize_rgba(&mut prefs.cosmetics.sky_tint, def.cosmetics.sky_tint, 2.0);
    prefs.cosmetics.target_metallic = if prefs.cosmetics.target_metallic.is_finite() {
        prefs.cosmetics.target_metallic.clamp(0.0, 1.0)
    } else {
        def.cosmetics.target_metallic
    };
    prefs.cosmetics.target_smoothness = if prefs.cosmetics.target_smoothness.is_finite() {
        prefs.cosmetics.target_smoothness.clamp(0.0, 1.0)
    } else {
        def.cosmetics.target_smoothness
    };
    if !prefs.cosmetics.healthbar_scale.is_finite() || prefs.cosmetics.healthbar_scale < 0.0 {
        prefs.cosmetics.healthbar_scale = def.cosmetics.healthbar_scale;
    }
    prefs.cosmetics.healthbar_opacity = if prefs.cosmetics.healthbar_opacity.is_finite() {
        prefs.cosmetics.healthbar_opacity.clamp(0.0, 1.0)
    } else {
        def.cosmetics.healthbar_opacity
    };
    prefs.render_options.max_queued_frames = prefs.render_options.max_queued_frames.clamp(1, 3);
    if !prefs.audio.hit_sound_cooldown_secs.is_finite() || prefs.audio.hit_sound_cooldown_secs < 0.0
    {
        prefs.audio.hit_sound_cooldown_secs = def.audio.hit_sound_cooldown_secs;
    }
    prefs.target_size_scale = if prefs.target_size_scale.is_finite() {
        prefs.target_size_scale.clamp(0.35, 2.5)
    } else {
        1.0
    };
    prefs.strafe_speed_scale = if prefs.strafe_speed_scale.is_finite() {
        prefs.strafe_speed_scale.clamp(0.25, 3.0)
    } else {
        1.0
    };
    prefs.target_count_override = prefs.target_count_override.map(|c| c.clamp(1, 12));
    let mut clean_profiles = BTreeMap::new();
    for (key, entry) in std::mem::take(&mut prefs.game_profiles) {
        if let Ok(gid) = GameId::parse_cli(&key, Some(entry.r6_multiplier)) {
            clean_profiles.insert(gid.cli_name().to_string(), entry.sanitized(gid));
        }
    }
    prefs.game_profiles = clean_profiles;
    prefs
}

fn load_user_prefs_with_warning(path: &Path) -> (Option<UserPrefs>, Option<String>) {
    let raw = match fs::read_to_string(path) {
        Ok(s) => s,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (None, None),
        Err(e) => {
            let msg = format!("failed to read user prefs '{}': {e}", path.display());
            eprintln!("aimtrainer: {msg}");
            return (None, Some(msg));
        }
    };
    let raw = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    match serde_json::from_str::<UserPrefs>(raw) {
        Ok(prefs) => (Some(sanitize_user_prefs(prefs)), None),
        Err(e) => {
            let bak = path.with_extension("json.bak");
            let saved = fs::copy(path, &bak).is_ok();
            let msg = format!(
                "corrupt user prefs '{}': {e}; {}",
                path.display(),
                if saved {
                    format!("backed up to {}; using defaults", bak.display())
                } else {
                    "backup failed; using defaults".to_string()
                }
            );
            eprintln!("aimtrainer: {msg}");
            (None, Some(msg))
        }
    }
}

#[cfg(test)]
fn load_user_prefs(path: &Path) -> Option<UserPrefs> {
    load_user_prefs_with_warning(path).0
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct FileConfig {
    pub game: Option<String>,
    pub in_game_sens: Option<f64>,
    pub sens_x: Option<f64>,
    pub sens_y: Option<f64>,
    pub dpi: Option<f64>,
    pub r6_multiplier: Option<f64>,
    pub fov_deg: Option<f64>,
    pub invert_y: Option<bool>,
    pub ads_enabled: Option<bool>,
    pub ads_sens_x: Option<f64>,
    pub ads_sens_y: Option<f64>,
    pub zoom_fov_deg: Option<f64>,
    pub ads_focal_scaling: Option<bool>,
    pub ads_multiplier: Option<f64>,
    pub sens_randomizer: Option<bool>,
    pub rand_std_dev: Option<f64>,
    pub rand_min_mult: Option<f64>,
    pub rand_max_mult: Option<f64>,
    pub rand_interval_secs: Option<f64>,
    pub rand_seed: Option<u64>,
    pub scenario: Option<String>,
    pub duration_secs: Option<f64>,
    pub seed: Option<u64>,
    pub present_mode: Option<String>,
    pub crosshair_dot: Option<bool>,
    pub crosshair_dot_size: Option<f32>,
    pub crosshair_length: Option<f32>,
    pub crosshair_thickness: Option<f32>,
    pub crosshair_gap: Option<f32>,
    pub crosshair_circle_radius: Option<f32>,
    pub crosshair_outline_opacity: Option<f32>,
    #[serde(default, deserialize_with = "deserialize_opt_color")]
    pub crosshair_color: Option<[f32; 4]>,
    #[serde(default, deserialize_with = "deserialize_opt_color")]
    pub target_color: Option<[f32; 4]>,
    #[serde(default, deserialize_with = "deserialize_opt_color")]
    pub hit_target_color: Option<[f32; 4]>,
    #[serde(default, deserialize_with = "deserialize_opt_color")]
    pub miss_target_color: Option<[f32; 4]>,
    pub target_metallic: Option<f32>,
    pub target_smoothness: Option<f32>,
    pub healthbar_scale: Option<f32>,
    pub healthbar_opacity: Option<f32>,
    #[serde(default, deserialize_with = "deserialize_opt_color")]
    pub arena_floor_tint: Option<[f32; 4]>,
    #[serde(default, deserialize_with = "deserialize_opt_color")]
    pub arena_wall_tint: Option<[f32; 4]>,
    #[serde(default, deserialize_with = "deserialize_opt_color")]
    pub arena_sky_tint: Option<[f32; 4]>,
    pub weapon_hand: Option<String>,
    pub show_weapon: Option<bool>,
    pub weapon_skin: Option<String>,
    pub max_queued_frames: Option<u32>,
    pub fps_limit: Option<u32>,
    pub post_processing_fx: Option<bool>,
    pub audio_enabled: Option<bool>,
    pub hit_sound_cooldown_secs: Option<f32>,
    pub audio_pitch_scaling: Option<bool>,
    pub monitor: Option<String>,
    pub background_test: Option<bool>,
    pub ui_scale: Option<UiScaleSetting>,
    pub hud_mode: Option<HudMode>,
    pub countdown_secs: Option<f64>,
    pub weapon: Option<String>,
}

#[derive(Debug, Clone, Default)]
struct CliOverrides {
    mode: CliMode,
    game: Option<String>,
    in_game_sens: Option<f64>,
    sens_x: Option<f64>,
    sens_y: Option<f64>,
    dpi: Option<f64>,
    r6_multiplier: Option<f64>,
    fov_deg: Option<f64>,
    invert_y: Option<bool>,
    ads_active: bool,
    ads_enabled: Option<bool>,
    ads_sens_x: Option<f64>,
    ads_sens_y: Option<f64>,
    zoom_fov_deg: Option<f64>,
    ads_focal_scaling: Option<bool>,
    ads_multiplier: Option<f64>,
    sens_randomizer: Option<bool>,
    rand_std_dev: Option<f64>,
    rand_min_mult: Option<f64>,
    rand_max_mult: Option<f64>,
    rand_interval_secs: Option<f64>,
    rand_seed: Option<u64>,
    scenario: Option<String>,
    duration_secs: Option<f64>,
    seed: Option<u64>,
    present_mode: Option<String>,
    backend: Option<BackendPreference>,
    force_warp: bool,
    width: Option<u32>,
    height: Option<u32>,
    config_path: Option<PathBuf>,
    telemetry_json: Option<PathBuf>,
    load_map_path: Option<PathBuf>,
    load_theme_path: Option<PathBuf>,
    load_palette_path: Option<PathBuf>,
    export_replay_path: Option<PathBuf>,
    export_perf_path: Option<PathBuf>,
    battery_step_ratio: Option<f64>,
    scripted_run: bool,
    drill: Option<DrillKind>,
    scripted_profile: Option<ScriptedProfile>,
    dx: Option<f64>,
    dy: Option<f64>,
    crosshair_dot: Option<bool>,
    crosshair_dot_size: Option<f32>,
    crosshair_length: Option<f32>,
    crosshair_thickness: Option<f32>,
    crosshair_gap: Option<f32>,
    crosshair_circle_radius: Option<f32>,
    crosshair_outline_opacity: Option<f32>,
    crosshair_color: Option<[f32; 4]>,
    target_color: Option<[f32; 4]>,
    hit_target_color: Option<[f32; 4]>,
    miss_target_color: Option<[f32; 4]>,
    target_metallic: Option<f32>,
    target_smoothness: Option<f32>,
    healthbar_scale: Option<f32>,
    healthbar_opacity: Option<f32>,
    arena_floor_tint: Option<[f32; 4]>,
    arena_wall_tint: Option<[f32; 4]>,
    arena_sky_tint: Option<[f32; 4]>,
    weapon_hand: Option<WeaponHand>,
    weapon: Option<WeaponKind>,
    weapon_skin: Option<WeaponSkin>,
    show_weapon: Option<bool>,
    max_queued_frames: Option<u32>,
    fps_limit: Option<u32>,
    post_processing_fx: Option<bool>,
    pub audio_enabled: Option<bool>,
    pub hit_sound_cooldown_secs: Option<f32>,
    pub audio_pitch_scaling: Option<bool>,
    pub monitor: Option<MonitorPreference>,
    pub background_test: Option<bool>,
}

#[derive(Debug, Clone)]
pub struct AppConfig {
    pub mode: CliMode,
    pub sensitivity: SensitivityConfig,
    pub r6_multiplier: f64,
    pub ads_active: bool,
    pub scenario: ScenarioConfig,
    pub renderer: RendererConfig,
    pub crosshair: CrosshairBuilderConfig,
    pub cosmetics: ArenaTargetCosmetics,
    pub render_options: LowLatencyRenderOptions,
    pub audio: AudioConfig,
    pub window_width: u32,
    pub window_height: u32,
    pub scripted_run: bool,
    /// `--drill <slug>`: play a Valorant/Overwatch drill via autopilot (scripted only).
    pub drill: Option<DrillKind>,
    pub scripted_profile: ScriptedProfile,
    pub telemetry_json: Option<PathBuf>,
    pub dx: f64,
    pub dy: f64,
    pub monitor: MonitorPreference,
    pub background_test: bool,
    pub ui_scale: UiScaleSetting,
    pub hud_mode: HudMode,
    pub weapon: WeaponKind,
    pub countdown_secs: f64,
    pub mousepad_cm: f64,
    pub game_profiles: BTreeMap<String, GameProfileEntry>,
    pub mode_options: BTreeMap<String, ModeOptions>,
    pub show_boundary_walls: bool,
    pub user_prefs_path: Option<PathBuf>,
    pub prefs_load_warning: Option<String>,
    pub world_brushes: Vec<BrushMesh>,
    pub export_replay_path: Option<PathBuf>,
    pub export_perf_path: Option<PathBuf>,
    pub battery_step_ratio: f64,
}

impl AppConfig {
    pub fn effective_monitor(&self) -> MonitorPreference {
        if self.scripted_run && self.monitor == MonitorPreference::Auto {
            MonitorPreference::Laptop
        } else {
            self.monitor.clone()
        }
    }

    pub fn effective_background_mode(&self) -> bool {
        self.background_test || (self.scripted_run && self.monitor != MonitorPreference::Primary)
    }
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            mode: CliMode::Run,
            sensitivity: SensitivityConfig::default(),
            r6_multiplier: R6S_DEFAULT_MULTIPLIER,
            ads_active: false,
            scenario: ScenarioConfig::default(),
            renderer: RendererConfig::default(),
            crosshair: CrosshairBuilderConfig::default(),
            cosmetics: ArenaTargetCosmetics::default(),
            render_options: LowLatencyRenderOptions::default(),
            audio: AudioConfig::default(),
            window_width: 1280,
            window_height: 720,
            scripted_run: false,
            drill: None,
            scripted_profile: ScriptedProfile::AimHits,
            telemetry_json: None,
            dx: 0.0,
            dy: 0.0,
            monitor: MonitorPreference::Auto,
            background_test: false,
            ui_scale: UiScaleSetting::Auto,
            hud_mode: HudMode::Standard,
            weapon: WeaponKind::Classic,
            countdown_secs: 3.0,
            mousepad_cm: 0.0,
            game_profiles: BTreeMap::new(),
            mode_options: BTreeMap::new(),
            show_boundary_walls: true,
            user_prefs_path: None,
            prefs_load_warning: None,
            world_brushes: Vec::new(),
            export_replay_path: None,
            export_perf_path: None,
            battery_step_ratio: 0.10,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigError(pub String);

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ConfigError {}

impl From<String> for ConfigError {
    fn from(value: String) -> Self {
        Self(value)
    }
}

fn read_text_file(path: &Path, kind: &str) -> Result<String, ConfigError> {
    fs::read_to_string(path)
        .map_err(|e| ConfigError(format!("failed to read {kind} '{}': {e}", path.display())))
}

fn rgba_u8_to_f32(color: [u8; 4]) -> [f32; 4] {
    [
        f32::from(color[0]) / 255.0,
        f32::from(color[1]) / 255.0,
        f32::from(color[2]) / 255.0,
        f32::from(color[3]) / 255.0,
    ]
}

/// Resolve a palette entry by key, preferring the listed sections (case-insensitive).
fn palette_color(palette: &PaletteIni, sections: &[&str], keys: &[&str]) -> Option<[u8; 4]> {
    let matches_section = |section: &str| {
        sections
            .iter()
            .any(|candidate| candidate.eq_ignore_ascii_case(section))
    };
    for preference in [true, false] {
        for (section, entries) in &palette.sections {
            if matches_section(section) != preference {
                continue;
            }
            for (key, value) in entries {
                if keys
                    .iter()
                    .any(|candidate| candidate.eq_ignore_ascii_case(key))
                {
                    return Some(*value);
                }
            }
        }
    }
    None
}

/// Apply Reflex `Palette.ini` colors on top of persisted preferences. Explicit CLI/config values
/// are applied later and therefore still take priority.
fn apply_palette(
    palette: &PaletteIni,
    cosmetics: &mut ArenaTargetCosmetics,
    crosshair: &mut CrosshairBuilderConfig,
) {
    if let Some(color) = palette_color(
        palette,
        &["Crosshair", "Hud", "HUD", "Colors"],
        &["Crosshair", "CrosshairColor", "CrosshairRGBA", "Color"],
    ) {
        crosshair.color = rgba_u8_to_f32(color);
    }
    if let Some(color) = palette_color(
        palette,
        &["Target", "Targets", "Colors"],
        &["Target", "TargetColor"],
    ) {
        cosmetics.target_color = rgba_u8_to_f32(color);
    }
    if let Some(color) = palette_color(
        palette,
        &["Target", "Targets", "Colors"],
        &["Hit", "HitColor", "HitTarget", "TargetHit"],
    ) {
        cosmetics.hit_target_color = rgba_u8_to_f32(color);
    }
    if let Some(color) = palette_color(
        palette,
        &["Target", "Targets", "Colors"],
        &["Miss", "MissColor", "MissTarget", "TargetMiss"],
    ) {
        cosmetics.miss_target_color = rgba_u8_to_f32(color);
    }
    if let Some(color) = palette_color(
        palette,
        &["Arena", "World", "Colors"],
        &["Floor", "FloorTint", "ArenaFloor"],
    ) {
        cosmetics.floor_tint = rgba_u8_to_f32(color);
    }
    if let Some(color) = palette_color(
        palette,
        &["Arena", "World", "Colors"],
        &["Wall", "WallTint", "ArenaWall"],
    ) {
        cosmetics.wall_tint = rgba_u8_to_f32(color);
    }
    if let Some(color) = palette_color(
        palette,
        &["Arena", "World", "Colors"],
        &["Sky", "SkyTint", "ArenaSky"],
    ) {
        cosmetics.sky_tint = rgba_u8_to_f32(color);
    }
}

/// Apply `Themes/*.json` arena/target colors and material parameters.
fn apply_visual_theme(theme: &VisualTheme, cosmetics: &mut ArenaTargetCosmetics) {
    cosmetics.target_color = theme.target_color;
    cosmetics.floor_tint = theme.floor_tint;
    cosmetics.wall_tint = theme.wall_tint;
    cosmetics.sky_tint = theme.sky_tint;
    cosmetics.target_metallic = theme.metallic.clamp(0.0, 1.0);
    cosmetics.target_smoothness = (1.0 - theme.roughness).clamp(0.0, 1.0);
}

fn map_candidate_paths(scenario_path: &Path, map_name: &str) -> Vec<PathBuf> {
    let map_name = map_name.trim();
    let raw = Path::new(map_name);
    let mut names = vec![raw.to_path_buf()];
    if raw.extension().is_none() {
        names.push(PathBuf::from(format!("{map_name}.map")));
    }
    let mut candidates = Vec::with_capacity(names.len() * 2);
    if let Some(parent) = scenario_path.parent() {
        for name in &names {
            candidates.push(parent.join(name));
        }
    }
    for name in &names {
        candidates.push(name.clone());
    }
    candidates
}

/// Load `world_brushes` from a Reflex `.map`, or from a KovaaK `.sce` that names one.
fn load_world_brushes(path: &Path) -> Result<Vec<BrushMesh>, ConfigError> {
    let extension = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let raw = read_text_file(path, "map")?;

    let mesh = match extension.as_str() {
        "sce" => {
            let scenario = parse_sce(&raw)
                .map_err(|e| ConfigError(format!("invalid scenario '{}': {e}", path.display())))?;
            if scenario.map_name.trim().is_empty() {
                return Err(ConfigError(format!(
                    "scenario '{}' does not reference a map",
                    path.display()
                )));
            }
            let mut loaded = None;
            for candidate in map_candidate_paths(path, &scenario.map_name) {
                if !candidate.is_file() {
                    continue;
                }
                let map_raw = read_text_file(&candidate, "map")?;
                let map = parse_reflex_map(&map_raw).map_err(|e| {
                    ConfigError(format!("invalid map '{}': {e}", candidate.display()))
                })?;
                loaded = Some(map.to_brush_mesh());
                break;
            }
            loaded.ok_or_else(|| {
                ConfigError(format!(
                    "scenario '{}' references map '{}', which was not found next to it",
                    path.display(),
                    scenario.map_name
                ))
            })?
        }
        _ => {
            let map = parse_reflex_map(&raw)
                .map_err(|e| ConfigError(format!("invalid map '{}': {e}", path.display())))?;
            map.to_brush_mesh()
        }
    };

    if mesh.vertices.is_empty() || mesh.indices.len() < 3 {
        return Err(ConfigError(format!(
            "map '{}' contains no renderable world brushes",
            path.display()
        )));
    }
    Ok(vec![mesh])
}

pub fn parse_present_mode(s: &str) -> Result<PresentModePreference, ConfigError> {
    match s.trim().to_ascii_lowercase().as_str() {
        "immediate" => Ok(PresentModePreference::Immediate),
        "mailbox" => Ok(PresentModePreference::Mailbox),
        "fifo" => Ok(PresentModePreference::Fifo),
        _ => Err(ConfigError(format!(
            "unknown present mode '{s}': expected immediate, mailbox, or fifo"
        ))),
    }
}

pub fn parse_backend(s: &str) -> Result<BackendPreference, ConfigError> {
    match s.trim().to_ascii_lowercase().as_str() {
        "auto" => Ok(BackendPreference::Auto),
        "dx12" => Ok(BackendPreference::Dx12),
        "vulkan" | "vk" => Ok(BackendPreference::Vulkan),
        _ => Err(ConfigError(format!(
            "unknown backend '{s}': expected auto, dx12, or vulkan"
        ))),
    }
}

pub fn parse_weapon_hand(s: &str) -> Result<WeaponHand, ConfigError> {
    match s.trim().to_ascii_lowercase().as_str() {
        "right" | "r" => Ok(WeaponHand::Right),
        "left" | "l" => Ok(WeaponHand::Left),
        _ => Err(ConfigError(format!(
            "unknown weapon hand '{s}': expected left or right"
        ))),
    }
}

pub fn parse_weapon_skin(s: &str) -> Result<WeaponSkin, ConfigError> {
    WeaponSkin::parse(s).ok_or_else(|| {
        let names: Vec<&str> = WeaponSkin::ALL.iter().map(|w| w.as_str()).collect();
        ConfigError(format!(
            "unknown weapon skin '{s}': expected one of {}",
            names.join(", ")
        ))
    })
}

pub fn parse_weapon_kind(s: &str) -> Result<WeaponKind, ConfigError> {
    s.parse::<WeaponKind>().map_err(|_| {
        let names: Vec<&str> = WeaponKind::ALL.iter().map(|w| w.as_str()).collect();
        ConfigError(format!(
            "unknown weapon '{s}': expected one of {}",
            names.join(", ")
        ))
    })
}

pub fn present_mode_str(mode: wgpu::PresentMode) -> &'static str {
    match mode {
        wgpu::PresentMode::Immediate => "immediate",
        wgpu::PresentMode::Mailbox => "mailbox",
        wgpu::PresentMode::Fifo => "fifo",
        wgpu::PresentMode::FifoRelaxed => "fifo_relaxed",
        wgpu::PresentMode::AutoVsync => "auto_vsync",
        wgpu::PresentMode::AutoNoVsync => "auto_no_vsync",
    }
}

pub fn help_text() -> &'static str {
    "aimtrainer - Low-latency 3D first-person aim trainer\n\
     \n\
     USAGE:\n\
       aimtrainer [OPTIONS]\n\
     \n\
     OPTIONS:\n\
       --game <valorant|overwatch|cs2|apex|quake|cod|fortnite|r6s|raw|aimlab>  Game sensitivity preset (default: valorant)\n\
       --sens <f64>                  In-game sensitivity (default: 0.35)\n\
       --sens-x <f64>                Optional horizontal sensitivity override\n\
       --sens-y <f64>                Optional vertical sensitivity override\n\
       --dpi <f64>                   Mouse DPI (default: 800.0)\n\
       --r6-multiplier <f64>         R6 Siege MouseSensitivityMultiplierUnit (default: 0.02)\n\
       --fov <f64>                   Horizontal 16:9 FOV in degrees (default: 103.0)\n\
       --invert-y                    Invert vertical mouse pitch\n\
       --ads                         Evaluate/start in ADS zoom mode\n\
       --ads-enabled[=<bool>]        Allow RMB ADS zoom toggle (default: true)\n\
       --ads-sens-x <f64>            ADS horizontal sensitivity override\n\
       --ads-sens-y <f64>            ADS vertical sensitivity override\n\
       --zoom-fov <f64>              ADS horizontal FOV in degrees (default: 70.0)\n\
       --ads-focal-scaling[=<bool>]  Scale ADS sens by focal-length ratio (default: true)\n\
       --no-ads-focal-scaling        Disable focal-length ADS scaling\n\
       --ads-multiplier <f64>        Additional ADS multiplier (default: 1.0)\n\
       --sens-randomizer[=<bool>]    Enable sensitivity randomizer (default: false)\n\
       --rand-std-dev <f64>          Randomizer Gaussian std dev (default: 0.15)\n\
       --rand-min-mult <f64>         Randomizer min multiplier (default: 0.5)\n\
       --rand-max-mult <f64>         Randomizer max multiplier (default: 1.5)\n\
       --rand-interval <f64>         Randomizer resample interval in seconds (default: 1.5)\n\
       --rand-seed <u64>             Randomizer RNG seed (default: 42)\n\
       --scenario <gridshot|flick|microshot|tracking|sixshot|spidershot|1w1t|controlstrafes|smooth_pill|multiclick|target_switch|motionshot|strafetrack|spheretrack|speedtrack|switchtrack|headshot|blinkshot|wide_wall|pasu|popcorn|bounce180|centering|close_fast_strafes|air_aether|ground_plaza|pokeball|vox_target_switch|kin_ts|valorant_head_peek|cs2_angle_hold|reflex_flick|decisionshot|audiospatial|skyglider|chaos_track|pinpoint_chain|close_orbit|spray_control|hand_cannon|angle_peek|jiggle_peek|crouch_peek|counter_strafe_tap|head_level_angle_hold|far_micro_wall|vertical_arc_flyer|orbit_360_tracking|dash_blink_target|turn_180_flick|wall_rider_arcs|close_spin_tracking|wide_swing_flick|gridshot_big|gridshot_small|gridshot_multi_size|gridshot_60_85m|slow_strafes|medium_strafes|rapid_strafes>\n\
                                     Training scenario (default: gridshot)\n\
       --duration <f64>              Scenario duration in seconds (default: 30.0)\n\
       --seed <u64>                  Deterministic RNG seed (default: 42)\n\
       --present-mode <immediate|mailbox|fifo>         Swapchain present mode (default: immediate)\n\
       --backend <auto|dx12|vulkan>  Graphics backend preference (default: auto)\n\
       --force-warp                  Force WARP software adapter fallback\n\
       --max-queued-frames <1..=3>   Swapchain frame latency queue depth (default: 1)\n\
       --fps-limit <u32>             Optional FPS cap (0 = uncapped, default: 0)\n\
       --post-processing-fx[=<bool>] Optional post-FX pass (default: false)\n\
       --crosshair-dot[=<bool>]      Enable center dot\n\
       --crosshair-dot-size <f32>    Center dot diameter in px\n\
       --crosshair-length <f32>      Crosshair arm length in px\n\
       --crosshair-thickness <f32>   Crosshair arm thickness in px\n\
       --crosshair-gap <f32>         Crosshair center gap in px\n\
       --crosshair-circle-radius <f32> Optional circle reticle radius in px\n\
       --crosshair-outline-opacity <f32> Outline opacity [0..1]\n\
       --crosshair-color <hex|rgba>  Crosshair color (#RRGGBB[AA] or r,g,b,a)\n\
       --target-color <hex|rgba>     Target color (#RRGGBB[AA] or r,g,b,a)\n\
       --hit-target-color <hex|rgba> Hit flash color\n\
       --miss-target-color <hex|rgba> Miss tracer color\n\
       --target-metallic <f32>       Target metallic factor [0..1]\n\
       --target-smoothness <f32>     Target smoothness factor [0..1]\n\
       --healthbar-scale <f32>       Target healthbar scale (>= 0)\n\
       --healthbar-opacity <f32>     Target healthbar opacity [0..1]\n\
       --floor-tint <hex|rgba>       Arena floor RGB tint + tile scale\n\
       --wall-tint <hex|rgba>        Arena wall RGB tint + tile scale\n\
       --sky-tint <hex|rgba>         Arena ceiling/fog RGB tint + fog scale\n\
       --weapon-hand <left|right>    Deagle viewmodel hand (default: right)\n\
       --weapon-skin <name>          Gun finish: stock|carbon|gold_rush|arctic_camo|neon_pulse|ember|prism\n\
       --weapon <name>               Recoil profile: no_recoil|classic|tactical_rifle|revolver|pulse_smg (default: classic)\n\
       --show-weapon[=<bool>]        Show first-person Deagle viewmodel (default: true)\n\
       --audio-enabled[=<bool>]      Enable synthesized hit feedback audio (default: true)\n\
       --no-audio                    Disable audio feedback\n\
       --hit-sound-cooldown <f32>    Hit audio cooldown in seconds (default: 0.025)\n\
       --audio-pitch-scaling[=<bool>] Enable streak pitch scaling (default: true)\n\
       --width <u32>                 Window width (default: 1280)\n\
       --height <u32>                Window height (default: 720)\n\
       --monitor <auto|primary|laptop|non-dell|<name>>\n\
                                     Target display (env: AIMTRAINER_TEST_MONITOR; --scripted-run defaults to laptop)\n\
       --background-test[=<bool>]    Run unfocused/non-interrupting (env: AIMTRAINER_BACKGROUND_TEST)\n\
       --config <path>               Optional JSON configuration file\n\
       --telemetry-json <path>       Write run stats and latency/memory telemetry JSON on exit\n\
       --load-map <path>             Load Reflex .map world brushes (or a .sce that references one)\n\
       --load-theme <path>           Load a Themes/*.json visual theme for arena/target colors\n\
       --load-palette <path>         Load a Palette.ini color table (crosshair/target/arena keys)\n\
       --export-replay <path>        Write a Calibre .calibre_replay binary on exit\n\
       --export-perf <path>          Write a Kovaak .perf binary on exit\n\
       --calibration-battery         Run a deterministic calibration battery report and exit\n\
       --battery-step-ratio <f64>    Calibration battery washout step ratio (default: 0.10)\n\
       --scripted-run                Run real GPU window with deterministic scripted input\n\
       --drill <slug>                With --scripted-run: play a Valorant/Overwatch drill by autopilot and\n\
                                     print its metrics JSON to stdout (default profiles; no files written).\n\
                                     Valorant: defender_hold|corridor_peek|wall_peek|slice_the_pie|peekers_advantage|bait_punish|\n\
                                     counter_strafe_click|micro_flick|jiggle_duel|pre_aim_walk|elevation_pre_aim|multi_tap\n\
                                     Overwatch: reactive_strafe|aerial_track|blink_reacquire|flick_track|target_switch|\n\
                                     jump_strafe_duel|cover_dance|high_ground|scoped_duel|projectile_lead\n\
       --scripted-profile <aim-hits|mixed|miss-only|sens-sweep|rapid-turn>  Scripted profile (default: aim-hits)\n\
       --list-games                  Print supported game presets and conversion factors as JSON\n\
       --eval-sens-json              Evaluate sensitivity + camera delta and print JSON\n\
       --dx <f64>                    Mouse X counts for --eval-sens-json (default: 0.0)\n\
       --dy <f64>                    Mouse Y counts for --eval-sens-json (default: 0.0)\n\
       -h, --help                    Print this help message"
}

fn take_flag_value<'a>(
    flag: &str,
    inline_val: Option<&'a str>,
    args: &'a [String],
    idx: &mut usize,
) -> Result<&'a str, ConfigError> {
    if let Some(v) = inline_val {
        if v.is_empty() {
            return Err(ConfigError(format!("missing value for '{flag}'")));
        }
        return Ok(v);
    }
    if *idx + 1 >= args.len() {
        return Err(ConfigError(format!("missing value for '{flag}'")));
    }
    *idx += 1;
    Ok(args[*idx].as_str())
}

fn parse_f64_arg(flag: &str, val: &str) -> Result<f64, ConfigError> {
    val.trim()
        .parse::<f64>()
        .map_err(|_| ConfigError(format!("invalid numeric value '{val}' for '{flag}'")))
}

fn parse_f32_arg(flag: &str, val: &str) -> Result<f32, ConfigError> {
    val.trim()
        .parse::<f32>()
        .map_err(|_| ConfigError(format!("invalid numeric value '{val}' for '{flag}'")))
}

fn parse_u64_arg(flag: &str, val: &str) -> Result<u64, ConfigError> {
    val.trim()
        .parse::<u64>()
        .map_err(|_| ConfigError(format!("invalid integer value '{val}' for '{flag}'")))
}

fn parse_u32_arg(flag: &str, val: &str) -> Result<u32, ConfigError> {
    val.trim()
        .parse::<u32>()
        .map_err(|_| ConfigError(format!("invalid integer value '{val}' for '{flag}'")))
}

fn parse_bool_flag(flag: &str, inline_val: Option<&str>) -> Result<bool, ConfigError> {
    match inline_val {
        None => Ok(true),
        Some(v) => match v.trim().to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" | "on" => Ok(true),
            "false" | "0" | "no" | "off" => Ok(false),
            _ => Err(ConfigError(format!(
                "invalid boolean value '{v}' for '{flag}'"
            ))),
        },
    }
}

fn parse_color_str(raw: &str) -> Result<[f32; 4], String> {
    let s = raw.trim();
    let hex = s.strip_prefix('#').unwrap_or(s);
    if (hex.len() == 6 || hex.len() == 8) && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        let r = u8::from_str_radix(&hex[0..2], 16).map_err(|e| e.to_string())? as f32 / 255.0;
        let g = u8::from_str_radix(&hex[2..4], 16).map_err(|e| e.to_string())? as f32 / 255.0;
        let b = u8::from_str_radix(&hex[4..6], 16).map_err(|e| e.to_string())? as f32 / 255.0;
        let a = if hex.len() == 8 {
            u8::from_str_radix(&hex[6..8], 16).map_err(|e| e.to_string())? as f32 / 255.0
        } else {
            1.0
        };
        return Ok([r, g, b, a]);
    }
    let trimmed = s.trim_start_matches('[').trim_end_matches(']');
    let parts: Vec<&str> = trimmed.split(',').collect();
    if parts.len() == 3 || parts.len() == 4 {
        let r = parts[0]
            .trim()
            .parse::<f32>()
            .map_err(|_| format!("invalid color component '{}'", parts[0]))?;
        let g = parts[1]
            .trim()
            .parse::<f32>()
            .map_err(|_| format!("invalid color component '{}'", parts[1]))?;
        let b = parts[2]
            .trim()
            .parse::<f32>()
            .map_err(|_| format!("invalid color component '{}'", parts[2]))?;
        let a = if parts.len() == 4 {
            parts[3]
                .trim()
                .parse::<f32>()
                .map_err(|_| format!("invalid color component '{}'", parts[3]))?
        } else {
            1.0
        };
        return Ok([r, g, b, a]);
    }
    Err(format!(
        "invalid color '{raw}': expected #RRGGBB, #RRGGBBAA, or r,g,b,a"
    ))
}

fn parse_color_arg(flag: &str, val: &str) -> Result<[f32; 4], ConfigError> {
    parse_color_str(val).map_err(|e| ConfigError(format!("invalid value for '{flag}': {e}")))
}

fn validate_color(label: &str, c: [f32; 4], max_val: f32) -> Result<(), ConfigError> {
    for &ch in &c {
        if !ch.is_finite() || ch < 0.0 || ch > max_val {
            return Err(ConfigError(format!(
                "invalid color {label} {c:?}: channels must be finite and in [0, {max_val}]"
            )));
        }
    }
    Ok(())
}

fn parse_cli_args(args: &[String]) -> Result<CliOverrides, ConfigError> {
    let mut out = CliOverrides::default();
    let mut i = 0_usize;
    while i < args.len() {
        let raw = &args[i];
        if raw == "-h" || raw == "--help" {
            out.mode = CliMode::Help;
            i += 1;
            continue;
        }
        if !raw.starts_with("--") {
            return Err(ConfigError(format!(
                "unexpected argument '{raw}' (expected --flag)"
            )));
        }
        let (flag, inline_val) = match raw.split_once('=') {
            Some((k, v)) => (k, Some(v)),
            None => (raw.as_str(), None),
        };

        match flag {
            "--list-games" => {
                if inline_val.is_some() {
                    return Err(ConfigError(format!("flag '{flag}' does not take a value")));
                }
                if out.mode == CliMode::Run {
                    out.mode = CliMode::ListGames;
                }
            }
            "--eval-sens-json" => {
                if inline_val.is_some() {
                    return Err(ConfigError(format!("flag '{flag}' does not take a value")));
                }
                if out.mode == CliMode::Run {
                    out.mode = CliMode::EvalSensJson;
                }
            }
            "--scripted-run" => {
                if inline_val.is_some() {
                    return Err(ConfigError(format!("flag '{flag}' does not take a value")));
                }
                out.scripted_run = true;
            }
            "--force-warp" => {
                if inline_val.is_some() {
                    return Err(ConfigError(format!("flag '{flag}' does not take a value")));
                }
                out.force_warp = true;
            }
            "--invert-y" => {
                out.invert_y = Some(parse_bool_flag(flag, inline_val)?);
            }
            "--ads" => {
                out.ads_active = parse_bool_flag(flag, inline_val)?;
            }
            "--ads-enabled" => {
                out.ads_enabled = Some(parse_bool_flag(flag, inline_val)?);
            }
            "--ads-focal-scaling" => {
                out.ads_focal_scaling = Some(parse_bool_flag(flag, inline_val)?);
            }
            "--no-ads-focal-scaling" => {
                if inline_val.is_some() {
                    return Err(ConfigError(format!("flag '{flag}' does not take a value")));
                }
                out.ads_focal_scaling = Some(false);
            }
            "--sens-randomizer" => {
                out.sens_randomizer = Some(parse_bool_flag(flag, inline_val)?);
            }
            "--crosshair-dot" => {
                out.crosshair_dot = Some(parse_bool_flag(flag, inline_val)?);
            }
            "--post-processing-fx" => {
                out.post_processing_fx = Some(parse_bool_flag(flag, inline_val)?);
            }
            "--audio-enabled" => {
                out.audio_enabled = Some(parse_bool_flag(flag, inline_val)?);
            }
            "--no-audio" => {
                if inline_val.is_some() {
                    return Err(ConfigError(format!("flag '{flag}' does not take a value")));
                }
                out.audio_enabled = Some(false);
            }
            "--audio-pitch-scaling" => {
                out.audio_pitch_scaling = Some(parse_bool_flag(flag, inline_val)?);
            }
            "--background-test" => {
                out.background_test = Some(parse_bool_flag(flag, inline_val)?);
            }
            "--monitor" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                let pref = MonitorPreference::from_str(v).map_err(ConfigError)?;
                out.monitor = Some(pref);
            }
            "--game" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.game = Some(v.to_string());
            }
            "--sens" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.in_game_sens = Some(parse_f64_arg(flag, v)?);
            }
            "--sens-x" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.sens_x = Some(parse_f64_arg(flag, v)?);
            }
            "--sens-y" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.sens_y = Some(parse_f64_arg(flag, v)?);
            }
            "--dpi" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.dpi = Some(parse_f64_arg(flag, v)?);
            }
            "--r6-multiplier" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.r6_multiplier = Some(parse_f64_arg(flag, v)?);
            }
            "--fov" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.fov_deg = Some(parse_f64_arg(flag, v)?);
            }
            "--ads-sens-x" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.ads_sens_x = Some(parse_f64_arg(flag, v)?);
            }
            "--ads-sens-y" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.ads_sens_y = Some(parse_f64_arg(flag, v)?);
            }
            "--zoom-fov" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.zoom_fov_deg = Some(parse_f64_arg(flag, v)?);
            }
            "--ads-multiplier" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.ads_multiplier = Some(parse_f64_arg(flag, v)?);
            }
            "--rand-std-dev" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.rand_std_dev = Some(parse_f64_arg(flag, v)?);
            }
            "--rand-min-mult" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.rand_min_mult = Some(parse_f64_arg(flag, v)?);
            }
            "--rand-max-mult" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.rand_max_mult = Some(parse_f64_arg(flag, v)?);
            }
            "--rand-interval" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.rand_interval_secs = Some(parse_f64_arg(flag, v)?);
            }
            "--rand-seed" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.rand_seed = Some(parse_u64_arg(flag, v)?);
            }
            "--scenario" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.scenario = Some(v.to_string());
            }
            "--drill" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.drill = Some(DrillKind::from_slug(v).ok_or_else(|| {
                    let all: Vec<&str> = DrillKind::ALL.iter().map(|k| k.slug()).collect();
                    ConfigError(format!(
                        "unknown drill '{v}' (expected one of: {})",
                        all.join("|")
                    ))
                })?);
            }
            "--duration" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.duration_secs = Some(parse_f64_arg(flag, v)?);
            }
            "--seed" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.seed = Some(parse_u64_arg(flag, v)?);
            }
            "--present-mode" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.present_mode = Some(v.to_string());
            }
            "--backend" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.backend = Some(parse_backend(v)?);
            }
            "--max-queued-frames" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.max_queued_frames = Some(parse_u32_arg(flag, v)?);
            }
            "--fps-limit" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.fps_limit = Some(parse_u32_arg(flag, v)?);
            }
            "--crosshair-dot-size" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.crosshair_dot_size = Some(parse_f32_arg(flag, v)?);
            }
            "--crosshair-length" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.crosshair_length = Some(parse_f32_arg(flag, v)?);
            }
            "--crosshair-thickness" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.crosshair_thickness = Some(parse_f32_arg(flag, v)?);
            }
            "--crosshair-gap" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.crosshair_gap = Some(parse_f32_arg(flag, v)?);
            }
            "--crosshair-circle-radius" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.crosshair_circle_radius = Some(parse_f32_arg(flag, v)?);
            }
            "--crosshair-outline-opacity" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.crosshair_outline_opacity = Some(parse_f32_arg(flag, v)?);
            }
            "--crosshair-color" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.crosshair_color = Some(parse_color_arg(flag, v)?);
            }
            "--target-color" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.target_color = Some(parse_color_arg(flag, v)?);
            }
            "--hit-target-color" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.hit_target_color = Some(parse_color_arg(flag, v)?);
            }
            "--miss-target-color" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.miss_target_color = Some(parse_color_arg(flag, v)?);
            }
            "--target-metallic" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.target_metallic = Some(parse_f32_arg(flag, v)?);
            }
            "--target-smoothness" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.target_smoothness = Some(parse_f32_arg(flag, v)?);
            }
            "--healthbar-scale" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.healthbar_scale = Some(parse_f32_arg(flag, v)?);
            }
            "--healthbar-opacity" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.healthbar_opacity = Some(parse_f32_arg(flag, v)?);
            }
            "--floor-tint" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.arena_floor_tint = Some(parse_color_arg(flag, v)?);
            }
            "--wall-tint" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.arena_wall_tint = Some(parse_color_arg(flag, v)?);
            }
            "--sky-tint" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.arena_sky_tint = Some(parse_color_arg(flag, v)?);
            }
            "--weapon-hand" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.weapon_hand = Some(parse_weapon_hand(v)?);
            }
            "--weapon-skin" | "--skin" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.weapon_skin = Some(parse_weapon_skin(v)?);
            }
            "--weapon" | "--recoil" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.weapon = Some(parse_weapon_kind(v)?);
            }
            "--show-weapon" => {
                out.show_weapon = Some(parse_bool_flag(flag, inline_val)?);
            }
            "--hit-sound-cooldown" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.hit_sound_cooldown_secs = Some(parse_f32_arg(flag, v)?);
            }
            "--width" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.width = Some(parse_u32_arg(flag, v)?);
            }
            "--height" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.height = Some(parse_u32_arg(flag, v)?);
            }
            "--config" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.config_path = Some(PathBuf::from(v));
            }
            "--telemetry-json" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.telemetry_json = Some(PathBuf::from(v));
            }
            "--load-map" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.load_map_path = Some(PathBuf::from(v));
            }
            "--load-theme" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.load_theme_path = Some(PathBuf::from(v));
            }
            "--load-palette" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.load_palette_path = Some(PathBuf::from(v));
            }
            "--export-replay" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.export_replay_path = Some(PathBuf::from(v));
            }
            "--export-perf" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.export_perf_path = Some(PathBuf::from(v));
            }
            "--battery-step-ratio" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.battery_step_ratio = Some(parse_f64_arg(flag, v)?);
            }
            "--calibration-battery" => {
                if inline_val.is_some() {
                    return Err(ConfigError(format!("flag '{flag}' does not take a value")));
                }
                if out.mode == CliMode::Run {
                    out.mode = CliMode::CalibrationBattery;
                }
            }
            "--scripted-profile" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                let profile = ScriptedProfile::from_str(v).map_err(ConfigError)?;
                out.scripted_profile = Some(profile);
            }
            "--dx" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.dx = Some(parse_f64_arg(flag, v)?);
            }
            "--dy" => {
                let v = take_flag_value(flag, inline_val, args, &mut i)?;
                out.dy = Some(parse_f64_arg(flag, v)?);
            }
            _ => return Err(ConfigError(format!("unknown flag '{flag}'"))),
        }

        i += 1;
    }
    Ok(out)
}

pub fn parse_file_config_str(raw: &str, source_label: &str) -> Result<FileConfig, ConfigError> {
    let raw = raw.strip_prefix('\u{feff}').unwrap_or(raw);
    if raw.trim().is_empty() {
        return Err(ConfigError(format!(
            "config file '{source_label}' is empty"
        )));
    }
    let val: serde_json::Value = serde_json::from_str(raw)
        .map_err(|e| ConfigError(format!("invalid JSON in '{source_label}': {e}")))?;
    let Some(obj) = val.as_object() else {
        return Err(ConfigError(format!(
            "config file '{source_label}' must contain a JSON object"
        )));
    };
    if obj.is_empty() {
        return Err(ConfigError(format!(
            "config file '{source_label}' is an empty JSON object ({{}})"
        )));
    }
    serde_json::from_value::<FileConfig>(val)
        .map_err(|e| ConfigError(format!("invalid config fields in '{source_label}': {e}")))
}

pub fn load_file_config(path: &Path) -> Result<FileConfig, ConfigError> {
    let raw = fs::read_to_string(path)
        .map_err(|e| ConfigError(format!("failed to read config '{}': {e}", path.display())))?;
    parse_file_config_str(&raw, &path.display().to_string())
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn parse_and_load(args: &[String]) -> Result<AppConfig, ConfigError> {
    parse_and_load_with_env_and_loader(args, |k| std::env::var(k).ok(), load_file_config, None)
}

pub fn parse_and_load_interactive(args: &[String]) -> Result<AppConfig, ConfigError> {
    let prefs_path = default_user_prefs_path();
    parse_and_load_with_env_and_loader(
        args,
        |k| std::env::var(k).ok(),
        load_file_config,
        Some(prefs_path),
    )
}

#[cfg(test)]
fn parse_and_load_with_loader(
    args: &[String],
    load_cfg: impl FnOnce(&Path) -> Result<FileConfig, ConfigError>,
) -> Result<AppConfig, ConfigError> {
    parse_and_load_with_env_and_loader(args, |_| None, load_cfg, None)
}

#[cfg(test)]
fn parse_and_load_with_env(
    args: &[String],
    test_monitor: Option<&str>,
    background_test: Option<&str>,
) -> Result<AppConfig, ConfigError> {
    parse_and_load_with_env_and_loader(
        args,
        |key| match key {
            "AIMTRAINER_TEST_MONITOR" => test_monitor.map(ToString::to_string),
            "AIMTRAINER_BACKGROUND_TEST" => background_test.map(ToString::to_string),
            _ => None,
        },
        load_file_config,
        None,
    )
}

pub(crate) fn parse_and_load_with_env_and_loader(
    args: &[String],
    get_env: impl Fn(&str) -> Option<String>,
    load_cfg: impl FnOnce(&Path) -> Result<FileConfig, ConfigError>,
    interactive_prefs_path: Option<PathBuf>,
) -> Result<AppConfig, ConfigError> {
    let cli = parse_cli_args(args)?;
    if cli.drill.is_some() && !cli.scripted_run {
        return Err(ConfigError("--drill requires --scripted-run".to_string()));
    }
    if cli.mode == CliMode::Help || cli.mode == CliMode::ListGames {
        return Ok(AppConfig {
            mode: cli.mode,
            ..AppConfig::default()
        });
    }

    let user_prefs_path =
        if cli.mode == CliMode::Run && !cli.scripted_run && cli.config_path.is_none() {
            interactive_prefs_path
        } else {
            None
        };
    let (loaded_prefs, prefs_load_warning) = match user_prefs_path.as_deref() {
        Some(path) => load_user_prefs_with_warning(path),
        None => (None, None),
    };

    let file = match cli.config_path.as_deref() {
        Some(path) => load_cfg(path)?,
        None => FileConfig::default(),
    };

    let default_sens = SensitivityConfig::default();
    let default_scenario = ScenarioConfig::default();
    let mut default_ch = loaded_prefs
        .as_ref()
        .map(|p| p.crosshair)
        .unwrap_or_default();
    let mut default_cos = loaded_prefs
        .as_ref()
        .map(|p| p.cosmetics)
        .unwrap_or_default();

    // Explicit `--load-palette` / `--load-theme` flags override persisted preferences but
    // still yield to per-property config-file and CLI values below.
    if let Some(path) = cli.load_palette_path.as_deref() {
        let raw = read_text_file(path, "palette")?;
        let palette = parse_palette_ini(&raw)
            .map_err(|e| ConfigError(format!("invalid palette '{}': {e}", path.display())))?;
        apply_palette(&palette, &mut default_cos, &mut default_ch);
    }
    if let Some(path) = cli.load_theme_path.as_deref() {
        let raw = read_text_file(path, "theme")?;
        let theme = parse_visual_theme(&raw)
            .map_err(|e| ConfigError(format!("invalid theme '{}': {e}", path.display())))?;
        apply_visual_theme(&theme, &mut default_cos);
    }
    let default_ro = loaded_prefs
        .as_ref()
        .map(|p| p.render_options)
        .unwrap_or_default();
    let default_audio = loaded_prefs.as_ref().map(|p| p.audio).unwrap_or_default();

    let game_str = cli
        .game
        .or(file.game)
        .or_else(|| loaded_prefs.as_ref().map(|p| p.game.clone()))
        .unwrap_or_else(|| default_sens.game.cli_name().to_string());
    let matched_profile = loaded_prefs.as_ref().and_then(|p| {
        let key = GameId::parse_cli(&game_str, Some(p.r6_multiplier))
            .ok()
            .map(|g| g.cli_name().to_string())
            .unwrap_or_else(|| game_str.trim().to_ascii_lowercase());
        p.game_profiles.get(&key)
    });
    let in_game_sens = cli
        .in_game_sens
        .or(file.in_game_sens)
        .or_else(|| matched_profile.map(|gp| gp.in_game_sens))
        .or_else(|| loaded_prefs.as_ref().map(|p| p.in_game_sens))
        .unwrap_or(default_sens.in_game_sens);
    let dpi = cli
        .dpi
        .or(file.dpi)
        .or_else(|| matched_profile.map(|gp| gp.dpi))
        .or_else(|| loaded_prefs.as_ref().map(|p| p.dpi))
        .unwrap_or(default_sens.dpi);
    let r6_multiplier = cli
        .r6_multiplier
        .or(file.r6_multiplier)
        .or_else(|| matched_profile.map(|gp| gp.r6_multiplier))
        .or_else(|| loaded_prefs.as_ref().map(|p| p.r6_multiplier))
        .unwrap_or(R6S_DEFAULT_MULTIPLIER);
    let fov_deg = cli
        .fov_deg
        .or(file.fov_deg)
        .or_else(|| matched_profile.map(|gp| gp.fov_deg))
        .or_else(|| loaded_prefs.as_ref().map(|p| p.fov_deg))
        .unwrap_or(default_sens.fov_deg);
    let invert_y = cli
        .invert_y
        .or(file.invert_y)
        .or_else(|| matched_profile.map(|gp| gp.invert_y))
        .or_else(|| loaded_prefs.as_ref().map(|p| p.invert_y))
        .unwrap_or(default_sens.invert_y);

    if !r6_multiplier.is_finite() || r6_multiplier <= 0.0 {
        return Err(ConfigError(format!(
            "invalid R6S multiplier {r6_multiplier}: must be finite and > 0"
        )));
    }

    let game = GameId::parse_cli(&game_str, Some(r6_multiplier))
        .map_err(|e| ConfigError(e.to_string()))?;
    let mut sensitivity = SensitivityConfig::try_new(game, in_game_sens, dpi, fov_deg, invert_y)
        .map_err(|e| ConfigError(e.to_string()))?;
    sensitivity.sens_x = cli.sens_x.or(file.sens_x);
    sensitivity.sens_y = cli.sens_y.or(file.sens_y);
    let base_ads = loaded_prefs
        .as_ref()
        .map(|p| p.ads)
        .unwrap_or(default_sens.ads);
    let base_rand = loaded_prefs
        .as_ref()
        .map(|p| p.randomizer)
        .unwrap_or(default_sens.randomizer);
    sensitivity.ads = AdsConfig {
        enabled: cli
            .ads_enabled
            .or(file.ads_enabled)
            .unwrap_or(base_ads.enabled),
        zoom_fov_deg: cli
            .zoom_fov_deg
            .or(file.zoom_fov_deg)
            .unwrap_or(base_ads.zoom_fov_deg),
        ads_sens_x: cli.ads_sens_x.or(file.ads_sens_x).or(base_ads.ads_sens_x),
        ads_sens_y: cli.ads_sens_y.or(file.ads_sens_y).or(base_ads.ads_sens_y),
        focal_length_scaling: cli
            .ads_focal_scaling
            .or(file.ads_focal_scaling)
            .unwrap_or(base_ads.focal_length_scaling),
        ads_multiplier: cli
            .ads_multiplier
            .or(file.ads_multiplier)
            .unwrap_or(base_ads.ads_multiplier),
    };
    sensitivity.randomizer = SensitivityRandomizerConfig {
        enabled: cli
            .sens_randomizer
            .or(file.sens_randomizer)
            .unwrap_or(base_rand.enabled),
        std_dev: cli
            .rand_std_dev
            .or(file.rand_std_dev)
            .unwrap_or(base_rand.std_dev),
        min_multiplier: cli
            .rand_min_mult
            .or(file.rand_min_mult)
            .unwrap_or(base_rand.min_multiplier),
        max_multiplier: cli
            .rand_max_mult
            .or(file.rand_max_mult)
            .unwrap_or(base_rand.max_multiplier),
        interval_secs: cli
            .rand_interval_secs
            .or(file.rand_interval_secs)
            .unwrap_or(base_rand.interval_secs),
        seed: cli.rand_seed.or(file.rand_seed).unwrap_or(base_rand.seed),
    };
    sensitivity
        .validate()
        .map_err(|e| ConfigError(e.to_string()))?;

    let scenario_kind = match cli.scenario.or(file.scenario) {
        Some(s) => ScenarioKind::from_str(&s).map_err(ConfigError)?,
        None => default_scenario.kind,
    };
    let duration_secs = cli
        .duration_secs
        .or(file.duration_secs)
        .or_else(|| loaded_prefs.as_ref().map(|p| p.duration_secs))
        .unwrap_or(default_scenario.duration_secs);
    if !duration_secs.is_finite() || duration_secs <= 0.0 {
        return Err(ConfigError(format!(
            "invalid duration {duration_secs}: must be finite and > 0"
        )));
    }
    let seed = cli.seed.or(file.seed).unwrap_or(default_scenario.seed);

    let present_mode = match cli.present_mode.or(file.present_mode) {
        Some(s) => parse_present_mode(&s)?,
        None => PresentModePreference::Immediate,
    };

    let dx = cli.dx.unwrap_or(0.0);
    let dy = cli.dy.unwrap_or(0.0);
    if !dx.is_finite() || !dy.is_finite() {
        return Err(ConfigError(format!(
            "invalid mouse delta ({dx}, {dy}): must be finite"
        )));
    }

    let window_width = cli.width.unwrap_or(1280);
    let window_height = cli.height.unwrap_or(720);
    if window_width == 0 || window_height == 0 {
        return Err(ConfigError(format!(
            "invalid window dimensions {window_width}x{window_height}: must be > 0"
        )));
    }

    let crosshair = CrosshairBuilderConfig {
        dot: cli
            .crosshair_dot
            .or(file.crosshair_dot)
            .unwrap_or(default_ch.dot),
        dot_size_px: cli
            .crosshair_dot_size
            .or(file.crosshair_dot_size)
            .unwrap_or(default_ch.dot_size_px),
        length_px: cli
            .crosshair_length
            .or(file.crosshair_length)
            .unwrap_or(default_ch.length_px),
        thickness_px: cli
            .crosshair_thickness
            .or(file.crosshair_thickness)
            .unwrap_or(default_ch.thickness_px),
        center_gap_px: cli
            .crosshair_gap
            .or(file.crosshair_gap)
            .unwrap_or(default_ch.center_gap_px),
        circle_enabled: if cli.crosshair_circle_radius.is_some()
            || file.crosshair_circle_radius.is_some()
        {
            cli.crosshair_circle_radius
                .or(file.crosshair_circle_radius)
                .unwrap_or(0.0)
                > 0.5
        } else {
            default_ch.circle_enabled
        },
        circle_radius_px: cli
            .crosshair_circle_radius
            .or(file.crosshair_circle_radius)
            .unwrap_or(default_ch.circle_radius_px),
        outline_enabled: if cli.crosshair_outline_opacity.is_some()
            || file.crosshair_outline_opacity.is_some()
        {
            cli.crosshair_outline_opacity
                .or(file.crosshair_outline_opacity)
                .unwrap_or(0.0)
                > 0.001
        } else {
            default_ch.outline_enabled
        },
        outline_opacity: cli
            .crosshair_outline_opacity
            .or(file.crosshair_outline_opacity)
            .unwrap_or(default_ch.outline_opacity),
        color: cli
            .crosshair_color
            .or(file.crosshair_color)
            .unwrap_or(default_ch.color),
        ..default_ch
    };
    if !crosshair.dot_size_px.is_finite() || crosshair.dot_size_px < 0.0 {
        return Err(ConfigError(format!(
            "invalid crosshair dot size {}",
            crosshair.dot_size_px
        )));
    }
    if !crosshair.length_px.is_finite() || crosshair.length_px < 0.0 {
        return Err(ConfigError(format!(
            "invalid crosshair length {}",
            crosshair.length_px
        )));
    }
    if !crosshair.thickness_px.is_finite() || crosshair.thickness_px <= 0.0 {
        return Err(ConfigError(format!(
            "invalid crosshair thickness {}",
            crosshair.thickness_px
        )));
    }
    if !crosshair.center_gap_px.is_finite() || crosshair.center_gap_px < -20.0 {
        return Err(ConfigError(format!(
            "invalid crosshair gap {}",
            crosshair.center_gap_px
        )));
    }
    if !crosshair.circle_radius_px.is_finite() || crosshair.circle_radius_px < 0.0 {
        return Err(ConfigError(format!(
            "invalid crosshair circle radius {}",
            crosshair.circle_radius_px
        )));
    }
    if !crosshair.outline_opacity.is_finite()
        || crosshair.outline_opacity < 0.0
        || crosshair.outline_opacity > 1.0
    {
        return Err(ConfigError(format!(
            "invalid crosshair outline opacity {}",
            crosshair.outline_opacity
        )));
    }
    validate_color("crosshair_color", crosshair.color, 1.0)?;

    let cosmetics = ArenaTargetCosmetics {
        target_color: cli
            .target_color
            .or(file.target_color)
            .unwrap_or(default_cos.target_color),
        hit_target_color: cli
            .hit_target_color
            .or(file.hit_target_color)
            .unwrap_or(default_cos.hit_target_color),
        miss_target_color: cli
            .miss_target_color
            .or(file.miss_target_color)
            .unwrap_or(default_cos.miss_target_color),
        target_metallic: cli
            .target_metallic
            .or(file.target_metallic)
            .unwrap_or(default_cos.target_metallic),
        target_smoothness: cli
            .target_smoothness
            .or(file.target_smoothness)
            .unwrap_or(default_cos.target_smoothness),
        healthbar_scale: cli
            .healthbar_scale
            .or(file.healthbar_scale)
            .unwrap_or(default_cos.healthbar_scale),
        healthbar_opacity: cli
            .healthbar_opacity
            .or(file.healthbar_opacity)
            .unwrap_or(default_cos.healthbar_opacity),
        floor_tint: cli
            .arena_floor_tint
            .or(file.arena_floor_tint)
            .unwrap_or(default_cos.floor_tint),
        wall_tint: cli
            .arena_wall_tint
            .or(file.arena_wall_tint)
            .unwrap_or(default_cos.wall_tint),
        sky_tint: cli
            .arena_sky_tint
            .or(file.arena_sky_tint)
            .unwrap_or(default_cos.sky_tint),
        weapon_hand: match cli.weapon_hand {
            Some(h) => h,
            None => match file.weapon_hand.as_deref() {
                Some(s) => parse_weapon_hand(s)?,
                None => default_cos.weapon_hand,
            },
        },
        show_weapon: cli
            .show_weapon
            .or(file.show_weapon)
            .unwrap_or(default_cos.show_weapon),
        weapon_skin: match cli.weapon_skin {
            Some(skin) => skin,
            None => match file.weapon_skin.as_deref() {
                Some(name) => parse_weapon_skin(name)?,
                None => default_cos.weapon_skin,
            },
        },
    };
    validate_color("target_color", cosmetics.target_color, 1.0)?;
    validate_color("hit_target_color", cosmetics.hit_target_color, 1.0)?;
    validate_color("miss_target_color", cosmetics.miss_target_color, 1.0)?;
    validate_color("floor_tint", cosmetics.floor_tint, 2.0)?;
    validate_color("wall_tint", cosmetics.wall_tint, 2.0)?;
    validate_color("sky_tint", cosmetics.sky_tint, 2.0)?;
    if !cosmetics.target_metallic.is_finite() || !(0.0..=1.0).contains(&cosmetics.target_metallic) {
        return Err(ConfigError(format!(
            "invalid target metallic {}",
            cosmetics.target_metallic
        )));
    }
    if !cosmetics.target_smoothness.is_finite()
        || !(0.0..=1.0).contains(&cosmetics.target_smoothness)
    {
        return Err(ConfigError(format!(
            "invalid target smoothness {}",
            cosmetics.target_smoothness
        )));
    }
    if !cosmetics.healthbar_scale.is_finite() || cosmetics.healthbar_scale < 0.0 {
        return Err(ConfigError(format!(
            "invalid healthbar scale {}",
            cosmetics.healthbar_scale
        )));
    }
    if !cosmetics.healthbar_opacity.is_finite()
        || !(0.0..=1.0).contains(&cosmetics.healthbar_opacity)
    {
        return Err(ConfigError(format!(
            "invalid healthbar opacity {}",
            cosmetics.healthbar_opacity
        )));
    }

    let max_queued_frames = cli
        .max_queued_frames
        .or(file.max_queued_frames)
        .unwrap_or(default_ro.max_queued_frames);
    if !(1..=3).contains(&max_queued_frames) {
        return Err(ConfigError(format!(
            "invalid max_queued_frames {max_queued_frames}: expected 1..=3"
        )));
    }
    let render_options = LowLatencyRenderOptions {
        max_queued_frames,
        fps_limit: cli
            .fps_limit
            .or(file.fps_limit)
            .unwrap_or(default_ro.fps_limit),
        post_processing_fx: cli
            .post_processing_fx
            .or(file.post_processing_fx)
            .unwrap_or(default_ro.post_processing_fx),
    };

    let audio = AudioConfig {
        enabled: cli
            .audio_enabled
            .or(file.audio_enabled)
            .unwrap_or(default_audio.enabled),
        hit_sound_cooldown_secs: cli
            .hit_sound_cooldown_secs
            .or(file.hit_sound_cooldown_secs)
            .unwrap_or(default_audio.hit_sound_cooldown_secs),
        pitch_scaling: cli
            .audio_pitch_scaling
            .or(file.audio_pitch_scaling)
            .unwrap_or(default_audio.pitch_scaling),
        pace_based_pitch: default_audio.pace_based_pitch,
    };
    if !audio.hit_sound_cooldown_secs.is_finite() || audio.hit_sound_cooldown_secs < 0.0 {
        return Err(ConfigError(format!(
            "invalid hit_sound_cooldown_secs {}",
            audio.hit_sound_cooldown_secs
        )));
    }

    let renderer = RendererConfig {
        backend: cli.backend.unwrap_or(BackendPreference::Auto),
        present_mode,
        max_frame_latency: max_queued_frames,
        force_fallback_adapter: cli.force_warp,
    };

    let env_monitor = match get_env("AIMTRAINER_TEST_MONITOR") {
        Some(raw) if !raw.trim().is_empty() => {
            Some(MonitorPreference::from_str(&raw).map_err(ConfigError)?)
        }
        _ => None,
    };
    let file_monitor = match file.monitor {
        Some(raw) => Some(MonitorPreference::from_str(&raw).map_err(ConfigError)?),
        None => None,
    };
    let explicit_monitor = cli.monitor.or(env_monitor).or(file_monitor);

    let env_background = match get_env("AIMTRAINER_BACKGROUND_TEST") {
        Some(raw) if !raw.trim().is_empty() => {
            Some(parse_bool_flag("AIMTRAINER_BACKGROUND_TEST", Some(&raw))?)
        }
        _ => None,
    };
    let explicit_background = cli
        .background_test
        .or(env_background)
        .or(file.background_test);

    // Hard default for --scripted-run: target laptop internal panel & run in background mode
    // unless explicitly overridden with --monitor primary.
    let monitor = match explicit_monitor {
        Some(MonitorPreference::Auto) if cli.scripted_run => MonitorPreference::Laptop,
        Some(m) => m,
        None if cli.scripted_run => MonitorPreference::Laptop,
        None => MonitorPreference::Auto,
    };
    let background_test = match explicit_background {
        Some(b) => b,
        None => cli.scripted_run && monitor != MonitorPreference::Primary,
    };

    let ui_scale = file
        .ui_scale
        .or_else(|| loaded_prefs.as_ref().map(|p| p.ui_scale))
        .unwrap_or(UiScaleSetting::Auto);
    let hud_mode = file
        .hud_mode
        .or_else(|| loaded_prefs.as_ref().map(|p| p.hud_mode))
        .unwrap_or(HudMode::Standard);
    let weapon = match cli.weapon {
        Some(w) => w,
        None => match file.weapon.as_deref() {
            Some(name) => parse_weapon_kind(name)?,
            None => loaded_prefs.as_ref().map(|p| p.weapon).unwrap_or_default(),
        },
    };
    let countdown_secs = if cli.scripted_run {
        0.0
    } else {
        file.countdown_secs
            .or_else(|| loaded_prefs.as_ref().map(|p| p.countdown_secs))
            .unwrap_or(3.0)
            .clamp(0.0, 10.0)
    };

    let world_brushes = match cli.load_map_path.as_deref() {
        Some(path) => load_world_brushes(path)?,
        None => Vec::new(),
    };
    let battery_step_ratio = cli.battery_step_ratio.unwrap_or(0.10);
    if !battery_step_ratio.is_finite() || !(0.0..=1.0).contains(&battery_step_ratio) {
        return Err(ConfigError(format!(
            "invalid battery step ratio {battery_step_ratio}: expected 0.0..=1.0"
        )));
    }

    Ok(AppConfig {
        mode: cli.mode,
        sensitivity,
        r6_multiplier,
        ads_active: cli.ads_active && sensitivity.ads.enabled,
        scenario: ScenarioConfig {
            kind: scenario_kind,
            duration_secs,
            seed,
            target_size_scale: loaded_prefs.as_ref().map_or(1.0, |p| p.target_size_scale),
            strafe_speed_scale: loaded_prefs.as_ref().map_or(1.0, |p| p.strafe_speed_scale),
            allow_free_movement: loaded_prefs.as_ref().is_some_and(|p| p.allow_free_movement),
            target_count_override: loaded_prefs.as_ref().and_then(|p| p.target_count_override),
            bounds_mode: loaded_prefs
                .as_ref()
                .map_or(PlayerBoundsMode::OpenArena, |p| p.bounds_mode),
            varied_target_sizes: loaded_prefs
                .as_ref()
                .is_some_and(|p| p.varied_target_sizes),
            ..default_scenario
        },
        renderer,
        crosshair,
        cosmetics,
        render_options,
        audio,
        window_width,
        window_height,
        scripted_run: cli.scripted_run,
        drill: cli.drill,
        scripted_profile: cli.scripted_profile.unwrap_or(ScriptedProfile::AimHits),
        telemetry_json: cli.telemetry_json,
        dx,
        dy,
        monitor,
        background_test,
        ui_scale,
        hud_mode,
        weapon,
        countdown_secs,
        mousepad_cm: loaded_prefs.as_ref().map_or(0.0, |p| p.mousepad_cm),
        game_profiles: {
            let mut profiles = loaded_prefs
                .as_ref()
                .map(|p| p.game_profiles.clone())
                .unwrap_or_default();
            profiles
                .entry(sensitivity.game.cli_name().to_string())
                .or_insert_with(|| {
                    GameProfileEntry::from_active(&sensitivity, r6_multiplier, weapon, crosshair)
                });
            profiles
        },
        mode_options: loaded_prefs
            .as_ref()
            .map(|p| p.mode_options.clone())
            .unwrap_or_default(),
        show_boundary_walls: loaded_prefs
            .as_ref()
            .map_or(true, |p| p.show_boundary_walls),
        user_prefs_path,
        prefs_load_warning,
        world_brushes,
        export_replay_path: cli.export_replay_path,
        export_perf_path: cli.export_perf_path,
        battery_step_ratio,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_string()).collect()
    }

    #[test]
    fn defaults_and_equals_syntax_and_negative_numbers() {
        let def = parse_and_load(&[]).unwrap();
        assert_eq!(def.mode, CliMode::Run);
        assert_eq!(def.sensitivity.game, GameId::Valorant);
        assert_eq!(def.sensitivity.in_game_sens, 0.35);
        assert_eq!(def.sensitivity.dpi, 800.0);
        assert_eq!(def.sensitivity.fov_deg, 103.0);
        assert!(!def.sensitivity.invert_y);
        assert!(!def.ads_active);
        assert!(!def.sensitivity.randomizer.enabled);
        assert!(!def.render_options.post_processing_fx);
        assert_eq!(def.render_options.max_queued_frames, 1);
        assert_eq!(def.scenario.kind, ScenarioKind::Gridshot);
        assert_eq!(def.scenario.duration_secs, 30.0);
        assert_eq!(def.scenario.seed, 42);
        assert_eq!(def.renderer.present_mode, PresentModePreference::Immediate);
        assert_eq!(def.scripted_profile, ScriptedProfile::AimHits);

        let neg = parse_and_load(&args(&[
            "--eval-sens-json",
            "--game=overwatch",
            "--sens",
            "4.25",
            "--dpi=1600",
            "--dx",
            "-500",
            "--dy=-50.5",
            "--invert-y",
        ]))
        .unwrap();
        assert_eq!(neg.mode, CliMode::EvalSensJson);
        assert_eq!(neg.sensitivity.game, GameId::Overwatch);
        assert_eq!(neg.sensitivity.in_game_sens, 4.25);
        assert_eq!(neg.sensitivity.dpi, 1600.0);
        assert!(neg.sensitivity.invert_y);
        assert_eq!(neg.dx, -500.0);
        assert_eq!(neg.dy, -50.5);
    }

    #[test]
    fn config_precedence_and_r6_multiplier_cross_merge() {
        let json = r#"{
            "game": "r6s",
            "in_game_sens": 36.0,
            "dpi": 400.0,
            "r6_multiplier": 0.02,
            "fov_deg": 90.0,
            "invert_y": true,
            "scenario": "microshot",
            "duration_secs": 5.0,
            "seed": 99,
            "present_mode": "fifo"
        }"#;

        // File config + CLI override of --r6-multiplier and --present-mode
        let cfg = parse_and_load_with_loader(
            &args(&[
                "--config",
                "virtual_cfg.json",
                "--r6-multiplier",
                "0.00223",
                "--present-mode",
                "mailbox",
                "--duration",
                "2.5",
            ]),
            |p| parse_file_config_str(json, &p.display().to_string()),
        )
        .unwrap();

        assert_eq!(
            cfg.sensitivity.game,
            GameId::RainbowSixSiege {
                multiplier: 0.00223
            }
        );
        assert_eq!(cfg.sensitivity.in_game_sens, 36.0);
        assert_eq!(cfg.sensitivity.dpi, 400.0);
        assert_eq!(cfg.sensitivity.fov_deg, 90.0);
        assert!(cfg.sensitivity.invert_y);
        assert_eq!(cfg.scenario.kind, ScenarioKind::Microshot);
        assert_eq!(cfg.scenario.duration_secs, 2.5);
        assert_eq!(cfg.scenario.seed, 99);
        assert_eq!(cfg.renderer.present_mode, PresentModePreference::Mailbox);
    }

    #[test]
    fn bom_prefixed_json_and_f13_flags_parsed_and_validated() {
        let bom_json = "\u{feff}{\"game\":\"aimlab\",\"in_game_sens\":0.42,\"sens_y\":0.38,\"zoom_fov_deg\":65.0,\"crosshair_color\":\"#00FF80\",\"sens_randomizer\":true}";
        let cfg = parse_and_load_with_loader(
            &args(&[
                "--config",
                "bom_cfg.json",
                "--ads",
                "--crosshair-circle-radius",
                "12.0",
                "--max-queued-frames",
                "2",
                "--no-audio",
            ]),
            |p| parse_file_config_str(bom_json, &p.display().to_string()),
        )
        .unwrap();

        assert_eq!(cfg.sensitivity.game, GameId::AimLab);
        assert_eq!(cfg.sensitivity.in_game_sens, 0.42);
        assert_eq!(cfg.sensitivity.sens_y, Some(0.38));
        assert_eq!(cfg.sensitivity.ads.zoom_fov_deg, 65.0);
        assert!(cfg.ads_active);
        assert!(cfg.sensitivity.randomizer.enabled);
        assert_eq!(cfg.crosshair.circle_radius_px, 12.0);
        assert!((cfg.crosshair.color[1] - 1.0).abs() < 1e-5);
        assert_eq!(cfg.render_options.max_queued_frames, 2);
        assert_eq!(cfg.renderer.max_frame_latency, 2);
        assert!(!cfg.audio.enabled);
    }

    #[test]
    fn rejects_invalid_inputs_and_bad_configs_loudly() {
        // Missing / empty / {} / malformed / non-object config files
        assert!(
            parse_and_load(&args(&["--config", "Z:\\nonexistent_aim_cfg_12345.json"])).is_err()
        );
        assert!(parse_file_config_str("   \n\t ", "empty.json").is_err());
        assert!(parse_file_config_str("\u{feff}   \n", "bom_empty.json").is_err());
        assert!(parse_file_config_str("{}", "empty_obj.json").is_err());
        assert!(parse_file_config_str("[]", "array.json").is_err());
        assert!(parse_file_config_str("{game: valorant", "bad.json").is_err());

        // Unknown flags, missing flag values, unknown enum values
        assert!(parse_and_load(&args(&["--unknown-flag"])).is_err());
        assert!(parse_and_load(&args(&["--sens"])).is_err());
        assert!(parse_and_load(&args(&["--sens="])).is_err());
        assert!(parse_and_load(&args(&["--game", "halflife3"])).is_err());
        assert!(parse_and_load(&args(&["--scenario", "unknown"])).is_err());
        assert!(parse_and_load(&args(&["--present-mode", "vsync"])).is_err());
        assert!(parse_and_load(&args(&["--scripted-profile", "aimbot"])).is_err());

        // Invalid numeric domains (including negative numbers passed cleanly through parser)
        assert!(parse_and_load(&args(&["--sens", "-1"])).is_err());
        assert!(parse_and_load(&args(&["--sens", "0"])).is_err());
        assert!(parse_and_load(&args(&["--sens", "NaN"])).is_err());
        assert!(parse_and_load(&args(&["--sens-y", "-0.5"])).is_err());
        assert!(parse_and_load(&args(&["--zoom-fov", "180"])).is_err());
        assert!(parse_and_load(&args(&["--dpi", "-800"])).is_err());
        assert!(parse_and_load(&args(&["--r6-multiplier", "0"])).is_err());
        assert!(parse_and_load(&args(&["--r6-multiplier", "-0.02"])).is_err());
        assert!(parse_and_load(&args(&["--fov", "0"])).is_err());
        assert!(parse_and_load(&args(&["--fov", "180"])).is_err());
        assert!(parse_and_load(&args(&["--duration", "0"])).is_err());
        assert!(parse_and_load(&args(&["--duration", "-5"])).is_err());
        assert!(parse_and_load(&args(&["--dx", "inf"])).is_err());
        assert!(parse_and_load(&args(&["--max-queued-frames", "4"])).is_err());
        assert!(parse_and_load(&args(&["--crosshair-color", "notacolor"])).is_err());
        assert!(
            parse_and_load(&args(&["--rand-min-mult", "2.0", "--rand-max-mult", "1.0"])).is_err()
        );
    }

    #[test]
    fn drill_flag_parses_slug_and_rejects_unknown_or_unscripted() {
        let cfg = parse_and_load(&args(&["--scripted-run", "--drill", "multi_tap"])).unwrap();
        assert_eq!(cfg.drill, Some(DrillKind::MultiTap));
        assert!(parse_and_load(&args(&["--scripted-run", "--drill", "nope"])).is_err());
        assert!(parse_and_load(&args(&["--drill", "multi_tap"])).is_err());
    }

    #[test]
    fn weapon_flag_parses_names_and_aliases_and_rejects_unknown() {
        let cfg = parse_and_load(&args(&["--scripted-run"])).unwrap();
        assert_eq!(cfg.weapon, WeaponKind::Classic);
        let cfg = parse_and_load(&args(&["--scripted-run", "--weapon", "revolver"])).unwrap();
        assert_eq!(cfg.weapon, WeaponKind::Revolver);
        let cfg = parse_and_load(&args(&["--scripted-run", "--weapon=tactical-rifle"])).unwrap();
        assert_eq!(cfg.weapon, WeaponKind::TacticalRifle);
        let cfg = parse_and_load(&args(&["--scripted-run", "--recoil", "none"])).unwrap();
        assert_eq!(cfg.weapon, WeaponKind::NoRecoil);
        let err = parse_and_load(&args(&["--scripted-run", "--weapon", "bazooka"])).unwrap_err();
        assert!(err.0.contains("pulse_smg"), "{}", err.0);
        assert!(help_text().contains("--weapon <name>"));
    }

    #[test]
    fn weapon_skin_flag_parses_and_rejects_unknown() {
        let cfg = parse_and_load(&args(&["--scripted-run"])).unwrap();
        assert_eq!(cfg.cosmetics.weapon_skin, WeaponSkin::Stock);
        let cfg = parse_and_load(&args(&["--scripted-run", "--weapon-skin", "gold"])).unwrap();
        assert_eq!(cfg.cosmetics.weapon_skin, WeaponSkin::GoldRush);
        let cfg = parse_and_load(&args(&["--scripted-run", "--skin=neon_pulse"])).unwrap();
        assert_eq!(cfg.cosmetics.weapon_skin, WeaponSkin::NeonPulse);
        let err = parse_and_load(&args(&["--scripted-run", "--skin", "rainbow"])).unwrap_err();
        assert!(err.0.contains("arctic_camo"), "{}", err.0);
    }

    #[test]
    fn weapon_pref_round_trips_and_old_prefs_default_to_classic() {
        let prefs = UserPrefs {
            weapon: WeaponKind::PulseSmg,
            ..UserPrefs::default()
        };
        let json = serde_json::to_string(&prefs).unwrap();
        assert!(json.contains("\"weapon\":\"pulse_smg\""));
        let back: UserPrefs = serde_json::from_str(&json).unwrap();
        assert_eq!(back.weapon, WeaponKind::PulseSmg);
        let old: UserPrefs = serde_json::from_str("{\"dpi\": 800.0}").unwrap();
        assert_eq!(old.weapon, WeaponKind::Classic);
    }

    #[test]
    fn monitor_and_background_flags_env_and_scripted_defaults() {
        // Normal interactive launch stays Auto + foreground
        let normal = parse_and_load_with_env(&[], None, None).unwrap();
        assert_eq!(normal.monitor, MonitorPreference::Auto);
        assert!(!normal.background_test);
        assert_eq!(normal.effective_monitor(), MonitorPreference::Auto);
        assert!(!normal.effective_background_mode());

        // --scripted-run hard-defaults to laptop + background mode
        let scripted = parse_and_load_with_env(&args(&["--scripted-run"]), None, None).unwrap();
        assert!(scripted.scripted_run);
        assert_eq!(scripted.monitor, MonitorPreference::Laptop);
        assert!(scripted.background_test);
        assert_eq!(scripted.effective_monitor(), MonitorPreference::Laptop);
        assert!(scripted.effective_background_mode());

        // --scripted-run with explicit --monitor primary overrides both monitor & default background
        let scripted_primary = parse_and_load_with_env(
            &args(&["--scripted-run", "--monitor", "primary"]),
            None,
            None,
        )
        .unwrap();
        assert_eq!(scripted_primary.monitor, MonitorPreference::Primary);
        assert!(!scripted_primary.background_test);
        assert!(!scripted_primary.effective_background_mode());

        // Env vars apply when CLI flags are omitted
        let env_cfg = parse_and_load_with_env(&[], Some("non-dell"), Some("1")).unwrap();
        assert_eq!(env_cfg.monitor, MonitorPreference::NonDell);
        assert!(env_cfg.background_test);
        assert!(env_cfg.effective_background_mode());

        // CLI flags override env vars
        let cli_over_env = parse_and_load_with_env(
            &args(&["--monitor", "CMN153C", "--background-test=false"]),
            Some("primary"),
            Some("true"),
        )
        .unwrap();
        assert_eq!(
            cli_over_env.monitor,
            MonitorPreference::Named("CMN153C".to_string())
        );
        assert!(!cli_over_env.background_test);
        assert!(!cli_over_env.effective_background_mode());

        // Invalid AIMTRAINER_BACKGROUND_TEST or empty --monitor fails loudly
        assert!(parse_and_load_with_env(&[], None, Some("maybe")).is_err());
        assert!(parse_and_load_with_env(&args(&["--monitor", "   "]), None, None).is_err());
    }

    #[test]
    fn cli_scenario_flag_and_help_cover_all_18_scenarios() {
        let help = help_text();
        assert_eq!(ScenarioKind::ALL.len(), 60);
        for kind in ScenarioKind::ALL {
            let slug = kind.as_str();
            assert!(
                help.contains(slug),
                "help_text missing scenario slug '{slug}'"
            );
            let parsed = parse_and_load(&args(&["--scenario", slug])).unwrap();
            assert_eq!(parsed.scenario.kind, kind);
        }
    }

    #[test]
    fn legacy_crosshair_builder_json_deserializes_with_zero_layered_defaults() {
        let legacy = r#"{
            "dot": true,
            "dot_size_px": 3.0,
            "length_px": 7.0,
            "thickness_px": 2.0,
            "center_gap_px": 4.0,
            "circle_radius_px": 0.0,
            "outline_opacity": 0.5,
            "color": [0.2, 1.0, 0.4, 1.0]
        }"#;
        let parsed: CrosshairBuilderConfig = serde_json::from_str(legacy).unwrap();
        assert_eq!(parsed.length_px, 7.0);
        assert_eq!(parsed.inner_length_px, 0.0);
        assert_eq!(parsed.inner_thickness_px, 0.0);
        assert_eq!(parsed.inner_gap_px, 0.0);
        assert_eq!(parsed.outer_length_px, 0.0);
        assert_eq!(parsed.outer_thickness_px, 0.0);
        assert_eq!(parsed.outer_gap_px, 0.0);
        assert_eq!(parsed.dynamic_error_gap_px, 0.0);
        assert!(parsed.inner_enabled);
        assert!(parsed.outline_enabled);
        assert!(!parsed.outer_enabled);
        assert!(!parsed.circle_enabled);
        assert_eq!(parsed.circle_thickness_px, 2.0);
        assert_eq!(parsed.outline_thickness_px, 1.0);
        assert_eq!(parsed.dot_opacity, 1.0);
    }

    #[test]
    fn old_crosshair_config_preserves_circle_and_migrates_legacy_inner_arms() {
        let old_circle = r#"{
            "dot": false,
            "length_px": 0.0,
            "thickness_px": 3.0,
            "center_gap_px": 2.0,
            "circle_radius_px": 14.0,
            "outline_opacity": 0.75,
            "color": [0.0, 1.0, 1.0, 1.0]
        }"#;
        let parsed: CrosshairBuilderConfig = serde_json::from_str(old_circle).unwrap();
        assert!(!parsed.inner_enabled);
        assert!(parsed.circle_enabled);
        assert_eq!(parsed.circle_radius_px, 14.0);
        assert_eq!(parsed.circle_thickness_px, 3.0);
        assert!(parsed.outline_enabled);
        assert_eq!(parsed.outline_opacity, 0.75);

        let legacy_inner = r#"{
            "length_px": 8.0,
            "thickness_px": 2.0,
            "center_gap_px": 5.0,
            "inner_length_px": 4.0,
            "inner_thickness_px": 1.0,
            "inner_gap_px": 2.0
        }"#;
        let migrated: CrosshairBuilderConfig = serde_json::from_str(legacy_inner).unwrap();
        assert!(migrated.inner_enabled);
        assert_eq!(migrated.length_px, 4.0);
        assert_eq!(migrated.thickness_px, 1.0);
        assert_eq!(migrated.center_gap_px, 2.0);
        assert_eq!(migrated.inner_length_px, 0.0);
    }

    #[test]
    fn palette_and_theme_override_cosmetics_before_explicit_values() {
        let palette = parse_palette_ini(
            "[Crosshair]\nColor=FF00FF00\n[Target]\nTargetColor=FFFF0000\n[Arena]\nFloorTint=FF101010\n",
        )
        .unwrap();
        let mut cosmetics = ArenaTargetCosmetics::default();
        let mut crosshair = CrosshairBuilderConfig::default();
        apply_palette(&palette, &mut cosmetics, &mut crosshair);
        assert_eq!(crosshair.color, [0.0, 1.0, 0.0, 1.0]);
        assert_eq!(cosmetics.target_color, [1.0, 0.0, 0.0, 1.0]);
        assert!((cosmetics.floor_tint[0] - 16.0 / 255.0).abs() < 1e-6);

        let theme = parse_visual_theme(
            r#"{"FloorTint":"FF102030","WallTint":"FF203040","SkyTint":"FF304050",
                "TargetColor":"FF00FF00","Metallic":0.5,"Roughness":0.25}"#,
        )
        .unwrap();
        apply_visual_theme(&theme, &mut cosmetics);
        assert_eq!(cosmetics.target_color, [0.0, 1.0, 0.0, 1.0]);
        assert!((cosmetics.target_metallic - 0.5).abs() < 1e-6);
        assert!((cosmetics.target_smoothness - 0.75).abs() < 1e-6);
    }

    #[test]
    fn load_world_brushes_reads_map_and_resolves_sce_map_name() {
        let dir = std::env::temp_dir().join(format!(
            "aimtrainer_cfg_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let map_text = "\
reflex map version 8
global
    string skybox default
entity
    type WorldSpawn
    brush
        vertices
            0 0 0
            1 0 0
            1 1 0
            0 1 0
        faces
            0 0 1 1 0 0 1 2 3 00000000 wall_mat
";
        let map_path = dir.join("arena.map");
        fs::write(&map_path, map_text).unwrap();
        let sce_path = dir.join("drill.sce");
        fs::write(&sce_path, "[Header]\nName=Drill\nMapName=arena\n").unwrap();

        let direct = load_world_brushes(&map_path).unwrap();
        assert_eq!(direct.len(), 1);
        assert_eq!(direct[0].vertices.len(), 4);
        assert_eq!(direct[0].indices.len(), 6);

        let via_sce = load_world_brushes(&sce_path).unwrap();
        assert_eq!(via_sce.len(), 1);
        assert_eq!(via_sce[0].indices.len(), 6);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn new_cli_flags_populate_export_map_theme_and_battery_fields() {
        let parsed = parse_and_load(&args(&[
            "--calibration-battery",
            "--battery-step-ratio",
            "0.2",
            "--export-replay",
            "out/run.replay",
            "--export-perf",
            "out/run.perf",
        ]))
        .unwrap();
        assert_eq!(parsed.mode, CliMode::CalibrationBattery);
        assert!((parsed.battery_step_ratio - 0.2).abs() < 1e-12);
        assert_eq!(
            parsed.export_replay_path.as_deref(),
            Some(Path::new("out/run.replay"))
        );
        assert_eq!(
            parsed.export_perf_path.as_deref(),
            Some(Path::new("out/run.perf"))
        );
        assert!(parsed.world_brushes.is_empty());

        assert!(parse_and_load(&args(&["--battery-step-ratio", "1.5"])).is_err());
        assert!(parse_and_load(&args(&["--load-map", "does_not_exist.map"])).is_err());
    }

    #[test]
    fn lenient_user_prefs_preserves_valid_fields_on_unknown_enums_and_bad_fields() {
        let dir = std::env::temp_dir().join(format!(
            "aimtrainer_t1_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("user_config.json");
        let raw = r#"{
            "dpi": 1600,
            "in_game_sens": 0.42,
            "weapon": "Shotgun",
            "hud_mode": "Unknown",
            "ui_scale": "Huge",
            "invert_y": "not_a_bool"
        }"#;
        fs::write(&path, raw).unwrap();

        let loaded = load_user_prefs(&path).expect("partial prefs should still load");
        assert_eq!(loaded.dpi, 1600.0);
        assert_eq!(loaded.in_game_sens, 0.42);
        assert_eq!(loaded.weapon, WeaponKind::Classic);
        assert_eq!(loaded.hud_mode, HudMode::Standard);
        assert_eq!(loaded.ui_scale, UiScaleSetting::Auto);
        assert!(!loaded.invert_y);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn corrupt_user_prefs_creates_bak_and_does_not_get_overwritten_and_save_is_atomic() {
        let dir = std::env::temp_dir().join(format!(
            "aimtrainer_t2_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("user_config.json");
        let corrupt = "{corrupt json without closing brace";
        fs::write(&path, corrupt).unwrap();

        let _cfg = parse_and_load_with_env_and_loader(
            &[],
            |_| None,
            |_| unreachable!(),
            Some(path.clone()),
        )
        .unwrap();
        let bak = path.with_extension("json.bak");
        assert!(bak.exists(), "corrupt prefs must be backed up to .bak");
        assert_eq!(fs::read_to_string(&bak).unwrap(), corrupt);

        // Attempting to save prefs after a load parse error must not wipe the file.
        let atomic_path = dir.join("atomic_prefs.json");
        save_user_prefs(&atomic_path, &UserPrefs::default()).unwrap();
        assert!(atomic_path.exists());
        assert!(!atomic_path.with_extension("json.tmp").exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn out_of_range_persisted_user_prefs_are_non_fatal_at_launch() {
        let dir = std::env::temp_dir().join(format!(
            "aimtrainer_t3_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("user_config.json");
        let bad_prefs = r#"{
            "game": "not_a_real_game",
            "in_game_sens": -2.0,
            "dpi": 0.0,
            "r6_multiplier": 0.0,
            "fov_deg": 250.0,
            "duration_secs": -5.0,
            "crosshair": { "color": [1.5, -0.2, 0.5, 2.0] },
            "cosmetics": { "target_color": [2.0, -1.0, 0.5, 1.0], "target_metallic": 5.0 },
            "render_options": { "max_queued_frames": 9 },
            "audio": { "hit_sound_cooldown_secs": -0.5 },
            "mousepad_cm": 10.0
        }"#;
        fs::write(&path, bad_prefs).unwrap();

        let cfg = parse_and_load_with_env_and_loader(
            &[],
            |_| None,
            |_| unreachable!(),
            Some(path.clone()),
        )
        .expect("out-of-range persisted prefs must not fail launch");
        let def = UserPrefs::default();
        assert_eq!(cfg.sensitivity.game.cli_name(), def.game);
        assert_eq!(cfg.sensitivity.in_game_sens, def.in_game_sens);
        assert_eq!(cfg.sensitivity.dpi, def.dpi);
        assert_eq!(cfg.sensitivity.fov_deg, def.fov_deg);
        assert_eq!(cfg.r6_multiplier, def.r6_multiplier);
        assert_eq!(cfg.scenario.duration_secs, def.duration_secs);
        assert_eq!(cfg.crosshair.color, [1.0, 0.0, 0.5, 1.0]);
        assert_eq!(cfg.cosmetics.target_color, [1.0, 0.0, 0.5, 1.0]);
        assert_eq!(cfg.cosmetics.target_metallic, 1.0);
        assert_eq!(cfg.render_options.max_queued_frames, 3);
        assert_eq!(cfg.mousepad_cm, 0.0);
        assert_eq!(
            cfg.audio.hit_sound_cooldown_secs,
            def.audio.hit_sound_cooldown_secs
        );

        // Explicit invalid CLI flags must still error as required by e2e boundary tests.
        assert!(parse_and_load(&args(&["--dpi", "0"])).is_err());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn per_game_profiles_persist_without_conflicting_between_valorant_and_overwatch() {
        let mut profiles = BTreeMap::new();
        let mut sens = SensitivityConfig {
            game: GameId::Valorant,
            in_game_sens: 0.35,
            dpi: 800.0,
            fov_deg: 103.0,
            ..SensitivityConfig::default()
        };
        let mut r6_mult = R6S_DEFAULT_MULTIPLIER;
        let mut weapon = WeaponKind::TacticalRifle;
        let mut crosshair = CrosshairBuilderConfig::default();

        // Switch from Valorant -> Overwatch and customize Overwatch sens/DPI/FOV/weapon
        switch_game_profile(
            &mut profiles,
            GameId::Valorant,
            GameId::Overwatch,
            &mut sens,
            &mut r6_mult,
            &mut weapon,
            &mut crosshair,
        );
        assert_eq!(sens.game, GameId::Overwatch);
        sens.in_game_sens = 4.5;
        sens.dpi = 1600.0;
        sens.fov_deg = 100.0;
        weapon = WeaponKind::Classic;

        // Switch back Overwatch -> Valorant: Valorant settings must be intact!
        switch_game_profile(
            &mut profiles,
            GameId::Overwatch,
            GameId::Valorant,
            &mut sens,
            &mut r6_mult,
            &mut weapon,
            &mut crosshair,
        );
        assert_eq!(sens.game, GameId::Valorant);
        assert!((sens.in_game_sens - 0.35).abs() < 1e-9);
        assert!((sens.dpi - 800.0).abs() < 1e-9);
        assert!((sens.fov_deg - 103.0).abs() < 1e-9);
        assert_eq!(weapon, WeaponKind::TacticalRifle);

        // Save to disk and reload via resolve_config with --game overwatch
        let dir = std::env::temp_dir().join(format!(
            "aimtrainer_profiles_test_{}",
            std::process::id()
        ));
        let _ = fs::create_dir_all(&dir);
        let prefs_path = dir.join("user_prefs.json");
        let prefs = UserPrefs {
            game: GameId::Valorant.cli_name().to_string(),
            in_game_sens: sens.in_game_sens,
            dpi: sens.dpi,
            fov_deg: sens.fov_deg,
            weapon,
            game_profiles: profiles.clone(),
            target_size_scale: 1.5,
            strafe_speed_scale: 1.25,
            allow_free_movement: true,
            target_count_override: Some(4),
            bounds_mode: PlayerBoundsMode::WalledZone,
            show_boundary_walls: true,
            varied_target_sizes: true,
            ..UserPrefs::default()
        };
        save_user_prefs(&prefs_path, &prefs).expect("save_user_prefs");

        // Launch with --game overwatch -> should load persisted Overwatch sens (4.5, 1600 DPI, 100 FOV)
        let ow_cfg = parse_and_load_with_env_and_loader(
            &["--game".to_string(), "overwatch".to_string()],
            |_| None,
            load_file_config,
            Some(prefs_path.clone()),
        )
        .expect("resolve overwatch");
        assert_eq!(ow_cfg.sensitivity.game, GameId::Overwatch);
        assert!((ow_cfg.sensitivity.in_game_sens - 4.5).abs() < 1e-9);
        assert!((ow_cfg.sensitivity.dpi - 1600.0).abs() < 1e-9);
        assert!((ow_cfg.sensitivity.fov_deg - 100.0).abs() < 1e-9);

        // Customization fields also round-trip cleanly
        assert!((ow_cfg.scenario.target_size_scale - 1.5).abs() < 1e-9);
        assert!((ow_cfg.scenario.strafe_speed_scale - 1.25).abs() < 1e-9);
        assert!(ow_cfg.scenario.allow_free_movement);
        assert_eq!(ow_cfg.scenario.target_count_override, Some(4));
        assert_eq!(ow_cfg.scenario.bounds_mode, PlayerBoundsMode::WalledZone);
        assert!(ow_cfg.show_boundary_walls);
        assert!(ow_cfg.scenario.varied_target_sizes);

        // Launch default (Valorant) -> should still have Valorant 0.35 sens
        let val_cfg = parse_and_load_with_env_and_loader(
            &[],
            |_| None,
            load_file_config,
            Some(prefs_path.clone()),
        )
        .expect("resolve valorant");
        assert_eq!(val_cfg.sensitivity.game, GameId::Valorant);
        assert!((val_cfg.sensitivity.in_game_sens - 0.35).abs() < 1e-9);
        assert!((val_cfg.sensitivity.dpi - 800.0).abs() < 1e-9);

        let _ = fs::remove_dir_all(&dir);
    }
}
