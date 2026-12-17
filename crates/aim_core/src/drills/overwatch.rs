//! Overwatch hitscan drills (plan modes 1-7): zero-inertia archetype bots with their
//! abilities, hitscan weapon fire models, corner / pillar cover-dance, high-ground
//! head-glitch peeks and a multi-target brawl.
//!
//! Every plan number (speeds, hitboxes, ranges, ledge heights, weapons, peek timings)
//! comes from `OwParams` in the profile data: unverified placeholders. Code holds only
//! arena layout and knob scaling.

use super::*;
use crate::peek::Sightline;
use crate::profile::{
    Ability, FireMode, HitscanWeapon, MoveArchetype, MovementParams, OwParams, PeekStyle,
};

const WALL_H: f64 = 3.0;
const PILLAR_HALF: f64 = 0.7;
const ORBIT_R: f64 = 1.8;
/// A reversal not followed within this window is dropped (not averaged).
const REVERSAL_WINDOW: f64 = 0.6;
/// Target angular speeds above this are teleports (blink), not trackable motion.
const TELEPORT_RATE_DEG: f64 = 1500.0;
const RESPAWN_GAP: f64 = 0.8;
const WALK: f64 = 3.0;
/// Lateral distance from home before a strafing bot turns back (m).
const STRAFE_SPAN: f64 = 3.5;
/// Charge weapons always deal at least this fraction of full damage.
const MIN_CHARGE: f64 = 0.25;
/// Angular velocities are low-passed over this time constant (s) before comparing, so
/// frame / simulation-step aliasing doesn't read as jerky aim.
const RATE_SMOOTHING: f64 = 0.02;
/// Smoothness skips this long after a reversal: that window is reversal reaction.
const REVERSAL_SETTLE: f64 = 0.15;
/// Blinks land within this yaw of straight ahead (rad), so the bot stays on screen.
const BLINK_MAX_YAW: f64 = 0.6;

/// Per-drill Overwatch state: data, chosen weapon and the arena built for this run.
#[derive(Debug, Clone)]
pub(super) struct OwState {
    pub p: OwParams,
    pub weapon: Option<HitscanWeapon>,
    /// Back corner of the peek wall (the open side is +x, lanes head toward -x).
    pub corner: Option<DVec3>,
    pub pillar: Option<DVec3>,
    /// (height, lip z, depth) of the high-ground platform.
    pub ledge: Option<(f64, f64, f64)>,
    pub charge: f64,
    /// (due time, slot) bots waiting to respawn.
    pub respawns: Vec<(f64, usize)>,
    pub prev_aim: Option<DVec2>,
    /// Low-passed crosshair angular velocity (rad/s).
    pub aim_rate: Option<DVec2>,
    pub spawned: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum Role {
    #[default]
    Strafe,
    Corner,
    Orbit,
    Ledge,
}

/// Corner / ledge peek lane: hide at `s_hide`, swing to `s_out`, hold, back.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Lane {
    pub origin: DVec3,
    pub dir: DVec3,
    pub s: f64,
    pub s_out: f64,
    pub s_hide: f64,
    pub hold: f64,
    pub speed: f64,
    pub jump: bool,
    pub crouch: bool,
    /// Ledge: walk on past the lip and drop to the ground.
    pub drop: bool,
}

#[derive(Debug, Clone, Default)]
pub(super) struct OwBot {
    pub arch: usize,
    pub slot: usize,
    pub role: Role,
    /// Uses its archetype ability (blink, air jumps, slide).
    pub abilities: bool,
    pub hp: f64,
    pub max_hp: f64,
    /// Strafe / orbit direction sign.
    pub dir: f64,
    /// Last reversal time, and the world direction it reversed to.
    pub rev: Option<f64>,
    pub rev_dir: DVec3,
    /// Time of the last reversal (kept after `rev` is answered).
    pub rev_at: f64,
    pub blink_t: f64,
    pub air_jumps: u8,
    pub slide_left: f64,
    pub head_override: Option<f64>,
    pub theta: f64,
    pub burst_left: f64,
    pub lane: Lane,
    pub phase: u8,
    pub exposed: bool,
    pub exp_hit: bool,
    pub exp_first: bool,
    pub exp_t: Option<f64>,
    /// Target view angles and the simulated time they were taken at.
    pub prev_ang: Option<(DVec2, f64)>,
    /// Low-passed target angular velocity (rad/s).
    pub ang_rate: Option<DVec2>,
}

fn rand_in(rng: &mut SmallRng, r: [f64; 2]) -> f64 {
    if r[1] > r[0] {
        rng.random_range(r[0]..=r[1])
    } else {
        r[0]
    }
}

/// Horizontal axis across the player's view of `home` (strafe direction).
fn lat_axis(home: DVec3, eye: DVec3) -> DVec3 {
    let v = flat(home - eye).perp().normalize_or(DVec2::X);
    DVec3::new(v.x, 0.0, v.y)
}

/// Archetype names each drill draws from, in rotation.
fn roster(kind: DrillKind) -> &'static [&'static str] {
    match kind {
        DrillKind::ReactiveStrafe => &["slender", "flanker"],
        DrillKind::AerialTrack => &["flyer", "agile", "speedster"],
        DrillKind::BlinkReacquire => &["flanker"],
        DrillKind::TargetSwitch => &["flyer", "slender", "slider", "agile"],
        DrillKind::CoverDance => &["slider", "slender"],
        DrillKind::HighGround => &["agile", "slender"],
        DrillKind::ScopedDuel => &["slender", "agile"],
        _ => &[],
    }
}

impl DrillKind {
    /// Overwatch hitscan drills built on `OwParams` (plan modes 1-7).
    pub(super) fn is_ow(self) -> bool {
        use DrillKind::*;
        matches!(
            self,
            ReactiveStrafe
                | AerialTrack
                | BlinkReacquire
                | TargetSwitch
                | CoverDance
                | HighGround
                | ScopedDuel
        )
    }

    /// Overwatch drills scored on exposures punished.
    pub(super) fn is_ow_peek(self) -> bool {
        matches!(
            self,
            DrillKind::CoverDance | DrillKind::HighGround | DrillKind::ScopedDuel
        )
    }
}

impl Drill {
    /// Overwatch data and the weapon for this drill (profile choice, else drill default).
    pub(super) fn init_ow(&mut self) {
        if !self.kind.is_ow() {
            return;
        }
        let Some(p) = self.profile.ow_params() else {
            return;
        };
        let weapon = self
            .profile
            .weapon
            .as_deref()
            .and_then(|w| p.weapon(w))
            .or_else(|| {
                p.drill_weapons
                    .get(self.kind.slug())
                    .and_then(|w| p.weapon(w))
            })
            .or(p.weapons.first())
            .cloned();
        self.ow = Some(OwState {
            p,
            weapon,
            corner: None,
            pillar: None,
            ledge: None,
            charge: 0.0,
            respawns: Vec::new(),
            prev_aim: None,
            aim_rate: None,
            spawned: 0,
        });
    }

    /// Scoped FOV of the drill's weapon (the app uses it for aim-down-sights).
    pub fn scope_fov(&self) -> Option<f64> {
        self.ow_weapon().and_then(|w| w.zoom_fov)
    }

