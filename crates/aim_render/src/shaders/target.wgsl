struct FrameUniforms {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,
    light_dir: vec4<f32>,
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
};

struct VertexOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) world_pos: vec3<f32>,
    @location(1) world_normal: vec3<f32>,
    @location(2) color_flash: vec4<f32>,
    @location(3) shade_params: vec4<f32>,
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
    let world_pos = (model * vec4<f32>(in.position, 1.0)).xyz;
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
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let n = normalize(in.world_normal);
    let l = normalize(frame.light_dir.xyz);
    let v = normalize(frame.camera_pos.xyz - in.world_pos);
    let h = normalize(l + v);

    let flash = clamp(in.color_flash.w, 0.0, 1.0);
    let base_color = clamp(in.color_flash.xyz, vec3<f32>(0.0), vec3<f32>(1.0));
    let flash_tint = vec3<f32>(1.0, 0.96, 0.82);
    let albedo = mix(base_color, flash_tint, flash * 0.85);

    // Wrapped Lambert diffuse + Blinn-Phong specular + Fresnel rim
    let wrap_ndotl = clamp((dot(n, l) + 0.35) / 1.35, 0.0, 1.0);
    let hemi = 0.5 + 0.5 * n.y;
    let spec = pow(max(dot(n, h), 0.0), 48.0) * 0.45;
    let rim = pow(1.0 - max(dot(n, v), 0.0), 3.0) * (0.28 + in.shade_params.y);

    let lit = albedo * (0.24 + 0.16 * hemi + 0.78 * wrap_ndotl)
        + vec3<f32>(spec + rim * 0.75)
        + flash_tint * (flash * 0.85);

    let srgb = pow(clamp(lit, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / 2.2));
    return vec4<f32>(srgb, 1.0);
}
