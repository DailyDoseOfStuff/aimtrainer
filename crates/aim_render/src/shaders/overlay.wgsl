struct OverlayQuad {
    center_half: vec4<f32>,
    angle_pad: vec4<f32>, // x=angle (kind 0) or outline_opacity (kind 2); y=shape_kind; z=param0; w=param1
    extra: vec4<f32>,     // x=outline_thickness_px (kind 1 & 2)
    color: vec4<f32>,
};

struct OverlayUniforms {
    viewport_size: vec4<f32>, // xy=viewport_px, zw=custom_reticle_px
    quads: array<OverlayQuad, 64>,
};

@group(0) @binding(0)
var<uniform> overlay: OverlayUniforms;

@group(1) @binding(0)
var reticle_tex: texture_2d<f32>;
@group(1) @binding(1)
var reticle_samp: sampler;

struct VertexOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) color: vec4<f32>,
    @location(1) local_px: vec2<f32>,
    @location(2) @interpolate(flat) params: vec4<f32>, // x=shape_kind, y=param0, z=param1, w=outline_op
    @location(3) @interpolate(flat) extra: vec4<f32>,  // x=outline_thickness_px
};

@vertex
fn vs_main(
    @builtin(vertex_index) vid: u32,
    @builtin(instance_index) iid: u32,
) -> VertexOutput {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0,  1.0),
    );

    let quad = overlay.quads[iid];
    let local = corners[vid] * quad.center_half.zw;
    let shape_kind = quad.angle_pad.y;
    var rotated = local;
    if shape_kind < 0.5 {
        let angle = quad.angle_pad.x;
        let c = cos(angle);
        let s = sin(angle);
        rotated = vec2<f32>(
            local.x * c - local.y * s,
            local.x * s + local.y * c,
        );
    }
    let px = quad.center_half.xy + rotated;
    let vw = max(overlay.viewport_size.x, 1.0);
    let vh = max(overlay.viewport_size.y, 1.0);
    let ndc = vec2<f32>(
        (px.x / vw) * 2.0 - 1.0,
        1.0 - (px.y / vh) * 2.0,
    );

    var out: VertexOutput;
    out.clip_pos = vec4<f32>(ndc, 0.0, 1.0);
    out.color = quad.color;
    out.local_px = local;
    out.params = vec4<f32>(shape_kind, quad.angle_pad.z, quad.angle_pad.w, quad.angle_pad.x);
    out.extra = quad.extra;
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    let shape_kind = in.params.x;
    if shape_kind < 0.5 {
        return in.color;
    }

    let r = length(in.local_px);
    if shape_kind < 1.5 {
        // Anti-aliased circular dot (y=dot_radius_px, z=outline_opacity)
        let dot_r = max(in.params.y, 0.5);
        let outline_op = clamp(in.params.z, 0.0, 1.0);
        let outline_t = select(in.extra.x, 1.0, in.extra.x <= 0.0);
        let fill_a = 1.0 - smoothstep(dot_r - 0.6, dot_r + 0.6, r);
        if outline_op > 0.001 {
            let outer_a = 1.0 - smoothstep(dot_r + outline_t - 0.6, dot_r + outline_t + 0.4, r);
            let ring_a = clamp(outer_a - fill_a, 0.0, 1.0);
            let total_a = max(fill_a * in.color.a, ring_a * outline_op * in.color.a);
            if total_a <= 0.001 {
                discard;
            }
            let fill_w = fill_a / max(fill_a + ring_a, 1e-4);
            return vec4<f32>(in.color.rgb * fill_w, total_a);
        }
        let a = fill_a * in.color.a;
        if a <= 0.001 {
            discard;
        }
        return vec4<f32>(in.color.rgb, a);
    }

    // Anti-aliased hollow circle ring (y=circle_radius_px, z=half_thickness_px, w=outline_opacity)
    let circle_r = max(in.params.y, 1.0);
    let half_t = max(in.params.z, 0.5);
    let outline_op = clamp(in.params.w, 0.0, 1.0);
    let outline_t = select(in.extra.x, 1.0, in.extra.x <= 0.0);
    let d = abs(r - circle_r);
    let fill_a = 1.0 - smoothstep(half_t - 0.6, half_t + 0.6, d);
    if outline_op > 0.001 {
        let outer_a = 1.0 - smoothstep(half_t + outline_t - 0.6, half_t + outline_t + 0.4, d);
        let ring_a = clamp(outer_a - fill_a, 0.0, 1.0);
        let total_a = max(fill_a * in.color.a, ring_a * outline_op * in.color.a);
        if total_a <= 0.001 {
            discard;
        }
        let fill_w = fill_a / max(fill_a + ring_a, 1e-4);
        return vec4<f32>(in.color.rgb * fill_w, total_a);
    }
    let a = fill_a * in.color.a;
    if a <= 0.001 {
        discard;
    }
    return vec4<f32>(in.color.rgb, a);
}

struct ReticleVertexOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_reticle(@builtin(vertex_index) vid: u32) -> ReticleVertexOutput {
    var corners = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0, -1.0),
        vec2<f32>( 1.0,  1.0),
        vec2<f32>(-1.0,  1.0),
    );
    var uvs = array<vec2<f32>, 6>(
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 0.0),
        vec2<f32>(1.0, 1.0),
        vec2<f32>(0.0, 1.0),
    );
    let c = corners[vid];
    let vw = max(overlay.viewport_size.x, 1.0);
    let vh = max(overlay.viewport_size.y, 1.0);
    let rw = max(overlay.viewport_size.z, 1.0);
    let rh = max(overlay.viewport_size.w, 1.0);
    let px = vec2<f32>(vw * 0.5, vh * 0.5) + c * vec2<f32>(rw * 0.5, rh * 0.5);
    let ndc = vec2<f32>(
        (px.x / vw) * 2.0 - 1.0,
        1.0 - (px.y / vh) * 2.0,
    );
    var out: ReticleVertexOutput;
    out.clip_pos = vec4<f32>(ndc, 0.0, 1.0);
    out.uv = uvs[vid];
    return out;
}

@fragment
fn fs_reticle(in: ReticleVertexOutput) -> @location(0) vec4<f32> {
    let texel = textureSample(reticle_tex, reticle_samp, in.uv);
    if texel.a <= 0.001 {
        discard;
    }
    return texel;
}
