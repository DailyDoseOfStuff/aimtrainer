//! Corner-peek drills (bots swing out past a corner), holder drills (the player peeks
//! static holders) and crosshair placement grading. Bot styles, speeds and hitboxes come
//! from the profile (`peek`, `hitboxes`); only arena geometry lives here.

use super::*;
use crate::peek::{Sightline, hold_gap};

/// Wall height for peek arenas (m).
const WALL_H: f64 = 3.0;
/// Holder drills: x of the cover edge the player peeks past, and the wall's far face z.
const HOLDER_EDGE_X: f64 = 0.4;
const HOLDER_WALL_Z: f64 = -1.6;
/// Elevation pre-aim ledge heights (m): a window drop and a high perch.
const LEDGE_LOW: f64 = 1.8;
const LEDGE_HIGH: f64 = 3.8;
/// Peeker's advantage: the bot's own reaction, fixed so only the view delay changes (s).
const DELAYED_BOT_REACTION: f64 = 0.3;

/// One swing out along a lane past a corner and back.
#[derive(Debug, Clone)]
pub(super) struct PeekRun {
    origin: DVec3,
    dir: DVec3,
    s: f64,
    s_out: f64,
    s_hide: f64,
    hold: f64,
    speed: f64,
    /// Stays out until killed or it shoots (contact walk).
    stay: bool,
    pub(super) bait: bool,
    crouch_out: bool,
    /// Corner vertex (feet level) and side: +1 = cover on +x, the bot swings toward -x.
    pub(super) corner: DVec3,
    pub(super) side: f64,
    /// Peeker's advantage: ideal crosshair gap off the corner edge (rad).
    pub(super) ideal_gap: Option<f64>,
    /// The player has seen this swing.
    pub(super) seen: bool,
    pub(super) shot_at_bait: bool,
}

fn slab(x0: f64, x1: f64, y0: f64, y1: f64, z0: f64, z1: f64) -> (DVec3, DVec3) {
    (
        DVec3::new(x0.min(x1), y0, z0.min(z1)),
        DVec3::new(x0.max(x1), y1, z0.max(z1)),
    )
}

impl Drill {
    pub(super) fn build_peek_cover(&mut self) {
        match self.kind {
            DrillKind::CorridorPeek => {
                let z = -self.rng.random_range(12.0..16.0);
                let half = self.rng.random_range(1.2..1.8); // choke 2.4 to 3.6 m
                self.cover = vec![
                    slab(-8.0, -half, 0.0, WALL_H, z - 0.3, z),
                    slab(half, 8.0, 0.0, WALL_H, z - 0.3, z),
                ];
                self.corners = vec![
                    (DVec3::new(-half, 0.0, z - 0.3), -1.0),
                    (DVec3::new(half, 0.0, z - 0.3), 1.0),
                ];
            }
            k if k.is_peek() => {
                let z = -self.rng.random_range(14.0..22.0);
                self.cover = vec![slab(0.8, 8.0, 0.0, WALL_H, z - 0.3, z)];
                self.corners = vec![(DVec3::new(0.8, 0.0, z - 0.3), 1.0)];
            }
            k if k.is_holder() => {
                self.cover = vec![slab(
                    -8.0,
                    HOLDER_EDGE_X,
                    0.0,
                    WALL_H,
                    HOLDER_WALL_Z,
                    HOLDER_WALL_Z + 0.4,
                )];
            }
            DrillKind::ElevationPreAim => {
                let n = self.kind.knob_value(self.level) as usize;
                for i in 0..n {
                    let yaw = -30.0 + 60.0 * i as f64 / (n - 1).max(1) as f64;
                    let h = if i % 2 == 0 { LEDGE_LOW } else { LEDGE_HIGH };
                    let c = ground_at(yaw, 16.0) + DVec3::Y * h;
                    let s = if yaw >= 0.0 { 1.0 } else { -1.0 };
                    // Platform under the corner and the hiding spot, then the wall on it.
                    self.cover.push(slab(
                        c.x - s * 0.8,
                        c.x + s * 3.0,
                        0.0,
                        h,
                        c.z - 1.6,
                        c.z + 2.4,
                    ));
                    self.cover.push(slab(
                        c.x + s * 0.6,
                        c.x + s * 2.8,
                        h,
                        h + 2.5,
                        c.z + 0.4,
                        c.z + 2.4,
                    ));
                    self.corners.push((c, s));
                }
            }
            _ => {}
        }
    }

