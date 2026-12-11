//! Shared movement model for drill players and bots, fed by `profile::MovementParams`.
//!
//! `Mover::step(dt, wish, jump, params)`: `wish` is a world-space horizontal direction
//! (x, z), length <= 1 (zero = no keys). Ground: accelerate toward `wish * run_speed`;
//! no input decelerates at `run_speed / stop_time`; input opposing the current velocity
//! (counter-strafe) decelerates at `accel + run_speed / stop_time`. Air: gravity, and
//! acceleration scaled by `air_control`. `pos` is the feet position; ground is y = 0.

use glam::{DVec2, DVec3};

use crate::profile::MovementParams;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mover {
    pub pos: DVec3,
    pub vel: DVec3,
    pub grounded: bool,
}

impl Mover {
    pub fn new(pos: DVec3) -> Self {
        Self {
            pos,
            vel: DVec3::ZERO,
            grounded: pos.y <= 0.0,
        }
    }

    pub fn horizontal_speed(&self) -> f64 {
        DVec2::new(self.vel.x, self.vel.z).length()
    }

    pub fn step(&mut self, dt: f64, wish: DVec2, jump: bool, m: &MovementParams) {
        if !(dt.is_finite() && dt > 0.0) {
            return;
        }
        let wish = if wish.length_squared() > 1.0 {
            wish.normalize()
        } else if wish.is_finite() {
            wish
        } else {
            DVec2::ZERO
        };
        let v = DVec2::new(self.vel.x, self.vel.z);
        let stop_decel = m.run_speed / m.stop_time;
        let (target, rate) = if wish == DVec2::ZERO {
            (DVec2::ZERO, stop_decel)
        } else if v.dot(wish) < 0.0 {
            (wish * m.run_speed, m.accel + stop_decel)
        } else {
            (wish * m.run_speed, m.accel)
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

        if self.grounded && jump {
            self.vel.y = m.jump_speed;
            self.grounded = false;
        }
        if !self.grounded {
            self.vel.y -= m.gravity * dt;
        }
        self.pos += self.vel * dt;
        if self.pos.y <= 0.0 {
            self.pos.y = 0.0;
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
}
