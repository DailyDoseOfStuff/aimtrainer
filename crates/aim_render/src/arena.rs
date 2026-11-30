use std::f32::consts::{PI, TAU};

pub const MAX_TARGET_INSTANCES: usize = 256;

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
    let [x0, y0, z0] = ARENA_BOUNDS_MIN;
    let [x1, y1, z1] = ARENA_BOUNDS_MAX;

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
}