    fn pick_style(&mut self, pp: &PeekParams) -> usize {
        let pick = |rng: &mut SmallRng, idx: Vec<usize>| {
            if idx.is_empty() {
                0
            } else {
                idx[rng.random_range(0..idx.len())]
            }
        };
        let all = 0..pp.styles.len();
        let real: Vec<usize> = all.clone().filter(|&i| !pp.styles[i].bait).collect();
        match self.kind {
            DrillKind::DefenderHold => {
                let total: f64 = pp.styles.iter().map(|s| s.weight).sum();
                if total <= 0.0 {
                    return pick(&mut self.rng, real);
                }
                let mut x = self.rng.random_range(0.0..total);
                for (i, s) in pp.styles.iter().enumerate() {
                    if x < s.weight {
                        return i;
                    }
                    x -= s.weight;
                }
                pp.styles.len() - 1
            }
            DrillKind::PeekersAdvantage => pp
                .style("wide")
                .unwrap_or_else(|| pick(&mut self.rng, real)),
            DrillKind::BaitPunish if self.rng.random_bool(pp.bait_share) => {
                let baits = all.filter(|&i| pp.styles[i].bait).collect();
                pick(&mut self.rng, baits)
            }
            _ => pick(&mut self.rng, real),
        }
    }

    pub(super) fn spawn_peeker(&mut self) {
        let Some(pp) = self.peek_params.clone() else {
            return;
        };
        if self.corners.is_empty() || pp.styles.is_empty() {
            return;
        }
        let k = self.rng.random_range(0..self.corners.len());
        let (corner, side) = self.corners[k];
        let st = pp.styles[self.pick_style(&pp)].clone();
        let r = self.hitbox.body_radius;
        let dir = DVec3::new(-side, 0.0, 0.0);
        let origin = DVec3::new(
            corner.x + side * 3.0,
            corner.y,
            corner.z - self.rng.random_range(2.0..4.0),
        );
        let eye = self.eye();
        let Some(line) = Sightline::new(flat(eye), flat(corner), flat(origin), flat(dir)) else {
            return;
        };
        let width = self.rng.random_range(st.exposure[0]..=st.exposure[1]);
        let s_hide = line.s_for_width(-0.15, r).min(0.0);
        let s_out = line.s_for_width(width, r).max(s_hide + 0.05);
        let ideal_gap = (self.kind == DrillKind::PeekersAdvantage).then(|| {
            let at = origin + dir * line.tangent_s();
            hold_gap(
                st.speed,
                pp.ref_reaction,
                self.view_delay(),
                flat(at - eye).length(),
            )
        });
        let run = PeekRun {
            origin,
            dir,
            s: s_hide,
            s_out,
            s_hide,
            hold: self.rng.random_range(st.hold[0]..=st.hold[1]),
            speed: st.speed,
            stay: st.hold[1] <= 0.0,
            bait: st.bait,
            crouch_out: st.crouch,
            corner,
            side,
            ideal_gap,
            seen: false,
            shot_at_bait: false,
        };
        let mut b = self.new_bot(origin + dir * s_hide, f64::INFINITY);
        b.timer = self.rng.random_range(0.4..1.4);
        b.peek = Some(run);
        self.bots.push(b);
    }

    fn bot_reaction(&self) -> f64 {
        if self.kind == DrillKind::PeekersAdvantage {
            DELAYED_BOT_REACTION
        } else {
            self.kind.knob_value(self.level)
        }
    }

