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

    /// The profile game for a Settings game; `None` for games with no profile.
    pub fn from_game_id(id: GameId) -> Option<Game> {
        Game::ALL.into_iter().find(|g| g.game_id() == id)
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

/// Special movement of an Overwatch target archetype. Numbers are placeholders.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Ability {
    None,
    /// Instant horizontal teleport of `dist` m, every `every` s (min..max).
    Blink {
        dist: f64,
        every: [f64; 2],
    },
    /// Extra mid-air jumps (with a new strafe direction each).
    AirJumps {
        count: u8,
        speed: f64,
    },
    /// 3D figure-8 flight at `speed` m/s (min..max) around `height` m, with velocity bursts.
    Flight {
        speed: [f64; 2],
        height: f64,
        burst: f64,
    },
    /// Curved wall-ride arcs: horizontal `speed`, vertical wave of `rise` m.
    WallRide {
        speed: f64,
        rise: f64,
    },
    /// Low fast slide: `speed` m/s for `time` s, head centre at `head_y` m, then a jump.
    Slide {
        speed: f64,
        time: f64,
        head_y: f64,
    },
}

/// One Overwatch target archetype (generic name, our own placeholder numbers).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MoveArchetype {
    pub name: String,
    pub speed: f64,
    pub hitbox: Hitbox,
    /// AD-strafe leg length, min..max (s).
    pub strafe: [f64; 2],
    /// Chance a strafe leg is crouched (0..=1).
    #[serde(default)]
    pub crouch_share: f64,
    pub ability: Ability,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FireMode {
    /// Fires at `rate` while the trigger is held.
    Auto,
    /// One shot per click, at most `rate` per second.
    Semi,
    /// Builds charge while on target (`charge_time` s to full), released by a click.
    Charge,
}

/// Generic hitscan weapon profile (zero travel time). Placeholder numbers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HitscanWeapon {
    pub name: String,
    pub label: String,
    pub fire: FireMode,
    /// Shots per second.
    pub rate: f64,
    pub damage: f64,
    /// Head damage multiplier.
    pub crit_mult: f64,
    /// Random cone half-angle per shot (deg).
    #[serde(default)]
    pub spread_deg: f64,
    /// Scoped FOV (deg) used when aiming down sights.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zoom_fov: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub charge_time: Option<f64>,
}

/// Overwatch hitscan drill data. Every number is an unverified placeholder.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OwParams {
    /// Bot ground acceleration: high = near-instant strafe reversal (m/s^2).
    pub bot_accel: f64,
    pub archetypes: Vec<MoveArchetype>,
    pub weapons: Vec<HitscanWeapon>,
    /// Drill slug -> default weapon name.
    pub drill_weapons: BTreeMap<String, String>,
    /// Bot health range for the brawl (min..max).
    pub bot_hp: [f64; 2],
    /// Bots at once in the brawl (min..max).
    pub brawl_bots: [u8; 2],
    /// Engagement distances (min..max, m).
    pub close_range: [f64; 2],
    pub mid_range: [f64; 2],
    pub long_range: [f64; 2],
    /// High-ground ledge height (min..max, m).
    pub ledge_height: [f64; 2],
    /// Corner peek styles for the cover-dance and scoped duel.
    pub peeks: Vec<PeekStyle>,
}

