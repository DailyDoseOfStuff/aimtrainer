//! Per-game profiles (Valorant, Overwatch): sensitivity, FOV, zoom, movement and hitbox
//! numbers that every drill reads. Defaults are embedded from `aim_core/profiles/*.json`;
//! user copies live at `<prefs dir>/profiles/<game>.json`.
//!
//! App usage:
//! - `GameProfile::load_or_default(prefs_dir, Game::Valorant)` -> `(profile, Option<warning>)`.
//!   A bad user file is reported, never overwritten here.
//! - edit fields, then `profile.save(prefs_dir)` (validates first, atomic write).
//! - `profile.cm_per_360()`, `profile.to_sensitivity_config()`, `profile.hitbox()`.

use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::sensitivity::{AdsConfig, GameId, SensitivityConfig};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Game {
    Valorant,
    Overwatch,
}

impl Game {
    pub const ALL: [Game; 2] = [Game::Valorant, Game::Overwatch];

    pub fn slug(self) -> &'static str {
        match self {
            Game::Valorant => "valorant",
            Game::Overwatch => "overwatch",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Game::Valorant => "Valorant",
            Game::Overwatch => "Overwatch",
        }
    }

    pub fn game_id(self) -> GameId {
        match self {
            Game::Valorant => GameId::Valorant,
            Game::Overwatch => GameId::Overwatch,
        }
    }

    fn default_json(self) -> &'static str {
        match self {
            Game::Valorant => include_str!("../profiles/valorant.json"),
            Game::Overwatch => include_str!("../profiles/overwatch.json"),
        }
    }
}

/// Ground/air movement numbers (m, s). Shared by player and bots via `movement::Mover`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MovementParams {
    pub run_speed: f64,
    /// Ground acceleration toward the wished velocity (m/s^2).
    pub accel: f64,
    /// Time to stop from run speed with no input (s).
    pub stop_time: f64,
    pub jump_speed: f64,
    pub gravity: f64,
    /// 0..=1 fraction of ground accel available in the air.
    pub air_control: f64,
    /// Optional passive release curve `[k, c]`: with no keys held the speed follows
    /// `v(t) = v0 * exp(-k t) - c t` (clamped to 0) instead of the linear `stop_time` brake.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decay: Option<[f64; 2]>,
}

/// Target hitbox: head sphere + body capsule, heights from the feet (m).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Hitbox {
    pub head_radius: f64,
    pub head_y: f64,
    pub body_radius: f64,
    pub body_height: f64,
    /// Head centre while crouched (m). `None` = bots never crouch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crouch_head_y: Option<f64>,
}

/// One corner-peek style for the peek drills. Every number is an unverified placeholder.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PeekStyle {
    pub name: String,
    /// Body width visible past the corner sightline at full exposure, min..max (m).
    pub exposure: [f64; 2],
    /// Time held at full exposure before retreating, min..max (s). `[0, 0]` = stays out.
    pub hold: [f64; 2],
    /// Lane speed while swinging out and back (m/s).
    pub speed: f64,
    /// Crouches once fully out.
    #[serde(default)]
    pub crouch: bool,
    /// Bait: never shoots back and should not be shot (head kept hidden or info only).
    #[serde(default)]
    pub bait: bool,
    /// Weight in the mixed defender hold (0 = not in that mix).
    #[serde(default)]
    pub weight: f64,
}

/// Peek-drill data (bot styles and grading references). Placeholders, our own numbers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PeekParams {
    pub styles: Vec<PeekStyle>,
    /// Human reaction used for the ideal hold gap `v * (reaction + delay)` (s).
    pub ref_reaction: f64,
    /// Share of baits in bait-and-punish (0..=1).
    pub bait_share: f64,
}

impl PeekParams {
    pub fn style(&self, name: &str) -> Option<usize> {
        self.styles.iter().position(|s| s.name == name)
    }
}

/// Valorant-style penalty: faster than `still_speed` (m/s) = shot gets random spread.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct MovingPenalty {
    pub still_speed: f64,
    pub spread_deg: f64,
}

