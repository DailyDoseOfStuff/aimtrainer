use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};
use std::sync::{Arc, mpsc};
use std::time::Instant;

use glam::{Mat4, Vec3, Vec4};

use crate::arena::{
    ARENA_BOUNDS_MAX, ARENA_BOUNDS_MIN, ArenaVertex, HumanoidMeshParts, MAX_IMPULSES_PER_FRAME,
    MAX_PARTICLES, MAX_TARGET_INSTANCES, SURFACE_CEILING, SURFACE_FLOOR, SURFACE_SIDE_WALL,
    SphereVertex, WeaponVertex, build_arena_mesh, build_arena_mesh_with_bounds, build_deagle_mesh,
    build_humanoid_mesh_with_parts, build_pill_mesh, build_uv_sphere,
};
use crate::config::{
    ArenaTargetCosmetics, BackendPreference, CrosshairBuilderConfig, CrosshairStyle, FrameEffects,
    HitEffectEvent, HitmarkerState, OffscreenEffectStep, OffscreenRenderReport,
    PresentModePreference, RenderError, RenderSnapshot, RenderTimings, RendererConfig,
    ShotVisionOverlay, TargetComputeMeta, TargetMeshKind, TargetRenderInstance, VramStats,
    WeaponHand, WeaponViewmodelState, build_crosshair_geometry,
};
use crate::memory::{ProcessMemoryStats, query_process_memory_stats};
use crate::ui::UiOverlay;
use aim_core::scenario::MapTheme;

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const OFFSCREEN_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const MAX_OVERLAY_QUADS: usize = 64;
const PARTICLES_PER_IMPULSE: u32 = 16;

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct FrameUniforms {
    view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    light_dir: [f32; 4],
    arena_floor_tint: [f32; 4],
    arena_wall_tint: [f32; 4],
    arena_sky_tint: [f32; 4],
    hit_target_color: [f32; 4],
    target_material: [f32; 4],
    map_floor: [f32; 4],
    map_wall: [f32; 4],
    map_grid: [f32; 4],
    map_sky: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct WeaponUniforms {
    view_proj: [[f32; 4]; 4],
    model: [[f32; 4]; 4],
    light_dir: [f32; 4],
    params: [f32; 4],
    /// `WeaponSkin::shader_params`: frame, metal, accent, misc.
    skin: [[f32; 4]; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct SimUniforms {
    time_params: [f32; 4],
    counts: [u32; 4],
    camera_pos: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct TargetGpuInstance {
    model_cols: [[f32; 4]; 4],
    color_flash: [f32; 4],
    shade_params: [f32; 4],
    extra_params: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct ParticleStateGpu {
    pos_life: [f32; 4],
    vel_max_life: [f32; 4],
    color_size: [f32; 4],
    kind_extra: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct ParticleRenderGpu {
    pos_size: [f32; 4],
    color_alpha: [f32; 4],
    vel_kind: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct ParticleMetaGpu {
    next_slot: u32,
    _pad: [u32; 3],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, bytemuck::Pod, bytemuck::Zeroable)]
struct OverlayQuad {
    center_half: [f32; 4],
    angle_pad: [f32; 4],
    extra: [f32; 4],
    color: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct OverlayUniforms {
    viewport_size: [f32; 4],
    quads: [OverlayQuad; MAX_OVERLAY_QUADS],
}

impl Default for OverlayUniforms {
    fn default() -> Self {
        Self {
            viewport_size: [1.0, 1.0, 0.0, 0.0],
            quads: [OverlayQuad::default(); MAX_OVERLAY_QUADS],
        }
    }
}

struct PostFxTarget {
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
    bind_group: wgpu::BindGroup,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
}

impl PostFxTarget {
    fn new(
        device: &wgpu::Device,
        bgl: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        width: u32,
        height: u32,
        format: wgpu::TextureFormat,
    ) -> Self {
        let w = width.max(1);
        let h = height.max(1);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("post_fx_color_tex"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("post_fx_bind_group"),
            layout: bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
            ],
        });
        Self {
            _texture: texture,
            view,
            bind_group,
            width: w,
            height: h,
            format,
        }
    }

    fn vram_bytes(&self) -> u64 {
        let bpp = self.format.block_copy_size(None).unwrap_or(4) as u64;
        self.width as u64 * self.height as u64 * bpp
    }
}

struct CustomReticle {
    _texture: wgpu::Texture,
    bind_group: wgpu::BindGroup,
    width: u32,
    height: u32,
}

struct SceneCore {
    arena_vb: wgpu::Buffer,
    arena_ib: wgpu::Buffer,
    arena_index_count: u32,
    current_arena_bounds: ([f32; 3], [f32; 3]),
    brush_vb: Option<wgpu::Buffer>,
    brush_ib: Option<wgpu::Buffer>,
    brush_vb_cap: u64,
    brush_ib_cap: u64,
    brush_index_count: u32,
    last_world_brushes_sig: Option<u64>,
    sphere_vb: wgpu::Buffer,
    sphere_ib: wgpu::Buffer,
    sphere_index_count: u32,
    humanoid_vb: wgpu::Buffer,
    humanoid_ib: wgpu::Buffer,
    humanoid_parts: HumanoidMeshParts,
    pill_vb: wgpu::Buffer,
    pill_ib: wgpu::Buffer,
    pill_index_count: u32,
    weapon_vb: wgpu::Buffer,
    weapon_ib: wgpu::Buffer,
    weapon_index_count: u32,
    weapon_uniform_buf: wgpu::Buffer,
    weapon_bind_group: wgpu::BindGroup,
    weapon_pipeline_right: wgpu::RenderPipeline,
    weapon_pipeline_left: wgpu::RenderPipeline,
    target_input_buf: wgpu::Buffer,
    target_meta_buf: wgpu::Buffer,
    target_gpu_buf: wgpu::Buffer,
    particle_state_buf: wgpu::Buffer,
    particle_render_buf: wgpu::Buffer,
    impulse_buf: wgpu::Buffer,
    particle_meta_buf: wgpu::Buffer,
    sim_uniform_buf: wgpu::Buffer,
    sim_compute_bind_group: wgpu::BindGroup,
    cs_targets_pipeline: wgpu::ComputePipeline,
    cs_particles_step_pipeline: wgpu::ComputePipeline,
    cs_particles_spawn_pipeline: wgpu::ComputePipeline,
    frame_uniform_buf: wgpu::Buffer,
    frame_bind_group: wgpu::BindGroup,
    overlay_uniform_buf: wgpu::Buffer,
    overlay_bind_group: wgpu::BindGroup,
    arena_pipeline: wgpu::RenderPipeline,
    target_pipeline: wgpu::RenderPipeline,
    target_head_pipeline: wgpu::RenderPipeline,
    healthbar_pipeline: wgpu::RenderPipeline,
    particle_pipeline: wgpu::RenderPipeline,
    overlay_pipeline: wgpu::RenderPipeline,
    custom_reticle_pipeline: wgpu::RenderPipeline,
    custom_reticle_sampler: wgpu::Sampler,
    custom_reticle: Option<CustomReticle>,
    custom_reticle_enabled: bool,
    post_fx_bgl: wgpu::BindGroupLayout,
    post_fx_sampler: wgpu::Sampler,
    post_fx_pipeline: wgpu::RenderPipeline,
    color_format: wgpu::TextureFormat,
    map_theme: MapTheme,
}

impl SceneCore {
    fn new(device: &wgpu::Device, color_format: wgpu::TextureFormat) -> Self {
        let (arena_vb, arena_ib, arena_index_count) = {
            let (arena_verts, arena_indices) = build_arena_mesh();
            let vb = create_buffer_init(
                device,
                "arena_vb",
                wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                bytemuck::cast_slice(&arena_verts),
            );
            let ib = create_buffer_init(
                device,
                "arena_ib",
                wgpu::BufferUsages::INDEX,
                bytemuck::cast_slice(&arena_indices),
            );
            (vb, ib, arena_indices.len() as u32)
        };

        let (sphere_vb, sphere_ib, sphere_index_count) = {
            let (sphere_verts, sphere_indices) = build_uv_sphere(24, 36);
            let vb = create_buffer_init(
                device,
                "sphere_vb",
                wgpu::BufferUsages::VERTEX,
                bytemuck::cast_slice(&sphere_verts),
            );
            let ib = create_buffer_init(
                device,
                "sphere_ib",
                wgpu::BufferUsages::INDEX,
                bytemuck::cast_slice(&sphere_indices),
            );
            (vb, ib, sphere_indices.len() as u32)
        };

        let (humanoid_vb, humanoid_ib, humanoid_parts) = {
            let (humanoid_verts, humanoid_indices, parts) = build_humanoid_mesh_with_parts();
            let vb = create_buffer_init(
                device,
                "humanoid_vb",
                wgpu::BufferUsages::VERTEX,
                bytemuck::cast_slice(&humanoid_verts),
            );
            let ib = create_buffer_init(
                device,
                "humanoid_ib",
                wgpu::BufferUsages::INDEX,
                bytemuck::cast_slice(&humanoid_indices),
            );
            (vb, ib, parts)
        };

        let (pill_vb, pill_ib, pill_index_count) = {
            let (pill_verts, pill_indices) = build_pill_mesh(16, 24);
            let vb = create_buffer_init(
                device,
                "pill_vb",
                wgpu::BufferUsages::VERTEX,
                bytemuck::cast_slice(&pill_verts),
            );
            let ib = create_buffer_init(
                device,
                "pill_ib",
                wgpu::BufferUsages::INDEX,
                bytemuck::cast_slice(&pill_indices),
            );
            (vb, ib, pill_indices.len() as u32)
        };

        let (weapon_vb, weapon_ib, weapon_index_count) = {
            let (weapon_verts, weapon_indices) = build_deagle_mesh();
            let vb = create_buffer_init(
                device,
                "weapon_vb",
                wgpu::BufferUsages::VERTEX,
                bytemuck::cast_slice(&weapon_verts),
            );
            let ib = create_buffer_init(
                device,
                "weapon_ib",
                wgpu::BufferUsages::INDEX,
                bytemuck::cast_slice(&weapon_indices),
            );
            (vb, ib, weapon_indices.len() as u32)
        };

        let target_input_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("target_input_buf"),
            size: (MAX_TARGET_INSTANCES * std::mem::size_of::<TargetRenderInstance>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let target_meta_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("target_meta_buf"),
            size: (MAX_TARGET_INSTANCES * std::mem::size_of::<TargetComputeMeta>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let target_gpu_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("target_gpu_buf"),
            size: (MAX_TARGET_INSTANCES * std::mem::size_of::<TargetGpuInstance>()) as u64,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::VERTEX
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let particle_state_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("particle_state_buf"),
            size: (MAX_PARTICLES * std::mem::size_of::<ParticleStateGpu>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let particle_render_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("particle_render_buf"),
            size: (MAX_PARTICLES * std::mem::size_of::<ParticleRenderGpu>()) as u64,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::VERTEX
                | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let impulse_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("impulse_buf"),
            size: (MAX_IMPULSES_PER_FRAME * std::mem::size_of::<HitEffectEvent>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let particle_meta_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("particle_meta_buf"),
            size: std::mem::size_of::<ParticleMetaGpu>() as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let sim_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sim_uniform_buf"),
            size: std::mem::size_of::<SimUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let frame_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("frame_uniform_buf"),
            size: std::mem::size_of::<FrameUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let overlay_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("overlay_uniform_buf"),
            size: std::mem::size_of::<OverlayUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let weapon_uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("weapon_uniform_buf"),
            size: std::mem::size_of::<WeaponUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let sim_compute_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sim_compute_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 7,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let sim_compute_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sim_compute_bind_group"),
            layout: &sim_compute_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: sim_uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: target_input_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: target_meta_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: target_gpu_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: particle_state_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: particle_render_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: impulse_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: particle_meta_buf.as_entire_binding(),
                },
            ],
        });

        let sim_compute_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("sim_compute_pipeline_layout"),
                bind_group_layouts: &[Some(&sim_compute_bgl)],
                immediate_size: 0,
            });

        let sim_compute_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("sim_compute_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/sim_compute.wgsl").into()),
        });

        let cs_targets_pipeline =
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("cs_targets_pipeline"),
                layout: Some(&sim_compute_pipeline_layout),
                module: &sim_compute_shader,
                entry_point: Some("cs_targets"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                cache: None,
            });

        let cs_particles_step_pipeline =
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("cs_particles_step_pipeline"),
                layout: Some(&sim_compute_pipeline_layout),
                module: &sim_compute_shader,
                entry_point: Some("cs_particles_step"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                cache: None,
            });

        let cs_particles_spawn_pipeline =
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("cs_particles_spawn_pipeline"),
                layout: Some(&sim_compute_pipeline_layout),
                module: &sim_compute_shader,
                entry_point: Some("cs_particles_spawn"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                cache: None,
            });

        let uniform_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("scene_uniform_bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let frame_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("frame_bind_group"),
            layout: &uniform_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: frame_uniform_buf.as_entire_binding(),
            }],
        });

        let overlay_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("overlay_bind_group"),
            layout: &uniform_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: overlay_uniform_buf.as_entire_binding(),
            }],
        });

        let weapon_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("weapon_bind_group"),
            layout: &uniform_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: weapon_uniform_buf.as_entire_binding(),
            }],
        });

        let scene_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("scene_pipeline_layout"),
                bind_group_layouts: &[Some(&uniform_bgl)],
                immediate_size: 0,
            });

        let arena_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("arena_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/arena.wgsl").into()),
        });
        let target_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("target_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/target.wgsl").into()),
        });
        let healthbar_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("healthbar_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/healthbar.wgsl").into()),
        });
        let particle_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("particle_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/particle.wgsl").into()),
        });
        let overlay_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("overlay_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/overlay.wgsl").into()),
        });
        let post_fx_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("post_fx_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/post_fx.wgsl").into()),
        });
        let weapon_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("weapon_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/weapon.wgsl").into()),
        });

        let arena_vertex_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<ArenaVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x3,
                    offset: 0,
                    shader_location: 0,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x3,
                    offset: 12,
                    shader_location: 1,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Uint32,
                    offset: 24,
                    shader_location: 2,
                },
            ],
        };

        let sphere_vertex_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<SphereVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x3,
                    offset: 0,
                    shader_location: 0,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x3,
                    offset: 12,
                    shader_location: 1,
                },
            ],
        };

        let target_gpu_instance_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<TargetGpuInstance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &[
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 0,
                    shader_location: 2,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 16,
                    shader_location: 3,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 32,
                    shader_location: 4,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 48,
                    shader_location: 5,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 64,
                    shader_location: 6,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 80,
                    shader_location: 7,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 96,
                    shader_location: 8,
                },
            ],
        };

        let particle_instance_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<ParticleRenderGpu>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &[
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 0,
                    shader_location: 0,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 16,
                    shader_location: 1,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 32,
                    shader_location: 2,
                },
            ],
        };

        let depth_stencil = Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        });

        let particle_depth_stencil = Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        });

        let color_target_opaque = [Some(wgpu::ColorTargetState {
            format: color_format,
            blend: Some(wgpu::BlendState::REPLACE),
            write_mask: wgpu::ColorWrites::ALL,
        })];

        let color_target_alpha = [Some(wgpu::ColorTargetState {
            format: color_format,
            blend: Some(wgpu::BlendState::ALPHA_BLENDING),
            write_mask: wgpu::ColorWrites::ALL,
        })];

        let arena_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("arena_pipeline"),
            layout: Some(&scene_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &arena_shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Some(arena_vertex_layout)],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: Some(wgpu::Face::Back),
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: depth_stencil.clone(),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &arena_shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &color_target_opaque,
            }),
            multiview_mask: None,
            cache: None,
        });

        let target_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("target_pipeline"),
            layout: Some(&scene_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &target_shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[
                    Some(sphere_vertex_layout.clone()),
                    Some(target_gpu_instance_layout.clone()),
                ],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: Some(wgpu::Face::Back),
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: depth_stencil.clone(),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &target_shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &color_target_opaque,
            }),
            multiview_mask: None,
            cache: None,
        });

        let target_head_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("target_head_pipeline"),
            layout: Some(&scene_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &target_shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[
                    Some(sphere_vertex_layout),
                    Some(target_gpu_instance_layout.clone()),
                ],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: Some(wgpu::Face::Back),
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &target_shader,
                entry_point: Some("fs_head"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &color_target_opaque,
            }),
            multiview_mask: None,
            cache: None,
        });

        let healthbar_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("healthbar_pipeline"),
            layout: Some(&scene_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &healthbar_shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Some(target_gpu_instance_layout)],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: particle_depth_stencil.clone(),
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &healthbar_shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &color_target_alpha,
            }),
            multiview_mask: None,
            cache: None,
        });

        let particle_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("particle_pipeline"),
            layout: Some(&scene_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &particle_shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[Some(particle_instance_layout)],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: particle_depth_stencil,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &particle_shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &color_target_alpha,
            }),
            multiview_mask: None,
            cache: None,
        });

        let overlay_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("overlay_pipeline"),
            layout: Some(&scene_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &overlay_shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &overlay_shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &color_target_alpha,
            }),
            multiview_mask: None,
            cache: None,
        });

        let post_fx_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("post_fx_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let custom_reticle_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("custom_reticle_pipeline_layout"),
                bind_group_layouts: &[Some(&uniform_bgl), Some(&post_fx_bgl)],
                immediate_size: 0,
            });
        let custom_reticle_pipeline =
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some("custom_reticle_pipeline"),
                layout: Some(&custom_reticle_layout),
                vertex: wgpu::VertexState {
                    module: &overlay_shader,
                    entry_point: Some("vs_reticle"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[],
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    strip_index_format: None,
                    front_face: wgpu::FrontFace::Ccw,
                    cull_mode: None,
                    unclipped_depth: false,
                    polygon_mode: wgpu::PolygonMode::Fill,
                    conservative: false,
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &overlay_shader,
                    entry_point: Some("fs_reticle"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &color_target_alpha,
                }),
                multiview_mask: None,
                cache: None,
            });
        let custom_reticle_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("custom_reticle_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let post_fx_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("post_fx_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let post_fx_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("post_fx_pipeline_layout"),
            bind_group_layouts: &[Some(&post_fx_bgl)],
            immediate_size: 0,
        });
        let post_fx_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("post_fx_pipeline"),
            layout: Some(&post_fx_layout),
            vertex: wgpu::VertexState {
                module: &post_fx_shader,
                entry_point: Some("vs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &post_fx_shader,
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &color_target_opaque,
            }),
            multiview_mask: None,
            cache: None,
        });

        let weapon_vertex_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<WeaponVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &[
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x3,
                    offset: 0,
                    shader_location: 0,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x3,
                    offset: 12,
                    shader_location: 1,
                },
                wgpu::VertexAttribute {
                    format: wgpu::VertexFormat::Float32x4,
                    offset: 24,
                    shader_location: 2,
                },
            ],
        };
        let weapon_depth_stencil = Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        });
        let make_weapon_pipeline = |label: &str, front_face: wgpu::FrontFace| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&scene_pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &weapon_shader,
                    entry_point: Some("vs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[Some(weapon_vertex_layout.clone())],
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    strip_index_format: None,
                    front_face,
                    cull_mode: Some(wgpu::Face::Back),
                    unclipped_depth: false,
                    polygon_mode: wgpu::PolygonMode::Fill,
                    conservative: false,
                },
                depth_stencil: weapon_depth_stencil.clone(),
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &weapon_shader,
                    entry_point: Some("fs_main"),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &color_target_opaque,
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let weapon_pipeline_right =
            make_weapon_pipeline("weapon_pipeline_right", wgpu::FrontFace::Ccw);
        let weapon_pipeline_left =
            make_weapon_pipeline("weapon_pipeline_left", wgpu::FrontFace::Cw);

        Self {
            arena_vb,
            arena_ib,
            arena_index_count,
            current_arena_bounds: (ARENA_BOUNDS_MIN, ARENA_BOUNDS_MAX),
            brush_vb: None,
            brush_ib: None,
            brush_vb_cap: 0,
            brush_ib_cap: 0,
            brush_index_count: 0,
            last_world_brushes_sig: None,
            sphere_vb,
            sphere_ib,
            sphere_index_count,
            humanoid_vb,
            humanoid_ib,
            humanoid_parts,
            pill_vb,
            pill_ib,
            pill_index_count,
            weapon_vb,
            weapon_ib,
            weapon_index_count,
            weapon_uniform_buf,
            weapon_bind_group,
            weapon_pipeline_right,
            weapon_pipeline_left,
            target_input_buf,
            target_meta_buf,
            target_gpu_buf,
            particle_state_buf,
            particle_render_buf,
            impulse_buf,
            particle_meta_buf,
            sim_uniform_buf,
            sim_compute_bind_group,
            cs_targets_pipeline,
            cs_particles_step_pipeline,
            cs_particles_spawn_pipeline,
            frame_uniform_buf,
            frame_bind_group,
            overlay_uniform_buf,
            overlay_bind_group,
            arena_pipeline,
            target_pipeline,
            target_head_pipeline,
            healthbar_pipeline,
            particle_pipeline,
            overlay_pipeline,
            custom_reticle_pipeline,
            custom_reticle_sampler,
            custom_reticle: None,
            custom_reticle_enabled: false,
            post_fx_bgl,
            post_fx_sampler,
            post_fx_pipeline,
            color_format,
            map_theme: MapTheme::STILL,
        }
    }

    pub(crate) fn set_world_brushes_if_changed(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        brushes: &[aim_core::formats::BrushMesh],
    ) {
        let sig = world_brushes_signature(brushes);
        if self.last_world_brushes_sig != Some(sig) {
            self.set_world_brushes(device, queue, brushes);
        }
    }

    pub(crate) fn set_world_brushes(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        brushes: &[aim_core::formats::BrushMesh],
    ) {
        self.last_world_brushes_sig = Some(world_brushes_signature(brushes));
        let mut verts = Vec::new();
        let mut indices = Vec::new();
        for brush in brushes {
            if brush.vertices.is_empty() || brush.indices.len() < 3 {
                continue;
            }
            let base = verts.len() as u32;
            let has_normals = brush.normals.len() == brush.vertices.len();
            for (i, &pos) in brush.vertices.iter().enumerate() {
                let normal = if has_normals {
                    brush.normals[i]
                } else {
                    [0.0, 1.0, 0.0]
                };
                let surface_kind = if normal[1].abs() > 0.7 {
                    if normal[1] > 0.0 {
                        SURFACE_FLOOR
                    } else {
                        SURFACE_CEILING
                    }
                } else {
                    SURFACE_SIDE_WALL
                };
                verts.push(ArenaVertex {
                    position: pos,
                    normal,
                    surface_kind,
                    _pad: 0,
                });
            }
            let vert_count = brush.vertices.len() as u32;
            for tri in brush.indices.as_chunks::<3>().0 {
                if tri[0] < vert_count && tri[1] < vert_count && tri[2] < vert_count {
                    indices.push(base + tri[0]);
                    indices.push(base + tri[1]);
                    indices.push(base + tri[2]);
                }
            }
        }

        if verts.is_empty() || indices.is_empty() {
            self.brush_index_count = 0;
            return;
        }

        let vb_bytes = bytemuck::cast_slice(&verts);
        let ib_bytes = bytemuck::cast_slice(&indices);

        if self.brush_vb_cap >= vb_bytes.len() as u64
            && let Some(vb) = &self.brush_vb
        {
            queue.write_buffer(vb, 0, vb_bytes);
        } else {
            self.brush_vb = Some(create_buffer_init(
                device,
                "world_brush_vb",
                wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                vb_bytes,
            ));
            self.brush_vb_cap = vb_bytes.len() as u64;
        }

        if self.brush_ib_cap >= ib_bytes.len() as u64
            && let Some(ib) = &self.brush_ib
        {
            queue.write_buffer(ib, 0, ib_bytes);
        } else {
            self.brush_ib = Some(create_buffer_init(
                device,
                "world_brush_ib",
                wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                ib_bytes,
            ));
            self.brush_ib_cap = ib_bytes.len() as u64;
        }

        self.brush_index_count = indices.len() as u32;
    }

    pub(crate) fn set_custom_crosshair_rgba(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) {
        let expected_len = (width as usize)
            .saturating_mul(height as usize)
            .saturating_mul(4);
        if width == 0 || height == 0 || expected_len == 0 || rgba.len() != expected_len {
            self.custom_reticle = None;
            self.custom_reticle_enabled = false;
            return;
        }
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("custom_crosshair_tex"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            rgba,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("custom_crosshair_bind_group"),
            layout: &self.post_fx_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.custom_reticle_sampler),
                },
            ],
        });
        self.custom_reticle = Some(CustomReticle {
            _texture: texture,
            bind_group,
            width,
            height,
        });
        self.custom_reticle_enabled = true;
    }

    fn vram_stats(&self, render_target_bytes: u64) -> VramStats {
        let brush_bytes = self.brush_vb.as_ref().map_or(0, wgpu::Buffer::size)
            + self.brush_ib.as_ref().map_or(0, wgpu::Buffer::size);
        let reticle_bytes = self
            .custom_reticle
            .as_ref()
            .map_or(0, |r| r.width as u64 * r.height as u64 * 4);
        let static_geometry_bytes = self.arena_vb.size()
            + self.arena_ib.size()
            + self.sphere_vb.size()
            + self.sphere_ib.size()
            + self.humanoid_vb.size()
            + self.humanoid_ib.size()
            + self.pill_vb.size()
            + self.pill_ib.size()
            + self.weapon_vb.size()
            + self.weapon_ib.size()
            + brush_bytes
            + reticle_bytes;
        let target_buffers_bytes =
            self.target_input_buf.size() + self.target_meta_buf.size() + self.target_gpu_buf.size();
        let particle_buffers_bytes = self.particle_state_buf.size()
            + self.particle_render_buf.size()
            + self.impulse_buf.size()
            + self.particle_meta_buf.size();
        let uniform_bytes = self.frame_uniform_buf.size()
            + self.overlay_uniform_buf.size()
            + self.sim_uniform_buf.size()
            + self.weapon_uniform_buf.size();
        let total_bytes = static_geometry_bytes
            + target_buffers_bytes
            + particle_buffers_bytes
            + uniform_bytes
            + render_target_bytes;
        VramStats {
            static_geometry_bytes,
            target_buffers_bytes,
            particle_buffers_bytes,
            uniform_bytes,
            render_target_bytes,
            total_bytes,
        }
    }

    #[cfg(test)]
    fn all_buffer_usages(&self) -> Vec<(&'static str, wgpu::BufferUsages)> {
        let mut usages = vec![
            ("arena_vb", self.arena_vb.usage()),
            ("arena_ib", self.arena_ib.usage()),
            ("sphere_vb", self.sphere_vb.usage()),
            ("sphere_ib", self.sphere_ib.usage()),
            ("humanoid_vb", self.humanoid_vb.usage()),
            ("humanoid_ib", self.humanoid_ib.usage()),
            ("pill_vb", self.pill_vb.usage()),
            ("pill_ib", self.pill_ib.usage()),
            ("weapon_vb", self.weapon_vb.usage()),
            ("weapon_ib", self.weapon_ib.usage()),
            ("weapon_uniform_buf", self.weapon_uniform_buf.usage()),
            ("target_input_buf", self.target_input_buf.usage()),
            ("target_meta_buf", self.target_meta_buf.usage()),
            ("target_gpu_buf", self.target_gpu_buf.usage()),
            ("particle_state_buf", self.particle_state_buf.usage()),
            ("particle_render_buf", self.particle_render_buf.usage()),
            ("impulse_buf", self.impulse_buf.usage()),
            ("particle_meta_buf", self.particle_meta_buf.usage()),
            ("sim_uniform_buf", self.sim_uniform_buf.usage()),
            ("frame_uniform_buf", self.frame_uniform_buf.usage()),
            ("overlay_uniform_buf", self.overlay_uniform_buf.usage()),
        ];
        if let Some(vb) = &self.brush_vb {
            usages.push(("brush_vb", vb.usage()));
        }
        if let Some(ib) = &self.brush_ib {
            usages.push(("brush_ib", ib.usage()));
        }
        usages
    }

    #[allow(clippy::too_many_arguments)]
    fn prepare_frame(
        &mut self,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
        snapshot: &RenderSnapshot<'_>,
        target_kinds: &[TargetMeshKind],
        target_yaws_rad: &[f32],
        target_head_flashes: &[f32],
        target_health_ratios: &[f32],
        target_pill_half_lengths: &[f32],
        impulses: &[HitEffectEvent],
        crosshair_override: Option<CrosshairBuilderConfig>,
        cosmetics: &ArenaTargetCosmetics,
        arena_bounds: Option<([f32; 3], [f32; 3])>,
        hitmarker: Option<HitmarkerState>,
        shot_vision: Option<ShotVisionOverlay>,
        viewmodel: Option<WeaponViewmodelState>,
        dt_secs: f32,
        elapsed_secs: f32,
        frame_index: u32,
    ) -> (u32, u32, u32, bool, Option<WeaponHand>) {
        if let Some((min, max)) = arena_bounds {
            let valid = min.iter().all(|v| v.is_finite())
                && max.iter().all(|v| v.is_finite())
                && (0..3).all(|i| min[i] + 1.0 < max[i]);
            if valid && (min, max) != self.current_arena_bounds {
                let (arena_verts, _) = build_arena_mesh_with_bounds(min, max);
                queue.write_buffer(&self.arena_vb, 0, bytemuck::cast_slice(&arena_verts));
                self.current_arena_bounds = (min, max);
            }
        }
        let camera_pos = extract_camera_pos(snapshot.view_proj);
        let light_dir = Vec3::new(0.35, 0.85, 0.40).normalize();
        let sanitize_f = |v: f32, default: f32| if v.is_finite() { v } else { default };
        let sanitize_v4 = |v: [f32; 4], default: [f32; 4]| {
            [
                sanitize_f(v[0], default[0]),
                sanitize_f(v[1], default[1]),
                sanitize_f(v[2], default[2]),
                sanitize_f(v[3], default[3]),
            ]
        };
        let theme = self.map_theme;
        let rgb4 = |c: [f32; 3]| [c[0], c[1], c[2], 0.0];
        let frame_uniforms = FrameUniforms {
            view_proj: snapshot.view_proj.to_cols_array_2d(),
            camera_pos: [camera_pos.x, camera_pos.y, camera_pos.z, 1.0],
            light_dir: [light_dir.x, light_dir.y, light_dir.z, 0.0],
            arena_floor_tint: sanitize_v4(cosmetics.floor_tint, [1.0; 4]),
            arena_wall_tint: sanitize_v4(cosmetics.wall_tint, [1.0; 4]),
            arena_sky_tint: sanitize_v4(cosmetics.sky_tint, [1.0; 4]),
            hit_target_color: sanitize_v4(cosmetics.hit_target_color, [1.0, 0.96, 0.82, 1.0]),
            target_material: [
                sanitize_f(cosmetics.target_metallic, 0.0).clamp(0.0, 1.0),
                sanitize_f(cosmetics.target_smoothness, 0.5).clamp(0.0, 1.0),
                sanitize_f(cosmetics.healthbar_scale, 1.0).max(0.0),
                sanitize_f(cosmetics.healthbar_opacity, 0.9).clamp(0.0, 1.0),
            ],
            map_floor: rgb4(theme.floor),
            map_wall: rgb4(theme.wall),
            map_grid: rgb4(theme.grid),
            map_sky: rgb4(theme.sky),
        };
        queue.write_buffer(
            &self.frame_uniform_buf,
            0,
            bytemuck::bytes_of(&frame_uniforms),
        );

        let instance_count = snapshot.targets.len().min(MAX_TARGET_INSTANCES);
        if instance_count > 0 {
            queue.write_buffer(
                &self.target_input_buf,
                0,
                bytemuck::cast_slice(&snapshot.targets[..instance_count]),
            );
            let mut metas = [TargetComputeMeta::default(); MAX_TARGET_INSTANCES];
            for (i, meta) in metas[..instance_count].iter_mut().enumerate() {
                let kind = target_kinds
                    .get(i)
                    .copied()
                    .unwrap_or(TargetMeshKind::Sphere);
                let raw_yaw = target_yaws_rad.get(i).copied().unwrap_or(0.0);
                let yaw = if raw_yaw.is_finite() { raw_yaw } else { 0.0 };
                let raw_hf = target_head_flashes.get(i).copied().unwrap_or(0.0);
                let head_flash = if raw_hf.is_finite() {
                    raw_hf.clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let raw_hr = target_health_ratios.get(i).copied().unwrap_or(-1.0);
                let health_ratio = if raw_hr.is_finite() { raw_hr } else { -1.0 };
                let raw_ph = target_pill_half_lengths.get(i).copied().unwrap_or(0.0);
                let pill_half_len = if raw_ph.is_finite() {
                    raw_ph.max(0.0)
                } else {
                    0.0
                };
                meta.mesh_kind = kind as u32;
                meta.yaw_bits = yaw.to_bits();
                meta.head_flash_bits = head_flash.to_bits();
                meta.health_ratio_bits = health_ratio.to_bits();
                meta.pill_half_len_bits = pill_half_len.to_bits();
            }
            queue.write_buffer(
                &self.target_meta_buf,
                0,
                bytemuck::cast_slice(&metas[..instance_count]),
            );
        }

        let impulse_count = impulses.len().min(MAX_IMPULSES_PER_FRAME);
        if impulse_count > 0 {
            queue.write_buffer(
                &self.impulse_buf,
                0,
                bytemuck::cast_slice(&impulses[..impulse_count]),
            );
        }

        let sim_uniforms = SimUniforms {
            time_params: [dt_secs.clamp(0.0, 0.5), elapsed_secs, -9.8, 2.2],
            counts: [
                instance_count as u32,
                impulse_count as u32,
                MAX_PARTICLES as u32,
                frame_index,
            ],
            camera_pos: [camera_pos.x, camera_pos.y, camera_pos.z, 1.0],
        };
        queue.write_buffer(&self.sim_uniform_buf, 0, bytemuck::bytes_of(&sim_uniforms));

        let reticle_dims = if snapshot.show_crosshair && self.custom_reticle_enabled {
            self.custom_reticle
                .as_ref()
                .map(|r| (r.width as f32, r.height as f32))
        } else {
            None
        };
        let draw_custom_reticle = reticle_dims.is_some();
        let (overlay_uniforms, overlay_quad_count) = pack_overlay_quads(
            width,
            height,
            snapshot,
            crosshair_override,
            hitmarker,
            shot_vision,
            reticle_dims,
        );
        if overlay_quad_count > 0 || draw_custom_reticle {
            queue.write_buffer(
                &self.overlay_uniform_buf,
                0,
                bytemuck::bytes_of(&overlay_uniforms),
            );
        }

        let weapon_draw = viewmodel.filter(|vm| vm.visible).map(|vm| {
            let safe_aspect = if height > 0 {
                (width as f32 / height as f32).clamp(0.5, 4.0)
            } else {
                16.0 / 9.0
            };
            let hand_sign = vm.hand.sign_x();
            let recoil = if vm.recoil.is_finite() {
                vm.recoil.clamp(0.0, 1.5)
            } else {
                0.0
            };
            let ads = if vm.ads_blend.is_finite() {
                vm.ads_blend.clamp(0.0, 1.0)
            } else {
                0.0
            };
            let sway_x = if vm.sway[0].is_finite() {
                vm.sway[0].clamp(-0.04, 0.04)
            } else {
                0.0
            };
            let sway_y = if vm.sway[1].is_finite() {
                vm.sway[1].clamp(-0.04, 0.04)
            } else {
                0.0
            };

            let aspect_scale_x = (safe_aspect / (16.0 / 9.0)).clamp(0.76, 1.0);
            let base_x = (0.205 * aspect_scale_x * (1.0 - 0.16 * ads)) * hand_sign + sway_x;
            let base_y = -0.175 + 0.014 * ads + 0.013 * recoil + sway_y;
            let base_z = -0.41 + 0.025 * ads + 0.028 * recoil;

            let yaw = (0.075 * (1.0 - 0.25 * ads)) * hand_sign;
            let pitch = 0.025 + 0.15 * recoil;
            let roll = (-0.055 + 0.05 * recoil) * hand_sign;

            let vm_proj = glam::camera::rh::proj::directx::perspective(
                56.0_f32.to_radians(),
                safe_aspect,
                0.02,
                4.0,
            );
            let rot = Mat4::from_euler(glam::EulerRot::YXZ, yaw, pitch, roll);
            let model = Mat4::from_translation(Vec3::new(base_x, base_y, base_z)) * rot;
            let slide_blowback = 0.046 * recoil;
            let muzzle_flash = ((recoil - 0.65) / 0.35).clamp(0.0, 1.0);
            let light = Vec3::new(0.42, 0.84, 0.55).normalize();
            let uniforms = WeaponUniforms {
                view_proj: vm_proj.to_cols_array_2d(),
                model: model.to_cols_array_2d(),
                light_dir: [light.x, light.y, light.z, 0.0],
                params: [hand_sign, slide_blowback, muzzle_flash, 0.0],
                skin: cosmetics.weapon_skin.shader_params(elapsed_secs),
            };
            queue.write_buffer(&self.weapon_uniform_buf, 0, bytemuck::bytes_of(&uniforms));
            vm.hand
        });

        (
            instance_count as u32,
            impulse_count as u32,
            overlay_quad_count,
            draw_custom_reticle,
            weapon_draw,
        )
    }

    fn encode_compute_passes(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        instance_count: u32,
        impulse_count: u32,
    ) {
        {
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("sim_compute_step_pass"),
                timestamp_writes: None,
            });
            cpass.set_bind_group(0, &self.sim_compute_bind_group, &[]);
            if instance_count > 0 {
                cpass.set_pipeline(&self.cs_targets_pipeline);
                cpass.dispatch_workgroups(instance_count.div_ceil(64), 1, 1);
            }
            cpass.set_pipeline(&self.cs_particles_step_pipeline);
            cpass.dispatch_workgroups((MAX_PARTICLES as u32).div_ceil(64), 1, 1);
        }

        if impulse_count > 0 {
            let mut spawn_pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("sim_compute_spawn_pass"),
                timestamp_writes: None,
            });
            spawn_pass.set_pipeline(&self.cs_particles_spawn_pipeline);
            spawn_pass.set_bind_group(0, &self.sim_compute_bind_group, &[]);
            let total_spawns = impulse_count * PARTICLES_PER_IMPULSE;
            spawn_pass.dispatch_workgroups(total_spawns.div_ceil(64), 1, 1);
        }
    }

    fn encode_scene_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        color_view: &wgpu::TextureView,
        depth_view: &wgpu::TextureView,
        instance_count: u32,
        target_kinds: &[TargetMeshKind],
    ) {
        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("aim_scene_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: 0.025,
                        g: 0.032,
                        b: 0.048,
                        a: 1.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });

        rpass.set_pipeline(&self.arena_pipeline);
        rpass.set_bind_group(0, &self.frame_bind_group, &[]);
        rpass.set_vertex_buffer(0, self.arena_vb.slice(..));
        rpass.set_index_buffer(self.arena_ib.slice(..), wgpu::IndexFormat::Uint16);
        rpass.draw_indexed(0..self.arena_index_count, 0, 0..1);

        if self.brush_index_count > 0
            && let (Some(vb), Some(ib)) = (&self.brush_vb, &self.brush_ib)
        {
            rpass.set_vertex_buffer(0, vb.slice(..));
            rpass.set_index_buffer(ib.slice(..), wgpu::IndexFormat::Uint32);
            rpass.draw_indexed(0..self.brush_index_count, 0, 0..1);
        }

        if instance_count > 0 {
            rpass.set_pipeline(&self.target_pipeline);
            rpass.set_bind_group(0, &self.frame_bind_group, &[]);
            rpass.set_vertex_buffer(1, self.target_gpu_buf.slice(..));

            if target_kinds.is_empty() {
                rpass.set_vertex_buffer(0, self.sphere_vb.slice(..));
                rpass.set_index_buffer(self.sphere_ib.slice(..), wgpu::IndexFormat::Uint16);
                rpass.draw_indexed(0..self.sphere_index_count, 0, 0..instance_count);
            } else {
                let mut start = 0_u32;
                while start < instance_count {
                    let kind = target_kinds
                        .get(start as usize)
                        .copied()
                        .unwrap_or(TargetMeshKind::Sphere);
                    let mut end = start + 1;
                    while end < instance_count {
                        let next_kind = target_kinds
                            .get(end as usize)
                            .copied()
                            .unwrap_or(TargetMeshKind::Sphere);
                        if next_kind != kind {
                            break;
                        }
                        end += 1;
                    }
                    match kind {
                        TargetMeshKind::Sphere => {
                            rpass.set_pipeline(&self.target_pipeline);
                            rpass.set_vertex_buffer(0, self.sphere_vb.slice(..));
                            rpass.set_index_buffer(
                                self.sphere_ib.slice(..),
                                wgpu::IndexFormat::Uint16,
                            );
                            rpass.draw_indexed(0..self.sphere_index_count, 0, start..end);
                        }
                        TargetMeshKind::Humanoid => {
                            rpass.set_vertex_buffer(0, self.humanoid_vb.slice(..));
                            rpass.set_index_buffer(
                                self.humanoid_ib.slice(..),
                                wgpu::IndexFormat::Uint16,
                            );
                            rpass.set_pipeline(&self.target_pipeline);
                            let body_end = self.humanoid_parts.body_index_start
                                + self.humanoid_parts.body_index_count;
                            rpass.draw_indexed(
                                self.humanoid_parts.body_index_start..body_end,
                                0,
                                start..end,
                            );
                            rpass.set_pipeline(&self.target_head_pipeline);
                            let head_end = self.humanoid_parts.head_index_start
                                + self.humanoid_parts.head_index_count;
                            rpass.draw_indexed(
                                self.humanoid_parts.head_index_start..head_end,
                                0,
                                start..end,
                            );
                        }
                        TargetMeshKind::Pill => {
                            rpass.set_pipeline(&self.target_pipeline);
                            rpass.set_vertex_buffer(0, self.pill_vb.slice(..));
                            rpass.set_index_buffer(
                                self.pill_ib.slice(..),
                                wgpu::IndexFormat::Uint16,
                            );
                            rpass.draw_indexed(0..self.pill_index_count, 0, start..end);
                        }
                    }
                    start = end;
                }
            }

            rpass.set_pipeline(&self.healthbar_pipeline);
            rpass.set_bind_group(0, &self.frame_bind_group, &[]);
            rpass.set_vertex_buffer(0, self.target_gpu_buf.slice(..));
            rpass.draw(0..6, 0..instance_count);
        }

        rpass.set_pipeline(&self.particle_pipeline);
        rpass.set_bind_group(0, &self.frame_bind_group, &[]);
        rpass.set_vertex_buffer(0, self.particle_render_buf.slice(..));
        rpass.draw(0..6, 0..MAX_PARTICLES as u32);
    }

    fn encode_viewmodel_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        color_view: &wgpu::TextureView,
        depth_view: &wgpu::TextureView,
        hand: WeaponHand,
    ) {
        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("aim_viewmodel_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        });
        let pipeline = match hand {
            WeaponHand::Right => &self.weapon_pipeline_right,
            WeaponHand::Left => &self.weapon_pipeline_left,
        };
        rpass.set_pipeline(pipeline);
        rpass.set_bind_group(0, &self.weapon_bind_group, &[]);
        rpass.set_vertex_buffer(0, self.weapon_vb.slice(..));
        rpass.set_index_buffer(self.weapon_ib.slice(..), wgpu::IndexFormat::Uint16);
        rpass.draw_indexed(0..self.weapon_index_count, 0, 0..1);
    }

    fn encode_post_fx_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        dst_view: &wgpu::TextureView,
        src_bind_group: &wgpu::BindGroup,
    ) {
        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("aim_post_fx_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: dst_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            ..Default::default()
        });
        rpass.set_pipeline(&self.post_fx_pipeline);
        rpass.set_bind_group(0, src_bind_group, &[]);
        rpass.draw(0..3, 0..1);
    }

    fn encode_overlay_quads(
        &self,
        rpass: &mut wgpu::RenderPass<'_>,
        overlay_quad_count: u32,
        draw_custom_reticle: bool,
    ) {
        if overlay_quad_count > 0 {
            rpass.set_pipeline(&self.overlay_pipeline);
            rpass.set_bind_group(0, &self.overlay_bind_group, &[]);
            rpass.draw(0..6, 0..overlay_quad_count);
        }
        if draw_custom_reticle && let Some(ret) = &self.custom_reticle {
            rpass.set_pipeline(&self.custom_reticle_pipeline);
            rpass.set_bind_group(0, &self.overlay_bind_group, &[]);
            rpass.set_bind_group(1, &ret.bind_group, &[]);
            rpass.draw(0..6, 0..1);
        }
    }
}

