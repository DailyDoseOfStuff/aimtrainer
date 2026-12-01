use glam::{DVec3, Mat4, Vec3};
use serde::{Deserialize, Serialize};

use crate::hit::Ray;
use crate::sensitivity::{APP_YAW_DEG_PER_COUNT, SensitivityConfig};

pub const MAX_PITCH_RAD: f64 = 89.0 * std::f64::consts::PI / 180.0;
pub const REFERENCE_ASPECT_16_9: f64 = 16.0 / 9.0;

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
}
