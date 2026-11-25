use serde::{Deserialize, Serialize};
use std::fmt;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackendPreference {
    #[default]
    Auto,
    Dx12,
    Vulkan,
}

impl BackendPreference {
    pub fn to_wgpu_backends(self) -> wgpu::Backends {
        match self {
            Self::Auto => wgpu::Backends::DX12 | wgpu::Backends::VULKAN,
            Self::Dx12 => wgpu::Backends::DX12,
            Self::Vulkan => wgpu::Backends::VULKAN,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PresentModePreference {
    #[default]
    Immediate,
    Mailbox,
    Fifo,
}

impl PresentModePreference {
    pub fn to_wgpu(self) -> wgpu::PresentMode {
        match self {
            Self::Immediate => wgpu::PresentMode::Immediate,
            Self::Mailbox => wgpu::PresentMode::Mailbox,
            Self::Fifo => wgpu::PresentMode::Fifo,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RendererConfig {
    pub backend: BackendPreference,
    pub present_mode: PresentModePreference,
    pub max_frame_latency: u32,
    pub force_fallback_adapter: bool,
}

impl Default for RendererConfig {
    fn default() -> Self {
        Self {
            backend: BackendPreference::Auto,
            present_mode: PresentModePreference::Immediate,
            max_frame_latency: 1,
            force_fallback_adapter: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CrosshairStyle {
    pub size_px: f32,
    pub thickness_px: f32,
    pub gap_px: f32,
    pub dot: bool,
    pub color: [f32; 4],
}

impl Default for CrosshairStyle {
    fn default() -> Self {
        Self {
            size_px: 6.0,
            thickness_px: 2.0,
            gap_px: 3.0,
            dot: false,
            color: [0.2, 1.0, 0.4, 1.0],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct TargetRenderInstance {
    pub center_radius: [f32; 4],
    pub color_flash: [f32; 4],
}

#[derive(Debug, Clone, Copy)]
pub struct RenderSnapshot<'a> {
    pub view_proj: glam::Mat4,
    pub targets: &'a [TargetRenderInstance],
    pub crosshair: CrosshairStyle,
    pub hitmarker_alpha: f32,
    pub show_crosshair: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RenderTimings {
    pub encode_submit_ns: u64,
    pub suboptimal: bool,
}

#[derive(Debug)]
pub enum RenderError {
    AdapterNotFound,
    CreateSurface(wgpu::CreateSurfaceError),
    RequestDevice(wgpu::RequestDeviceError),
    SurfaceOutdated,
    SurfaceLost,
    SurfaceTimeout,
    SurfaceOccluded,
    SurfaceValidation,
    StubUnimplemented,
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::AdapterNotFound => f.write_str("no compatible GPU adapter found"),
            Self::CreateSurface(err) => write!(f, "failed to create wgpu surface: {err}"),
            Self::RequestDevice(err) => write!(f, "failed to request wgpu device: {err}"),
            Self::SurfaceOutdated => f.write_str("swapchain surface outdated"),
            Self::SurfaceLost => f.write_str("swapchain surface lost"),
            Self::SurfaceTimeout => f.write_str("swapchain surface acquire timed out"),
            Self::SurfaceOccluded => f.write_str("swapchain surface occluded"),
            Self::SurfaceValidation => f.write_str("swapchain surface validation error"),
            Self::StubUnimplemented => f.write_str("aim_render renderer is an M1 stub"),
        }
    }
}

impl std::error::Error for RenderError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::CreateSurface(err) => Some(err),
            Self::RequestDevice(err) => Some(err),
            _ => None,
        }
    }
}

/// M1 stub for the M2 `wgpu` + `egui` low-latency renderer.
pub struct Renderer {
    adapter_info: wgpu::AdapterInfo,
    present_mode: wgpu::PresentMode,
}

impl Renderer {
    pub fn new(
        _window: Arc<winit::window::Window>,
        _config: RendererConfig,
    ) -> Result<Self, RenderError> {
        let _ = egui_wgpu::RendererOptions::default();
        let _ = egui_winit::State::new(
            egui::Context::default(),
            egui::ViewportId::ROOT,
            &_window,
            None,
            None,
            None,
        );
        let _ = pollster::block_on(async { 0_u8 });
        Err(RenderError::StubUnimplemented)
    }

    pub fn resize(&mut self, _width: u32, _height: u32) {}

    pub fn adapter_info(&self) -> &wgpu::AdapterInfo {
        &self.adapter_info
    }

    pub fn active_present_mode(&self) -> wgpu::PresentMode {
        self.present_mode
    }

    pub fn render(
        &mut self,
        _snapshot: &RenderSnapshot<'_>,
        _ui_callback: impl FnMut(&egui::Context),
    ) -> Result<RenderTimings, RenderError> {
        Err(RenderError::StubUnimplemented)
    }

    pub fn render_offscreen_test(
        _width: u32,
        _height: u32,
        _snapshot: &RenderSnapshot<'_>,
        _force_warp: bool,
    ) -> Result<Vec<u8>, RenderError> {
        Err(RenderError::StubUnimplemented)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn m1_wgpu_instance_and_egui_link_smoke() {
        let enabled = wgpu::Instance::enabled_backend_features();
        assert!(enabled.contains(wgpu::Backends::DX12));
        assert!(enabled.contains(wgpu::Backends::VULKAN));

        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let _wgsl = instance.wgsl_language_features();

        let target = TargetRenderInstance {
            center_radius: [0.0, 1.6, -10.0, 0.38],
            color_flash: [1.0, 0.2, 0.2, 0.0],
        };
        assert_eq!(bytemuck::bytes_of(&target).len(), 32);

        let ctx = egui::Context::default();
        assert!(ctx.memory(|_| true));
    }
}