pub struct Renderer {
    window: Arc<winit::window::Window>,
    adapter_info: wgpu::AdapterInfo,
    device: wgpu::Device,
    queue: wgpu::Queue,
    surface: wgpu::Surface<'static>,
    surface_config: wgpu::SurfaceConfiguration,
    present_mode: wgpu::PresentMode,
    minimized: bool,
    _depth_texture: wgpu::Texture,
    depth_view: wgpu::TextureView,
    core: SceneCore,
    ui: UiOverlay,
    crosshair_override: Option<CrosshairBuilderConfig>,
    cosmetics: ArenaTargetCosmetics,
    post_processing_fx: bool,
    post_fx_target: Option<PostFxTarget>,
    pending_impulses: [HitEffectEvent; MAX_IMPULSES_PER_FRAME],
    pending_impulse_count: usize,
    last_frame_instant: Option<Instant>,
    override_dt_secs: Option<f32>,
    elapsed_secs: f32,
    frame_index: u32,
}

impl Renderer {
    pub fn new(
        window: Arc<winit::window::Window>,
        config: RendererConfig,
    ) -> Result<Self, RenderError> {
        pollster::block_on(Self::new_async(window, config))
    }

    async fn new_async(
        window: Arc<winit::window::Window>,
        config: RendererConfig,
    ) -> Result<Self, RenderError> {
        let (surface, adapter) = acquire_surface_and_adapter(Arc::clone(&window), config).await?;
        let adapter_info = adapter.get_info();

        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("aim_device"),
                ..Default::default()
            })
            .await?;

        let caps = surface.get_capabilities(&adapter);
        let format = egui_wgpu::preferred_framebuffer_format(&caps.formats).unwrap_or_else(|_| {
            caps.formats
                .first()
                .copied()
                .unwrap_or(wgpu::TextureFormat::Bgra8Unorm)
        });
        let present_mode = select_present_mode(config.present_mode, &caps.present_modes);
        let alpha_mode = select_alpha_mode(&caps.alpha_modes);

        let inner_size = window.inner_size();
        let width = inner_size.width.max(1);
        let height = inner_size.height.max(1);

        let surface_config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            color_space: wgpu::SurfaceColorSpace::Auto,
            width,
            height,
            present_mode,
            desired_maximum_frame_latency: config.max_frame_latency.max(1),
            alpha_mode,
            view_formats: vec![],
        };
        surface.configure(&device, &surface_config);

        let (depth_texture, depth_view) = create_depth_texture(&device, width, height);
        let core = SceneCore::new(&device, format);
        let ui = UiOverlay::new(&window, &device, format);

        let mut renderer = Self {
            window,
            adapter_info,
            device,
            queue,
            surface,
            surface_config,
            present_mode,
            minimized: inner_size.width == 0 || inner_size.height == 0,
            _depth_texture: depth_texture,
            depth_view,
            core,
            ui,
            crosshair_override: None,
            cosmetics: ArenaTargetCosmetics::default(),
            post_processing_fx: false,
            post_fx_target: None,
            pending_impulses: [HitEffectEvent {
                origin_kind: [0.0; 4],
                dir_power: [0.0; 4],
                color: [0.0; 4],
            }; MAX_IMPULSES_PER_FRAME],
            pending_impulse_count: 0,
            last_frame_instant: None,
            override_dt_secs: None,
            elapsed_secs: 0.0,
            frame_index: 0,
        };
        renderer.warmup_swapchain()?;
        Ok(renderer)
    }

    fn warmup_swapchain(&mut self) -> Result<(), RenderError> {
        if self.minimized {
            return Ok(());
        }
        let snapshot = RenderSnapshot {
            view_proj: Mat4::IDENTITY,
            targets: &[],
            crosshair: CrosshairStyle::default(),
            hitmarker_alpha: 0.0,
            show_crosshair: false,
        };
        let effects = FrameEffects {
            dt_secs: 1.0 / 60.0,
            ..Default::default()
        };
        for _ in 0..2 {
            match self.render_with_effects(&snapshot, &effects, |ctx| {
                egui::Area::new(egui::Id::unique("aim_warmup")).show(ctx, |ui| {
                    ui.label(" ");
                });
            }) {
                Ok(_)
                | Err(
                    RenderError::SurfaceOccluded
                    | RenderError::SurfaceOutdated
                    | RenderError::SurfaceTimeout,
                ) => {}
                Err(err) => return Err(err),
            }
        }
        self.device
            .poll(wgpu::PollType::wait_indefinitely())
            .map_err(|err| RenderError::Poll(err.to_string()))?;
        self.frame_index = 0;
        self.elapsed_secs = 0.0;
        self.last_frame_instant = None;
        self.pending_impulse_count = 0;
        Ok(())
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            self.minimized = true;
            return;
        }
        self.minimized = false;
        if self.surface_config.width == width && self.surface_config.height == height {
            return;
        }
        self.surface_config.width = width;
        self.surface_config.height = height;
        self.surface.configure(&self.device, &self.surface_config);
        let (depth_texture, depth_view) = create_depth_texture(&self.device, width, height);
        self._depth_texture = depth_texture;
        self.depth_view = depth_view;
        self.sync_post_fx_target();
    }

    pub fn adapter_info(&self) -> &wgpu::AdapterInfo {
        &self.adapter_info
    }

    pub fn active_present_mode(&self) -> wgpu::PresentMode {
        self.present_mode
    }

    pub fn set_crosshair_builder(&mut self, style: Option<CrosshairBuilderConfig>) {
        self.crosshair_override = style;
    }

    pub fn set_map_theme(&mut self, theme: MapTheme) {
        self.core.map_theme = theme;
    }

    pub fn set_cosmetics(&mut self, cosmetics: ArenaTargetCosmetics) {
        self.cosmetics = cosmetics;
    }

    pub fn cosmetics(&self) -> &ArenaTargetCosmetics {
        &self.cosmetics
    }

    pub fn set_max_queued_frames(&mut self, frames: u32) {
        let clamped = frames.clamp(1, 3);
        if self.surface_config.desired_maximum_frame_latency != clamped {
            self.surface_config.desired_maximum_frame_latency = clamped;
            if !self.minimized {
                self.surface.configure(&self.device, &self.surface_config);
            }
        }
    }

    pub fn set_post_processing_fx(&mut self, enabled: bool) {
        if self.post_processing_fx != enabled {
            self.post_processing_fx = enabled;
            self.sync_post_fx_target();
        }
    }

    pub fn post_processing_fx(&self) -> bool {
        self.post_processing_fx
    }

    fn sync_post_fx_target(&mut self) {
        if !self.post_processing_fx {
            self.post_fx_target = None;
            return;
        }
        let w = self.surface_config.width.max(1);
        let h = self.surface_config.height.max(1);
        let needs_rebuild = match &self.post_fx_target {
            Some(t) => t.width != w || t.height != h || t.format != self.core.color_format,
            None => true,
        };
        if needs_rebuild {
            self.post_fx_target = Some(PostFxTarget::new(
                &self.device,
                &self.core.post_fx_bgl,
                &self.core.post_fx_sampler,
                w,
                h,
                self.core.color_format,
            ));
        }
    }

    pub fn handle_window_event(
        &mut self,
        event: &winit::event::WindowEvent,
    ) -> egui_winit::EventResponse {
        self.ui.handle_window_event(&self.window, event)
    }

    pub fn egui_context(&self) -> &egui::Context {
        self.ui.context()
    }

    pub fn vram_stats(&self) -> VramStats {
        let post_fx_bytes = self
            .post_fx_target
            .as_ref()
            .map_or(0, PostFxTarget::vram_bytes);
        let rt_bytes = render_target_bytes(
            self.surface_config.width,
            self.surface_config.height,
            self.surface_config.format,
        ) + post_fx_bytes;
        self.core.vram_stats(rt_bytes)
    }

    pub fn vram_bytes(&self) -> u64 {
        self.vram_stats().total_bytes
    }

    pub fn process_memory_stats(&self) -> ProcessMemoryStats {
        query_process_memory_stats()
    }

    pub fn emit_hit_effect(&mut self, event: HitEffectEvent) {
        if self.pending_impulse_count < MAX_IMPULSES_PER_FRAME {
            self.pending_impulses[self.pending_impulse_count] = event;
            self.pending_impulse_count += 1;
        }
    }

    pub fn set_frame_dt(&mut self, dt_secs: f32) {
        if dt_secs.is_finite() && dt_secs >= 0.0 {
            self.override_dt_secs = Some(dt_secs.clamp(0.0, 0.5));
        }
    }

    /// Uploads static map brushes once; `FrameEffects::world_brushes` also caches `(ptr, len)` to avoid redundant per-frame uploads.
    pub fn set_world_brushes(&mut self, brushes: &[aim_core::formats::BrushMesh]) {
        self.core
            .set_world_brushes(&self.device, &self.queue, brushes);
    }

    pub fn set_custom_crosshair_rgba(&mut self, width: u32, height: u32, rgba: &[u8]) {
        self.core
            .set_custom_crosshair_rgba(&self.device, &self.queue, width, height, rgba);
    }

    pub fn set_custom_crosshair_enabled(&mut self, enabled: bool) {
        self.core.custom_reticle_enabled = enabled && self.core.custom_reticle.is_some();
    }

    pub fn render(
        &mut self,
        snapshot: &RenderSnapshot<'_>,
        ui_callback: impl FnMut(&egui::Context),
    ) -> Result<RenderTimings, RenderError> {
        self.render_with_effects(snapshot, &FrameEffects::default(), ui_callback)
    }

    pub fn render_with_effects(
        &mut self,
        snapshot: &RenderSnapshot<'_>,
        effects: &FrameEffects<'_>,
        ui_callback: impl FnMut(&egui::Context),
    ) -> Result<RenderTimings, RenderError> {
        if self.minimized {
            return Err(RenderError::SurfaceOccluded);
        }

        let start = Instant::now();
        let (surface_texture, suboptimal) = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(tex) => (tex, false),
            wgpu::CurrentSurfaceTexture::Suboptimal(tex) => (tex, true),
            wgpu::CurrentSurfaceTexture::Timeout => return Err(RenderError::SurfaceTimeout),
            wgpu::CurrentSurfaceTexture::Occluded => return Err(RenderError::SurfaceOccluded),
            wgpu::CurrentSurfaceTexture::Outdated => {
                self.surface.configure(&self.device, &self.surface_config);
                return Err(RenderError::SurfaceOutdated);
            }
            wgpu::CurrentSurfaceTexture::Lost => return Err(RenderError::SurfaceLost),
            wgpu::CurrentSurfaceTexture::Validation => return Err(RenderError::SurfaceValidation),
        };

        let dt_secs = if effects.dt_secs.is_finite() && effects.dt_secs > 0.0 {
            self.override_dt_secs = None;
            self.last_frame_instant = Some(start);
            effects.dt_secs.clamp(0.0, 0.5)
        } else if let Some(dt) = self.override_dt_secs.take() {
            self.last_frame_instant = Some(start);
            dt
        } else if let Some(prev) = self.last_frame_instant.replace(start) {
            start.duration_since(prev).as_secs_f32().clamp(0.0, 0.1)
        } else {
            1.0 / 60.0
        };
        self.elapsed_secs += dt_secs;
        let frame_index = self.frame_index;
        self.frame_index = self.frame_index.wrapping_add(1);

        let mut merged_impulses = [HitEffectEvent {
            origin_kind: [0.0; 4],
            dir_power: [0.0; 4],
            color: [0.0; 4],
        }; MAX_IMPULSES_PER_FRAME];
        let mut total_impulses = 0_usize;
        let queued = self.pending_impulse_count.min(MAX_IMPULSES_PER_FRAME);
        merged_impulses[..queued].copy_from_slice(&self.pending_impulses[..queued]);
        total_impulses += queued;
        self.pending_impulse_count = 0;

        let extra = effects
            .impulses
            .len()
            .min(MAX_IMPULSES_PER_FRAME - total_impulses);
        if extra > 0 {
            merged_impulses[total_impulses..total_impulses + extra]
                .copy_from_slice(&effects.impulses[..extra]);
            total_impulses += extra;
        }

        if let Some(post_fx) = effects.post_processing_fx {
            self.set_post_processing_fx(post_fx);
        }
        if let Some(brushes) = effects.world_brushes {
            self.core
                .set_world_brushes_if_changed(&self.device, &self.queue, brushes);
        }
        let active_crosshair = effects.crosshair_override.or(self.crosshair_override);
        let active_cosmetics = effects.cosmetics_override.unwrap_or(self.cosmetics);

        let width = self.surface_config.width;
        let height = self.surface_config.height;
        let (instance_count, impulse_count, overlay_quad_count, draw_custom_reticle, weapon_draw) =
            self.core.prepare_frame(
                &self.queue,
                width,
                height,
                snapshot,
                effects.target_kinds,
                effects.target_yaws_rad,
                effects.target_head_flashes,
                effects.target_health_ratios,
                effects.target_pill_half_lengths,
                &merged_impulses[..total_impulses],
                active_crosshair,
                &active_cosmetics,
                effects.arena_bounds,
                effects.hitmarker,
                effects.shot_vision,
                effects.viewmodel,
                dt_secs,
                self.elapsed_secs,
                frame_index,
            );

        let color_view = surface_texture
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("aim_frame_encoder"),
            });

        let ui_frame = self.ui.prepare_and_upload_throttled(
            &self.window,
            &self.device,
            &self.queue,
            &mut encoder,
            width,
            height,
            effects.ui_max_hz,
            effects.ui_force_refresh,
            ui_callback,
        );

        self.core
            .encode_compute_passes(&mut encoder, instance_count, impulse_count);
        if let Some(post_fx) = &self.post_fx_target {
            self.core.encode_scene_pass(
                &mut encoder,
                &post_fx.view,
                &self.depth_view,
                instance_count,
                effects.target_kinds,
            );
            if let Some(hand) = weapon_draw {
                self.core.encode_viewmodel_pass(
                    &mut encoder,
                    &post_fx.view,
                    &self.depth_view,
                    hand,
                );
            }
            self.core
                .encode_post_fx_pass(&mut encoder, &color_view, &post_fx.bind_group);
        } else {
            self.core.encode_scene_pass(
                &mut encoder,
                &color_view,
                &self.depth_view,
                instance_count,
                effects.target_kinds,
            );
            if let Some(hand) = weapon_draw {
                self.core
                    .encode_viewmodel_pass(&mut encoder, &color_view, &self.depth_view, hand);
            }
        }

        {
            let mut overlay_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("aim_overlay_and_ui_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                ..Default::default()
            });
            self.core.encode_overlay_quads(
                &mut overlay_pass,
                overlay_quad_count,
                draw_custom_reticle,
            );
            self.ui.paint(
                &mut overlay_pass.forget_lifetime(),
                &ui_frame.paint_jobs,
                &ui_frame.screen_descriptor,
            );
        }

        self.queue.submit(
            ui_frame
                .user_cmd_bufs
                .into_iter()
                .chain(std::iter::once(encoder.finish())),
        );
        self.queue.present(surface_texture);
        self.ui.free_textures(&ui_frame.textures_to_free);

        Ok(RenderTimings {
            encode_submit_ns: start.elapsed().as_nanos() as u64,
            suboptimal,
            gpu_vram_bytes: self.vram_bytes(),
        })
    }

    pub fn render_offscreen_test(
        width: u32,
        height: u32,
        snapshot: &RenderSnapshot<'_>,
        force_warp: bool,
    ) -> Result<Vec<u8>, RenderError> {
        let step = OffscreenEffectStep {
            snapshot: *snapshot,
            effects: FrameEffects {
                dt_secs: 1.0 / 60.0,
                ..Default::default()
            },
        };
        let mut report =
            Self::render_offscreen_test_with_effects(width, height, &[step], force_warp)?;
        Ok(report.frames.pop().unwrap_or_default())
    }

    pub fn render_offscreen_test_with_effects(
        width: u32,
        height: u32,
        steps: &[OffscreenEffectStep<'_>],
        force_warp: bool,
    ) -> Result<OffscreenRenderReport, RenderError> {
        if width == 0 || height == 0 {
            return Err(RenderError::InvalidDimensions { width, height });
        }
        pollster::block_on(Self::render_offscreen_test_with_effects_async(
            width, height, steps, force_warp, None,
        ))
    }

    async fn render_offscreen_test_with_effects_async(
        width: u32,
        height: u32,
        steps: &[OffscreenEffectStep<'_>],
        force_warp: bool,
        custom_reticle: Option<(u32, u32, &[u8])>,
    ) -> Result<OffscreenRenderReport, RenderError> {
        let adapter = request_headless_adapter(force_warp).await?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("aim_offscreen_device"),
                ..Default::default()
            })
            .await?;

        let mut core = SceneCore::new(&device, OFFSCREEN_FORMAT);
        if let Some((rw, rh, rgba)) = custom_reticle {
            core.set_custom_crosshair_rgba(&device, &queue, rw, rh, rgba);
        }

        let color_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("offscreen_color"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: OFFSCREEN_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let color_view = color_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let (_depth_texture, depth_view) = create_depth_texture(&device, width, height);

        let unpadded_bytes_per_row = width * 4;
        let padded_bytes_per_row =
            align_to(unpadded_bytes_per_row, wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let readback_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("offscreen_readback"),
            size: padded_bytes_per_row as u64 * height as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let mut frames = Vec::with_capacity(steps.len());
        let mut elapsed_secs = 0.0_f32;
        let mut post_fx_target: Option<PostFxTarget> = None;

        for (frame_idx, step) in steps.iter().enumerate() {
            let dt = if step.effects.dt_secs.is_finite() && step.effects.dt_secs >= 0.0 {
                step.effects.dt_secs
            } else {
                1.0 / 60.0
            };
            elapsed_secs += dt;

            if let Some(enabled) = step.effects.post_processing_fx {
                if enabled && post_fx_target.is_none() {
                    post_fx_target = Some(PostFxTarget::new(
                        &device,
                        &core.post_fx_bgl,
                        &core.post_fx_sampler,
                        width,
                        height,
                        OFFSCREEN_FORMAT,
                    ));
                } else if !enabled {
                    post_fx_target = None;
                }
            }

            if let Some(brushes) = step.effects.world_brushes {
                core.set_world_brushes_if_changed(&device, &queue, brushes);
            }

            let cosmetics = step.effects.cosmetics_override.unwrap_or_default();
            let (
                instance_count,
                impulse_count,
                overlay_quad_count,
                draw_custom_reticle,
                weapon_draw,
            ) = core.prepare_frame(
                &queue,
                width,
                height,
                &step.snapshot,
                step.effects.target_kinds,
                step.effects.target_yaws_rad,
                step.effects.target_head_flashes,
                step.effects.target_health_ratios,
                step.effects.target_pill_half_lengths,
                step.effects.impulses,
                step.effects.crosshair_override,
                &cosmetics,
                step.effects.arena_bounds,
                step.effects.hitmarker,
                step.effects.shot_vision,
                step.effects.viewmodel,
                dt,
                elapsed_secs,
                frame_idx as u32,
            );

            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("offscreen_encoder"),
            });

            core.encode_compute_passes(&mut encoder, instance_count, impulse_count);
            if let Some(post_fx) = &post_fx_target {
                core.encode_scene_pass(
                    &mut encoder,
                    &post_fx.view,
                    &depth_view,
                    instance_count,
                    step.effects.target_kinds,
                );
                if let Some(hand) = weapon_draw {
                    core.encode_viewmodel_pass(&mut encoder, &post_fx.view, &depth_view, hand);
                }
                core.encode_post_fx_pass(&mut encoder, &color_view, &post_fx.bind_group);
            } else {
                core.encode_scene_pass(
                    &mut encoder,
                    &color_view,
                    &depth_view,
                    instance_count,
                    step.effects.target_kinds,
                );
                if let Some(hand) = weapon_draw {
                    core.encode_viewmodel_pass(&mut encoder, &color_view, &depth_view, hand);
                }
            }

            {
                let mut overlay_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("offscreen_overlay_pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &color_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Load,
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    ..Default::default()
                });
                core.encode_overlay_quads(
                    &mut overlay_pass,
                    overlay_quad_count,
                    draw_custom_reticle,
                );
            }

            encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: &color_texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer: &readback_buffer,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(padded_bytes_per_row),
                        rows_per_image: Some(height),
                    },
                },
                wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
            );

            queue.submit(std::iter::once(encoder.finish()));

            let slice = readback_buffer.slice(..);
            let (tx, rx) = mpsc::channel();
            slice.map_async(wgpu::MapMode::Read, move |res| {
                let _ = tx.send(res);
            });
            device
                .poll(wgpu::PollType::wait_indefinitely())
                .map_err(|err| RenderError::Poll(err.to_string()))?;

            match rx.recv() {
                Ok(Ok(())) => {}
                Ok(Err(err)) => return Err(RenderError::BufferMap(err.to_string())),
                Err(err) => return Err(RenderError::BufferMap(err.to_string())),
            }

            let mapped = slice
                .get_mapped_range()
                .map_err(|err| RenderError::BufferMap(err.to_string()))?;
            let mut pixels = Vec::with_capacity((unpadded_bytes_per_row * height) as usize);
            for row in 0..height as usize {
                let start = row * padded_bytes_per_row as usize;
                let end = start + unpadded_bytes_per_row as usize;
                pixels.extend_from_slice(&mapped[start..end]);
            }
            drop(mapped);
            readback_buffer.unmap();
            frames.push(pixels);
        }

        let vram_stats = core.vram_stats(render_target_bytes(width, height, OFFSCREEN_FORMAT));
        let process_memory = query_process_memory_stats();

        Ok(OffscreenRenderReport {
            frames,
            vram_stats,
            process_memory,
        })
    }
}