    /// Label of the hitscan weapon in use (Overwatch hitscan drills only).
    pub fn weapon_label(&self) -> Option<&str> {
        self.ow_weapon().map(|w| w.label.as_str())
    }

    /// Weapon charge 0..=1 (charge weapons only).
    pub fn weapon_charge(&self) -> Option<f64> {
        let o = self.ow.as_ref()?;
        (o.weapon.as_ref()?.fire == FireMode::Charge).then_some(o.charge)
    }

    pub(super) fn ow_weapon(&self) -> Option<&HitscanWeapon> {
        self.ow.as_ref().and_then(|o| o.weapon.as_ref())
    }

    fn arch(&self, o: &OwBot) -> Option<&MoveArchetype> {
        self.ow.as_ref()?.p.archetypes.get(o.arch)
    }

    /// The bot's own hitbox: its archetype's (slide lowers the head), else the profile's,
    /// scaled by any runtime `target_size_scale`.
    pub(super) fn hb(&self, b: &Bot) -> Hitbox {
        let mut h = match b.ow.as_ref().and_then(|o| self.arch(o).map(|a| (o, a))) {
            Some((o, a)) => {
                let mut h = a.hitbox;
                if let Some(y) = o.head_override {
                    h.body_height *= y / h.head_y;
                    h.head_y = y;
                }
                h
            }
            None => self.hitbox,
        };
        let scale = self.custom.sanitized_target_size_scale();
        if (scale - 1.0).abs() > 1e-9 {
            h.head_radius *= scale;
            h.body_radius *= scale;
        }
        h
    }

    pub(super) fn build_ow_cover(&mut self) {
        let Some(st) = &self.ow else {
            return;
        };
        let (mid, long, ledge) = (st.p.mid_range, st.p.long_range, st.p.ledge_height);
        let wall = |x0: f64, x1: f64, y1: f64, z0: f64, z1: f64| {
            (DVec3::new(x0, 0.0, z0), DVec3::new(x1, y1, z1))
        };
        let (mut corner, mut pillar, mut ledge_out) = (None, None, None);
        match self.kind {
            DrillKind::CoverDance | DrillKind::ScopedDuel => {
                let range = if self.kind == DrillKind::ScopedDuel {
                    long
                } else {
                    [mid[0], (mid[0] + 8.0).min(mid[1])]
                };
                let z = -rand_in(&mut self.rng, range);
                self.cover.push(wall(0.8, 8.0, WALL_H, z - 0.3, z));
                corner = Some(DVec3::new(0.8, 0.0, z - 0.3));
                if self.kind == DrillKind::CoverDance {
                    let c = DVec3::new(-4.5, 0.0, z - 1.0);
                    self.cover.push(wall(
                        c.x - PILLAR_HALF,
                        c.x + PILLAR_HALF,
                        WALL_H,
                        c.z - PILLAR_HALF,
                        c.z + PILLAR_HALF,
                    ));
                    pillar = Some(c);
                }
            }
            DrillKind::HighGround => {
                let h = rand_in(&mut self.rng, ledge);
                let d = rand_in(&mut self.rng, [mid[0], (mid[0] + 5.0).min(mid[1])]);
                let k = ((h - EYE_HEIGHT) / d).max(0.05);
                let depth = (2.2 / k + 1.5).min(40.0);
                self.cover.push(wall(-8.0, 8.0, h, -d - depth, -d));
                ledge_out = Some((h, -d, depth));
            }
            _ => {}
        }
        if let Some(st) = &mut self.ow {
            st.corner = corner;
            st.pillar = pillar;
            st.ledge = ledge_out;
        }
    }

    /// Bots alive at once.
    pub(super) fn slots(&self) -> usize {
        let Some(st) = &self.ow else {
            return 0;
        };
        match self.kind {
            DrillKind::TargetSwitch => {
                let [lo, hi] = st.p.brawl_bots;
                (self.kind.knob_value(self.level).round() as usize)
                    .clamp(usize::from(lo.max(1)), usize::from(hi.max(lo).max(1)))
            }
            DrillKind::CoverDance | DrillKind::HighGround => 2,
            _ => 1,
        }
    }

    /// Fills every empty slot whose respawn is due.
    pub(super) fn spawn_ow(&mut self) {
        let now = self.elapsed;
        for slot in 0..self.slots() {
            let present = self
                .bots
                .iter()
                .any(|b| b.ow.as_ref().is_some_and(|o| o.slot == slot));
            let waiting = self
                .ow
                .as_ref()
                .is_some_and(|st| st.respawns.iter().any(|&(t, s)| s == slot && t > now));
            if !present && !waiting {
                self.spawn_slot(slot);
            }
        }
        if let Some(st) = &mut self.ow {
            st.respawns.retain(|&(t, _)| t > now);
        }
    }

    fn spawn_slot(&mut self, slot: usize) {
        let Some(st) = &self.ow else {
            return;
        };
        let names = roster(self.kind);
        let n = st.spawned;
        let pick = |name: &str| st.p.archetype(name).unwrap_or(0);
        let name = match self.kind {
            DrillKind::TargetSwitch => names[(slot + n) % names.len()],
            DrillKind::CoverDance | DrillKind::HighGround => names[slot % names.len()],
            _ => names[n % names.len()],
        };
        let arch = pick(name);
        let Some(a) = st.p.archetypes.get(arch).cloned() else {
            return;
        };
        let (close, mid, hp_range) = (st.p.close_range, st.p.mid_range, st.p.bot_hp);
        let (corner, pillar, ledge) = (st.corner, st.pillar, st.ledge);
        let kind = self.kind;
        let rng = &mut self.rng;
        let yaw = rng.random_range(-15.0..15.0);
        let mut o = OwBot {
            arch,
            slot,
            dir: if rng.random_bool(0.5) { 1.0 } else { -1.0 },
            hp: f64::INFINITY,
            max_hp: f64::INFINITY,
            ..OwBot::default()
        };
        let (feet, life) = match kind {
            DrillKind::ReactiveStrafe => (ground_at(yaw, rand_in(rng, [close[0], mid[0]])), 8.0),
            DrillKind::AerialTrack => {
                o.abilities = true;
                (
                    ground_at(yaw, rand_in(rng, [mid[0] * 0.7, mid[0] + 5.0])),
                    10.0,
                )
            }
            DrillKind::BlinkReacquire => {
                o.abilities = true;
                (ground_at(yaw, rand_in(rng, close)), f64::INFINITY)
            }
            DrillKind::TargetSwitch => {
                o.abilities = true;
                let y = -35.0 + 70.0 * (slot as f64 + 0.5) / 4.0;
                let d = rand_in(rng, [close[1] - 4.0, mid[0] + 5.0]);
                (ground_at(y, d), f64::INFINITY)
            }
            DrillKind::CoverDance | DrillKind::ScopedDuel if slot == 0 => {
                o.role = Role::Corner;
                let c = corner.unwrap_or(DVec3::new(0.8, 0.0, -20.0));
                o.lane.origin = DVec3::new(c.x + 3.0, 0.0, c.z - rng.random_range(1.5..3.0));
                o.lane.dir = DVec3::NEG_X;
                (o.lane.origin, f64::INFINITY)
            }
            DrillKind::CoverDance => {
                o.role = Role::Orbit;
                let c = pillar.unwrap_or(DVec3::new(-4.5, 0.0, -20.0));
                o.theta = std::f64::consts::FRAC_PI_2;
                (c + DVec3::new(0.0, 0.0, -ORBIT_R), f64::INFINITY)
            }
            DrillKind::HighGround => {
                o.role = Role::Ledge;
                let (h, lip, _) = ledge.unwrap_or((4.0, -15.0, 16.0));
                let x = if slot == 0 { -3.0 } else { 3.0 } + rng.random_range(-1.0..1.0);
                o.lane.origin = DVec3::new(x, h, lip - 0.5);
                o.lane.dir = DVec3::Z;
                (o.lane.origin, f64::INFINITY)
            }
            _ => (ground_at(yaw, 12.0), f64::INFINITY),
        };
        if matches!(
            kind,
            DrillKind::TargetSwitch
                | DrillKind::CoverDance
                | DrillKind::HighGround
                | DrillKind::ScopedDuel
        ) {
            o.hp = rand_in(rng, hp_range);
            o.max_hp = o.hp;
        }
        o.blink_t = match a.ability {
            Ability::Blink { every, .. } => rand_in(rng, every),
            _ => 0.0,
        };
        let timer = rand_in(rng, a.strafe);
        let mut b = self.new_bot(feet, life);
        b.timer = timer;
        b.ow = Some(o);
        self.bots.push(b);
        let i = self.bots.len() - 1;
        self.plan_lane(i);
        if let Some(st) = &mut self.ow {
            st.spawned += 1;
        }
    }

