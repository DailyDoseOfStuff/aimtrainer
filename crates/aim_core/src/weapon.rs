//! Weapon feel for the general scenarios: fire rate and view-kick recoil.
//!
//! These are our own generic weapon archetypes. They copy no game's weapon data;
//! numbers are tuned by feel. Recoil kicks the *view* (camera) on each shot and
//! recovers after a short delay, so the player learns to pull down against it.
//! Pulling against the kick cancels the outstanding recoil, so recovery never
//! drags the crosshair past where the player put it.

use rand::{RngExt, SeedableRng, rngs::SmallRng};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

use crate::camera::Camera;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WeaponKind {
    /// No view kick at all; semi-auto, no fire-rate limit.
    NoRecoil,
    /// The trainer's original feel: viewmodel kick only, aim untouched.
    #[default]
    Classic,
    /// Steady full-auto rifle: small, even vertical climb with a slow side drift.
    TacticalRifle,
    /// Heavy single-action revolver: big kick, slow fire rate, quick recovery.
    Revolver,
    /// Fast full-auto SMG: tiny kick, lots of side-to-side bounce.
    PulseSmg,
}

impl WeaponKind {
    pub const ALL: [Self; 5] = [
        Self::NoRecoil,
        Self::Classic,
        Self::TacticalRifle,
        Self::Revolver,
        Self::PulseSmg,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::NoRecoil => "no_recoil",
            Self::Classic => "classic",
            Self::TacticalRifle => "tactical_rifle",
            Self::Revolver => "revolver",
            Self::PulseSmg => "pulse_smg",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::NoRecoil => "No recoil",
            Self::Classic => "Classic",
            Self::TacticalRifle => "Tactical rifle",
            Self::Revolver => "Revolver",
            Self::PulseSmg => "Pulse SMG",
        }
    }

    pub fn summary(self) -> &'static str {
        match self {
            Self::NoRecoil => "Pure aim. No kick, click as fast as you like.",
            Self::Classic => "The original feel: the gun kicks, your aim doesn't.",
            Self::TacticalRifle => {
                "Hold to fire, about 9 shots a second. Steady climb, pull down to stay on."
            }
            Self::Revolver => {
                "One heavy shot at a time, 2 a second at most. Big kick that settles fast."
            }
            Self::PulseSmg => "Hold to fire, 15 shots a second. Small kick, bouncy sideways.",
        }
    }

    pub fn profile(self) -> WeaponProfile {
        match self {
            Self::NoRecoil => WeaponProfile {
                automatic: false,
                rounds_per_sec: None,
                pitch_kick_deg: 0.0,
                pitch_growth: 0.0,
                max_climb_deg: 0.0,
                yaw_drift_deg: 0.0,
                yaw_jitter_deg: 0.0,
                recovery_delay_s: 0.0,
                recovery_deg_per_s: 0.0,
                spray_reset_s: 0.3,
                visual_kick: 0.0,
            },
            Self::Classic => WeaponProfile {
                automatic: false,
                rounds_per_sec: None,
                pitch_kick_deg: 0.0,
                pitch_growth: 0.0,
                max_climb_deg: 0.0,
                yaw_drift_deg: 0.0,
                yaw_jitter_deg: 0.0,
                recovery_delay_s: 0.0,
                recovery_deg_per_s: 0.0,
                spray_reset_s: 0.3,
                visual_kick: 1.0,
            },
            Self::TacticalRifle => WeaponProfile {
                automatic: true,
                rounds_per_sec: Some(9.5),
                pitch_kick_deg: 0.30,
                pitch_growth: 0.015,
                max_climb_deg: 5.0,
                yaw_drift_deg: 0.09,
                yaw_jitter_deg: 0.04,
                recovery_delay_s: 0.12,
                recovery_deg_per_s: 9.0,
                spray_reset_s: 0.35,
                visual_kick: 0.55,
            },
            Self::Revolver => WeaponProfile {
                automatic: false,
                rounds_per_sec: Some(2.0),
                pitch_kick_deg: 2.6,
                pitch_growth: 0.0,
                max_climb_deg: 6.0,
                yaw_drift_deg: 0.0,
                yaw_jitter_deg: 0.45,
                recovery_delay_s: 0.07,
                recovery_deg_per_s: 14.0,
                spray_reset_s: 0.6,
                visual_kick: 1.45,
            },
            Self::PulseSmg => WeaponProfile {
                automatic: true,
                rounds_per_sec: Some(15.0),
                pitch_kick_deg: 0.13,
                pitch_growth: 0.004,
                max_climb_deg: 3.0,
                yaw_drift_deg: 0.0,
                yaw_jitter_deg: 0.16,
                recovery_delay_s: 0.09,
                recovery_deg_per_s: 7.0,
                spray_reset_s: 0.3,
                visual_kick: 0.4,
            },
        }
    }
}

