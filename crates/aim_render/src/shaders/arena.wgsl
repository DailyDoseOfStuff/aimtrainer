struct FrameUniforms {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    light_dir: vec4<f32>,
    arena_floor_tint: vec4<f32>,
    arena_wall_tint: vec4<f32>,
    arena_sky_tint: vec4<f32>,
    hit_target_color: vec4<f32>,
    target_material: vec4<f32>,
    map_floor: vec4<f32>,
    map_wall: vec4<f32>,
    map_grid: vec4<f32>,
    map_sky: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> frame: FrameUniforms;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) surface_kind: u32,
};

struct VertexOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) @interpolate(flat) surface_kind: u32,
};

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    out.clip_pos = frame.view_proj * vec4<f32>(in.position, 1.0);
    out.world_pos = in.position;
    out.normal = in.normal;
    out.surface_kind = in.surface_kind;
    return out;
}

fn grid_line_factor(coord: vec2<f32>, spacing: f32, half_width_px: f32) -> f32 {
    let scaled = coord / spacing;
    let deriv = max(fwidth(scaled), vec2<f32>(1e-5, 1e-5));
    let dist_to_line = abs(fract(scaled - 0.5) - 0.5) / deriv;
    let line = min(dist_to_line.x, dist_to_line.y);
    return 1.0 - smoothstep(half_width_px * 0.5, half_width_px * 0.5 + 1.0, line);
}

fn axis_line_factor(value: f32, spacing_offset: f32, half_width_px: f32) -> f32 {
    let d = max(fwidth(value), 1e-5);
    let dist = abs(value - spacing_offset) / d;
    return 1.0 - smoothstep(half_width_px * 0.5, half_width_px * 0.5 + 1.0, dist);
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let n = normalize(in.normal);
    let l = normalize(frame.light_dir.xyz);
    let dist = length(in.world_pos - frame.camera_pos.xyz);
    let grid_fade = 1.0 - smoothstep(14.0, 56.0, dist);

    var albedo = vec3<f32>(0.05, 0.06, 0.08);

    if in.surface_kind == 0u {
        // Floor: crisp 1.0m major and 0.5m minor anti-aliased grid
        let tile = max(frame.arena_floor_tint.w, 0.1);
        let major = grid_line_factor(in.world_pos.xz * tile, 1.0, 1.35);
        let minor = grid_line_factor(in.world_pos.xz * tile, 0.5, 0.9);
        let base_floor = vec3<f32>(0.045, 0.058, 0.078);
        let minor_col = vec3<f32>(0.082, 0.108, 0.145);
        let major_col = vec3<f32>(0.155, 0.220, 0.305);
        albedo = mix(base_floor, minor_col, minor * 0.55 * grid_fade);
        albedo = mix(albedo, major_col, major * 0.90 * grid_fade);
        albedo = albedo * clamp(frame.arena_floor_tint.xyz, vec3<f32>(0.0), vec3<f32>(2.0));
    } else if in.surface_kind == 1u {
        // Target wall (-Z): dark matte backdrop with subtle 1.0m grid + center crosshair axes
        let tile = max(frame.arena_wall_tint.w, 0.1);
        let major = grid_line_factor(in.world_pos.xy * tile, 1.0, 1.1);
        let axis_x = axis_line_factor(in.world_pos.x, 0.0, 1.3);
        let axis_y = axis_line_factor(in.world_pos.y, 1.6, 1.3);
        let base_wall = vec3<f32>(0.036, 0.045, 0.066);
        let grid_col = vec3<f32>(0.078, 0.105, 0.148);
        let axis_col = vec3<f32>(0.125, 0.175, 0.245);
        albedo = mix(base_wall, grid_col, major * 0.70);
        albedo = mix(albedo, axis_col, max(axis_x, axis_y) * 0.75);
        albedo = albedo * clamp(frame.arena_wall_tint.xyz, vec3<f32>(0.0), vec3<f32>(2.0));
    } else if in.surface_kind == 2u {
        // Side / back walls
        var wall_uv = in.world_pos.xy;
        if abs(n.x) > 0.5 {
            wall_uv = in.world_pos.zy;
        }
        let tile = max(frame.arena_wall_tint.w, 0.1);
        let major = grid_line_factor(wall_uv * tile, 1.0, 1.0);
        let base_side = vec3<f32>(0.030, 0.038, 0.054);
        let grid_col = vec3<f32>(0.068, 0.090, 0.124);
        albedo = mix(base_side, grid_col, major * 0.65 * grid_fade);
        albedo = albedo * clamp(frame.arena_wall_tint.xyz, vec3<f32>(0.0), vec3<f32>(2.0));
    } else {
        // Ceiling
        let major = grid_line_factor(in.world_pos.xz, 2.0, 1.0);
        let base_ceil = vec3<f32>(0.024, 0.030, 0.044);
        let grid_col = vec3<f32>(0.052, 0.070, 0.098);
        albedo = mix(base_ceil, grid_col, major * 0.55 * grid_fade);
        albedo = albedo * clamp(frame.arena_sky_tint.xyz, vec3<f32>(0.0), vec3<f32>(2.0));
    }

    // Subtle directional + hemisphere lighting + corner/distance depth cueing
    let ndotl = max(dot(n, l), 0.0);
    let hemi = 0.5 + 0.5 * n.y;
    let lighting = 0.45 + 0.25 * hemi + 0.35 * ndotl;

    // Gentle distance fog toward cool dark slate so room depth reads clearly
    let fog_scale = clamp(frame.arena_sky_tint.w, 0.0, 2.0);
    let fog_factor = clamp((dist - 6.0) / 48.0, 0.0, 0.35) * fog_scale;
    let fog_color = vec3<f32>(0.028, 0.036, 0.052) * clamp(frame.arena_sky_tint.xyz, vec3<f32>(0.0), vec3<f32>(2.0));
    let linear_rgb = mix(albedo * lighting, fog_color, fog_factor);
    let srgb = pow(clamp(linear_rgb, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / 2.2));
    return vec4<f32>(srgb, 1.0);
}
