struct WeaponUniforms {
    view_proj: mat4x4<f32>,
    model: mat4x4<f32>,
    light_dir: vec4<f32>,
    params: vec4<f32>, // x = hand_sign (+1 right, -1 left), y = slide_blowback, z = muzzle_flash, w = aspect_unused
};

@group(0) @binding(0)
var<uniform> weapon: WeaponUniforms;

struct VertexInput {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color_part: vec4<f32>,
};

struct VertexOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) view_pos: vec3<f32>,
    @location(1) view_normal: vec3<f32>,
    @location(2) color_part: vec4<f32>,
};

@vertex
fn vs_main(in: VertexInput) -> VertexOutput {
    var out: VertexOutput;
    let hand_sign = select(-1.0, 1.0, weapon.params.x >= 0.0);
    let part_id = in.color_part.w;

    var local_pos = in.position;
    if part_id > 0.5 && part_id < 1.5 {
        // Reciprocating Desert Eagle slide blows back along +Z toward camera
        local_pos.z += weapon.params.y;
    }
    local_pos.x *= hand_sign;

    var local_norm = in.normal;
    local_norm.x *= hand_sign;

    let view_pos = (weapon.model * vec4<f32>(local_pos, 1.0)).xyz;
    let normal_rot = mat3x3<f32>(
        weapon.model[0].xyz,
        weapon.model[1].xyz,
        weapon.model[2].xyz,
    );
    out.clip_pos = weapon.view_proj * vec4<f32>(view_pos, 1.0);
    out.view_pos = view_pos;
    out.view_normal = normalize(normal_rot * local_norm);
    out.color_part = in.color_part;
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let part_id = in.color_part.w;
    let albedo = clamp(in.color_part.rgb, vec3<f32>(0.0), vec3<f32>(1.0));

    // Tritium front/rear sight dots remain crisp and self-illuminated
    if part_id > 2.5 {
        let srgb = pow(clamp(albedo * 1.15, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / 2.2));
        return vec4<f32>(srgb, 1.0);
    }

    let n = normalize(in.view_normal);
    let l = normalize(weapon.light_dir.xyz);
    let v = normalize(-in.view_pos);
    let h = normalize(l + v);

    // Part 1 (slide) and Part 2 (heavy barrel / mag plate) are brushed stainless steel
    let is_metal = part_id > 0.5;
    let metallic = select(0.10, 0.86, is_metal);
    let spec_pow = select(22.0, 64.0, is_metal);
    let spec_strength = select(0.18, 0.85, is_metal);

    let wrap_ndotl = clamp((dot(n, l) + 0.35) / 1.35, 0.0, 1.0);
    let fill_l = normalize(vec3<f32>(-0.6, 0.25, 0.7));
    let fill_ndotl = max(dot(n, fill_l), 0.0) * 0.28;
    let hemi = 0.5 + 0.5 * n.y;
    let spec = pow(max(dot(n, h), 0.0), spec_pow) * spec_strength;
    let spec_tint = mix(vec3<f32>(1.0), albedo, metallic);
    let rim = pow(1.0 - max(dot(n, v), 0.0), 3.2) * select(0.12, 0.32, is_metal);

    let diffuse_scale = 1.0 - 0.55 * metallic;
    let muzzle_glow = weapon.params.z * 0.22 * max(0.0, 1.0 + in.view_pos.z * 1.2);
    let lit = albedo * diffuse_scale * (0.28 + 0.20 * hemi + 0.78 * wrap_ndotl + fill_ndotl)
        + spec_tint * spec
        + albedo * rim
        + vec3<f32>(1.0, 0.65, 0.22) * muzzle_glow;

    let srgb = pow(clamp(lit, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / 2.2));
    return vec4<f32>(srgb, 1.0);
}