impl fmt::Display for WeaponKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for WeaponKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let norm = s.trim().to_ascii_lowercase().replace(['-', ' '], "_");
        match norm.as_str() {
            "no_recoil" | "none" | "norecoil" | "off" => Ok(Self::NoRecoil),
            "classic" | "default" | "normal" => Ok(Self::Classic),
            "tactical_rifle" | "rifle" | "ar" | "auto" => Ok(Self::TacticalRifle),
            "revolver" | "heavy" => Ok(Self::Revolver),
            "pulse_smg" | "smg" => Ok(Self::PulseSmg),
            _ => Err(format!(
                "unknown weapon: '{s}' (no_recoil|classic|tactical_rifle|revolver|pulse_smg)"
            )),
        }
    }
}

/// Tunable numbers for one weapon archetype.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WeaponProfile {
    /// Holding the trigger keeps firing at `rounds_per_sec`.
    pub automatic: bool,
    /// Fire-rate cap; `None` = unlimited (every click fires).
    pub rounds_per_sec: Option<f64>,
    /// Upward view kick of the first shot (degrees).
    pub pitch_kick_deg: f64,
    /// Extra upward kick added per shot in a spray (degrees).
    pub pitch_growth: f64,
    /// Outstanding upward kick never exceeds this (degrees).
    pub max_climb_deg: f64,
    /// Slow side drift per shot once a spray is 5+ shots long; flips every 8 shots.
    pub yaw_drift_deg: f64,
    /// Random side kick per shot, +/- this (degrees).
    pub yaw_jitter_deg: f64,
    /// Recovery starts this long after the last shot.
    pub recovery_delay_s: f64,
    /// How fast the view settles back (degrees per second).
    pub recovery_deg_per_s: f64,
    /// A pause this long starts a fresh spray.
    pub spray_reset_s: f64,
    /// Viewmodel kick strength (1.0 = original Classic kick).
    pub visual_kick: f32,
}

impl WeaponProfile {
    pub fn has_view_kick(&self) -> bool {
        self.pitch_kick_deg > 0.0 || self.yaw_jitter_deg > 0.0 || self.yaw_drift_deg > 0.0
    }
}

/// One shot's view kick, in degrees (+yaw = right, +pitch = up).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Kick {
    pub yaw_deg: f64,
    pub pitch_deg: f64,
    /// Viewmodel kick strength for this shot.
    pub visual: f32,
}

/// Live recoil state for one weapon.
#[derive(Debug, Clone)]
pub struct RecoilState {
    kind: WeaponKind,
    profile: WeaponProfile,
    /// Kick not yet recovered or cancelled (yaw, pitch) in degrees.
    outstanding: [f64; 2],
    shots_in_spray: u32,
    since_last_shot: f64,
    cooldown: f64,
    rng: SmallRng,
}

impl RecoilState {
    pub fn new(kind: WeaponKind, seed: u64) -> Self {
        Self {
            kind,
            profile: kind.profile(),
            outstanding: [0.0, 0.0],
            shots_in_spray: 0,
            since_last_shot: f64::INFINITY,
            cooldown: 0.0,
            rng: SmallRng::seed_from_u64(seed ^ 0x5EED_0F6A),
        }
    }

