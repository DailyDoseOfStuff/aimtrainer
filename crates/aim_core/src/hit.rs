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
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HitResult {
    pub target_id: u64,
    pub distance: f64,
    pub point: DVec3,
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
}
