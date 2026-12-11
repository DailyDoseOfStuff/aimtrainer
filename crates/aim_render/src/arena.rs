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

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct WeaponVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub color_part: [f32; 4],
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

/// Builds a unit vertical capsule mesh with hemispheres centered at `y = +0.5` and `y = -0.5`
/// and radius `1.0`. All top-cap vertices have `y >= +0.5` and all bottom-cap vertices have
/// `y <= -0.5`, allowing `target.wgsl` (`TargetMeshKind::Pill`) to expand exact world capsules
/// of arbitrary `radius` and `half_len` with zero equator ambiguity.
pub fn build_pill_mesh(stacks: u32, slices: u32) -> (Vec<SphereVertex>, Vec<u16>) {
    let hemi_stacks = (stacks / 2).max(2);
    let slices = slices.max(3);
    let stride = slices + 1;

    let mut vertices = Vec::with_capacity(((2 * hemi_stacks + 2) * stride) as usize);
    let mut indices = Vec::with_capacity(((2 * hemi_stacks + 1) * slices * 6) as usize);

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
                position: [nx, 0.5 + ny, nz],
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
                position: [nx, -0.5 + ny, nz],
                normal: [nx, ny, nz],
            });
        }
    }

    let total_rings = 2 * hemi_stacks + 2;
    for r in 0..(total_rings - 1) {
        for j in 0..slices {
            let a = (r * stride + j) as u16;
            let b = ((r + 1) * stride + j) as u16;
            let c = ((r + 1) * stride + j + 1) as u16;
            let d = (r * stride + j + 1) as u16;

            if r > 0 {
                indices.extend_from_slice(&[a, d, c]);
            }
            if r + 1 < total_rings - 1 {
                indices.extend_from_slice(&[a, c, b]);
            }
        }
    }

    (vertices, indices)
}

