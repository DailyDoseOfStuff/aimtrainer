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

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
};

struct InstanceInput {
    @location(2) model_col0: vec4<f32>,
    @location(3) model_col1: vec4<f32>,
    @location(4) model_col2: vec4<f32>,
    @location(5) model_col3: vec4<f32>,
    @location(6) color_flash: vec4<f32>,
    @location(7) shade_params: vec4<f32>,
    @location(8) extra_params: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) color_flash: vec4<f32>,
    @location(3) shade_params: vec4<f32>,
    @location(4) extra_params: vec4<f32>,
};

@vertex
fn vs_main(in: VertexInput, inst: InstanceInput) -> VertexOutput {
    var out: VertexOutput;
    let model = mat4x4<f32>(
        inst.model_col0,
        inst.model_col1,
        inst.model_col2,
        inst.model_col3,
    );
    var local_pos = in.position;
    var world_offset = vec3<f32>(0.0);
    if inst.shade_params.z > 1.5 {
        let is_top = in.position.y > 0.0;
        local_pos.y = select(in.position.y + 0.5, in.position.y - 0.5, is_top);
        let half_len = max(inst.extra_params.w, 0.0);
        world_offset.y = select(-half_len, half_len, is_top);
    }
    let world_pos = (model * vec4<f32>(local_pos, 1.0)).xyz + world_offset;
    let normal_rot = mat3x3<f32>(
        inst.model_col0.xyz,
        inst.model_col1.xyz,
        inst.model_col2.xyz,
    );
    out.clip_pos = frame.view_proj * vec4<f32>(world_pos, 1.0);
    out.world_pos = world_pos;
    out.world_normal = normalize(normal_rot * in.normal);
    out.color_flash = inst.color_flash;
    out.shade_params = inst.shade_params;
    out.extra_params = inst.extra_params;
    return out;
}

fn shade_surface(
    in: VertexOutput,
    base_color: vec3<f32>,
    flash: f32,
    rim_scale: f32,
) -> vec4<f32> {
    let n = normalize(in.world_normal);
    let l = normalize(frame.light_dir.xyz);
    let v = normalize(frame.camera_pos.xyz - in.world_pos);
    let h = normalize(l + v);

    let flash_tint = clamp(frame.hit_target_color.rgb, vec3<f32>(0.0), vec3<f32>(1.5));
    let albedo = mix(base_color, flash_tint, flash * 0.85);

    let metallic = clamp(frame.target_material.x, 0.0, 1.0);
    let smoothness = clamp(frame.target_material.y, 0.0, 1.0);

    let wrap_ndotl = clamp((dot(n, l) + 0.35) / 1.35, 0.0, 1.0);
    let hemi = 0.5 + 0.5 * n.y;
    let spec_pow = mix(16.0, 80.0, smoothness);
    let spec_strength = mix(0.15, 0.75, smoothness) * mix(1.0, 1.4, metallic);
    let spec = pow(max(dot(n, h), 0.0), spec_pow) * spec_strength;
    let spec_tint = mix(vec3<f32>(1.0), albedo, metallic);
    let diffuse_scale = 1.0 - 0.65 * metallic;
    let rim = pow(1.0 - max(dot(n, v), 0.0), 3.0) * (0.28 + in.shade_params.y) * rim_scale;

    let lit = albedo * diffuse_scale * (0.24 + 0.16 * hemi + 0.78 * wrap_ndotl)
        + spec_tint * spec
        + vec3<f32>(rim * 0.75)
        + flash_tint * (flash * 0.85);

    let srgb = pow(clamp(lit, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / 2.2));
    return vec4<f32>(srgb, 1.0);
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let flash = clamp(in.color_flash.w, 0.0, 1.0);
    let base_color = clamp(in.color_flash.xyz, vec3<f32>(0.0), vec3<f32>(1.0));
    return shade_surface(in, base_color, flash, 1.0);
}

@fragment
fn fs_head(in: VertexOutput) -> @location(0) vec4<f32> {
    let head_flash = clamp(max(in.extra_params.x, in.color_flash.w * 0.15), 0.0, 1.0);
    let raw_base = clamp(in.color_flash.xyz, vec3<f32>(0.0), vec3<f32>(1.0));
    let head_base = clamp(raw_base * 1.15 + vec3<f32>(0.04, 0.14, 0.18), vec3<f32>(0.0), vec3<f32>(1.0));
    return shade_surface(in, head_base, head_flash, 1.25);
}
