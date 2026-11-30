use crate::memory::ProcessMemoryStats;
use aim_core::hit::Collider;
use aim_core::scenario::{HIT_FLASH_DURATION_SECS, TargetState};
use serde::{Deserialize, Serialize};
use std::fmt;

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

impl TargetRenderInstance {
    pub fn from_target_state(target: &TargetState) -> Option<Self> {
        let Collider::Sphere { center, radius } = target.collider else {
            return None;
        };
        if !center.is_finite() || !radius.is_finite() || radius <= 0.0 {
            return None;
        }
        let base_color = if target.is_anchor {
            [0.24, 0.74, 0.98]
        } else {
            [0.95, 0.24, 0.22]
        };
        let flash = if target.hit_flash_secs.is_finite() && HIT_FLASH_DURATION_SECS > 0.0 {
            (target.hit_flash_secs / HIT_FLASH_DURATION_SECS).clamp(0.0, 1.0)
        } else {
            0.0
        };
        Some(Self {
            center_radius: [
                center.x as f32,
                center.y as f32,
                center.z as f32,
                radius as f32,
            ],
            color_flash: [base_color[0], base_color[1], base_color[2], flash],
        })
    }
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
    pub gpu_vram_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct VramStats {
    pub static_geometry_bytes: u64,
    pub target_buffers_bytes: u64,
    pub particle_buffers_bytes: u64,
    pub uniform_bytes: u64,
    pub render_target_bytes: u64,
    pub total_bytes: u64,
}

#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TargetMeshKind {
    #[default]
    Sphere = 0,
    Humanoid = 1,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct TargetComputeMeta {
    pub mesh_kind: u32,
    pub yaw_bits: u32,
    pub head_flash_bits: u32,
    pub _pad: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HitEffectKind {
    #[default]
    Hit,
    Miss,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct HitEffectEvent {
    /// `xyz` = world impact or tracer origin, `w` = `1.0` (hit) or `2.0` (miss).
    pub origin_kind: [f32; 4],
    /// `xyz` = surface normal (hit) or ray direction (miss), `w` = tracer length / impulse power.
    pub dir_power: [f32; 4],
    /// Linear RGBA spark/tracer color.
    pub color: [f32; 4],
}

impl HitEffectEvent {
    pub fn hit(pos: glam::Vec3, normal: glam::Vec3, color: [f32; 4]) -> Self {
        let n = if normal.length_squared() > 1e-6 {
            normal.normalize()
        } else {
            glam::Vec3::Z
        };
        Self {
            origin_kind: [pos.x, pos.y, pos.z, 1.0],
            dir_power: [n.x, n.y, n.z, 1.0],
            color,
        }
    }

    pub fn miss(origin: glam::Vec3, dir: glam::Vec3, tracer_len: f32, color: [f32; 4]) -> Self {
        let d = if dir.length_squared() > 1e-6 {
            dir.normalize()
        } else {
            glam::Vec3::NEG_Z
        };
        Self {
            origin_kind: [origin.x, origin.y, origin.z, 2.0],
            dir_power: [d.x, d.y, d.z, tracer_len.max(0.1)],
            color,
        }
    }

    pub fn kind(&self) -> HitEffectKind {
        if self.origin_kind[3] < 1.5 {
            HitEffectKind::Hit
        } else {
            HitEffectKind::Miss
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct FrameEffects<'a> {
    pub dt_secs: f32,
    pub target_kinds: &'a [TargetMeshKind],
    pub target_yaws_rad: &'a [f32],
    pub impulses: &'a [HitEffectEvent],
}

#[derive(Debug, Clone, Copy)]
pub struct OffscreenEffectStep<'a> {
    pub snapshot: RenderSnapshot<'a>,
    pub effects: FrameEffects<'a>,
}

#[derive(Debug, Clone)]
pub struct OffscreenRenderReport {
    pub frames: Vec<Vec<u8>>,
    pub vram_stats: VramStats,
    pub process_memory: ProcessMemoryStats,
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
    InvalidDimensions { width: u32, height: u32 },
    BufferMap(String),
    Poll(String),
    StubUnimplemented,
}

impl From<wgpu::CreateSurfaceError> for RenderError {
    fn from(err: wgpu::CreateSurfaceError) -> Self {
        Self::CreateSurface(err)
    }
}

impl From<wgpu::RequestDeviceError> for RenderError {
    fn from(err: wgpu::RequestDeviceError) -> Self {
        Self::RequestDevice(err)
    }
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
            Self::InvalidDimensions { width, height } => {
                write!(f, "invalid render target dimensions: {width}x{height}")
            }
            Self::BufferMap(msg) => write!(f, "failed to map readback buffer: {msg}"),
            Self::Poll(msg) => write!(f, "failed to poll wgpu device: {msg}"),
            Self::StubUnimplemented => f.write_str("aim_render renderer is unimplemented"),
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
