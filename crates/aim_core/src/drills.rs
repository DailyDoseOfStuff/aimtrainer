//! Valorant / Overwatch drills: realistic movement, isolated duel scenarios, one
//! difficulty knob each. Pure logic; the app renders `targets()` + `cover_meshes()`.
//!
//! App usage (one run):
//! ```ignore
//! let mut d = Drill::new(DrillKind::CounterStrafeClick, profile.clone(), level, seed, 60.0);
//! camera.position = d.eye();                       // every frame, after tick
//! d.tick(dt, &DrillInput { forward, back, left, right, jump, fire: lmb_held, aim: camera.ray() });
//! if lmb_pressed { let _zone: Option<HitZone> = d.shoot(camera.ray()); }
//! render d.targets() (&[TargetState]) and d.cover_meshes() (world_brushes)
//! if d.is_finished() { let m = d.metrics(); history.record(d.kind(), &m); }
//! ```
//! Smoke runs/tests: `let a = d.autopilot();` then `tick(dt, &a.input)` and `shoot(a.input.aim)`
//! when `a.shoot`; `look_angles(a.input.aim.dir)` gives camera yaw/pitch.
//! Coordinates: player starts at the origin facing -z, eye height `EYE_HEIGHT`, forward =
//! (sin yaw cos pitch, sin pitch, -cos yaw cos pitch). Each bot = two TargetStates: body
//! (id, `BotArchetype::Pill`) and head (id + 1, `BotArchetype::Sphere`), sized from the
//! profile hitbox, so what renders is what is hit-tested.

use glam::{DVec2, DVec3};
use rand::{RngExt, SeedableRng, rngs::SmallRng};
use serde::{Deserialize, Serialize};

use crate::formats::BrushMesh;
use crate::hit::{Collider, HitZone, Ray, intersect_aabb, intersect_capsule, intersect_sphere};
use crate::movement::Mover;
use crate::profile::{Game, GameProfile, Hitbox};
use crate::scenario::{BotArchetype, TargetState};

pub const EYE_HEIGHT: f64 = 1.6;
pub const MAX_LEVEL: u8 = 10;
/// Player is clamped to this half-extent box (x, z) around the origin.
pub const PLAYER_BOX: DVec2 = DVec2::new(3.0, 2.0);
// shortcut: one fixed fire interval for all hitscan drills; move to profile if weapons matter.
const HITSCAN_INTERVAL: f64 = 0.1;
const AUTOPILOT_REACTION: f64 = 0.2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DrillKind {
    CounterStrafeClick,
    StrafeTrack,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Style {
    Click,
    Track,
}

impl DrillKind {
    pub const ALL: [DrillKind; 2] = [DrillKind::CounterStrafeClick, DrillKind::StrafeTrack];

    pub fn for_game(game: Game) -> impl Iterator<Item = DrillKind> {
        Self::ALL.into_iter().filter(move |k| k.game() == game)
    }

    pub fn from_slug(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.slug() == s)
    }

    pub fn slug(self) -> &'static str {
        match self {
            DrillKind::CounterStrafeClick => "counter_strafe_click",
            DrillKind::StrafeTrack => "strafe_track",
        }
    }

    pub fn game(self) -> Game {
        match self {
            DrillKind::CounterStrafeClick => Game::Valorant,
            DrillKind::StrafeTrack => Game::Overwatch,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            DrillKind::CounterStrafeClick => "Counter-strafe click",
            DrillKind::StrafeTrack => "Strafe tracking",
        }
    }

    pub fn purpose(self) -> &'static str {
        match self {
            DrillKind::CounterStrafeClick => {
                "Strafe, counter-strafe to a stop, then click: hits only count once you are still."
            }
            DrillKind::StrafeTrack => {
                "Hold fire and stay on a bot strafing with real acceleration."
            }
        }
    }

    /// What `metrics().score` measures (higher is better).
    pub fn score_label(self) -> &'static str {
        match self {
            DrillKind::CounterStrafeClick => "still points/min (head 2, body 1)",
            DrillKind::StrafeTrack => "time on target %",
        }
    }

    pub fn target_score(self) -> f64 {
        match self {
            DrillKind::CounterStrafeClick => 60.0,
            DrillKind::StrafeTrack => 50.0,
        }
    }

    /// Name of the single difficulty knob that `level` drives.
    pub fn knob(self) -> &'static str {
        match self {
            DrillKind::CounterStrafeClick => "target lifetime (s)",
            DrillKind::StrafeTrack => "min strafe change interval (s)",
        }
    }

    /// Knob value at `level` (1..=MAX_LEVEL, linear).
    pub fn knob_value(self, level: u8) -> f64 {
        let t = f64::from(level.clamp(1, MAX_LEVEL) - 1) / f64::from(MAX_LEVEL - 1);
        let (a, b) = match self {
            DrillKind::CounterStrafeClick => (2.5, 0.9),
            DrillKind::StrafeTrack => (1.2, 0.3),
        };
        a + (b - a) * t
    }

    fn style(self) -> Style {
        match self {
            DrillKind::CounterStrafeClick => Style::Click,
            DrillKind::StrafeTrack => Style::Track,
        }
    }
}

