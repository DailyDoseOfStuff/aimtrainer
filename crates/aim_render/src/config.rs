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

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CrosshairBuilderConfig {
    #[serde(default)]
    pub dot: bool,
    #[serde(default = "default_dot_size_px")]
    pub dot_size_px: f32,
    #[serde(default = "default_ch_length_px")]
    pub length_px: f32,
    #[serde(default = "default_ch_thickness_px")]
    pub thickness_px: f32,
    #[serde(default = "default_ch_gap_px")]
    pub center_gap_px: f32,
    #[serde(default)]
    pub circle_radius_px: f32,
    #[serde(default)]
    pub outline_opacity: f32,
    #[serde(default = "default_ch_color")]
    pub color: [f32; 4],
}

fn default_dot_size_px() -> f32 {
    2.0
}
fn default_ch_length_px() -> f32 {
    6.0
}
fn default_ch_thickness_px() -> f32 {
    2.0
}
fn default_ch_gap_px() -> f32 {
    3.0
}
fn default_ch_color() -> [f32; 4] {
    [0.2, 1.0, 0.4, 1.0]
}

impl Default for CrosshairBuilderConfig {
    fn default() -> Self {
        Self {
            dot: false,
            dot_size_px: default_dot_size_px(),
            length_px: default_ch_length_px(),
            thickness_px: default_ch_thickness_px(),
            center_gap_px: default_ch_gap_px(),
            circle_radius_px: 0.0,
            outline_opacity: 0.0,
            color: default_ch_color(),
        }
    }
}

impl From<CrosshairStyle> for CrosshairBuilderConfig {
    fn from(s: CrosshairStyle) -> Self {
        Self {
            dot: s.dot,
            dot_size_px: s.thickness_px,
            length_px: s.size_px,
            thickness_px: s.thickness_px,
            center_gap_px: s.gap_px,
            circle_radius_px: 0.0,
            outline_opacity: 0.0,
            color: s.color,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ArenaTargetCosmetics {
    #[serde(default = "default_target_color")]
    pub target_color: [f32; 4],
    #[serde(default = "default_hit_target_color")]
    pub hit_target_color: [f32; 4],
    #[serde(default = "default_miss_target_color")]
    pub miss_target_color: [f32; 4],
    #[serde(default)]
    pub target_metallic: f32,
    #[serde(default = "default_target_smoothness")]
    pub target_smoothness: f32,
    #[serde(default = "default_one_f32")]
    pub healthbar_scale: f32,
    #[serde(default = "default_healthbar_opacity")]
    pub healthbar_opacity: f32,
    #[serde(default = "default_tint_one")]
    pub floor_tint: [f32; 4],
    #[serde(default = "default_tint_one")]
    pub wall_tint: [f32; 4],
    #[serde(default = "default_tint_one")]
    pub sky_tint: [f32; 4],
}

fn default_target_color() -> [f32; 4] {
    [0.95, 0.24, 0.22, 1.0]
}
fn default_hit_target_color() -> [f32; 4] {
    [1.0, 0.96, 0.82, 1.0]
}
fn default_miss_target_color() -> [f32; 4] {
    [1.0, 0.45, 0.25, 0.9]
}
fn default_target_smoothness() -> f32 {
    0.5
}
fn default_one_f32() -> f32 {
    1.0
}
fn default_healthbar_opacity() -> f32 {
    0.9
}
fn default_tint_one() -> [f32; 4] {
    [1.0, 1.0, 1.0, 1.0]
}

impl Default for ArenaTargetCosmetics {
    fn default() -> Self {
        Self {
            target_color: default_target_color(),
            hit_target_color: default_hit_target_color(),
            miss_target_color: default_miss_target_color(),
            target_metallic: 0.0,
            target_smoothness: default_target_smoothness(),
            healthbar_scale: 1.0,
            healthbar_opacity: default_healthbar_opacity(),
            floor_tint: default_tint_one(),
            wall_tint: default_tint_one(),
            sky_tint: default_tint_one(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LowLatencyRenderOptions {
    #[serde(default = "default_max_queued_frames")]
    pub max_queued_frames: u32,
    #[serde(default)]
    pub fps_limit: u32,
    #[serde(default)]
    pub post_processing_fx: bool,
}

fn default_max_queued_frames() -> u32 {
    1
}

impl Default for LowLatencyRenderOptions {
    fn default() -> Self {
        Self {
            max_queued_frames: 1,
            fps_limit: 0,
            post_processing_fx: false,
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
        Self::from_target_state_with_cosmetics(target, &ArenaTargetCosmetics::default())
    }

    pub fn from_target_state_with_cosmetics(
        target: &TargetState,
        cosmetics: &ArenaTargetCosmetics,
    ) -> Option<Self> {
        let Collider::Sphere { center, radius } = target.collider else {
            return None;
        };
        if !center.is_finite() || !radius.is_finite() || radius <= 0.0 {
            return None;
        }
        let base_color = if target.is_anchor {
            [0.24, 0.74, 0.98]
        } else {
            [
                cosmetics.target_color[0],
                cosmetics.target_color[1],
                cosmetics.target_color[2],
            ]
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
    pub health_ratio_bits: u32,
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
    pub target_head_flashes: &'a [f32],
    pub target_health_ratios: &'a [f32],
    pub impulses: &'a [HitEffectEvent],
    pub crosshair_override: Option<CrosshairBuilderConfig>,
    pub cosmetics_override: Option<ArenaTargetCosmetics>,
    pub post_processing_fx: Option<bool>,
    pub arena_bounds: Option<([f32; 3], [f32; 3])>,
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