    pub fn kind(&self) -> WeaponKind {
        self.kind
    }

    pub fn profile(&self) -> &WeaponProfile {
        &self.profile
    }

    pub fn is_automatic(&self) -> bool {
        self.profile.automatic
    }

    /// Outstanding (unrecovered) kick, (yaw, pitch) degrees.
    pub fn outstanding_deg(&self) -> [f64; 2] {
        self.outstanding
    }

    pub fn shots_in_spray(&self) -> u32 {
        self.shots_in_spray
    }

    /// True when the fire-rate cap allows a shot now.
    pub fn ready(&self) -> bool {
        self.cooldown <= 0.0
    }

    pub fn reset(&mut self) {
        let kind = self.kind;
        let rng = self.rng.clone();
        *self = Self::new(kind, 0);
        self.rng = rng;
    }

    /// Fire one shot if the fire rate allows. Returns the kick to add to the view.
    pub fn try_fire(&mut self) -> Option<Kick> {
        if !self.ready() {
            return None;
        }
        Some(self.fire_inner(true))
    }

    /// Fire one shot ignoring the weapon's own fire rate (the scenario sets the
    /// rate). Spray pattern and kick still apply.
    pub fn fire_unlimited(&mut self) -> Kick {
        self.fire_inner(false)
    }

    fn fire_inner(&mut self, use_rate: bool) -> Kick {
        let p = self.profile;
        if self.since_last_shot >= p.spray_reset_s {
            self.shots_in_spray = 0;
        }
        if let Some(rps) = p.rounds_per_sec.filter(|r| use_rate && *r > 0.0) {
            // Carry the remainder so frame rate doesn't change the real fire rate.
            self.cooldown += 1.0 / rps;
        }
        let n = self.shots_in_spray as f64;
        let mut pitch = p.pitch_kick_deg + p.pitch_growth * n;
        let room = (p.max_climb_deg - self.outstanding[1]).max(0.0);
        pitch = pitch.min(room);
        let mut yaw = 0.0;
        if p.yaw_jitter_deg > 0.0 {
            yaw += self.rng.random_range(-p.yaw_jitter_deg..=p.yaw_jitter_deg);
        }
        if p.yaw_drift_deg > 0.0 && self.shots_in_spray >= 4 {
            let dir = if (self.shots_in_spray / 8).is_multiple_of(2) {
                1.0
            } else {
                -1.0
            };
            yaw += dir * p.yaw_drift_deg;
        }
        self.outstanding[0] += yaw;
        self.outstanding[1] += pitch;
        self.shots_in_spray += 1;
        self.since_last_shot = 0.0;
        Kick {
            yaw_deg: yaw,
            pitch_deg: pitch,
            visual: p.visual_kick,
        }
    }

    /// Advance timers; returns the recovery to add to the view this step
    /// (yaw, pitch) in degrees (pointing back toward where the spray started).
    pub fn tick(&mut self, dt: f64) -> [f64; 2] {
        if !(dt.is_finite() && dt > 0.0) {
            return [0.0, 0.0];
        }
        // Keep up to one step of overshoot so the fire rate doesn't depend on
        // frame rate, but never bank more than that (no double-tap after a pause).
        self.cooldown = (self.cooldown - dt).max(-dt);
        self.since_last_shot += dt;
        if self.since_last_shot < self.profile.recovery_delay_s {
            return [0.0, 0.0];
        }
        let [y, p] = self.outstanding;
        let len = (y * y + p * p).sqrt();
        if len <= 1e-12 || self.profile.recovery_deg_per_s <= 0.0 {
            return [0.0, 0.0];
        }
        let step = (self.profile.recovery_deg_per_s * dt).min(len);
        let ry = -y / len * step;
        let rp = -p / len * step;
        self.outstanding[0] += ry;
        self.outstanding[1] += rp;
        [ry, rp]
    }