    /// New peek for a corner or ledge bot: style, exposure, hold (scaled by the knob).
    pub(super) fn plan_lane(&mut self, i: usize) {
        let Some(st) = &self.ow else {
            return;
        };
        let Some(o) = self.bots[i].ow.as_ref() else {
            return;
        };
        let Some(a) = st.p.archetypes.get(o.arch) else {
            return;
        };
        let knob = self.kind.knob_value(self.level);
        let hb = a.hitbox;
        let eye = self.eye();
        let mut lane = o.lane;
        match o.role {
            Role::Corner => {
                let Some(c) = st.corner else {
                    return;
                };
                // A scoped duel is a long-range jiggle fight: no wide swings.
                let styles: Vec<&PeekStyle> =
                    st.p.peeks
                        .iter()
                        .filter(|s| self.kind != DrillKind::ScopedDuel || s.exposure[1] <= 1.0)
                        .collect();
                if styles.is_empty() {
                    return;
                }
                let s = styles[self.rng.random_range(0..styles.len())].clone();
                let Some(line) =
                    Sightline::new(flat(eye), flat(c), flat(lane.origin), flat(lane.dir))
                else {
                    return;
                };
                let width = rand_in(&mut self.rng, s.exposure);
                lane.s_hide = line.s_for_width(-0.15, hb.body_radius).min(0.0);
                lane.s_out = line
                    .s_for_width(width, hb.body_radius)
                    .max(lane.s_hide + 0.05);
                lane.hold = rand_in(&mut self.rng, s.hold) * knob;
                lane.speed = s.speed;
                lane.jump = s.name == "jump_peek";
                lane.crouch = s.crouch && hb.crouch_head_y.is_some();
                lane.drop = false;
            }
            Role::Ledge => {
                let Some((h, lip, depth)) = st.ledge else {
                    return;
                };
                // Height above the platform that shows over the lip at setback `d` from
                // it: y > k * d, with k = (h - eye) / distance to the lip.
                let k = ((h - eye.y) / (lip - eye.z).abs().max(1.0)).max(0.05);
                let top = hb.head_y + hb.head_radius;
                let d_hide = ((top + 0.1) / k).min(depth - 0.3);
                let d_glitch = (hb.body_height * 0.75 / k).clamp(0.3, (d_hide - 0.2).max(0.3));
                lane.origin.z = lip - d_hide;
                lane.dir = DVec3::Z;
                lane.s_hide = 0.0;
                lane.drop = self.rng.random_bool(0.35);
                lane.s_out = if lane.drop {
                    d_hide + 1.2
                } else {
                    d_hide - d_glitch
                };
                lane.hold = self.rng.random_range(0.5..1.0) * knob;
                lane.speed = if lane.drop { a.speed } else { WALK };
                lane.jump = false;
                lane.crouch = false;
            }
            _ => return,
        }
        lane.s = lane.s_hide;
        let wait = self.rng.random_range(0.4..1.2);
        let b = &mut self.bots[i];
        if let Some(o) = &mut b.ow {
            o.lane = lane;
            o.phase = 0;
        }
        b.timer = wait;
        b.mover.pos = lane.origin + lane.dir * lane.s_hide;
        b.mover.floor = lane.origin.y;
        b.mover.grounded = true;
        b.mover.vel = DVec3::ZERO;
        b.crouch = false;
    }

    pub(super) fn update_ow(&mut self, dt: f64) {
        let due = self
            .ow
            .as_ref()
            .is_some_and(|st| st.respawns.iter().any(|&(t, _)| t <= self.elapsed));
        if due {
            self.spawn_ow();
        }
        let knob = self.kind.knob_value(self.level);
        let eye = self.eye();
        let elapsed = self.elapsed;
        let kind = self.kind;
        let base = self.profile.movement;
        let mut replan = Vec::new();
        let mut gone = Vec::new();
        let Drill { rng, ow, bots, .. } = self;
        let Some(st) = ow.as_ref() else {
            return;
        };
        for (i, b) in bots.iter_mut().enumerate() {
            let Some(o) = &b.ow else {
                continue;
            };
            let Some(a) = st.p.archetypes.get(o.arch) else {
                continue;
            };
            let role = o.role;
            b.timer -= dt;
            let mut params = MovementParams {
                run_speed: a.speed,
                accel: st.p.bot_accel,
                stop_time: (a.speed / st.p.bot_accel).max(1e-3),
                decay: None,
                ..base
            };
            match role {
                Role::Strafe => {
                    let speed_scale = (if kind == DrillKind::AerialTrack {
                        knob
                    } else {
                        1.0
                    }) * self.custom.sanitized_strafe_speed_scale();
                    params.run_speed *= speed_scale;
                    match a.ability {
                        Ability::Flight {
                            speed,
                            height,
                            burst,
                        } => fly(
                            b,
                            rng,
                            dt,
                            eye,
                            elapsed,
                            [speed[0] * speed_scale, speed[1] * speed_scale],
                            height,
                            burst,
                        ),
                        Ability::WallRide { speed, rise } => {
                            wall_ride(b, dt, eye, elapsed, speed * speed_scale, rise);
                        }
                        _ => {
                            let leg = if kind == DrillKind::ReactiveStrafe {
                                knob
                            } else {
                                1.0
                            };
                            let blink = if kind == DrillKind::BlinkReacquire {
                                knob
                            } else {
                                1.0
                            };
                            let ring = if kind == DrillKind::BlinkReacquire {
                                st.p.close_range
                            } else {
                                [st.p.close_range[0], st.p.long_range[1]]
                            };
                            let tune = Strafe { leg, blink, ring };
                            ground_strafe(b, rng, dt, eye, elapsed, a, params, tune);
                        }
                    }
                }
                Role::Corner | Role::Ledge => {
                    if lane_step(b, dt, &params) {
                        if b.ow.as_ref().is_some_and(|o| o.lane.drop) {
                            gone.push(i);
                        } else {
                            replan.push(i);
                        }
                    }
                }
                Role::Orbit => orbit(b, rng, st.pillar, dt, a.speed),
            }
        }
        for i in replan {
            self.plan_lane(i);
        }
        for i in gone.into_iter().rev() {
            self.kill_ow(i, 0.5, false);
        }
    }

