use std::f32::consts::FRAC_PI_4;
use std::sync::{Arc, mpsc};
use std::time::Instant;

use glam::{Mat4, Vec3, Vec4};

use crate::arena::{
    ArenaVertex, MAX_TARGET_INSTANCES, SphereVertex, build_arena_mesh, build_uv_sphere,
};
use crate::config::{
    BackendPreference, PresentModePreference, RenderError, RenderSnapshot, RenderTimings,
    RendererConfig, TargetRenderInstance,
};
use crate::ui::UiOverlay;

const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const OFFSCREEN_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const MAX_OVERLAY_QUADS: usize = 10;

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
struct FrameUniforms {
    view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    light_dir: [f32; 4],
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

struct SceneCore {
    arena_vb: wgpu::Buffer,
    arena_ib: wgpu::Buffer,
    arena_index_count: u32,
    sphere_vb: wgpu::Buffer,
    sphere_ib: wgpu::Buffer,
    sphere_index_count: u32,
    target_instance_buf: wgpu::Buffer,
    frame_uniform_buf: wgpu::Buffer,
    frame_bind_group: wgpu::BindGroup,
    overlay_uniform_buf: wgpu::Buffer,
    overlay_bind_group: wgpu::BindGroup,
    arena_pipeline: wgpu::RenderPipeline,
    target_pipeline: wgpu::RenderPipeline,
    overlay_pipeline: wgpu::RenderPipeline,
}

impl SceneCore {
    fn new(device: &wgpu::Device, color_format: wgpu::TextureFormat) -> Self {
        let (arena_verts, arena_indices) = build_arena_mesh();
        let (sphere_verts, sphere_indices) = build_uv_sphere(24, 36);

        let arena_vb = create_buffer_init(
            device,
            "arena_vb",
            wgpu::BufferUsages::VERTEX,
            bytemuck::cast_slice(&arena_verts),
        );
        let arena_ib = create_buffer_init(
            device,
            "arena_ib",
            wgpu::BufferUsages::INDEX,
            bytemuck::cast_slice(&arena_indices),
        );
        let sphere_vb = create_buffer_init(
            device,
            "sphere_vb",
            wgpu::BufferUsages::VERTEX,
            bytemuck::cast_slice(&sphere_verts),
        );
        let sphere_ib = create_buffer_init(
            device,
            "sphere_ib",
            wgpu::BufferUsages::INDEX,
            bytemuck::cast_slice(&sphere_indices),
        );

        let target_instance_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("target_instance_buf"),
            size: (MAX_TARGET_INSTANCES * std::mem::size_of::<TargetRenderInstance>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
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
        let overlay_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("overlay_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/overlay.wgsl").into()),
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

        let target_instance_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<TargetRenderInstance>() as u64,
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
            ],
        };

