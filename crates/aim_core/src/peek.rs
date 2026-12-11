//! Corner sightline geometry for the peek drills, on the ground plane (x, z).
//!
//! A bot walks a straight lane `pos(s) = origin + s * dir` out from behind cover. The
//! sightline runs from the player's eye `p` past the corner vertex `c`. The signed
//! distance of the lane point past that line (positive = the open side the lane heads
//! into) says how much of a round body shows: a body of radius `r` shows `past + r`
//! metres of width. That gives the tangent point (centre on the line) and the lane
//! position for any wanted exposure, e.g. a shoulder bait that never shows the head.

use glam::DVec2;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sightline {
    n: DVec2,
    d0: f64,
    nu: f64,
}

impl Sightline {
    /// Sightline from `p` past `c` for the lane `origin + s * dir`. `None` when the lane
    /// runs (nearly) parallel to the sightline or the inputs are degenerate.
    pub fn new(p: DVec2, c: DVec2, origin: DVec2, dir: DVec2) -> Option<Self> {
        let d = (c - p).try_normalize()?;
        let dir = dir.try_normalize()?;
        let mut n = d.perp();
        if n.dot(dir) < 0.0 {
            n = -n;
        }
        let nu = n.dot(dir);
        (nu > 1e-6).then(|| Self {
            n,
            d0: n.dot(origin - c),
            nu,
        })
    }

    /// Signed distance of the lane point at `s` past the sightline (m).
    pub fn past(&self, s: f64) -> f64 {
        self.d0 + s * self.nu
    }

    /// Lane position where the body centre crosses the sightline.
    pub fn tangent_s(&self) -> f64 {
        -self.d0 / self.nu
    }

    /// Lane position where `width` of a body of radius `r` shows past the sightline.
    pub fn s_for_width(&self, width: f64, r: f64) -> f64 {
        (width - r - self.d0) / self.nu
    }

    /// Visible width of a body of radius `r` at lane position `s` (<= 0 = hidden).
    pub fn width_at(&self, s: f64, r: f64) -> f64 {
        self.past(s) + r
    }
}

/// Ideal hold offset off a corner edge (rad): the angle a peeker at `speed` covers during
/// `reaction + delay`, seen from `dist` metres (`dx = v * (RT + T_net)`).
pub fn hold_gap(speed: f64, reaction: f64, delay: f64, dist: f64) -> f64 {
    (speed * (reaction + delay) / dist.max(0.1)).atan()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line() -> Sightline {
        // Eye at origin, corner at (1, -10), bot lane at z = -15 heading toward -x.
        Sightline::new(
            DVec2::ZERO,
            DVec2::new(1.0, -10.0),
            DVec2::new(4.0, -15.0),
            DVec2::NEG_X,
        )
        .unwrap()
    }

    #[test]
    fn tangent_point_matches_line_crossing() {
        let l = line();
        // The sightline meets z = -15 at x = 1.5, which is 2.5 m along the lane.
        assert!((l.tangent_s() - 2.5).abs() < 1e-9);
        assert!(l.past(0.0) < 0.0, "lane start is hidden");
        assert!(l.past(3.0) > 0.0);
    }

    #[test]
    fn exposure_width_round_trips() {
        let l = line();
        for w in [0.1, 0.35, 1.2, 2.4] {
            let s = l.s_for_width(w, 0.34);
            assert!((l.width_at(s, 0.34) - w).abs() < 1e-9);
        }
    }

    #[test]
    fn shoulder_bait_keeps_head_hidden() {
        let l = line();
        for w in [0.10, 0.15, 0.20] {
            let s = l.s_for_width(w, 0.34);
            assert!(l.width_at(s, 0.34) > 0.0);
            assert!(l.width_at(s, 0.13) <= 0.0, "head shows at width {w}");
        }
    }

    #[test]
    fn parallel_lane_is_rejected() {
        let p = DVec2::ZERO;
        let c = DVec2::new(0.0, -10.0);
        assert!(Sightline::new(p, c, DVec2::new(1.0, -12.0), DVec2::NEG_Y).is_none());
        assert!(Sightline::new(p, p, DVec2::new(1.0, -12.0), DVec2::X).is_none());
    }

    #[test]
    fn hold_gap_grows_with_speed_and_delay() {
        let g = hold_gap(5.4, 0.2, 0.0, 20.0).to_degrees();
        assert!((g - 3.09).abs() < 0.01, "{g}");
        assert!(hold_gap(5.4, 0.2, 0.08, 20.0) > hold_gap(5.4, 0.2, 0.0, 20.0));
        assert!(hold_gap(3.0, 0.2, 0.0, 20.0) < hold_gap(5.4, 0.2, 0.0, 20.0));
    }
}
