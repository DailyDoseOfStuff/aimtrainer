pub mod arena;
pub mod config;
pub mod memory;
pub mod renderer;
pub mod ui;

pub use config::{
    BackendPreference, CrosshairStyle, FrameEffects, HitEffectEvent, HitEffectKind,
    OffscreenEffectStep, OffscreenRenderReport, PresentModePreference, RenderError, RenderSnapshot,
    RenderTimings, RendererConfig, TargetComputeMeta, TargetMeshKind, TargetRenderInstance,
    VramStats,
};
pub use memory::{ProcessMemoryStats, query_process_memory_stats};
pub use renderer::Renderer;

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
