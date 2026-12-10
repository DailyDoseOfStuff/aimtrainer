//! Clean-room Quake/Source player movement physics (`pm_friction`, `pm_accelerate`)
//! and tactical shooter movement/weapon profiles (`Valorant`, `Cs2`).

use glam::DVec3;
use serde::{Deserialize, Serialize};

pub const HAMMER_UNIT_TO_METERS: f64 = 0.0254;

/// Quake/Source `PM_Friction` (`bg_pmove.c`): decays `velocity` using `stop_speed` floor.
pub fn pm_friction(velocity: &mut DVec3, friction: f64, stop_speed: f64, dt: f64) {
    if !velocity.is_finite()
        || !friction.is_finite()
        || friction <= 0.0
        || !stop_speed.is_finite()
        || stop_speed < 0.0
        || !dt.is_finite()
        || dt <= 0.0
    {
        return;
    }

    let speed = velocity.length();
    if speed <= 1e-12 {
        *velocity = DVec3::ZERO;
        return;
    }

    let control = if speed < stop_speed {
        stop_speed
    } else {
        speed
    };
    let drop = control * friction * dt;
    let new_speed = (speed - drop).max(0.0);
    *velocity *= new_speed / speed;
}

/// Quake/Source `PM_Accelerate` (`bg_pmove.c`): accelerates `velocity` along `wish_dir`.
pub fn pm_accelerate(velocity: &mut DVec3, wish_dir: DVec3, wish_speed: f64, accel: f64, dt: f64) {
    if !velocity.is_finite()
        || !wish_dir.is_finite()
        || !wish_speed.is_finite()
        || wish_speed <= 0.0
        || !accel.is_finite()
        || accel <= 0.0
        || !dt.is_finite()
        || dt <= 0.0
    {
        return;
    }

    let len_sq = wish_dir.length_squared();
    if !len_sq.is_finite() || len_sq <= 1e-24 {
        return;
    }
    let dir = wish_dir / len_sq.sqrt();

    let current_speed = velocity.dot(dir);
    let add_speed = wish_speed - current_speed;
    if add_speed <= 0.0 {
        return;
    }

    let accel_speed = (accel * dt * wish_speed).min(add_speed);
    *velocity += dir * accel_speed;
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TacticalWeaponProfile {
    pub name: &'static str,
    pub max_speed_mps: f64,
    pub max_speed_units: Option<f64>,
    pub ads_speed_multiplier: f64,
    pub fire_rate_rps: f64,
    pub rpm: f64,
    pub first_shot_spread_deg: f64,
    pub recovery_time_secs: f64,
}

impl TacticalWeaponProfile {
    pub fn ads_max_speed_mps(&self) -> f64 {
        self.max_speed_mps * self.ads_speed_multiplier
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TacticalMovementConstants {
    pub knife_speed_mps: f64,
    pub knife_speed_units: Option<f64>,
    pub accurate_speed_ratio: f64,
    pub sv_accelerate: Option<f64>,
    pub sv_friction: Option<f64>,
    pub sv_stopspeed: Option<f64>,
    pub head_height_m: f64,
    pub head_width_m: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TacticalGamePhysics {
    Valorant,
    Cs2,
}

pub const VALORANT_VANDAL: TacticalWeaponProfile = TacticalWeaponProfile {
    name: "Vandal",
    max_speed_mps: 5.4,
    max_speed_units: None,
    ads_speed_multiplier: 0.75,
    fire_rate_rps: 9.75,
    rpm: 9.75 * 60.0,
    first_shot_spread_deg: 0.25,
    recovery_time_secs: 0.375,
};

pub const VALORANT_PHANTOM: TacticalWeaponProfile = TacticalWeaponProfile {
    name: "Phantom",
    max_speed_mps: 5.4,
    max_speed_units: None,
    ads_speed_multiplier: 0.75,
    fire_rate_rps: 11.0,
    rpm: 11.0 * 60.0,
    first_shot_spread_deg: 0.20,
    recovery_time_secs: 0.35,
};

pub const CS2_AK47: TacticalWeaponProfile = TacticalWeaponProfile {
    name: "AK-47",
    max_speed_mps: 215.0 * HAMMER_UNIT_TO_METERS,
    max_speed_units: Some(215.0),
    ads_speed_multiplier: 1.0,
    fire_rate_rps: 600.0 / 60.0,
    rpm: 600.0,
    first_shot_spread_deg: 0.0,
    recovery_time_secs: 0.60,
};

pub const CS2_M4A4: TacticalWeaponProfile = TacticalWeaponProfile {
    name: "M4A4",
    max_speed_mps: 225.0 * HAMMER_UNIT_TO_METERS,
    max_speed_units: Some(225.0),
    ads_speed_multiplier: 1.0,
    fire_rate_rps: 667.0 / 60.0,
    rpm: 667.0,
    first_shot_spread_deg: 0.0,
    recovery_time_secs: 0.525,
};

const VALORANT_WEAPONS: [TacticalWeaponProfile; 2] = [VALORANT_VANDAL, VALORANT_PHANTOM];
const CS2_WEAPONS: [TacticalWeaponProfile; 2] = [CS2_AK47, CS2_M4A4];

impl TacticalGamePhysics {
    pub fn movement(&self) -> TacticalMovementConstants {
        match self {
            Self::Valorant => TacticalMovementConstants {
                knife_speed_mps: 6.75,
                knife_speed_units: None,
                accurate_speed_ratio: 0.275,
                sv_accelerate: None,
                sv_friction: None,
                sv_stopspeed: None,
                head_height_m: 0.34,
                head_width_m: 0.17,
            },
            Self::Cs2 => TacticalMovementConstants {
                knife_speed_mps: 250.0 * HAMMER_UNIT_TO_METERS,
                knife_speed_units: Some(250.0),
                accurate_speed_ratio: 0.34,
                sv_accelerate: Some(5.5),
                sv_friction: Some(5.2),
                sv_stopspeed: Some(80.0),
                head_height_m: 0.24,
                head_width_m: 0.20,
            },
        }
    }

    pub fn weapons(&self) -> &'static [TacticalWeaponProfile] {
        match self {
            Self::Valorant => &VALORANT_WEAPONS,
            Self::Cs2 => &CS2_WEAPONS,
        }
    }

    pub fn weapon(&self, name: &str) -> Option<&'static TacticalWeaponProfile> {
        let key = name
            .trim()
            .to_ascii_lowercase()
            .replace(['-', '_', ' '], "");
        self.weapons()
            .iter()
            .find(|w| w.name.to_ascii_lowercase().replace(['-', '_', ' '], "") == key)
    }

    pub fn accurate_speed_threshold(&self, weapon_max_speed: f64) -> f64 {
        if !weapon_max_speed.is_finite() || weapon_max_speed <= 0.0 {
            return 0.0;
        }
        weapon_max_speed * self.movement().accurate_speed_ratio
    }

    pub fn is_accurate(&self, speed: f64, weapon_max_speed: f64) -> bool {
        speed.is_finite()
            && weapon_max_speed.is_finite()
            && weapon_max_speed > 0.0
            && speed <= self.accurate_speed_threshold(weapon_max_speed) + 1e-9
    }

    /// Steps CS2 ground velocity in Hammer units/s using `sv_friction = 5.2`,
    /// `sv_stopspeed = 80`, and `sv_accelerate = 5.5`.
    pub fn step_cs2_ground(
        velocity_units: &mut DVec3,
        wish_dir: DVec3,
        wish_speed_units: f64,
        dt: f64,
    ) {
        let m = Self::Cs2.movement();
        pm_friction(
            velocity_units,
            m.sv_friction.unwrap_or(5.2),
            m.sv_stopspeed.unwrap_or(80.0),
            dt,
        );
        pm_accelerate(
            velocity_units,
            wish_dir,
            wish_speed_units,
            m.sv_accelerate.unwrap_or(5.5),
            dt,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pm_friction_and_accelerate_match_bg_pmove_equations() {
        // Above stop_speed: speed=200, friction=5.2, stop=80, dt=1/64 -> drop = 200*5.2/64 = 16.25
        let mut vel = DVec3::new(200.0, 0.0, 0.0);
        let dt = 1.0 / 64.0;
        pm_friction(&mut vel, 5.2, 80.0, dt);
        assert!((vel.x - (200.0 - 200.0 * 5.2 * dt)).abs() <= 1e-12);

        // Below stop_speed: uses stop_speed=80 -> drop = 80*5.2/64 = 6.5
        let mut slow = DVec3::new(50.0, 0.0, 0.0);
        pm_friction(&mut slow, 5.2, 80.0, dt);
        assert!((slow.x - (50.0 - 80.0 * 5.2 * dt)).abs() <= 1e-12);

        // Clamps to zero instead of reversing
        let mut tiny = DVec3::new(2.0, 0.0, 0.0);
        pm_friction(&mut tiny, 5.2, 80.0, dt);
        assert_eq!(tiny, DVec3::ZERO);

        // pm_accelerate caps at wish_speed along wish_dir
        let mut accel_vel = DVec3::ZERO;
        for _ in 0..128 {
            pm_accelerate(&mut accel_vel, DVec3::new(2.0, 0.0, 0.0), 215.0, 5.5, dt);
        }
        assert!((accel_vel.x - 215.0).abs() <= 1e-9);
        assert_eq!(accel_vel.y, 0.0);
        assert_eq!(accel_vel.z, 0.0);

        // Air strafe / perpendicular wish_dir: current_speed = 0 along wish_dir even if |vel| is high
        let mut strafe_vel = DVec3::new(300.0, 0.0, 0.0);
        pm_accelerate(&mut strafe_vel, DVec3::new(0.0, 0.0, 1.0), 30.0, 100.0, dt);
        assert!((strafe_vel.x - 300.0).abs() <= 1e-12);
        assert!((strafe_vel.z - 30.0).abs() <= 1e-12);
    }

    #[test]
    fn tactical_game_physics_valorant_and_cs2_specs() {
        let val = TacticalGamePhysics::Valorant;
        let vm = val.movement();
        assert_eq!(vm.knife_speed_mps, 6.75);
        assert_eq!(vm.accurate_speed_ratio, 0.275);
        assert_eq!(vm.head_height_m, 0.34);
        assert_eq!(vm.head_width_m, 0.17);

        let vandal = val.weapon("Vandal").unwrap();
        assert_eq!(vandal.max_speed_mps, 5.4);
        assert!((vandal.ads_max_speed_mps() - 4.05).abs() <= 1e-12);
        assert_eq!(vandal.fire_rate_rps, 9.75);
        assert_eq!(vandal.first_shot_spread_deg, 0.25);
        assert_eq!(vandal.recovery_time_secs, 0.375);

        let phantom = val.weapon("Phantom").unwrap();
        assert_eq!(phantom.fire_rate_rps, 11.0);
        assert_eq!(phantom.first_shot_spread_deg, 0.20);
        assert_eq!(phantom.recovery_time_secs, 0.35);

        // Deadzone threshold: 5.4 * 0.275 = 1.485 m/s
        assert!(val.is_accurate(1.485, vandal.max_speed_mps));
        assert!(!val.is_accurate(1.50, vandal.max_speed_mps));

        let cs2 = TacticalGamePhysics::Cs2;
        let cm = cs2.movement();
        assert_eq!(cm.knife_speed_units, Some(250.0));
        assert!((cm.knife_speed_mps - 6.35).abs() <= 1e-9);
        assert_eq!(cm.sv_accelerate, Some(5.5));
        assert_eq!(cm.sv_friction, Some(5.2));
        assert_eq!(cm.sv_stopspeed, Some(80.0));
        assert_eq!(cm.accurate_speed_ratio, 0.34);

        let ak = cs2.weapon("AK-47").unwrap();
        assert_eq!(ak.max_speed_units, Some(215.0));
        assert_eq!(ak.rpm, 600.0);
        assert_eq!(ak.recovery_time_secs, 0.60);
        // 34% of 215 = 73.1 u/s
        assert!(cs2.is_accurate(73.1, 215.0));
        assert!(!cs2.is_accurate(73.2, 215.0));

        let m4 = cs2.weapon("M4A4").unwrap();
        assert_eq!(m4.max_speed_units, Some(225.0));
        assert_eq!(m4.rpm, 667.0);
        assert_eq!(m4.recovery_time_secs, 0.525);

        // Counter-strafe from 215 u/s with opposite wish_dir reaches <= 34% in a few ticks
        let mut vel = DVec3::new(215.0, 0.0, 0.0);
        let mut ticks = 0;
        let dt = 1.0 / 64.0;
        while !cs2.is_accurate(vel.length(), 215.0) && ticks < 32 {
            TacticalGamePhysics::step_cs2_ground(&mut vel, DVec3::new(-1.0, 0.0, 0.0), 215.0, dt);
            ticks += 1;
        }
        assert!(cs2.is_accurate(vel.length(), 215.0));
        assert!(ticks > 0 && ticks < 15);
    }
}