    /// Removes bot `i` (killed or done) and queues its slot to respawn after `gap`.
    pub(super) fn kill_ow(&mut self, i: usize, gap: f64, killed: bool) {
        let slot = self.bots[i].ow.as_ref().map_or(0, |o| o.slot);
        if let Some(o) = self.bots[i].ow.as_mut()
            && o.exposed
        {
            o.exposed = false;
            self.stats.exposures_hit += u32::from(o.exp_hit || killed);
        }
        if let Some(st) = &mut self.ow {
            st.respawns.push((self.elapsed + gap, slot));
        }
        self.remove_bot(i, gap);
    }

    /// Auto fire while held; charge builds while the crosshair is on a bot.
    pub(super) fn fire_held(&mut self, dt: f64, input: &DrillInput) {
        let Some(w) = self.ow_weapon() else {
            return;
        };
        match w.fire {
            FireMode::Auto if input.fire => {
                for _ in 0..8 {
                    if !self.can_fire() {
                        break;
                    }
                    self.shoot_ow(input.aim);
                }
            }
            FireMode::Charge => {
                let full = w.charge_time.unwrap_or(1.0).max(1e-3);
                let on = self.raycast(&input.aim).is_some();
                if let Some(st) = &mut self.ow
                    && on
                {
                    st.charge = (st.charge + dt / full).min(1.0);
                }
            }
            _ => {}
        }
    }

    /// One hitscan shot from the drill's weapon (cooldown already checked).
    pub(super) fn shoot_ow(&mut self, aim: Ray) -> Option<HitZone> {
        let w = self.ow_weapon()?.clone();
        let interval = 1.0 / w.rate.max(1e-3);
        // Auto fire keeps its cadence across frames instead of drifting to frame times.
        self.last_shot =
            if w.fire == FireMode::Auto && self.elapsed - self.last_shot < 2.0 * interval {
                self.last_shot + interval
            } else {
                self.elapsed
            };
        self.stats.shots += 1;
        if let Some(t) = self.react_from.take() {
            self.stats.reaction.push(self.elapsed - t);
        }
        let mut ray = aim;
        if w.spread_deg > 0.0 {
            let (y, p) = look_angles(ray.dir);
            let ang = self.rng.random_range(0.0..std::f64::consts::TAU);
            let r = w.spread_deg.to_radians() * self.rng.random_range(0.0_f64..1.0).sqrt();
            ray.dir = dir_from_angles(y + r * ang.cos(), p + r * ang.sin());
        }
        let factor = match (w.fire, &mut self.ow) {
            (FireMode::Charge, Some(st)) => std::mem::take(&mut st.charge).max(MIN_CHARGE),
            _ => 1.0,
        };
        // First shot fired during each live exposure: consume only for the hit bot (or nearest exposed on miss).
        let hit = self.raycast(&ray);
        let first_hit = if let Some((i, _)) = hit {
            self.bots[i]
                .ow
                .as_mut()
                .is_some_and(|o| o.exposed && std::mem::take(&mut o.exp_first))
        } else {
            let eye = self.eye();
            let mut best: Option<(usize, f64)> = None;
            for (k, b) in self.bots.iter().enumerate() {
                if b.ow.as_ref().is_some_and(|o| o.exposed && o.exp_first) {
                    let ang = ray.dir.angle_between(self.head(b) - eye);
                    if best.is_none_or(|(_, ba)| ang < ba) {
                        best = Some((k, ang));
                    }
                }
            }
            if let Some((k, _)) = best
                && let Some(o) = self.bots[k].ow.as_mut()
            {
                o.exp_first = false;
            }
            false
        };
        let (i, zone) = hit?;
        self.register_hit(i, zone);
        let head = zone == HitZone::Head;
        if head && first_hit {
            self.stats.first_heads += 1;
        }
        if matches!(
            self.kind,
            DrillKind::ReactiveStrafe | DrillKind::AerialTrack | DrillKind::BlinkReacquire
        ) {
            return Some(zone); // tracking bots never die; score is time on target
        }
        let dmg = w.damage * factor * if head { w.crit_mult } else { 1.0 };
        let now = self.elapsed;
        if self.kind == DrillKind::TargetSwitch
            && let Some(t) = self.stats.last_kill.take()
        {
            self.stats.switch_t.push(now - t);
        }
        let Some(o) = self.bots[i].ow.as_mut() else {
            return Some(zone);
        };
        o.exp_hit = true;
        o.hp -= dmg;
        if o.hp <= 0.0 {
            self.stats.kills += 1;
            self.stats.points += 1.0;
            self.stats.last_kill = Some(now);
            self.kill_ow(i, RESPAWN_GAP, true);
        }
        Some(zone)
    }

