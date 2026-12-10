use glam::{DVec3, Mat4, Vec3};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::str::FromStr;

use crate::hit::Ray;
use crate::sensitivity::{APP_YAW_DEG_PER_COUNT, SensitivityConfig};

pub const MAX_PITCH_RAD: f64 = 89.0 * std::f64::consts::PI / 180.0;
pub const REFERENCE_ASPECT_16_9: f64 = 16.0 / 9.0;
pub const REFERENCE_ASPECT_4_3: f64 = 4.0 / 3.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FilmsScale {
    Hml,
    Vml,
    Dml,
    FourByThree,
    SixteenByNineLock,
    SixteenByNineFill,
    SixteenByNineInscribe,
    SixteenByNineStretch,
}

impl FilmsScale {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Hml => "hML",
            Self::Vml => "vML",
            Self::Dml => "dML",
            Self::FourByThree => "4ML3",
            Self::SixteenByNineLock => "16ML9",
            Self::SixteenByNineFill => "16MF9",
            Self::SixteenByNineInscribe => "16MI9",
            Self::SixteenByNineStretch => "16MS9",
        }
    }
}

impl FromStr for FilmsScale {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "hml" => Ok(Self::Hml),
            "vml" => Ok(Self::Vml),
            "dml" => Ok(Self::Dml),
            "4ml3" => Ok(Self::FourByThree),
            "16ml9" => Ok(Self::SixteenByNineLock),
            "16mf9" => Ok(Self::SixteenByNineFill),
            "16mi9" => Ok(Self::SixteenByNineInscribe),
            "16ms9" => Ok(Self::SixteenByNineStretch),
            _ => Err(format!("unknown FILMS scale '{s}'")),
        }
    }
}

impl fmt::Display for FilmsScale {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ResolvedFov {
    pub hfov_deg: f64,
    pub vfov_deg: f64,
    pub stretch_x: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FilmsFov {
    pub value_deg: f64,
    pub scale: FilmsScale,
}

impl FilmsFov {
    pub fn new(value_deg: f64, scale: FilmsScale) -> Result<Self, String> {
        if !value_deg.is_finite() || value_deg <= 0.0 || value_deg >= 180.0 {
            return Err(format!(
                "invalid FILMS FOV angle {value_deg}: must be finite and in (0, 180)"
            ));
        }
        Ok(Self { value_deg, scale })
    }

    pub fn parse(spec: &str) -> Result<Self, String> {
        let mut parts = spec.split_whitespace();
        let angle_str = parts
            .next()
            .ok_or_else(|| format!("empty FILMS FOV spec '{spec}'"))?;
        let scale_str = parts
            .next()
            .ok_or_else(|| format!("missing FILMS scale in '{spec}'"))?;
        if parts.next().is_some() {
            return Err(format!("unexpected trailing tokens in FILMS spec '{spec}'"));
        }
        let value_deg = angle_str
            .parse::<f64>()
            .map_err(|_| format!("invalid FILMS angle '{angle_str}'"))?;
        let scale = FilmsScale::from_str(scale_str)?;
        Self::new(value_deg, scale)
    }