impl OwParams {
    pub fn archetype(&self, name: &str) -> Option<usize> {
        self.archetypes.iter().position(|a| a.name == name)
    }
    pub fn weapon(&self, name: &str) -> Option<&HitscanWeapon> {
        self.weapons.iter().find(|w| w.name == name)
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
    /// Overwatch archetypes, weapons and arena ranges; `None` = built-in default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ow: Option<OwParams>,
    /// Chosen hitscan weapon for Overwatch drills; `None` = each drill's default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weapon: Option<String>,
    /// Last sensitivity finder result for this game.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finder: Option<FinderResult>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FinderResult {
    pub cm_per_360: f64,
    pub confidence_pct: f64,
}

fn pos(name: &str, v: f64) -> Result<(), String> {
    if v.is_finite() && v > 0.0 {
        Ok(())
    } else {
        Err(format!("{name} must be finite and > 0 (got {v})"))
    }
}

fn range_ok(name: &str, r: [f64; 2]) -> Result<(), String> {
    if r[0].is_finite() && r[0] > 0.0 && r[1] >= r[0] {
        Ok(())
    } else {
        Err(format!("{name} needs 0 < min <= max (got {r:?})"))
    }
}

fn validate_ow(o: &OwParams) -> Result<(), String> {
    pos("bot_accel", o.bot_accel)?;
    if o.archetypes.is_empty() || o.weapons.is_empty() {
        return Err("ow needs archetypes and weapons".into());
    }
    for a in &o.archetypes {
        pos(&format!("{}.speed", a.name), a.speed)?;
        range_ok(&format!("{}.strafe", a.name), a.strafe)?;
        let h = a.hitbox;
        for (n, v) in [
            ("head_radius", h.head_radius),
            ("head_y", h.head_y),
            ("body_radius", h.body_radius),
            ("body_height", h.body_height),
        ] {
            pos(&format!("{}.{n}", a.name), v)?;
        }
        if h.body_height <= 2.0 * h.body_radius {
            return Err(format!("{}.body_height must exceed 2*body_radius", a.name));
        }
        if !(0.0..=1.0).contains(&a.crouch_share) {
            return Err(format!("{}.crouch_share must be 0..=1", a.name));
        }
        match a.ability {
            Ability::None => {}
            Ability::Blink { dist, every } => {
                pos("blink.dist", dist)?;
                range_ok("blink.every", every)?;
            }
            Ability::AirJumps { speed, .. } => pos("air_jumps.speed", speed)?,
            Ability::Flight {
                speed,
                height,
                burst,
            } => {
                range_ok("flight.speed", speed)?;
                pos("flight.height", height)?;
                pos("flight.burst", burst)?;
            }
            Ability::WallRide { speed, rise } => {
                pos("wall_ride.speed", speed)?;
                pos("wall_ride.rise", rise)?;
            }
            Ability::Slide {
                speed,
                time,
                head_y,
            } => {
                pos("slide.speed", speed)?;
                pos("slide.time", time)?;
                pos("slide.head_y", head_y)?;
            }
        }
    }
    for w in &o.weapons {
        pos(&format!("{}.rate", w.name), w.rate)?;
        pos(&format!("{}.damage", w.name), w.damage)?;
        pos(&format!("{}.crit_mult", w.name), w.crit_mult)?;
        if !(w.spread_deg.is_finite() && w.spread_deg >= 0.0) {
            return Err(format!("{}.spread_deg must be >= 0", w.name));
        }
        if let Some(z) = w.zoom_fov
            && !(z > 0.0 && z < 180.0)
        {
            return Err(format!("{}.zoom_fov must be 0..180", w.name));
        }
        if w.fire == FireMode::Charge {
            pos(
                &format!("{}.charge_time", w.name),
                w.charge_time.unwrap_or(0.0),
            )?;
        }
    }
    for (slug, w) in &o.drill_weapons {
        if o.weapon(w).is_none() {
            return Err(format!("drill_weapons.{slug}: unknown weapon '{w}'"));
        }
    }
    range_ok("bot_hp", o.bot_hp)?;
    if o.brawl_bots[0] == 0 || o.brawl_bots[1] < o.brawl_bots[0] || o.brawl_bots[1] > 4 {
        return Err("brawl_bots needs 1 <= min <= max <= 4".into());
    }
    range_ok("close_range", o.close_range)?;
    range_ok("mid_range", o.mid_range)?;
    range_ok("long_range", o.long_range)?;
    range_ok("ledge_height", o.ledge_height)?;
    if o.peeks.is_empty() {
        return Err("ow.peeks is empty".into());
    }
    for st in &o.peeks {
        range_ok(&format!("{}.exposure", st.name), st.exposure)?;
        if !(st.hold[0] >= 0.0 && st.hold[1] >= st.hold[0]) {
            return Err(format!("{}.hold needs 0 <= min <= max", st.name));
        }
        pos(&format!("{}.speed", st.name), st.speed)?;
    }
    Ok(())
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
            if !p.styles.iter().any(|s| !s.bait) {
                return Err("peek.styles needs at least one non-bait style".into());
            }
            if p.bait_share > 0.0 && !p.styles.iter().any(|s| s.bait) {
                return Err("peek.styles needs at least one bait style when bait_share > 0".into());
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
        if let Some(o) = &self.ow {
            validate_ow(o)?;
        }
        if let Some(w) = &self.weapon {
            let valid = self.ow_params().is_some_and(|o| o.weapon(w).is_some());
            if !valid {
                return Err(format!("weapon '{w}' is not in ow.weapons"));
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

    /// Overwatch drill data from this profile, else the built-in default (Overwatch only).
    pub fn ow_params(&self) -> Option<OwParams> {
        self.ow.clone().or_else(|| Self::default_for(self.game).ow)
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
            Err(e) => {
                let bak = path.with_extension("json.bak");
                let saved = std::fs::copy(&path, &bak).is_ok();
                (
                    Self::default_for(game),
                    Some(format!(
                        "{}: {e}; {}",
                        path.display(),
                        if saved {
                            format!("backed up to {}", bak.display())
                        } else {
                            "using defaults".to_string()
                        }
                    )),
                )
            }
        }
    }

    /// Validates (clamping fov), omits unmodified built-in blocks, then writes atomically.
    pub fn save(&mut self, prefs_dir: &Path) -> Result<(), String> {
        self.validate()?;
        let def = Self::default_for(self.game);
        if self.peek.as_ref() == def.peek.as_ref() {
            self.peek = None;
        }
        if self.ow.as_ref() == def.ow.as_ref() {
            self.ow = None;
        }
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        write_atomic(&Self::path(prefs_dir, self.game), json.as_bytes()).map_err(|e| e.to_string())
    }
}

/// Write via temp file + rename so a crash never leaves a half-written file.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(dir) = path.parent()
        && !dir.as_os_str().is_empty()
    {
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
    fn old_saved_profiles_without_new_fields_still_load() {
        // Files saved before tick_hz / peek / ow / weapon existed.
        let dir = tmp_dir("old");
        for g in Game::ALL {
            let mut v: serde_json::Value = serde_json::from_str(g.default_json()).unwrap();
            let obj = v.as_object_mut().unwrap();
            for k in ["tick_hz", "peek", "ow", "weapon", "_note"] {
                obj.remove(k);
            }
            let path = GameProfile::path(&dir, g);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, v.to_string()).unwrap();
            let (p, w) = GameProfile::load_or_default(&dir, g);
            assert!(w.is_none(), "{w:?}");
            assert!(p.peek.is_none() && p.ow.is_none() && p.weapon.is_none());
            // Drill data falls back to the built-in defaults.
            assert_eq!(p.peek_params().is_some(), g == Game::Valorant);
            assert_eq!(p.ow_params().is_some(), g == Game::Overwatch);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn validation_rejects_values_that_would_panic_the_drills() {
        let bad_v: [fn(&mut GameProfile); 4] = [
            |p| p.peek.as_mut().unwrap().bait_share = 1.5,
            |p| p.peek.as_mut().unwrap().styles[0].exposure = [0.5, 0.2],
            |p| p.peek.as_mut().unwrap().styles[0].weight = -1.0,
            |p| p.peek.as_mut().unwrap().styles.clear(),
        ];
        for f in bad_v {
            let mut p = GameProfile::default_for(Game::Valorant);
            f(&mut p);
            assert!(p.validate().is_err(), "{:?}", p.peek);
        }
        let bad_o: [fn(&mut GameProfile); 5] = [
            |p| p.weapon = Some("nope".into()),
            |p| p.ow.as_mut().unwrap().brawl_bots = [0, 3],
            |p| p.ow.as_mut().unwrap().bot_hp = [300.0, 200.0],
            |p| p.ow.as_mut().unwrap().archetypes[0].crouch_share = 2.0,
            |p| p.ow.as_mut().unwrap().weapons[0].rate = 0.0,
        ];
        for f in bad_o {
            let mut p = GameProfile::default_for(Game::Overwatch);
            f(&mut p);
            assert!(p.validate().is_err());
        }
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

    #[test]
    fn t4_profile_layering_and_validation_regressions() {
        let dir = tmp_dir("t4_layering");

        // (a) Saving unmodified peek / ow blocks omits them from JSON so built-in updates flow through.
        let mut val = GameProfile::default_for(Game::Valorant);
        val.save(&dir).unwrap();
        let val_json = std::fs::read_to_string(GameProfile::path(&dir, Game::Valorant)).unwrap();
        let val_val: serde_json::Value = serde_json::from_str(&val_json).unwrap();
        assert!(
            val_val.get("peek").is_none(),
            "unmodified peek block must not be serialized"
        );

        let mut ow = GameProfile::default_for(Game::Overwatch);
        ow.save(&dir).unwrap();
        let ow_json = std::fs::read_to_string(GameProfile::path(&dir, Game::Overwatch)).unwrap();
        let ow_val: serde_json::Value = serde_json::from_str(&ow_json).unwrap();
        assert!(
            ow_val.get("ow").is_none(),
            "unmodified ow block must not be serialized"
        );

        // (b) validate() rejects an invalid weapon even when self.ow is None.
        let mut ow_no_block = GameProfile::default_for(Game::Overwatch);
        ow_no_block.ow = None;
        ow_no_block.weapon = Some("not_a_weapon".into());
        assert!(
            ow_no_block.validate().is_err(),
            "invalid weapon must fail even when ow is None"
        );

        // (d) validate_ow() rejects brawl_bots[1] > 4.
        let mut ow_bad_bots = GameProfile::default_for(Game::Overwatch);
        ow_bad_bots.ow.as_mut().unwrap().brawl_bots = [1, 5];
        assert!(
            ow_bad_bots.validate().is_err(),
            "brawl_bots[1] > 4 must be rejected"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn t6_m7_load_or_default_backs_up_corrupt_profile_to_json_bak() {
        let dir = tmp_dir("t6_m7_bak");
        let path = GameProfile::path(&dir, Game::Valorant);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let corrupt = "{ corrupt profile json";
        std::fs::write(&path, corrupt).unwrap();

        let (p, warn) = GameProfile::load_or_default(&dir, Game::Valorant);
        assert!(warn.is_some());
        assert_eq!(p, GameProfile::default_for(Game::Valorant));

        let bak = path.with_extension("json.bak");
        assert!(
            bak.exists(),
            "corrupt profile must be backed up to .json.bak"
        );
        assert_eq!(std::fs::read_to_string(&bak).unwrap(), corrupt);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn t7_11_validate_rejects_peek_without_real_or_required_bait_style() {
        let mut all_bait = GameProfile::default_for(Game::Valorant);
        for st in &mut all_bait.peek.as_mut().unwrap().styles {
            st.bait = true;
        }
        assert!(
            all_bait.validate().is_err(),
            "peek.styles with no non-bait style must fail validation"
        );

        let mut no_bait = GameProfile::default_for(Game::Valorant);
        let peek = no_bait.peek.as_mut().unwrap();
        peek.bait_share = 0.4;
        for st in &mut peek.styles {
            st.bait = false;
        }
        assert!(
            no_bait.validate().is_err(),
            "peek with bait_share > 0 and no bait style must fail validation"
        );
    }

    #[test]
    fn finder_result_old_json_loads_and_saved_result_survives_reload() {
        // Embedded defaults are old-format JSON with no `finder` key.
        for g in Game::ALL {
            assert!(!g.default_json().contains("\"finder\""));
            assert_eq!(GameProfile::default_for(g).finder, None);
        }
        let dir = tmp_dir("finder_result");
        let mut p = GameProfile::default_for(Game::Valorant);
        p.finder = Some(FinderResult {
            cm_per_360: 52.3,
            confidence_pct: 91.0,
        });
        p.save(&dir).unwrap();
        let (loaded, warn) = GameProfile::load_or_default(&dir, Game::Valorant);
        assert_eq!(warn, None);
        assert_eq!(loaded.finder, p.finder);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
