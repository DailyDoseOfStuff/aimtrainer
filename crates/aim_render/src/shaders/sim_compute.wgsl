struct SimUniforms {
    time_params: vec4<f32>, // x=dt_secs, y=elapsed_secs, z=gravity_y, w=drag
    counts: vec4<u32>,      // x=target_count, y=impulse_count, z=max_particles, w=frame_index
    camera_pos: vec4<f32>,  // xyz=camera_pos, w=1.0
};

struct TargetInput {
    center_radius: vec4<f32>, // xyz=center, w=radius
    color_flash: vec4<f32>,   // rgb=base_color, w=flash [0..1]
};

struct TargetMeta {
    mesh_kind: u32,          // 0=Sphere, 1=Humanoid, 2=Pill
    yaw_bits: u32,           // f32 bits of yaw_rad
    head_flash_bits: u32,    // f32 bits of headshot flash [0..1]
    health_ratio_bits: u32,  // f32 bits of health ratio (<0 hidden, 0..1 shown)
    pill_half_len_bits: u32, // f32 bits of pill segment half-length
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
};

struct TargetGpuInstance {
    model_col0: vec4<f32>,
    model_col1: vec4<f32>,
    model_col2: vec4<f32>,
    model_col3: vec4<f32>,
    color_flash: vec4<f32>,
    shade_params: vec4<f32>, // x=pulse_scale, y=rim_boost, z=mesh_kind, w=active
    extra_params: vec4<f32>, // x=head_flash, y=health_ratio, z=raw_radius, w=pill_half_len
};

struct ParticleState {
    pos_life: vec4<f32>,     // xyz=pos, w=remaining_life (<=0 dead)
    vel_max_life: vec4<f32>, // xyz=vel or tracer_seg, w=max_life
    color_size: vec4<f32>,   // rgb=color, w=base_size
    kind_extra: vec4<f32>,   // x=kind (0=spark, 1=tracer), yzw=reserved
};

struct ParticleRender {
    pos_size: vec4<f32>,    // xyz=pos, w=render_size (0 if dead)
    color_alpha: vec4<f32>, // rgba
    vel_kind: vec4<f32>,    // xyz=vel or tracer_seg, w=kind
};

struct HitImpulse {
    origin_kind: vec4<f32>, // xyz=origin/impact, w=1.0 hit / 2.0 miss
    dir_power: vec4<f32>,   // xyz=normal or ray dir, w=tracer_len or power
    color: vec4<f32>,       // rgba
};

struct ParticleMeta {
    next_slot: atomic<u32>,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
};

@group(0) @binding(0) var<uniform> sim: SimUniforms;
@group(0) @binding(1) var<storage, read> target_inputs: array<TargetInput>;
@group(0) @binding(2) var<storage, read> target_metas: array<TargetMeta>;
@group(0) @binding(3) var<storage, read_write> target_gpu_out: array<TargetGpuInstance>;
@group(0) @binding(4) var<storage, read_write> particle_states: array<ParticleState>;
@group(0) @binding(5) var<storage, read_write> particle_renders: array<ParticleRender>;
@group(0) @binding(6) var<storage, read> impulses: array<HitImpulse>;
@group(0) @binding(7) var<storage, read_write> particle_meta: ParticleMeta;

const PARTICLES_PER_IMPULSE: u32 = 16u;

fn hash_u32(v_in: u32) -> u32 {
    var v = v_in;
    v = (v ^ 61u) ^ (v >> 16u);
    v = v * 9u;
    v = v ^ (v >> 4u);
    v = v * 0x27d4eb2du;
    v = v ^ (v >> 15u);
    return v;
}

fn rand01(seed: u32) -> f32 {
    return f32(hash_u32(seed) & 0x00ffffffu) / 16777216.0;
}

@compute @workgroup_size(64, 1, 1)
fn cs_targets(@builtin(global_invocation_id) gid: vec3<u32>) {
    let idx = gid.x;
    if idx >= sim.counts.x {
        return;
    }

    let inp = target_inputs[idx];
    let tmeta = target_metas[idx];

    let flash = clamp(inp.color_flash.w, 0.0, 1.0);
    let head_flash = clamp(bitcast<f32>(tmeta.head_flash_bits), 0.0, 1.0);
    let health_ratio = bitcast<f32>(tmeta.health_ratio_bits);
    let pill_half_len = max(bitcast<f32>(tmeta.pill_half_len_bits), 0.0);
    let pulse = 0.5 + 0.5 * sin(sim.time_params.y * 28.0);
    let pulse_scale = 1.0 + max(flash, head_flash) * (0.06 + 0.04 * pulse);
    let raw_radius = max(inp.center_radius.w, 0.001);
    let radius = raw_radius * pulse_scale;

    let yaw = bitcast<f32>(tmeta.yaw_bits);
    let c = cos(yaw);
    let s = sin(yaw);

    var out: TargetGpuInstance;
    out.model_col0 = vec4<f32>(c * radius, 0.0, -s * radius, 0.0);
    out.model_col1 = vec4<f32>(0.0, radius, 0.0, 0.0);
    out.model_col2 = vec4<f32>(s * radius, 0.0, c * radius, 0.0);
    out.model_col3 = vec4<f32>(inp.center_radius.xyz, 1.0);
    out.color_flash = vec4<f32>(inp.color_flash.xyz, flash);
    out.shade_params = vec4<f32>(pulse_scale, max(flash, head_flash) * 0.35, f32(tmeta.mesh_kind), 1.0);
    out.extra_params = vec4<f32>(head_flash, health_ratio, raw_radius, pill_half_len);
    target_gpu_out[idx] = out;
}