    pub fn resolve(&self, aspect: f64) -> ResolvedFov {
        let safe_fov =
            if self.value_deg.is_finite() && self.value_deg > 0.0 && self.value_deg < 180.0 {
                self.value_deg
            } else {
                103.0
            };
        let a = if aspect.is_finite() && aspect > 0.01 {
            aspect
        } else {
            REFERENCE_ASPECT_16_9
        };
        let half_tan = (safe_fov.to_radians() * 0.5).tan();
        let lock_h = || (safe_fov, 2.0 * (half_tan / a).atan().to_degrees(), 1.0);
        let hor_plus = |ref_aspect: f64| {
            (
                2.0 * ((a / ref_aspect) * half_tan).atan().to_degrees(),
                2.0 * (half_tan / ref_aspect).atan().to_degrees(),
                1.0,
            )
        };

        let (hfov_deg, vfov_deg, stretch_x) = match self.scale {
            FilmsScale::Hml => lock_h(),
            FilmsScale::Vml => (2.0 * (half_tan * a).atan().to_degrees(), safe_fov, 1.0),
            FilmsScale::Dml => {
                let tan_v = half_tan / a.hypot(1.0);
                (
                    2.0 * (tan_v * a).atan().to_degrees(),
                    2.0 * tan_v.atan().to_degrees(),
                    1.0,
                )
            }
            FilmsScale::FourByThree => hor_plus(REFERENCE_ASPECT_4_3),
            FilmsScale::SixteenByNineLock => hor_plus(REFERENCE_ASPECT_16_9),
            FilmsScale::SixteenByNineFill => {
                if a <= REFERENCE_ASPECT_16_9 {
                    hor_plus(REFERENCE_ASPECT_16_9)
                } else {
                    lock_h()
                }
            }
            FilmsScale::SixteenByNineInscribe => {
                if a < REFERENCE_ASPECT_16_9 {
                    lock_h()
                } else {
                    hor_plus(REFERENCE_ASPECT_16_9)
                }
            }
            FilmsScale::SixteenByNineStretch => (
                safe_fov,
                2.0 * (half_tan / REFERENCE_ASPECT_16_9).atan().to_degrees(),
                a / REFERENCE_ASPECT_16_9,
            ),
        };

        ResolvedFov {
            hfov_deg,
            vfov_deg,
            stretch_x,
        }
    }

