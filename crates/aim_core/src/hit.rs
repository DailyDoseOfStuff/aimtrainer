use glam::DVec3;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Ray {
    pub origin: DVec3,
    pub dir: DVec3,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Collider {
    Sphere { center: DVec3, radius: f64 },
    Aabb { min: DVec3, max: DVec3 },
    Capsule { a: DVec3, b: DVec3, radius: f64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HitZone {
    Body,
    Head,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HitMode {
    Hitscan,
    Projectile,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HitboxProfile {
    pub main_bb_radius: f64,
    pub proj_bb_radius: f64,
    pub has_head: bool,
    pub head_radius: f64,
    pub head_height_offset: f64,
}

impl HitboxProfile {
    pub fn radius_for_mode(&self, mode: HitMode) -> f64 {
        match mode {
            HitMode::Hitscan => self.main_bb_radius,
            HitMode::Projectile => self.proj_bb_radius,
        }
    }

    pub fn body_collider(&self, center: DVec3, mode: HitMode) -> Collider {
        Collider::Sphere {
            center,
            radius: self.radius_for_mode(mode),
        }
    }

    pub fn body_capsule_collider(&self, a: DVec3, b: DVec3, mode: HitMode) -> Collider {
        Collider::Capsule {
            a,
            b,
            radius: self.radius_for_mode(mode),
        }
    }

    pub fn head_collider(&self, body_center: DVec3) -> Option<Collider> {
        if self.has_head && self.head_radius.is_finite() && self.head_radius > 0.0 {
            Some(Collider::Sphere {
                center: body_center + DVec3::new(0.0, self.head_height_offset, 0.0),
                radius: self.head_radius,
            })
        } else {
            None
        }
    }

    pub fn colliders(&self, body_center: DVec3, mode: HitMode) -> (Collider, Option<Collider>) {
        (
            self.body_collider(body_center, mode),
            self.head_collider(body_center),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HitResult {
    pub target_id: u64,
    pub distance: f64,
    pub point: DVec3,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ZoneHitResult {
    pub target_id: u64,
    pub distance: f64,
    pub point: DVec3,
    pub zone: HitZone,
}

fn normalize_dir(dir: DVec3) -> Option<DVec3> {
    if !dir.is_finite() {
        return None;
    }
    let len_sq = dir.length_squared();
    if !len_sq.is_finite() || len_sq <= 1e-24 {
        return None;
    }
    Some(dir / len_sq.sqrt())
}

impl Ray {
    pub fn new(origin: DVec3, dir: DVec3) -> Self {
        let safe_dir = if dir.is_finite() {
            dir.normalize_or_zero()
        } else {
            DVec3::ZERO
        };
        Self {
            origin,
            dir: safe_dir,
        }
    }

    pub fn normalized_dir(&self) -> Option<DVec3> {
        if !self.origin.is_finite() {
            return None;
        }
        normalize_dir(self.dir)
    }
}

pub fn intersect_sphere(origin: DVec3, dir: DVec3, center: DVec3, radius: f64) -> Option<f64> {
    if !origin.is_finite() {
        return None;
    }
    let unit_dir = normalize_dir(dir)?;
    intersect_sphere_unit(origin, unit_dir, center, radius)
}

pub fn intersect_aabb(origin: DVec3, dir: DVec3, min: DVec3, max: DVec3) -> Option<f64> {
    if !origin.is_finite() {
        return None;
    }
    let unit_dir = normalize_dir(dir)?;
    intersect_aabb_unit(origin, unit_dir, min, max)
}

pub fn intersect_capsule(
    origin: DVec3,
    dir: DVec3,
    a: DVec3,
    b: DVec3,
    radius: f64,
) -> Option<f64> {
    if !origin.is_finite() {
        return None;
    }
    let unit_dir = normalize_dir(dir)?;
    intersect_capsule_unit(origin, unit_dir, a, b, radius)
}

fn intersect_capsule_unit(
    origin: DVec3,
    unit_dir: DVec3,
    a: DVec3,
    b: DVec3,
    radius: f64,
) -> Option<f64> {
    if !a.is_finite() || !b.is_finite() || !radius.is_finite() || radius <= 0.0 {
        return None;
    }
    let ba = b - a;
    let ba_len_sq = ba.length_squared();
    if ba_len_sq <= 1e-24 {
        return intersect_sphere_unit(origin, unit_dir, a, radius);
    }

    let ba_len = ba_len_sq.sqrt();
    let u = ba / ba_len;
    let oa = origin - a;

    let proj = oa.dot(u).clamp(0.0, ba_len);
    let closest = a + u * proj;
    if (origin - closest).length_squared() <= radius * radius {
        return Some(0.0);
    }

    let d_dot_u = unit_dir.dot(u);
    let oa_dot_u = oa.dot(u);
    let d_perp = unit_dir - u * d_dot_u;
    let oa_perp = oa - u * oa_dot_u;

    let a_q = d_perp.length_squared();
    let b_q = oa_perp.dot(d_perp);
    let c_q = oa_perp.length_squared() - radius * radius;

    let mut best_t: Option<f64> = None;
    if a_q > 1e-18 {
        let disc = b_q * b_q - a_q * c_q;
        if disc >= 0.0 {
            let sqrt_d = disc.sqrt();
            for t in [(-b_q - sqrt_d) / a_q, (-b_q + sqrt_d) / a_q] {
                if t >= 0.0 {
                    let axial = oa_dot_u + t * d_dot_u;
                    if axial >= 0.0 && axial <= ba_len {
                        best_t = Some(match best_t {
                            Some(prev) => prev.min(t),
                            None => t,
                        });
                    }
                }
            }
        }
    }

    if let Some(t_a) = intersect_sphere_unit(origin, unit_dir, a, radius) {
        best_t = Some(match best_t {
            Some(prev) => prev.min(t_a),
            None => t_a,
        });
    }
    if let Some(t_b) = intersect_sphere_unit(origin, unit_dir, b, radius) {
        best_t = Some(match best_t {
            Some(prev) => prev.min(t_b),
            None => t_b,
        });
    }

    best_t
}

fn intersect_sphere_unit(
    origin: DVec3,
    unit_dir: DVec3,
    center: DVec3,
    radius: f64,
) -> Option<f64> {
    if !center.is_finite() || !radius.is_finite() || radius <= 0.0 {
        return None;
    }
    let oc = origin - center;
    let b = oc.dot(unit_dir);
    let c = oc.length_squared() - radius * radius;
    let disc = b * b - c;
    if disc < 0.0 {
        return None;
    }
    let sqrt_disc = disc.sqrt();
    let t0 = -b - sqrt_disc;
    let t1 = -b + sqrt_disc;
    if t0 >= 0.0 {
        Some(t0)
    } else if t1 >= 0.0 {
        Some(0.0)
    } else {
        None
    }
}

fn intersect_aabb_unit(origin: DVec3, unit_dir: DVec3, min: DVec3, max: DVec3) -> Option<f64> {
    if !min.is_finite() || !max.is_finite() || min.x > max.x || min.y > max.y || min.z > max.z {
        return None;
    }
    let mut t_min = 0.0_f64;
    let mut t_max = f64::INFINITY;
    for i in 0..3 {
        let o = origin[i];
        let d = unit_dir[i];
        let lo = min[i];
        let hi = max[i];
        if d.abs() <= 1e-15 {
            if o < lo || o > hi {
                return None;
            }
        } else {
            let inv_d = 1.0 / d;
            let mut t1 = (lo - o) * inv_d;
            let mut t2 = (hi - o) * inv_d;
            if t1 > t2 {
                std::mem::swap(&mut t1, &mut t2);
            }
            t_min = t_min.max(t1);
            t_max = t_max.min(t2);
            if t_min > t_max {
                return None;
            }
        }
    }
    Some(t_min)
}

impl Collider {
    pub fn intersect(&self, ray: &Ray) -> Option<f64> {
        let unit_dir = ray.normalized_dir()?;
        self.intersect_unit(ray.origin, unit_dir)
    }

    fn intersect_unit(&self, origin: DVec3, unit_dir: DVec3) -> Option<f64> {
        match *self {
            Collider::Sphere { center, radius } => {
                intersect_sphere_unit(origin, unit_dir, center, radius)
            }
            Collider::Aabb { min, max } => intersect_aabb_unit(origin, unit_dir, min, max),
            Collider::Capsule { a, b, radius } => {
                intersect_capsule_unit(origin, unit_dir, a, b, radius)
            }
        }
    }
}

pub fn raycast_targets<'a>(
    ray: &Ray,
    targets: impl IntoIterator<Item = (u64, &'a Collider)>,
) -> Option<HitResult> {
    let unit_dir = ray.normalized_dir()?;
    let mut best: Option<(u64, f64)> = None;
    for (id, collider) in targets {
        if let Some(dist) = collider.intersect_unit(ray.origin, unit_dir) {
            let is_better = match best {
                None => true,
                Some((best_id, best_dist)) => {
                    dist < best_dist || (dist == best_dist && id < best_id)
                }
            };
            if is_better {
                best = Some((id, dist));
            }
        }
    }
    best.map(|(target_id, distance)| HitResult {
        target_id,
        distance,
        point: ray.origin + unit_dir * distance,
    })
}

pub fn raycast_target_zones<'a>(
    ray: &Ray,
    targets: impl IntoIterator<Item = (u64, &'a Collider, Option<&'a Collider>)>,
) -> Option<ZoneHitResult> {
    let unit_dir = ray.normalized_dir()?;
    let mut best: Option<(u64, f64, HitZone)> = None;
    for (id, body, head) in targets {
        let t_body = body.intersect_unit(ray.origin, unit_dir);
        let t_head = head.and_then(|h| h.intersect_unit(ray.origin, unit_dir));
        let local_hit = match (t_body, t_head) {
            (Some(tb), Some(th)) => {
                if th <= tb + 1e-6 {
                    Some((th, HitZone::Head))
                } else {
                    Some((tb, HitZone::Body))
                }
            }
            (Some(tb), None) => Some((tb, HitZone::Body)),
            (None, Some(th)) => Some((th, HitZone::Head)),
            (None, None) => None,
        };
        if let Some((dist, zone)) = local_hit {
            let is_better = match best {
                None => true,
                Some((best_id, best_dist, _)) => {
                    dist < best_dist || (dist == best_dist && id < best_id)
                }
            };
            if is_better {
                best = Some((id, dist, zone));
            }
        }
    }
    best.map(|(target_id, distance, zone)| ZoneHitResult {
        target_id,
        distance,
        point: ray.origin + unit_dir * distance,
        zone,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ray_sphere_hit_miss_tangent_inside_behind() {
        let origin = DVec3::new(0.0, 1.6, 0.0);
        let dir = DVec3::new(0.0, 0.0, -1.0);
        let center = DVec3::new(0.0, 1.6, -10.0);
        let r = 0.5;

        // Center hit
        let dist = intersect_sphere(origin, dir, center, r).unwrap();
        assert!((dist - (10.0 - r)).abs() <= 1e-12);

        // Grazing hit vs miss
        let grazing_hit =
            intersect_sphere(DVec3::new(r - 1e-5, 1.6, 0.0), dir, center, r).is_some();
        assert!(grazing_hit);
        let grazing_miss =
            intersect_sphere(DVec3::new(r + 1e-5, 1.6, 0.0), dir, center, r).is_none();
        assert!(grazing_miss);

        // Behind origin
        assert!(intersect_sphere(origin, -dir, center, r).is_none());

        // Inside sphere -> distance == 0.0
        let inside = intersect_sphere(center + DVec3::new(0.1, 0.0, 0.0), dir, center, r).unwrap();
        assert_eq!(inside, 0.0);

        // Zero / NaN dir -> None
        assert!(intersect_sphere(origin, DVec3::ZERO, center, r).is_none());
        assert!(intersect_sphere(origin, DVec3::splat(f64::NAN), center, r).is_none());

        // Unnormalized ray dir still yields exact Euclidean distance
        let ray_unnorm = Ray {
            origin,
            dir: DVec3::new(0.0, 0.0, -5.0),
        };
        let c = Collider::Sphere { center, radius: r };
        let hit_dist = c.intersect(&ray_unnorm).unwrap();
        assert!((hit_dist - (10.0 - r)).abs() <= 1e-12);

        // Nearest hit regardless of order + deterministic smallest-id tie-break
        let targets = [
            (
                20,
                Collider::Sphere {
                    center: DVec3::new(0.0, 1.6, -15.0),
                    radius: 0.5,
                },
            ),
            (
                10,
                Collider::Sphere {
                    center: DVec3::new(0.0, 1.6, -10.0),
                    radius: 0.5,
                },
            ),
            (
                5,
                Collider::Sphere {
                    center: DVec3::new(0.0, 1.6, -10.0),
                    radius: 0.5,
                },
            ),
        ];
        let ray = Ray::new(origin, dir);
        let res = raycast_targets(&ray, targets.iter().map(|(id, c)| (*id, c))).unwrap();
        assert_eq!(res.target_id, 5);
        assert!((res.distance - 9.5).abs() <= 1e-12);
        assert!((res.point - DVec3::new(0.0, 1.6, -9.5)).length() <= 1e-12);
    }

    #[test]
    fn ray_aabb_hit_miss_parallel_slab() {
        let min = DVec3::new(-1.0, 0.6, -11.0);
        let max = DVec3::new(1.0, 2.6, -9.0);
        let dir = DVec3::new(0.0, 0.0, -1.0);

        // Direct hit at z = -9.0 -> distance 9.0
        let dist = intersect_aabb(DVec3::new(0.0, 1.6, 0.0), dir, min, max).unwrap();
        assert!((dist - 9.0).abs() <= 1e-12);

        // Miss
        assert!(intersect_aabb(DVec3::new(1.5, 1.6, 0.0), dir, min, max).is_none());

        // Behind origin
        assert!(intersect_aabb(DVec3::new(0.0, 1.6, 0.0), -dir, min, max).is_none());

        // Axis-parallel ray right on X boundary (d.x == 0.0, o.x == min.x) -> no NaN, hits
        let on_boundary = intersect_aabb(DVec3::new(-1.0, 1.6, 0.0), dir, min, max).unwrap();
        assert!((on_boundary - 9.0).abs() <= 1e-12);

        // Axis-parallel ray just outside X boundary -> None
        assert!(intersect_aabb(DVec3::new(-1.0001, 1.6, 0.0), dir, min, max).is_none());

        // Origin inside AABB -> 0.0
        assert_eq!(
            intersect_aabb(DVec3::new(0.0, 1.6, -10.0), dir, min, max).unwrap(),
            0.0
        );

        // Mixed Sphere + AABB nearest hit
        let aabb = Collider::Aabb { min, max };
        let sphere = Collider::Sphere {
            center: DVec3::new(0.0, 1.6, -12.0),
            radius: 0.5,
        };
        let ray = Ray::new(DVec3::new(0.0, 1.6, 0.0), dir);
        let res = raycast_targets(&ray, [(2, &sphere), (1, &aabb)]).unwrap();
        assert_eq!(res.target_id, 1);
        assert!((res.distance - 9.0).abs() <= 1e-12);
    }

    #[test]
    fn ray_capsule_and_zone_hit_detection() {
        let a = DVec3::new(0.0, 1.0, -10.0);
        let b = DVec3::new(0.0, 2.0, -10.0);
        let radius = 0.34;
        let origin = DVec3::new(0.0, 1.6, 0.0);

        // Cylinder wall hit
        let dist_mid = intersect_capsule(origin, DVec3::new(0.0, 0.0, -1.0), a, b, radius).unwrap();
        assert!((dist_mid - (10.0 - radius)).abs() <= 1e-9);

        // Top end-cap hemisphere hit (y = 2.0 + 0.2 -> inside cap)
        let cap_target = DVec3::new(0.0, 2.2, -10.0);
        let cap_dir = (cap_target - origin).normalize();
        assert!(intersect_capsule(origin, cap_dir, a, b, radius).is_some());

        // Miss above top cap (y = 2.4 > 2.34)
        let miss_dir = (DVec3::new(0.0, 2.5, -10.0) - origin).normalize();
        assert!(intersect_capsule(origin, miss_dir, a, b, radius).is_none());

        // Inside capsule -> 0.0
        assert_eq!(
            intersect_capsule(
                DVec3::new(0.0, 1.5, -10.0),
                DVec3::new(0.0, 0.0, -1.0),
                a,
                b,
                radius
            )
            .unwrap(),
            0.0
        );

        // Zone raycast: head vs body
        let body = Collider::Capsule { a, b, radius };
        let head = Collider::Sphere {
            center: DVec3::new(0.0, 2.45, -10.0),
            radius: 0.24,
        };
        let ray_head = Ray::new(origin, DVec3::new(0.0, 2.45, -10.0) - origin);
        let z_head = raycast_target_zones(&ray_head, [(1, &body, Some(&head))]).unwrap();
        assert_eq!(z_head.zone, HitZone::Head);

        let ray_body = Ray::new(origin, DVec3::new(0.0, 1.5, -10.0) - origin);
        let z_body = raycast_target_zones(&ray_body, [(1, &body, Some(&head))]).unwrap();
        assert_eq!(z_body.zone, HitZone::Body);
    }

    #[test]
    fn dual_hitbox_profile_selects_hitscan_vs_projectile_and_head() {
        let profile = HitboxProfile {
            main_bb_radius: 0.30,
            proj_bb_radius: 0.55,
            has_head: true,
            head_radius: 0.14,
            head_height_offset: 0.45,
        };
        assert_eq!(profile.radius_for_mode(HitMode::Hitscan), 0.30);
        assert_eq!(profile.radius_for_mode(HitMode::Projectile), 0.55);

        let origin = DVec3::new(0.0, 1.6, 0.0);
        let center = DVec3::new(0.0, 1.6, -10.0);
        // Aim at x = 0.40: misses hitscan (r=0.30), hits projectile (r=0.55)
        let edge_dir = DVec3::new(0.40, 1.6, -10.0) - origin;
        let ray_edge = Ray::new(origin, edge_dir);

        let (hs_body, hs_head) = profile.colliders(center, HitMode::Hitscan);
        assert!(raycast_target_zones(&ray_edge, [(1, &hs_body, hs_head.as_ref())]).is_none());

        let (pr_body, pr_head) = profile.colliders(center, HitMode::Projectile);
        let pr_hit = raycast_target_zones(&ray_edge, [(1, &pr_body, pr_head.as_ref())]).unwrap();
        assert_eq!(pr_hit.zone, HitZone::Body);

        // Aim at head center
        let ray_head = Ray::new(origin, DVec3::new(0.0, 2.05, -10.0) - origin);
        let hs_head_hit =
            raycast_target_zones(&ray_head, [(1, &hs_body, hs_head.as_ref())]).unwrap();
        assert_eq!(hs_head_hit.zone, HitZone::Head);

        // No head when has_head = false
        let no_head = HitboxProfile {
            has_head: false,
            ..profile
        };
        assert!(no_head.head_collider(center).is_none());
    }
}