/// Per-frame input. `aim` is the camera ray (origin should be `Drill::eye()`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrillInput {
    pub forward: bool,
    pub back: bool,
    pub left: bool,
    pub right: bool,
    pub jump: bool,
    /// Fire button held (tracking drills score time on target only while held).
    pub fire: bool,
    pub aim: Ray,
}

/// Autopilot decision: feed `input` to `tick`, and call `shoot(input.aim)` if `shoot`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AutoAction {
    pub input: DrillInput,
    pub shoot: bool,
}

/// Run results. `None` = not applicable to this drill (show "-").
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct DrillMetrics {
    pub level: u8,
    pub score: f64,
    pub shots: u32,
    pub hits: u32,
    pub reaction_ms: Option<f64>,
    pub accuracy: Option<f64>,
    pub head_pct: Option<f64>,
    pub time_on_target_pct: Option<f64>,
    pub overshoot_pct: Option<f64>,
    pub moving_shots: Option<u32>,
    pub first_shot_head_pct: Option<f64>,
    pub stop_to_shot_ms: Option<f64>,
    pub preaim_error_deg: Option<f64>,
    pub reacquire_ms: Option<f64>,
}

impl DrillMetrics {
    /// Label/value rows for a results panel; not-applicable values are "-".
    pub fn rows(&self) -> Vec<(&'static str, String)> {
        let f = |v: Option<f64>| v.map_or("-".to_string(), |v| format!("{v:.1}"));
        vec![
            ("Score", format!("{:.1}", self.score)),
            ("Level", self.level.to_string()),
            ("Reaction ms", f(self.reaction_ms)),
            ("Accuracy %", f(self.accuracy)),
            ("Head %", f(self.head_pct)),
            ("Time on target %", f(self.time_on_target_pct)),
            ("Overshoot %", f(self.overshoot_pct)),
            (
                "Moving shots",
                self.moving_shots.map_or("-".to_string(), |v| v.to_string()),
            ),
            ("First-shot head %", f(self.first_shot_head_pct)),
            ("Stop-to-shot ms", f(self.stop_to_shot_ms)),
            ("Pre-aim error deg", f(self.preaim_error_deg)),
            ("Reacquire ms", f(self.reacquire_ms)),
        ]
    }
}

/// Camera yaw/pitch (rad) looking along `dir`.
pub fn look_angles(dir: DVec3) -> (f64, f64) {
    let d = dir.normalize_or(DVec3::NEG_Z);
    (d.x.atan2(-d.z), d.y.clamp(-1.0, 1.0).asin())
}

pub fn dir_from_angles(yaw: f64, pitch: f64) -> DVec3 {
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    DVec3::new(sy * cp, sp, -cy * cp)
}