    pub fn to_hfov_vfov_stretch(&self, aspect: f64) -> (f64, f64, f64) {
        let r = self.resolve(aspect);
        (r.hfov_deg, r.vfov_deg, r.stretch_x)
    }
}

impl FromStr for FilmsFov {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl fmt::Display for FilmsFov {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.value_deg, self.scale)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
pub enum AdsScalingMode {
    #[default]
    FocalLength,
    MonitorDistanceH(f64),
    MonitorDistanceV(f64),
    Cs2ZoomRatio(f64),
}

fn is_valid_fov_deg(fov_deg: f64) -> bool {
    fov_deg.is_finite() && fov_deg > 0.0 && fov_deg < 180.0
}

pub fn monitor_distance_zoom_scale(hip_fov_deg: f64, zoom_fov_deg: f64, pct: f64) -> f64 {
    if !is_valid_fov_deg(hip_fov_deg) || !is_valid_fov_deg(zoom_fov_deg) {
        return 1.0;
    }
    if !pct.is_finite() || pct <= 0.0 {
        return focal_length_zoom_scale(hip_fov_deg, zoom_fov_deg);
    }
    let k = pct / 100.0;
    if k <= 1e-9 {
        return focal_length_zoom_scale(hip_fov_deg, zoom_fov_deg);
    }
    let hip_tan = (hip_fov_deg.to_radians() * 0.5).tan();
    let zoom_tan = (zoom_fov_deg.to_radians() * 0.5).tan();
    let denom = (k * hip_tan).atan();
    if !denom.is_finite() || denom.abs() <= 1e-12 {
        return 1.0;
    }
    let scale = (k * zoom_tan).atan() / denom;
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

impl AdsScalingMode {
    pub fn zoom_scale(&self, hip_hfov_deg: f64, zoom_hfov_deg: f64, aspect: f64) -> f64 {
        let safe_aspect = if aspect.is_finite() && aspect > 0.01 {
            aspect
        } else {
            REFERENCE_ASPECT_16_9
        };
        match *self {
            Self::FocalLength => focal_length_zoom_scale(hip_hfov_deg, zoom_hfov_deg),
            Self::MonitorDistanceH(pct) => {
                monitor_distance_zoom_scale(hip_hfov_deg, zoom_hfov_deg, pct)
            }
            Self::MonitorDistanceV(pct) => {
                if !is_valid_fov_deg(hip_hfov_deg) || !is_valid_fov_deg(zoom_hfov_deg) {
                    return 1.0;
                }
                let v1 = horizontal_fov_deg_to_vertical_deg(hip_hfov_deg, safe_aspect);
                let v2 = horizontal_fov_deg_to_vertical_deg(zoom_hfov_deg, safe_aspect);
                monitor_distance_zoom_scale(v1, v2, pct)
            }
            Self::Cs2ZoomRatio(zsr) => {
                if !is_valid_fov_deg(zoom_hfov_deg) || !zsr.is_finite() || zsr <= 0.0 {
                    1.0
                } else {
                    (zoom_hfov_deg / 90.0) * zsr
                }
            }
        }
    }
}

pub fn horizontal_fov_deg_to_vertical_rad(hfov_deg: f64, reference_aspect: f64) -> f64 {
    let safe_hfov = if hfov_deg.is_finite() && hfov_deg > 0.0 && hfov_deg < 180.0 {
        hfov_deg
    } else {
        103.0
    };
    let aspect = if reference_aspect.is_finite() && reference_aspect > 0.01 {
        reference_aspect
    } else {
        REFERENCE_ASPECT_16_9
    };
    2.0 * ((safe_hfov.to_radians() * 0.5).tan() / aspect).atan()
}

pub fn horizontal_fov_deg_to_vertical_deg(hfov_deg: f64, reference_aspect: f64) -> f64 {
    horizontal_fov_deg_to_vertical_rad(hfov_deg, reference_aspect).to_degrees()
}

pub fn vertical_fov_rad_to_horizontal_deg(vfov_rad: f64, aspect: f64) -> f64 {
    let safe_vfov = if vfov_rad.is_finite() && vfov_rad > 0.0 && vfov_rad < std::f64::consts::PI {
        vfov_rad
    } else {
        horizontal_fov_deg_to_vertical_rad(103.0, REFERENCE_ASPECT_16_9)
    };
    let safe_aspect = if aspect.is_finite() && aspect > 0.01 {
        aspect
    } else {
        REFERENCE_ASPECT_16_9
    };
    (2.0 * ((safe_vfov * 0.5).tan() * safe_aspect).atan()).to_degrees()
}

pub fn vertical_fov_deg_to_horizontal_deg(vfov_deg: f64, aspect: f64) -> f64 {
    let vfov_rad = if vfov_deg.is_finite() && vfov_deg > 0.0 && vfov_deg < 180.0 {
        vfov_deg.to_radians()
    } else {
        horizontal_fov_deg_to_vertical_rad(103.0, REFERENCE_ASPECT_16_9)
    };
    vertical_fov_rad_to_horizontal_deg(vfov_rad, aspect)
}

/// Focal-length zoom sensitivity scale factor (`tan(zoom_fov/2) / tan(hip_fov/2)`).
/// Equivalent for horizontal and vertical FOVs at fixed aspect because `1 / aspect` cancels.
pub fn focal_length_zoom_scale(hip_fov_deg: f64, zoom_fov_deg: f64) -> f64 {
    if !hip_fov_deg.is_finite()
        || !zoom_fov_deg.is_finite()
        || hip_fov_deg <= 0.0
        || hip_fov_deg >= 180.0
        || zoom_fov_deg <= 0.0
        || zoom_fov_deg >= 180.0
    {
        return 1.0;
    }
    let hip_tan = (hip_fov_deg.to_radians() * 0.5).tan();
    if !hip_tan.is_finite() || hip_tan <= 1e-12 {
        return 1.0;
    }
    let scale = (zoom_fov_deg.to_radians() * 0.5).tan() / hip_tan;
    if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Camera {
    pub position: DVec3,
    pub yaw_rad: f64,
    pub pitch_rad: f64,
    /// Vertical field of view in radians (in (0, pi)).
    pub fov_y_rad: f64,
    pub invert_y: bool,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            position: DVec3::new(0.0, 1.6, 0.0),
            yaw_rad: 0.0,
            pitch_rad: 0.0,
            fov_y_rad: horizontal_fov_deg_to_vertical_rad(103.0, REFERENCE_ASPECT_16_9),
            invert_y: false,
        }
    }
}

impl Camera {
    pub fn new(
        position: DVec3,
        yaw_rad: f64,
        pitch_rad: f64,
        fov_y_rad: f64,
        invert_y: bool,
    ) -> Self {
        let safe_yaw = if yaw_rad.is_finite() {
            yaw_rad.rem_euclid(std::f64::consts::TAU)
        } else {
            0.0
        };
        let safe_pitch = if pitch_rad.is_finite() {
            pitch_rad.clamp(-MAX_PITCH_RAD, MAX_PITCH_RAD)
        } else {
            0.0
        };
        let safe_fov = if fov_y_rad.is_finite() {
            fov_y_rad.clamp(1.0_f64.to_radians(), 179.0_f64.to_radians())
        } else {
            horizontal_fov_deg_to_vertical_rad(103.0, REFERENCE_ASPECT_16_9)
        };
        let safe_pos = if position.is_finite() {
            position
        } else {
            DVec3::new(0.0, 1.6, 0.0)
        };
        Self {
            position: safe_pos,
            yaw_rad: safe_yaw,
            pitch_rad: safe_pitch,
            fov_y_rad: safe_fov,
            invert_y,
        }
    }