    /// Reversal reaction, tracking smoothness, exposures and pitch discipline.
    pub(super) fn observe_ow(&mut self, dt: f64, input: &DrillInput, on: Option<usize>) {
        if self.ow.is_none() || dt <= 0.0 {
            return;
        }
        let eye = self.eye();
        let (ay, ap) = look_angles(input.aim.dir);
        let aim = DVec2::new(ay, ap);
        let alpha = 1.0 - (-dt / RATE_SMOOTHING).exp();
        let lowpass =
            |old: Option<DVec2>, new: DVec2| Some(old.map_or(new, |o| o + (new - o) * alpha));
        let prev_aim = self.ow.as_ref().and_then(|s| s.prev_aim);
        let aim_rate = prev_aim.map(|p| DVec2::new(wrap_pi(aim.x - p.x), aim.y - p.y) / dt);
        // A flick onto a new or blinked target is reacquiring, not tracking: restart.
        let aim_f = match (aim_rate, self.ow.as_ref()) {
            (Some(r), Some(st)) if r.length().to_degrees() <= TELEPORT_RATE_DEG => {
                lowpass(st.aim_rate, r)
            }
            _ => None,
        };
        let tracking = self.kind.style() == Style::Track;
        let peeking = self.kind.is_ow_peek();
        let elapsed = self.elapsed;
        // With several bots (brawl) only the one under the crosshair is being tracked.
        let single = self.bots.len() == 1;
        let mut hid = false;
        for i in 0..self.bots.len() {
            let tracked = single || on == Some(i);
            let vis = self.visible(&self.bots[i]);
            let center = self.track_point(&self.bots[i]);
            let head = self.head(&self.bots[i]);
            let pos = self.bots[i].shown;
            let (cy, cp) = look_angles(center - eye);
            let ang = DVec2::new(cy, cp);
            let b = &mut self.bots[i];
            let Some(o) = b.ow.as_mut() else {
                continue;
            };
            // Over simulated time: a frame can hold one or two fixed steps.
            let t_rate = o.prev_ang.and_then(|(p, t)| {
                (elapsed > t).then(|| DVec2::new(wrap_pi(ang.x - p.x), ang.y - p.y) / (elapsed - t))
            });
            if o.prev_ang.is_none_or(|(_, t)| elapsed > t) {
                o.prev_ang = Some((ang, elapsed));
            }
            let teleport = t_rate.is_some_and(|r| r.length().to_degrees() > TELEPORT_RATE_DEG);
            o.ang_rate = match t_rate {
                Some(r) if !teleport => lowpass(o.ang_rate, r),
                Some(_) => None, // restart the filter after a blink
                None => o.ang_rate,
            };
            if tracking
                && tracked
                && vis
                && input.fire
                && elapsed - o.rev_at > REVERSAL_SETTLE
                && let (Some(ar), Some(tr)) = (aim_f, o.ang_rate)
            {
                let e = (ar - tr).length().to_degrees();
                self.stats.smooth_sq += e * e * dt;
                self.stats.smooth_t += dt;
            }
            if let Some(t0) = o.rev {
                if elapsed - t0 > REVERSAL_WINDOW || !vis || !tracked {
                    o.rev = None;
                } else if let Some(ar) = aim_rate {
                    // Yaw direction the target moves in after the reversal.
                    let (y0, _) = look_angles(pos - eye);
                    let (y1, _) = look_angles(pos + o.rev_dir * 0.05 - eye);
                    let want = wrap_pi(y1 - y0).signum();
                    let tr = t_rate.map_or(0.0, |r| r.x.abs());
                    if want != 0.0 && ar.x * want > 0.0 && ar.x.abs() >= 0.3 * tr {
                        self.stats.reversal.push(elapsed - t0);
                        o.rev = None;
                    }
                }
            }
            if !peeking {
                continue;
            }
            if vis && !o.exposed {
                o.exposed = true;
                o.exp_first = true;
                o.exp_hit = false;
                o.exp_t = Some(elapsed);
                self.stats.exposures += 1;
                if self.react_from.is_none() {
                    self.react_from = Some(elapsed);
                }
                if self.kind == DrillKind::ScopedDuel {
                    let err = input.aim.dir.angle_between(head - eye).to_degrees();
                    self.stats.preaim_err.push(err);
                }
            } else if !vis && o.exposed {
                o.exposed = false;
                o.exp_t = None;
                self.stats.exposures_hit += u32::from(o.exp_hit);
                o.exp_hit = false;
                b.visible_since = None;
                hid = true;
            }
            if vis
                && on == Some(i)
                && let Some(t) = o.exp_t.take()
            {
                self.stats.reacquire.push(elapsed - t);
            }
            if vis && self.kind == DrillKind::HighGround {
                let (_, hp) = look_angles(head - eye);
                self.stats.vert_err += (hp - ap).abs().to_degrees() * dt;
                self.stats.vis_time += dt;
            }
        }
        // The bot lives on behind cover: an exposure nobody shot at must not start the
        // next reaction time.
        if hid
            && !self
                .bots
                .iter()
                .any(|b| b.ow.as_ref().is_some_and(|o| o.exposed))
        {
            self.react_from = None;
        }
        if let Some(st) = &mut self.ow {
            st.prev_aim = Some(aim);
            st.aim_rate = aim_f;
        }
    }

    /// Autopilot target: a visible bot first (peek drills have bots behind cover).
    pub(super) fn ow_target(&self) -> Option<&Bot> {
        self.bots
            .iter()
            .find(|b| self.visible(b))
            .or(self.bots.first())
    }

    /// Standing body centre: inside the body crouched or not, so a crouch is no snap.
    pub(super) fn track_point(&self, b: &Bot) -> DVec3 {
        b.shown + DVec3::Y * (self.hb(b).body_height * 0.5)
    }

    /// Autopilot aim on a peeking bot: head if it shows, else the first body point that does.
    pub(super) fn ow_aim_point(&self, b: &Bot) -> DVec3 {
        let eye = self.eye();
        let h = self.hb(b);
        let (hy, bh) = hb_heights(h, b.shown_crouch);
        let side = flat(b.shown - eye).perp().normalize_or_zero();
        let side = DVec3::new(side.x, 0.0, side.y);
        let head = self.head(b);
        let at = |y: f64, off: f64| b.shown + DVec3::Y * y + side * off;
        [
            head,
            self.body_center(b),
            at(hy, h.head_radius * 0.85),
            at(hy, -h.head_radius * 0.85),
            at(bh * 0.6, h.body_radius * 0.85),
            at(bh * 0.6, -h.body_radius * 0.85),
        ]
        .into_iter()
        .find(|&p| !self.blocked(eye, p))
        .unwrap_or(head)
    }

    /// Hit points shown on the target bars (whole points; infinite = 1/1).
    pub(super) fn ow_hp(&self, b: &Bot) -> Option<(u32, u32)> {
        let o = b.ow.as_ref()?;
        if !o.max_hp.is_finite() {
            return None;
        }
        Some((o.hp.max(0.0).ceil() as u32, o.max_hp.ceil() as u32))
    }
}

#[derive(Debug, Clone, Copy)]
struct Strafe {
    /// Strafe leg duration scale.
    leg: f64,
    /// Blink interval scale.
    blink: f64,
    /// Blink landings stay this far from the player (m).
    ring: [f64; 2],
}

fn reverse(o: &mut OwBot, lat: DVec3, elapsed: f64) {
    o.dir = -o.dir;
    o.rev = Some(elapsed);
    o.rev_at = elapsed;
    o.rev_dir = lat * o.dir;
}

/// Zero-inertia AD strafing around `home`, with crouch spam, blinks, air jumps, slides.
#[allow(clippy::too_many_arguments)]
fn ground_strafe(
    b: &mut Bot,
    rng: &mut SmallRng,
    dt: f64,
    eye: DVec3,
    elapsed: f64,
    a: &MoveArchetype,
    mut params: MovementParams,
    tune: Strafe,
) {
    let lat = lat_axis(b.home, eye);
    let off = (b.mover.pos - b.home).dot(lat);
    let Some(o) = b.ow.as_mut() else {
        return;
    };
    let mut flipped = false;
    if b.timer <= 0.0 {
        b.timer = rand_in(rng, a.strafe) * tune.leg;
        flipped = true;
    }
    if off.abs() > STRAFE_SPAN && off * o.dir > 0.0 {
        flipped = true;
    }
    let mut jump = false;
    if flipped {
        reverse(o, lat, elapsed);
        b.crouch =
            a.hitbox.crouch_head_y.is_some() && rng.random_bool(a.crouch_share.clamp(0.0, 1.0));
        if o.abilities && b.mover.grounded {
            match a.ability {
                Ability::AirJumps { .. } => jump = rng.random_bool(0.5),
                Ability::Slide { time, .. } if rng.random_bool(0.3) => o.slide_left = time,
                _ => {}
            }
        }
    }
    if o.abilities {
        match a.ability {
            Ability::Blink { dist, every } => {
                o.blink_t -= dt;
                if o.blink_t <= 0.0 {
                    o.blink_t = rand_in(rng, every) * tune.blink;
                    let to_player = flat(eye - b.mover.pos).normalize_or(DVec2::Y);
                    let side = to_player.perp();
                    let step = match rng.random_range(0..3) {
                        0 => side,
                        1 => -side,
                        _ => to_player,
                    };
                    // Land inside the ring, in front of the player.
                    let rel = flat(b.mover.pos) + step * dist - flat(eye);
                    let r = rel
                        .length()
                        .clamp(tune.ring[0], tune.ring[1].max(tune.ring[0]));
                    let yaw = rel.x.atan2(-rel.y).clamp(-BLINK_MAX_YAW, BLINK_MAX_YAW);
                    let p = flat(eye) + DVec2::new(yaw.sin(), -yaw.cos()) * r;
                    b.mover.pos.x = p.x;
                    b.mover.pos.z = p.y;
                    b.home = DVec3::new(p.x, b.home.y, p.y);
                    b.dash_ended = true;
                }
            }
            Ability::AirJumps { count, speed } => {
                params.jump_speed = speed;
                if b.mover.grounded {
                    o.air_jumps = count;
                } else if o.air_jumps > 0
                    && b.mover.vel.y < 0.5
                    && rng.random_bool((dt * 3.0).min(1.0))
                {
                    o.air_jumps -= 1;
                    b.mover.vel.y = speed;
                    reverse(o, lat, elapsed);
                }
            }
            Ability::Slide { speed, head_y, .. } if o.slide_left > 0.0 => {
                o.slide_left -= dt;
                params.run_speed = speed;
                o.head_override = Some(head_y);
                if o.slide_left <= 0.0 {
                    o.head_override = None;
                    jump = true; // jump out of the slide
                }
            }
            _ => {}
        }
    }
    let wish = DVec2::new(lat.x, lat.z) * o.dir;
    b.mover.step(dt, wish, jump, &params);
}