/// Builds a multi-part first-person Desert Eagle (.50 AE) viewmodel mesh in local
/// right-hand coordinates (`+X` right, `+Y` up, `-Z` forward toward crosshair).
/// `color_part.w` encodes part type: `0.0` = polymer/frame/hand, `1.0` = blowback slide,
/// `2.0` = brushed stainless barrel/mag plate, `3.0` = glowing tritium sight dot,
/// `4.0` = glove/cuff (lit like polymer, never takes a weapon skin).
pub fn build_deagle_mesh() -> (Vec<WeaponVertex>, Vec<u16>) {
    let mut vertices = Vec::with_capacity(512);
    let mut indices = Vec::with_capacity(768);

    let push_quad = |verts: &mut Vec<WeaponVertex>,
                     idxs: &mut Vec<u16>,
                     pts: [[f32; 3]; 4],
                     color_part: [f32; 4]| {
        let p0 = glam::Vec3::from(pts[0]);
        let p1 = glam::Vec3::from(pts[1]);
        let p2 = glam::Vec3::from(pts[2]);
        let n = (p1 - p0).cross(p2 - p0).normalize_or_zero();
        let base = verts.len() as u16;
        for pos in pts {
            verts.push(WeaponVertex {
                position: pos,
                normal: [n.x, n.y, n.z],
                color_part,
            });
        }
        idxs.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    };

    // 8-corner tapered hexahedron: back [bl, br, tr, tl], front [bl, br, tr, tl]
    #[allow(clippy::too_many_arguments)]
    let push_hex = |verts: &mut Vec<WeaponVertex>,
                    idxs: &mut Vec<u16>,
                    back: [[f32; 3]; 4],
                    front: [[f32; 3]; 4],
                    color_part: [f32; 4]| {
        // Back (+Z)
        push_quad(
            verts,
            idxs,
            [back[0], back[1], back[2], back[3]],
            color_part,
        );
        // Front (-Z)
        push_quad(
            verts,
            idxs,
            [front[1], front[0], front[3], front[2]],
            color_part,
        );
        // Right (+X)
        push_quad(
            verts,
            idxs,
            [front[1], front[2], back[2], back[1]],
            color_part,
        );
        // Left (-X)
        push_quad(
            verts,
            idxs,
            [back[0], back[3], front[3], front[0]],
            color_part,
        );
        // Top (+Y)
        push_quad(
            verts,
            idxs,
            [back[3], back[2], front[2], front[3]],
            color_part,
        );
        // Bottom (-Y)
        push_quad(
            verts,
            idxs,
            [front[0], front[1], back[1], back[0]],
            color_part,
        );
    };

    let push_box = |verts: &mut Vec<WeaponVertex>,
                    idxs: &mut Vec<u16>,
                    min: [f32; 3],
                    max: [f32; 3],
                    color_part: [f32; 4]| {
        let [x0, y0, z0] = min;
        let [x1, y1, z1] = max;
        let back = [[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]];
        let front = [[x0, y0, z0], [x1, y0, z0], [x1, y1, z0], [x0, y1, z0]];
        push_hex(verts, idxs, back, front, color_part);
    };

    // Material/part palettes (linear RGB, part_id in W)
    let steel_slide = [0.76, 0.78, 0.82, 1.0];
    let steel_barrel = [0.80, 0.82, 0.86, 2.0];
    let steel_trim = [0.22, 0.24, 0.27, 2.0];
    let frame_dark = [0.14, 0.15, 0.17, 0.0];
    let grip_rubber = [0.06, 0.065, 0.075, 0.0];
    let bore_dark = [0.02, 0.02, 0.025, 0.0];
    let sight_body = [0.10, 0.11, 0.13, 1.0];
    let front_sight_body = [0.10, 0.11, 0.13, 2.0];
    let tritium_green = [0.18, 1.0, 0.42, 3.0];
    let tritium_rear = [0.88, 0.94, 1.0, 3.0];
    let glove_dark = [0.11, 0.115, 0.13, 4.0];
    let cuff_dark = [0.075, 0.08, 0.092, 4.0];

    // 1. Lower Receiver & Full-Length Heavy Dust Cover (fixed frame)
    push_box(
        &mut vertices,
        &mut indices,
        [-0.015, 0.012, -0.215],
        [0.015, 0.034, 0.068],
        frame_dark,
    );
    // Slanted front nose under muzzle
    push_hex(
        &mut vertices,
        &mut indices,
        [
            [-0.014, 0.012, -0.215],
            [0.014, 0.012, -0.215],
            [0.015, 0.034, -0.215],
            [-0.015, 0.034, -0.215],
        ],
        [
            [-0.012, 0.020, -0.228],
            [0.012, 0.020, -0.228],
            [0.014, 0.034, -0.228],
            [-0.014, 0.034, -0.228],
        ],
        frame_dark,
    );
    // Beaver-tail tang at rear of frame
    push_hex(
        &mut vertices,
        &mut indices,
        [
            [-0.013, 0.016, 0.088],
            [0.013, 0.016, 0.088],
            [0.014, 0.030, 0.086],
            [-0.014, 0.030, 0.086],
        ],
        [
            [-0.015, 0.012, 0.064],
            [0.015, 0.012, 0.064],
            [0.015, 0.034, 0.064],
            [-0.015, 0.034, 0.064],
        ],
        frame_dark,
    );

    // 2. Iconic Desert Eagle Tapered Triangular/Octagonal Fixed Barrel Shroud
    // Lower skirt (full width -> slight bevel), upper shroud (wide -> narrow top flat)
    push_hex(
        &mut vertices,
        &mut indices,
        [
            [-0.017, 0.034, -0.072],
            [0.017, 0.034, -0.072],
            [0.017, 0.048, -0.072],
            [-0.017, 0.048, -0.072],
        ],
        [
            [-0.016, 0.034, -0.228],
            [0.016, 0.034, -0.228],
            [0.016, 0.048, -0.228],
            [-0.016, 0.048, -0.228],
        ],
        steel_barrel,
    );
    push_hex(
        &mut vertices,
        &mut indices,
        [
            [-0.017, 0.048, -0.072],
            [0.017, 0.048, -0.072],
            [0.011, 0.072, -0.072],
            [-0.011, 0.072, -0.072],
        ],
        [
            [-0.016, 0.048, -0.228],
            [0.016, 0.048, -0.228],
            [0.010, 0.071, -0.228],
            [-0.010, 0.071, -0.228],
        ],
        steel_barrel,
    );
    // Top Picatinny rail blocks along barrel
    for i in 0..5 {
        let z1 = -0.084 - (i as f32) * 0.026;
        let z0 = z1 - 0.016;
        push_box(
            &mut vertices,
            &mut indices,
            [-0.0085, 0.071, z0],
            [0.0085, 0.076, z1],
            steel_trim,
        );
    }
    // Muzzle bore recess & crown ring
    push_box(
        &mut vertices,
        &mut indices,
        [-0.007, 0.042, -0.230],
        [0.007, 0.056, -0.227],
        bore_dark,
    );
    // Ramped front sight blade + green tritium dot
    push_hex(
        &mut vertices,
        &mut indices,
        [
            [-0.0025, 0.071, -0.205],
            [0.0025, 0.071, -0.205],
            [0.0025, 0.084, -0.205],
            [-0.0025, 0.084, -0.205],
        ],
        [
            [-0.0025, 0.071, -0.224],
            [0.0025, 0.071, -0.224],
            [0.0025, 0.076, -0.224],
            [-0.0025, 0.076, -0.224],
        ],
        front_sight_body,
    );
    push_box(
        &mut vertices,
        &mut indices,
        [-0.0018, 0.0785, -0.206],
        [0.0018, 0.0825, -0.204],
        tritium_green,
    );

    // 3. Reciprocating Rear Slide (part_id = 1.0 -> blows back on shot!)
    // Left & right slide rails around open ejection top
    push_hex(
        &mut vertices,
        &mut indices,
        [
            [-0.017, 0.034, 0.078],
            [0.017, 0.034, 0.078],
            [0.017, 0.050, 0.078],
            [-0.017, 0.050, 0.078],
        ],
        [
            [-0.017, 0.034, -0.071],
            [0.017, 0.034, -0.071],
            [0.017, 0.050, -0.071],
            [-0.017, 0.050, -0.071],
        ],
        steel_slide,
    );
    // Rear slide upper body (behind ejection port)
    push_hex(
        &mut vertices,
        &mut indices,
        [
            [-0.017, 0.050, 0.078],
            [0.017, 0.050, 0.078],
            [0.012, 0.072, 0.076],
            [-0.012, 0.072, 0.076],
        ],
        [
            [-0.017, 0.050, -0.010],
            [0.017, 0.050, -0.010],
            [0.012, 0.072, -0.010],
            [-0.012, 0.072, -0.010],
        ],
        steel_slide,
    );
    // Front slide bridge (in front of ejection port)
    push_hex(
        &mut vertices,
        &mut indices,
        [
            [-0.017, 0.050, -0.050],
            [0.017, 0.050, -0.050],
            [0.012, 0.072, -0.050],
            [-0.012, 0.072, -0.050],
        ],
        [
            [-0.017, 0.050, -0.071],
            [0.017, 0.050, -0.071],
            [0.011, 0.072, -0.071],
            [-0.011, 0.072, -0.071],
        ],
        steel_slide,
    );
    // Dark breech/chamber visible in open-top ejection port
    push_box(
        &mut vertices,
        &mut indices,
        [-0.010, 0.048, -0.050],
        [0.010, 0.062, -0.010],
        bore_dark,
    );
    // Rear slide serration ribs & ambidextrous safety wing
    for i in 0..5 {
        let z1 = 0.068 - (i as f32) * 0.0085;
        let z0 = z1 - 0.004;
        push_box(
            &mut vertices,
            &mut indices,
            [-0.0182, 0.039, z0],
            [-0.0168, 0.060, z1],
            steel_trim,
        );
        push_box(
            &mut vertices,
            &mut indices,
            [0.0168, 0.039, z0],
            [0.0182, 0.060, z1],
            steel_trim,
        );
    }
    // Two-post rear notch iron sight + twin rear tritium dots
    push_box(
        &mut vertices,
        &mut indices,
        [-0.0105, 0.071, 0.056],
        [-0.0032, 0.082, 0.072],
        sight_body,
    );
    push_box(
        &mut vertices,
        &mut indices,
        [0.0032, 0.071, 0.056],
        [0.0105, 0.082, 0.072],
        sight_body,
    );
    push_box(
        &mut vertices,
        &mut indices,
        [-0.0082, 0.076, 0.071],
        [-0.0052, 0.079, 0.073],
        tritium_rear,
    );
    push_box(
        &mut vertices,
        &mut indices,
        [0.0052, 0.076, 0.071],
        [0.0082, 0.079, 0.073],
        tritium_rear,
    );

    // External hammer at rear
    push_hex(
        &mut vertices,
        &mut indices,
        [
            [-0.0045, 0.032, 0.092],
            [0.0045, 0.032, 0.092],
            [0.0045, 0.056, 0.096],
            [-0.0045, 0.056, 0.096],
        ],
        [
            [-0.0045, 0.032, 0.076],
            [0.0045, 0.032, 0.076],
            [0.0045, 0.052, 0.078],
            [-0.0045, 0.052, 0.078],
        ],
        steel_trim,
    );

    // 4. Squared Combat Trigger Guard + Curved Trigger
    // Lower guard bar
    push_box(
        &mut vertices,
        &mut indices,
        [-0.006, -0.025, -0.044],
        [0.006, -0.017, 0.018],
        frame_dark,
    );
    // Front vertical guard post
    push_hex(
        &mut vertices,
        &mut indices,
        [
            [-0.006, -0.025, -0.036],
            [0.006, -0.025, -0.036],
            [0.006, 0.012, -0.044],
            [-0.006, 0.012, -0.044],
        ],
        [
            [-0.006, -0.025, -0.044],
            [0.006, -0.025, -0.044],
            [0.006, 0.012, -0.052],
            [-0.006, 0.012, -0.052],
        ],
        frame_dark,
    );
    // Trigger blade
    push_hex(
        &mut vertices,
        &mut indices,
        [
            [-0.003, -0.012, -0.005],
            [0.003, -0.012, -0.005],
            [0.003, 0.012, -0.012],
            [-0.003, 0.012, -0.012],
        ],
        [
            [-0.003, -0.012, -0.011],
            [0.003, -0.012, -0.011],
            [0.003, 0.012, -0.018],
            [-0.003, 0.012, -0.018],
        ],
        steel_trim,
    );

    // 5. Angled Wide Grip + Wraparound Panels + Flared Magazine Baseplate
    push_hex(
        &mut vertices,
        &mut indices,
        [
            [-0.017, -0.108, 0.046],
            [0.017, -0.108, 0.046],
            [0.017, -0.108, 0.102],
            [-0.017, -0.108, 0.102],
        ],
        [
            [-0.016, 0.014, 0.014],
            [0.016, 0.014, 0.014],
            [0.016, 0.014, 0.072],
            [-0.016, 0.014, 0.072],
        ],
        frame_dark,
    );
    // Wraparound rubber grip side panels
    push_hex(
        &mut vertices,
        &mut indices,
        [
            [-0.020, -0.100, 0.050],
            [0.020, -0.100, 0.050],
            [0.020, -0.100, 0.100],
            [-0.020, -0.100, 0.100],
        ],
        [
            [-0.019, 0.006, 0.021],
            [0.019, 0.006, 0.021],
            [0.019, 0.006, 0.070],
            [-0.019, 0.006, 0.070],
        ],
        grip_rubber,
    );
    // Flared stainless magazine baseplate
    push_hex(
        &mut vertices,
        &mut indices,
        [
            [-0.019, -0.120, 0.048],
            [0.019, -0.120, 0.048],
            [0.019, -0.120, 0.106],
            [-0.019, -0.120, 0.106],
        ],
        [
            [-0.017, -0.108, 0.046],
            [0.017, -0.108, 0.046],
            [0.017, -0.108, 0.103],
            [-0.017, -0.108, 0.103],
        ],
        steel_barrel,
    );

    // 6. Tactical Gloved Hand Holding the Grip (mirrors cleanly between Right & Left hand)
    // Palm / knuckles wrapping right/outer side and front strap of grip
    push_hex(
        &mut vertices,
        &mut indices,
        [
            [-0.022, -0.095, 0.040],
            [0.025, -0.095, 0.040],
            [0.025, -0.095, 0.112],
            [-0.022, -0.095, 0.112],
        ],
        [
            [-0.021, -0.012, 0.012],
            [0.024, -0.012, 0.012],
            [0.024, -0.012, 0.088],
            [-0.021, -0.012, 0.088],
        ],
        glove_dark,
    );
    // Thumb resting along inner/left frame side
    push_box(
        &mut vertices,
        &mut indices,
        [-0.025, -0.004, -0.008],
        [-0.016, 0.020, 0.074],
        glove_dark,
    );
    // Trigger finger resting cleanly along outer frame above guard
    push_box(
        &mut vertices,
        &mut indices,
        [0.016, 0.002, -0.046],
        [0.026, 0.018, 0.036],
        glove_dark,
    );
    // Forearm / wrist cuff extending back toward bottom edge of view
    push_hex(
        &mut vertices,
        &mut indices,
        [
            [-0.026, -0.145, 0.180],
            [0.044, -0.145, 0.180],
            [0.046, -0.055, 0.175],
            [-0.024, -0.055, 0.175],
        ],
        [
            [-0.022, -0.100, 0.068],
            [0.028, -0.100, 0.068],
            [0.028, -0.022, 0.066],
            [-0.022, -0.022, 0.066],
        ],
        cuff_dark,
    );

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

    #[test]
    fn pill_mesh_has_outward_ccw_normals_and_exact_capsule_height() {
        let (verts, idx) = build_pill_mesh(16, 24);
        assert!(!verts.is_empty());
        assert!(!idx.is_empty());

        for v in &verts {
            let n = Vec3::from(v.normal);
            assert!(
                (n.length() - 1.0).abs() < 1e-5,
                "pill vertex normal is not unit length: {n:?}"
            );
            assert!(
                v.position[1].abs() >= 0.5 - 1e-5,
                "pill vertex y={} must stay separated from equator y=0",
                v.position[1]
            );
        }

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
                geom_normal.length() > 1e-7,
                "degenerate pill triangle: {tri:?}"
            );
            let avg_n =
                (Vec3::from(v0.normal) + Vec3::from(v1.normal) + Vec3::from(v2.normal)) / 3.0;
            assert!(
                geom_normal.dot(avg_n) > 0.0,
                "pill triangle is not outward CCW"
            );
            let centroid = (p0 + p1 + p2) / 3.0;
            let spine = Vec3::new(0.0, centroid.y.clamp(-0.5, 0.5), 0.0);
            assert!(
                geom_normal.dot(centroid - spine) > 0.0,
                "pill triangle does not face outward from capsule axis"
            );
        }

        // Verify world transform matches vs_main expansion: height == 2*half_len + 2*radius
        for (radius, half_len) in [(0.35_f32, 0.525_f32), (0.52_f32, 0.0_f32)] {
            let mut min_y = f32::INFINITY;
            let mut max_y = f32::NEG_INFINITY;
            let mut max_xz = 0.0_f32;
            for v in &verts {
                let is_top = v.position[1] > 0.0;
                let y_base = if is_top {
                    v.position[1] - 0.5
                } else {
                    v.position[1] + 0.5
                };
                let y_shift = if is_top { half_len } else { -half_len };
                let world_x = v.position[0] * radius;
                let world_y = y_base * radius + y_shift;
                let world_z = v.position[2] * radius;
                min_y = min_y.min(world_y);
                max_y = max_y.max(world_y);
                max_xz = max_xz.max(world_x.hypot(world_z));
            }
            let expected_h = 2.0 * half_len + 2.0 * radius;
            assert!(
                ((max_y - min_y) - expected_h).abs() < 1e-4,
                "expected pill height {expected_h}, got {}",
                max_y - min_y
            );
            assert!(
                (max_xz - radius).abs() < 1e-4,
                "expected pill radius {radius}, got {max_xz}"
            );
        }
    }

    #[test]
    fn deagle_mesh_has_outward_ccw_normals_and_all_parts() {
        let (verts, idx) = build_deagle_mesh();
        assert!(!verts.is_empty());
        assert!(!idx.is_empty());

        let mut has_frame = false;
        let mut has_slide = false;
        let mut has_barrel = false;
        let mut has_sight = false;
        let mut has_glove = false;
        for v in &verts {
            let n = Vec3::from(v.normal);
            assert!(
                (n.length() - 1.0).abs() < 1e-4,
                "deagle vertex normal is not unit length: {n:?}"
            );
            match v.color_part[3] as u32 {
                0 => has_frame = true,
                1 => has_slide = true,
                2 => has_barrel = true,
                3 => has_sight = true,
                4 => has_glove = true,
                other => panic!("unexpected deagle part_id {other}"),
            }
        }
        assert!(has_frame && has_slide && has_barrel && has_sight && has_glove);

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
                geom_normal.length() > 1e-9,
                "degenerate deagle triangle: {tri:?}"
            );
            let avg_n =
                (Vec3::from(v0.normal) + Vec3::from(v1.normal) + Vec3::from(v2.normal)) / 3.0;
            assert!(
                geom_normal.dot(avg_n) > 0.0,
                "deagle triangle winding does not match outward normal"
            );
        }
    }

    #[test]
    fn deagle_parts_keep_glove_separate_from_the_skinnable_frame() {
        let (verts, _) = build_deagle_mesh();
        let ids: std::collections::BTreeSet<i32> =
            verts.iter().map(|v| v.color_part[3] as i32).collect();
        assert_eq!(ids.into_iter().collect::<Vec<_>>(), vec![0, 1, 2, 3, 4]);
    }
}