    pub fn from_sensitivity_config(position: DVec3, cfg: &SensitivityConfig) -> Self {
        let fov_y_rad = horizontal_fov_deg_to_vertical_rad(cfg.fov_deg, REFERENCE_ASPECT_16_9);
        Self::new(position, 0.0, 0.0, fov_y_rad, cfg.invert_y)
    }

    pub fn from_films_fov(position: DVec3, films: FilmsFov, aspect: f64, invert_y: bool) -> Self {
        let resolved = films.resolve(aspect);
        Self::new(position, 0.0, 0.0, resolved.vfov_deg.to_radians(), invert_y)
    }

    pub fn set_films_fov(&mut self, films: FilmsFov, aspect: f64) {
        let resolved = films.resolve(aspect);
        let rad = resolved.vfov_deg.to_radians();
        if rad.is_finite() && rad > 0.0 && rad < std::f64::consts::PI {
            self.fov_y_rad = rad;
        }
    }

    pub fn apply_raw_mouse_delta(&mut self, dx: f64, dy: f64, app_sens: f64) {
        self.apply_raw_mouse_delta_xy(dx, dy, app_sens, app_sens);
    }

    pub fn apply_raw_mouse_delta_xy(&mut self, dx: f64, dy: f64, app_sens_x: f64, app_sens_y: f64) {
        if !dx.is_finite() || !dy.is_finite() {
            return;
        }
        let rad_per_count_unit = APP_YAW_DEG_PER_COUNT.to_radians();
        if app_sens_x.is_finite() && app_sens_x > 0.0 {
            let delta_yaw = dx * app_sens_x * rad_per_count_unit;
            self.yaw_rad = (self.yaw_rad + delta_yaw).rem_euclid(std::f64::consts::TAU);
        }
        if app_sens_y.is_finite() && app_sens_y > 0.0 {
            let y_sign = if self.invert_y { -1.0 } else { 1.0 };
            let delta_pitch = y_sign * (-dy) * app_sens_y * rad_per_count_unit;
            self.pitch_rad = (self.pitch_rad + delta_pitch).clamp(-MAX_PITCH_RAD, MAX_PITCH_RAD);
        }
    }

