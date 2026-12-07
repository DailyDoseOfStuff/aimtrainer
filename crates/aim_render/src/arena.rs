use std::f32::consts::{PI, TAU};

pub const MAX_TARGET_INSTANCES: usize = 256;
/// Fixed-capacity GPU particle ring size. Must remain a power of two so `u32` wrapping
/// arithmetic in `sim_compute.wgsl` (`atomicAdd(&particle_meta.next_slot, 1u) % sim.counts.z`)
/// stays uniform modulo `MAX_PARTICLES` across `2^32` wraparound.
pub const MAX_PARTICLES: usize = 1024;
const _: () = assert!(MAX_PARTICLES.is_power_of_two());
pub const MAX_IMPULSES_PER_FRAME: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HumanoidMeshParts {
    pub body_index_start: u32,
    pub body_index_count: u32,
    pub head_index_start: u32,
    pub head_index_count: u32,
}

pub const ARENA_BOUNDS_MIN: [f32; 3] = [-8.0, 0.0, -13.0];
pub const ARENA_BOUNDS_MAX: [f32; 3] = [8.0, 7.0, 6.0];

pub const SURFACE_FLOOR: u32 = 0;
pub const SURFACE_TARGET_WALL: u32 = 1;
pub const SURFACE_SIDE_WALL: u32 = 2;
pub const SURFACE_CEILING: u32 = 3;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct ArenaVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub surface_kind: u32,
    pub _pad: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct SphereVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
}

/// Builds an enclosed 3D training room (`X in [-8, 8], Y in [0, 7], Z in [-13, 6]`)
/// with all quads wound CCW looking from inside (normals pointing inward).
pub fn build_arena_mesh() -> (Vec<ArenaVertex>, Vec<u16>) {
    build_arena_mesh_with_bounds(ARENA_BOUNDS_MIN, ARENA_BOUNDS_MAX)
}