fn render_target_bytes(width: u32, height: u32, color_format: wgpu::TextureFormat) -> u64 {
    let px = width.max(1) as u64 * height.max(1) as u64;
    let color_bpp = color_format.block_copy_size(None).unwrap_or(4) as u64;
    let depth_bpp = DEPTH_FORMAT.block_copy_size(None).unwrap_or(4) as u64;
    px * (color_bpp + depth_bpp)
}

/// Configures DX12 low-latency swapchain behavior (`wgpu` 30 `wgpu_hal::dx12::Surface`):
/// - `latency_waitable_object: Wait` enables `DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT`
///   with `SetMaximumFrameLatency(desired_maximum_frame_latency)` (1) and waits before backbuffer acquire.
/// - `PresentMode::Immediate` uses `DXGI_SWAP_EFFECT_FLIP_DISCARD` + `DXGI_SWAP_CHAIN_FLAG_ALLOW_TEARING`.
fn instance_descriptor(backends: wgpu::Backends) -> wgpu::InstanceDescriptor {
    wgpu::InstanceDescriptor {
        backends,
        flags: wgpu::InstanceFlags::from_build_config(),
        backend_options: wgpu::BackendOptions {
            dx12: wgpu::Dx12BackendOptions {
                shader_compiler: wgpu::Dx12Compiler::Auto,
                latency_waitable_object: wgpu::Dx12UseFrameLatencyWaitableObject::Wait,
                ..Default::default()
            },
            ..Default::default()
        },
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    }
}