    /// The player moved the view by (yaw, pitch) degrees. Movement against the
    /// outstanding kick cancels it, so recovery won't over-correct.
    pub fn absorb_player_input(&mut self, yaw_deg: f64, pitch_deg: f64) {
        for (axis, d) in [(0, yaw_deg), (1, pitch_deg)] {
            let o = self.outstanding[axis];
            if o == 0.0 || !d.is_finite() || d.signum() == o.signum() {
                continue;
            }
            let cancel = d.abs().min(o.abs());
            self.outstanding[axis] -= o.signum() * cancel;
        }
    }
    /// Remove pitch kick clipped by camera pitch limits so recovery does not over-correct.
    pub fn clip_outstanding_pitch(&mut self, requested_deg: f64, applied_deg: f64) {
        if requested_deg.is_finite() && applied_deg.is_finite() {
            self.outstanding[1] -= requested_deg - applied_deg;
        }
    }
}

/// Rotate the camera by (yaw, pitch) degrees, keeping its pitch limits.
/// Returns the actual `[yaw_deg, pitch_deg]` applied after clamping.
pub fn apply_view_kick(camera: &mut Camera, yaw_deg: f64, pitch_deg: f64) -> [f64; 2] {
    if !(yaw_deg.is_finite() && pitch_deg.is_finite()) {
        return [0.0, 0.0];
    }
    let old_pitch = camera.pitch_rad;
    camera.yaw_rad = (camera.yaw_rad + yaw_deg.to_radians()).rem_euclid(std::f64::consts::TAU);
    camera.pitch_rad = (camera.pitch_rad + pitch_deg.to_radians())
        .clamp(-crate::camera::MAX_PITCH_RAD, crate::camera::MAX_PITCH_RAD);
    [yaw_deg, (camera.pitch_rad - old_pitch).to_degrees()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spray(kind: WeaponKind, secs: f64, dt: f64) -> (RecoilState, u32, f64) {
        let mut st = RecoilState::new(kind, 1);
        let mut shots = 0;
        let mut climb = 0.0;
        let mut t = 0.0;
        while t < secs {
            while let Some(k) = st.try_fire() {
                shots += 1;
                climb += k.pitch_deg;
                if !st.is_automatic() || st.profile().rounds_per_sec.is_none() {
                    break;
                }
            }
            let r = st.tick(dt);
            climb += r[1];
            t += dt;
        }
        (st, shots, climb)
    }

    #[test]
    fn kinds_round_trip_and_have_names() {
        for k in WeaponKind::ALL {
            assert_eq!(k.as_str().parse::<WeaponKind>().unwrap(), k);
            assert!(!k.display_name().is_empty() && !k.summary().is_empty());
        }
        assert_eq!(
            "Tactical Rifle".parse::<WeaponKind>().unwrap(),
            WeaponKind::TacticalRifle
        );
        assert_eq!("none".parse::<WeaponKind>().unwrap(), WeaponKind::NoRecoil);
        assert!("laser".parse::<WeaponKind>().is_err());
        assert_eq!(WeaponKind::default(), WeaponKind::Classic);
    }

    #[test]
    fn classic_and_no_recoil_never_move_the_view() {
        for k in [WeaponKind::Classic, WeaponKind::NoRecoil] {
            let mut st = RecoilState::new(k, 3);
            for _ in 0..50 {
                let kick = st.try_fire().expect("unlimited fire rate");
                assert_eq!((kick.yaw_deg, kick.pitch_deg), (0.0, 0.0));
                assert_eq!(st.tick(0.01), [0.0, 0.0]);
            }
            assert!(!k.profile().has_view_kick());
        }
        assert_eq!(WeaponKind::Classic.profile().visual_kick, 1.0);
        assert_eq!(WeaponKind::NoRecoil.profile().visual_kick, 0.0);
    }

    #[test]
    fn fire_rate_is_frame_rate_independent() {
        for dt in [1.0 / 60.0, 1.0 / 144.0, 1.0 / 500.0] {
            let (_, shots, _) = spray(WeaponKind::TacticalRifle, 2.0, dt);
            // 9.5 rps for 2 s -> 19 or 20 shots.
            assert!((19..=20).contains(&shots), "dt {dt}: {shots} shots");
        }
    }

    #[test]
    fn rifle_climbs_steadily_and_is_capped() {
        let mut st = RecoilState::new(WeaponKind::TacticalRifle, 9);
        let mut last = 0.0;
        for i in 0..40 {
            while st.try_fire().is_none() {
                st.tick(0.001);
            }
            let o = st.outstanding_deg()[1];
            assert!(o >= last - 1e-9, "shot {i}: climb went down");
            assert!(o <= 5.0 + 1e-9, "climb {o} over cap");
            last = o;
        }
        assert!(last > 4.0, "rifle should climb near its cap (got {last})");
    }

    #[test]
    fn revolver_is_capped_at_two_shots_a_second_with_big_kick() {
        let mut st = RecoilState::new(WeaponKind::Revolver, 2);
        let k = st.try_fire().unwrap();
        assert!(k.pitch_deg > 2.0 && k.visual > 1.0);
        assert!(
            st.try_fire().is_none(),
            "second click right away must not fire"
        );
        for _ in 0..49 {
            st.tick(0.01);
        }
        assert!(st.try_fire().is_none(), "0.49 s later still cooling down");
        st.tick(0.011);
        assert!(st.try_fire().is_some(), "0.5 s later it fires again");
    }

    #[test]
    fn recovery_returns_view_after_delay() {
        let mut st = RecoilState::new(WeaponKind::Revolver, 4);
        let k = st.try_fire().unwrap();
        assert_eq!(st.tick(0.05), [0.0, 0.0], "no recovery during the delay");
        let mut back = 0.0;
        for _ in 0..100 {
            back += st.tick(0.01)[1];
        }
        assert!(
            (back + k.pitch_deg).abs() < 1e-6,
            "kick {k:?} recovered {back}"
        );
        assert!(st.outstanding_deg()[1].abs() < 1e-9);
    }

    #[test]
    fn pulling_down_cancels_recoil_so_recovery_does_not_overshoot() {
        let mut st = RecoilState::new(WeaponKind::Revolver, 5);
        let k = st.try_fire().unwrap();
        // Player perfectly pulls the kick back down.
        st.absorb_player_input(0.0, -k.pitch_deg);
        let mut back = 0.0;
        for _ in 0..100 {
            back += st.tick(0.01)[1];
        }
        assert!(
            back.abs() < 1e-9,
            "recovery moved view {back} after full compensation"
        );
        // Moving the same way as the kick cancels nothing.
        let k2 = {
            st.tick(1.0);
            st.try_fire().unwrap()
        };
        st.absorb_player_input(0.0, 1.0);
        assert!((st.outstanding_deg()[1] - k2.pitch_deg).abs() < 1e-9);
    }

    #[test]
    fn spray_resets_after_a_pause() {
        let mut st = RecoilState::new(WeaponKind::PulseSmg, 6);
        for _ in 0..10 {
            while st.try_fire().is_none() {
                st.tick(0.001);
            }
        }
        assert_eq!(st.shots_in_spray(), 10);
        st.tick(0.5);
        st.try_fire().unwrap();
        assert_eq!(st.shots_in_spray(), 1);
    }

    #[test]
    fn view_kick_moves_camera_and_respects_pitch_limit() {
        let mut cam = Camera::default();
        let p0 = cam.pitch_rad;
        apply_view_kick(&mut cam, 0.0, 2.0);
        assert!((cam.pitch_rad - p0 - 2.0_f64.to_radians()).abs() < 1e-12);
        apply_view_kick(&mut cam, 0.0, 500.0);
        assert!(cam.pitch_rad <= 89.0_f64.to_radians() + 1e-12);
        apply_view_kick(&mut cam, f64::NAN, 1.0);
        assert!(cam.pitch_rad.is_finite());
    }
}
