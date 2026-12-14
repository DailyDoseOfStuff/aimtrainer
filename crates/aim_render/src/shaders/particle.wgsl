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

struct InstanceInput {
    @location(0) pos_size: vec4<f32>,
    @location(1) color_alpha: vec4<f32>,
    @location(2) vel_kind: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color_alpha: vec4<f32>,
    @location(2) kind: f32,
};

@vertex
fn vs_main(
    @builtin(vertex_index) vid: u32,
    inst: InstanceInput,
) -> VertexOutput {
    var out: VertexOutput;
    if inst.pos_size.w <= 0.0001 || inst.color_alpha.a <= 0.001 {
        out.clip_pos = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        out.uv = vec2<f32>(0.0);
        out.color_alpha = vec4<f32>(0.0);
        out.kind = 0.0;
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
    let kind = inst.vel_kind.w;

    var world_pos = inst.pos_size.xyz;
    if kind < 0.5 {
        let to_cam = normalize(frame.camera_pos.xyz - inst.pos_size.xyz);
        let up_ref = select(
            vec3<f32>(0.0, 1.0, 0.0),
            vec3<f32>(1.0, 0.0, 0.0),
            abs(to_cam.y) > 0.98,
        );
        let right = normalize(cross(up_ref, to_cam));
        let up = cross(to_cam, right);
        world_pos = inst.pos_size.xyz + (right * corner.x + up * corner.y) * inst.pos_size.w;
    } else {
        let seg = inst.vel_kind.xyz;
        let seg_len = max(length(seg), 0.001);
        let seg_dir = seg / seg_len;
        let mid = inst.pos_size.xyz + seg * 0.5;
        let to_cam = normalize(frame.camera_pos.xyz - mid);
        let raw_perp = cross(to_cam, seg_dir);
        let perp_len = length(raw_perp);
        let up_ref = select(
            vec3<f32>(0.0, 1.0, 0.0),
            vec3<f32>(1.0, 0.0, 0.0),
            abs(to_cam.y) > 0.98,
        );
        let fallback_perp = normalize(cross(up_ref, to_cam));
        let perp = select(fallback_perp, raw_perp / max(perp_len, 1e-5), perp_len > 1e-4);
        let u = corner.x * 0.5 + 0.5;
        world_pos = inst.pos_size.xyz + seg * u + perp * (corner.y * inst.pos_size.w);
    }

    out.clip_pos = frame.view_proj * vec4<f32>(world_pos, 1.0);
    out.uv = corner;
    out.color_alpha = inst.color_alpha;
    out.kind = kind;
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    if in.color_alpha.a <= 0.001 {
        discard;
    }

    var glow = 1.0;
    if in.kind < 0.5 {
        let r = length(in.uv);
        if r > 1.0 {
            discard;
        }
        glow = pow(1.0 - r, 1.4);
    } else {
        let edge = 1.0 - abs(in.uv.y);
        if edge <= 0.0 {
            discard;
        }
        let along = 0.35 + 0.65 * (1.0 - abs(in.uv.x));
        glow = pow(edge, 1.2) * along;
    }

    let linear_rgb = in.color_alpha.rgb * (0.75 + 0.65 * glow);
    let srgb = pow(clamp(linear_rgb, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / 2.2));
    return vec4<f32>(srgb, clamp(in.color_alpha.a * glow, 0.0, 1.0));
}
