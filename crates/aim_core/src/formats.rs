//! Clean-room parsers and writers for KovaaK `.sce` scenarios, Reflex `.map` v8 maps,
//! `Palette.ini`, and `Themes/*.json` visual themes.

use serde::de::{self, SeqAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;
use std::fmt;

#[derive(Debug, Clone, PartialEq)]
pub struct FormatError(pub String);

impl fmt::Display for FormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for FormatError {}

fn parse_bool_str(s: &str) -> Result<bool, FormatError> {
    match s.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" => Ok(true),
        "false" | "0" | "no" => Ok(false),
        _ => Err(FormatError(format!("invalid boolean '{s}'"))),
    }
}

fn parse_f64_str(s: &str, field: &str) -> Result<f64, FormatError> {
    let v = s
        .trim()
        .parse::<f64>()
        .map_err(|_| FormatError(format!("invalid float for {field}: '{s}'")))?;
    if !v.is_finite() {
        return Err(FormatError(format!("non-finite float for {field}: '{s}'")));
    }
    Ok(v)
}

fn parse_list_str(s: &str) -> Vec<String> {
    s.split([';', ','])
        .map(str::trim)
        .filter(|t| !t.is_empty())
        .map(ToString::to_string)
        .collect()
}

// ---------------------------------------------------------------------------
// KovaaK `.sce` parser / writer
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CharacterProfile {
    pub name: String,
    pub max_health: f64,
    pub max_speed: f64,
    pub acceleration: f64,
    pub friction: f64,
    pub jump_velocity: f64,
    pub gravity: f64,
    pub main_bb_radius: f64,
    pub proj_bb_radius: f64,
    pub has_head: bool,
    pub head_radius: f64,
    pub head_height_offset: f64,
    pub height: f64,
    pub weapons: Vec<String>,
    pub dodge_profile: String,
    pub extra: BTreeMap<String, String>,
}

