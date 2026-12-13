//! Shared movement model for drill players and bots, fed by `profile::MovementParams`.
//!
//! `Mover::step(dt, wish, jump, params)`: `wish` is a world-space horizontal direction
//! (x, z), length <= 1 (zero = no keys). Ground: accelerate toward `wish * run_speed`;
//! no input decelerates at `run_speed / stop_time`; input opposing the current velocity
//! (counter-strafe) decelerates at `accel + run_speed / stop_time`. Air: gravity, and
//! acceleration scaled by `air_control`. `pos` is the feet position; ground is y = `floor`
//! (0 unless built with `on_floor`).
//! With `params.decay = [k, c]`, releasing all keys on the ground instead follows
//! `v(t) = v0 * exp(-k t) - c t` (clamped to 0, never speeding up).

use glam::{DVec2, DVec3};

use crate::profile::MovementParams;

pub const CROUCH_SPEED_SCALE: f64 = 0.55;
const CROUCH_TRANSITION_RATE: f64 = 10.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mover {
    pub pos: DVec3,
    pub vel: DVec3,
    pub grounded: bool,
    /// Passive release in progress: (seconds since keys were released, speed then).
    pub release: Option<(f64, f64)>,
    /// Ground height under this mover (m); `new` uses 0.
    pub floor: f64,
    pub crouched: bool,
    /// 0.0 = standing, 1.0 = crouched.
    pub crouch_blend: f64,
}

impl Mover {
    pub fn new(pos: DVec3) -> Self {
        Self {
            pos,
            vel: DVec3::ZERO,
            grounded: pos.y <= 0.0,
            release: None,
            floor: 0.0,
            crouched: false,
            crouch_blend: 0.0,
        }
    }

    /// Mover standing on a raised floor at `pos.y` (a ledge or platform).
    pub fn on_floor(pos: DVec3) -> Self {
        Self {
            grounded: true,
            floor: pos.y,
            ..Self::new(pos)
        }
    }

    pub fn horizontal_speed(&self) -> f64 {
        DVec2::new(self.vel.x, self.vel.z).length()
    }

    pub fn eye_height(&self, standing_y: f64, crouch_y: f64) -> f64 {
        standing_y + (crouch_y - standing_y) * self.crouch_blend.clamp(0.0, 1.0)
    }

    pub fn step(&mut self, dt: f64, wish: DVec2, jump: bool, m: &MovementParams) {
        self.step_with_crouch(dt, wish, jump, false, m);
    }

    pub fn step_with_crouch(
        &mut self,
        dt: f64,
        wish: DVec2,
        jump: bool,
        crouch: bool,
        m: &MovementParams,
    ) {
        if !(dt.is_finite() && dt > 0.0) {
            return;
        }
        self.crouched = crouch;
        let target_blend = if crouch { 1.0 } else { 0.0 };
        let delta = CROUCH_TRANSITION_RATE * dt;
        if (target_blend - self.crouch_blend).abs() <= delta {
            self.crouch_blend = target_blend;
        } else if target_blend > self.crouch_blend {
            self.crouch_blend += delta;
        } else {
            self.crouch_blend -= delta;
        }
        let max_speed = if crouch {
            m.run_speed * CROUCH_SPEED_SCALE
        } else {
            m.run_speed
        };
        let wish = if wish.length_squared() > 1.0 {
            wish.normalize()
        } else if wish.is_finite() {
            wish
        } else {
            DVec2::ZERO
        };
        let v = DVec2::new(self.vel.x, self.vel.z);
        if let (true, Some([k, c])) = (self.grounded && wish == DVec2::ZERO, m.decay) {
            let (t, v0) = self.release.get_or_insert((0.0, v.length()));
            *t += dt;
            let speed = (*v0 * (-k * *t).exp() - c * *t).max(0.0).min(v.length());
            let v = v.normalize_or_zero() * speed;
            self.vel.x = v.x;
            self.vel.z = v.y;
            self.integrate(dt, jump, m);
            return;
        }
        self.release = None;
        let stop_decel = m.run_speed / m.stop_time;
        let (target, rate) = if wish == DVec2::ZERO {
            (DVec2::ZERO, stop_decel)
        } else if v.dot(wish) < 0.0 {
            (wish * max_speed, m.accel + stop_decel)
        } else {
            (wish * max_speed, m.accel)
        };
        let rate = if self.grounded {
            rate
        } else if wish == DVec2::ZERO {
            0.0 // no air friction
        } else {
            rate * m.air_control
        };
        let dv = target - v;
        let max = rate * dt;
        let v = if dv.length() <= max {
            target
        } else {
            v + dv.normalize() * max
        };
        self.vel.x = v.x;
        self.vel.z = v.y;
        self.integrate(dt, jump, m);
    }

