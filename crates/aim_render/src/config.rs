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

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct CrosshairBuilderConfig {
    pub dot: bool,
    pub dot_size_px: f32,
    pub dot_opacity: f32,
    pub inner_enabled: bool,
    pub length_px: f32,
    pub thickness_px: f32,
    pub center_gap_px: f32,
    pub t_style: bool,
    pub outer_enabled: bool,
    pub outer_length_px: f32,
    pub outer_thickness_px: f32,
    pub outer_gap_px: f32,
    pub outline_enabled: bool,
    pub outline_thickness_px: f32,
    pub outline_opacity: f32,
    pub circle_enabled: bool,
    pub circle_radius_px: f32,
    pub circle_thickness_px: f32,
    pub color: [f32; 4],
    pub dynamic_error_gap_px: f32,
    #[serde(skip_serializing)]
    pub inner_length_px: f32,
    #[serde(skip_serializing)]
    pub inner_thickness_px: f32,
    #[serde(skip_serializing)]
    pub inner_gap_px: f32,
}

#[derive(Debug, Default, Deserialize)]
struct RawCrosshairBuilderConfig {
    dot: Option<bool>,
    dot_size_px: Option<f32>,
    dot_opacity: Option<f32>,
    inner_enabled: Option<bool>,
    length_px: Option<f32>,
    thickness_px: Option<f32>,
    center_gap_px: Option<f32>,
    t_style: Option<bool>,
    outer_enabled: Option<bool>,
    outer_length_px: Option<f32>,
    outer_thickness_px: Option<f32>,
    outer_gap_px: Option<f32>,
    outline_enabled: Option<bool>,
    outline_thickness_px: Option<f32>,
    outline_opacity: Option<f32>,
    circle_enabled: Option<bool>,
    circle_radius_px: Option<f32>,
    circle_thickness_px: Option<f32>,
    color: Option<[Option<f32>; 4]>,
    dynamic_error_gap_px: Option<f32>,
    inner_length_px: Option<f32>,
    inner_thickness_px: Option<f32>,
    inner_gap_px: Option<f32>,
}

impl<'de> Deserialize<'de> for CrosshairBuilderConfig {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let raw = RawCrosshairBuilderConfig::deserialize(deserializer)?;
        let def = Self::default();
        let sanitize = |v: Option<f32>, fallback: f32| -> f32 {
            match v {
                Some(x) if x.is_finite() => x,
                _ => fallback,
            }
        };

        let mut length_px = sanitize(raw.length_px, def.length_px).max(0.0).round();
        let mut thickness_px = sanitize(raw.thickness_px, def.thickness_px).clamp(0.5, 16.0);
        thickness_px = (thickness_px * 2.0).round() * 0.5;
        let mut center_gap_px = sanitize(raw.center_gap_px, def.center_gap_px)
            .clamp(-20.0, 64.0)
            .round();

        // C3 migration: legacy configs with inner_length_px > 0 copy into base inner lines.
        let legacy_inner_len = sanitize(raw.inner_length_px, 0.0).max(0.0).round();
        if legacy_inner_len > 0.0 {
            length_px = legacy_inner_len;
            let legacy_inner_t = sanitize(raw.inner_thickness_px, thickness_px);
            if legacy_inner_t > 0.0 {
                thickness_px = (legacy_inner_t.clamp(0.5, 16.0) * 2.0).round() * 0.5;
            }
            center_gap_px = sanitize(raw.inner_gap_px, center_gap_px)
                .clamp(-20.0, 64.0)
                .round();
        }

        let outer_length_px = sanitize(raw.outer_length_px, def.outer_length_px)
            .max(0.0)
            .round();
        let outer_thickness_px = {
            let t = sanitize(raw.outer_thickness_px, def.outer_thickness_px);
            if t > 0.0 {
                (t.clamp(0.5, 16.0) * 2.0).round() * 0.5
            } else {
                0.0
            }
        };
        let outer_gap_px = sanitize(raw.outer_gap_px, def.outer_gap_px)
            .clamp(-20.0, 64.0)
            .round();