    pub fn set_fov_deg(&mut self, hfov_deg: f64) {
        if hfov_deg.is_finite() && hfov_deg > 0.0 && hfov_deg < 180.0 {
            self.fov_y_rad = horizontal_fov_deg_to_vertical_rad(hfov_deg, REFERENCE_ASPECT_16_9);
        }
    }

    pub fn sync_from_sensitivity_config(&mut self, cfg: &SensitivityConfig, ads_active: bool) {
        self.set_fov_deg(cfg.active_fov_deg(ads_active));
        self.invert_y = cfg.invert_y;
        self.pitch_rad = self.pitch_rad.clamp(-MAX_PITCH_RAD, MAX_PITCH_RAD);
    }

    pub fn forward(&self) -> DVec3 {
        let (sin_y, cos_y) = self.yaw_rad.sin_cos();
        let (sin_p, cos_p) = self.pitch_rad.sin_cos();
        DVec3::new(sin_y * cos_p, sin_p, -cos_y * cos_p).normalize()
    }

    pub fn right(&self) -> DVec3 {
        let (sin_y, cos_y) = self.yaw_rad.sin_cos();
        DVec3::new(cos_y, 0.0, sin_y)
    }

    pub fn ray(&self) -> Ray {
        Ray::new(self.position, self.forward())
    }

    pub fn view_f32(&self) -> Mat4 {
        let fwd = self.forward().as_vec3().normalize();
        glam::camera::rh::view::look_to_mat4(self.position.as_vec3(), fwd, Vec3::Y)
    }

    pub fn proj_f32(&self, aspect: f32) -> Mat4 {
        let safe_aspect = if aspect.is_finite() && aspect > 1e-3 {
            aspect
        } else {
            16.0 / 9.0
        };
        let safe_fov_y = if self.fov_y_rad.is_finite() {
            (self.fov_y_rad as f32).clamp(0.01, std::f32::consts::PI - 0.01)
        } else {
            70.5328_f32.to_radians()
        };
        glam::camera::rh::proj::directx::perspective(safe_fov_y, safe_aspect, 0.05, 500.0)
    }