async fn acquire_surface_and_adapter(
    window: Arc<winit::window::Window>,
    config: RendererConfig,
) -> Result<(wgpu::Surface<'static>, wgpu::Adapter), RenderError> {
    if config.force_fallback_adapter {
        let backends = match config.backend {
            BackendPreference::Auto => wgpu::Backends::DX12,
            other => other.to_wgpu_backends(),
        };
        let instance = wgpu::Instance::new(instance_descriptor(backends));
        let surface = instance.create_surface(window)?;
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                force_fallback_adapter: true,
                compatible_surface: Some(&surface),
                apply_limit_buckets: false,
            })
            .await
            .map_err(|_| RenderError::AdapterNotFound)?;
        return Ok((surface, adapter));
    }

    let candidate_backends: &[wgpu::Backends] = match config.backend {
        BackendPreference::Auto => &[wgpu::Backends::DX12, wgpu::Backends::VULKAN],
        BackendPreference::Dx12 => &[wgpu::Backends::DX12],
        BackendPreference::Vulkan => &[wgpu::Backends::VULKAN],
    };

    let mut last_surface_err = None;
    for &backends in candidate_backends {
        let instance = wgpu::Instance::new(instance_descriptor(backends));
        let surface = match instance.create_surface(Arc::clone(&window)) {
            Ok(surface) => surface,
            Err(err) => {
                last_surface_err = Some(err);
                continue;
            }
        };
        if let Ok(adapter) = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                force_fallback_adapter: false,
                compatible_surface: Some(&surface),
                apply_limit_buckets: false,
            })
            .await
        {
            return Ok((surface, adapter));
        }
    }

    if let Some(err) = last_surface_err {
        Err(RenderError::CreateSurface(err))
    } else {
        Err(RenderError::AdapterNotFound)
    }
}