        let outline_opacity = sanitize(raw.outline_opacity, def.outline_opacity).clamp(0.0, 1.0);
        let outline_thickness_px = sanitize(raw.outline_thickness_px, def.outline_thickness_px)
            .clamp(1.0, 4.0)
            .round();
        let circle_radius_px = sanitize(raw.circle_radius_px, def.circle_radius_px)
            .max(0.0)
            .round();
        let circle_thickness_px = raw
            .circle_thickness_px
            .filter(|v| v.is_finite() && *v > 0.0)
            .unwrap_or(thickness_px)
            .clamp(1.0, 6.0)
            .round();

        Ok(Self {
            dot: raw.dot.unwrap_or(def.dot),
            dot_size_px: sanitize(raw.dot_size_px, def.dot_size_px)
                .clamp(1.0, 24.0)
                .round(),
            dot_opacity: sanitize(raw.dot_opacity, def.dot_opacity).clamp(0.0, 1.0),
            inner_enabled: raw.inner_enabled.unwrap_or(length_px > 0.0),
            length_px,
            thickness_px,
            center_gap_px,
            t_style: raw.t_style.unwrap_or(def.t_style),
            outer_enabled: raw.outer_enabled.unwrap_or(outer_length_px > 0.0),
            outer_length_px,
            outer_thickness_px,
            outer_gap_px,
            outline_enabled: raw.outline_enabled.unwrap_or(outline_opacity > 0.001),
            outline_thickness_px,
            outline_opacity,
            circle_enabled: raw.circle_enabled.unwrap_or(circle_radius_px > 0.5),
            circle_radius_px,
            circle_thickness_px,
            color: match raw.color {
                Some(arr) => std::array::from_fn(|i| match arr[i] {
                    Some(v) if v.is_finite() => v.clamp(0.0, 1.0),
                    _ => def.color[i],
                }),
                None => def.color,
            },
            dynamic_error_gap_px: sanitize(raw.dynamic_error_gap_px, def.dynamic_error_gap_px)
                .max(0.0)
                .round(),
            inner_length_px: 0.0,
            inner_thickness_px: 0.0,
            inner_gap_px: 0.0,
        })
    }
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
            dot_opacity: 1.0,
            inner_enabled: true,
            length_px: default_ch_length_px(),
            thickness_px: default_ch_thickness_px(),
            center_gap_px: default_ch_gap_px(),
            t_style: false,
            outer_enabled: false,
            outer_length_px: 0.0,
            outer_thickness_px: 0.0,
            outer_gap_px: 0.0,
            outline_enabled: false,
            outline_thickness_px: 1.0,
            outline_opacity: 0.0,
            circle_enabled: false,
            circle_radius_px: 0.0,
            circle_thickness_px: 2.0,
            color: default_ch_color(),
            dynamic_error_gap_px: 0.0,
            inner_length_px: 0.0,
            inner_thickness_px: 0.0,
            inner_gap_px: 0.0,
        }
    }
}

