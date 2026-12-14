struct FrameUniforms {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    light_dir: vec4<f32>,
    arena_floor_tint: vec4<f32>,
    arena_wall_tint: vec4<f32>,
    arena_sky_tint: vec4<f32>,
    hit_target_color: vec4<f32>,
    target_material: vec4<f32>, // x=metallic, y=smoothness, z=hb_scale, w=hb_opacity
    map_floor: vec4<f32>,
    map_wall: vec4<f32>,
    map_grid: vec4<f32>,
    map_sky: vec4<f32>,
};

@group(0) @binding(0)
var<uniform> frame: FrameUniforms;

struct InstanceInput {
    @location(2) model_col0: vec4<f32>,
    @location(3) model_col1: vec4<f32>,
    @location(4) model_col2: vec4<f32>,
    @location(5) model_col3: vec4<f32>,
    @location(6) color_flash: vec4<f32>,
    @location(7) shade_params: vec4<f32>,
    @location(8) extra_params: vec4<f32>, // x=head_flash, y=health_ratio, z=raw_radius, w=0.0
};

struct VertexOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) @interpolate(flat) health_opacity: vec2<f32>,
};

@vertex
fn vs_main(
    @builtin(vertex_index) vid: u32,
    inst: InstanceInput,
) -> VertexOutput {
    var out: VertexOutput;
    let health_ratio = inst.extra_params.y;
    let scale = frame.target_material.z;
    let opacity = clamp(frame.target_material.w, 0.0, 1.0);

    if health_ratio < 0.0 || scale <= 0.001 || opacity <= 0.001 || inst.shade_params.w < 0.5 {
        out.clip_pos = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        out.uv = vec2<f32>(0.0);
        out.health_opacity = vec2<f32>(0.0);
        return out;
    }

    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0,  1.0),
    );
    let corner = corners[vid];
    let center = inst.model_col3.xyz;
    let raw_radius = max(inst.extra_params.z, 0.05);
    let pill_offset = select(0.0, max(inst.extra_params.w, 0.0), inst.shade_params.z > 1.5);
    let bar_center = center + vec3<f32>(0.0, pill_offset + raw_radius * 1.35, 0.0);

    let to_cam = normalize(frame.camera_pos.xyz - bar_center);
    let up_ref = select(
        vec3<f32>(0.0, 1.0, 0.0),
        vec3<f32>(1.0, 0.0, 0.0),
        abs(to_cam.y) > 0.98,
    );
    let right = normalize(cross(up_ref, to_cam));
    let up = cross(to_cam, right);

    let half_w = max(raw_radius * 1.15, 0.24) * scale;
    let half_h = max(raw_radius * 0.14, 0.032) * scale;
    let world_pos = bar_center + right * (corner.x * half_w) + up * (corner.y * half_h);

    out.clip_pos = frame.view_proj * vec4<f32>(world_pos, 1.0);
    out.uv = corner * 0.5 + vec2<f32>(0.5, 0.5);
    out.health_opacity = vec2<f32>(clamp(health_ratio, 0.0, 1.0), opacity);
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let ratio = in.health_opacity.x;
    let opacity = in.health_opacity.y;
    if opacity <= 0.001 {
        discard;
    }
    let border_x = 0.04;
    let border_y = 0.16;
    let inner_x = clamp((in.uv.x - border_x) / (1.0 - 2.0 * border_x), 0.0, 1.0);
    let in_inner = in.uv.x >= border_x && in.uv.x <= (1.0 - border_x)
        && in.uv.y >= border_y && in.uv.y <= (1.0 - border_y);

    if !in_inner {
        return vec4<f32>(0.05, 0.07, 0.10, opacity * 0.9);
    }

    if inner_x <= ratio {
        let low = vec3<f32>(0.96, 0.22, 0.18);
        let mid = vec3<f32>(0.98, 0.78, 0.16);
        let high = vec3<f32>(0.18, 0.94, 0.44);
        var col = mix(low, mid, clamp(ratio * 2.0, 0.0, 1.0));
        col = mix(col, high, clamp((ratio - 0.5) * 2.0, 0.0, 1.0));
        return vec4<f32>(col, opacity);
    }

    return vec4<f32>(0.14, 0.16, 0.20, opacity * 0.75);
}