/// Builds an enclosed 3D training room for arbitrary `[min, max]` box bounds
/// with all quads wound CCW looking from inside (normals pointing inward).
pub fn build_arena_mesh_with_bounds(min: [f32; 3], max: [f32; 3]) -> (Vec<ArenaVertex>, Vec<u16>) {
    let [x0, y0, z0] = min;
    let [x1, y1, z1] = max;

    let mut vertices = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(36);

    let mut push_quad = |positions: [[f32; 3]; 4], normal: [f32; 3], surface_kind: u32| {
        let base = vertices.len() as u16;
        for pos in positions {
            vertices.push(ArenaVertex {
                position: pos,
                normal,
                surface_kind,
                _pad: 0,
            });
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    };

    // Floor (y = y0, normal +Y)
    push_quad(
        [[x0, y0, z0], [x0, y0, z1], [x1, y0, z1], [x1, y0, z0]],
        [0.0, 1.0, 0.0],
        SURFACE_FLOOR,
    );

    // Ceiling (y = y1, normal -Y)
    push_quad(
        [[x0, y1, z1], [x0, y1, z0], [x1, y1, z0], [x1, y1, z1]],
        [0.0, -1.0, 0.0],
        SURFACE_CEILING,
    );

    // Target wall (z = z0 = -13, normal +Z)
    push_quad(
        [[x0, y0, z0], [x1, y0, z0], [x1, y1, z0], [x0, y1, z0]],
        [0.0, 0.0, 1.0],
        SURFACE_TARGET_WALL,
    );

    // Back wall (z = z1 = +6, normal -Z)
    push_quad(
        [[x1, y0, z1], [x0, y0, z1], [x0, y1, z1], [x1, y1, z1]],
        [0.0, 0.0, -1.0],
        SURFACE_SIDE_WALL,
    );

    // Left wall (x = x0 = -8, normal +X)
    push_quad(
        [[x0, y0, z1], [x0, y0, z0], [x0, y1, z0], [x0, y1, z1]],
        [1.0, 0.0, 0.0],
        SURFACE_SIDE_WALL,
    );

    // Right wall (x = x1 = +8, normal -X)
    push_quad(
        [[x1, y0, z0], [x1, y0, z1], [x1, y1, z1], [x1, y1, z0]],
        [-1.0, 0.0, 0.0],
        SURFACE_SIDE_WALL,
    );

    (vertices, indices)
}

/// Builds a unit UV-sphere centered at `(0, 0, 0)` with outward normals and
/// outward CCW triangle winding (skipping degenerate pole triangles).
pub fn build_uv_sphere(stacks: u32, slices: u32) -> (Vec<SphereVertex>, Vec<u16>) {
    let stacks = stacks.max(3);
    let slices = slices.max(3);
    let stride = slices + 1;

    let mut vertices = Vec::with_capacity(((stacks + 1) * stride) as usize);
    let mut indices = Vec::with_capacity((stacks * slices * 6) as usize);

    for i in 0..=stacks {
        let phi = PI * (i as f32) / (stacks as f32);
        let sin_phi = phi.sin();
        let cos_phi = phi.cos();
        for j in 0..=slices {
            let theta = TAU * (j as f32) / (slices as f32);
            let nx = sin_phi * theta.cos();
            let ny = cos_phi;
            let nz = sin_phi * theta.sin();
            vertices.push(SphereVertex {
                position: [nx, ny, nz],
                normal: [nx, ny, nz],
            });
        }
    }

    for i in 0..stacks {
        for j in 0..slices {
            let a = (i * stride + j) as u16;
            let b = ((i + 1) * stride + j) as u16;
            let c = ((i + 1) * stride + j + 1) as u16;
            let d = (i * stride + j + 1) as u16;

            if i > 0 {
                indices.extend_from_slice(&[a, d, c]);
            }
            if i + 1 < stacks {
                indices.extend_from_slice(&[a, c, b]);
            }
        }
    }

    (vertices, indices)
}

/// Builds a normalized humanoid mesh (capsule torso + distinct head sphere) centered
/// in `Y in [-1.0, +1.0]` with outward normals and outward CCW triangle winding.
pub fn build_humanoid_mesh() -> (Vec<SphereVertex>, Vec<u16>) {
    let (vertices, indices, _) = build_humanoid_mesh_with_parts();
    (vertices, indices)
}

/// Builds the humanoid mesh along with contiguous body and head index ranges so
/// M3.5 `Headshot` bots can reuse the same pre-uploaded VRAM vertex/index buffers.
pub fn build_humanoid_mesh_with_parts() -> (Vec<SphereVertex>, Vec<u16>, HumanoidMeshParts) {
    let slices = 24_u32;
    let hemi_stacks = 8_u32;
    let head_stacks = 14_u32;
    let stride = slices + 1;

    let torso_radius = 0.34_f32;
    let torso_y_bot = -0.66_f32; // bottom pole at -0.66 - 0.34 = -1.00
    let torso_y_top = 0.20_f32; // top shoulder at 0.20 + 0.34 = +0.54
    let head_radius = 0.24_f32;
    let head_y_center = 0.76_f32; // top of head at 0.76 + 0.24 = +1.00

    let mut vertices = Vec::new();
    let mut indices = Vec::new();

    // 1. Capsule torso (top hemisphere -> cylinder wall -> bottom hemisphere)
    let torso_base = vertices.len() as u16;
    for i in 0..=hemi_stacks {
        let phi = (PI * 0.5) * (i as f32) / (hemi_stacks as f32);
        let sin_phi = phi.sin();
        let cos_phi = phi.cos();
        for j in 0..=slices {
            let theta = TAU * (j as f32) / (slices as f32);
            let nx = sin_phi * theta.cos();
            let ny = cos_phi;
            let nz = sin_phi * theta.sin();
            vertices.push(SphereVertex {
                position: [
                    nx * torso_radius,
                    torso_y_top + ny * torso_radius,
                    nz * torso_radius,
                ],
                normal: [nx, ny, nz],
            });
        }
    }
    for i in 0..=hemi_stacks {
        let phi = (PI * 0.5) + (PI * 0.5) * (i as f32) / (hemi_stacks as f32);
        let sin_phi = phi.sin();
        let cos_phi = phi.cos();
        for j in 0..=slices {
            let theta = TAU * (j as f32) / (slices as f32);
            let nx = sin_phi * theta.cos();
            let ny = cos_phi;
            let nz = sin_phi * theta.sin();
            vertices.push(SphereVertex {
                position: [
                    nx * torso_radius,
                    torso_y_bot + ny * torso_radius,
                    nz * torso_radius,
                ],
                normal: [nx, ny, nz],
            });
        }
    }

    let torso_rings = 2 * hemi_stacks + 2;
    for r in 0..(torso_rings - 1) {
        for j in 0..slices {
            let a = torso_base + (r * stride + j) as u16;
            let b = torso_base + ((r + 1) * stride + j) as u16;
            let c = torso_base + ((r + 1) * stride + j + 1) as u16;
            let d = torso_base + (r * stride + j + 1) as u16;

            if r > 0 {
                indices.extend_from_slice(&[a, d, c]);
            }
            if r + 1 < torso_rings - 1 {
                indices.extend_from_slice(&[a, c, b]);
            }
        }
    }
    let body_index_count = indices.len() as u32;

    // 2. Distinct head sphere
    let head_index_start = indices.len() as u32;
    let head_base = vertices.len() as u16;
    for i in 0..=head_stacks {
        let phi = PI * (i as f32) / (head_stacks as f32);
        let sin_phi = phi.sin();
        let cos_phi = phi.cos();
        for j in 0..=slices {
            let theta = TAU * (j as f32) / (slices as f32);
            let nx = sin_phi * theta.cos();
            let ny = cos_phi;
            let nz = sin_phi * theta.sin();
            vertices.push(SphereVertex {
                position: [
                    nx * head_radius,
                    head_y_center + ny * head_radius,
                    nz * head_radius,
                ],
                normal: [nx, ny, nz],
            });
        }
    }
    for i in 0..head_stacks {
        for j in 0..slices {
            let a = head_base + (i * stride + j) as u16;
            let b = head_base + ((i + 1) * stride + j) as u16;
            let c = head_base + ((i + 1) * stride + j + 1) as u16;
            let d = head_base + (i * stride + j + 1) as u16;

            if i > 0 {
                indices.extend_from_slice(&[a, d, c]);
            }
            if i + 1 < head_stacks {
                indices.extend_from_slice(&[a, c, b]);
            }
        }
    }
    let head_index_count = indices.len() as u32 - head_index_start;

    let parts = HumanoidMeshParts {
        body_index_start: 0,
        body_index_count,
        head_index_start,
        head_index_count,
    };
    (vertices, indices, parts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    #[test]
    fn arena_mesh_has_inward_ccw_normals() {
        let (verts, idx) = build_arena_mesh();
        assert_eq!(verts.len(), 24);
        assert_eq!(idx.len(), 36);

        let room_center = Vec3::new(0.0, 3.5, -3.5);
        let (tris, rem) = idx.as_chunks::<3>();
        assert!(rem.is_empty());
        for tri in tris {
            let v0 = verts[tri[0] as usize];
            let v1 = verts[tri[1] as usize];
            let v2 = verts[tri[2] as usize];

            let p0 = Vec3::from(v0.position);
            let p1 = Vec3::from(v1.position);
            let p2 = Vec3::from(v2.position);

            let geom_normal = (p1 - p0).cross(p2 - p0);
            assert!(
                geom_normal.length() > 1e-4,
                "degenerate arena triangle: {tri:?}"
            );

            let expected_normal = Vec3::from(v0.normal);
            assert!(
                geom_normal.dot(expected_normal) > 0.0,
                "arena winding mismatch: geom={geom_normal:?}, expected={expected_normal:?}"
            );

            let centroid = (p0 + p1 + p2) / 3.0;
            let to_inside = room_center - centroid;
            assert!(
                geom_normal.dot(to_inside) > 0.0,
                "arena triangle does not face inward: geom={geom_normal:?}, to_inside={to_inside:?}"
            );
        }
    }

    #[test]
    fn unit_sphere_has_outward_ccw_normals() {
        let (verts, idx) = build_uv_sphere(24, 36);
        assert!(!verts.is_empty());
        assert!(!idx.is_empty());

        for v in &verts {
            let p = Vec3::from(v.position);
            let n = Vec3::from(v.normal);
            assert!((p.length() - 1.0).abs() < 1e-5);
            assert!((p - n).length() < 1e-5);
        }

        let (tris, rem) = idx.as_chunks::<3>();
        assert!(rem.is_empty());
        for tri in tris {
            let p0 = Vec3::from(verts[tri[0] as usize].position);
            let p1 = Vec3::from(verts[tri[1] as usize].position);
            let p2 = Vec3::from(verts[tri[2] as usize].position);

            let geom_normal = (p1 - p0).cross(p2 - p0);
            assert!(
                geom_normal.length() > 1e-8,
                "degenerate sphere triangle: {tri:?}"
            );

            let centroid = (p0 + p1 + p2) / 3.0;
            assert!(
                geom_normal.dot(centroid) > 0.0,
                "sphere triangle is not outward CCW: geom={geom_normal:?}, centroid={centroid:?}"
            );
        }
    }

    #[test]
    fn humanoid_mesh_has_outward_ccw_normals_and_unit_height() {
        let (verts, idx, parts) = build_humanoid_mesh_with_parts();
        assert!(!verts.is_empty());
        assert!(!idx.is_empty());
        assert_eq!(parts.body_index_start, 0);
        assert!(parts.body_index_count > 0);
        assert_eq!(parts.head_index_start, parts.body_index_count);
        assert!(parts.head_index_count > 0);
        assert_eq!(
            (parts.body_index_count + parts.head_index_count) as usize,
            idx.len()
        );

        let mut min_y = f32::INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for v in &verts {
            let n = Vec3::from(v.normal);
            assert!(
                (n.length() - 1.0).abs() < 1e-5,
                "humanoid vertex normal is not unit length: {n:?}"
            );
            min_y = min_y.min(v.position[1]);
            max_y = max_y.max(v.position[1]);
        }
        assert!(
            (min_y - (-1.0)).abs() < 1e-4 && (max_y - 1.0).abs() < 1e-4,
            "humanoid height should span [-1.0, +1.0], got [{min_y}, {max_y}]"
        );

        let body_idx = &idx[parts.body_index_start as usize
            ..(parts.body_index_start + parts.body_index_count) as usize];
        let (body_tris, rem) = body_idx.as_chunks::<3>();
        assert!(rem.is_empty());
        for tri in body_tris {
            let v0 = verts[tri[0] as usize];
            let v1 = verts[tri[1] as usize];
            let v2 = verts[tri[2] as usize];
            let p0 = Vec3::from(v0.position);
            let p1 = Vec3::from(v1.position);
            let p2 = Vec3::from(v2.position);
            let geom_normal = (p1 - p0).cross(p2 - p0);
            assert!(
                geom_normal.length() > 1e-7,
                "degenerate humanoid body triangle: {tri:?}"
            );
            let avg_n =
                (Vec3::from(v0.normal) + Vec3::from(v1.normal) + Vec3::from(v2.normal)) / 3.0;
            assert!(
                geom_normal.dot(avg_n) > 0.0,
                "humanoid body triangle is not outward CCW"
            );
            let centroid = (p0 + p1 + p2) / 3.0;
            let spine = Vec3::new(0.0, centroid.y.clamp(-0.66, 0.20), 0.0);
            assert!(
                geom_normal.dot(centroid - spine) > 0.0,
                "humanoid body triangle does not face outward from capsule axis"
            );
        }

        let head_idx = &idx[parts.head_index_start as usize
            ..(parts.head_index_start + parts.head_index_count) as usize];
        let (head_tris, rem) = head_idx.as_chunks::<3>();
        assert!(rem.is_empty());
        let head_center = Vec3::new(0.0, 0.76, 0.0);
        for tri in head_tris {
            let p0 = Vec3::from(verts[tri[0] as usize].position);
            let p1 = Vec3::from(verts[tri[1] as usize].position);
            let p2 = Vec3::from(verts[tri[2] as usize].position);
            let geom_normal = (p1 - p0).cross(p2 - p0);
            assert!(
                geom_normal.length() > 1e-7,
                "degenerate humanoid head triangle: {tri:?}"
            );
            let centroid = (p0 + p1 + p2) / 3.0;
            assert!(
                geom_normal.dot(centroid - head_center) > 0.0,
                "humanoid head triangle is not outward CCW"
            );
        }

        let (plain_v, plain_i) = build_humanoid_mesh();
        assert_eq!(plain_v, verts);
        assert_eq!(plain_i, idx);
    }

    #[test]
    fn custom_deep_arena_mesh_has_inward_ccw_normals() {
        let min = [-14.0, 0.0, -36.0];
        let max = [14.0, 10.0, 6.0];
        let (verts, idx) = build_arena_mesh_with_bounds(min, max);
        assert_eq!(verts.len(), 24);
        assert_eq!(idx.len(), 36);

        let room_center = Vec3::new(0.0, 5.0, -15.0);
        let (tris, rem) = idx.as_chunks::<3>();
        assert!(rem.is_empty());
        for tri in tris {
            let v0 = verts[tri[0] as usize];
            let p0 = Vec3::from(v0.position);
            let p1 = Vec3::from(verts[tri[1] as usize].position);
            let p2 = Vec3::from(verts[tri[2] as usize].position);
            let geom_normal = (p1 - p0).cross(p2 - p0);
            assert!(geom_normal.length() > 1e-4);
            assert!(geom_normal.dot(Vec3::from(v0.normal)) > 0.0);
            let centroid = (p0 + p1 + p2) / 3.0;
            assert!(geom_normal.dot(room_center - centroid) > 0.0);
            for p in [p0, p1, p2] {
                assert!(p.x >= min[0] && p.x <= max[0]);
                assert!(p.y >= min[1] && p.y <= max[1]);
                assert!(p.z >= min[2] && p.z <= max[2]);
            }
        }
    }
}