/// Our own generic recoil: per-shot pitch kick + random yaw, exponential recovery.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Recoil {
    pub pitch_kick_deg: f64,
    pub yaw_jitter_deg: f64,
    pub recovery_per_s: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameProfile {
    pub game: Game,
    #[serde(default, rename = "_note")]
    pub note: String,
    pub sens: f64,
    pub dpi: f64,
    /// Horizontal FOV, 16:9. Valorant forced to 103; Overwatch 80..=103.
    pub fov_h: f64,
    /// Valorant: zoom sensitivity multiplier (1.0). Overwatch: relative zoom sens % (30).
    pub zoom: f64,
    /// Placeholder scoped FOV.
    pub zoom_fov_deg: f64,
    pub movement: MovementParams,
    /// Key into `hitboxes` (Overwatch hero class: tank/damage/support).
    pub hero_class: String,
    pub hitboxes: BTreeMap<String, Hitbox>,
    #[serde(default)]
    pub moving_penalty: Option<MovingPenalty>,
    #[serde(default)]
    pub recoil: Option<Recoil>,
    /// Overwatch projectile drill speed (m/s).
    #[serde(default)]
    pub projectile_speed: Option<f64>,
    /// Fixed simulation rate for drills (Hz). `None` = step with the frame time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tick_hz: Option<f64>,
    /// Peek drill bot styles; `None` = use the built-in default for the game.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peek: Option<PeekParams>,
}

fn pos(name: &str, v: f64) -> Result<(), String> {
    if v.is_finite() && v > 0.0 {
        Ok(())
    } else {
        Err(format!("{name} must be finite and > 0 (got {v})"))
    }
}

impl GameProfile {
    pub fn default_for(game: Game) -> Self {
        serde_json::from_str(game.default_json()).expect("embedded profile json is valid")
    }

    /// Checks numbers are finite/positive; clamps OW fov to 80..=103, forces VAL fov 103.
    pub fn validate(&mut self) -> Result<(), String> {
        pos("sens", self.sens)?;
        pos("dpi", self.dpi)?;
        pos("fov_h", self.fov_h)?;
        pos("zoom", self.zoom)?;
        pos("zoom_fov_deg", self.zoom_fov_deg)?;
        if self.zoom_fov_deg >= 180.0 {
            return Err("zoom_fov_deg must be < 180".into());
        }
        match self.game {
            Game::Valorant => self.fov_h = 103.0,
            Game::Overwatch => self.fov_h = self.fov_h.clamp(80.0, 103.0),
        }
        let m = &self.movement;
        for (n, v) in [
            ("run_speed", m.run_speed),
            ("accel", m.accel),
            ("stop_time", m.stop_time),
            ("jump_speed", m.jump_speed),
            ("gravity", m.gravity),
        ] {
            pos(n, v)?;
        }
        if !(0.0..=1.0).contains(&m.air_control) {
            return Err(format!("air_control must be 0..=1 (got {})", m.air_control));
        }
        if !self.hitboxes.contains_key(&self.hero_class) {
            return Err(format!("hero_class '{}' has no hitbox", self.hero_class));
        }
        for (k, h) in &self.hitboxes {
            pos(&format!("{k}.head_radius"), h.head_radius)?;
            pos(&format!("{k}.head_y"), h.head_y)?;
            pos(&format!("{k}.body_radius"), h.body_radius)?;
            pos(&format!("{k}.body_height"), h.body_height)?;
            if h.body_height <= 2.0 * h.body_radius {
                return Err(format!("{k}.body_height must exceed 2*body_radius"));
            }
        }
        if let Some(p) = self.moving_penalty {
            pos("still_speed", p.still_speed)?;
            pos("spread_deg", p.spread_deg)?;
        }
        if let Some(r) = self.recoil {
            pos("pitch_kick_deg", r.pitch_kick_deg)?;
            pos("recovery_per_s", r.recovery_per_s)?;
            if !(r.yaw_jitter_deg.is_finite() && r.yaw_jitter_deg >= 0.0) {
                return Err("yaw_jitter_deg must be >= 0".into());
            }
        }
        if let Some(s) = self.projectile_speed {
            pos("projectile_speed", s)?;
        }
        if let Some(hz) = self.tick_hz {
            pos("tick_hz", hz)?;
        }
        if let Some([k, c]) = m.decay
            && !(k.is_finite() && k >= 0.0 && c.is_finite() && c >= 0.0 && k + c > 0.0)
        {
            return Err("decay [k, c] must be >= 0 and not both 0".into());
        }
        for (k, h) in &self.hitboxes {
            if let Some(y) = h.crouch_head_y {
                pos(&format!("{k}.crouch_head_y"), y)?;
            }
        }
        if let Some(p) = &self.peek {
            pos("ref_reaction", p.ref_reaction)?;
            if !(0.0..=1.0).contains(&p.bait_share) {
                return Err("bait_share must be 0..=1".into());
            }
            if p.styles.is_empty() {
                return Err("peek.styles is empty".into());
            }
            for st in &p.styles {
                let ok = |r: [f64; 2]| r[0].is_finite() && r[0] >= 0.0 && r[1] >= r[0];
                if !(ok(st.exposure) && ok(st.hold) && st.exposure[1] > 0.0) {
                    return Err(format!("peek style '{}' needs 0 <= min <= max", st.name));
                }
                pos(&format!("{}.speed", st.name), st.speed)?;
                if !(st.weight.is_finite() && st.weight >= 0.0) {
                    return Err(format!("peek style '{}' weight must be >= 0", st.name));
                }
            }
        }
        Ok(())
    }