    /// Peek state machine: hesitate, swing out, hold (crouching if the style does),
    /// retreat. A real peek that has seen the player for its reaction time shoots first
    /// (a death) and retreats. Its clock runs on the real pose, never the delayed view.
    pub(super) fn update_peekers(&mut self, dt: f64) {
        let react = self.bot_reaction();
        let eye = self.eye();
        let now = self.elapsed;
        let mut gone = Vec::new();
        for i in 0..self.bots.len() {
            let real = {
                let b = &self.bots[i];
                self.sees(eye, b.mover.pos, b.crouch)
            };
            let b = &mut self.bots[i];
            b.timer -= dt;
            if real {
                b.seen_at.get_or_insert(now);
            }
            let Some(run) = &mut b.peek else {
                continue;
            };
            match b.phase {
                0 => {
                    if b.timer <= 0.0 {
                        b.phase = 1;
                    }
                }
                1 => {
                    run.s = (run.s + run.speed * dt).min(run.s_out);
                    if run.s >= run.s_out {
                        b.phase = 2;
                        b.timer = run.hold;
                        b.crouch = run.crouch_out;
                    }
                }
                2 => {
                    if !run.stay && b.timer <= 0.0 {
                        b.phase = 3;
                    }
                }
                _ => {
                    run.s = (run.s - run.speed * dt).max(run.s_hide);
                    if run.s <= run.s_hide {
                        gone.push(i);
                    }
                }
            }
            if !run.bait && matches!(b.phase, 1 | 2) && b.seen_at.is_some_and(|t| now - t >= react)
            {
                self.stats.deaths += 1;
                b.phase = 3;
            }
            let v = match b.phase {
                1 => run.speed,
                3 => -run.speed,
                _ => 0.0,
            };
            b.mover.vel = run.dir * v;
            b.mover.pos = run.origin + run.dir * run.s;
        }
        for i in gone.into_iter().rev() {
            let gap = self.rng.random_range(0.5..1.2);
            self.remove_bot(i, gap);
        }
    }

    /// New holder round: the player back behind cover, 1 holder (wall peek) or 4 to 6
    /// (slice the pie) placed so each comes into view at a different peek distance.
    pub(super) fn spawn_holders(&mut self) {
        self.player = Mover::new(DVec3::ZERO);
        self.multi_flagged = false;
        self.moved_since_spawn = false;
        self.still_since = Some(self.elapsed);
        let n = if self.kind == DrillKind::WallPeek {
            1
        } else {
            self.rng.random_range(4..=6)
        };
        let depth = -HOLDER_WALL_Z;
        for k in 0..n {
            let px = if n == 1 {
                self.rng.random_range(0.6..1.4)
            } else {
                0.5 + 2.1 * (k as f64 + self.rng.random_range(0.2..0.8)) / n as f64
            };
            let dz = self.rng.random_range(10.0..16.0);
            // The eye ray from (px, 0) to the holder passes the cover edge.
            let hx = px - (px - HOLDER_EDGE_X) * dz / depth;
            let b = self.new_bot(DVec3::new(hx, 0.0, -dz), f64::INFINITY);
            self.bots.push(b);
        }
    }

    /// Each holder that sees the player for its reaction time kills them (round reset).
    pub(super) fn update_holders(&mut self, _dt: f64) {
        let react = self.kind.knob_value(self.level);
        let now = self.elapsed;
        let feet = self.player.pos;
        let mut seeing = 0;
        let mut died = false;
        for i in 0..self.bots.len() {
            let from = self.bots[i].mover.pos + DVec3::Y * self.heights(false).0;
            // A holder reacts once the peeker's head or body centre shows, not a shoulder.
            let sees = self.sees_points(from, feet, false, false);
            let b = &mut self.bots[i];
            if sees {
                seeing += 1;
                let t = *b.seen_at.get_or_insert(now);
                died |= now - t >= react;
            } else {
                b.seen_at = None;
            }
        }
        if seeing >= 2 && !self.multi_flagged {
            self.multi_flagged = true;
            self.stats.multi_exposed += 1;
        }
        if died {
            self.stats.deaths += 1;
            for i in (0..self.bots.len()).rev() {
                self.end_engagement(i);
            }
            self.bots.clear();
            self.respawn_at = now + 0.8;
            self.react_from = None;
        }
    }