@compute @workgroup_size(64, 1, 1)
fn cs_particles_step(@builtin(global_invocation_id) gid: vec3<u32>) {
    let idx = gid.x;
    if idx >= sim.counts.z {
        return;
    }

    var st = particle_states[idx];
    let dt = max(sim.time_params.x, 0.0);

    if st.pos_life.w <= 0.0 {
        particle_renders[idx].pos_size = vec4<f32>(0.0);
        particle_renders[idx].color_alpha = vec4<f32>(0.0);
        particle_renders[idx].vel_kind = vec4<f32>(0.0);
        return;
    }

    let new_life = st.pos_life.w - dt;
    if new_life <= 0.0 {
        st.pos_life.w = 0.0;
        particle_states[idx] = st;
        particle_renders[idx].pos_size = vec4<f32>(0.0);
        particle_renders[idx].color_alpha = vec4<f32>(0.0);
        particle_renders[idx].vel_kind = vec4<f32>(0.0);
        return;
    }

    var pos = st.pos_life.xyz;
    var vel = st.vel_max_life.xyz;
    let kind = st.kind_extra.x;

    if kind < 0.5 {
        vel.y = vel.y + sim.time_params.z * dt;
        let damp = exp(-max(sim.time_params.w, 0.0) * dt);
        vel = vel * damp;
        pos = pos + vel * dt;
    }

    st.pos_life = vec4<f32>(pos, new_life);
    st.vel_max_life = vec4<f32>(vel, st.vel_max_life.w);
    particle_states[idx] = st;

    let life_ratio = clamp(new_life / max(st.vel_max_life.w, 0.0001), 0.0, 1.0);
    let size = st.color_size.w * (0.25 + 0.75 * life_ratio);
    particle_renders[idx].pos_size = vec4<f32>(pos, size);
    particle_renders[idx].color_alpha = vec4<f32>(st.color_size.rgb, life_ratio);
    particle_renders[idx].vel_kind = vec4<f32>(vel, kind);
}

@compute @workgroup_size(64, 1, 1)
fn cs_particles_spawn(@builtin(global_invocation_id) gid: vec3<u32>) {
    let g = gid.x;
    let total = sim.counts.y * PARTICLES_PER_IMPULSE;
    if g >= total || sim.counts.z == 0u {
        return;
    }

    let imp_idx = g / PARTICLES_PER_IMPULSE;
    let local_idx = g % PARTICLES_PER_IMPULSE;
    let imp = impulses[imp_idx];
    let is_hit = imp.origin_kind.w < 1.5;

    if !is_hit && local_idx >= 4u {
        return;
    }

    let slot = atomicAdd(&particle_meta.next_slot, 1u) % sim.counts.z;
    let seed_base = (sim.counts.w * 7919u) ^ (imp_idx * 3571u) ^ (local_idx * 997u) ^ 0x9e3779b9u;

    let r0 = rand01(seed_base + 1u);
    let r1 = rand01(seed_base + 2u);
    let r2 = rand01(seed_base + 3u);
    let rand_dir = normalize(vec3<f32>(r0 * 2.0 - 1.0, r1 * 2.0 - 1.0, r2 * 2.0 - 1.0) + vec3<f32>(0.001, 0.002, 0.003));

    var pos = imp.origin_kind.xyz;
    var vel = vec3<f32>(0.0);
    var max_life = 0.30;
    var base_size = 0.055;
    var kind = 0.0;
    let col = clamp(imp.color.rgb, vec3<f32>(0.0), vec3<f32>(2.0));

    let dir_len = length(imp.dir_power.xyz);
    let unit_dir = select(vec3<f32>(0.0, 0.0, 1.0), imp.dir_power.xyz / dir_len, dir_len > 1e-5);

    if is_hit {
        if local_idx == 0u {
            // Central flash spark for crisp immediate hit feedback
            vel = unit_dir * 0.4;
            max_life = 0.24;
            base_size = 0.095;
            kind = 0.0;
        } else {
            let speed = 2.0 + r0 * 4.5;
            vel = normalize(unit_dir * 0.65 + rand_dir) * speed;
            max_life = 0.24 + r1 * 0.14;
            base_size = 0.042 + r2 * 0.025;
            kind = 0.0;
        }
    } else {
        let tracer_len = max(imp.dir_power.w, 0.2);
        if local_idx == 0u {
            // Tracer streak along missed ray
            let start_offset = min(0.35, tracer_len * 0.15);
            pos = imp.origin_kind.xyz + unit_dir * start_offset;
            vel = unit_dir * max(tracer_len - start_offset, 0.1);
            max_life = 0.15;
            base_size = 0.024;
            kind = 1.0;
        } else {
            // Small impact sparks at tracer endpoint
            pos = imp.origin_kind.xyz + unit_dir * tracer_len;
            vel = rand_dir * (1.5 + r0 * 2.5);
            max_life = 0.18 + r1 * 0.08;
            base_size = 0.036;
            kind = 0.0;
        }
    }

    var st: ParticleState;
    st.pos_life = vec4<f32>(pos, max_life);
    st.vel_max_life = vec4<f32>(vel, max_life);
    st.color_size = vec4<f32>(col, base_size);
    st.kind_extra = vec4<f32>(kind, 0.0, 0.0, 0.0);
    particle_states[slot] = st;

    var ren: ParticleRender;
    ren.pos_size = vec4<f32>(pos, base_size);
    ren.color_alpha = vec4<f32>(col, clamp(imp.color.a, 0.1, 1.0));
    ren.vel_kind = vec4<f32>(vel, kind);
    particle_renders[slot] = ren;
}
