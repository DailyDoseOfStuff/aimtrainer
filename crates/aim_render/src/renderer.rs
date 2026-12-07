use std::f32::consts::FRAC_PI_4;
use std::sync::{Arc, mpsc};
use std::time::Instant;

use glam::{Mat4, Vec3, Vec4};

use crate::arena::{
    ARENA_BOUNDS_MAX, ARENA_BOUNDS_MIN, ArenaVertex, HumanoidMeshParts, MAX_IMPULSES_PER_FRAME,
    MAX_PARTICLES, MAX_TARGET_INSTANCES, SphereVertex, build_arena_mesh,
    build_arena_mesh_with_bounds, build_humanoid_mesh_with_parts, build_uv_sphere,
};
use crate::config::{
    ArenaTargetCosmetics, BackendPreference, CrosshairBuilderConfig, CrosshairStyle, FrameEffects,
    HitEffectEvent, OffscreenEffectStep, OffscreenRenderReport, PresentModePreference, RenderError,
    RenderSnapshot, RenderTimings, RendererConfig, TargetComputeMeta, TargetMeshKind,
    TargetRenderInstance, VramStats,
};
use crate::memory::{ProcessMemoryStats, query_process_memory_stats};
use crate::ui::UiOverlay;

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const OFFSCREEN_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const MAX_OVERLAY_QUADS: usize = 24;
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

struct SceneCore {
    arena_vb: wgpu::Buffer,
    arena_ib: wgpu::Buffer,
    arena_index_count: u32,
    current_arena_bounds: ([f32; 3], [f32; 3]),
    sphere_vb: wgpu::Buffer,
    sphere_ib: wgpu::Buffer,
    sphere_index_count: u32,
    humanoid_vb: wgpu::Buffer,
    humanoid_ib: wgpu::Buffer,
    humanoid_parts: HumanoidMeshParts,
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
    post_fx_bgl: wgpu::BindGroupLayout,
    post_fx_sampler: wgpu::Sampler,
    post_fx_pipeline: wgpu::RenderPipeline,
    color_format: wgpu::TextureFormat,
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