    fn integrate(&mut self, dt: f64, jump: bool, m: &MovementParams) {
        if self.grounded && jump {
            self.vel.y = m.jump_speed;
            self.grounded = false;
        }
        if !self.grounded {
            self.vel.y -= m.gravity * dt;
        }
        self.pos += self.vel * dt;
        if self.pos.y <= self.floor {
            self.pos.y = self.floor;
            if self.vel.y < 0.0 {
                self.vel.y = 0.0;
            }
            self.grounded = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::{Game, GameProfile};

    fn time_to_still(counter: bool) -> f64 {
        let p = GameProfile::default_for(Game::Valorant);
        let m = p.movement;
        let still = p.moving_penalty.unwrap().still_speed;
        let mut mv = Mover::new(DVec3::ZERO);
        let dt = 1.0 / 128.0;
        for _ in 0..256 {
            mv.step(dt, DVec2::X, false, &m);
        }
        assert!((mv.horizontal_speed() - m.run_speed).abs() < 1e-9);
        let wish = if counter { -DVec2::X } else { DVec2::ZERO };
        let mut t = 0.0;
        while mv.horizontal_speed() >= still {
            mv.step(dt, wish, false, &m);
            t += dt;
            assert!(t < 5.0);
        }
        t
    }

    #[test]
    fn counter_strafe_stops_faster_than_release() {
        let release = time_to_still(false);
        let counter = time_to_still(true);
        assert!(counter < release, "counter {counter} release {release}");
    }

    #[test]
    fn release_follows_decay_curve() {
        let p = GameProfile::default_for(Game::Valorant);
        let m = p.movement;
        let [k, c] = m.decay.expect("valorant has a decay curve");
        let mut mv = Mover::new(DVec3::ZERO);
        let dt = 1.0 / 128.0;
        for _ in 0..256 {
            mv.step(dt, DVec2::X, false, &m);
        }
        let v0 = mv.horizontal_speed();
        let mut t = 0.0;
        for _ in 0..8 {
            mv.step(dt, DVec2::ZERO, false, &m);
            t += dt;
        }
        let want = v0 * (-k * t).exp() - c * t;
        assert!((mv.horizontal_speed() - want).abs() < 1e-9);
        while mv.horizontal_speed() > 0.0 {
            mv.step(dt, DVec2::ZERO, false, &m);
            t += dt;
        }
        assert!((0.10..0.16).contains(&t), "stopped after {t}");
        // Pressing a key again ends the release.
        mv.step(dt, DVec2::X, false, &m);
        assert!(mv.release.is_none());
    }

    #[test]
    fn jump_and_land_with_gravity() {
        let m = GameProfile::default_for(Game::Overwatch).movement;
        let mut mv = Mover::new(DVec3::ZERO);
        mv.step(0.01, DVec2::ZERO, true, &m);
        assert!(!mv.grounded);
        let mut peak: f64 = 0.0;
        for _ in 0..500 {
            mv.step(0.01, DVec2::X, false, &m);
            peak = peak.max(mv.pos.y);
        }
        assert!(mv.grounded && mv.pos.y == 0.0);
        let expect = m.jump_speed * m.jump_speed / (2.0 * m.gravity);
        assert!((peak - expect).abs() < 0.1, "peak {peak} expect {expect}");
    }

    #[test]
    fn air_control_slower_than_ground() {
        let m = GameProfile::default_for(Game::Overwatch).movement;
        let mut ground = Mover::new(DVec3::ZERO);
        let mut air = Mover::new(DVec3::new(0.0, 10.0, 0.0));
        air.grounded = false;
        ground.step(0.02, DVec2::X, false, &m);
        air.step(0.02, DVec2::X, false, &m);
        assert!(air.vel.x < ground.vel.x);
    }

    #[test]
    fn t10_crouch_lowers_eye_height_and_scales_horizontal_speed() {
        let m = GameProfile::default_for(Game::Valorant).movement;
        let mut mv = Mover::new(DVec3::ZERO);
        let stand_eye = mv.eye_height(1.6, 1.15);
        assert!((stand_eye - 1.6).abs() < 1e-9);
        for _ in 0..64 {
            mv.step_with_crouch(1.0 / 64.0, DVec2::X, false, true, &m);
        }
        assert!(mv.crouched);
        assert!((mv.eye_height(1.6, 1.15) - 1.15).abs() < 1e-6);
        assert!(
            (mv.horizontal_speed() - m.run_speed * CROUCH_SPEED_SCALE).abs() < 1e-6,
            "crouch speed {}",
            mv.horizontal_speed()
        );
        // Releasing crouch restores standing eye height and run speed.
        for _ in 0..64 {
            mv.step_with_crouch(1.0 / 64.0, DVec2::X, false, false, &m);
        }
        assert!(!mv.crouched);
        assert!((mv.eye_height(1.6, 1.15) - 1.6).abs() < 1e-6);
        assert!((mv.horizontal_speed() - m.run_speed).abs() < 1e-6);
    }
}
