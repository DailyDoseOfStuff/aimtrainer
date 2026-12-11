struct WeaponUniforms {
    view_proj: mat4x4<f32>,
    model: mat4x4<f32>,
    light_dir: vec4<f32>,
    params: vec4<f32>, // x = hand_sign (+1 right, -1 left), y = slide_blowback, z = muzzle_flash, w = aspect_unused
    // Weapon skin (see WeaponSkin::shader_params). skin_frame.w = pattern id, 0 = stock look.
    skin_frame: vec4<f32>,
    skin_metal: vec4<f32>,  // rgb + blend toward it for slide/barrel parts
    skin_accent: vec4<f32>, // rgb + glow strength
    skin_misc: vec4<f32>,   // x = time (s), y = pattern scale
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
    @location(3) local_pos: vec3<f32>,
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
    out.local_pos = in.position;
    return out;
}

fn hash3(p: vec3<f32>) -> f32 {
    let q = fract(p * vec3<f32>(0.1031, 0.1030, 0.0973));
    let r = q + dot(q, q.yzx + 33.33);
    return fract((r.x + r.y) * r.z);
}

fn value_noise(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    let a = mix(mix(hash3(i), hash3(i + vec3<f32>(1.0, 0.0, 0.0)), u.x),
                mix(hash3(i + vec3<f32>(0.0, 1.0, 0.0)), hash3(i + vec3<f32>(1.0, 1.0, 0.0)), u.x), u.y);
    let b = mix(mix(hash3(i + vec3<f32>(0.0, 0.0, 1.0)), hash3(i + vec3<f32>(1.0, 0.0, 1.0)), u.x),
                mix(hash3(i + vec3<f32>(0.0, 1.0, 1.0)), hash3(i + vec3<f32>(1.0, 1.0, 1.0)), u.x), u.y);
    return mix(a, b, u.z);
}

fn hue_rgb(h: f32) -> vec3<f32> {
    let k = fract(vec3<f32>(h) + vec3<f32>(0.0, 2.0 / 3.0, 1.0 / 3.0)) * 6.0 - 3.0;
    return clamp(abs(k) - 1.0, vec3<f32>(0.0), vec3<f32>(1.0));
}

fn luma(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

struct Skinned {
    albedo: vec3<f32>,
    glow: vec3<f32>,
};

// Recolour one fragment for the active skin. Keeps the stock part's relative
// brightness so grips, bores and sight bodies stay darker than flat panels.
fn apply_skin(albedo: vec3<f32>, part_id: f32, p: vec3<f32>, n: vec3<f32>, v: vec3<f32>) -> Skinned {
    var out: Skinned;
    out.albedo = albedo;
    out.glow = vec3<f32>(0.0);
    let pattern = weapon.skin_frame.w;
    // Stock, tritium dots and the glove keep their original look.
    if pattern < 0.5 || part_id > 2.5 {
        return out;
    }
    let t = weapon.skin_misc.x;
    let scale = weapon.skin_misc.y;
    let is_frame = part_id < 0.5;

    if is_frame {
        let rel = clamp(luma(albedo) / 0.15, 0.25, 1.3);
        var c = weapon.skin_frame.rgb;
        if pattern < 1.5 {
            // Carbon: diagonal twill weave.
            let q = p * scale;
            let cell = floor(q.x + q.z) + floor(q.y + q.z);
            let weave = select(0.72, 1.18, (i32(cell) & 1) == 0);
            let fiber = 0.9 + 0.1 * sin((q.x - q.z) * 6.283);
            c = c * weave * fiber;
        } else if pattern < 2.5 {
            // Gold Rush: plain dark lacquer frame; the gold is on the metal parts.
        } else if pattern < 3.5 {
            // Arctic camo: three-tone blotches.
            let nz = value_noise(p * scale) * 0.65 + value_noise(p * scale * 2.3 + 7.0) * 0.35;
            let mid = vec3<f32>(0.55, 0.62, 0.70);
            let dark = vec3<f32>(0.24, 0.29, 0.36);
            c = select(c, mid, nz > 0.48);
            c = select(c, dark, nz > 0.66);
        } else if pattern < 4.5 {
            // Neon pulse: bands that sweep toward the muzzle.
            let band = fract(-p.z * scale * 0.5 + t * 0.9);
            let line = smoothstep(0.90, 0.97, band) * (1.0 - smoothstep(0.97, 1.0, band));
            let edge = pow(1.0 - max(dot(n, v), 0.0), 2.5);
            out.glow = weapon.skin_accent.rgb * weapon.skin_accent.w * (line * 1.6 + edge * 0.35);
        } else if pattern < 5.5 {
            // Ember: glowing cracks that flicker.
            let nz = value_noise(p * scale + vec3<f32>(0.0, -t * 0.25, 0.0));
            let ridge = pow(1.0 - abs(nz * 2.0 - 1.0), 8.0);
            let flicker = 0.75 + 0.25 * sin(t * 7.0 + nz * 12.0);
            out.glow = weapon.skin_accent.rgb * weapon.skin_accent.w * ridge * flicker;
        } else {
            // Prism: hue shifts along the gun, with the view angle and over time.
            let h = p.z * scale * 0.15 + dot(n, v) * 0.35 + t * 0.08;
            c = mix(vec3<f32>(0.5), hue_rgb(h), 0.85) * weapon.skin_frame.rgb;
        }
        out.albedo = clamp(c * rel, vec3<f32>(0.0), vec3<f32>(1.0));
    } else {
        let rel = clamp(luma(albedo) / 0.78, 0.1, 1.15);
        var m = weapon.skin_metal.rgb;
        if pattern > 5.5 {
            let h = p.z * weapon.skin_misc.y * 0.15 + dot(n, v) * 0.6 + t * 0.08 + 0.33;
            m = mix(m, hue_rgb(h), 0.55);
        }
        out.albedo = mix(albedo, clamp(m * rel, vec3<f32>(0.0), vec3<f32>(1.0)), weapon.skin_metal.w);
        if pattern > 3.5 && pattern < 4.5 {
            let edge = pow(1.0 - max(dot(n, v), 0.0), 3.0);
            out.glow = weapon.skin_accent.rgb * weapon.skin_accent.w * edge * 0.25;
        }
    }
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let part_id = in.color_part.w;
    let stock_albedo = clamp(in.color_part.rgb, vec3<f32>(0.0), vec3<f32>(1.0));

    // Tritium front/rear sight dots remain crisp and self-illuminated
    if part_id > 2.5 && part_id < 3.5 {
        let albedo = stock_albedo;
        let srgb = pow(clamp(albedo * 1.15, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / 2.2));
        return vec4<f32>(srgb, 1.0);
    }

    let n = normalize(in.view_normal);
    let l = normalize(weapon.light_dir.xyz);
    let v = normalize(-in.view_pos);
    let h = normalize(l + v);

    let skinned = apply_skin(stock_albedo, part_id, in.local_pos, n, v);
    let albedo = skinned.albedo;

    // Part 1 (slide) and Part 2 (heavy barrel / mag plate) are brushed stainless steel
    let is_metal = part_id > 0.5 && part_id < 2.5;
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
        + vec3<f32>(1.0, 0.65, 0.22) * muzzle_glow
        + skinned.glow;

    let srgb = pow(clamp(lit, vec3<f32>(0.0), vec3<f32>(1.0)), vec3<f32>(1.0 / 2.2));
    return vec4<f32>(srgb, 1.0);
}