    /// Peek data from this profile, else the built-in default for the game (older saved
    /// profiles have none).
    pub fn peek_params(&self) -> Option<PeekParams> {
        self.peek
            .clone()
            .or_else(|| Self::default_for(self.game).peek)
    }

    /// Hitbox of the selected hero class (validated to exist).
    pub fn hitbox(&self) -> Hitbox {
        self.hitboxes
            .get(&self.hero_class)
            .or_else(|| self.hitboxes.values().next())
            .copied()
            .unwrap_or(Hitbox {
                head_radius: 0.15,
                head_y: 1.6,
                body_radius: 0.3,
                body_height: 1.5,
                crouch_head_y: None,
            })
    }

    /// cm/360 = 360 / (dpi * sens * yaw) * 2.54
    pub fn cm_per_360(&self) -> f64 {
        360.0 / (self.dpi * self.sens * self.game.game_id().yaw_deg_per_count()) * 2.54
    }

    pub fn to_sensitivity_config(&self) -> SensitivityConfig {
        let (ads_multiplier, focal_length_scaling) = match self.game {
            Game::Valorant => (self.zoom, true),
            Game::Overwatch => (self.zoom / 100.0, false),
        };
        SensitivityConfig {
            game: self.game.game_id(),
            in_game_sens: self.sens,
            dpi: self.dpi,
            fov_deg: self.fov_h,
            ads: AdsConfig {
                zoom_fov_deg: self.zoom_fov_deg,
                ads_multiplier,
                focal_length_scaling,
                ..AdsConfig::default()
            },
            ..SensitivityConfig::default()
        }
    }

    pub fn path(prefs_dir: &Path, game: Game) -> PathBuf {
        prefs_dir
            .join("profiles")
            .join(format!("{}.json", game.slug()))
    }

    /// User file if present and valid, else default. Second value = warning for the UI
    /// (the bad file is left untouched).
    pub fn load_or_default(prefs_dir: &Path, game: Game) -> (Self, Option<String>) {
        let path = Self::path(prefs_dir, game);
        let text = match std::fs::read_to_string(&path) {
            Ok(t) => t,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return (Self::default_for(game), None);
            }
            Err(e) => {
                return (
                    Self::default_for(game),
                    Some(format!("{}: {e}; using defaults", path.display())),
                );
            }
        };
        let parsed = serde_json::from_str::<Self>(&text)
            .map_err(|e| e.to_string())
            .and_then(|mut p| {
                if p.game != game {
                    return Err(format!("file is for {}", p.game.slug()));
                }
                p.validate().map(|_| p)
            });
        match parsed {
            Ok(p) => (p, None),
            Err(e) => (
                Self::default_for(game),
                Some(format!("{}: {e}; using defaults", path.display())),
            ),
        }
    }

    /// Validates (clamping fov), then writes atomically.
    pub fn save(&mut self, prefs_dir: &Path) -> Result<(), String> {
        self.validate()?;
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        write_atomic(&Self::path(prefs_dir, self.game), json.as_bytes()).map_err(|e| e.to_string())
    }
}