impl From<CrosshairStyle> for CrosshairBuilderConfig {
    fn from(s: CrosshairStyle) -> Self {
        Self {
            dot: s.dot,
            dot_size_px: s.thickness_px,
            inner_enabled: s.size_px > 0.0,
            length_px: s.size_px,
            thickness_px: s.thickness_px,
            center_gap_px: s.gap_px,
            color: s.color,
            circle_thickness_px: s.thickness_px.max(1.0),
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CrosshairQuadSpec {
    pub cx: f32,
    pub cy: f32,
    pub half_w: f32,
    pub half_h: f32,
    pub color: [f32; 4],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CrosshairCircleSpec {
    pub cx: f32,
    pub cy: f32,
    pub radius: f32,
    pub half_thick: f32,
    pub outline_thickness: f32,
    pub outline_opacity: f32,
    pub color: [f32; 4],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CrosshairDotSpec {
    pub cx: f32,
    pub cy: f32,
    pub radius: f32,
    pub outline_thickness: f32,
    pub outline_opacity: f32,
    pub color: [f32; 4],
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct CrosshairGeometry {
    pub quads: Vec<CrosshairQuadSpec>,
    pub circle: Option<CrosshairCircleSpec>,
    pub dot: Option<CrosshairDotSpec>,
}

#[allow(clippy::too_many_arguments)]
fn push_arm_quads(
    quads: &mut Vec<CrosshairQuadSpec>,
    cx: f32,
    cy: f32,
    scale: f32,
    arm_len_px: f32,
    thickness_px: f32,
    gap_px: f32,
    t_style: bool,
    outline_op: f32,
    outline_t_px: f32,
    color: [f32; 4],
) {
    if !arm_len_px.is_finite() || arm_len_px <= 0.0 {
        return;
    }
    let half_thick = (thickness_px * 0.5 * scale).max(0.5 * scale.min(1.0));
    let half_len = arm_len_px * 0.5 * scale;
    let offset = gap_px * scale + half_len;

    let mut arm_rects = Vec::with_capacity(4);
    arm_rects.push([cx - offset, cy, half_len, half_thick]);
    arm_rects.push([cx + offset, cy, half_len, half_thick]);
    if !t_style {
        arm_rects.push([cx, cy - offset, half_thick, half_len]);
    }
    arm_rects.push([cx, cy + offset, half_thick, half_len]);

    if outline_op > 0.001 {
        let pad = outline_t_px * scale;
        let outline_col = [0.0, 0.0, 0.0, outline_op * color[3].clamp(0.0, 1.0)];
        for rect in &arm_rects {
            quads.push(CrosshairQuadSpec {
                cx: rect[0],
                cy: rect[1],
                half_w: rect[2] + pad,
                half_h: rect[3] + pad,
                color: outline_col,
            });
        }
    }
    for rect in arm_rects {
        quads.push(CrosshairQuadSpec {
            cx: rect[0],
            cy: rect[1],
            half_w: rect[2],
            half_h: rect[3],
            color,
        });
    }
}

/// Computes pixel-exact crosshair geometry shared by the GPU overlay and egui preview.
pub fn build_crosshair_geometry(
    ch: CrosshairBuilderConfig,
    cx: f32,
    cy: f32,
    scale: f32,
) -> CrosshairGeometry {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let sanitize_nonneg = |v: f32| if v.is_finite() { v.max(0.0) } else { 0.0 };
    let sanitize_gap = |v: f32| {
        if v.is_finite() {
            v.clamp(-20.0, 64.0)
        } else {
            0.0
        }
    };

    let base_thick = if ch.thickness_px.is_finite() && ch.thickness_px > 0.0 {
        ch.thickness_px
    } else {
        2.0
    };
    let outline_op = if ch.outline_enabled && ch.outline_opacity.is_finite() {
        ch.outline_opacity.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let outline_t = if ch.outline_thickness_px.is_finite() && ch.outline_thickness_px > 0.0 {
        ch.outline_thickness_px.clamp(0.5, 8.0)
    } else {
        1.0
    };
    let bloom = sanitize_nonneg(ch.dynamic_error_gap_px);
    let color = [
        ch.color[0].clamp(0.0, 1.0),
        ch.color[1].clamp(0.0, 1.0),
        ch.color[2].clamp(0.0, 1.0),
        ch.color[3].clamp(0.0, 1.0),
    ];

    let mut geom = CrosshairGeometry::default();

    let legacy_inner_len = sanitize_nonneg(ch.inner_length_px);
    if legacy_inner_len > 0.0 {
        let inner_thick = if ch.inner_thickness_px.is_finite() && ch.inner_thickness_px > 0.0 {
            ch.inner_thickness_px
        } else {
            base_thick
        };
        let inner_gap = sanitize_gap(ch.inner_gap_px) + bloom;
        push_arm_quads(
            &mut geom.quads,
            cx,
            cy,
            scale,
            legacy_inner_len,
            inner_thick,
            inner_gap,
            ch.t_style,
            outline_op,
            outline_t,
            color,
        );
    } else if ch.inner_enabled {
        let arm_len = sanitize_nonneg(ch.length_px);
        let base_gap = sanitize_gap(ch.center_gap_px) + bloom;
        push_arm_quads(
            &mut geom.quads,
            cx,
            cy,
            scale,
            arm_len,
            base_thick,
            base_gap,
            ch.t_style,
            outline_op,
            outline_t,
            color,
        );
    }

    if ch.outer_enabled {
        let outer_len = sanitize_nonneg(ch.outer_length_px);
        if outer_len > 0.0 {
            let outer_thick = if ch.outer_thickness_px.is_finite() && ch.outer_thickness_px > 0.0 {
                ch.outer_thickness_px
            } else {
                base_thick
            };
            let outer_gap = sanitize_gap(ch.outer_gap_px) + bloom;
            push_arm_quads(
                &mut geom.quads,
                cx,
                cy,
                scale,
                outer_len,
                outer_thick,
                outer_gap,
                ch.t_style,
                outline_op,
                outline_t,
                color,
            );
        }
    }

    if ch.circle_enabled && ch.circle_radius_px.is_finite() && ch.circle_radius_px > 0.5 {
        let circle_t = if ch.circle_thickness_px.is_finite() && ch.circle_thickness_px > 0.0 {
            ch.circle_thickness_px
        } else {
            base_thick
        };
        geom.circle = Some(CrosshairCircleSpec {
            cx,
            cy,
            radius: ch.circle_radius_px * scale,
            half_thick: (circle_t * 0.5 * scale).max(0.5 * scale.min(1.0)),
            outline_thickness: outline_t * scale,
            outline_opacity: outline_op,
            color,
        });
    }

    if ch.dot {
        let dot_size = if ch.dot_size_px.is_finite() && ch.dot_size_px > 0.0 {
            ch.dot_size_px
        } else {
            base_thick.max(1.0)
        };
        let dot_op = if ch.dot_opacity.is_finite() {
            ch.dot_opacity.clamp(0.0, 1.0)
        } else {
            1.0
        };
        if dot_op > 0.001 {
            geom.dot = Some(CrosshairDotSpec {
                cx,
                cy,
                radius: (dot_size * 0.5 * scale).max(0.5 * scale.min(1.0)),
                outline_thickness: outline_t * scale,
                outline_opacity: outline_op,
                color: [color[0], color[1], color[2], color[3] * dot_op],
            });
        }
    }

    geom
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct HitmarkerState {
    pub alpha: f32,
    pub color: [f32; 4],
    pub scale: f32,
}

impl Default for HitmarkerState {
    fn default() -> Self {
        Self {
            alpha: 0.0,
            color: [1.0, 1.0, 1.0, 1.0],
            scale: 1.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ShotVisionOverlay {
    pub screen_norm: [f32; 2],
    pub style: u8,
    pub color: [f32; 4],
}

impl Default for ShotVisionOverlay {
    fn default() -> Self {
        Self {
            screen_norm: [0.5, 0.5],
            style: 0,
            color: [0.25, 0.95, 1.0, 0.95],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WeaponHand {
    #[default]
    Right,
    Left,
}

impl WeaponHand {
    pub fn toggled(self) -> Self {
        match self {
            Self::Right => Self::Left,
            Self::Left => Self::Right,
        }
    }

    pub fn sign_x(self) -> f32 {
        match self {
            Self::Right => 1.0,
            Self::Left => -1.0,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Right => "Right",
            Self::Left => "Left",
        }
    }
}

/// Cosmetic finish for the first-person gun. `Stock` is the original look.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WeaponSkin {
    #[default]
    Stock,
    Carbon,
    GoldRush,
    ArcticCamo,
    NeonPulse,
    Ember,
    Prism,
}

impl WeaponSkin {
    pub const ALL: [Self; 7] = [
        Self::Stock,
        Self::Carbon,
        Self::GoldRush,
        Self::ArcticCamo,
        Self::NeonPulse,
        Self::Ember,
        Self::Prism,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stock => "stock",
            Self::Carbon => "carbon",
            Self::GoldRush => "gold_rush",
            Self::ArcticCamo => "arctic_camo",
            Self::NeonPulse => "neon_pulse",
            Self::Ember => "ember",
            Self::Prism => "prism",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Stock => "Stock",
            Self::Carbon => "Carbon",
            Self::GoldRush => "Gold Rush",
            Self::ArcticCamo => "Arctic Camo",
            Self::NeonPulse => "Neon Pulse",
            Self::Ember => "Ember",
            Self::Prism => "Prism",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        let norm = s.trim().to_ascii_lowercase().replace(['-', ' '], "_");
        let norm = match norm.as_str() {
            "default" | "none" => "stock",
            "gold" => "gold_rush",
            "camo" | "arctic" => "arctic_camo",
            "neon" => "neon_pulse",
            other => other,
        }
        .to_string();
        Self::ALL.into_iter().find(|k| k.as_str() == norm)
    }

    /// Shader inputs: `[frame, metal, accent, misc]`.
    /// frame: rgb + pattern id (0 = untouched stock look).
    /// metal: rgb + how far slide/barrel blend toward it.
    /// accent: rgb + glow strength. misc: x = time (s), y = pattern scale.
    pub fn shader_params(self, time_secs: f32) -> [[f32; 4]; 4] {
        let t = if time_secs.is_finite() {
            time_secs.rem_euclid(3600.0)
        } else {
            0.0
        };
        let (frame, metal, accent, scale) = match self {
            Self::Stock => ([0.0, 0.0, 0.0, 0.0], [0.0; 4], [0.0; 4], 0.0),
            Self::Carbon => (
                [0.10, 0.105, 0.115, 1.0],
                [0.20, 0.21, 0.23, 0.9],
                [0.0; 4],
                55.0,
            ),
            Self::GoldRush => (
                [0.09, 0.06, 0.045, 2.0],
                [1.0, 0.74, 0.30, 1.0],
                [1.0, 0.80, 0.40, 0.0],
                0.0,
            ),
            Self::ArcticCamo => (
                [0.86, 0.89, 0.93, 3.0],
                [0.62, 0.66, 0.72, 0.85],
                [0.0; 4],
                9.0,
            ),
            Self::NeonPulse => (
                [0.05, 0.05, 0.09, 4.0],
                [0.12, 0.12, 0.18, 0.9],
                [0.10, 0.95, 1.0, 1.3],
                14.0,
            ),
            Self::Ember => (
                [0.06, 0.05, 0.05, 5.0],
                [0.22, 0.17, 0.15, 0.85],
                [1.0, 0.38, 0.06, 1.4],
                18.0,
            ),
            Self::Prism => (
                [0.75, 0.75, 0.75, 6.0],
                [0.85, 0.85, 0.9, 0.55],
                [0.0; 4],
                6.0,
            ),
        };
        [frame, metal, accent, [t, scale, 0.0, 0.0]]
    }
}

impl std::fmt::Display for WeaponSkin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct WeaponViewmodelState {
    pub visible: bool,
    pub hand: WeaponHand,
    pub recoil: f32,
    pub sway: [f32; 2],
    pub ads_blend: f32,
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
    #[serde(default)]
    pub weapon_hand: WeaponHand,
    #[serde(default = "default_true_bool")]
    pub show_weapon: bool,
    #[serde(default)]
    pub weapon_skin: WeaponSkin,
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
fn default_true_bool() -> bool {
    true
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
            weapon_hand: WeaponHand::Right,
            show_weapon: true,
            weapon_skin: WeaponSkin::Stock,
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
        let (center, radius) = match target.collider {
            Collider::Sphere { center, radius } => (center, radius),
            Collider::Capsule { a, b, radius } => ((a + b) * 0.5, radius),
            Collider::Aabb { .. } => return None,
        };
        if !center.is_finite() || !radius.is_finite() || radius <= 0.0 {
            return None;
        }
        let base_color = if let Some(tint) = target.mesh_tint {
            [tint[0], tint[1], tint[2]]
        } else if target.is_anchor {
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
    Pill = 2,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct TargetComputeMeta {
    pub mesh_kind: u32,
    pub yaw_bits: u32,
    pub head_flash_bits: u32,
    pub health_ratio_bits: u32,
    pub pill_half_len_bits: u32,
    pub _pad0: u32,
    pub _pad1: u32,
    pub _pad2: u32,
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
    pub target_pill_half_lengths: &'a [f32],
    pub impulses: &'a [HitEffectEvent],
    pub crosshair_override: Option<CrosshairBuilderConfig>,
    pub cosmetics_override: Option<ArenaTargetCosmetics>,
    pub post_processing_fx: Option<bool>,
    pub arena_bounds: Option<([f32; 3], [f32; 3])>,
    pub world_brushes: Option<&'a [aim_core::formats::BrushMesh]>,
    pub hitmarker: Option<HitmarkerState>,
    pub shot_vision: Option<ShotVisionOverlay>,
    pub viewmodel: Option<WeaponViewmodelState>,
    pub ui_max_hz: Option<u32>,
    pub ui_force_refresh: bool,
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

#[cfg(test)]
mod tests {
    use super::*;
    use glam::DVec3;

    #[test]
    fn target_render_instance_accepts_capsule_collider() {
        let ts = TargetState {
            id: 42,
            collider: Collider::Capsule {
                a: DVec3::new(1.0, 1.0, -8.0),
                b: DVec3::new(1.0, 2.0, -8.0),
                radius: 0.3,
            },
            hit_flash_secs: HIT_FLASH_DURATION_SECS * 0.25,
            ..TargetState::default()
        };
        let inst = TargetRenderInstance::from_target_state(&ts).expect("capsule should map");
        assert!((inst.center_radius[0] - 1.0).abs() < 1e-6);
        assert!((inst.center_radius[1] - 1.5).abs() < 1e-6);
        assert!((inst.center_radius[2] - (-8.0)).abs() < 1e-6);
        assert!((inst.center_radius[3] - 0.3).abs() < 1e-6);
        assert!((inst.color_flash[3] - 0.25).abs() < 1e-5);
    }

    #[test]
    fn weapon_skins_parse_round_trip_and_stock_is_untouched() {
        for skin in WeaponSkin::ALL {
            assert_eq!(WeaponSkin::parse(skin.as_str()), Some(skin));
            assert_eq!(WeaponSkin::parse(&skin.label().to_uppercase()), Some(skin));
        }
        assert_eq!(WeaponSkin::parse("gold"), Some(WeaponSkin::GoldRush));
        assert_eq!(WeaponSkin::parse("neon-pulse"), Some(WeaponSkin::NeonPulse));
        assert_eq!(WeaponSkin::parse("nope"), None);

        // Stock leaves the shader on its original path (pattern 0, no blends or glow).
        let stock = WeaponSkin::Stock.shader_params(12.0);
        assert_eq!(stock[0][3], 0.0);
        assert_eq!(stock[1][3], 0.0);
        assert_eq!(stock[2][3], 0.0);

        // Every other skin has its own pattern id and valid colours.
        let mut ids: Vec<i32> = WeaponSkin::ALL[1..]
            .iter()
            .map(|s| s.shader_params(0.0)[0][3] as i32)
            .collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), WeaponSkin::ALL.len() - 1);
        for skin in WeaponSkin::ALL {
            let p = skin.shader_params(f32::NAN);
            assert!(p.iter().flatten().all(|v| v.is_finite()), "{skin}");
            for rgb in &p[..3] {
                assert!(rgb[..3].iter().all(|c| (0.0..=1.0).contains(c)), "{skin}");
            }
        }
    }

    #[test]
    fn old_cosmetics_json_loads_with_stock_skin() {
        let c: ArenaTargetCosmetics = serde_json::from_str("{\"show_weapon\": true}").unwrap();
        assert_eq!(c.weapon_skin, WeaponSkin::Stock);
        let c = ArenaTargetCosmetics {
            weapon_skin: WeaponSkin::Ember,
            ..ArenaTargetCosmetics::default()
        };
        let back: ArenaTargetCosmetics =
            serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(back.weapon_skin, WeaponSkin::Ember);
    }

    #[test]
    fn crosshair_builder_clamps_out_of_range_and_non_finite_color_channels() {
        let parsed: CrosshairBuilderConfig =
            serde_json::from_str(r#"{"color":[1.5,-0.2,0.5,2.0]}"#).unwrap();
        assert_eq!(parsed.color, [1.0, 0.0, 0.5, 1.0]);

        let with_null: CrosshairBuilderConfig =
            serde_json::from_str(r#"{"color":[1.5,null,-0.2,0.8]}"#).unwrap();
        let def = CrosshairBuilderConfig::default().color;
        assert_eq!(with_null.color, [1.0, def[1], 0.0, 0.8]);
    }
}
