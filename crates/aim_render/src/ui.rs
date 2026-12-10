use std::time::{Duration, Instant};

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
    last_refresh: Option<Instant>,
    cached_paint_jobs: Vec<egui::ClippedPrimitive>,
    cached_screen_descriptor: Option<egui_wgpu::ScreenDescriptor>,
}

fn clone_screen_descriptor(sd: &egui_wgpu::ScreenDescriptor) -> egui_wgpu::ScreenDescriptor {
    egui_wgpu::ScreenDescriptor {
        size_in_pixels: sd.size_in_pixels,
        pixels_per_point: sd.pixels_per_point,
    }
}

pub(crate) fn should_refresh_ui(
    last_refresh: Option<Instant>,
    now: Instant,
    max_hz: Option<u32>,
    force_refresh: bool,
    has_input_events: bool,
    size_changed: bool,
) -> bool {
    if force_refresh || has_input_events || size_changed {
        return true;
    }
    let Some(hz) = max_hz.filter(|&hz| hz > 0) else {
        return true;
    };
    let Some(prev) = last_refresh else {
        return true;
    };
    now.saturating_duration_since(prev) >= Duration::from_secs_f64(1.0 / f64::from(hz))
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
            last_refresh: None,
            cached_paint_jobs: Vec::new(),
            cached_screen_descriptor: None,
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
        ui_callback: impl FnMut(&egui::Context),
    ) -> UiFrameOutput {
        self.prepare_and_upload_throttled(
            window,
            device,
            queue,
            encoder,
            width,
            height,
            None,
            true,
            ui_callback,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn prepare_and_upload_throttled(
        &mut self,
        window: &winit::window::Window,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        width: u32,
        height: u32,
        max_hz: Option<u32>,
        force_refresh: bool,
        mut ui_callback: impl FnMut(&egui::Context),
    ) -> UiFrameOutput {
        let target_size = [width.max(1), height.max(1)];
        let scale_factor = (window.scale_factor() as f32).max(0.5);
        let size_changed = self.cached_screen_descriptor.as_ref().is_none_or(|d| {
            d.size_in_pixels != target_size || (d.pixels_per_point - scale_factor).abs() > 0.01
        });
        let has_input_events = !self.state.egui_input().events.is_empty();
        let now = Instant::now();

        if !should_refresh_ui(
            self.last_refresh,
            now,
            max_hz,
            force_refresh,
            has_input_events,
            size_changed,
        ) && let Some(cached_sd) = self.cached_screen_descriptor.as_ref()
        {
            return UiFrameOutput {
                paint_jobs: self.cached_paint_jobs.clone(),
                screen_descriptor: clone_screen_descriptor(cached_sd),
                user_cmd_bufs: Vec::new(),
                textures_to_free: Vec::new(),
            };
        }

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
            size_in_pixels: target_size,
            pixels_per_point: full_output.pixels_per_point.max(0.5),
        };

        let user_cmd_bufs =
            self.renderer
                .update_buffers(device, queue, encoder, &paint_jobs, &screen_descriptor);

        let textures_to_free: Vec<egui::TextureId> = textures_delta.free.drain().collect();

        self.last_refresh = Some(now);
        self.cached_paint_jobs = paint_jobs.clone();
        self.cached_screen_descriptor = Some(clone_screen_descriptor(&screen_descriptor));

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn throttle_logic_skips_within_interval_and_wakes_on_events_or_force() {
        let t0 = Instant::now();
        // First refresh always runs when last_refresh is None
        assert!(should_refresh_ui(None, t0, Some(100), false, false, false));

        // 2ms later at 100 Hz (10ms interval) -> skip
        let t_2ms = t0 + Duration::from_millis(2);
        assert!(!should_refresh_ui(
            Some(t0),
            t_2ms,
            Some(100),
            false,
            false,
            false
        ));

        // Input event, force_refresh, or size change -> immediate refresh
        assert!(should_refresh_ui(
            Some(t0),
            t_2ms,
            Some(100),
            false,
            true,
            false
        ));
        assert!(should_refresh_ui(
            Some(t0),
            t_2ms,
            Some(100),
            true,
            false,
            false
        ));
        assert!(should_refresh_ui(
            Some(t0),
            t_2ms,
            Some(100),
            false,
            false,
            true
        ));

        // 11ms later -> interval elapsed -> refresh
        let t_11ms = t0 + Duration::from_millis(11);
        assert!(should_refresh_ui(
            Some(t0),
            t_11ms,
            Some(100),
            false,
            false,
            false
        ));

        // None or 0 Hz -> unthrottled
        assert!(should_refresh_ui(
            Some(t0),
            t_2ms,
            None,
            false,
            false,
            false
        ));
        assert!(should_refresh_ui(
            Some(t0),
            t_2ms,
            Some(0),
            false,
            false,
            false
        ));
    }
}
