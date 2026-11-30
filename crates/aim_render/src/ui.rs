pub struct UiFrameOutput {
    pub paint_jobs: Vec<egui::ClippedPrimitive>,
    pub screen_descriptor: egui_wgpu::ScreenDescriptor,
    pub user_cmd_bufs: Vec<wgpu::CommandBuffer>,
    pub textures_to_free: Vec<egui::TextureId>,
}

pub struct UiOverlay {
    ctx: egui::Context,
    state: egui_winit::State,
    renderer: egui_wgpu::Renderer,
}

impl UiOverlay {
    pub fn new(
        window: &winit::window::Window,
        device: &wgpu::Device,
        color_format: wgpu::TextureFormat,
    ) -> Self {
        let ctx = egui::Context::default();
        let max_texture_side = device.limits().max_texture_dimension_2d as usize;
        let state = egui_winit::State::new(
            ctx.clone(),
            egui::ViewportId::ROOT,
            window,
            Some(window.scale_factor() as f32),
            window.theme(),
            Some(max_texture_side),
        );
        let renderer = egui_wgpu::Renderer::new(
            device,
            color_format,
            egui_wgpu::RendererOptions {
                msaa_samples: 1,
                depth_stencil_format: None,
                dithering: true,
                predictable_texture_filtering: false,
            },
        );
        Self {
            ctx,
            state,
            renderer,
        }
    }

    pub fn context(&self) -> &egui::Context {
        &self.ctx
    }

    pub fn handle_window_event(
        &mut self,
        window: &winit::window::Window,
        event: &winit::event::WindowEvent,
    ) -> egui_winit::EventResponse {
        self.state.on_window_event(window, event)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn prepare_and_upload(
        &mut self,
        window: &winit::window::Window,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        width: u32,
        height: u32,
        mut ui_callback: impl FnMut(&egui::Context),
    ) -> UiFrameOutput {
        let raw_input = self.state.take_egui_input(window);
        let full_output = self.ctx.run_pass(raw_input, &mut ui_callback);
        self.state
            .handle_platform_output(window, full_output.platform_output);

        let mut textures_delta = full_output.textures_delta;
        for (id, deltas) in &textures_delta.set {
            for image_delta in deltas {
                self.renderer
                    .update_texture(device, queue, *id, image_delta);
            }
        }
        textures_delta.set.clear();

        let paint_jobs = self
            .ctx
            .tessellate(full_output.shapes, full_output.pixels_per_point);

        let screen_descriptor = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [width.max(1), height.max(1)],
            pixels_per_point: full_output.pixels_per_point.max(0.5),
        };

        let user_cmd_bufs =
            self.renderer
                .update_buffers(device, queue, encoder, &paint_jobs, &screen_descriptor);

        let textures_to_free: Vec<egui::TextureId> = textures_delta.free.drain().collect();

        UiFrameOutput {
            paint_jobs,
            screen_descriptor,
            user_cmd_bufs,
            textures_to_free,
        }
    }

    pub fn paint(
        &self,
        rpass: &mut wgpu::RenderPass<'static>,
        paint_jobs: &[egui::ClippedPrimitive],
        screen_descriptor: &egui_wgpu::ScreenDescriptor,
    ) {
        if !paint_jobs.is_empty() {
            self.renderer.render(rpass, paint_jobs, screen_descriptor);
        }
    }

    pub fn free_textures(&mut self, ids: &[egui::TextureId]) {
        for id in ids {
            self.renderer.free_texture(id);
        }
    }
}