/// Write via temp file + rename so a crash never leaves a half-written file.
pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_dir(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("aim_core_profile_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn defaults_parse_and_validate() {
        for g in Game::ALL {
            let mut p = GameProfile::default_for(g);
            assert_eq!(p.game, g);
            p.validate().unwrap();
            assert!(p.note.contains("PLACEHOLDER"));
            p.to_sensitivity_config().validate().unwrap();
        }
        assert!(
            GameProfile::default_for(Game::Valorant)
                .moving_penalty
                .is_some()
        );
        assert!(
            GameProfile::default_for(Game::Overwatch)
                .moving_penalty
                .is_none()
        );
        assert!(
            GameProfile::default_for(Game::Overwatch)
                .projectile_speed
                .is_some()
        );
    }

    #[test]
    fn cm_per_360_values() {
        // Defaults are the user's real settings: VAL 800 dpi 0.289, OW 1000 dpi 4.1.
        let v = GameProfile::default_for(Game::Valorant);
        assert_eq!((v.dpi, v.sens), (800.0, 0.289));
        let expect = 360.0 / (800.0 * 0.289 * 0.07) * 2.54;
        assert!((v.cm_per_360() - expect).abs() < 1e-9);
        assert!((v.cm_per_360() - 56.50).abs() < 0.01);
        assert!((v.cm_per_360() - v.to_sensitivity_config().cm_per_360()).abs() < 1e-6);
        let o = GameProfile::default_for(Game::Overwatch);
        assert_eq!((o.dpi, o.sens), (1000.0, 4.1));
        assert!((o.cm_per_360() - 360.0 / (1000.0 * 4.1 * 0.0066) * 2.54).abs() < 1e-9);
        assert!((o.cm_per_360() - 33.79).abs() < 0.01);
        assert!((o.cm_per_360() - o.to_sensitivity_config().cm_per_360()).abs() < 1e-6);
    }

    #[test]
    fn validation_rules() {
        let mut o = GameProfile::default_for(Game::Overwatch);
        o.fov_h = 120.0;
        o.validate().unwrap();
        assert_eq!(o.fov_h, 103.0);
        o.fov_h = 60.0;
        o.validate().unwrap();
        assert_eq!(o.fov_h, 80.0);
        let mut v = GameProfile::default_for(Game::Valorant);
        v.fov_h = 90.0;
        v.validate().unwrap();
        assert_eq!(v.fov_h, 103.0);
        v.sens = f64::NAN;
        assert!(v.validate().is_err());
        let mut v = GameProfile::default_for(Game::Valorant);
        v.dpi = -1.0;
        assert!(v.validate().is_err());
        let mut o = GameProfile::default_for(Game::Overwatch);
        o.hero_class = "nope".into();
        assert!(o.validate().is_err());
    }

    #[test]
    fn sensitivity_mapping() {
        let v = GameProfile::default_for(Game::Valorant).to_sensitivity_config();
        assert_eq!(v.game, GameId::Valorant);
        assert!(v.ads.focal_length_scaling);
        assert_eq!(v.ads.ads_multiplier, 1.0);
        let o = GameProfile::default_for(Game::Overwatch).to_sensitivity_config();
        assert_eq!(o.game, GameId::Overwatch);
        assert!(!o.ads.focal_length_scaling);
        assert!((o.ads.ads_multiplier - 0.3).abs() < 1e-12);
    }

    #[test]
    fn load_save_and_bad_file_fallback() {
        let dir = tmp_dir("io");
        let (p, w) = GameProfile::load_or_default(&dir, Game::Overwatch);
        assert!(w.is_none());
        let mut p2 = p.clone();
        p2.sens = 4.2;
        p2.hero_class = "tank".into();
        p2.save(&dir).unwrap();
        let (p3, w) = GameProfile::load_or_default(&dir, Game::Overwatch);
        assert!(w.is_none());
        assert_eq!(p3, p2);
        // Bad file: defaults + warning, file untouched.
        let path = GameProfile::path(&dir, Game::Valorant);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, "{ broken").unwrap();
        let (p4, w) = GameProfile::load_or_default(&dir, Game::Valorant);
        assert!(w.is_some());
        assert_eq!(p4, GameProfile::default_for(Game::Valorant));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ broken");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