/// Figure-8 flight in front of the player with short velocity bursts.
#[allow(clippy::too_many_arguments)]
fn fly(
    b: &mut Bot,
    rng: &mut SmallRng,
    dt: f64,
    eye: DVec3,
    elapsed: f64,
    speed: [f64; 2],
    height: f64,
    burst: f64,
) {
    let lat = lat_axis(b.home, eye);
    let fwd = DVec3::new(lat.z, 0.0, -lat.x);
    let Some(o) = b.ow.as_mut() else {
        return;
    };
    let (ax, ay, az) = (6.0, 1.5, 1.5);
    let mut v = 0.5 * (speed[0] + speed[1]);
    if o.burst_left > 0.0 {
        o.burst_left -= dt;
        v *= burst.max(1.0);
    } else if rng.random_bool((dt * 0.4).min(1.0)) {
        o.burst_left = 0.35;
    }
    let old = o.theta.cos();
    o.theta += v / ax * dt;
    let new = o.theta.cos();
    if old * new < 0.0 {
        o.rev = Some(elapsed);
        o.rev_at = elapsed;
        o.rev_dir = lat * new.signum();
    }
    let t = o.theta;
    let pos = b.home
        + DVec3::Y * (height + ay * (2.0 * t).sin())
        + lat * (ax * t.sin())
        + fwd * (az * (0.5 * t).sin());
    b.mover.vel = (pos - b.mover.pos) / dt;
    b.mover.pos = pos;
    b.mover.grounded = false;
}

/// Wall-ride arcs: fast lateral runs rising mid-span, reversing at the ends.
fn wall_ride(b: &mut Bot, dt: f64, eye: DVec3, elapsed: f64, speed: f64, rise: f64) {
    let lat = lat_axis(b.home, eye);
    let span = 7.0;
    let Some(o) = b.ow.as_mut() else {
        return;
    };
    let mut off = (b.mover.pos - b.home).dot(lat) + o.dir * speed * dt;
    if off.abs() >= span {
        off = off.clamp(-span, span);
        reverse(o, lat, elapsed);
    }
    let y = rise * (std::f64::consts::PI * off / span).sin().abs();
    let pos = b.home + lat * off + DVec3::Y * y;
    b.mover.vel = (pos - b.mover.pos) / dt;
    b.mover.pos = pos;
    b.mover.grounded = y < 0.05;
}

/// Weaves round the pillar, turning at random: in and out of sight.
fn orbit(b: &mut Bot, rng: &mut SmallRng, pillar: Option<DVec3>, dt: f64, speed: f64) {
    let (Some(c), Some(o)) = (pillar, b.ow.as_mut()) else {
        return;
    };
    if b.timer <= 0.0 {
        b.timer = rng.random_range(1.2..3.2);
        o.dir = -o.dir;
    }
    o.theta += o.dir * speed / ORBIT_R * dt;
    let pos = c + DVec3::new(ORBIT_R * o.theta.cos(), 0.0, -ORBIT_R * o.theta.sin());
    b.mover.vel = (pos - b.mover.pos) / dt;
    b.mover.pos = pos;
}