        Self {
            arena_vb,
            arena_ib,
            arena_index_count,
            current_arena_bounds: (ARENA_BOUNDS_MIN, ARENA_BOUNDS_MAX),
            sphere_vb,
            sphere_ib,
            sphere_index_count,
            humanoid_vb,
            humanoid_ib,
            humanoid_parts,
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
            post_fx_bgl,
            post_fx_sampler,
            post_fx_pipeline,
            color_format,
        }
    }

    fn vram_stats(&self, render_target_bytes: u64) -> VramStats {
        let static_geometry_bytes = self.arena_vb.size()
            + self.arena_ib.size()
            + self.sphere_vb.size()
            + self.sphere_ib.size()
            + self.humanoid_vb.size()
            + self.humanoid_ib.size();
        let target_buffers_bytes =
            self.target_input_buf.size() + self.target_meta_buf.size() + self.target_gpu_buf.size();
        let particle_buffers_bytes = self.particle_state_buf.size()
            + self.particle_render_buf.size()
            + self.impulse_buf.size()
            + self.particle_meta_buf.size();
        let uniform_bytes = self.frame_uniform_buf.size()
            + self.overlay_uniform_buf.size()
            + self.sim_uniform_buf.size();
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
    fn all_buffer_usages(&self) -> [(&'static str, wgpu::BufferUsages); 16] {
        [
            ("arena_vb", self.arena_vb.usage()),
            ("arena_ib", self.arena_ib.usage()),
            ("sphere_vb", self.sphere_vb.usage()),
            ("sphere_ib", self.sphere_ib.usage()),
            ("humanoid_vb", self.humanoid_vb.usage()),
            ("humanoid_ib", self.humanoid_ib.usage()),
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
        ]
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
        impulses: &[HitEffectEvent],
        crosshair_override: Option<CrosshairBuilderConfig>,
        cosmetics: &ArenaTargetCosmetics,
        arena_bounds: Option<([f32; 3], [f32; 3])>,
        dt_secs: f32,
        elapsed_secs: f32,
        frame_index: u32,
    ) -> (u32, u32, u32) {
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
                meta.mesh_kind = kind as u32;
                meta.yaw_bits = yaw.to_bits();
                meta.head_flash_bits = head_flash.to_bits();
                meta.health_ratio_bits = health_ratio.to_bits();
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

        let (overlay_uniforms, overlay_quad_count) =
            pack_overlay_quads(width, height, snapshot, crosshair_override);
        if overlay_quad_count > 0 {
            queue.write_buffer(
                &self.overlay_uniform_buf,
                0,
                bytemuck::bytes_of(&overlay_uniforms),
            );
        }

        (
            instance_count as u32,
            impulse_count as u32,
            overlay_quad_count,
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

    fn encode_overlay_quads(&self, rpass: &mut wgpu::RenderPass<'_>, overlay_quad_count: u32) {
        if overlay_quad_count > 0 {
            rpass.set_pipeline(&self.overlay_pipeline);
            rpass.set_bind_group(0, &self.overlay_bind_group, &[]);
            rpass.draw(0..6, 0..overlay_quad_count);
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
        let active_crosshair = effects.crosshair_override.or(self.crosshair_override);
        let active_cosmetics = effects.cosmetics_override.unwrap_or(self.cosmetics);

        let width = self.surface_config.width;
        let height = self.surface_config.height;
        let (instance_count, impulse_count, overlay_quad_count) = self.core.prepare_frame(
            &self.queue,
            width,
            height,
            snapshot,
            effects.target_kinds,
            effects.target_yaws_rad,
            effects.target_head_flashes,
            effects.target_health_ratios,
            &merged_impulses[..total_impulses],
            active_crosshair,
            &active_cosmetics,
            effects.arena_bounds,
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

        let ui_frame = self.ui.prepare_and_upload(
            &self.window,
            &self.device,
            &self.queue,
            &mut encoder,
            width,
            height,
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
            self.core
                .encode_overlay_quads(&mut overlay_pass, overlay_quad_count);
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
            width, height, steps, force_warp,
        ))
    }

    async fn render_offscreen_test_with_effects_async(
        width: u32,
        height: u32,
        steps: &[OffscreenEffectStep<'_>],
        force_warp: bool,
    ) -> Result<OffscreenRenderReport, RenderError> {
        let adapter = request_headless_adapter(force_warp).await?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("aim_offscreen_device"),
                ..Default::default()
            })
            .await?;

        let mut core = SceneCore::new(&device, OFFSCREEN_FORMAT);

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

            let cosmetics = step.effects.cosmetics_override.unwrap_or_default();
            let (instance_count, impulse_count, overlay_quad_count) = core.prepare_frame(
                &queue,
                width,
                height,
                &step.snapshot,
                step.effects.target_kinds,
                step.effects.target_yaws_rad,
                step.effects.target_head_flashes,
                step.effects.target_health_ratios,
                step.effects.impulses,
                step.effects.crosshair_override,
                &cosmetics,
                step.effects.arena_bounds,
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
                core.encode_post_fx_pass(&mut encoder, &color_view, &post_fx.bind_group);
            } else {
                core.encode_scene_pass(
                    &mut encoder,
                    &color_view,
                    &depth_view,
                    instance_count,
                    step.effects.target_kinds,
                );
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
                core.encode_overlay_quads(&mut overlay_pass, overlay_quad_count);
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

fn instance_descriptor(backends: wgpu::Backends) -> wgpu::InstanceDescriptor {
    wgpu::InstanceDescriptor {
        backends,
        flags: wgpu::InstanceFlags::from_build_config(),
        backend_options: wgpu::BackendOptions {
            dx12: wgpu::Dx12BackendOptions {
                shader_compiler: wgpu::Dx12Compiler::Auto,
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

fn pack_overlay_quads(
    width: u32,
    height: u32,
    snapshot: &RenderSnapshot<'_>,
    crosshair_override: Option<CrosshairBuilderConfig>,
) -> (OverlayUniforms, u32) {
    let mut uniforms = OverlayUniforms {
        viewport_size: [width.max(1) as f32, height.max(1) as f32, 0.0, 0.0],
        ..OverlayUniforms::default()
    };
    let mut count = 0_usize;

    let cx = width as f32 * 0.5;
    let cy = height as f32 * 0.5;
    let ch = crosshair_override.unwrap_or_else(|| CrosshairBuilderConfig::from(snapshot.crosshair));

    if snapshot.show_crosshair {
        let arm_len = if ch.length_px.is_finite() {
            ch.length_px.max(0.0)
        } else {
            0.0
        };
        let half_thick = if ch.thickness_px.is_finite() {
            (ch.thickness_px * 0.5).max(0.5)
        } else {
            1.0
        };
        let gap = if ch.center_gap_px.is_finite() {
            ch.center_gap_px.max(0.0)
        } else {
            0.0
        };
        let outline_op = if ch.outline_opacity.is_finite() {
            ch.outline_opacity.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let color = ch.color;

        if arm_len > 0.0 {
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
                    if count < MAX_OVERLAY_QUADS {
                        uniforms.quads[count] = OverlayQuad {
                            center_half: [rect[0], rect[1], rect[2] + 1.0, rect[3] + 1.0],
                            angle_pad: [0.0; 4],
                            color: outline_col,
                        };
                        count += 1;
                    }
                }
            }
            for rect in arm_rects {
                if count < MAX_OVERLAY_QUADS {
                    uniforms.quads[count] = OverlayQuad {
                        center_half: rect,
                        angle_pad: [0.0; 4],
                        color,
                    };
                    count += 1;
                }
            }
        }

        if ch.circle_radius_px.is_finite() && ch.circle_radius_px > 0.5 && count < MAX_OVERLAY_QUADS
        {
            let circle_r = ch.circle_radius_px;
            let pad = half_thick + if outline_op > 0.001 { 2.5 } else { 1.5 };
            let extent = circle_r + pad;
            uniforms.quads[count] = OverlayQuad {
                center_half: [cx, cy, extent, extent],
                angle_pad: [outline_op, 2.0, circle_r, half_thick],
                color,
            };
            count += 1;
        }

        if ch.dot && count < MAX_OVERLAY_QUADS {
            let dot_size = if ch.dot_size_px.is_finite() && ch.dot_size_px > 0.0 {
                ch.dot_size_px
            } else {
                ch.thickness_px.max(1.0)
            };
            if outline_op <= 0.001 && (dot_size - ch.thickness_px).abs() < 0.01 {
                uniforms.quads[count] = OverlayQuad {
                    center_half: [cx, cy, half_thick, half_thick],
                    angle_pad: [0.0; 4],
                    color,
                };
            } else {
                let dot_r = (dot_size * 0.5).max(0.5);
                let extent = dot_r + if outline_op > 0.001 { 2.5 } else { 1.5 };
                uniforms.quads[count] = OverlayQuad {
                    center_half: [cx, cy, extent, extent],
                    angle_pad: [0.0, 1.0, dot_r, outline_op],
                    color,
                };
            }
            count += 1;
        }
    }

    let hm_alpha = if snapshot.hitmarker_alpha.is_finite() {
        snapshot.hitmarker_alpha.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if hm_alpha > 0.001 {
        let gap = ch.center_gap_px.max(0.0);
        let tick_dist = gap + 7.0;
        let half_len = 5.0;
        let half_thick = 1.25;
        let color = [1.0, 1.0, 1.0, hm_alpha];
        for k in 0..4 {
            if count >= MAX_OVERLAY_QUADS {
                break;
            }
            let angle = FRAC_PI_4 + (k as f32) * std::f32::consts::FRAC_PI_2;
            let dx = angle.cos() * tick_dist;
            let dy = angle.sin() * tick_dist;
            uniforms.quads[count] = OverlayQuad {
                center_half: [cx + dx, cy + dy, half_len, half_thick],
                angle_pad: [angle, 0.0, 0.0, 0.0],
                color,
            };
            count += 1;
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
            let (device, _queue) =
                pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
                    label: Some("m2_5_audit_device"),
                    ..Default::default()
                }))
                .expect("device should open");

            let core = SceneCore::new(&device, OFFSCREEN_FORMAT);
            for (name, usage) in core.all_buffer_usages() {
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
            length_px: 0.0,
            thickness_px: 2.0,
            center_gap_px: 4.0,
            circle_radius_px: 14.0,
            outline_opacity: 0.85,
            color: [0.1, 0.95, 1.0, 1.0],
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
}