fn wrap_pi(a: f64) -> f64 {
    (a + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI
}

/// Axis-aligned box as a renderable brush (outward CCW faces).
pub fn box_mesh(min: DVec3, max: DVec3) -> BrushMesh {
    let c = (min + max) * 0.5;
    let h = (max - min) * 0.5;
    let mut m = BrushMesh::default();
    for (n, u, v) in [
        (DVec3::X, DVec3::Y, DVec3::Z),
        (DVec3::NEG_X, DVec3::Z, DVec3::Y),
        (DVec3::Y, DVec3::Z, DVec3::X),
        (DVec3::NEG_Y, DVec3::X, DVec3::Z),
        (DVec3::Z, DVec3::X, DVec3::Y),
        (DVec3::NEG_Z, DVec3::Y, DVec3::X),
    ] {
        let base = m.vertices.len() as u32;
        for (su, sv) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let p = c + (n + u * su + v * sv) * h;
            m.vertices.push(p.as_vec3().to_array());
            m.normals.push(n.as_vec3().to_array());
        }
        m.indices
            .extend([base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    m
}

#[derive(Debug, Clone)]
struct Bot {
    id: u64,
    mover: Mover,
    hp: u32,
    /// Despawn time (elapsed seconds).
    expires: f64,
    visible_since: Option<f64>,
    shot_at: bool,
    approach: Option<DVec2>,
    overshot: bool,
    wish: DVec2,
    timer: f64,
    flash: f32,
}

#[derive(Debug, Clone, Default)]
struct Stats {
    shots: u32,
    hits: u32,
    head_hits: u32,
    moving_shots: u32,
    points: f64,
    reaction: Vec<f64>,
    overshoot_engagements: u32,
    overshoots: u32,
    track_time: f64,
    on_target: f64,
    stop_to_shot: Vec<f64>,
}

#[derive(Debug, Clone)]
pub struct Drill {
    kind: DrillKind,
    profile: GameProfile,
    hitbox: Hitbox,
    level: u8,
    rng: SmallRng,
    duration: f64,
    elapsed: f64,
    player: Mover,
    bots: Vec<Bot>,
    targets: Vec<TargetState>,
    cover: Vec<(DVec3, DVec3)>,
    respawn_at: f64,
    next_id: u64,
    last_shot: f64,
    last_aim: Ray,
    /// Valorant: player exceeded the still threshold since the current target spawned.
    moved_since_spawn: bool,
    /// Valorant: elapsed time when speed last dropped under the still threshold.
    still_since: Option<f64>,
    /// Pending reaction start (target became visible, no shot / on-target yet).
    react_from: Option<f64>,
    stats: Stats,
}

fn mean(v: &[f64]) -> Option<f64> {
    (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
}

fn pct(n: f64, d: f64) -> Option<f64> {
    (d > 0.0).then(|| 100.0 * n / d)
}

impl Drill {
    /// `level` is clamped to 1..=MAX_LEVEL; `duration` in seconds (min 5).
    pub fn new(kind: DrillKind, profile: GameProfile, level: u8, seed: u64, duration: f64) -> Self {
        let level = level.clamp(1, MAX_LEVEL);
        let eye = DVec3::new(0.0, EYE_HEIGHT, 0.0);
        let mut d = Self {
            kind,
            hitbox: profile.hitbox(),
            profile,
            level,
            rng: SmallRng::seed_from_u64(seed),
            duration: if duration.is_finite() {
                duration.max(5.0)
            } else {
                60.0
            },
            elapsed: 0.0,
            player: Mover::new(DVec3::ZERO),
            bots: Vec::new(),
            targets: Vec::new(),
            cover: Vec::new(),
            respawn_at: 0.5,
            next_id: 1,
            last_shot: f64::NEG_INFINITY,
            last_aim: Ray::new(eye, DVec3::NEG_Z),
            moved_since_spawn: false,
            still_since: Some(0.0),
            react_from: None,
            stats: Stats::default(),
        };
        d.rebuild_targets();
        d
    }

    pub fn kind(&self) -> DrillKind {
        self.kind
    }
    pub fn level(&self) -> u8 {
        self.level
    }
    pub fn profile(&self) -> &GameProfile {
        &self.profile
    }
    pub fn elapsed(&self) -> f64 {
        self.elapsed
    }
    pub fn duration(&self) -> f64 {
        self.duration
    }
    pub fn is_finished(&self) -> bool {
        self.elapsed >= self.duration
    }
    /// Player eye (camera position).
    pub fn eye(&self) -> DVec3 {
        self.player.pos + DVec3::Y * EYE_HEIGHT
    }
    pub fn player_speed(&self) -> f64 {
        self.player.horizontal_speed()
    }
    /// Bots as render/hit-test targets (body + head per bot).
    pub fn targets(&self) -> &[TargetState] {
        &self.targets
    }
    /// Cover boxes (min, max); shots and visibility respect them.
    pub fn cover(&self) -> &[(DVec3, DVec3)] {
        &self.cover
    }
    pub fn cover_meshes(&self) -> Vec<BrushMesh> {
        self.cover.iter().map(|&(a, b)| box_mesh(a, b)).collect()
    }

    fn is_valorant(&self) -> bool {
        self.profile.moving_penalty.is_some()
    }

    fn head(&self, b: &Bot) -> DVec3 {
        b.mover.pos + DVec3::Y * self.hitbox.head_y
    }
    fn body_center(&self, b: &Bot) -> DVec3 {
        b.mover.pos + DVec3::Y * (self.hitbox.body_height * 0.5)
    }

    fn blocked(&self, from: DVec3, to: DVec3) -> bool {
        let d = to - from;
        let len = d.length();
        self.cover
            .iter()
            .any(|&(mn, mx)| intersect_aabb(from, d, mn, mx).is_some_and(|t| t < len - 1e-6))
    }

    fn visible(&self, b: &Bot) -> bool {
        let eye = self.eye();
        !self.blocked(eye, self.head(b)) || !self.blocked(eye, self.body_center(b))
    }

    /// Nearest bot hit by the ray (cover-aware): (bot index, zone).
    fn raycast(&self, ray: &Ray) -> Option<(usize, HitZone)> {
        let h = self.hitbox;
        let mut best: Option<(usize, HitZone, f64)> = None;
        for (i, b) in self.bots.iter().enumerate() {
            let head = intersect_sphere(ray.origin, ray.dir, self.head(b), h.head_radius)
                .map(|t| (HitZone::Head, t));
            let body = intersect_capsule(
                ray.origin,
                ray.dir,
                b.mover.pos + DVec3::Y * h.body_radius,
                b.mover.pos + DVec3::Y * (h.body_height - h.body_radius),
                h.body_radius,
            )
            .map(|t| (HitZone::Body, t));
            let hit = match (head, body) {
                (Some(a), Some(b)) => Some(if a.1 <= b.1 { a } else { b }),
                (a, b) => a.or(b),
            };
            if let Some((zone, t)) = hit
                && best.is_none_or(|(_, _, bt)| t < bt)
            {
                best = Some((i, zone, t));
            }
        }
        let (i, zone, t) = best?;
        let blocked = self
            .cover
            .iter()
            .any(|&(mn, mx)| intersect_aabb(ray.origin, ray.dir, mn, mx).is_some_and(|c| c < t));
        (!blocked).then_some((i, zone))
    }

    fn spawn_bot(&mut self, feet: DVec3, life: f64) -> Bot {
        let id = self.next_id;
        self.next_id += 2;
        Bot {
            id,
            mover: Mover::new(feet),
            hp: 1,
            expires: self.elapsed + life,
            visible_since: None,
            shot_at: false,
            approach: None,
            overshot: false,
            wish: DVec2::ZERO,
            timer: 0.0,
            flash: 0.0,
        }
    }

    /// Engagement over (kill, timeout): fold overshoot stats.
    fn end_engagement(&mut self, i: usize) {
        let b = &mut self.bots[i];
        if b.approach.is_some() {
            self.stats.overshoot_engagements += 1;
            self.stats.overshoots += u32::from(b.overshot);
        }
        b.approach = None;
        b.overshot = false;
        b.visible_since = None;
        b.shot_at = false;
    }

    fn remove_bot(&mut self, i: usize, gap: f64) {
        self.end_engagement(i);
        self.bots.remove(i);
        if self.bots.is_empty() {
            self.respawn_at = self.elapsed + gap;
            self.react_from = None;
        }
    }

    pub fn tick(&mut self, dt: f64, input: &DrillInput) {
        if self.is_finished() || !(dt.is_finite() && dt > 0.0) {
            return;
        }
        let dt = dt.min(0.1);
        self.elapsed += dt;
        self.last_aim = input.aim;

        // Player movement, keys relative to aim yaw.
        let f = DVec2::new(input.aim.dir.x, input.aim.dir.z).normalize_or(DVec2::NEG_Y);
        let r = DVec2::new(-f.y, f.x);
        let axis = |p: bool, n: bool| f64::from(u8::from(p)) - f64::from(u8::from(n));
        let wish = f * axis(input.forward, input.back) + r * axis(input.right, input.left);
        let jump = input.jump && self.kind.game() == Game::Overwatch;
        self.player.step(dt, wish, jump, &self.profile.movement);
        for (p, v, lim) in [
            (&mut self.player.pos.x, &mut self.player.vel.x, PLAYER_BOX.x),
            (&mut self.player.pos.z, &mut self.player.vel.z, PLAYER_BOX.y),
        ] {
            if p.abs() > lim {
                *p = p.clamp(-lim, lim);
                *v = 0.0;
            }
        }
        if let Some(mp) = self.profile.moving_penalty {
            if self.player.horizontal_speed() > mp.still_speed {
                self.moved_since_spawn = true;
                self.still_since = None;
            } else if self.still_since.is_none() {
                self.still_since = Some(self.elapsed);
            }
        }

        self.update_bots(dt);
        self.observe(dt, input);
        self.rebuild_targets();
    }

    fn update_bots(&mut self, dt: f64) {
        for b in &mut self.bots {
            b.flash = (b.flash - dt as f32).max(0.0);
        }
        // Timeouts.
        let mut i = 0;
        while i < self.bots.len() {
            if self.elapsed >= self.bots[i].expires {
                self.remove_bot(i, 0.4);
            } else {
                i += 1;
            }
        }
        if self.bots.is_empty() && self.elapsed >= self.respawn_at {
            self.spawn();
        }
        let m = self.profile.movement;
        let knob = self.kind.knob_value(self.level);
        for i in 0..self.bots.len() {
            let (wish, jump) = match self.kind {
                DrillKind::CounterStrafeClick => (DVec2::ZERO, false),
                DrillKind::StrafeTrack => {
                    let b = &mut self.bots[i];
                    b.timer -= dt;
                    if b.timer <= 0.0 {
                        b.wish = DVec2::new(if b.wish.x > 0.0 { -1.0 } else { 1.0 }, 0.0);
                        b.timer = self.rng.random_range(knob..=knob * 2.0);
                    }
                    let x = b.mover.pos.x;
                    if x.abs() > 6.0 {
                        b.wish.x = -x.signum();
                    }
                    (b.wish, false)
                }
            };
            self.bots[i].mover.step(dt, wish, jump, &m);
        }
    }

    fn spawn(&mut self) {
        let knob = self.kind.knob_value(self.level);
        match self.kind {
            DrillKind::CounterStrafeClick => {
                let dist = self.rng.random_range(12.0..18.0);
                let yaw: f64 = self.rng.random_range(-20.0_f64..20.0).to_radians();
                let feet = DVec3::new(dist * yaw.sin(), 0.0, -dist * yaw.cos());
                let b = self.spawn_bot(feet, knob);
                self.bots.push(b);
                self.moved_since_spawn = false;
            }
            DrillKind::StrafeTrack => {
                let b = self.spawn_bot(DVec3::new(0.0, 0.0, -12.0), f64::INFINITY);
                self.bots.push(b);
            }
        }
    }

    /// Per tick after movement: visibility, reaction start, tracking, overshoot.
    fn observe(&mut self, dt: f64, input: &DrillInput) {
        let eye = self.eye();
        let (ay, ap) = look_angles(input.aim.dir);
        let on = self.raycast(&input.aim).map(|(i, _)| i);
        let style = self.kind.style();
        let head_r = self.hitbox.head_radius;
        for i in 0..self.bots.len() {
            let vis = self.visible(&self.bots[i]);
            let head = self.head(&self.bots[i]);
            let b = &mut self.bots[i];
            if !vis {
                continue;
            }
            if b.visible_since.is_none() {
                b.visible_since = Some(self.elapsed);
                if self.react_from.is_none() {
                    self.react_from = Some(self.elapsed);
                }
            }
            match style {
                Style::Track => {
                    self.stats.track_time += dt;
                    if on == Some(i) {
                        if input.fire {
                            self.stats.on_target += dt;
                        }
                        if let Some(t) = self.react_from.take() {
                            self.stats.reaction.push(self.elapsed - t);
                        }
                    }
                }
                Style::Click => {
                    if b.shot_at {
                        continue;
                    }
                    let (ty, tp) = look_angles(head - eye);
                    let d = DVec2::new(wrap_pi(ty - ay), tp - ap);
                    let rad = (head_r / (head - eye).length().max(0.1)).atan();
                    match b.approach {
                        None if d.length() > rad => b.approach = Some(d.normalize()),
                        Some(a) if d.dot(a) < -rad => b.overshot = true,
                        _ => {}
                    }
                }
            }
        }
    }

    fn can_fire(&self) -> bool {
        self.kind.style() == Style::Click
            && self.elapsed - self.last_shot >= HITSCAN_INTERVAL - 1e-9
    }

    /// Fire one shot along `aim`. Returns the zone hit (None = miss, ignored or cooldown).
    pub fn shoot(&mut self, aim: Ray) -> Option<HitZone> {
        if self.is_finished() || !self.can_fire() {
            return None;
        }
        self.last_shot = self.elapsed;
        self.stats.shots += 1;
        if let Some(t) = self.react_from.take() {
            self.stats.reaction.push(self.elapsed - t);
        }
        let speed = self.player.horizontal_speed();
        let mut ray = aim;
        let mut still = true;
        if let Some(mp) = self.profile.moving_penalty
            && speed > mp.still_speed
        {
            still = false;
            self.stats.moving_shots += 1;
            let (y, p) = look_angles(ray.dir);
            let ang = self.rng.random_range(0.0..std::f64::consts::TAU);
            let r = mp.spread_deg.to_radians() * self.rng.random_range(0.0_f64..1.0).sqrt();
            ray.dir = dir_from_angles(y + r * ang.cos(), p + r * ang.sin());
        }
        let (i, zone) = self.raycast(&ray)?;
        self.stats.hits += 1;
        if zone == HitZone::Head {
            self.stats.head_hits += 1;
        }
        self.bots[i].flash = 0.15;
        self.bots[i].shot_at = true;
        let pts = if zone == HitZone::Head { 2.0 } else { 1.0 };
        match self.kind {
            DrillKind::CounterStrafeClick => {
                // Only a stopped shot after moving scores and kills.
                if !(still && self.moved_since_spawn) {
                    return Some(zone);
                }
                if let Some(t) = self.still_since {
                    self.stats.stop_to_shot.push(self.elapsed - t);
                }
                self.stats.points += pts;
                self.remove_bot(i, 0.4);
            }
            DrillKind::StrafeTrack => {}
        }
        Some(zone)
    }

    pub fn metrics(&self) -> DrillMetrics {
        let s = &self.stats;
        let click = self.kind.style() == Style::Click;
        let ms = |v: &[f64]| mean(v).map(|x| x * 1000.0);
        let per_min = s.points * 60.0 / self.elapsed.max(1.0);
        let tot = pct(s.on_target, s.track_time);
        let score = match self.kind {
            DrillKind::CounterStrafeClick => per_min,
            DrillKind::StrafeTrack => tot.unwrap_or(0.0),
        };
        DrillMetrics {
            level: self.level,
            score,
            shots: s.shots,
            hits: s.hits,
            reaction_ms: ms(&s.reaction),
            accuracy: if click {
                pct(f64::from(s.hits), f64::from(s.shots))
            } else {
                None
            },
            head_pct: if click {
                pct(f64::from(s.head_hits), f64::from(s.hits))
            } else {
                None
            },
            time_on_target_pct: if click { None } else { tot },
            overshoot_pct: if click {
                pct(f64::from(s.overshoots), f64::from(s.overshoot_engagements))
            } else {
                None
            },
            moving_shots: self.is_valorant().then_some(s.moving_shots),
            first_shot_head_pct: None,
            stop_to_shot_ms: (self.kind == DrillKind::CounterStrafeClick)
                .then(|| ms(&s.stop_to_shot))
                .flatten(),
            preaim_error_deg: None,
            reacquire_ms: None,
        }
    }

    /// Ideal play for smoke runs/tests: aim point, keys, fire.
    pub fn autopilot(&self) -> AutoAction {
        let eye = self.eye();
        let target = self.bots.first();
        let aim_point = target.map(|b| match self.kind.style() {
            Style::Click => self.head(b),
            Style::Track => self.body_center(b),
        });
        let dir = aim_point.map_or(self.last_aim.dir, |p| p - eye);
        let mut input = DrillInput {
            forward: false,
            back: false,
            left: false,
            right: false,
            jump: false,
            fire: self.kind.style() == Style::Track,
            aim: Ray::new(eye, dir),
        };
        let still = self
            .profile
            .moving_penalty
            .is_none_or(|mp| self.player.horizontal_speed() <= mp.still_speed);
        if self.kind == DrillKind::CounterStrafeClick && target.is_some() {
            if !self.moved_since_spawn {
                let v = self.player.vel.x;
                input.right = if v.abs() > 0.01 {
                    v > 0.0
                } else {
                    self.player.pos.x <= 0.0
                };
                input.left = !input.right;
            } else if !still {
                // Counter-strafe: press against current velocity.
                input.left = self.player.vel.x > 0.0;
                input.right = !input.left;
            }
        }
        let ready = target.is_some_and(|b| {
            b.visible_since
                .is_some_and(|t| self.elapsed - t >= AUTOPILOT_REACTION)
        });
        let shoot = ready
            && self.can_fire()
            && still
            && (self.kind != DrillKind::CounterStrafeClick || self.moved_since_spawn);
        AutoAction { input, shoot }
    }

    fn rebuild_targets(&mut self) {
        let h = self.hitbox;
        self.targets.clear();
        for b in &self.bots {
            self.targets.push(TargetState {
                id: b.id,
                collider: Collider::Sphere {
                    center: b.mover.pos + DVec3::Y * (h.body_height * 0.5),
                    radius: h.body_radius,
                },
                archetype: BotArchetype::Pill {
                    radius: h.body_radius,
                    height: h.body_height,
                },
                hit_flash_secs: b.flash,
                hp: b.hp,
                max_hp: b.hp.max(1),
                ..TargetState::default()
            });
            self.targets.push(TargetState {
                id: b.id + 1,
                collider: Collider::Sphere {
                    center: b.mover.pos + DVec3::Y * h.head_y,
                    radius: h.head_radius,
                },
                archetype: BotArchetype::Sphere,
                hit_flash_secs: b.flash,
                ..TargetState::default()
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(kind: DrillKind) -> GameProfile {
        GameProfile::default_for(kind.game())
    }

    fn run_autopilot(kind: DrillKind, level: u8, seed: u64) -> DrillMetrics {
        let mut d = Drill::new(kind, profile(kind), level, seed, 30.0);
        let dt = 1.0 / 120.0;
        while !d.is_finished() {
            let a = d.autopilot();
            d.tick(dt, &a.input);
            if a.shoot {
                d.shoot(a.input.aim);
            }
        }
        d.metrics()
    }

    fn sane(m: &DrillMetrics) {
        for v in [
            m.accuracy,
            m.head_pct,
            m.time_on_target_pct,
            m.overshoot_pct,
        ]
        .into_iter()
        .flatten()
        {
            assert!((0.0..=100.0).contains(&v), "pct out of range: {m:?}");
        }
        if let Some(r) = m.reaction_ms {
            assert!((0.0..2000.0).contains(&r), "reaction {m:?}");
        }
        assert!(m.score.is_finite() && m.score > 0.0, "score {m:?}");
    }

    #[test]
    fn every_drill_playable_by_autopilot() {
        for kind in DrillKind::ALL {
            for level in [1, MAX_LEVEL] {
                let m = run_autopilot(kind, level, 7);
                sane(&m);
                assert!(
                    m.score >= kind.target_score() * 0.5,
                    "{} L{level} score {} target {}: {m:?}",
                    kind.slug(),
                    m.score,
                    kind.target_score()
                );
            }
        }
    }

    #[test]
    fn kind_tables_consistent() {
        for g in Game::ALL {
            assert!(DrillKind::for_game(g).count() > 0);
        }
        for k in DrillKind::ALL {
            assert_eq!(DrillKind::from_slug(k.slug()), Some(k));
            assert!(k.knob_value(1).is_finite() && k.knob_value(MAX_LEVEL).is_finite());
            assert!(!k.name().is_empty() && !k.purpose().is_empty() && !k.knob().is_empty());
        }
    }

    #[test]
    fn box_mesh_faces_point_outward() {
        let m = box_mesh(DVec3::new(-1.0, 0.0, -3.0), DVec3::new(1.0, 2.0, -2.0));
        assert_eq!(m.indices.len(), 36);
        for tri in m.indices.chunks(3) {
            let p = |i: u32| DVec3::from(m.vertices[i as usize].map(f64::from));
            let n = (p(tri[1]) - p(tri[0])).cross(p(tri[2]) - p(tri[0]));
            let nn = DVec3::from(m.normals[tri[0] as usize].map(f64::from));
            assert!(n.dot(nn) > 0.0);
        }
    }

    fn still_drill() -> Drill {
        Drill::new(
            DrillKind::CounterStrafeClick,
            profile(DrillKind::CounterStrafeClick),
            1,
            3,
            60.0,
        )
    }

    fn input(aim: Ray, right: bool) -> DrillInput {
        DrillInput {
            forward: false,
            back: false,
            left: false,
            right,
            jump: false,
            fire: false,
            aim,
        }
    }

    #[test]
    fn moving_shot_penalized_still_shot_not() {
        // Moving: shots counted as moving shots and never score.
        let mut d = still_drill();
        let mut scored_moving = 0.0;
        for _ in 0..600 {
            let a = d.autopilot();
            d.tick(1.0 / 120.0, &input(a.input.aim, true));
            if d.player_speed() > 2.0 {
                let before = d.stats.points;
                d.shoot(a.input.aim);
                scored_moving += d.stats.points - before;
            }
        }
        assert!(d.stats.moving_shots > 0);
        assert_eq!(scored_moving, 0.0);
        // Still and never moved: no moving shots, hits but no points (must move first).
        let mut d = still_drill();
        for _ in 0..600 {
            let a = d.autopilot();
            d.tick(1.0 / 120.0, &input(a.input.aim, false));
            d.shoot(a.input.aim);
        }
        let m = d.metrics();
        assert_eq!(m.moving_shots, Some(0));
        assert!(m.hits > 0);
        assert_eq!(m.score, 0.0);
    }

    #[test]
    fn counter_strafe_records_stop_to_shot() {
        let m = run_autopilot(DrillKind::CounterStrafeClick, 1, 11);
        let s = m.stop_to_shot_ms.expect("stop-to-shot recorded");
        assert!((0.0..1000.0).contains(&s), "{m:?}");
        assert_eq!(m.moving_shots, Some(0));
    }

    #[test]
    fn strafe_track_bot_moves_and_tracking_scores() {
        let m = run_autopilot(DrillKind::StrafeTrack, 5, 2);
        assert!(m.time_on_target_pct.unwrap() > 80.0, "{m:?}");
        assert!(m.accuracy.is_none() && m.moving_shots.is_none());
        // Not holding fire scores nothing.
        let k = DrillKind::StrafeTrack;
        let mut d = Drill::new(k, profile(k), 1, 2, 10.0);
        let mut xs = Vec::new();
        while !d.is_finished() {
            let mut a = d.autopilot();
            a.input.fire = false;
            d.tick(1.0 / 60.0, &a.input);
            if let Some(t) = d.targets().first() {
                xs.push(t.center().x);
            }
        }
        assert_eq!(d.metrics().score, 0.0);
        let (lo, hi) = xs
            .iter()
            .fold((f64::MAX, f64::MIN), |(a, b), &x| (a.min(x), b.max(x)));
        assert!(hi - lo > 2.0, "bot strafes");
    }
}
#[cfg(test)]
mod dbg_tests {
    use super::*;
    #[test]
    #[ignore]
    fn dbg_print_all() {
        for k in DrillKind::ALL {
            for level in [1, MAX_LEVEL] {
                let mut d = Drill::new(k, GameProfile::default_for(k.game()), level, 7, 60.0);
                while !d.is_finished() {
                    let a = d.autopilot();
                    d.tick(1.0 / 120.0, &a.input);
                    if a.shoot {
                        d.shoot(a.input.aim);
                    }
                }
                eprintln!("{} L{level}: {:?}", k.slug(), d.metrics());
            }
        }
    }
}
