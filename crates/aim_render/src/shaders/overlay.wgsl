struct OverlayQuad {
    center_half: vec4<f32>,
    angle_pad: vec4<f32>,
    color: vec4<f32>,
};

struct OverlayUniforms {
    viewport_size: vec4<f32>,
    quads: array<OverlayQuad, 10>,
};

@group(0) @binding(0)
var<uniform> overlay: OverlayUniforms;

struct VertexOutput {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) color: vec4<f32>,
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
    let angle = quad.angle_pad.x;
    let c = cos(angle);
    let s = sin(angle);
    let rotated = vec2<f32>(
        local.x * c - local.y * s,
        local.x * s + local.y * c,
    );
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
    return out;
}

@fragment
fn fs_main(in: VertexOutput) -> @location(0) vec4<f32> {
    return in.color;
}