        let depth_stencil = Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        });

        let color_target_opaque = [Some(wgpu::ColorTargetState {
            format: color_format,
            blend: Some(wgpu::BlendState::REPLACE),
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
                buffers: &[Some(sphere_vertex_layout), Some(target_instance_layout)],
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
                entry_point: Some("fs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &color_target_opaque,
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
                targets: &[Some(wgpu::ColorTargetState {
                    format: color_format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        Self {
            arena_vb,
            arena_ib,
            arena_index_count: arena_indices.len() as u32,
            sphere_vb,
            sphere_ib,
            sphere_index_count: sphere_indices.len() as u32,
            target_instance_buf,
            frame_uniform_buf,
            frame_bind_group,
            overlay_uniform_buf,
            overlay_bind_group,
            arena_pipeline,
            target_pipeline,
            overlay_pipeline,
        }
    }

    fn prepare_frame(
        &self,
        queue: &wgpu::Queue,
        width: u32,
        height: u32,
        snapshot: &RenderSnapshot<'_>,
    ) -> (u32, u32) {
        let camera_pos = extract_camera_pos(snapshot.view_proj);
        let light_dir = Vec3::new(0.35, 0.85, 0.40).normalize();
        let frame_uniforms = FrameUniforms {
            view_proj: snapshot.view_proj.to_cols_array_2d(),
            camera_pos: [camera_pos.x, camera_pos.y, camera_pos.z, 1.0],
            light_dir: [light_dir.x, light_dir.y, light_dir.z, 0.0],
        };
        queue.write_buffer(
            &self.frame_uniform_buf,
            0,
            bytemuck::bytes_of(&frame_uniforms),
        );

        let instance_count = snapshot.targets.len().min(MAX_TARGET_INSTANCES);
        if instance_count > 0 {
            queue.write_buffer(
                &self.target_instance_buf,
                0,
                bytemuck::cast_slice(&snapshot.targets[..instance_count]),
            );
        }

        let (overlay_uniforms, overlay_quad_count) = pack_overlay_quads(width, height, snapshot);
        if overlay_quad_count > 0 {
            queue.write_buffer(
                &self.overlay_uniform_buf,
                0,
                bytemuck::bytes_of(&overlay_uniforms),
            );
        }

        (instance_count as u32, overlay_quad_count)
    }

    fn encode_scene_pass(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        color_view: &wgpu::TextureView,
        depth_view: &wgpu::TextureView,
        instance_count: u32,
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
            rpass.set_vertex_buffer(0, self.sphere_vb.slice(..));
            rpass.set_vertex_buffer(1, self.target_instance_buf.slice(..));
            rpass.set_index_buffer(self.sphere_ib.slice(..), wgpu::IndexFormat::Uint16);
            rpass.draw_indexed(0..self.sphere_index_count, 0, 0..instance_count);
        }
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

        Ok(Self {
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
        })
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
    }

    pub fn adapter_info(&self) -> &wgpu::AdapterInfo {
        &self.adapter_info
    }

    pub fn active_present_mode(&self) -> wgpu::PresentMode {
        self.present_mode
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

    pub fn render(
        &mut self,
        snapshot: &RenderSnapshot<'_>,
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

        let width = self.surface_config.width;
        let height = self.surface_config.height;
        let (instance_count, overlay_quad_count) =
            self.core
                .prepare_frame(&self.queue, width, height, snapshot);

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
            .encode_scene_pass(&mut encoder, &color_view, &self.depth_view, instance_count);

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
        })
    }

    pub fn render_offscreen_test(
        width: u32,
        height: u32,
        snapshot: &RenderSnapshot<'_>,
        force_warp: bool,
    ) -> Result<Vec<u8>, RenderError> {
        if width == 0 || height == 0 {
            return Err(RenderError::InvalidDimensions { width, height });
        }
        pollster::block_on(Self::render_offscreen_test_async(
            width, height, snapshot, force_warp,
        ))
    }

    async fn render_offscreen_test_async(
        width: u32,
        height: u32,
        snapshot: &RenderSnapshot<'_>,
        force_warp: bool,
    ) -> Result<Vec<u8>, RenderError> {
        let adapter = request_headless_adapter(force_warp).await?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("aim_offscreen_device"),
                ..Default::default()
            })
            .await?;

        let core = SceneCore::new(&device, OFFSCREEN_FORMAT);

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

        let (instance_count, overlay_quad_count) =
            core.prepare_frame(&queue, width, height, snapshot);

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("offscreen_encoder"),
        });

        core.encode_scene_pass(&mut encoder, &color_view, &depth_view, instance_count);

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

        Ok(pixels)
    }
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
) -> (OverlayUniforms, u32) {
    let mut uniforms = OverlayUniforms {
        viewport_size: [width.max(1) as f32, height.max(1) as f32, 0.0, 0.0],
        ..OverlayUniforms::default()
    };
    let mut count = 0_usize;

    let cx = width as f32 * 0.5;
    let cy = height as f32 * 0.5;
    let ch = snapshot.crosshair;

    if snapshot.show_crosshair {
        let arm_len = ch.size_px.max(0.0);
        let half_thick = (ch.thickness_px * 0.5).max(0.5);
        let gap = ch.gap_px.max(0.0);
        let color = ch.color;

        if arm_len > 0.0 {
            let offset = gap + arm_len * 0.5;
            let half_len = arm_len * 0.5;
            // Left, Right, Top, Bottom arms
            uniforms.quads[count] = OverlayQuad {
                center_half: [cx - offset, cy, half_len, half_thick],
                angle_pad: [0.0; 4],
                color,
            };
            count += 1;
            uniforms.quads[count] = OverlayQuad {
                center_half: [cx + offset, cy, half_len, half_thick],
                angle_pad: [0.0; 4],
                color,
            };
            count += 1;
            uniforms.quads[count] = OverlayQuad {
                center_half: [cx, cy - offset, half_thick, half_len],
                angle_pad: [0.0; 4],
                color,
            };
            count += 1;
            uniforms.quads[count] = OverlayQuad {
                center_half: [cx, cy + offset, half_thick, half_len],
                angle_pad: [0.0; 4],
                color,
            };
            count += 1;
        }

        if ch.dot {
            uniforms.quads[count] = OverlayQuad {
                center_half: [cx, cy, half_thick, half_thick],
                angle_pad: [0.0; 4],
                color,
            };
            count += 1;
        }
    }

    let hm_alpha = if snapshot.hitmarker_alpha.is_finite() {
        snapshot.hitmarker_alpha.clamp(0.0, 1.0)
    } else {
        0.0
    };
    if hm_alpha > 0.001 {
        let gap = ch.gap_px.max(0.0);
        let tick_dist = gap + 7.0;
        let half_len = 5.0;
        let half_thick = 1.25;
        let color = [1.0, 1.0, 1.0, hm_alpha];
        for k in 0..4 {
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
}