async fn request_headless_adapter(force_warp: bool) -> Result<wgpu::Adapter, RenderError> {
    if force_warp {
        let instance = wgpu::Instance::new(instance_descriptor(wgpu::Backends::DX12));
        return instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::LowPower,
                force_fallback_adapter: true,
                compatible_surface: None,
                apply_limit_buckets: false,
            })
            .await
            .map_err(|_| RenderError::AdapterNotFound);
    }

    for backends in [wgpu::Backends::DX12, wgpu::Backends::VULKAN] {
        let instance = wgpu::Instance::new(instance_descriptor(backends));
        if let Ok(adapter) = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                force_fallback_adapter: false,
                compatible_surface: None,
                apply_limit_buckets: false,
            })
            .await
        {
            return Ok(adapter);
        }
    }

    Err(RenderError::AdapterNotFound)
}

fn select_present_mode(
    preferred: PresentModePreference,
    available: &[wgpu::PresentMode],
) -> wgpu::PresentMode {
    let desired = preferred.to_wgpu();
    if available.contains(&desired) {
        return desired;
    }
    for fallback in [
        wgpu::PresentMode::Immediate,
        wgpu::PresentMode::Mailbox,
        wgpu::PresentMode::Fifo,
    ] {
        if available.contains(&fallback) {
            return fallback;
        }
    }
    available
        .first()
        .copied()
        .unwrap_or(wgpu::PresentMode::Fifo)
}

fn select_alpha_mode(available: &[wgpu::CompositeAlphaMode]) -> wgpu::CompositeAlphaMode {
    if available.contains(&wgpu::CompositeAlphaMode::Opaque) {
        wgpu::CompositeAlphaMode::Opaque
    } else if available.contains(&wgpu::CompositeAlphaMode::Auto) {
        wgpu::CompositeAlphaMode::Auto
    } else {
        available
            .first()
            .copied()
            .unwrap_or(wgpu::CompositeAlphaMode::Auto)
    }
}

fn create_depth_texture(
    device: &wgpu::Device,
    width: u32,
    height: u32,
) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("aim_depth_texture"),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: DEPTH_FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    (texture, view)
}

fn create_buffer_init(
    device: &wgpu::Device,
    label: &str,
    usage: wgpu::BufferUsages,
    data: &[u8],
) -> wgpu::Buffer {
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: data.len() as u64,
        usage,
        mapped_at_creation: true,
    });
    buf.slice(..)
        .get_mapped_range_mut()
        .expect("mapped_at_creation buffer range should be mappable")
        .copy_from_slice(data);
    buf.unmap();
    buf
}

fn world_brushes_signature(brushes: &[aim_core::formats::BrushMesh]) -> u64 {
    let mut hash = 0xcbf29ce484222325_u64;
    let mut mix = |bytes: &[u8]| {
        for &b in bytes {
            hash ^= b as u64;
            hash = hash.wrapping_mul(0x100000001b3);
        }
    };
    mix(&(brushes.len() as u64).to_le_bytes());
    for brush in brushes {
        mix(&(brush.vertices.len() as u64).to_le_bytes());
        mix(bytemuck::cast_slice(&brush.vertices));
        mix(&(brush.normals.len() as u64).to_le_bytes());
        mix(bytemuck::cast_slice(&brush.normals));
        mix(&(brush.indices.len() as u64).to_le_bytes());
        mix(bytemuck::cast_slice(&brush.indices));
    }
    hash
}

fn align_to(value: u32, alignment: u32) -> u32 {
    let rem = value % alignment;
    if rem == 0 {
        value
    } else {
        value + (alignment - rem)
    }
}

fn extract_camera_pos(view_proj: Mat4) -> Vec3 {
    if view_proj.determinant().abs() > 1e-12 {
        let eye_h = view_proj.inverse() * Vec4::new(0.0, 0.0, 1.0, 0.0);
        if eye_h.w.abs() > 1e-6 && eye_h.is_finite() {
            return eye_h.truncate() / eye_h.w;
        }
    }
    Vec3::new(0.0, 1.6, 0.0)
}

fn push_overlay_quad(uniforms: &mut OverlayUniforms, count: &mut usize, quad: OverlayQuad) {
    if *count < MAX_OVERLAY_QUADS {
        uniforms.quads[*count] = quad;
        *count += 1;
    }
}

#[allow(clippy::too_many_arguments)]
fn push_crosshair_arms(
    uniforms: &mut OverlayUniforms,
    count: &mut usize,
    cx: f32,
    cy: f32,
    arm_len: f32,
    thickness_px: f32,
    gap: f32,
    outline_op: f32,
    color: [f32; 4],
) {
    if arm_len <= 0.0 {
        return;
    }
    let half_thick = (thickness_px * 0.5).max(0.5);
    let offset = gap + arm_len * 0.5;
    let half_len = arm_len * 0.5;
    let arm_rects = [
        [cx - offset, cy, half_len, half_thick],
        [cx + offset, cy, half_len, half_thick],
        [cx, cy - offset, half_thick, half_len],
        [cx, cy + offset, half_thick, half_len],
    ];
    if outline_op > 0.001 {
        let outline_col = [0.0, 0.0, 0.0, outline_op * color[3].clamp(0.0, 1.0)];
        for rect in arm_rects {
            push_overlay_quad(
                uniforms,
                count,
                OverlayQuad {
                    center_half: [rect[0], rect[1], rect[2] + 1.0, rect[3] + 1.0],
                    angle_pad: [0.0; 4],
                    extra: [0.0; 4],
                    color: outline_col,
                },
            );
        }
    }
    for rect in arm_rects {
        push_overlay_quad(
            uniforms,
            count,
            OverlayQuad {
                center_half: rect,
                angle_pad: [0.0; 4],
                extra: [0.0; 4],
                color,
            },
        );
    }
}

fn push_shot_vision_quads(
    uniforms: &mut OverlayUniforms,
    count: &mut usize,
    width: u32,
    height: u32,
    sv: ShotVisionOverlay,
) {
    if !sv
        .screen_norm
        .iter()
        .all(|v| v.is_finite() && (0.0..=1.0).contains(v))
    {
        return;
    }
    let color = [
        sv.color[0].clamp(0.0, 1.0),
        sv.color[1].clamp(0.0, 1.0),
        sv.color[2].clamp(0.0, 1.0),
        sv.color[3].clamp(0.0, 1.0),
    ];
    if !color.iter().all(|v| v.is_finite()) || color[3] <= 0.001 {
        return;
    }
    let sx = sv.screen_norm[0] * width.max(1) as f32;
    let sy = sv.screen_norm[1] * height.max(1) as f32;

    match sv.style % 6 {
        0 => {
            push_overlay_quad(
                uniforms,
                count,
                OverlayQuad {
                    center_half: [sx, sy, 11.5, 11.5],
                    angle_pad: [0.65, 2.0, 8.0, 1.0],
                    color,
                    ..OverlayQuad::default()
                },
            );
            push_overlay_quad(
                uniforms,
                count,
                OverlayQuad {
                    center_half: [sx, sy, 3.5, 3.5],
                    angle_pad: [0.0, 1.0, 1.5, 0.5],
                    color,
                    ..OverlayQuad::default()
                },
            );
        }
        1 => {
            push_overlay_quad(
                uniforms,
                count,
                OverlayQuad {
                    center_half: [sx, sy, 13.5, 13.5],
                    angle_pad: [0.5, 2.0, 10.0, 1.1],
                    color,
                    ..OverlayQuad::default()
                },
            );
            push_crosshair_arms(uniforms, count, sx, sy, 4.0, 1.5, 7.0, 0.0, color);
        }
        2 => {
            for k in 0..4 {
                let angle = FRAC_PI_4 + (k as f32) * FRAC_PI_2;
                push_overlay_quad(
                    uniforms,
                    count,
                    OverlayQuad {
                        center_half: [sx + angle.cos() * 6.5, sy + angle.sin() * 6.5, 4.5, 1.0],
                        angle_pad: [angle, 0.0, 0.0, 0.0],
                        color,
                        ..OverlayQuad::default()
                    },
                );
            }
        }
        3 => {
            for sign in [-1.0_f32, 1.0_f32] {
                push_overlay_quad(
                    uniforms,
                    count,
                    OverlayQuad {
                        center_half: [sx + sign * 8.0, sy, 1.0, 7.0],
                        angle_pad: [0.0; 4],
                        color,
                        ..OverlayQuad::default()
                    },
                );
                for y_sign in [-1.0_f32, 1.0_f32] {
                    push_overlay_quad(
                        uniforms,
                        count,
                        OverlayQuad {
                            center_half: [sx + sign * 6.0, sy + y_sign * 6.0, 2.5, 1.0],
                            angle_pad: [0.0; 4],
                            color,
                            ..OverlayQuad::default()
                        },
                    );
                }
            }
        }
        4 => {
            push_crosshair_arms(uniforms, count, sx, sy, 6.0, 1.6, 2.5, 0.4, color);
            push_overlay_quad(
                uniforms,
                count,
                OverlayQuad {
                    center_half: [sx, sy, 3.0, 3.0],
                    angle_pad: [0.0, 1.0, 1.4, 0.4],
                    color,
                    ..OverlayQuad::default()
                },
            );
        }
        _ => {
            push_overlay_quad(
                uniforms,
                count,
                OverlayQuad {
                    center_half: [sx, sy, 14.5, 14.5],
                    angle_pad: [0.6, 2.0, 11.0, 1.2],
                    color,
                    ..OverlayQuad::default()
                },
            );
            push_overlay_quad(
                uniforms,
                count,
                OverlayQuad {
                    center_half: [sx, sy, 4.5, 4.5],
                    angle_pad: [0.0, 1.0, 2.4, 0.6],
                    color,
                    ..OverlayQuad::default()
                },
            );
        }
    }
}