/// Corner / ledge lane step. Returns true when the run is over.
fn lane_step(b: &mut Bot, dt: f64, params: &MovementParams) -> bool {
    let Some(o) = b.ow.as_mut() else {
        return false;
    };
    let lane = &mut o.lane;
    let mut jump = false;
    let target = match o.phase {
        0 => {
            if b.timer <= 0.0 {
                o.phase = 1;
                jump = lane.jump;
            }
            lane.s_hide
        }
        1 => {
            if (lane.s - lane.s_out).abs() < 1e-6 {
                if lane.drop {
                    o.phase = 4;
                    b.timer = 2.5;
                    b.mover.floor = 0.0;
                    b.mover.grounded = false;
                } else {
                    o.phase = 2;
                    b.timer = lane.hold;
                    b.crouch = lane.crouch;
                }
            }
            lane.s_out
        }
        2 => {
            if b.timer <= 0.0 {
                o.phase = 3;
                b.crouch = false;
            }
            lane.s_out
        }
        3 => {
            if (lane.s - lane.s_hide).abs() < 1e-6 {
                return true;
            }
            lane.s_hide
        }
        _ => {
            // Dropped off the ledge: strafe on the ground, then leave.
            if b.timer <= 0.0 {
                return true;
            }
            let side = if (b.timer * 2.0).floor() as i64 % 2 == 0 {
                1.0
            } else {
                -1.0
            };
            b.mover.step(dt, DVec2::new(side, 0.0), false, params);
            return false;
        }
    };
    let step = lane.speed * dt;
    let d = (target - lane.s).clamp(-step, step);
    lane.s += d;
    let at = lane.origin + lane.dir * lane.s;
    let v = lane.dir * (d / dt);
    b.mover.step(dt, DVec2::ZERO, jump, params);
    b.mover.pos.x = at.x;
    b.mover.pos.z = at.z;
    b.mover.vel.x = v.x;
    b.mover.vel.z = v.z;
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drill(kind: DrillKind, level: u8, seed: u64) -> Drill {
        Drill::new(
            kind,
            GameProfile::default_for(Game::Overwatch),
            level,
            seed,
            30.0,
        )
    }

    fn run(kind: DrillKind, level: u8, seed: u64) -> DrillMetrics {
        let mut d = drill(kind, level, seed);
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

    #[test]
    fn weapons_come_from_data_and_the_profile_choice_wins() {
        assert_eq!(drill(DrillKind::ScopedDuel, 1, 1).scope_fov(), Some(51.0));
        assert_eq!(
            drill(DrillKind::ReactiveStrafe, 1, 1).weapon_label(),
            Some("Auto rifle")
        );
        let mut p = GameProfile::default_for(Game::Overwatch);
        p.weapon = Some("revolver".into());
        let d = Drill::new(DrillKind::ReactiveStrafe, p, 1, 1, 30.0);
        assert_eq!(d.weapon_label(), Some("Semi-auto revolver"));
        assert!(drill(DrillKind::FlickTrack, 1, 1).weapon_label().is_none());
    }

    #[test]
    fn zero_inertia_strafe_reverses_within_a_few_ticks() {
        let mut d = drill(DrillKind::ReactiveStrafe, 5, 3);
        let input = idle(&d);
        let dt = 1.0 / 128.0;
        let mut worst: f64 = 0.0;
        let mut last = (0, 0.0);
        let mut since = 0.0;
        let mut flips = 0;
        for _ in 0..(128 * 8) {
            d.tick(dt, &input);
            let Some(b) = d.bots.first() else {
                continue;
            };
            let o = b.ow.as_ref().unwrap();
            if (b.id, o.dir) != last {
                flips += usize::from(b.id == last.0);
                last = (b.id, o.dir);
                since = 0.0;
            }
            since += dt;
            let speed = d.arch(o).unwrap().speed;
            let v = b.mover.vel.dot(lat_axis(b.home, d.eye())) * o.dir;
            if v < 0.9 * speed {
                worst = worst.max(since);
            }
        }
        assert!(flips > 5, "{flips} reversals");
        // Full speed the other way within ~2 ticks (placeholder bot_accel 500 m/s^2).
        assert!(worst < 0.03, "slowest reversal {worst}s");
    }

    #[test]
    fn archetypes_use_their_own_hitbox() {
        let mut d = drill(DrillKind::AerialTrack, 1, 2);
        d.elapsed = 1.0;
        d.spawn_ow();
        let b = d.bots.first().unwrap();
        let hb = d.arch(b.ow.as_ref().unwrap()).unwrap().hitbox;
        assert_eq!(d.hb(b), hb);
        assert!((d.head(b).y - b.shown.y - hb.head_y).abs() < 1e-9);
    }

    #[test]
    fn tracking_telemetry_reversal_and_smoothness() {
        let m = run(DrillKind::ReactiveStrafe, 5, 7);
        let rev = m.reversal_ms.expect("reversals measured");
        assert!(
            rev < 60.0,
            "autopilot follows a reversal in a frame or two ({rev} ms)"
        );
        let sm = m.smoothness_deg_s.expect("smoothness measured");
        assert!(
            sm.is_finite() && sm < 25.0,
            "ideal tracking is smooth ({sm} deg/s)"
        );
        // Shaky aim (±1.5° wobble at 6 Hz on top of ideal tracking) reads as rougher.
        let mut d = drill(DrillKind::ReactiveStrafe, 5, 7);
        let mut t = 0.0;
        while !d.is_finished() {
            let a = d.autopilot();
            let (y, p) = look_angles(a.input.aim.dir);
            let wobble = (1.5 * (t * 6.0 * std::f64::consts::TAU).sin()).to_radians();
            let mut input = a.input;
            input.aim = Ray::new(d.eye(), dir_from_angles(y + wobble, p));
            d.tick(1.0 / 120.0, &input);
            t += 1.0 / 120.0;
        }
        let shaky = d.metrics().smoothness_deg_s.unwrap();
        assert!(shaky > sm * 1.5, "shaky {shaky} vs ideal {sm}");
        assert!(m.time_on_target_pct.unwrap() > 60.0);
        assert!(
            m.accuracy.is_some() && m.head_pct.is_some(),
            "rifle shots counted"
        );
        assert!(
            m.shots > 100,
            "auto fire at the data rate ({} shots)",
            m.shots
        );
        assert_eq!(m.weapon.as_deref(), Some("Auto rifle"));
    }

    #[test]
    fn brawl_tracking_metrics_follow_only_the_tracked_bot() {
        // Regression: with 3-4 bots, every visible bot added tracking time and smoothness,
        // so perfect play read ~30-40% time on target and ~30 deg/s smoothness.
        for lvl in [1, MAX_LEVEL] {
            let m = run(DrillKind::TargetSwitch, lvl, 7);
            assert!(m.time_on_target_pct.unwrap() > 90.0, "{m:?}");
            assert!(m.smoothness_deg_s.unwrap() < 15.0, "{m:?}");
            assert!(m.reversal_ms.unwrap() < 40.0, "{m:?}");
        }
    }

    #[test]
    fn ow_peek_drills_report_no_overshoot() {
        // Regression: a bot crouching or moving past a held crosshair read as overshoot
        // (23-44% for perfect play).
        for k in [
            DrillKind::CoverDance,
            DrillKind::HighGround,
            DrillKind::ScopedDuel,
        ] {
            let m = run(k, 1, 7);
            assert_eq!(m.overshoot_pct, None, "{}", k.slug());
            assert!(m.exposure_hit_pct.is_some(), "{}", k.slug());
        }
    }

    #[test]
    fn unshot_exposure_does_not_start_the_next_reaction() {
        // Regression: the bot hides and comes back, so a reaction clock left running from
        // an exposure nobody shot at read as ~2 s (mean 428 ms for the autopilot).
        let mut d = drill(DrillKind::ScopedDuel, MAX_LEVEL, 7);
        while !d.is_finished() {
            let a = d.autopilot();
            d.tick(1.0 / 120.0, &a.input);
            if a.shoot {
                d.shoot(a.input.aim);
            }
        }
        let worst = d.stats.reaction.iter().copied().fold(0.0, f64::max);
        assert!(!d.stats.reaction.is_empty() && worst < 0.5, "{worst}");
    }

    #[test]
    fn unknown_weapon_in_an_old_profile_falls_back_to_the_drill_default() {
        // Saved before `ow` existed: no ow block, a weapon name it can't resolve.
        let mut p = GameProfile::default_for(Game::Overwatch);
        p.ow = None;
        p.weapon = Some("gone".into());
        let d = Drill::new(DrillKind::ScopedDuel, p, 1, 1, 10.0);
        assert!(d.scope_fov().is_some(), "scoped duel default weapon");
    }

    #[test]
    fn auto_fire_matches_rate() {
        let mut d = drill(DrillKind::ReactiveStrafe, 1, 1);
        let mut input = idle(&d);
        input.fire = true;
        for _ in 0..120 {
            d.tick(1.0 / 60.0, &input);
        }
        // 9 rounds/s placeholder rate over 2 s.
        let s = d.stats.shots;
        assert!((16..=20).contains(&s), "{s} shots");
    }

    #[test]
    fn blink_reacquire_measures_post_blink_time() {
        let m = run(DrillKind::BlinkReacquire, 10, 3);
        assert!(
            m.reacquire_ms.is_some(),
            "blinks happened and were reacquired"
        );
        assert!(m.score > 20.0, "score {}", m.score);
    }

    #[test]
    fn aerial_track_flies_above_the_ground() {
        let mut d = drill(DrillKind::AerialTrack, 1, 2);
        let input = idle(&d);
        let mut top: f64 = 0.0;
        for _ in 0..(120 * 5) {
            d.tick(1.0 / 120.0, &input);
            if let Some(b) = d.bots.first() {
                top = top.max(b.mover.pos.y);
            }
        }
        assert!(top > 3.0, "highest {top}");
        let m = run(DrillKind::AerialTrack, 5, 2);
        assert!(m.vertical_error_deg.is_some());
    }

    #[test]
    fn cover_dance_exposures_counted_and_punished() {
        let m = run(DrillKind::CoverDance, 1, 4);
        assert!(m.exposure_hit_pct.is_some());
        assert!(m.score > 30.0, "score {}", m.score);
        assert!(m.reacquire_ms.is_some());
        assert!(m.first_shot_head_pct.is_some());
    }

    #[test]
    fn corner_peek_hides_then_shows_the_planned_width() {
        for seed in 0..10 {
            let mut d = drill(DrillKind::ScopedDuel, 1, seed);
            d.elapsed = 1.0;
            d.spawn_ow();
            let b = &d.bots[0];
            let lane = b.ow.as_ref().unwrap().lane;
            let r = d.hb(b).body_radius;
            let c = d.ow.as_ref().unwrap().corner.unwrap();
            let line =
                Sightline::new(flat(d.eye()), flat(c), flat(lane.origin), flat(lane.dir)).unwrap();
            assert!(line.width_at(lane.s_hide, r) <= 0.0);
            let w = line.width_at(lane.s_out, r);
            assert!((0.25 - 1e-6..=1.0 + 1e-6).contains(&w), "width {w}");
        }
    }

    #[test]
    fn high_ground_glitch_shows_head_not_feet() {
        for seed in 0..10 {
            let mut d = drill(DrillKind::HighGround, 1, seed);
            d.elapsed = 1.0;
            d.spawn_ow();
            let eye = d.eye();
            for b in &d.bots {
                let lane = b.ow.as_ref().unwrap().lane;
                let hb = d.hb(b);
                let at = |s: f64| lane.origin + lane.dir * s;
                assert!(d.blocked(
                    eye,
                    at(lane.s_hide) + DVec3::Y * (hb.head_y + hb.head_radius)
                ));
                if lane.drop {
                    continue;
                }
                let out = at(lane.s_out);
                assert!(
                    d.blocked(eye, out + DVec3::Y * 0.2),
                    "feet hidden at the lip"
                );
                assert!(
                    !d.blocked(eye, out + DVec3::Y * hb.head_y),
                    "head shows over the lip"
                );
            }
        }
    }

    #[test]
    fn brawl_respawns_and_measures_switch_time() {
        let m = run(DrillKind::TargetSwitch, 10, 8);
        assert!(m.score > 5.0, "kills/min {}", m.score);
        assert!(m.switch_ms.is_some());
        assert_eq!(drill(DrillKind::TargetSwitch, 10, 8).slots(), 4);
        assert_eq!(drill(DrillKind::TargetSwitch, 1, 8).slots(), 3);
    }

    #[test]
    fn charge_weapon_builds_only_on_target() {
        let mut p = GameProfile::default_for(Game::Overwatch);
        p.weapon = Some("railgun".into());
        let mut d = Drill::new(DrillKind::ReactiveStrafe, p, 1, 1, 30.0);
        let mut input = idle(&d);
        for _ in 0..360 {
            input.aim = d.autopilot().input.aim;
            d.tick(1.0 / 120.0, &input);
        }
        assert!(d.weapon_charge().unwrap() > 0.9);
        input.aim = Ray::new(d.eye(), DVec3::Y);
        let c0 = d.weapon_charge().unwrap();
        d.tick(1.0 / 120.0, &input);
        assert_eq!(d.weapon_charge().unwrap(), c0);
        d.shoot(input.aim);
        assert_eq!(d.weapon_charge(), Some(0.0));
    }

    #[test]
    fn slide_lowers_the_head() {
        let mut d = drill(DrillKind::TargetSwitch, 1, 1);
        d.elapsed = 1.0;
        d.spawn_ow();
        let i = d
            .bots
            .iter()
            .position(|b| d.arch(b.ow.as_ref().unwrap()).unwrap().name == "slider")
            .expect("slider in the brawl roster");
        let stand = d.hb(&d.bots[i]).head_y;
        d.bots[i].ow.as_mut().unwrap().head_override = Some(1.1);
        assert!(d.hb(&d.bots[i]).head_y < stand);
    }

    #[test]
    fn t7_5_two_exposed_ow_bots_only_consume_exp_first_on_hit_bot() {
        let mut p = GameProfile::default_for(Game::Overwatch);
        p.weapon = Some("revolver".into());
        let mut d = Drill::new(DrillKind::CoverDance, p, 1, 7, 30.0);
        // Step until at least 2 bots exist, then position both exposed in front of the player.
        for _ in 0..300 {
            d.tick(1.0 / 60.0, &idle(&d));
            if d.bots.len() >= 2 {
                break;
            }
        }
        assert!(d.bots.len() >= 2);
        d.cover.clear();
        for (idx, b) in d.bots.iter_mut().take(2).enumerate() {
            let x = if idx == 0 { -2.0 } else { 2.0 };
            b.mover.pos = DVec3::new(x, 0.0, -10.0);
            b.shown = b.mover.pos;
            let o = b.ow.as_mut().unwrap();
            o.exposed = true;
            o.exp_first = true;
            o.hp = 500.0;
        }
        d.last_shot = -10.0;
        let aim0 = Ray::new(d.eye(), d.head(&d.bots[0]) - d.eye());
        assert_eq!(d.shoot(aim0), Some(HitZone::Head));
        assert!(
            d.bots[1].ow.as_ref().unwrap().exp_first,
            "shooting bot 0 must not consume bot 1's exp_first"
        );
        d.last_shot = -10.0;
        let aim1 = Ray::new(d.eye(), d.head(&d.bots[1]) - d.eye());
        assert_eq!(d.shoot(aim1), Some(HitZone::Head));
        assert_eq!(
            d.stats.first_heads, 2,
            "both exposed bots' first-shot headshots must count"
        );
    }

    #[test]
    fn t7_e_ow_hide_clears_visible_since_for_repeek_reaction() {
        let mut d = drill(DrillKind::ScopedDuel, 1, 7);
        let mut saw_first = false;
        let mut hid_after_first = false;
        let mut repeek_start: Option<f64> = None;
        let mut instant_shoot_on_repeek = false;
        for _ in 0..3600 {
            let mut a = d.autopilot();
            a.input.fire = false;
            // Tick without shooting so the bot peeks, hides, and re-peeks.
            d.tick(1.0 / 120.0, &a.input);
            let any_vis = d.bots.iter().any(|b| d.visible(b));
            if !saw_first && any_vis {
                saw_first = true;
            } else if saw_first && !hid_after_first && !any_vis {
                hid_after_first = true;
            } else if hid_after_first && any_vis {
                let t0 = *repeek_start.get_or_insert(d.elapsed());
                if d.elapsed() - t0 < 0.1 && d.autopilot().shoot {
                    instant_shoot_on_repeek = true;
                    break;
                }
                if d.elapsed() - t0 >= 0.1 {
                    break;
                }
            }
        }
        assert!(
            saw_first && hid_after_first && repeek_start.is_some(),
            "ScopedDuel bot should peek, hide, and re-peek"
        );
        assert!(
            !instant_shoot_on_repeek,
            "autopilot must respect reaction gate on re-peek after hiding"
        );
    }
}
