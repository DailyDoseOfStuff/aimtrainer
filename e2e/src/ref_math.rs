pub const APP_YAW_DEG_PER_COUNT: f64 = 0.022;
pub const PITCH_CLAMP_DEG: f64 = 89.0;
pub const CM_PER_INCH: f64 = 2.54;
pub const DEFAULT_R6S_MULTIPLIER: f64 = 0.02;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GamePreset {
    Valorant,
    Overwatch,
    Cs2,
    ApexLegends,
    Quake,
    CallOfDuty,
    Fortnite,
    RainbowSixSiege { multiplier: f64 },
    Raw,
    AimLab,
}

impl GamePreset {
    pub fn cli_slug(&self) -> &'static str {
        match self {
            GamePreset::Valorant => "valorant",
            GamePreset::Overwatch => "overwatch",
            GamePreset::Cs2 => "cs2",
            GamePreset::ApexLegends => "apex",
            GamePreset::Quake => "quake",
            GamePreset::CallOfDuty => "cod",
            GamePreset::Fortnite => "fortnite",
            GamePreset::RainbowSixSiege { .. } => "r6s",
            GamePreset::Raw => "raw",
            GamePreset::AimLab => "aimlab",
        }
    }

    pub fn game_yaw(&self) -> f64 {
        match self {
            GamePreset::Valorant => 0.07,
            GamePreset::Overwatch => 0.0066,
            GamePreset::CallOfDuty => 0.0066,
            GamePreset::Cs2 | GamePreset::ApexLegends | GamePreset::Quake | GamePreset::Raw => {
                0.022
            }
            GamePreset::Fortnite => 1.0 / 180.0,
            GamePreset::RainbowSixSiege { multiplier } => {
                (0.0001 * 180.0 / std::f64::consts::PI) * (multiplier / DEFAULT_R6S_MULTIPLIER)
            }
            GamePreset::AimLab => 0.05,
        }
    }

    pub fn conversion_factor(&self) -> f64 {
        self.game_yaw() / APP_YAW_DEG_PER_COUNT
    }

    pub fn app_sensitivity(&self, in_game_sens: f64) -> f64 {
        in_game_sens * self.conversion_factor()
    }

    pub fn deg_per_count(&self, in_game_sens: f64) -> f64 {
        in_game_sens * self.game_yaw()
    }

    pub fn rad_per_count(&self, in_game_sens: f64) -> f64 {
        self.deg_per_count(in_game_sens).to_radians()
    }

    pub fn cm_per_360(&self, in_game_sens: f64, dpi: f64) -> f64 {
        (360.0 / self.deg_per_count(in_game_sens)) * (CM_PER_INCH / dpi)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CameraEval {
    pub delta_yaw_deg: f64,
    pub raw_pitch_deg: f64,
    pub clamped_pitch_deg: f64,
    pub forward: [f64; 3],
}

/// Evaluates right-handed Y-up (`+X` right, `+Y` up, `-Z` forward) rotation from origin `(0, 0)`
/// with `[-89°, +89°]` pitch clamping, zero smoothing/acceleration, and no `dt` scaling.
pub fn eval_camera_delta(deg_per_count: f64, dx: f64, dy: f64, invert_y: bool) -> CameraEval {
    eval_camera_delta_xy(deg_per_count, deg_per_count, dx, dy, invert_y)
}

/// Evaluates camera rotation with independent X/Y degrees-per-count sensitivity.
pub fn eval_camera_delta_xy(
    deg_per_count_x: f64,
    deg_per_count_y: f64,
    dx: f64,
    dy: f64,
    invert_y: bool,
) -> CameraEval {
    let delta_yaw_deg = dx * deg_per_count_x;
    let inv_sign = if invert_y { -1.0 } else { 1.0 };
    let raw_pitch_deg = inv_sign * (-dy) * deg_per_count_y;
    let clamped_pitch_deg = raw_pitch_deg.clamp(-PITCH_CLAMP_DEG, PITCH_CLAMP_DEG);

    let yaw_rad = delta_yaw_deg.to_radians();
    let pitch_rad = clamped_pitch_deg.to_radians();

    let forward = [
        yaw_rad.sin() * pitch_rad.cos(),
        pitch_rad.sin(),
        -yaw_rad.cos() * pitch_rad.cos(),
    ];

    CameraEval {
        delta_yaw_deg,
        raw_pitch_deg,
        clamped_pitch_deg,
        forward,
    }
}

/// Converts 16:9 horizontal FOV (degrees) to vertical FOV (degrees).
pub fn horiz_to_vert_fov_16_9(h_fov_deg: f64) -> f64 {
    2.0 * ((h_fov_deg / 2.0).to_radians().tan() * (9.0 / 16.0))
        .atan()
        .to_degrees()
}

/// Computes focal-length ADS zoom scaling factor: `tan(zoom_fov/2) / tan(hip_fov/2)`.
pub fn focal_length_zoom_scale(hip_fov_deg: f64, zoom_fov_deg: f64) -> f64 {
    (zoom_fov_deg / 2.0).to_radians().tan() / (hip_fov_deg / 2.0).to_radians().tan()
}

pub fn vec3_norm(v: [f64; 3]) -> f64 {
    (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt()
}

pub fn assert_approx_eq(actual: f64, expected: f64, tol: f64, label: &str) {
    assert!(
        actual.is_finite(),
        "{label}: expected finite float near {expected}, got {actual}"
    );
    let diff = (actual - expected).abs();
    assert!(
        diff <= tol,
        "{label}: expected {expected} (±{tol}), got {actual} (diff={diff})"
    );
}

pub fn assert_vec3_approx_eq(actual: [f64; 3], expected: [f64; 3], tol: f64, label: &str) {
    for i in 0..3 {
        assert_approx_eq(actual[i], expected[i], tol, &format!("{label}[{i}]"));
    }
}