    /// Crosshair placement against the corner nearest the crosshair: pitch error from
    /// its head height, time below crouched head height (floor) or at chest height, and
    /// the squared angle to its head point (corner glue).
    pub(super) fn grade_placement(&mut self, dt: f64, input: &DrillInput) {
        if self.bots.iter().any(|b| self.visible(b)) {
            return;
        }
        let eye = self.eye();
        let (hy, _) = self.heights(false);
        let floor_y = self.hitbox.crouch_head_y.unwrap_or(hy * 0.75);
        let chest_top = self.hitbox.body_height;
        let ang = |c: DVec3| input.aim.dir.angle_between(c + DVec3::Y * hy - eye);
        let Some(c) = self
            .corners
            .iter()
            .map(|&(c, _)| c)
            .min_by(|a, b| ang(*a).total_cmp(&ang(*b)))
        else {
            return;
        };
        let (_, ap) = look_angles(input.aim.dir);
        let pitch = |y: f64| look_angles(c + DVec3::Y * y - eye).1;
        let g = ang(c).to_degrees();
        let s = &mut self.stats;
        s.place_time += dt;
        s.pitch_err += (ap - pitch(hy)).abs().to_degrees() * dt;
        if ap < pitch(floor_y) {
            s.floor_time += dt;
        } else if ap < pitch(chest_top) {
            s.chest_time += dt;
        }
        s.glue_sq += g * g * dt;
    }