    pub fn view_proj_f32(&self, aspect: f32) -> Mat4 {
        self.proj_f32(aspect) * self.view_f32()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec4;

    #[test]
    fn linear_mouse_delta_no_accel_no_dt() {
        let mut c1 = Camera::default();
        c1.apply_raw_mouse_delta(1000.0, -200.0, 1.0);

        let mut c2 = Camera::default();
        for _ in 0..1000 {
            c2.apply_raw_mouse_delta(1.0, -0.2, 1.0);
        }

        assert!((c1.yaw_rad - c2.yaw_rad).abs() <= 1e-12);
        assert!((c1.pitch_rad - c2.pitch_rad).abs() <= 1e-12);

        let mut c_half = Camera::default();
        c_half.apply_raw_mouse_delta(500.0, -100.0, 1.0);
        assert!((c1.yaw_rad - 2.0 * c_half.yaw_rad).abs() <= 1e-12);
        assert!((c1.pitch_rad - 2.0 * c_half.pitch_rad).abs() <= 1e-12);

        // Non-finite or non-positive sensitivity deltas are strict no-ops
        let snap = c1;
        c1.apply_raw_mouse_delta(f64::NAN, 10.0, 1.0);
        c1.apply_raw_mouse_delta(10.0, f64::INFINITY, 1.0);
        c1.apply_raw_mouse_delta(10.0, 10.0, 0.0);
        c1.apply_raw_mouse_delta(10.0, 10.0, -1.0);
        assert_eq!(c1, snap);
    }

    #[test]
    fn right_handed_axes_and_sign_conventions() {
        let mut cam = Camera::default();
        assert!((cam.forward() - DVec3::new(0.0, 0.0, -1.0)).length() <= 1e-12);
        assert!((cam.right() - DVec3::new(1.0, 0.0, 0.0)).length() <= 1e-12);

        // +90 deg yaw: 90 / 0.022 counts
        let counts_90 = 90.0 / APP_YAW_DEG_PER_COUNT;
        cam.apply_raw_mouse_delta(counts_90, 0.0, 1.0);
        assert!((cam.forward() - DVec3::new(1.0, 0.0, 0.0)).length() <= 1e-12);

        // -dy looks up (+Y), +dy looks down (-Y)
        let mut cam_up = Camera::default();
        cam_up.apply_raw_mouse_delta(0.0, -500.0, 1.0);
        assert!(cam_up.forward().y > 0.0);
        assert!(cam_up.pitch_rad > 0.0);

        let mut cam_down = Camera::default();
        cam_down.apply_raw_mouse_delta(0.0, 500.0, 1.0);
        assert!(cam_down.forward().y < 0.0);
        assert!(cam_down.pitch_rad < 0.0);

        // invert_y flips pitch delta sign
        let mut cam_inv = Camera {
            invert_y: true,
            ..Camera::default()
        };
        cam_inv.apply_raw_mouse_delta(0.0, -500.0, 1.0);
        assert!((cam_inv.pitch_rad + cam_up.pitch_rad).abs() <= 1e-12);
    }

    #[test]
    fn pitch_clamp_and_non_degenerate_up() {
        let mut cam = Camera::default();
        cam.apply_raw_mouse_delta(0.0, -1_000_000.0, 1.0);
        assert!((cam.pitch_rad - MAX_PITCH_RAD).abs() <= 1e-12);
        assert!((cam.forward().length() - 1.0).abs() <= 1e-12);
        assert!(cam.forward().cross(DVec3::Y).length() > 0.01);

        cam.apply_raw_mouse_delta(0.0, 2_000_000.0, 1.0);
        assert!((cam.pitch_rad + MAX_PITCH_RAD).abs() <= 1e-12);
        assert!((cam.forward().length() - 1.0).abs() <= 1e-12);
        assert!(cam.forward().cross(DVec3::Y).length() > 0.01);
    }

    #[test]
    fn yaw_wrapping_and_view_proj_f32() {
        let mut cam = Camera::default();
        let counts_360 = 360.0 / APP_YAW_DEG_PER_COUNT;
        for _ in 0..10_000 {
            cam.apply_raw_mouse_delta(counts_360, 0.0, 1.0);
        }
        assert!(cam.yaw_rad.is_finite());
        assert!(cam.yaw_rad >= 0.0 && cam.yaw_rad < std::f64::consts::TAU);

        // Project a point along forward * 10.0 to NDC (0, 0, z in (0, 1))
        let mut view_cam = Camera::default();
        view_cam.apply_raw_mouse_delta(1234.0, -456.0, 1.0);
        let target = view_cam.position + view_cam.forward() * 10.0;
        let vp = view_cam.view_proj_f32(16.0 / 9.0);
        let clip = vp * Vec4::new(target.x as f32, target.y as f32, target.z as f32, 1.0);
        assert!(clip.w > 0.0);
        let ndc = clip.truncate() / clip.w;
        assert!(ndc.x.abs() <= 1e-5, "ndc.x = {}", ndc.x);
        assert!(ndc.y.abs() <= 1e-5, "ndc.y = {}", ndc.y);
        assert!(ndc.z > 0.0 && ndc.z < 1.0, "ndc.z = {}", ndc.z);
    }

    #[test]
    fn fov_conversion_roundtrip() {
        let vfov = horizontal_fov_deg_to_vertical_rad(103.0, REFERENCE_ASPECT_16_9);
        assert!((vfov.to_degrees() - 70.5328).abs() < 1e-3);
        let vfov_deg = horizontal_fov_deg_to_vertical_deg(103.0, REFERENCE_ASPECT_16_9);
        assert!((vfov_deg - 70.5328).abs() < 1e-3);
        let hfov = vertical_fov_rad_to_horizontal_deg(vfov, REFERENCE_ASPECT_16_9);
        assert!((hfov - 103.0).abs() < 1e-9);
        let hfov2 = vertical_fov_deg_to_horizontal_deg(vfov_deg, REFERENCE_ASPECT_16_9);
        assert!((hfov2 - 103.0).abs() < 1e-9);

        let zoom_scale = focal_length_zoom_scale(103.0, 60.0);
        let expected_scale = 30.0_f64.to_radians().tan() / 51.5_f64.to_radians().tan();
        assert!((zoom_scale - expected_scale).abs() < 1e-12);
        assert_eq!(focal_length_zoom_scale(f64::NAN, 60.0), 1.0);
    }

    #[test]
    fn films_fov_all_8_scales_across_aspects() {
        let a_4_3 = 4.0 / 3.0;
        let a_16_9 = 16.0 / 9.0;
        let a_21_9 = 21.0 / 9.0;

        // 16MF9: at 16:9 == 103 H / 70.5328 V; on <16:9 clips sides (V locked); on >16:9 clips top/bottom (H locked)
        let f_mf = FilmsFov::parse("103 16MF9").unwrap();
        let r_16_9 = f_mf.resolve(a_16_9);
        assert!((r_16_9.hfov_deg - 103.0).abs() < 1e-9);
        assert!((r_16_9.vfov_deg - 70.532837).abs() < 1e-4);
        assert!((r_16_9.stretch_x - 1.0).abs() < 1e-12);

        let r_4_3 = f_mf.resolve(a_4_3);
        assert!((r_4_3.vfov_deg - r_16_9.vfov_deg).abs() < 1e-9);
        assert!(r_4_3.hfov_deg < 103.0);

        let r_21_9 = f_mf.resolve(a_21_9);
        assert!((r_21_9.hfov_deg - 103.0).abs() < 1e-9);
        assert!(r_21_9.vfov_deg < r_16_9.vfov_deg);

        // 16MI9: gains vertical on <16:9, gains horizontal on >16:9
        let f_mi = FilmsFov::parse("103 16MI9").unwrap();
        let mi_4_3 = f_mi.resolve(a_4_3);
        assert!((mi_4_3.hfov_deg - 103.0).abs() < 1e-9);
        assert!(mi_4_3.vfov_deg > r_16_9.vfov_deg);
        let mi_21_9 = f_mi.resolve(a_21_9);
        assert!((mi_21_9.vfov_deg - r_16_9.vfov_deg).abs() < 1e-9);
        assert!(mi_21_9.hfov_deg > 103.0);

        // 4ML3: base 4:3 Hor+
        let f_43 = FilmsFov::parse("90 4ML3").unwrap();
        let r43_at_43 = f_43.resolve(a_4_3);
        assert!((r43_at_43.hfov_deg - 90.0).abs() < 1e-9);
        assert!((r43_at_43.vfov_deg - 73.739795).abs() < 1e-4);
        let r43_at_169 = f_43.resolve(a_16_9);
        assert!((r43_at_169.hfov_deg - 106.260205).abs() < 1e-4);
        assert!((r43_at_169.vfov_deg - r43_at_43.vfov_deg).abs() < 1e-9);

        // 16ML9: base 16:9 Hor+
        let f_169 = FilmsFov::parse("80 16ML9").unwrap();
        let r169 = f_169.resolve(a_16_9);
        assert!((r169.hfov_deg - 80.0).abs() < 1e-9);
        let r169_uw = f_169.resolve(a_21_9);
        assert!((r169_uw.vfov_deg - r169.vfov_deg).abs() < 1e-9);
        assert!(r169_uw.hfov_deg > 80.0);

        // 16MS9: locks H & V to 16:9, stretch_x = A / (16/9)
        let f_ms = FilmsFov::parse("103 16MS9").unwrap();
        let ms_43 = f_ms.resolve(a_4_3);
        assert!((ms_43.hfov_deg - 103.0).abs() < 1e-9);
        assert!((ms_43.vfov_deg - r_16_9.vfov_deg).abs() < 1e-9);
        assert!((ms_43.stretch_x - 0.75).abs() < 1e-12);

        // hML, vML, dML
        let f_h = FilmsFov::parse("100 hML").unwrap();
        assert!((f_h.resolve(a_21_9).hfov_deg - 100.0).abs() < 1e-9);

        let f_v = FilmsFov::parse("30 vML").unwrap();
        let rv = f_v.resolve(a_16_9);
        assert!((rv.vfov_deg - 30.0).abs() < 1e-9);
        assert!((rv.hfov_deg - vertical_fov_deg_to_horizontal_deg(30.0, a_16_9)).abs() < 1e-9);

        let f_d = FilmsFov::parse("110 dML").unwrap();
        let rd = f_d.resolve(a_16_9);
        let diag_tan = (rd.hfov_deg.to_radians() * 0.5)
            .tan()
            .hypot((rd.vfov_deg.to_radians() * 0.5).tan());
        assert!((2.0 * diag_tan.atan().to_degrees() - 110.0).abs() < 1e-9);

        assert!(FilmsFov::parse("180 hML").is_err());
        assert!(FilmsFov::parse("103 bad").is_err());
    }

    #[test]
    fn ads_scaling_modes_mdh_mdv_and_cs2_zsr() {
        let a_16_9 = 16.0 / 9.0;
        // 0% MD == FocalLength
        let fl = AdsScalingMode::FocalLength.zoom_scale(103.0, 60.0, a_16_9);
        let mdh0 = AdsScalingMode::MonitorDistanceH(0.0).zoom_scale(103.0, 60.0, a_16_9);
        let mdv0 = AdsScalingMode::MonitorDistanceV(0.0).zoom_scale(103.0, 60.0, a_16_9);
        assert!((fl - mdh0).abs() < 1e-12);
        assert!((fl - mdv0).abs() < 1e-12);

        // 100% MDH == F_H2 / F_H1
        let mdh100 = AdsScalingMode::MonitorDistanceH(100.0).zoom_scale(103.0, 60.0, a_16_9);
        assert!((mdh100 - 60.0 / 103.0).abs() < 1e-12);

        // 16:9 MDH 75% == MDV 133.3333...%
        let mdh75 = AdsScalingMode::MonitorDistanceH(75.0).zoom_scale(103.0, 60.0, a_16_9);
        let mdv133 = AdsScalingMode::MonitorDistanceV(400.0 / 3.0).zoom_scale(103.0, 60.0, a_16_9);
        assert!((mdh75 - mdv133).abs() < 1e-12);

        // CS2 zoom_sensitivity_ratio 0.818933 at 40 deg matches 0% MDV/MDH from 90 deg
        let cs2_scale = AdsScalingMode::Cs2ZoomRatio(0.818933).zoom_scale(90.0, 40.0, a_16_9);
        let expected_md0 = AdsScalingMode::MonitorDistanceV(0.0).zoom_scale(90.0, 40.0, a_16_9);
        assert!((cs2_scale - expected_md0).abs() < 1e-6);

        // Invalid FOVs (NaN, 0, 180) consistently return 1.0 across all ADS scaling modes
        for bad in [f64::NAN, 0.0, 180.0] {
            for mode in [
                AdsScalingMode::FocalLength,
                AdsScalingMode::MonitorDistanceH(75.0),
                AdsScalingMode::MonitorDistanceV(100.0),
            ] {
                assert_eq!(mode.zoom_scale(bad, 60.0, a_16_9), 1.0);
                assert_eq!(mode.zoom_scale(103.0, bad, a_16_9), 1.0);
            }
            assert_eq!(
                AdsScalingMode::Cs2ZoomRatio(0.818933).zoom_scale(90.0, bad, a_16_9),
                1.0
            );
        }
    }
}