impl Default for CharacterProfile {
    fn default() -> Self {
        Self {
            name: String::new(),
            max_health: 100.0,
            max_speed: 500.0,
            acceleration: 3000.0,
            friction: 6.0,
            jump_velocity: 300.0,
            gravity: 800.0,
            main_bb_radius: 0.35,
            proj_bb_radius: 0.35,
            has_head: false,
            head_radius: 0.20,
            head_height_offset: 0.65,
            height: 1.8,
            weapons: Vec::new(),
            dodge_profile: String::new(),
            extra: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WeaponProfile {
    pub name: String,
    pub time_between_shots: f64,
    pub damage_per_shot: f64,
    pub shots_per_burst: u32,
    pub burst_delay: f64,
    pub magazine_size: u32,
    pub reload_time: f64,
    pub is_hitscan: bool,
    pub projectile_speed: f64,
    pub spread: f64,
    pub ads_zoom_fov: f64,
    pub ads_sens_scale: f64,
    pub full_auto: bool,
    pub ammo_per_shot: u32,
    pub knockback: f64,
    pub extra: BTreeMap<String, String>,
}

impl Default for WeaponProfile {
    fn default() -> Self {
        Self {
            name: String::new(),
            time_between_shots: 0.1,
            damage_per_shot: 100.0,
            shots_per_burst: 1,
            burst_delay: 0.0,
            magazine_size: 30,
            reload_time: 1.5,
            is_hitscan: true,
            projectile_speed: 0.0,
            spread: 0.0,
            ads_zoom_fov: 0.0,
            ads_sens_scale: 1.0,
            full_auto: false,
            ammo_per_shot: 1,
            knockback: 0.0,
            extra: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BotProfile {
    pub name: String,
    pub character_profile: String,
    pub dodge_profile: String,
    pub weapon_profile: String,
    pub min_dist: f64,
    pub max_dist: f64,
    pub aim_skill: f64,
    pub reaction_time: f64,
    pub see_through_walls: bool,
    pub extra: BTreeMap<String, String>,
}

impl Default for BotProfile {
    fn default() -> Self {
        Self {
            name: String::new(),
            character_profile: String::new(),
            dodge_profile: String::new(),
            weapon_profile: String::new(),
            min_dist: 5.0,
            max_dist: 30.0,
            aim_skill: 0.5,
            reaction_time: 0.25,
            see_through_walls: false,
            extra: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DodgeProfile {
    pub name: String,
    pub min_profile_time: f64,
    pub max_profile_time: f64,
    pub min_strafe_time: f64,
    pub max_strafe_time: f64,
    pub left_strafe_prob: f64,
    pub right_strafe_prob: f64,
    pub forward_strafe_prob: f64,
    pub back_strafe_prob: f64,
    pub jump_prob: f64,
    pub crouch_prob: f64,
    pub toggle_left_right: bool,
    pub toggle_forward_back: bool,
    pub extra: BTreeMap<String, String>,
}

impl Default for DodgeProfile {
    fn default() -> Self {
        Self {
            name: String::new(),
            min_profile_time: 1.0,
            max_profile_time: 3.0,
            min_strafe_time: 0.3,
            max_strafe_time: 1.0,
            left_strafe_prob: 0.5,
            right_strafe_prob: 0.5,
            forward_strafe_prob: 0.0,
            back_strafe_prob: 0.0,
            jump_prob: 0.0,
            crouch_prob: 0.0,
            toggle_left_right: true,
            toggle_forward_back: false,
            extra: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct KovaakScenario {
    pub name: String,
    pub timelimit: f64,
    pub player_profile: String,
    pub added_bots: Vec<String>,
    pub map_name: String,
    pub map_scale: f64,
    pub timescale: f64,
    pub player_max_lives: i32,
    pub invincible_player: bool,
    pub invincible_bots: bool,
    pub block_cheats: bool,
    pub block_projectile_predictors: bool,
    pub score_per_damage: f64,
    pub score_per_kill: f64,
    pub score_per_hit: f64,
    pub score_per_time: f64,
    pub score_per_midair_direct: f64,
    pub score_loss_per_reload: f64,
    pub aim_type_tag: String,
    pub aim_sub_type_tag: String,
    pub search_tags: Vec<String>,
    pub extra: BTreeMap<String, String>,
    pub character_profiles: Vec<CharacterProfile>,
    pub weapon_profiles: Vec<WeaponProfile>,
    pub bot_profiles: Vec<BotProfile>,
    pub dodge_profiles: Vec<DodgeProfile>,
}

impl Default for KovaakScenario {
    fn default() -> Self {
        Self {
            name: String::new(),
            timelimit: 60.0,
            player_profile: String::new(),
            added_bots: Vec::new(),
            map_name: String::new(),
            map_scale: 1.0,
            timescale: 1.0,
            player_max_lives: 0,
            invincible_player: true,
            invincible_bots: false,
            block_cheats: false,
            block_projectile_predictors: false,
            score_per_damage: 0.0,
            score_per_kill: 1.0,
            score_per_hit: 0.0,
            score_per_time: 0.0,
            score_per_midair_direct: 0.0,
            score_loss_per_reload: 0.0,
            aim_type_tag: String::new(),
            aim_sub_type_tag: String::new(),
            search_tags: Vec::new(),
            extra: BTreeMap::new(),
            character_profiles: Vec::new(),
            weapon_profiles: Vec::new(),
            bot_profiles: Vec::new(),
            dodge_profiles: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SceSection {
    Header,
    Character(usize),
    Weapon(usize),
    Bot(usize),
    Dodge(usize),
}

pub fn parse_sce(input: &str) -> Result<KovaakScenario, FormatError> {
    let mut sce = KovaakScenario::default();
    let mut section = SceSection::Header;

    for (line_idx, raw_line) in input.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let hdr = line[1..line.len() - 1].trim();
            section = match hdr.to_ascii_lowercase().as_str() {
                "scenario" | "header" => SceSection::Header,
                "character profile" => {
                    sce.character_profiles.push(CharacterProfile::default());
                    SceSection::Character(sce.character_profiles.len() - 1)
                }
                "weapon profile" => {
                    sce.weapon_profiles.push(WeaponProfile::default());
                    SceSection::Weapon(sce.weapon_profiles.len() - 1)
                }
                "bot profile" => {
                    sce.bot_profiles.push(BotProfile::default());
                    SceSection::Bot(sce.bot_profiles.len() - 1)
                }
                "dodge profile" => {
                    sce.dodge_profiles.push(DodgeProfile::default());
                    SceSection::Dodge(sce.dodge_profiles.len() - 1)
                }
                _ => {
                    return Err(FormatError(format!(
                        "line {}: unknown .sce section '[{hdr}]'",
                        line_idx + 1
                    )));
                }
            };
            continue;
        }

        let Some((k_raw, v_raw)) = line.split_once('=') else {
            return Err(FormatError(format!(
                "line {}: expected Key=Value, got '{line}'",
                line_idx + 1
            )));
        };
        let key = k_raw.trim();
        let val = v_raw.trim();

        match section {
            SceSection::Header => apply_header_kv(&mut sce, key, val)?,
            SceSection::Character(idx) => {
                apply_character_kv(&mut sce.character_profiles[idx], key, val)?;
            }
            SceSection::Weapon(idx) => {
                apply_weapon_kv(&mut sce.weapon_profiles[idx], key, val)?;
            }
            SceSection::Bot(idx) => {
                apply_bot_kv(&mut sce.bot_profiles[idx], key, val)?;
            }
            SceSection::Dodge(idx) => {
                apply_dodge_kv(&mut sce.dodge_profiles[idx], key, val)?;
            }
        }
    }

    Ok(sce)
}

fn apply_header_kv(sce: &mut KovaakScenario, key: &str, val: &str) -> Result<(), FormatError> {
    match key {
        "Name" => sce.name = val.to_string(),
        "Timelimit" => sce.timelimit = parse_f64_str(val, key)?,
        "PlayerProfile" => sce.player_profile = val.to_string(),
        "AddedBots" => {
            if !val.is_empty() {
                sce.added_bots.extend(parse_list_str(val));
            }
        }
        "MapName" => sce.map_name = val.to_string(),
        "MapScale" => sce.map_scale = parse_f64_str(val, key)?,
        "Timescale" => sce.timescale = parse_f64_str(val, key)?,
        "PlayerMaxLives" => {
            sce.player_max_lives = val
                .parse::<i32>()
                .map_err(|_| FormatError(format!("invalid integer for {key}: '{val}'")))?;
        }
        "InvinciblePlayer" => sce.invincible_player = parse_bool_str(val)?,
        "InvincibleBots" => sce.invincible_bots = parse_bool_str(val)?,
        "BlockCheats" => sce.block_cheats = parse_bool_str(val)?,
        "BlockProjectilePredictors" => sce.block_projectile_predictors = parse_bool_str(val)?,
        "ScorePerDamage" => sce.score_per_damage = parse_f64_str(val, key)?,
        "ScorePerKill" => sce.score_per_kill = parse_f64_str(val, key)?,
        "ScorePerHit" => sce.score_per_hit = parse_f64_str(val, key)?,
        "ScorePerTime" => sce.score_per_time = parse_f64_str(val, key)?,
        "ScorePerMidairDirect" => sce.score_per_midair_direct = parse_f64_str(val, key)?,
        "ScoreLossPerReload" => sce.score_loss_per_reload = parse_f64_str(val, key)?,
        "AimTypeTag" => sce.aim_type_tag = val.to_string(),
        "AimSubTypeTag" => sce.aim_sub_type_tag = val.to_string(),
        "SearchTags" => {
            if !val.is_empty() {
                sce.search_tags = parse_list_str(val);
            }
        }
        _ => {
            sce.extra.insert(key.to_string(), val.to_string());
        }
    }
    Ok(())
}

fn apply_character_kv(c: &mut CharacterProfile, key: &str, val: &str) -> Result<(), FormatError> {
    match key {
        "Name" => c.name = val.to_string(),
        "MaxHealth" => c.max_health = parse_f64_str(val, key)?,
        "MaxSpeed" | "MoveSpeed" => c.max_speed = parse_f64_str(val, key)?,
        "Acceleration" => c.acceleration = parse_f64_str(val, key)?,
        "Friction" => c.friction = parse_f64_str(val, key)?,
        "JumpVelocity" | "JumpSpeed" => c.jump_velocity = parse_f64_str(val, key)?,
        "Gravity" => c.gravity = parse_f64_str(val, key)?,
        "MainBBRadius" | "Radius" => c.main_bb_radius = parse_f64_str(val, key)?,
        "ProjBBRadius" => c.proj_bb_radius = parse_f64_str(val, key)?,
        "HasHead" => c.has_head = parse_bool_str(val)?,
        "HeadRadius" => c.head_radius = parse_f64_str(val, key)?,
        "HeadHeightOffset" => c.head_height_offset = parse_f64_str(val, key)?,
        "Height" => c.height = parse_f64_str(val, key)?,
        "Weapons" | "WeaponName" => {
            if !val.is_empty() {
                c.weapons.extend(parse_list_str(val));
            }
        }
        "DodgeProfile" => c.dodge_profile = val.to_string(),
        _ => {
            c.extra.insert(key.to_string(), val.to_string());
        }
    }
    Ok(())
}

fn apply_weapon_kv(w: &mut WeaponProfile, key: &str, val: &str) -> Result<(), FormatError> {
    match key {
        "Name" => w.name = val.to_string(),
        "TimeBetweenShots" => w.time_between_shots = parse_f64_str(val, key)?,
        "DamagePerShot" => w.damage_per_shot = parse_f64_str(val, key)?,
        "ShotsPerBurst" => {
            w.shots_per_burst = val
                .parse::<u32>()
                .map_err(|_| FormatError(format!("invalid u32 for {key}: '{val}'")))?;
        }
        "BurstDelay" => w.burst_delay = parse_f64_str(val, key)?,
        "MagazineSize" => {
            w.magazine_size = val
                .parse::<u32>()
                .map_err(|_| FormatError(format!("invalid u32 for {key}: '{val}'")))?;
        }
        "ReloadTime" => w.reload_time = parse_f64_str(val, key)?,
        "IsHitscan" => w.is_hitscan = parse_bool_str(val)?,
        "ProjectileSpeed" => w.projectile_speed = parse_f64_str(val, key)?,
        "Spread" => w.spread = parse_f64_str(val, key)?,
        "AdsZoomFov" | "AimDownSightsZoom" => w.ads_zoom_fov = parse_f64_str(val, key)?,
        "AdsSensScale" | "ZoomSensScale" => w.ads_sens_scale = parse_f64_str(val, key)?,
        "FullAuto" => w.full_auto = parse_bool_str(val)?,
        "AmmoPerShot" => {
            w.ammo_per_shot = val
                .parse::<u32>()
                .map_err(|_| FormatError(format!("invalid u32 for {key}: '{val}'")))?;
        }
        "Knockback" => w.knockback = parse_f64_str(val, key)?,
        _ => {
            w.extra.insert(key.to_string(), val.to_string());
        }
    }
    Ok(())
}

fn apply_bot_kv(b: &mut BotProfile, key: &str, val: &str) -> Result<(), FormatError> {
    match key {
        "Name" => b.name = val.to_string(),
        "CharacterProfile" | "Character" => b.character_profile = val.to_string(),
        "DodgeProfile" => b.dodge_profile = val.to_string(),
        "WeaponProfile" | "Weapon" => b.weapon_profile = val.to_string(),
        "MinDist" | "SpawnMinDist" => b.min_dist = parse_f64_str(val, key)?,
        "MaxDist" | "SpawnMaxDist" => b.max_dist = parse_f64_str(val, key)?,
        "AimSkill" => b.aim_skill = parse_f64_str(val, key)?,
        "ReactionTime" => b.reaction_time = parse_f64_str(val, key)?,
        "SeeThroughWalls" => b.see_through_walls = parse_bool_str(val)?,
        _ => {
            b.extra.insert(key.to_string(), val.to_string());
        }
    }
    Ok(())
}

fn apply_dodge_kv(d: &mut DodgeProfile, key: &str, val: &str) -> Result<(), FormatError> {
    match key {
        "Name" => d.name = val.to_string(),
        "MinProfileTime" => d.min_profile_time = parse_f64_str(val, key)?,
        "MaxProfileTime" => d.max_profile_time = parse_f64_str(val, key)?,
        "MinStrafeTime" => d.min_strafe_time = parse_f64_str(val, key)?,
        "MaxStrafeTime" => d.max_strafe_time = parse_f64_str(val, key)?,
        "LeftStrafeProbability" => d.left_strafe_prob = parse_f64_str(val, key)?,
        "RightStrafeProbability" => d.right_strafe_prob = parse_f64_str(val, key)?,
        "ForwardStrafeProbability" => d.forward_strafe_prob = parse_f64_str(val, key)?,
        "BackStrafeProbability" => d.back_strafe_prob = parse_f64_str(val, key)?,
        "JumpProbability" => d.jump_prob = parse_f64_str(val, key)?,
        "CrouchProbability" => d.crouch_prob = parse_f64_str(val, key)?,
        "ToggleLeftRight" => d.toggle_left_right = parse_bool_str(val)?,
        "ToggleForwardBack" => d.toggle_forward_back = parse_bool_str(val)?,
        _ => {
            d.extra.insert(key.to_string(), val.to_string());
        }
    }
    Ok(())
}

impl KovaakScenario {
    pub fn parse(input: &str) -> Result<Self, FormatError> {
        parse_sce(input)
    }

    pub fn to_sce_string(&self) -> String {
        use std::fmt::Write;
        let mut out = String::new();
        let _ = writeln!(out, "Name={}", self.name);
        let _ = writeln!(out, "Timelimit={}", self.timelimit);
        let _ = writeln!(out, "PlayerProfile={}", self.player_profile);
        let _ = writeln!(out, "AddedBots={}", self.added_bots.join(";"));
        let _ = writeln!(out, "MapName={}", self.map_name);
        let _ = writeln!(out, "MapScale={}", self.map_scale);
        let _ = writeln!(out, "Timescale={}", self.timescale);
        let _ = writeln!(out, "PlayerMaxLives={}", self.player_max_lives);
        let _ = writeln!(out, "InvinciblePlayer={}", self.invincible_player);
        let _ = writeln!(out, "InvincibleBots={}", self.invincible_bots);
        let _ = writeln!(out, "BlockCheats={}", self.block_cheats);
        let _ = writeln!(
            out,
            "BlockProjectilePredictors={}",
            self.block_projectile_predictors
        );
        let _ = writeln!(out, "ScorePerDamage={}", self.score_per_damage);
        let _ = writeln!(out, "ScorePerKill={}", self.score_per_kill);
        let _ = writeln!(out, "ScorePerHit={}", self.score_per_hit);
        let _ = writeln!(out, "ScorePerTime={}", self.score_per_time);
        let _ = writeln!(out, "ScorePerMidairDirect={}", self.score_per_midair_direct);
        let _ = writeln!(out, "ScoreLossPerReload={}", self.score_loss_per_reload);
        let _ = writeln!(out, "AimTypeTag={}", self.aim_type_tag);
        let _ = writeln!(out, "AimSubTypeTag={}", self.aim_sub_type_tag);
        let _ = writeln!(out, "SearchTags={}", self.search_tags.join(";"));
        for (k, v) in &self.extra {
            let _ = writeln!(out, "{k}={v}");
        }

        for c in &self.character_profiles {
            let _ = writeln!(out, "\n[Character Profile]");
            let _ = writeln!(out, "Name={}", c.name);
            let _ = writeln!(out, "MaxHealth={}", c.max_health);
            let _ = writeln!(out, "MaxSpeed={}", c.max_speed);
            let _ = writeln!(out, "Acceleration={}", c.acceleration);
            let _ = writeln!(out, "Friction={}", c.friction);
            let _ = writeln!(out, "JumpVelocity={}", c.jump_velocity);
            let _ = writeln!(out, "Gravity={}", c.gravity);
            let _ = writeln!(out, "MainBBRadius={}", c.main_bb_radius);
            let _ = writeln!(out, "ProjBBRadius={}", c.proj_bb_radius);
            let _ = writeln!(out, "HasHead={}", c.has_head);
            let _ = writeln!(out, "HeadRadius={}", c.head_radius);
            let _ = writeln!(out, "HeadHeightOffset={}", c.head_height_offset);
            let _ = writeln!(out, "Height={}", c.height);
            let _ = writeln!(out, "Weapons={}", c.weapons.join(";"));
            let _ = writeln!(out, "DodgeProfile={}", c.dodge_profile);
            for (k, v) in &c.extra {
                let _ = writeln!(out, "{k}={v}");
            }
        }

        for w in &self.weapon_profiles {
            let _ = writeln!(out, "\n[Weapon Profile]");
            let _ = writeln!(out, "Name={}", w.name);
            let _ = writeln!(out, "TimeBetweenShots={}", w.time_between_shots);
            let _ = writeln!(out, "DamagePerShot={}", w.damage_per_shot);
            let _ = writeln!(out, "ShotsPerBurst={}", w.shots_per_burst);
            let _ = writeln!(out, "BurstDelay={}", w.burst_delay);
            let _ = writeln!(out, "MagazineSize={}", w.magazine_size);
            let _ = writeln!(out, "ReloadTime={}", w.reload_time);
            let _ = writeln!(out, "IsHitscan={}", w.is_hitscan);
            let _ = writeln!(out, "ProjectileSpeed={}", w.projectile_speed);
            let _ = writeln!(out, "Spread={}", w.spread);
            let _ = writeln!(out, "AdsZoomFov={}", w.ads_zoom_fov);
            let _ = writeln!(out, "AdsSensScale={}", w.ads_sens_scale);
            let _ = writeln!(out, "FullAuto={}", w.full_auto);
            let _ = writeln!(out, "AmmoPerShot={}", w.ammo_per_shot);
            let _ = writeln!(out, "Knockback={}", w.knockback);
            for (k, v) in &w.extra {
                let _ = writeln!(out, "{k}={v}");
            }
        }

        for b in &self.bot_profiles {
            let _ = writeln!(out, "\n[Bot Profile]");
            let _ = writeln!(out, "Name={}", b.name);
            let _ = writeln!(out, "CharacterProfile={}", b.character_profile);
            let _ = writeln!(out, "DodgeProfile={}", b.dodge_profile);
            let _ = writeln!(out, "WeaponProfile={}", b.weapon_profile);
            let _ = writeln!(out, "MinDist={}", b.min_dist);
            let _ = writeln!(out, "MaxDist={}", b.max_dist);
            let _ = writeln!(out, "AimSkill={}", b.aim_skill);
            let _ = writeln!(out, "ReactionTime={}", b.reaction_time);
            let _ = writeln!(out, "SeeThroughWalls={}", b.see_through_walls);
            for (k, v) in &b.extra {
                let _ = writeln!(out, "{k}={v}");
            }
        }

        for d in &self.dodge_profiles {
            let _ = writeln!(out, "\n[Dodge Profile]");
            let _ = writeln!(out, "Name={}", d.name);
            let _ = writeln!(out, "MinProfileTime={}", d.min_profile_time);
            let _ = writeln!(out, "MaxProfileTime={}", d.max_profile_time);
            let _ = writeln!(out, "MinStrafeTime={}", d.min_strafe_time);
            let _ = writeln!(out, "MaxStrafeTime={}", d.max_strafe_time);
            let _ = writeln!(out, "LeftStrafeProbability={}", d.left_strafe_prob);
            let _ = writeln!(out, "RightStrafeProbability={}", d.right_strafe_prob);
            let _ = writeln!(out, "ForwardStrafeProbability={}", d.forward_strafe_prob);
            let _ = writeln!(out, "BackStrafeProbability={}", d.back_strafe_prob);
            let _ = writeln!(out, "JumpProbability={}", d.jump_prob);
            let _ = writeln!(out, "CrouchProbability={}", d.crouch_prob);
            let _ = writeln!(out, "ToggleLeftRight={}", d.toggle_left_right);
            let _ = writeln!(out, "ToggleForwardBack={}", d.toggle_forward_back);
            for (k, v) in &d.extra {
                let _ = writeln!(out, "{k}={v}");
            }
        }

        out
    }
}

// ---------------------------------------------------------------------------
// Reflex `.map` v8 parser
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReflexFace {
    pub u_off: f32,
    pub v_off: f32,
    pub u_scale: f32,
    pub v_scale: f32,
    pub rot: f32,
    pub vertices: Vec<usize>,
    pub flags_hex: u32,
    pub material: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ReflexBrush {
    pub vertices: Vec<[f32; 3]>,
    pub faces: Vec<ReflexFace>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct BrushMesh {
    pub vertices: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
}

impl ReflexBrush {
    pub fn to_brush_mesh(&self) -> BrushMesh {
        let mut mesh = BrushMesh::default();
        self.append_to_mesh(&mut mesh);
        mesh
    }

    pub fn append_to_mesh(&self, mesh: &mut BrushMesh) {
        for face in &self.faces {
            if face.vertices.len() < 3 {
                continue;
            }
            let mut poly = Vec::with_capacity(face.vertices.len());
            let mut valid = true;
            for &idx in &face.vertices {
                if let Some(&pos) = self.vertices.get(idx) {
                    poly.push(pos);
                } else {
                    valid = false;
                    break;
                }
            }
            if !valid {
                continue;
            }

            let normal = newell_normal(&poly);
            let base = mesh.vertices.len() as u32;
            for &pos in &poly {
                mesh.vertices.push(pos);
                mesh.normals.push(normal);
            }
            for i in 1..(poly.len() - 1) {
                mesh.indices.push(base);
                mesh.indices.push(base + i as u32);
                mesh.indices.push(base + i as u32 + 1);
            }
        }
    }
}

fn newell_normal(poly: &[[f32; 3]]) -> [f32; 3] {
    let mut nx = 0.0_f32;
    let mut ny = 0.0_f32;
    let mut nz = 0.0_f32;
    for i in 0..poly.len() {
        let c = poly[i];
        let n = poly[(i + 1) % poly.len()];
        nx += (c[1] - n[1]) * (c[2] + n[2]);
        ny += (c[2] - n[2]) * (c[0] + n[0]);
        nz += (c[0] - n[0]) * (c[1] + n[1]);
    }
    let len = (nx * nx + ny * ny + nz * nz).sqrt();
    if len.is_finite() && len > 1e-12 {
        [nx / len, ny / len, nz / len]
    } else {
        [0.0, 1.0, 0.0]
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ReflexPlayerSpawn {
    pub position: [f32; 3],
    pub angles: [f32; 3],
    pub properties: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ReflexEffect {
    pub position: [f32; 3],
    pub properties: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ReflexMap {
    pub version: u32,
    pub globals: BTreeMap<String, String>,
    pub world_brushes: Vec<ReflexBrush>,
    pub player_spawns: Vec<ReflexPlayerSpawn>,
    pub effects: Vec<ReflexEffect>,
}

impl ReflexMap {
    pub fn parse(input: &str) -> Result<Self, FormatError> {
        parse_reflex_map(input)
    }

    pub fn to_brush_mesh(&self) -> BrushMesh {
        let mut mesh = BrushMesh::default();
        for b in &self.world_brushes {
            b.append_to_mesh(&mut mesh);
        }
        mesh
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MapState {
    Top,
    Global,
    Entity,
    BrushHeader,
    BrushVertices,
    BrushFaces,
}

#[derive(Default)]
struct PendingEntity {
    entity_type: String,
    brushes: Vec<ReflexBrush>,
    position: Option<[f32; 3]>,
    angles: Option<[f32; 3]>,
    properties: BTreeMap<String, String>,
}

fn flush_entity(map: &mut ReflexMap, pending: Option<PendingEntity>) -> Result<(), FormatError> {
    let Some(ent) = pending else {
        return Ok(());
    };
    match ent.entity_type.as_str() {
        "WorldSpawn" => map.world_brushes.extend(ent.brushes),
        "PlayerSpawn" => map.player_spawns.push(ReflexPlayerSpawn {
            position: ent.position.unwrap_or([0.0, 0.0, 0.0]),
            angles: ent.angles.unwrap_or([0.0, 0.0, 0.0]),
            properties: ent.properties,
        }),
        "Effect" => map.effects.push(ReflexEffect {
            position: ent.position.unwrap_or([0.0, 0.0, 0.0]),
            properties: ent.properties,
        }),
        _ => {}
    }
    Ok(())
}

fn parse_vec3_tokens(tokens: &[&str], line_no: usize) -> Result<[f32; 3], FormatError> {
    if tokens.len() != 3 {
        return Err(FormatError(format!(
            "line {line_no}: expected 3 coordinates, got {}",
            tokens.len()
        )));
    }
    let x = tokens[0]
        .parse::<f32>()
        .map_err(|_| FormatError(format!("line {line_no}: invalid float '{}'", tokens[0])))?;
    let y = tokens[1]
        .parse::<f32>()
        .map_err(|_| FormatError(format!("line {line_no}: invalid float '{}'", tokens[1])))?;
    let z = tokens[2]
        .parse::<f32>()
        .map_err(|_| FormatError(format!("line {line_no}: invalid float '{}'", tokens[2])))?;
    Ok([x, y, z])
}

fn is_hex_flags_token(tok: &str) -> bool {
    if tok.starts_with("0x") || tok.starts_with("0X") {
        let rest = &tok[2..];
        return !rest.is_empty() && rest.chars().all(|c| c.is_ascii_hexdigit());
    }
    tok.len() == 8 && tok.chars().all(|c| c.is_ascii_hexdigit())
}

fn parse_flags_hex(tok: &str, line_no: usize) -> Result<u32, FormatError> {
    let stripped = tok
        .strip_prefix("0x")
        .or_else(|| tok.strip_prefix("0X"))
        .unwrap_or(tok);
    if stripped.is_empty() || !stripped.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(FormatError(format!(
            "line {line_no}: invalid flags_hex '{tok}'"
        )));
    }
    u32::from_str_radix(stripped, 16)
        .map_err(|_| FormatError(format!("line {line_no}: invalid flags_hex '{tok}'")))
}

fn parse_face_line(
    tokens: &[&str],
    vertex_count: usize,
    line_no: usize,
) -> Result<ReflexFace, FormatError> {
    if tokens.len() < 9 {
        return Err(FormatError(format!(
            "line {line_no}: Reflex face needs u_off v_off u_scale v_scale rot + >=3 indices + flags_hex"
        )));
    }
    let f = |i: usize| -> Result<f32, FormatError> {
        tokens[i].parse::<f32>().map_err(|_| {
            FormatError(format!(
                "line {line_no}: invalid face float '{}'",
                tokens[i]
            ))
        })
    };
    let u_off = f(0)?;
    let v_off = f(1)?;
    let u_scale = f(2)?;
    let v_scale = f(3)?;
    let rot = f(4)?;

    let mut flags_idx = None;
    let mut idx = 5;
    while idx < tokens.len() {
        let tok = tokens[idx];
        if is_hex_flags_token(tok) {
            flags_idx = Some(idx);
            break;
        }
        if tok.parse::<usize>().is_err() {
            flags_idx = Some(if parse_flags_hex(tok, line_no).is_ok() || idx == 5 {
                idx
            } else {
                idx - 1
            });
            break;
        }
        // Final token cannot be a vertex index when no flags_hex has appeared yet.
        if idx + 1 == tokens.len() {
            flags_idx = Some(idx);
            break;
        }
        idx += 1;
    }

    let flags_idx = flags_idx
        .ok_or_else(|| FormatError(format!("line {line_no}: missing flags_hex on face")))?;
    if flags_idx < 8 {
        return Err(FormatError(format!(
            "line {line_no}: face must have at least 3 vertex indices"
        )));
    }

    let mut vertices = Vec::with_capacity(flags_idx - 5);
    for &tok in &tokens[5..flags_idx] {
        let v_idx = tok.parse::<usize>().map_err(|_| {
            FormatError(format!("line {line_no}: invalid face vertex index '{tok}'"))
        })?;
        if v_idx >= vertex_count {
            return Err(FormatError(format!(
                "line {line_no}: face vertex index {v_idx} out of bounds ({vertex_count})"
            )));
        }
        vertices.push(v_idx);
    }

    let flags_hex = parse_flags_hex(tokens[flags_idx], line_no)?;
    let material = if flags_idx + 1 < tokens.len() {
        Some(tokens[flags_idx + 1..].join(" "))
    } else {
        None
    };

    Ok(ReflexFace {
        u_off,
        v_off,
        u_scale,
        v_scale,
        rot,
        vertices,
        flags_hex,
        material,
    })
}

fn insert_reflex_property(props: &mut BTreeMap<String, String>, tokens: &[&str]) {
    if tokens.len() >= 3 && matches!(tokens[0], "string" | "float" | "int" | "bool") {
        props.insert(tokens[1].to_string(), tokens[2..].join(" "));
    } else if tokens.len() >= 2 {
        props.insert(tokens[0].to_string(), tokens[1..].join(" "));
    }
}

pub fn parse_reflex_map(input: &str) -> Result<ReflexMap, FormatError> {
    let mut map = ReflexMap::default();
    let mut state = MapState::Top;
    let mut cur_entity: Option<PendingEntity> = None;
    let mut cur_brush: Option<ReflexBrush> = None;

    for (i, raw_line) in input.lines().enumerate() {
        let line_no = i + 1;
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with("//") || line.starts_with('#') {
            continue;
        }
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.is_empty() {
            continue;
        }

        if tokens.len() >= 4
            && tokens[0].eq_ignore_ascii_case("reflex")
            && tokens[1].eq_ignore_ascii_case("map")
            && tokens[2].eq_ignore_ascii_case("version")
        {
            let ver = tokens[3].parse::<u32>().map_err(|_| {
                FormatError(format!(
                    "line {line_no}: invalid map version '{}'",
                    tokens[3]
                ))
            })?;
            if ver != 8 {
                return Err(FormatError(format!(
                    "unsupported Reflex map version {ver} (expected 8)"
                )));
            }
            map.version = ver;
            continue;
        }

        if tokens == ["global"] {
            if let Some(b) = cur_brush.take()
                && let Some(e) = cur_entity.as_mut()
            {
                e.brushes.push(b);
            }
            flush_entity(&mut map, cur_entity.take())?;
            state = MapState::Global;
            continue;
        }

        if tokens == ["entity"] {
            if let Some(b) = cur_brush.take()
                && let Some(e) = cur_entity.as_mut()
            {
                e.brushes.push(b);
            }
            flush_entity(&mut map, cur_entity.take())?;
            cur_entity = Some(PendingEntity::default());
            state = MapState::Entity;
            continue;
        }

        if tokens == ["brush"] {
            if let Some(b) = cur_brush.take()
                && let Some(e) = cur_entity.as_mut()
            {
                e.brushes.push(b);
            }
            cur_brush = Some(ReflexBrush::default());
            state = MapState::BrushHeader;
            continue;
        }

        if tokens == ["vertices"] && cur_brush.is_some() {
            state = MapState::BrushVertices;
            continue;
        }

        if tokens == ["faces"] && cur_brush.is_some() {
            state = MapState::BrushFaces;
            continue;
        }

        match state {
            MapState::Top => {
                return Err(FormatError(format!(
                    "line {line_no}: unexpected token '{}' outside header/entity",
                    tokens[0]
                )));
            }
            MapState::Global => {
                insert_reflex_property(&mut map.globals, &tokens);
            }
            MapState::BrushVertices => {
                if let Some(b) = cur_brush.as_mut() {
                    b.vertices.push(parse_vec3_tokens(&tokens, line_no)?);
                }
            }
            MapState::BrushFaces => {
                if let Some(b) = cur_brush.as_mut() {
                    let face = parse_face_line(&tokens, b.vertices.len(), line_no)?;
                    b.faces.push(face);
                }
            }
            MapState::BrushHeader | MapState::Entity => {
                if let Some(e) = cur_entity.as_mut() {
                    if tokens[0] == "type" && tokens.len() >= 2 {
                        e.entity_type = tokens[1].to_string();
                    } else if tokens[0] == "vec3" && tokens.len() == 5 {
                        let v = parse_vec3_tokens(&tokens[2..5], line_no)?;
                        match tokens[1] {
                            "position" => e.position = Some(v),
                            "angles" => e.angles = Some(v),
                            other => {
                                e.properties
                                    .insert(other.to_string(), tokens[2..5].join(" "));
                            }
                        }
                    } else {
                        insert_reflex_property(&mut e.properties, &tokens);
                    }
                }
            }
        }
    }

    if let Some(b) = cur_brush.take()
        && let Some(e) = cur_entity.as_mut()
    {
        e.brushes.push(b);
    }
    flush_entity(&mut map, cur_entity.take())?;

    if map.version != 8 {
        return Err(FormatError(
            "missing 'reflex map version 8' header".to_string(),
        ));
    }

    Ok(map)
}

// ---------------------------------------------------------------------------
// Palette.ini parser (`AARRGGBB` -> `[u8; 4]` RGBA)
// ---------------------------------------------------------------------------

pub fn parse_argb_hex(s: &str) -> Result<[u8; 4], FormatError> {
    let trimmed = s
        .trim()
        .trim_start_matches('#')
        .trim_start_matches("0x")
        .trim_start_matches("0X");
    if trimmed.len() != 8 || !trimmed.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(FormatError(format!(
            "expected 8-char AARRGGBB hex string, got '{s}'"
        )));
    }
    let a = u8::from_str_radix(&trimmed[0..2], 16).map_err(|e| FormatError(e.to_string()))?;
    let r = u8::from_str_radix(&trimmed[2..4], 16).map_err(|e| FormatError(e.to_string()))?;
    let g = u8::from_str_radix(&trimmed[4..6], 16).map_err(|e| FormatError(e.to_string()))?;
    let b = u8::from_str_radix(&trimmed[6..8], 16).map_err(|e| FormatError(e.to_string()))?;
    Ok([r, g, b, a])
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PaletteIni {
    pub sections: BTreeMap<String, BTreeMap<String, [u8; 4]>>,
}

impl PaletteIni {
    pub fn parse(input: &str) -> Result<Self, FormatError> {
        parse_palette_ini(input)
    }

    pub fn get(&self, section: &str, key: &str) -> Option<[u8; 4]> {
        self.sections.get(section).and_then(|s| s.get(key)).copied()
    }
}

pub fn parse_palette_ini(input: &str) -> Result<PaletteIni, FormatError> {
    let mut palette = PaletteIni::default();
    let mut current_section = String::new();

    for (idx, raw_line) in input.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with(';') || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            current_section = line[1..line.len() - 1].trim().to_string();
            palette.sections.entry(current_section.clone()).or_default();
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            return Err(FormatError(format!(
                "line {}: expected Key=AARRGGBB, got '{line}'",
                idx + 1
            )));
        };
        let rgba = parse_argb_hex(v)?;
        palette
            .sections
            .entry(current_section.clone())
            .or_default()
            .insert(k.trim().to_string(), rgba);
    }

    Ok(palette)
}

// ---------------------------------------------------------------------------
// VisualTheme (`Themes/*.json`)
// ---------------------------------------------------------------------------

fn default_texture_scale() -> f32 {
    1.0
}
fn default_roughness() -> f32 {
    0.75
}
fn default_metallic() -> f32 {
    0.0
}
fn default_decal_time() -> f32 {
    2.0
}
fn default_floor_tint() -> [f32; 4] {
    [0.18, 0.19, 0.21, 1.0]
}
fn default_wall_tint() -> [f32; 4] {
    [0.25, 0.26, 0.29, 1.0]
}
fn default_sky_tint() -> [f32; 4] {
    [0.08, 0.10, 0.14, 1.0]
}
fn default_target_color() -> [f32; 4] {
    [1.0, 0.35, 0.25, 1.0]
}

fn deserialize_rgba<'de, D>(deserializer: D) -> Result<[f32; 4], D::Error>
where
    D: Deserializer<'de>,
{
    struct ColorVisitor;

    impl<'de> Visitor<'de> for ColorVisitor {
        type Value = [f32; 4];

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("an RGBA [f32; 4], [f32; 3], or hex color string")
        }

        fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
            let trimmed = v.trim();
            if let Ok(rgba) = parse_argb_hex(trimmed) {
                return Ok([
                    rgba[0] as f32 / 255.0,
                    rgba[1] as f32 / 255.0,
                    rgba[2] as f32 / 255.0,
                    rgba[3] as f32 / 255.0,
                ]);
            }
            let s = trimmed.strip_prefix('#').unwrap_or(trimmed);
            if s.len() == 6 && s.is_ascii() {
                let r = u8::from_str_radix(&s[0..2], 16).map_err(E::custom)?;
                let g = u8::from_str_radix(&s[2..4], 16).map_err(E::custom)?;
                let b = u8::from_str_radix(&s[4..6], 16).map_err(E::custom)?;
                Ok([r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0, 1.0])
            } else {
                Err(E::custom(format!("invalid hex color '{v}'")))
            }
        }

        fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
            let mut vals = [1.0_f32; 4];
            let mut count = 0;
            while count < 4 {
                match seq.next_element::<f32>()? {
                    Some(x) => {
                        vals[count] = x;
                        count += 1;
                    }
                    None => break,
                }
            }
            if count != 3 && count != 4 {
                return Err(de::Error::invalid_length(count, &self));
            }
            Ok(vals)
        }
    }

    deserializer.deserialize_any(ColorVisitor)
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct VisualTheme {
    #[serde(default = "default_texture_scale", alias = "TextureScale")]
    pub texture_scale: f32,
    #[serde(default = "default_roughness", alias = "Roughness")]
    pub roughness: f32,
    #[serde(default = "default_metallic", alias = "Metallic")]
    pub metallic: f32,
    #[serde(default, alias = "FullBrightEnemyGlow")]
    pub full_bright_enemy_glow: bool,
    #[serde(default = "default_decal_time", alias = "DecalTime")]
    pub decal_time: f32,
    #[serde(
        default = "default_floor_tint",
        alias = "FloorTint",
        deserialize_with = "deserialize_rgba"
    )]
    pub floor_tint: [f32; 4],
    #[serde(
        default = "default_wall_tint",
        alias = "WallTint",
        deserialize_with = "deserialize_rgba"
    )]
    pub wall_tint: [f32; 4],
    #[serde(
        default = "default_sky_tint",
        alias = "SkyTint",
        deserialize_with = "deserialize_rgba"
    )]
    pub sky_tint: [f32; 4],
    #[serde(
        default = "default_target_color",
        alias = "TargetColor",
        deserialize_with = "deserialize_rgba"
    )]
    pub target_color: [f32; 4],
}

impl Default for VisualTheme {
    fn default() -> Self {
        Self {
            texture_scale: default_texture_scale(),
            roughness: default_roughness(),
            metallic: default_metallic(),
            full_bright_enemy_glow: false,
            decal_time: default_decal_time(),
            floor_tint: default_floor_tint(),
            wall_tint: default_wall_tint(),
            sky_tint: default_sky_tint(),
            target_color: default_target_color(),
        }
    }
}

pub fn parse_visual_theme(json: &str) -> Result<VisualTheme, FormatError> {
    serde_json::from_str(json).map_err(|e| FormatError(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kovaak_sce_parse_and_write_roundtrip() {
        let sample = "\
Name=1wall6targets TE
Timelimit=60
PlayerProfile=Player
AddedBots=BotA;BotB
MapName=Arena.map
MapScale=1.5
Timescale=1
PlayerMaxLives=3
InvinciblePlayer=true
InvincibleBots=false
BlockCheats=true
BlockProjectilePredictors=true
ScorePerDamage=0
ScorePerKill=1
ScorePerHit=0.25
ScorePerTime=0
ScorePerMidairDirect=2
ScoreLossPerReload=0.5
AimTypeTag=Clicking
AimSubTypeTag=Static
SearchTags=Clicking;Static;1w6t

[Character Profile]
Name=Player
MaxHealth=100
MaxSpeed=6.0
MainBBRadius=0.35
ProjBBRadius=0.45
HasHead=true
HeadRadius=0.15
HeadHeightOffset=0.6
Weapons=Pistol
DodgeProfile=StaticDodge

[Weapon Profile]
Name=Pistol
TimeBetweenShots=0.12
DamagePerShot=100
IsHitscan=true
MagazineSize=6
ReloadTime=1.0

[Bot Profile]
Name=BotA
CharacterProfile=BotChar
DodgeProfile=StrafeDodge
WeaponProfile=None
MinDist=10
MaxDist=20

[Dodge Profile]
Name=StrafeDodge
MinStrafeTime=0.3
MaxStrafeTime=0.8
LeftStrafeProbability=0.5
RightStrafeProbability=0.5
ToggleLeftRight=true
";
        let sce = parse_sce(sample).unwrap();
        assert_eq!(sce.name, "1wall6targets TE");
        assert_eq!(sce.timelimit, 60.0);
        assert_eq!(sce.added_bots, vec!["BotA", "BotB"]);
        assert_eq!(sce.player_max_lives, 3);
        assert!(sce.block_cheats);
        assert!(sce.block_projectile_predictors);
        assert_eq!(sce.score_per_midair_direct, 2.0);
        assert_eq!(sce.score_loss_per_reload, 0.5);
        assert_eq!(sce.aim_type_tag, "Clicking");
        assert_eq!(sce.aim_sub_type_tag, "Static");
        assert_eq!(sce.search_tags, vec!["Clicking", "Static", "1w6t"]);
        assert_eq!(sce.character_profiles.len(), 1);
        assert_eq!(sce.character_profiles[0].proj_bb_radius, 0.45);
        assert_eq!(sce.weapon_profiles.len(), 1);
        assert_eq!(sce.bot_profiles.len(), 1);
        assert_eq!(sce.dodge_profiles.len(), 1);

        let rewritten = sce.to_sce_string();
        let reparsed = parse_sce(&rewritten).unwrap();
        assert_eq!(sce, reparsed);
    }

    #[test]
    fn reflex_map_v8_parses_brushes_spawns_effects_and_triangulates() {
        let map_txt = "\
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
entity
    type PlayerSpawn
    vec3 position 10 20 30
    vec3 angles 0 90 0
entity
    type Effect
    vec3 position 1 2 3
    string name spark
";
        let map = parse_reflex_map(map_txt).unwrap();
        assert_eq!(map.version, 8);
        assert_eq!(
            map.globals.get("skybox").map(String::as_str),
            Some("default")
        );
        assert_eq!(map.world_brushes.len(), 1);
        assert_eq!(map.world_brushes[0].faces.len(), 1);
        assert_eq!(map.world_brushes[0].faces[0].vertices, vec![0, 1, 2, 3]);
        assert_eq!(
            map.world_brushes[0].faces[0].material.as_deref(),
            Some("wall_mat")
        );
        assert_eq!(map.player_spawns.len(), 1);
        assert_eq!(map.player_spawns[0].position, [10.0, 20.0, 30.0]);
        assert_eq!(map.player_spawns[0].angles, [0.0, 90.0, 0.0]);
        assert_eq!(map.effects.len(), 1);
        assert_eq!(map.effects[0].position, [1.0, 2.0, 3.0]);

        let mesh = map.to_brush_mesh();
        assert_eq!(mesh.vertices.len(), 4);
        assert_eq!(mesh.normals.len(), 4);
        assert_eq!(mesh.indices, vec![0, 1, 2, 0, 2, 3]);
        // Normal on XY CCW quad points along -Z or +Z (unit length)
        let n = mesh.normals[0];
        assert!((n[0] * n[0] + n[1] * n[1] + n[2] * n[2] - 1.0).abs() <= 1e-5);
        assert!(n[2].abs() > 0.99);
    }

    #[test]
    fn palette_ini_and_visual_theme_parsers() {
        let ini = "\
; palette comment
[Colors]
Target=FFFF0000
Wall=80112233
";
        let pal = parse_palette_ini(ini).unwrap();
        assert_eq!(pal.get("Colors", "Target"), Some([255, 0, 0, 255]));
        assert_eq!(pal.get("Colors", "Wall"), Some([0x11, 0x22, 0x33, 0x80]));
        assert!(parse_argb_hex("BAD").is_err());

        let theme_json = r##"{
            "texture_scale": 2.5,
            "roughness": 0.4,
            "metallic": 0.2,
            "full_bright_enemy_glow": true,
            "decal_time": 4.0,
            "floor_tint": [0.1, 0.2, 0.3, 1.0],
            "wall_tint": [0.4, 0.5, 0.6],
            "sky_tint": "#112233",
            "target_color": "FFFF0000"
        }"##;
        let theme = parse_visual_theme(theme_json).unwrap();
        assert_eq!(theme.texture_scale, 2.5);
        assert_eq!(theme.roughness, 0.4);
        assert_eq!(theme.metallic, 0.2);
        assert!(theme.full_bright_enemy_glow);
        assert_eq!(theme.decal_time, 4.0);
        assert_eq!(theme.floor_tint, [0.1, 0.2, 0.3, 1.0]);
        assert_eq!(theme.wall_tint, [0.4, 0.5, 0.6, 1.0]);
        assert!((theme.sky_tint[0] - 0x11 as f32 / 255.0).abs() < 1e-6);
        assert_eq!(theme.target_color, [1.0, 0.0, 0.0, 1.0]);

        // 6-byte non-ASCII string must return Err without panicking on byte slice
        let bad_non_ascii = r#"{"sky_tint": "ééé"}"#;
        assert!(parse_visual_theme(bad_non_ascii).is_err());

        // 10-char 0xAARRGGBB / 0XAARRGGBB hex colors in VisualTheme
        let prefixed =
            parse_visual_theme(r#"{"target_color": "0x80FF0000", "floor_tint": "0XFF112233"}"#)
                .unwrap();
        assert!((prefixed.target_color[0] - 1.0).abs() < 1e-6);
        assert!((prefixed.target_color[3] - 0x80 as f32 / 255.0).abs() < 1e-6);
        assert!((prefixed.floor_tint[0] - 0x11 as f32 / 255.0).abs() < 1e-6);
        assert!((prefixed.floor_tint[3] - 1.0).abs() < 1e-6);
        assert!(parse_visual_theme(r#"{"target_color": "0x1234"}"#).is_err());
    }

    #[test]
    fn reflex_face_unprefixed_hex_flags_and_format_error_paths() {
        let map_txt = "\
reflex map version 8
entity
    type WorldSpawn
    brush
        vertices
            0 0 0
            1 0 0
            1 1 0
            0 1 0
        faces
            0 0 1 1 0 0 1 2 0
            0 0 1 1 0 0 1 2 3 10
            0 0 1 1 0 0 1 2 FF wall_mat
            0 0 1 1 0 0 1 2 10 wall_mat
";
        let map = parse_reflex_map(map_txt).unwrap();
        let faces = &map.world_brushes[0].faces;
        assert_eq!(faces[0].vertices, vec![0, 1, 2]);
        assert_eq!(faces[0].flags_hex, 0);
        assert_eq!(faces[0].material, None);
        assert_eq!(faces[1].vertices, vec![0, 1, 2, 3]);
        assert_eq!(faces[1].flags_hex, 0x10);
        assert_eq!(faces[2].vertices, vec![0, 1, 2]);
        assert_eq!(faces[2].flags_hex, 0xFF);
        assert_eq!(faces[2].material.as_deref(), Some("wall_mat"));
        assert_eq!(faces[3].vertices, vec![0, 1, 2]);
        assert_eq!(faces[3].flags_hex, 0x10);
        assert_eq!(faces[3].material.as_deref(), Some("wall_mat"));

        // parse_sce error paths
        assert!(parse_sce("[Unknown Section]\nName=x").is_err());
        assert!(parse_sce("MissingEqualsLine").is_err());
        assert!(parse_sce("Timelimit=not_a_float").is_err());

        // parse_reflex_map error paths
        assert!(parse_reflex_map("global\nstring k v").is_err());
        assert!(parse_reflex_map("reflex map version 7").is_err());
        assert!(parse_reflex_map("unexpected_top_token").is_err());
        assert!(parse_reflex_map(
            "reflex map version 8\nentity\nbrush\nvertices\n0 0 0\n1 0 0\n0 1 0\nfaces\n0 0 1 1 0 0 1 9 00000000"
        ).is_err());

        // parse_palette_ini error paths
        assert!(parse_palette_ini("[Colors]\nNoEqualsHere").is_err());
        assert!(parse_palette_ini("[Colors]\nTarget=1234567").is_err());
    }
}