fn pack_overlay_quads(
    width: u32,
    height: u32,
    snapshot: &RenderSnapshot<'_>,
    crosshair_override: Option<CrosshairBuilderConfig>,
    hitmarker: Option<HitmarkerState>,
    shot_vision: Option<ShotVisionOverlay>,
    custom_reticle_dims: Option<(f32, f32)>,
) -> (OverlayUniforms, u32) {
    let (rw, rh) = custom_reticle_dims.unwrap_or((0.0, 0.0));
    let mut uniforms = OverlayUniforms {
        viewport_size: [width.max(1) as f32, height.max(1) as f32, rw, rh],
        ..OverlayUniforms::default()
    };
    let mut count = 0_usize;

    let sanitize_nonneg = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
    let cx = width as f32 * 0.5;
    let cy = height as f32 * 0.5;
    let ch = crosshair_override.unwrap_or_else(|| CrosshairBuilderConfig::from(snapshot.crosshair));
    let base_gap = sanitize_nonneg(ch.center_gap_px);

    if snapshot.show_crosshair {
        let geom = build_crosshair_geometry(ch, cx, cy, 1.0);
        for q in geom.quads {
            push_overlay_quad(
                &mut uniforms,
                &mut count,
                OverlayQuad {
                    center_half: [q.cx, q.cy, q.half_w, q.half_h],
                    angle_pad: [0.0; 4],
                    extra: [0.0; 4],
                    color: q.color,
                },
            );
        }

        if let Some(circle) = geom.circle {
            let pad = circle.half_thick
                + if circle.outline_opacity > 0.001 {
                    circle.outline_thickness + 1.5
                } else {
                    1.5
                };
            let extent = circle.radius + pad;
            push_overlay_quad(
                &mut uniforms,
                &mut count,
                OverlayQuad {
                    center_half: [circle.cx, circle.cy, extent, extent],
                    angle_pad: [
                        circle.outline_opacity,
                        2.0,
                        circle.radius,
                        circle.half_thick,
                    ],
                    extra: [circle.outline_thickness, 0.0, 0.0, 0.0],
                    color: circle.color,
                },
            );
        }

        if let Some(dot) = geom.dot {
            if dot.outline_opacity <= 0.001 && dot.radius <= 1.05 {
                push_overlay_quad(
                    &mut uniforms,
                    &mut count,
                    OverlayQuad {
                        center_half: [dot.cx, dot.cy, dot.radius, dot.radius],
                        angle_pad: [0.0; 4],
                        extra: [0.0; 4],
                        color: dot.color,
                    },
                );
            } else {
                let extent = dot.radius
                    + if dot.outline_opacity > 0.001 {
                        dot.outline_thickness + 1.5
                    } else {
                        1.5
                    };
                push_overlay_quad(
                    &mut uniforms,
                    &mut count,
                    OverlayQuad {
                        center_half: [dot.cx, dot.cy, extent, extent],
                        angle_pad: [0.0, 1.0, dot.radius, dot.outline_opacity],
                        extra: [dot.outline_thickness, 0.0, 0.0, 0.0],
                        color: dot.color,
                    },
                );
            }
        }
    }

    if let Some(sv) = shot_vision {
        push_shot_vision_quads(&mut uniforms, &mut count, width, height, sv);
    }

    let hm = hitmarker.unwrap_or(HitmarkerState {
        alpha: snapshot.hitmarker_alpha,
        color: [1.0, 1.0, 1.0, 1.0],
        scale: 1.0,
    });
    let hm_alpha = if hm.alpha.is_finite() {
        hm.alpha.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if hm_alpha > 0.001 {
        let hm_scale = if hm.scale.is_finite() {
            hm.scale.clamp(0.25, 4.0)
        } else {
            1.0
        };
        let tick_dist = (base_gap + 7.0) * hm_scale;
        let half_len = 5.0 * hm_scale;
        let half_thick = 1.25 * hm_scale;
        let color = [
            if hm.color[0].is_finite() {
                hm.color[0].clamp(0.0, 1.0)
            } else {
                1.0
            },
            if hm.color[1].is_finite() {
                hm.color[1].clamp(0.0, 1.0)
            } else {
                1.0
            },
            if hm.color[2].is_finite() {
                hm.color[2].clamp(0.0, 1.0)
            } else {
                1.0
            },
            if hm.color[3].is_finite() {
                hm.color[3].clamp(0.0, 1.0) * hm_alpha
            } else {
                hm_alpha
            },
        ];
        for k in 0..4 {
            let angle = FRAC_PI_4 + (k as f32) * FRAC_PI_2;
            let dx = angle.cos() * tick_dist;
            let dy = angle.sin() * tick_dist;
            push_overlay_quad(
                &mut uniforms,
                &mut count,
                OverlayQuad {
                    center_half: [cx + dx, cy + dy, half_len, half_thick],
                    angle_pad: [angle, 0.0, 0.0, 0.0],
                    extra: [0.0; 4],
                    color,
                },
            );
        }
    }

    (uniforms, count as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::CrosshairStyle;
    use aim_core::camera::Camera;
    use aim_core::hit::Collider;
    use aim_core::scenario::{HIT_FLASH_DURATION_SECS, TargetState};
    use glam::DVec3;

    /// CPU-only: every shader that declares `FrameUniforms` parses, validates, and has the
    /// same fields in the same order and the same byte size as the Rust struct.
    #[test]
    fn frame_uniforms_match_every_wgsl_declaration() {
        use wgpu::naga;
        const FIELDS: [&str; 12] = [
            "view_proj",
            "camera_pos",
            "light_dir",
            "arena_floor_tint",
            "arena_wall_tint",
            "arena_sky_tint",
            "hit_target_color",
            "target_material",
            "map_floor",
            "map_wall",
            "map_grid",
            "map_sky",
        ];
        let shaders = [
            ("arena", include_str!("shaders/arena.wgsl")),
            ("healthbar", include_str!("shaders/healthbar.wgsl")),
            ("particle", include_str!("shaders/particle.wgsl")),
            ("target", include_str!("shaders/target.wgsl")),
        ];
        for (name, src) in shaders {
            let module = naga::front::wgsl::parse_str(src)
                .unwrap_or_else(|e| panic!("{name}.wgsl: {}", e.emit_to_string(src)));
            naga::valid::Validator::new(
                naga::valid::ValidationFlags::all(),
                naga::valid::Capabilities::all(),
            )
            .validate(&module)
            .unwrap_or_else(|e| panic!("{name}.wgsl invalid: {e:?}"));
            let (members, span) = module
                .types
                .iter()
                .find_map(|(_, ty)| match (&ty.name, &ty.inner) {
                    (Some(n), naga::TypeInner::Struct { members, span })
                        if n == "FrameUniforms" =>
                    {
                        Some((members.clone(), *span))
                    }
                    _ => None,
                })
                .unwrap_or_else(|| panic!("{name}.wgsl has no FrameUniforms"));
            let names: Vec<_> = members
                .iter()
                .map(|m| m.name.as_deref().unwrap_or(""))
                .collect();
            assert_eq!(names, FIELDS, "{name}.wgsl field order");
            assert_eq!(
                span as usize,
                std::mem::size_of::<FrameUniforms>(),
                "{name}.wgsl size"
            );
        }
    }

    fn pixel_at(rgba: &[u8], width: u32, x: u32, y: u32) -> [u8; 4] {
        let idx = ((y * width + x) * 4) as usize;
        [rgba[idx], rgba[idx + 1], rgba[idx + 2], rgba[idx + 3]]
    }

    fn luma(px: [u8; 4]) -> u32 {
        (px[0] as u32 * 299 + px[1] as u32 * 587 + px[2] as u32 * 114) / 1000
    }

    #[test]
    fn offscreen_renders_arena_and_crosshair_dx12_and_warp() {
        let width = 320;
        let height = 240;
        let cam = Camera::default();
        let view_proj = cam.view_proj_f32(width as f32 / height as f32);

        let snapshot = RenderSnapshot {
            view_proj,
            targets: &[],
            crosshair: CrosshairStyle {
                size_px: 8.0,
                thickness_px: 2.0,
                gap_px: 4.0,
                dot: false,
                color: [0.0, 1.0, 0.0, 1.0],
            },
            hitmarker_alpha: 0.0,
            show_crosshair: true,
        };

        for force_warp in [false, true] {
            let rgba = Renderer::render_offscreen_test(width, height, &snapshot, force_warp)
                .expect("offscreen render should succeed");
            assert_eq!(rgba.len(), (width * height * 4) as usize);

            // Arena should not be a flat uniform fill (wall vs floor grid contrast)
            let floor_px_a = pixel_at(&rgba, width, 160, 215);
            let floor_px_b = pixel_at(&rgba, width, 130, 215);
            let wall_px = pixel_at(&rgba, width, 50, 100);
            assert_ne!(
                floor_px_a, wall_px,
                "floor and target wall should have distinct colors (warp={force_warp})"
            );
            assert!(
                floor_px_a[3] == 255 && floor_px_b[3] == 255,
                "alpha channel should be opaque"
            );

            // Crosshair arm pixels (gap=4, size=8 -> arms span [164..172] and [148..156] in X)
            let right_arm = pixel_at(&rgba, width, 167, 120);
            let left_arm = pixel_at(&rgba, width, 153, 120);
            let top_arm = pixel_at(&rgba, width, 160, 113);
            let bottom_arm = pixel_at(&rgba, width, 160, 127);
            for arm in [right_arm, left_arm, top_arm, bottom_arm] {
                assert!(
                    arm[1] > 230 && arm[0] < 30 && arm[2] < 30,
                    "expected green crosshair arm, got {arm:?} (warp={force_warp})"
                );
            }

            // Center pixel must remain background (gap, dot=false)
            let center = pixel_at(&rgba, width, 160, 120);
            assert!(
                center[1] < 120,
                "center gap should not have green crosshair dot, got {center:?}"
            );
        }

        // Crosshair with dot=true must light up exact center pixel
        let mut snap_dot = snapshot;
        snap_dot.crosshair.dot = true;
        let rgba_dot = Renderer::render_offscreen_test(width, height, &snap_dot, false)
            .expect("dot crosshair render should succeed");
        let center_dot = pixel_at(&rgba_dot, width, 160, 120);
        assert!(
            center_dot[1] > 230 && center_dot[0] < 30 && center_dot[2] < 30,
            "expected green center dot, got {center_dot:?}"
        );
    }

    #[test]
    fn offscreen_renders_sphere_target_depth_and_hit_flash() {
        let width = 320;
        let height = 240;
        let cam = Camera::default();
        let view_proj = cam.view_proj_f32(width as f32 / height as f32);

        let target_normal = TargetRenderInstance {
            center_radius: [0.0, 1.6, -10.0, 0.6],
            color_flash: [0.95, 0.18, 0.18, 0.0],
        };
        let snap_normal = RenderSnapshot {
            view_proj,
            targets: &[target_normal],
            crosshair: CrosshairStyle::default(),
            hitmarker_alpha: 0.0,
            show_crosshair: false,
        };

        let rgba_normal = Renderer::render_offscreen_test(width, height, &snap_normal, false)
            .expect("normal target render should succeed");
        let center_normal = pixel_at(&rgba_normal, width, 160, 120);
        assert!(
            center_normal[0] > 170 && center_normal[0] > center_normal[1] + 60,
            "expected red-shaded sphere at center, got {center_normal:?}"
        );

        // Hit-flash should brighten center significantly toward warm white
        let target_flash = TargetRenderInstance {
            center_radius: [0.0, 1.6, -10.0, 0.6],
            color_flash: [0.95, 0.18, 0.18, 1.0],
        };
        let snap_flash = RenderSnapshot {
            view_proj,
            targets: &[target_flash],
            crosshair: CrosshairStyle::default(),
            hitmarker_alpha: 0.0,
            show_crosshair: false,
        };
        let rgba_flash = Renderer::render_offscreen_test(width, height, &snap_flash, false)
            .expect("flash target render should succeed");
        let center_flash = pixel_at(&rgba_flash, width, 160, 120);
        assert!(
            luma(center_flash) > luma(center_normal) + 60
                && center_flash[1] > center_normal[1] + 80
                && center_flash[2] > center_normal[2] + 80,
            "hit_flash should noticeably brighten center: normal={center_normal:?}, flash={center_flash:?}"
        );

        // Depth occlusion: closer blue sphere at Z=-6.0 must occlude farther red sphere at Z=-10.0
        // regardless of draw order!
        let far_red = TargetRenderInstance {
            center_radius: [0.0, 1.6, -10.0, 0.6],
            color_flash: [0.95, 0.18, 0.18, 0.0],
        };
        let near_blue = TargetRenderInstance {
            center_radius: [0.0, 1.6, -6.0, 0.6],
            color_flash: [0.15, 0.45, 0.96, 0.0],
        };
        let snap_depth = RenderSnapshot {
            view_proj,
            targets: &[near_blue, far_red], // near drawn BEFORE far to prove Z-buffer rejects far!
            crosshair: CrosshairStyle::default(),
            hitmarker_alpha: 0.0,
            show_crosshair: false,
        };
        let rgba_depth = Renderer::render_offscreen_test(width, height, &snap_depth, false)
            .expect("depth occlusion render should succeed");
        let center_depth = pixel_at(&rgba_depth, width, 160, 120);
        assert!(
            center_depth[2] > 160 && center_depth[2] > center_depth[0] + 60,
            "near blue sphere must occlude far red sphere even when submitted first: {center_depth:?}"
        );
    }

    #[test]
    fn offscreen_renders_hitmarker_ticks() {
        let width = 320;
        let height = 240;
        let cam = Camera::default();
        let view_proj = cam.view_proj_f32(width as f32 / height as f32);

        let snap_off = RenderSnapshot {
            view_proj,
            targets: &[],
            crosshair: CrosshairStyle::default(),
            hitmarker_alpha: 0.0,
            show_crosshair: false,
        };
        let snap_on = RenderSnapshot {
            view_proj,
            targets: &[],
            crosshair: CrosshairStyle::default(),
            hitmarker_alpha: 1.0,
            show_crosshair: false,
        };

        let rgba_off = Renderer::render_offscreen_test(width, height, &snap_off, false).unwrap();
        let rgba_on = Renderer::render_offscreen_test(width, height, &snap_on, false).unwrap();

        // Diagonal +/-45 deg tick centers at ~(160 +/- 7, 120 +/- 7)
        for (x, y) in [(167, 127), (153, 127), (153, 113), (167, 113)] {
            let off_px = pixel_at(&rgba_off, width, x, y);
            let on_px = pixel_at(&rgba_on, width, x, y);
            assert!(
                on_px[0] > 230 && on_px[1] > 230 && on_px[2] > 230,
                "hitmarker tick at ({x},{y}) should be bright white, got {on_px:?}"
            );
            assert!(luma(on_px) > luma(off_px) + 150);
        }
    }

    #[test]
    fn offscreen_handles_zero_over_256_targets_and_invalid_dimensions() {
        let cam = Camera::default();
        let view_proj = cam.view_proj_f32(4.0 / 3.0);

        let many: Vec<TargetRenderInstance> = (0..300)
            .map(|i| TargetRenderInstance {
                center_radius: [(i % 10) as f32 - 4.5, 1.6, -10.0, 0.25],
                color_flash: [0.9, 0.2, 0.2, 0.0],
            })
            .collect();

        let snap_zero = RenderSnapshot {
            view_proj,
            targets: &[],
            crosshair: CrosshairStyle::default(),
            hitmarker_alpha: 0.0,
            show_crosshair: false,
        };
        let rgba_zero = Renderer::render_offscreen_test(160, 120, &snap_zero, false)
            .expect("0 targets should render cleanly");
        assert_eq!(rgba_zero.len(), 160 * 120 * 4);

        let snap_many = RenderSnapshot {
            view_proj,
            targets: &many,
            crosshair: CrosshairStyle::default(),
            hitmarker_alpha: 0.0,
            show_crosshair: true,
        };
        let rgba = Renderer::render_offscreen_test(160, 120, &snap_many, true)
            .expect("clamped >256 targets should render cleanly");
        assert_eq!(rgba.len(), 160 * 120 * 4);

        assert!(matches!(
            Renderer::render_offscreen_test(0, 120, &snap_many, true),
            Err(RenderError::InvalidDimensions {
                width: 0,
                height: 120
            })
        ));
        assert!(matches!(
            Renderer::render_offscreen_test(160, 0, &snap_many, true),
            Err(RenderError::InvalidDimensions {
                width: 160,
                height: 0
            })
        ));

        let ts = TargetState {
            id: 7,
            collider: Collider::Sphere {
                center: DVec3::new(1.0, 2.0, -10.0),
                radius: 0.35,
            },
            is_anchor: true,
            hit_flash_secs: HIT_FLASH_DURATION_SECS * 0.5,
            ..TargetState::default()
        };
        let inst = TargetRenderInstance::from_target_state(&ts).unwrap();
        assert_eq!(inst.center_radius, [1.0, 2.0, -10.0, 0.35]);
        assert!((inst.color_flash[3] - 0.5).abs() < 1e-5);

        let ts_aabb = TargetState {
            id: 8,
            collider: Collider::Aabb {
                min: DVec3::ZERO,
                max: DVec3::ONE,
            },
            is_anchor: false,
            hit_flash_secs: 0.0,
            ..TargetState::default()
        };
        assert!(TargetRenderInstance::from_target_state(&ts_aabb).is_none());
    }

    #[test]
    fn headless_adapter_selects_hardware_dx12_and_warp() {
        let hw = pollster::block_on(request_headless_adapter(false))
            .expect("hardware adapter should be available");
        let hw_info = hw.get_info();
        assert_eq!(hw_info.backend, wgpu::Backend::Dx12);
        assert!(matches!(
            hw_info.device_type,
            wgpu::DeviceType::DiscreteGpu | wgpu::DeviceType::IntegratedGpu
        ));

        let warp = pollster::block_on(request_headless_adapter(true))
            .expect("WARP fallback adapter should be available");
        let warp_info = warp.get_info();
        assert_eq!(warp_info.backend, wgpu::Backend::Dx12);
        assert_eq!(warp_info.device_type, wgpu::DeviceType::Cpu);
    }

    #[test]
    fn scene_core_zero_cpu_mesh_mirrors_and_zero_readback_buffers() {
        assert!(
            std::mem::size_of::<SceneCore>() < 4096,
            "SceneCore unexpectedly large: {}",
            std::mem::size_of::<SceneCore>()
        );

        for force_warp in [false, true] {
            let adapter = pollster::block_on(request_headless_adapter(force_warp))
                .expect("adapter should be available");
            let (device, queue) =
                pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                    label: Some("m2_5_audit_device"),
                    ..Default::default()
                }))
                .expect("device should open");

            let mut core = SceneCore::new(&device, OFFSCREEN_FORMAT);
            let test_brush = [aim_core::formats::BrushMesh {
                vertices: vec![[0.0, 0.0, -5.0], [1.0, 0.0, -5.0], [0.0, 1.0, -5.0]],
                normals: vec![[0.0, 0.0, 1.0]; 3],
                indices: vec![0, 1, 2],
            }];
            core.set_world_brushes(&device, &queue, &test_brush);
            let usages = core.all_buffer_usages();
            assert!(usages.iter().any(|(name, _)| *name == "brush_vb"));
            assert!(usages.iter().any(|(name, _)| *name == "brush_ib"));
            for (name, usage) in usages {
                assert!(
                    !usage.intersects(wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::MAP_WRITE),
                    "SceneCore buffer {name} must never carry MAP_READ or MAP_WRITE (warp={force_warp})"
                );
            }

            let rt_bytes = render_target_bytes(320, 240, OFFSCREEN_FORMAT);
            let stats = core.vram_stats(rt_bytes);
            assert!(stats.static_geometry_bytes > 0);
            assert!(stats.target_buffers_bytes > 0);
            assert!(stats.particle_buffers_bytes > 0);
            assert!(stats.uniform_bytes > 0);
            assert_eq!(stats.render_target_bytes, rt_bytes);
            assert_eq!(
                stats.total_bytes,
                stats.static_geometry_bytes
                    + stats.target_buffers_bytes
                    + stats.particle_buffers_bytes
                    + stats.uniform_bytes
                    + stats.render_target_bytes
            );
        }
    }

    #[test]
    fn offscreen_compute_targets_and_vram_telemetry_dx12_and_warp() {
        let width = 320;
        let height = 240;
        let cam = Camera::default();
        let view_proj = cam.view_proj_f32(width as f32 / height as f32);

        let target_normal = TargetRenderInstance {
            center_radius: [0.0, 1.6, -10.0, 0.55],
            color_flash: [0.95, 0.2, 0.2, 0.0],
        };
        let target_flash = TargetRenderInstance {
            center_radius: [0.0, 1.6, -10.0, 0.55],
            color_flash: [0.95, 0.2, 0.2, 1.0],
        };

        let snap_normal = RenderSnapshot {
            view_proj,
            targets: &[target_normal],
            crosshair: CrosshairStyle::default(),
            hitmarker_alpha: 0.0,
            show_crosshair: false,
        };
        let snap_flash = RenderSnapshot {
            view_proj,
            targets: &[target_flash],
            crosshair: CrosshairStyle::default(),
            hitmarker_alpha: 0.0,
            show_crosshair: false,
        };

        let steps = [
            OffscreenEffectStep {
                snapshot: snap_normal,
                effects: FrameEffects {
                    dt_secs: 0.016,
                    ..Default::default()
                },
            },
            OffscreenEffectStep {
                snapshot: snap_flash,
                effects: FrameEffects {
                    dt_secs: 0.016,
                    ..Default::default()
                },
            },
        ];

        for force_warp in [false, true] {
            let report =
                Renderer::render_offscreen_test_with_effects(width, height, &steps, force_warp)
                    .expect("compute target offscreen test should succeed");
            assert_eq!(report.frames.len(), 2);
            let px_normal = pixel_at(&report.frames[0], width, 160, 120);
            let px_flash = pixel_at(&report.frames[1], width, 160, 120);
            assert!(
                px_normal[0] > 160 && px_normal[0] > px_normal[1] + 50,
                "expected red sphere from cs_targets, got {px_normal:?} (warp={force_warp})"
            );
            assert!(
                luma(px_flash) > luma(px_normal) + 60,
                "expected cs_targets hit-flash boost: normal={px_normal:?}, flash={px_flash:?}"
            );
            assert!(report.vram_stats.total_bytes > 0);
            assert!(report.vram_stats.static_geometry_bytes > 0);
            assert!(report.vram_stats.target_buffers_bytes > 0);
            assert!(report.vram_stats.particle_buffers_bytes > 0);
            #[cfg(windows)]
            {
                assert!(report.process_memory.working_set_bytes > 0);
                assert!(report.process_memory.private_bytes > 0);
            }
        }
    }

    #[test]
    fn offscreen_compute_particles_and_tracers_lifecycle_dx12_and_warp() {
        let width = 320;
        let height = 240;
        let cam = Camera::default();
        let view_proj = cam.view_proj_f32(width as f32 / height as f32);

        let snap_empty = RenderSnapshot {
            view_proj,
            targets: &[],
            crosshair: CrosshairStyle::default(),
            hitmarker_alpha: 0.0,
            show_crosshair: false,
        };

        let hit_impulse = [HitEffectEvent::hit(
            Vec3::new(0.0, 1.6, -10.0),
            Vec3::Z,
            [1.0, 0.92, 0.35, 1.0],
        )];
        let miss_impulse = [HitEffectEvent::miss(
            Vec3::new(0.0, 1.5, -1.0),
            Vec3::new(0.0, 0.01, -1.0),
            10.0,
            [0.35, 0.9, 1.0, 1.0],
        )];

        let steps = [
            // Frame 0: clean baseline
            OffscreenEffectStep {
                snapshot: snap_empty,
                effects: FrameEffects {
                    dt_secs: 0.016,
                    ..Default::default()
                },
            },
            // Frame 1: spawn bright hit sparks at center
            OffscreenEffectStep {
                snapshot: snap_empty,
                effects: FrameEffects {
                    dt_secs: 0.016,
                    impulses: &hit_impulse,
                    ..Default::default()
                },
            },
            // Frame 2: spawn miss tracer + sparks
            OffscreenEffectStep {
                snapshot: snap_empty,
                effects: FrameEffects {
                    dt_secs: 0.016,
                    impulses: &miss_impulse,
                    ..Default::default()
                },
            },
            // Frames 3..6: step past max particle lifetime so GPU compute expires all particles
            OffscreenEffectStep {
                snapshot: snap_empty,
                effects: FrameEffects {
                    dt_secs: 0.25,
                    ..Default::default()
                },
            },
            OffscreenEffectStep {
                snapshot: snap_empty,
                effects: FrameEffects {
                    dt_secs: 0.25,
                    ..Default::default()
                },
            },
            OffscreenEffectStep {
                snapshot: snap_empty,
                effects: FrameEffects {
                    dt_secs: 0.25,
                    ..Default::default()
                },
            },
        ];

        fn roi_max_luma(rgba: &[u8], width: u32) -> u32 {
            let mut best = 0;
            for y in 104..=136 {
                for x in 144..=176 {
                    best = best.max(luma(pixel_at(rgba, width, x, y)));
                }
            }
            best
        }

        for force_warp in [false, true] {
            let report =
                Renderer::render_offscreen_test_with_effects(width, height, &steps, force_warp)
                    .expect("particle lifecycle offscreen test should succeed");
            assert_eq!(report.frames.len(), 6);

            let base_max = roi_max_luma(&report.frames[0], width);
            let hit_max = roi_max_luma(&report.frames[1], width);
            let miss_max = roi_max_luma(&report.frames[2], width);
            let expired_max = roi_max_luma(&report.frames[5], width);

            assert!(
                hit_max > base_max + 80,
                "hit sparks should light up center ROI: base={base_max}, hit={hit_max} (warp={force_warp})"
            );
            assert!(
                miss_max > base_max + 50,
                "miss tracer/sparks should light up center ROI: base={base_max}, miss={miss_max} (warp={force_warp})"
            );
            assert_eq!(
                report.frames[5], report.frames[0],
                "expired particles (max_luma={expired_max}) should return framebuffer to exact baseline (warp={force_warp})"
            );
        }
    }

    #[test]
    fn offscreen_humanoid_mesh_render_dx12_and_warp() {
        let width = 320;
        let height = 240;
        let cam = Camera::default();
        let view_proj = cam.view_proj_f32(width as f32 / height as f32);

        let project_px = |world: Vec3| -> (u32, u32) {
            let clip = view_proj * world.extend(1.0);
            let ndc = clip.truncate() / clip.w;
            let px = ((ndc.x * 0.5 + 0.5) * width as f32).round() as u32;
            let py = ((1.0 - (ndc.y * 0.5 + 0.5)) * height as f32).round() as u32;
            (px, py)
        };

        let humanoid_target = TargetRenderInstance {
            center_radius: [0.0, 1.6, -8.0, 1.0],
            color_flash: [0.22, 0.78, 0.96, 0.0],
        };
        let snap = RenderSnapshot {
            view_proj,
            targets: &[humanoid_target],
            crosshair: CrosshairStyle::default(),
            hitmarker_alpha: 0.0,
            show_crosshair: false,
        };
        let kinds = [TargetMeshKind::Humanoid];
        let yaws = [0.25_f32];
        let step = OffscreenEffectStep {
            snapshot: snap,
            effects: FrameEffects {
                dt_secs: 0.016,
                target_kinds: &kinds,
                target_yaws_rad: &yaws,
                impulses: &[],
                ..Default::default()
            },
        };

        let (torso_x, torso_y) = project_px(Vec3::new(0.0, 1.4, -8.0));
        let (head_x, head_y) = project_px(Vec3::new(0.0, 2.36, -8.0));
        let (shoulder_gap_x, shoulder_gap_y) = project_px(Vec3::new(0.65, 2.36, -8.0));

        for force_warp in [false, true] {
            let report =
                Renderer::render_offscreen_test_with_effects(width, height, &[step], force_warp)
                    .expect("humanoid offscreen render should succeed");
            let torso_px = pixel_at(&report.frames[0], width, torso_x, torso_y);
            let head_px = pixel_at(&report.frames[0], width, head_x, head_y);
            let bg_px = pixel_at(&report.frames[0], width, shoulder_gap_x, shoulder_gap_y);

            assert!(
                torso_px[2] > 160 && torso_px[2] > torso_px[0] + 60,
                "expected cyan humanoid torso at ({torso_x},{torso_y}), got {torso_px:?} (warp={force_warp})"
            );
            assert!(
                head_px[2] > 160 && head_px[2] > head_px[0] + 60,
                "expected cyan humanoid head at ({head_x},{head_y}), got {head_px:?} (warp={force_warp})"
            );
            assert!(
                bg_px[2] < 100,
                "expected dark wall beside humanoid head at ({shoulder_gap_x},{shoulder_gap_y}), got {bg_px:?} (warp={force_warp})"
            );
        }
    }

    #[test]
    fn offscreen_crosshair_builder_and_arena_cosmetics_dx12_and_warp() {
        let width = 320;
        let height = 240;
        let cam = Camera::default();
        let view_proj = cam.view_proj_f32(width as f32 / height as f32);

        let snap = RenderSnapshot {
            view_proj,
            targets: &[],
            crosshair: CrosshairStyle::default(),
            hitmarker_alpha: 0.0,
            show_crosshair: true,
        };
        let ch_builder = CrosshairBuilderConfig {
            dot: true,
            dot_size_px: 6.0,
            inner_enabled: false,
            length_px: 0.0,
            thickness_px: 2.0,
            center_gap_px: 4.0,
            circle_enabled: true,
            circle_radius_px: 14.0,
            circle_thickness_px: 2.0,
            outline_enabled: true,
            outline_opacity: 0.85,
            color: [0.1, 0.95, 1.0, 1.0],
            ..CrosshairBuilderConfig::default()
        };
        let tinted_cosmetics = ArenaTargetCosmetics {
            floor_tint: [0.3, 1.8, 0.3, 2.0],
            ..ArenaTargetCosmetics::default()
        };

        let steps = [
            OffscreenEffectStep {
                snapshot: snap,
                effects: FrameEffects {
                    dt_secs: 0.016,
                    crosshair_override: Some(ch_builder),
                    ..Default::default()
                },
            },
            OffscreenEffectStep {
                snapshot: snap,
                effects: FrameEffects {
                    dt_secs: 0.016,
                    crosshair_override: Some(ch_builder),
                    cosmetics_override: Some(tinted_cosmetics),
                    ..Default::default()
                },
            },
        ];

        for force_warp in [false, true] {
            let report =
                Renderer::render_offscreen_test_with_effects(width, height, &steps, force_warp)
                    .expect("crosshair builder + cosmetics offscreen test should succeed");
            // Center dot (cyan)
            let center = pixel_at(&report.frames[0], width, 160, 120);
            assert!(
                center[1] > 180 && center[2] > 200 && center[0] < 80,
                "expected cyan center dot, got {center:?} (warp={force_warp})"
            );
            // Circle ring at radius 14px -> (174, 120)
            let ring = pixel_at(&report.frames[0], width, 174, 120);
            assert!(
                ring[1] > 150 && ring[2] > 170,
                "expected cyan circle ring at +14px, got {ring:?} (warp={force_warp})"
            );
            // Green-tinted floor should raise green relative to blue vs default floor
            let floor_def = pixel_at(&report.frames[0], width, 160, 220);
            let floor_tint = pixel_at(&report.frames[1], width, 160, 220);
            assert!(
                floor_tint[1] > floor_def[1] + 15,
                "expected green floor tint boost: def={floor_def:?}, tint={floor_tint:?}"
            );
        }
    }

    #[test]
    fn offscreen_head_flash_healthbar_postfx_and_nan_yaw_sanitization() {
        let width = 320;
        let height = 240;
        let cam = Camera::default();
        let view_proj = cam.view_proj_f32(width as f32 / height as f32);

        let project_px = |world: Vec3| -> (u32, u32) {
            let clip = view_proj * world.extend(1.0);
            let ndc = clip.truncate() / clip.w;
            let px = ((ndc.x * 0.5 + 0.5) * width as f32).round() as u32;
            let py = ((1.0 - (ndc.y * 0.5 + 0.5)) * height as f32).round() as u32;
            (px, py)
        };

        let humanoid_target = TargetRenderInstance {
            center_radius: [0.0, 1.6, -8.0, 1.0],
            color_flash: [0.95, 0.24, 0.22, 0.0],
        };
        let snap = RenderSnapshot {
            view_proj,
            targets: &[humanoid_target],
            crosshair: CrosshairStyle::default(),
            hitmarker_alpha: 0.0,
            show_crosshair: false,
        };
        let kinds = [TargetMeshKind::Humanoid];
        let nan_yaws = [f32::NAN];
        let head_flash_off = [0.0_f32];
        let head_flash_on = [1.0_f32];
        let health_half = [0.5_f32];

        let steps = [
            // 0: Normal head, NaN yaw sanitized, healthbar at 50%
            OffscreenEffectStep {
                snapshot: snap,
                effects: FrameEffects {
                    dt_secs: 0.016,
                    target_kinds: &kinds,
                    target_yaws_rad: &nan_yaws,
                    target_head_flashes: &head_flash_off,
                    target_health_ratios: &health_half,
                    post_processing_fx: Some(false),
                    ..Default::default()
                },
            },
            // 1: Head flash = 1.0 (head brightens independently of torso) + post_fx ON
            OffscreenEffectStep {
                snapshot: snap,
                effects: FrameEffects {
                    dt_secs: 0.016,
                    target_kinds: &kinds,
                    target_yaws_rad: &[0.0],
                    target_head_flashes: &head_flash_on,
                    target_health_ratios: &health_half,
                    post_processing_fx: Some(true),
                    ..Default::default()
                },
            },
        ];

        let (torso_x, torso_y) = project_px(Vec3::new(0.0, 1.4, -8.0));
        let (head_x, head_y) = project_px(Vec3::new(0.0, 2.36, -8.0));
        let (hb_x, hb_y) = project_px(Vec3::new(0.0, 2.95, -8.0));

        for force_warp in [false, true] {
            let report =
                Renderer::render_offscreen_test_with_effects(width, height, &steps, force_warp)
                    .expect("head flash + healthbar + postfx test should succeed");
            // NaN yaw sanitized -> torso still renders red
            let torso0 = pixel_at(&report.frames[0], width, torso_x, torso_y);
            assert!(
                torso0[0] > 160 && torso0[0] > torso0[2] + 40,
                "expected red humanoid torso with NaN yaw sanitized, got {torso0:?}"
            );
            // Head flash brightens head significantly
            let head0 = pixel_at(&report.frames[0], width, head_x, head_y);
            let head1 = pixel_at(&report.frames[1], width, head_x, head_y);
            assert!(
                luma(head1) > luma(head0) + 50,
                "expected head flash boost: head0={head0:?}, head1={head1:?}"
            );
            // Healthbar pixel above head is rendered (brighter than dark ceiling)
            let mut max_hb_luma = 0_u32;
            for py in hb_y.saturating_sub(3)..=(hb_y + 3).min(height - 1) {
                for px in hb_x.saturating_sub(3)..=(hb_x + 3).min(width - 1) {
                    max_hb_luma = max_hb_luma.max(luma(pixel_at(&report.frames[0], width, px, py)));
                }
            }
            let hb_px = pixel_at(&report.frames[0], width, hb_x, hb_y);
            assert!(
                max_hb_luma > 70,
                "expected visible healthbar above humanoid at ({hb_x},{hb_y}), got {hb_px:?} (max_luma={max_hb_luma})"
            );
        }
    }

    #[test]
    fn offscreen_dynamic_arena_bounds_and_deep_targets_dx12_and_warp() {
        let width = 320;
        let height = 240;
        let cam = Camera::default();
        let view_proj = cam.view_proj_f32(width as f32 / height as f32);

        let target_26 = [TargetRenderInstance {
            center_radius: [0.0, 1.6, -26.0, 0.9],
            color_flash: [0.95, 0.20, 0.20, 0.0],
        }];
        let target_32 = [TargetRenderInstance {
            center_radius: [0.0, 1.6, -32.0, 1.0],
            color_flash: [0.20, 0.85, 0.35, 0.0],
        }];

        let snap_26 = RenderSnapshot {
            view_proj,
            targets: &target_26,
            crosshair: CrosshairStyle::default(),
            hitmarker_alpha: 0.0,
            show_crosshair: false,
        };
        let snap_32 = RenderSnapshot {
            view_proj,
            targets: &target_32,
            crosshair: CrosshairStyle::default(),
            hitmarker_alpha: 0.0,
            show_crosshair: false,
        };

        let deep_bounds = ([-14.0, 0.0, -36.0], [14.0, 10.0, 6.0]);
        let invalid_bounds = ([-14.0, 0.0, -10.0], [14.0, 0.5, 6.0]);

        let steps = [
            // Frame 0: default [-8,0,-13]->[8,7,6] occludes z=-26 target behind target wall at z=-13
            OffscreenEffectStep {
                snapshot: snap_26,
                effects: FrameEffects {
                    dt_secs: 0.016,
                    ..Default::default()
                },
            },
            // Frame 1: deep bounds [-14,0,-36]->[14,10,6] reveal target at z=-26.0
            OffscreenEffectStep {
                snapshot: snap_26,
                effects: FrameEffects {
                    dt_secs: 0.016,
                    arena_bounds: Some(deep_bounds),
                    ..Default::default()
                },
            },
            // Frame 2: unchanged deep bounds + invalid bounds check ignored + target at z=-32.0
            OffscreenEffectStep {
                snapshot: snap_32,
                effects: FrameEffects {
                    dt_secs: 0.016,
                    arena_bounds: Some(invalid_bounds),
                    ..Default::default()
                },
            },
        ];

        for force_warp in [false, true] {
            let report =
                Renderer::render_offscreen_test_with_effects(width, height, &steps, force_warp)
                    .expect("dynamic arena bounds offscreen render should succeed");
            assert_eq!(report.frames.len(), 3);

            let occluded_px = pixel_at(&report.frames[0], width, 160, 120);
            let deep_26_px = pixel_at(&report.frames[1], width, 160, 120);
            let deep_32_px = pixel_at(&report.frames[2], width, 160, 120);

            assert!(
                occluded_px[0] < 100,
                "default -13m wall should occlude z=-26 target, got {occluded_px:?} (warp={force_warp})"
            );
            assert!(
                deep_26_px[0] > 160 && deep_26_px[0] > deep_26_px[1] + 50,
                "deep bounds should reveal red target at z=-26.0, got {deep_26_px:?} (warp={force_warp})"
            );
            assert!(
                deep_32_px[1] > 140 && deep_32_px[1] > deep_32_px[0] + 40,
                "deep bounds should reveal green target at z=-32.0, got {deep_32_px:?} (warp={force_warp})"
            );
        }
    }

    #[test]
    fn offscreen_pill_mesh_render_matches_capsule_bounds_dx12_and_warp() {
        let width = 320;
        let height = 240;
        let cam = Camera::default();
        let view_proj = cam.view_proj_f32(width as f32 / height as f32);

        let project_px = |world: Vec3| -> (u32, u32) {
            let clip = view_proj * world.extend(1.0);
            let ndc = clip.truncate() / clip.w;
            let px = ((ndc.x * 0.5 + 0.5) * width as f32).round() as u32;
            let py = ((1.0 - (ndc.y * 0.5 + 0.5)) * height as f32).round() as u32;
            (px, py)
        };

        // Pill: center=(0, 1.6, -8), radius=0.35, height=2.10 => half_len = 0.5*(2.10 - 0.70) = 0.70
        let ts = TargetState {
            id: 11,
            collider: Collider::Capsule {
                a: DVec3::new(0.0, 0.9, -8.0),
                b: DVec3::new(0.0, 2.3, -8.0),
                radius: 0.35,
            },
            ..TargetState::default()
        };
        let inst = TargetRenderInstance::from_target_state(&ts).unwrap();
        let snap = RenderSnapshot {
            view_proj,
            targets: &[inst],
            crosshair: CrosshairStyle::default(),
            hitmarker_alpha: 0.0,
            show_crosshair: false,
        };
        let kinds = [TargetMeshKind::Pill];
        let half_lens = [0.70_f32];
        let step = OffscreenEffectStep {
            snapshot: snap,
            effects: FrameEffects {
                dt_secs: 0.016,
                target_kinds: &kinds,
                target_pill_half_lengths: &half_lens,
                ..Default::default()
            },
        };

        let (top_x, top_y) = project_px(Vec3::new(0.0, 2.45, -8.0));
        let (mid_x, mid_y) = project_px(Vec3::new(0.0, 1.6, -8.0));
        let (bot_x, bot_y) = project_px(Vec3::new(0.0, 0.75, -8.0));
        let (side_x, side_y) = project_px(Vec3::new(0.65, 1.6, -8.0));

        for force_warp in [false, true] {
            let report =
                Renderer::render_offscreen_test_with_effects(width, height, &[step], force_warp)
                    .expect("pill offscreen render should succeed");
            for (label, x, y) in [
                ("top", top_x, top_y),
                ("mid", mid_x, mid_y),
                ("bot", bot_x, bot_y),
            ] {
                let px = pixel_at(&report.frames[0], width, x, y);
                assert!(
                    px[0] > 160 && px[0] > px[1] + 50,
                    "expected red pill {label} at ({x},{y}), got {px:?} (warp={force_warp})"
                );
            }
            let bg = pixel_at(&report.frames[0], width, side_x, side_y);
            assert!(
                bg[0] < 80,
                "expected dark arena wall beside pill at ({side_x},{side_y}), got {bg:?} (warp={force_warp})"
            );
        }
    }

    #[test]
    fn offscreen_world_brushes_render_and_clear_dx12_and_warp() {
        let width = 320;
        let height = 240;
        let cam = Camera::default();
        let view_proj = cam.view_proj_f32(width as f32 / height as f32);

        // Red sphere target at z=-10; a brush wall at z=-6 blocks center view when uploaded.
        let target = [TargetRenderInstance {
            center_radius: [0.0, 1.6, -10.0, 0.7],
            color_flash: [0.95, 0.18, 0.18, 0.0],
        }];
        let snap = RenderSnapshot {
            view_proj,
            targets: &target,
            crosshair: CrosshairStyle::default(),
            hitmarker_alpha: 0.0,
            show_crosshair: false,
        };
        let blocker_brush = [aim_core::formats::BrushMesh {
            vertices: vec![
                [-2.0, 0.5, -6.0],
                [2.0, 0.5, -6.0],
                [2.0, 3.0, -6.0],
                [-2.0, 3.0, -6.0],
            ],
            normals: vec![[0.0, 0.0, 1.0]; 4],
            indices: vec![0, 1, 2, 0, 2, 3],
        }];

        let steps = [
            OffscreenEffectStep {
                snapshot: snap,
                effects: FrameEffects {
                    dt_secs: 0.016,
                    ..Default::default()
                },
            },
            OffscreenEffectStep {
                snapshot: snap,
                effects: FrameEffects {
                    dt_secs: 0.016,
                    world_brushes: Some(&blocker_brush),
                    ..Default::default()
                },
            },
            OffscreenEffectStep {
                snapshot: snap,
                effects: FrameEffects {
                    dt_secs: 0.016,
                    world_brushes: Some(&[]),
                    ..Default::default()
                },
            },
        ];

        for force_warp in [false, true] {
            let report =
                Renderer::render_offscreen_test_with_effects(width, height, &steps, force_warp)
                    .expect("world brush offscreen render should succeed");
            let unblocked = pixel_at(&report.frames[0], width, 160, 120);
            let blocked = pixel_at(&report.frames[1], width, 160, 120);
            let cleared = pixel_at(&report.frames[2], width, 160, 120);

            assert!(unblocked[0] > 170 && unblocked[0] > unblocked[2] + 60);
            assert!(
                blocked[0] < 90,
                "brush wall at z=-6 should occlude red sphere at z=-10, got {blocked:?} (warp={force_warp})"
            );
            assert_eq!(cleared, unblocked);
        }
    }

    #[test]
    fn offscreen_overlay_layered_crosshair_hitmarkers_shot_vision_and_custom_reticle() {
        let width = 320;
        let height = 240;
        let cam = Camera::default();
        let view_proj = cam.view_proj_f32(width as f32 / height as f32);

        let snap = RenderSnapshot {
            view_proj,
            targets: &[],
            crosshair: CrosshairStyle::default(),
            hitmarker_alpha: 0.0,
            show_crosshair: true,
        };
        let layered_ch = CrosshairBuilderConfig {
            dot: false,
            inner_enabled: true,
            length_px: 0.0,
            thickness_px: 2.0,
            center_gap_px: 2.0,
            inner_length_px: 4.0,
            inner_thickness_px: 2.0,
            inner_gap_px: 2.0,
            outer_enabled: true,
            outer_length_px: 6.0,
            outer_thickness_px: 2.0,
            outer_gap_px: 10.0,
            dynamic_error_gap_px: 2.0,
            color: [0.0, 1.0, 0.0, 1.0],
            ..CrosshairBuilderConfig::default()
        };
        let kill_hm = HitmarkerState {
            alpha: 1.0,
            color: [1.0, 0.84, 0.22, 1.0],
            scale: 1.0,
        };
        let sv = ShotVisionOverlay {
            screen_norm: [0.25, 0.25],
            style: 4,
            color: [0.15, 0.95, 1.0, 1.0],
        };
        let step = OffscreenEffectStep {
            snapshot: snap,
            effects: FrameEffects {
                dt_secs: 0.016,
                crosshair_override: Some(layered_ch),
                hitmarker: Some(kill_hm),
                shot_vision: Some(sv),
                ..Default::default()
            },
        };

        // 4x4 magenta custom RGBA reticle centered at (160, 120)
        let reticle_rgba = [255_u8, 40, 240, 255].repeat(16);
        let report = pollster::block_on(Renderer::render_offscreen_test_with_effects_async(
            width,
            height,
            &[step],
            false,
            Some((4, 4, &reticle_rgba)),
        ))
        .expect("overlay upgrades offscreen render should succeed");
        let frame = &report.frames[0];

        // Inner arm with bloom=2: gap=4, len=4 -> x=166 is green
        let inner_px = pixel_at(frame, width, 166, 120);
        assert!(
            inner_px[1] > 220 && inner_px[0] < 40,
            "expected green inner arm at (166,120), got {inner_px:?}"
        );
        // Outer arm with bloom=2: gap=12, len=6 -> x=175 is green
        let outer_px = pixel_at(frame, width, 175, 120);
        assert!(
            outer_px[1] > 220 && outer_px[0] < 40,
            "expected green outer arm at (175,120), got {outer_px:?}"
        );
        // Kill hitmarker tick (gold) at ~(167, 127)
        let hm_px = pixel_at(frame, width, 167, 127);
        assert!(
            hm_px[0] > 200 && hm_px[1] > 160 && hm_px[2] < 100,
            "expected gold kill hitmarker at (167,127), got {hm_px:?}"
        );
        // Shot Vision style 4 (cyan dot) at (80, 60)
        let sv_px = pixel_at(frame, width, 80, 60);
        assert!(
            sv_px[1] > 180 && sv_px[2] > 200,
            "expected cyan shot vision reticle at (80,60), got {sv_px:?}"
        );
        // Custom RGBA reticle (magenta) at exact center (160, 120)
        let ret_px = pixel_at(frame, width, 160, 120);
        assert!(
            ret_px[0] > 220 && ret_px[2] > 200 && ret_px[1] < 80,
            "expected magenta custom reticle at center (160,120), got {ret_px:?}"
        );
    }

    #[test]
    fn offscreen_deagle_viewmodel_renders_right_and_swaps_to_left_hand() {
        let width = 320_u32;
        let height = 240_u32;
        let cam = aim_core::camera::Camera::default();
        let view_proj = cam.view_proj_f32(width as f32 / height as f32);
        let snap = RenderSnapshot {
            view_proj,
            targets: &[],
            crosshair: CrosshairStyle::default(),
            hitmarker_alpha: 0.0,
            show_crosshair: false,
        };
        let right_step = OffscreenEffectStep {
            snapshot: snap,
            effects: FrameEffects {
                viewmodel: Some(WeaponViewmodelState {
                    visible: true,
                    hand: WeaponHand::Right,
                    recoil: 0.5,
                    ..Default::default()
                }),
                ..Default::default()
            },
        };
        let left_step = OffscreenEffectStep {
            snapshot: snap,
            effects: FrameEffects {
                viewmodel: Some(WeaponViewmodelState {
                    visible: true,
                    hand: WeaponHand::Left,
                    recoil: 0.5,
                    ..Default::default()
                }),
                ..Default::default()
            },
        };
        let report = pollster::block_on(Renderer::render_offscreen_test_with_effects_async(
            width,
            height,
            &[right_step, left_step],
            false,
            None,
        ))
        .expect("deagle viewmodel offscreen render should succeed");

        let sum_quadrant_luma =
            |rgba: &[u8], x_range: std::ops::Range<u32>, y_range: std::ops::Range<u32>| -> u64 {
                let mut sum = 0_u64;
                for y in y_range {
                    for x in x_range.clone() {
                        sum += luma(pixel_at(rgba, width, x, y)) as u64;
                    }
                }
                sum
            };
        let right_frame = &report.frames[0];
        let left_frame = &report.frames[1];

        let r_right_side = sum_quadrant_luma(right_frame, 180..310, 140..235);
        let r_left_side = sum_quadrant_luma(right_frame, 10..140, 140..235);
        assert!(
            r_right_side > r_left_side + 15_000,
            "Right-hand Deagle should brighten bottom-right ({r_right_side}) vs bottom-left ({r_left_side})"
        );

        let l_left_side = sum_quadrant_luma(left_frame, 10..140, 140..235);
        let l_right_side = sum_quadrant_luma(left_frame, 180..310, 140..235);
        assert!(
            l_left_side > l_right_side + 15_000,
            "Left-hand Deagle should brighten bottom-left ({l_left_side}) vs bottom-right ({l_right_side})"
        );
    }

    #[test]
    fn offscreen_every_weapon_skin_renders_and_changes_the_gun() {
        use crate::config::WeaponSkin;
        let width = 480_u32;
        let height = 270_u32;
        let cam = aim_core::camera::Camera::default();
        let view_proj = cam.view_proj_f32(width as f32 / height as f32);
        let snap = RenderSnapshot {
            view_proj,
            targets: &[],
            crosshair: CrosshairStyle::default(),
            hitmarker_alpha: 0.0,
            show_crosshair: false,
        };
        let steps: Vec<OffscreenEffectStep<'_>> = WeaponSkin::ALL
            .iter()
            .map(|&skin| OffscreenEffectStep {
                snapshot: snap,
                effects: FrameEffects {
                    viewmodel: Some(WeaponViewmodelState {
                        visible: true,
                        hand: WeaponHand::Right,
                        ..Default::default()
                    }),
                    cosmetics_override: Some(ArenaTargetCosmetics {
                        weapon_skin: skin,
                        ..ArenaTargetCosmetics::default()
                    }),
                    ..Default::default()
                },
            })
            .collect();
        let report = pollster::block_on(Renderer::render_offscreen_test_with_effects_async(
            width, height, &steps, false, None,
        ))
        .expect("weapon skin offscreen render should succeed");

        // Optional: AIM_SKIN_DUMP_DIR=/some/dir writes one PPM per skin for a visual check.
        if let Some(dir) = std::env::var_os("AIM_SKIN_DUMP_DIR") {
            let dir = std::path::PathBuf::from(dir);
            std::fs::create_dir_all(&dir).unwrap();
            for (skin, frame) in WeaponSkin::ALL.iter().zip(&report.frames) {
                let mut ppm = format!("P6\n{width} {height}\n255\n").into_bytes();
                for px in frame.as_chunks::<4>().0 {
                    ppm.extend_from_slice(&px[..3]);
                }
                std::fs::write(dir.join(format!("{}.ppm", skin.as_str())), ppm).unwrap();
            }
        }

        let gun_diff = |a: &[u8], b: &[u8]| -> u64 {
            let mut diff = 0_u64;
            for y in height / 2..height {
                for x in width / 2..width {
                    let pa = pixel_at(a, width, x, y);
                    let pb = pixel_at(b, width, x, y);
                    diff += (0..3).map(|c| pa[c].abs_diff(pb[c]) as u64).sum::<u64>();
                }
            }
            diff
        };
        let stock = &report.frames[0];
        for (skin, frame) in WeaponSkin::ALL.iter().zip(&report.frames).skip(1) {
            let d = gun_diff(stock, frame);
            assert!(
                d > 20_000,
                "{skin} should visibly change the gun (diff {d})"
            );
        }
    }

    #[test]
    fn shared_crosshair_geometry_matches_renderer_quads_and_new_fields() {
        let ch = CrosshairBuilderConfig {
            dot: true,
            dot_size_px: 4.0,
            dot_opacity: 0.6,
            inner_enabled: true,
            length_px: 6.0,
            thickness_px: 2.0,
            center_gap_px: -2.0,
            t_style: true,
            outer_enabled: true,
            outer_length_px: 4.0,
            outer_thickness_px: 2.0,
            outer_gap_px: 10.0,
            outline_enabled: true,
            outline_thickness_px: 2.0,
            outline_opacity: 0.8,
            circle_enabled: true,
            circle_radius_px: 16.0,
            circle_thickness_px: 3.0,
            color: [0.0, 1.0, 0.5, 1.0],
            dynamic_error_gap_px: 0.0,
            ..CrosshairBuilderConfig::default()
        };

        let width = 320_u32;
        let height = 240_u32;
        let cx = width as f32 * 0.5;
        let cy = height as f32 * 0.5;
        let geom = build_crosshair_geometry(ch, cx, cy, 1.0);
        // 3 inner arms (T-style) + 3 outer arms = 6 fill + 6 outline = 12 arm quads
        assert_eq!(geom.quads.len(), 12);
        assert!(geom.circle.is_some());
        assert!(geom.dot.is_some());

        let snap = RenderSnapshot {
            view_proj: Mat4::IDENTITY,
            targets: &[],
            crosshair: CrosshairStyle::default(),
            hitmarker_alpha: 0.0,
            show_crosshair: true,
        };
        let (uniforms, count) =
            pack_overlay_quads(width, height, &snap, Some(ch), None, None, None);
        // 12 arm quads + 1 circle + 1 dot = 14
        assert_eq!(count as usize, 14);
        for (idx, q) in geom.quads.iter().enumerate() {
            assert_eq!(
                uniforms.quads[idx].center_half,
                [q.cx, q.cy, q.half_w, q.half_h]
            );
            assert_eq!(uniforms.quads[idx].color, q.color);
        }
        let circle = geom.circle.unwrap();
        assert_eq!(uniforms.quads[12].angle_pad[1], 2.0);
        assert_eq!(uniforms.quads[12].angle_pad[2], circle.radius);
        assert_eq!(uniforms.quads[12].angle_pad[3], circle.half_thick);
        assert_eq!(uniforms.quads[12].extra[0], circle.outline_thickness);

        let dot = geom.dot.unwrap();
        assert_eq!(uniforms.quads[13].angle_pad[1], 1.0);
        assert_eq!(uniforms.quads[13].angle_pad[2], dot.radius);
        assert_eq!(uniforms.quads[13].extra[0], dot.outline_thickness);
        assert_eq!(uniforms.quads[13].color, dot.color);
    }

    #[test]
    fn t6_h2_world_brushes_cache_detects_in_place_mutation_at_same_ptr_and_len() {
        let adapter = pollster::block_on(request_headless_adapter(true))
            .expect("WARP adapter should be available");
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("t6_h2_brush_cache_test"),
            ..Default::default()
        }))
        .expect("device should open");
        let mut core = SceneCore::new(&device, OFFSCREEN_FORMAT);

        let mut brushes = vec![aim_core::formats::BrushMesh {
            vertices: vec![[0.0, 0.0, -5.0], [1.0, 0.0, -5.0], [0.0, 1.0, -5.0]],
            normals: vec![[0.0, 0.0, 1.0]; 3],
            indices: vec![0, 1, 2],
        }];
        core.set_world_brushes_if_changed(&device, &queue, &brushes);
        assert_eq!(core.brush_index_count, 3);

        // Mutate the same Vec buffer (same ptr and len = 1) to hold two triangles (6 indices).
        brushes[0] = aim_core::formats::BrushMesh {
            vertices: vec![
                [-1.0, 0.0, -5.0],
                [1.0, 0.0, -5.0],
                [1.0, 2.0, -5.0],
                [-1.0, 2.0, -5.0],
            ],
            normals: vec![[0.0, 0.0, 1.0]; 4],
            indices: vec![0, 1, 2, 0, 2, 3],
        };
        core.set_world_brushes_if_changed(&device, &queue, &brushes);
        assert_eq!(
            core.brush_index_count, 6,
            "same (ptr, len) with modified brush contents must invalidate cache and re-upload"
        );
    }
}