    /// Ideal play for peek and holder drills: hold the corner at head height, shoot real
    /// peeks after the autopilot reaction, never baits in bait-and-punish; for holders,
    /// strafe out, counter-strafe once one shows, and shoot when under the deadzone speed.
    pub(super) fn autopilot_peeks(&self) -> AutoAction {
        let eye = self.eye();
        let (hy, _) = self.heights(false);
        let shootable = |b: &Bot| {
            !(self.kind == DrillKind::BaitPunish && b.peek.as_ref().is_some_and(|r| r.bait))
        };
        let ang = |b: &Bot| self.last_aim.dir.angle_between(self.head(b) - eye);
        let target = self
            .bots
            .iter()
            .filter(|b| shootable(b) && self.visible(b))
            .min_by(|a, b| ang(a).total_cmp(&ang(b)));
        let hold = if let Some(b) = target {
            self.head(b)
        } else if self.kind.is_holder() {
            self.bots
                .iter()
                .min_by(|a, b| ang(a).total_cmp(&ang(b)))
                .map_or(eye + DVec3::NEG_Z, |b| self.head(b))
        } else {
            let corner = self
                .bots
                .iter()
                .find_map(|b| b.peek.as_ref().map(|r| r.corner))
                .or_else(|| self.corners.first().map(|c| c.0))
                .unwrap_or(DVec3::NEG_Z * 10.0);
            corner + DVec3::Y * hy
        };
        let mut input = DrillInput {
            forward: false,
            back: false,
            left: false,
            right: false,
            jump: false,
            crouch: false,
            fire: false,
            aim: Ray::new(eye, hold - eye),
        };
        let still = self
            .profile
            .moving_penalty
            .is_none_or(|mp| self.player.horizontal_speed() <= mp.still_speed);
        if self.kind.is_holder() && !self.bots.is_empty() {
            if target.is_none() {
                input.right = true;
            } else if !still {
                input.left = self.player.vel.x > 0.0;
                input.right = !input.left;
            }
        }
        let ready = target.is_some_and(|b| {
            b.visible_since
                .is_some_and(|t| self.elapsed - t >= AUTOPILOT_REACTION)
                && !self.blocked(eye, self.head(b))
        });
        AutoAction {
            input,
            shoot: ready && self.can_fire() && still,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f64 = 1.0 / 128.0;

    fn idle(d: &Drill) -> DrillInput {
        DrillInput {
            forward: false,
            back: false,
            left: false,
            right: false,
            jump: false,
            crouch: false,
            fire: false,
            aim: Ray::new(d.eye(), DVec3::NEG_Z),
        }
    }

    /// Drill whose peek mix holds only `style`.
    fn only_style(kind: DrillKind, style: &str, level: u8) -> Drill {
        let mut p = GameProfile::default_for(Game::Valorant);
        let mut pp = p.peek.clone().unwrap();
        pp.styles.retain(|s| s.name == style);
        pp.styles[0].weight = 1.0;
        pp.bait_share = if pp.styles[0].bait { 1.0 } else { 0.0 };
        p.peek = Some(pp);
        Drill::new(kind, p, level, 3, 60.0)
    }

    /// Tick until the first peeker reaches full exposure (phase 2).
    fn run_until_out(d: &mut Drill) {
        for _ in 0..2000 {
            let input = idle(d);
            d.tick(DT, &input);
            if d.bots.first().is_some_and(|b| b.phase == 2) {
                return;
            }
        }
        panic!("peeker never came out");
    }

    #[test]
    fn fixed_step_runs_at_tick_rate() {
        let mut d = only_style(DrillKind::DefenderHold, "tight", 1);
        let input = idle(&d);
        d.tick(0.05, &input);
        let steps = (0.05_f64 * 128.0).floor();
        assert!((d.elapsed() - steps / 128.0).abs() < 1e-12);
        d.tick(0.05, &input);
        assert!((d.elapsed() - (0.1_f64 * 128.0).floor() / 128.0).abs() < 1e-12);
    }

    #[test]
    fn shoulder_bait_shows_body_never_head() {
        let mut d = only_style(DrillKind::DefenderHold, "shoulder", 1);
        run_until_out(&mut d);
        let b = &d.bots[0];
        let eye = d.eye();
        assert!(d.visible(b), "shoulder edge should be visible");
        assert!(
            d.blocked(eye, d.head(b)),
            "head must stay behind the corner"
        );
    }

    #[test]
    fn real_peek_shoots_back_after_its_reaction() {
        let mut d = only_style(DrillKind::DefenderHold, "wide", MAX_LEVEL);
        let react = d.kind.knob_value(MAX_LEVEL);
        let mut seen = None;
        for _ in 0..3000 {
            let input = idle(&d);
            d.tick(DT, &input);
            if seen.is_none() {
                seen = d.bots.first().and_then(|b| b.seen_at);
            }
            if d.stats.deaths > 0 {
                break;
            }
        }
        let seen = seen.expect("bot saw the player");
        assert_eq!(d.stats.deaths, 1);
        assert!(d.elapsed() - seen >= react - 1e-9);
        assert!(d.elapsed() - seen < react + 2.0 * DT);
    }

    #[test]
    fn baits_never_shoot_and_firing_at_them_is_a_false_positive() {
        let mut d = only_style(DrillKind::BaitPunish, "shoulder", MAX_LEVEL);
        run_until_out(&mut d);
        let aim = Ray::new(d.eye(), d.body_center(&d.bots[0]) - d.eye());
        d.shoot(aim);
        for _ in 0..2000 {
            let input = idle(&d);
            d.tick(DT, &input);
        }
        let m = d.metrics();
        assert_eq!(m.deaths, Some(0));
        assert!(m.false_positive_pct.unwrap() > 0.0, "{m:?}");
        assert!(m.score <= 0.0, "no real peeks killed: {m:?}");
    }

    #[test]
    fn first_shot_head_counts_real_peeks_only() {
        // Regression: baits were in the denominator, so perfect play read 30-50%.
        for k in [DrillKind::DefenderHold, DrillKind::BaitPunish] {
            let mut d = Drill::new(k, GameProfile::default_for(Game::Valorant), 1, 7, 30.0);
            while !d.is_finished() {
                let a = d.autopilot();
                d.tick(1.0 / 120.0, &a.input);
                if a.shoot {
                    d.shoot(a.input.aim);
                }
            }
            assert!(d.stats.baits > 0, "{} saw baits", k.slug());
            let m = d.metrics();
            assert_eq!(m.first_shot_head_pct, Some(100.0), "{}: {m:?}", k.slug());
        }
    }

    #[test]
    fn crouch_swing_drops_the_head() {
        let mut d = only_style(DrillKind::DefenderHold, "crouch_swing", 1);
        let standing = d.hitbox.head_y;
        run_until_out(&mut d);
        let b = &d.bots[0];
        assert!(b.crouch);
        let crouched = d.head(b).y - b.shown.y;
        assert!((crouched - d.hitbox.crouch_head_y.unwrap()).abs() < 1e-9);
        assert!(crouched < standing);
    }

    #[test]
    fn view_delay_shows_an_older_pose() {
        let mut d = only_style(DrillKind::PeekersAdvantage, "wide", MAX_LEVEL);
        let delay = d.view_delay();
        assert!(delay > 0.05);
        let mut lagged = false;
        for _ in 0..2000 {
            let input = idle(&d);
            d.tick(DT, &input);
            if let Some(b) = d.bots.first()
                && b.phase == 1
                && d.elapsed() > 1.0
            {
                // Swinging out: the drawn pose trails the real one.
                lagged |= (b.shown - b.mover.pos).length() > 0.2;
            }
        }
        assert!(lagged);
        assert!(!d.stats.hold_gap_err.is_empty());
    }

    #[test]
    fn holder_never_sees_a_player_behind_cover() {
        let mut d = Drill::new(
            DrillKind::WallPeek,
            GameProfile::default_for(Game::Valorant),
            MAX_LEVEL,
            5,
            30.0,
        );
        for _ in 0..(5 * 128) {
            let input = idle(&d);
            d.tick(DT, &input);
        }
        assert_eq!(d.stats.deaths, 0);
        assert_eq!(d.bots.len(), 1);
        assert!(!d.visible(&d.bots[0]));
    }

    #[test]
    fn slice_the_pie_flags_two_angles_at_once() {
        let mut d = Drill::new(
            DrillKind::SliceThePie,
            GameProfile::default_for(Game::Valorant),
            1,
            5,
            30.0,
        );
        for _ in 0..(3 * 128) {
            let mut input = idle(&d);
            input.right = true;
            d.tick(DT, &input);
        }
        let m = d.metrics();
        assert!(m.deaths.unwrap() >= 1, "{m:?}");
        assert!(m.multi_exposures.unwrap() >= 1, "{m:?}");
    }

    #[test]
    fn elevation_bots_stand_on_their_ledges() {
        let mut d = Drill::new(
            DrillKind::ElevationPreAim,
            GameProfile::default_for(Game::Valorant),
            MAX_LEVEL,
            2,
            30.0,
        );
        let heights: Vec<f64> = d.corners.iter().map(|c| c.0.y).collect();
        assert!(heights.contains(&LEDGE_LOW) && heights.contains(&LEDGE_HIGH));
        for _ in 0..(4 * 128) {
            let input = idle(&d);
            d.tick(DT, &input);
            for b in &d.bots {
                assert!(heights.iter().any(|h| (b.mover.pos.y - h).abs() < 1e-9));
            }
        }
    }

    #[test]
    fn placement_grades_floor_and_head_height() {
        let mut d = Drill::new(
            DrillKind::PreAimWalk,
            GameProfile::default_for(Game::Valorant),
            1,
            2,
            30.0,
        );
        let mut down = idle(&d);
        down.aim = Ray::new(d.eye(), DVec3::new(0.0, -1.0, -1.0));
        for _ in 0..128 {
            d.tick(DT, &down);
        }
        let m = d.metrics();
        assert!(m.floor_pct.unwrap() > 99.0, "{m:?}");
        assert!(m.head_plane_error_deg.unwrap() > 30.0);

        let mut d = Drill::new(
            DrillKind::PreAimWalk,
            GameProfile::default_for(Game::Valorant),
            1,
            2,
            30.0,
        );
        let c = d.corners[0].0 + DVec3::Y * d.hitbox.head_y;
        let mut on = idle(&d);
        on.aim = Ray::new(d.eye(), c - d.eye());
        for _ in 0..64 {
            d.tick(DT, &on);
        }
        let m = d.metrics();
        assert!(m.head_plane_error_deg.unwrap() < 0.01, "{m:?}");
        assert!(m.corner_glue_rms_deg.unwrap() < 0.01);
        assert_eq!(m.floor_pct, Some(0.0));
        assert_eq!(m.chest_pct, Some(0.0));
    }

    #[test]
    fn t7_6_elevation_preaim_does_not_count_visible_bot_aim_as_chest() {
        let mut d = Drill::new(
            DrillKind::ElevationPreAim,
            GameProfile::default_for(Game::Valorant),
            1,
            7,
            30.0,
        );
        let hy = d.heights(false).0;
        let mut saw_visible = false;
        while !d.is_finished() {
            let eye = d.eye();
            let mut a = d.autopilot();
            if let Some(b) = d.bots.first()
                && !d.visible(b)
            {
                // Hold the elevated corner at head height while no bot is visible.
                a.input.aim = Ray::new(eye, b.aux + DVec3::Y * hy - eye);
            } else if d.bots.iter().any(|b| d.visible(b)) {
                saw_visible = true;
            }
            d.tick(1.0 / 120.0, &a.input);
            if a.shoot {
                d.shoot(a.input.aim);
            }
        }
        assert!(saw_visible);
        let m = d.metrics();
        assert_eq!(
            m.chest_pct,
            Some(0.0),
            "aiming at visible elevated bot must not count as chest pre-aim: {m:?}"
        );
    }
}
