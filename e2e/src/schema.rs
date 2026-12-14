use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct EvalSensOutput {
    #[serde(deserialize_with = "deserialize_enum_or_string")]
    pub game: String,
    pub in_game_sens: f64,
    pub app_yaw: f64,
    pub game_yaw: f64,
    pub conversion_factor: f64,
    pub app_sens: f64,
    pub deg_per_count: f64,
    pub cm_per_360: f64,
    pub delta_yaw_deg: f64,
    pub delta_pitch_deg: f64,
    pub forward: [f64; 3],
    #[serde(default)]
    pub in_game_sens_x: Option<f64>,
    #[serde(default)]
    pub in_game_sens_y: Option<f64>,
    #[serde(default)]
    pub app_sens_x: Option<f64>,
    #[serde(default)]
    pub app_sens_y: Option<f64>,
    #[serde(default)]
    pub ads_active: Option<bool>,
    #[serde(default)]
    pub ads_sens_x: Option<f64>,
    #[serde(default)]
    pub ads_sens_y: Option<f64>,
    #[serde(default)]
    pub zoom_fov_deg: Option<f64>,
    #[serde(default)]
    pub ads_focal_scale: Option<f64>,
    #[serde(default)]
    pub effective_ads_sens_x: Option<f64>,
    #[serde(default)]
    pub effective_ads_sens_y: Option<f64>,
    #[serde(default)]
    pub vertical_fov_deg: Option<f64>,
    #[serde(default)]
    pub active_fov_deg: Option<f64>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct SessionStatsReport {
    pub hits: u64,
    pub misses: u64,
    pub shots: u64,
    pub accuracy_pct: f64,
    pub score: i64,
    pub best_streak: u32,
    pub elapsed_secs: f64,
    #[serde(default)]
    pub streak: Option<u32>,
    #[serde(default)]
    pub duration_secs: Option<f64>,
    #[serde(default)]
    pub mean_ttk_ms: Option<f64>,
    #[serde(default)]
    pub kill_total: Option<u64>,
    #[serde(default)]
    pub headshots: Option<u64>,
    #[serde(default)]
    pub bodyshots: Option<u64>,
    #[serde(default)]
    pub despawns: Option<u64>,
    #[serde(default)]
    pub time_per_kill_ms: Option<f64>,
    #[serde(default)]
    pub kills_per_sec: Option<f64>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct LatencySummaryReport {
    pub sample_count: u64,
    #[serde(default)]
    pub total_frames: Option<u64>,
    pub fps: f64,
    pub mean_frame_ms: f64,
    pub p50_frame_ms: f64,
    pub p95_frame_ms: f64,
    pub p99_frame_ms: f64,
    pub max_frame_ms: f64,
    #[serde(default)]
    pub mean_render_submit_ms: Option<f64>,
    #[serde(default)]
    pub p99_render_submit_ms: Option<f64>,
    pub input_proc_samples: u64,
    pub input_proc_mean_us: f64,
    pub input_proc_p99_us: f64,
    pub input_proc_max_us: f64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct VramStatsReport {
    pub static_geometry_bytes: u64,
    pub target_buffers_bytes: u64,
    pub particle_buffers_bytes: u64,
    pub uniform_bytes: u64,
    pub render_target_bytes: u64,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct MemoryTelemetryReport {
    pub gpu_vram_bytes: u64,
    pub working_set_bytes: u64,
    pub private_bytes: u64,
    pub vram_stats: VramStatsReport,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct MissSectorsReport {
    pub right: u64,
    pub up_right: u64,
    pub up: u64,
    pub up_left: u64,
    pub left: u64,
    pub down_left: u64,
    pub down: u64,
    pub down_right: u64,
}

impl MissSectorsReport {
    pub fn total(&self) -> u64 {
        self.right
            + self.up_right
            + self.up
            + self.up_left
            + self.left
            + self.down_left
            + self.down
            + self.down_right
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct FlickErrorReport {
    pub sample_count: u64,
    pub undershoots: u64,
    pub on_targets: u64,
    pub overshoots: u64,
    pub mean_error_deg: f64,
    pub mean_abs_error_deg: f64,
    pub mean_distance_deg: f64,
    pub mean_shot_time_ms: f64,
    pub recent_samples_count: u64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TrackingMetricsReport {
    pub otr: f64,
    pub avg_time_on_ms: f64,
    pub avg_time_off_ms: f64,
    pub max_time_on_ms: f64,
    pub max_time_off_ms: f64,
    pub smoothness: f64,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ScorecardReport {
    pub kill_total: u64,
    pub headshots: u64,
    pub bodyshots: u64,
    pub despawns: u64,
    pub time_per_kill_ms: f64,
    pub kills_per_sec: f64,
    pub acc_sectors: [f64; 8],
    pub rt_sectors_ms: [f64; 8],
    pub miss_sectors: MissSectorsReport,
    pub flick_error: FlickErrorReport,
    pub tracking: TrackingMetricsReport,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
pub struct MonitorBoundsReport {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl MonitorBoundsReport {
    pub fn width(self) -> i32 {
        (self.right - self.left).max(0)
    }

    pub fn height(self) -> i32 {
        (self.bottom - self.top).max(0)
    }

    pub fn contains_rect(self, inner: MonitorBoundsReport) -> bool {
        inner.right > inner.left
            && inner.bottom > inner.top
            && inner.left >= self.left
            && inner.top >= self.top
            && inner.right <= self.right
            && inner.bottom <= self.bottom
    }

    pub fn intersects(self, other: MonitorBoundsReport) -> bool {
        self.left < other.right
            && self.right > other.left
            && self.top < other.bottom
            && self.bottom > other.top
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct WindowPlacementReport {
    pub device_name: String,
    pub friendly_name: String,
    pub device_id: String,
    pub is_primary: bool,
    pub is_internal: bool,
    pub is_dell: bool,
    pub background_mode: bool,
    pub hidden: bool,
    pub window_x: i32,
    pub window_y: i32,
    pub window_width: u32,
    pub window_height: u32,
    pub monitor_bounds: MonitorBoundsReport,
    pub actual_window_rect: MonitorBoundsReport,
    pub verified_on_target: bool,
    pub foreground_untouched: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TelemetryReport {
    pub adapter_name: String,
    #[serde(deserialize_with = "deserialize_enum_or_string")]
    pub backend: String,
    #[serde(deserialize_with = "deserialize_enum_or_string")]
    pub present_mode: String,
    #[serde(deserialize_with = "deserialize_enum_or_string")]
    pub game: String,
    pub in_game_sens: f64,
    pub conversion_factor: f64,
    pub app_sens: f64,
    pub cm_per_360: f64,
    #[serde(deserialize_with = "deserialize_enum_or_string")]
    pub scenario: String,
    #[serde(default)]
    pub sens_x: Option<f64>,
    #[serde(default)]
    pub sens_y: Option<f64>,
    #[serde(default)]
    pub ads_enabled: Option<bool>,
    #[serde(default)]
    pub randomizer_enabled: Option<bool>,
    pub stats: SessionStatsReport,
    pub telemetry: LatencySummaryReport,
    #[serde(default)]
    pub memory: Option<MemoryTelemetryReport>,
    #[serde(default)]
    pub scorecard: Option<ScorecardReport>,
    #[serde(default)]
    pub window_placement: Option<WindowPlacementReport>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(untagged)]
pub enum ColorConfigValue {
    Str(String),
    Rgba([f32; 4]),
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct AppConfigFile {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub game: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub in_game_sens: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sens_x: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sens_y: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dpi: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub r6_multiplier: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fov_deg: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub invert_y: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ads_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ads_sens_x: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ads_sens_y: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub zoom_fov_deg: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ads_focal_scaling: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ads_multiplier: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sens_randomizer: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rand_std_dev: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rand_min_mult: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rand_max_mult: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rand_interval_secs: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rand_seed: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scenario: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_secs: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub present_mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scripted_profile: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_queued_frames: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fps_limit: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub post_processing_fx: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crosshair_dot: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crosshair_dot_size: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crosshair_length: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crosshair_thickness: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crosshair_gap: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crosshair_circle_radius: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crosshair_outline_opacity: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub crosshair_color: Option<ColorConfigValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_color: Option<ColorConfigValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hit_target_color: Option<ColorConfigValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub miss_target_color: Option<ColorConfigValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_metallic: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_smoothness: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub healthbar_scale: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub healthbar_opacity: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arena_floor_tint: Option<ColorConfigValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arena_wall_tint: Option<ColorConfigValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub arena_sky_tint: Option<ColorConfigValue>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hit_sound_cooldown_secs: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio_pitch_scaling: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub monitor: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background_test: Option<bool>,
}

#[derive(Debug, Clone)]
pub struct GameListEntry {
    pub id: String,
    pub game_yaw: Option<f64>,
    pub conversion_factor: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct ParsedListGames {
    pub is_json: bool,
    pub app_yaw: Option<f64>,
    pub entries: Vec<GameListEntry>,
    pub raw: String,
}

fn deserialize_enum_or_string<'de, D>(deserializer: D) -> Result<String, D::Error>
where
    D: Deserializer<'de>,
{
    let val = Value::deserialize(deserializer)?;
    Ok(value_to_enum_label(&val))
}

fn value_to_enum_label(val: &Value) -> String {
    match val {
        Value::String(s) => s.clone(),
        Value::Object(map) => {
            if let Some((k, _)) = map.iter().next() {
                k.clone()
            } else {
                String::new()
            }
        }
        other => other.to_string(),
    }
}

pub fn canonical_token(raw: &str) -> String {
    raw.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

pub fn normalize_game_name(raw: &str) -> String {
    let tok = canonical_token(raw);
    match tok.as_str() {
        "valorant" | "val" => "valorant".to_string(),
        "overwatch" | "overwatch2" | "ow" | "ow2" => "overwatch".to_string(),
        "cs2" | "counterstrike2" | "csgo" => "cs2".to_string(),
        "apex" | "apexlegends" => "apex".to_string(),
        "quake" => "quake".to_string(),
        "cod" | "callofduty" => "cod".to_string(),
        "fortnite" => "fortnite".to_string(),
        "r6s" | "r6" | "rainbowsixsiege" | "rainbowsix" => "r6s".to_string(),
        "raw" => "raw".to_string(),
        "aimlab" | "aimlabs" => "aimlab".to_string(),
        _ => {
            if tok.starts_with("rainbowsixsiege") {
                "r6s".to_string()
            } else {
                tok
            }
        }
    }
}

pub const ALL_SCENARIO_SLUGS: [&str; 53] = [
    "gridshot",
    "flick",
    "microshot",
    "tracking",
    "sixshot",
    "spidershot",
    "1w1t",
    "controlstrafes",
    "smooth_pill",
    "multiclick",
    "target_switch",
    "motionshot",
    "strafetrack",
    "spheretrack",
    "speedtrack",
    "switchtrack",
    "headshot",
    "blinkshot",
    "wide_wall",
    "pasu",
    "popcorn",
    "bounce180",
    "centering",
    "close_fast_strafes",
    "air_aether",
    "ground_plaza",
    "pokeball",
    "vox_target_switch",
    "kin_ts",
    "valorant_head_peek",
    "cs2_angle_hold",
    "reflex_flick",
    "decisionshot",
    "audiospatial",
    "skyglider",
    "chaos_track",
    "pinpoint_chain",
    "close_orbit",
    "spray_control",
    "hand_cannon",
    "angle_peek",
    "jiggle_peek",
    "crouch_peek",
    "counter_strafe_tap",
    "head_level_angle_hold",
    "far_micro_wall",
    "vertical_arc_flyer",
    "orbit_360_tracking",
    "dash_blink_target",
    "turn_180_flick",
    "wall_rider_arcs",
    "close_spin_tracking",
    "wide_swing_flick",
];

pub fn normalize_scenario_name(raw: &str) -> String {
    match canonical_token(raw).as_str() {
        "gridshot" | "grid" => "gridshot".to_string(),
        "flick" => "flick".to_string(),
        "microshot" | "micro" => "microshot".to_string(),
        "tracking" | "track" => "tracking".to_string(),
        "sixshot" | "6shot" | "rasixshoteasy" => "sixshot".to_string(),
        "spidershot" | "reflexshot" => "spidershot".to_string(),
        "1w1t" | "onewallonetarget" | "1w1tdynamic" => "1w1t".to_string(),
        "controlstrafes" | "controlstrafe" | "vtcontrolstrafes" => "controlstrafes".to_string(),
        "smoothpill" | "circletrack" | "smoothbot" => "smooth_pill".to_string(),
        "multiclick" | "hsstrafemulticlick" => "multiclick".to_string(),
        "targetswitch" | "dotts" | "staticts" => "target_switch".to_string(),
        "motionshot" => "motionshot".to_string(),
        "strafetrack" => "strafetrack".to_string(),
        "spheretrack" | "preciseorb" | "vtpreciseorb" => "spheretrack".to_string(),
        "speedtrack" => "speedtrack".to_string(),
        "switchtrack" => "switchtrack".to_string(),
        "headshot" | "headshotprecision" => "headshot".to_string(),
        "blinkshot" | "pulseshot" => "blinkshot".to_string(),
        "widewall" | "1w4ts" | "vt1w3ts" | "1w3ts" | "vtww5t" | "ww5t" => "wide_wall".to_string(),
        "pasu" | "vtpasu" | "pasureload" => "pasu".to_string(),
        "popcorn" | "vtpopcorn" => "popcorn".to_string(),
        "bounce180" | "bounceshot" | "vtbounceshot" => "bounce180".to_string(),
        "centering" | "centering180" => "centering".to_string(),
        "closefaststrafes" | "faststrafes" | "reactivetrack" => "close_fast_strafes".to_string(),
        "airaether" | "air" | "vtair" | "vtaether" => "air_aether".to_string(),
        "groundplaza" | "plaza" | "vtplaza" | "vtground" => "ground_plaza".to_string(),
        "pokeball" | "pokeball1w4ts" | "vtpokeball" => "pokeball".to_string(),
        "voxtargetswitch" | "voxts" | "pattargetswitch" | "patts" | "vtpatts" => {
            "vox_target_switch".to_string()
        }
        "kints" | "vtkints" => "kin_ts".to_string(),
        "valorantheadpeek" | "valpeek" => "valorant_head_peek".to_string(),
        "cs2anglehold" | "csanglehold" => "cs2_angle_hold".to_string(),
        "reflexflick" => "reflex_flick".to_string(),
        "decisionshot" => "decisionshot".to_string(),
        "audiospatial" | "audiospatial8" => "audiospatial".to_string(),
        "anglepeek" => "angle_peek".to_string(),
        "jigglepeek" => "jiggle_peek".to_string(),
        "crouchpeek" => "crouch_peek".to_string(),
        "counterstrafetap" => "counter_strafe_tap".to_string(),
        "headlevelanglehold" => "head_level_angle_hold".to_string(),
        "farmicrowall" => "far_micro_wall".to_string(),
        "skyglider" | "glider" => "skyglider".to_string(),
        "chaostrack" | "chaos" => "chaos_track".to_string(),
        "pinpointchain" | "pinpoint" => "pinpoint_chain".to_string(),
        "closeorbit" | "orbit" => "close_orbit".to_string(),
        "spraycontrol" | "spray" => "spray_control".to_string(),
        "handcannon" | "cannon" => "hand_cannon".to_string(),
        "verticalarcflyer" => "vertical_arc_flyer".to_string(),
        "orbit360tracking" => "orbit_360_tracking".to_string(),
        "dashblinktarget" => "dash_blink_target".to_string(),
        "turn180flick" => "turn_180_flick".to_string(),
        "wallriderarcs" => "wall_rider_arcs".to_string(),
        "closespintracking" => "close_spin_tracking".to_string(),
        "wideswingflick" => "wide_swing_flick".to_string(),
        other => other.to_string(),
    }
}

pub fn normalize_present_mode(raw: &str) -> String {
    match canonical_token(raw).as_str() {
        "immediate" => "immediate".to_string(),
        "mailbox" => "mailbox".to_string(),
        "fifo" => "fifo".to_string(),
        "fiforelaxed" => "fiforelaxed".to_string(),
        "autovsync" => "autovsync".to_string(),
        "autonovsnc" | "autonovsync" => "autonovsync".to_string(),
        other => other.to_string(),
    }
}

pub fn normalize_backend(raw: &str) -> String {
    match canonical_token(raw).as_str() {
        "dx12" | "d3d12" => "dx12".to_string(),
        "vulkan" | "vk" => "vulkan".to_string(),
        "gl" | "opengl" => "gl".to_string(),
        "metal" => "metal".to_string(),
        other => other.to_string(),
    }
}

pub fn is_hardware_adapter(adapter_name: &str) -> bool {
    let lower = adapter_name.trim().to_ascii_lowercase();
    !lower.is_empty()
        && !lower.contains("microsoft basic render")
        && !lower.contains("warp")
        && !lower.contains("llvmpipe")
        && !lower.contains("swiftshader")
}

/// Parses `--list-games` output supporting either JSON (array or `{ app_yaw, games }`)
/// or plain text lines (contract ambiguity E2).
pub fn parse_list_games(stdout: &str) -> ParsedListGames {
    if let Ok(val) = serde_json::from_str::<Value>(stdout.trim()) {
        let mut app_yaw = val.get("app_yaw").and_then(|v| v.as_f64());
        let arr_opt = match &val {
            Value::Array(arr) => Some(arr),
            Value::Object(map) => map.get("games").and_then(|v| v.as_array()),
            _ => None,
        };
        if let Some(arr) = arr_opt {
            let mut entries = Vec::with_capacity(arr.len());
            for item in arr {
                if let Some(id_val) = item
                    .get("id")
                    .or_else(|| item.get("game"))
                    .or_else(|| item.get("name"))
                    .or_else(|| item.get("slug"))
                {
                    let id = normalize_game_name(&value_to_enum_label(id_val));
                    let game_yaw = item
                        .get("game_yaw")
                        .or_else(|| item.get("yaw"))
                        .and_then(|v| v.as_f64());
                    let conversion_factor = item
                        .get("conversion_factor")
                        .or_else(|| item.get("factor"))
                        .and_then(|v| v.as_f64());
                    if app_yaw.is_none() {
                        app_yaw = item.get("app_yaw").and_then(|v| v.as_f64());
                    }
                    entries.push(GameListEntry {
                        id,
                        game_yaw,
                        conversion_factor,
                    });
                } else if let Some(s) = item.as_str() {
                    entries.push(GameListEntry {
                        id: normalize_game_name(s),
                        game_yaw: None,
                        conversion_factor: None,
                    });
                }
            }
            return ParsedListGames {
                is_json: true,
                app_yaw,
                entries,
                raw: stdout.to_string(),
            };
        }
    }

    // Plain-text fallback
    ParsedListGames {
        is_json: false,
        app_yaw: None,
        entries: Vec::new(),
        raw: stdout.to_string(),
    }
}

/// Validates that raw telemetry JSON has all 11 top-level keys, 7 `stats` keys,
/// and 11 `telemetry` keys from `PROJECT.md` L154–178, and that every numeric value is finite.
pub fn validate_telemetry_schema_strict(raw_json: &str) -> TelemetryReport {
    let val: Value = serde_json::from_str(raw_json).unwrap_or_else(|e| {
        panic!("Failed to parse telemetry JSON as Value: {e}\nRaw:\n{raw_json}")
    });

    let top_keys = [
        "adapter_name",
        "backend",
        "present_mode",
        "game",
        "in_game_sens",
        "conversion_factor",
        "app_sens",
        "cm_per_360",
        "scenario",
        "stats",
        "telemetry",
    ];
    for k in top_keys {
        assert!(
            val.get(k).is_some(),
            "Missing top-level telemetry key '{k}' in JSON:\n{raw_json}"
        );
    }

    let stats_obj = val
        .get("stats")
        .and_then(|v| v.as_object())
        .expect("telemetry 'stats' must be a JSON object");
    for k in [
        "hits",
        "misses",
        "shots",
        "accuracy_pct",
        "score",
        "best_streak",
        "elapsed_secs",
    ] {
        assert!(
            stats_obj.contains_key(k),
            "Missing stats key '{k}' in JSON:\n{raw_json}"
        );
    }

    let tel_obj = val
        .get("telemetry")
        .and_then(|v| v.as_object())
        .expect("telemetry 'telemetry' must be a JSON object");
    for k in [
        "sample_count",
        "fps",
        "mean_frame_ms",
        "p50_frame_ms",
        "p95_frame_ms",
        "p99_frame_ms",
        "max_frame_ms",
        "input_proc_samples",
        "input_proc_mean_us",
        "input_proc_p99_us",
        "input_proc_max_us",
    ] {
        assert!(
            tel_obj.contains_key(k),
            "Missing telemetry key '{k}' in JSON:\n{raw_json}"
        );
    }

    assert_no_null_or_non_finite_numbers(&val, "root");

    serde_json::from_value::<TelemetryReport>(val)
        .unwrap_or_else(|e| panic!("TelemetryReport deserialization failed: {e}\nRaw:\n{raw_json}"))
}

const OPTIONAL_NULLABLE_PATHS: [&str; 3] = [
    "root.stats.mean_ttk_ms",
    "root.stats.streak",
    "root.stats.duration_secs",
];

fn assert_no_null_or_non_finite_numbers(val: &Value, path: &str) {
    match val {
        Value::Null => {
            if !OPTIONAL_NULLABLE_PATHS.contains(&path) {
                panic!("Unexpected null at JSON path '{path}'");
            }
        }
        Value::Number(n) => {
            let f = n
                .as_f64()
                .unwrap_or_else(|| panic!("Non-f64 JSON number at '{path}': {n}"));
            assert!(f.is_finite(), "Non-finite JSON number at '{path}': {f}");
        }
        Value::Array(arr) => {
            for (idx, item) in arr.iter().enumerate() {
                assert_no_null_or_non_finite_numbers(item, &format!("{path}[{idx}]"));
            }
        }
        Value::Object(map) => {
            for (k, v) in map {
                assert_no_null_or_non_finite_numbers(v, &format!("{path}.{k}"));
            }
        }
        _ => {}
    }
}

/// Validates F12 `memory` telemetry object keys, finite invariants, and VRAM accounting.
pub fn validate_f12_memory_schema<'a>(
    raw_json: &str,
    report: &'a TelemetryReport,
) -> &'a MemoryTelemetryReport {
    let val: Value = serde_json::from_str(raw_json)
        .unwrap_or_else(|e| panic!("Invalid JSON in validate_f12_memory_schema: {e}"));
    let mem_obj = val
        .get("memory")
        .and_then(|v| v.as_object())
        .unwrap_or_else(|| panic!("Missing 'memory' object in telemetry JSON:\n{raw_json}"));
    for k in [
        "gpu_vram_bytes",
        "working_set_bytes",
        "private_bytes",
        "vram_stats",
    ] {
        assert!(
            mem_obj.contains_key(k),
            "Missing memory key '{k}' in JSON:\n{raw_json}"
        );
    }
    let vram_obj = mem_obj
        .get("vram_stats")
        .and_then(|v| v.as_object())
        .unwrap_or_else(|| panic!("Missing 'memory.vram_stats' object in JSON:\n{raw_json}"));
    for k in [
        "static_geometry_bytes",
        "target_buffers_bytes",
        "particle_buffers_bytes",
        "uniform_bytes",
        "render_target_bytes",
        "total_bytes",
    ] {
        assert!(
            vram_obj.contains_key(k),
            "Missing memory.vram_stats key '{k}' in JSON:\n{raw_json}"
        );
    }

    let mem = report
        .memory
        .as_ref()
        .expect("TelemetryReport.memory must be Some");
    assert!(mem.gpu_vram_bytes > 0, "Expected gpu_vram_bytes > 0");
    assert!(mem.working_set_bytes > 0, "Expected working_set_bytes > 0");
    assert!(mem.private_bytes > 0, "Expected private_bytes > 0");
    assert_eq!(
        mem.vram_stats.total_bytes, mem.gpu_vram_bytes,
        "vram_stats.total_bytes ({}) != gpu_vram_bytes ({})",
        mem.vram_stats.total_bytes, mem.gpu_vram_bytes
    );
    let component_sum = mem.vram_stats.static_geometry_bytes
        + mem.vram_stats.target_buffers_bytes
        + mem.vram_stats.particle_buffers_bytes
        + mem.vram_stats.uniform_bytes
        + mem.vram_stats.render_target_bytes;
    assert_eq!(
        component_sum, mem.vram_stats.total_bytes,
        "vram_stats component sum ({component_sum}) != total_bytes ({})",
        mem.vram_stats.total_bytes
    );
    mem
}

/// Validates F13.4 `scorecard` analytics object keys, bounds, and consistency with `stats`.
pub fn validate_f13_analytics_schema<'a>(
    raw_json: &str,
    report: &'a TelemetryReport,
) -> &'a ScorecardReport {
    let val: Value = serde_json::from_str(raw_json)
        .unwrap_or_else(|e| panic!("Invalid JSON in validate_f13_analytics_schema: {e}"));
    let sc_obj = val
        .get("scorecard")
        .and_then(|v| v.as_object())
        .unwrap_or_else(|| panic!("Missing 'scorecard' object in telemetry JSON:\n{raw_json}"));
    for k in [
        "kill_total",
        "headshots",
        "bodyshots",
        "despawns",
        "time_per_kill_ms",
        "kills_per_sec",
        "acc_sectors",
        "rt_sectors_ms",
        "miss_sectors",
        "flick_error",
        "tracking",
    ] {
        assert!(
            sc_obj.contains_key(k),
            "Missing scorecard key '{k}' in JSON:\n{raw_json}"
        );
    }

    let miss_obj = sc_obj
        .get("miss_sectors")
        .and_then(|v| v.as_object())
        .expect("scorecard.miss_sectors must be an object");
    for k in [
        "right",
        "up_right",
        "up",
        "up_left",
        "left",
        "down_left",
        "down",
        "down_right",
    ] {
        assert!(
            miss_obj.contains_key(k),
            "Missing scorecard.miss_sectors key '{k}'"
        );
    }

    let flick_obj = sc_obj
        .get("flick_error")
        .and_then(|v| v.as_object())
        .expect("scorecard.flick_error must be an object");
    for k in [
        "sample_count",
        "undershoots",
        "on_targets",
        "overshoots",
        "mean_error_deg",
        "mean_abs_error_deg",
        "mean_distance_deg",
        "mean_shot_time_ms",
        "recent_samples_count",
    ] {
        assert!(
            flick_obj.contains_key(k),
            "Missing scorecard.flick_error key '{k}'"
        );
    }

    let track_obj = sc_obj
        .get("tracking")
        .and_then(|v| v.as_object())
        .expect("scorecard.tracking must be an object");
    for k in [
        "otr",
        "avg_time_on_ms",
        "avg_time_off_ms",
        "max_time_on_ms",
        "max_time_off_ms",
        "smoothness",
    ] {
        assert!(
            track_obj.contains_key(k),
            "Missing scorecard.tracking key '{k}'"
        );
    }

    let sc = report
        .scorecard
        .as_ref()
        .expect("TelemetryReport.scorecard must be Some");
    assert!(sc.time_per_kill_ms.is_finite() && sc.time_per_kill_ms >= 0.0);
    assert!(sc.kills_per_sec.is_finite() && sc.kills_per_sec >= 0.0);
    for (idx, acc) in sc.acc_sectors.iter().enumerate() {
        assert!(
            acc.is_finite() && (0.0..=100.0).contains(acc),
            "acc_sectors[{idx}] out of [0, 100]: {acc}"
        );
    }
    for (idx, rt) in sc.rt_sectors_ms.iter().enumerate() {
        assert!(
            rt.is_finite() && *rt >= 0.0,
            "rt_sectors_ms[{idx}] negative or non-finite: {rt}"
        );
    }

    let fe = &sc.flick_error;
    assert_eq!(
        fe.undershoots + fe.on_targets + fe.overshoots,
        fe.sample_count,
        "flick_error breakdown ({} + {} + {}) != sample_count ({})",
        fe.undershoots,
        fe.on_targets,
        fe.overshoots,
        fe.sample_count
    );
    assert!(fe.mean_abs_error_deg.is_finite() && fe.mean_abs_error_deg >= 0.0);
    assert!(fe.mean_distance_deg.is_finite() && fe.mean_distance_deg >= 0.0);
    assert!(fe.mean_shot_time_ms.is_finite() && fe.mean_shot_time_ms >= 0.0);

    let tr = &sc.tracking;
    assert!(
        tr.otr.is_finite() && (0.0..=1.0).contains(&tr.otr),
        "tracking.otr out of [0, 1]: {}",
        tr.otr
    );
    assert!(
        tr.smoothness.is_finite() && (0.0..=1.0).contains(&tr.smoothness),
        "tracking.smoothness out of [0, 1]: {}",
        tr.smoothness
    );
    assert!(tr.avg_time_on_ms.is_finite() && tr.avg_time_on_ms >= 0.0);
    assert!(tr.avg_time_off_ms.is_finite() && tr.avg_time_off_ms >= 0.0);
    assert!(tr.max_time_on_ms.is_finite() && tr.max_time_on_ms >= 0.0);
    assert!(tr.max_time_off_ms.is_finite() && tr.max_time_off_ms >= 0.0);

    if let Some(kt) = report.stats.kill_total {
        assert_eq!(
            kt, sc.kill_total,
            "stats.kill_total != scorecard.kill_total"
        );
    }
    if let Some(hs) = report.stats.headshots {
        assert_eq!(hs, sc.headshots, "stats.headshots != scorecard.headshots");
    }
    if let Some(bs) = report.stats.bodyshots {
        assert_eq!(bs, sc.bodyshots, "stats.bodyshots != scorecard.bodyshots");
    }
    if let Some(ds) = report.stats.despawns {
        assert_eq!(ds, sc.despawns, "stats.despawns != scorecard.despawns");
    }
    assert_eq!(
        sc.headshots + sc.bodyshots,
        report.stats.hits,
        "headshots ({}) + bodyshots ({}) != hits ({})",
        sc.headshots,
        sc.bodyshots,
        report.stats.hits
    );

    sc
}

/// Validates M3.6 `window_placement` telemetry object keys, invariants, and laptop-only bounds.
pub fn validate_m36_window_placement_schema<'a>(
    raw_json: &str,
    report: &'a TelemetryReport,
) -> &'a WindowPlacementReport {
    let val: Value = serde_json::from_str(raw_json)
        .unwrap_or_else(|e| panic!("Invalid JSON in validate_m36_window_placement_schema: {e}"));
    let wp_obj = val
        .get("window_placement")
        .and_then(|v| v.as_object())
        .unwrap_or_else(|| {
            panic!("Missing 'window_placement' object in telemetry JSON:\n{raw_json}")
        });
    for k in [
        "device_name",
        "friendly_name",
        "device_id",
        "is_primary",
        "is_internal",
        "is_dell",
        "background_mode",
        "hidden",
        "window_x",
        "window_y",
        "window_width",
        "window_height",
        "monitor_bounds",
        "actual_window_rect",
        "verified_on_target",
        "foreground_untouched",
    ] {
        assert!(
            wp_obj.contains_key(k),
            "Missing window_placement key '{k}' in JSON:\n{raw_json}"
        );
    }

    for bounds_key in ["monitor_bounds", "actual_window_rect"] {
        let b_obj = wp_obj
            .get(bounds_key)
            .and_then(|v| v.as_object())
            .unwrap_or_else(|| panic!("window_placement.{bounds_key} must be an object"));
        for k in ["left", "top", "right", "bottom"] {
            assert!(
                b_obj.contains_key(k),
                "Missing window_placement.{bounds_key}.{k} key"
            );
        }
    }

    assert_no_null_or_non_finite_numbers(
        val.get("window_placement")
            .expect("window_placement present"),
        "root.window_placement",
    );

    let wp = report
        .window_placement
        .as_ref()
        .expect("TelemetryReport.window_placement must be Some");
    assert!(
        !wp.device_name.trim().is_empty(),
        "window_placement.device_name must not be empty"
    );
    assert!(
        wp.verified_on_target,
        "window_placement.verified_on_target must be true, got {:?}",
        wp
    );
    assert!(
        wp.background_mode,
        "window_placement.background_mode must be true, got {:?}",
        wp
    );
    assert!(
        wp.foreground_untouched,
        "window_placement.foreground_untouched must be true (focus steal detected), got {:?}",
        wp
    );
    assert!(
        !wp.is_dell,
        "window_placement.is_dell must be false (window placed on Dell display '{}'), got {:?}",
        wp.device_name, wp
    );
    assert!(
        !wp.is_primary,
        "window_placement.is_primary must be false (window placed on primary display '{}'), got {:?}",
        wp.device_name, wp
    );
    assert!(
        wp.window_width > 0 && wp.window_height > 0,
        "window_placement window dimensions must be > 0, got {}x{}",
        wp.window_width,
        wp.window_height
    );
    assert!(
        wp.monitor_bounds.width() > 0 && wp.monitor_bounds.height() > 0,
        "window_placement.monitor_bounds must be non-empty, got {:?}",
        wp.monitor_bounds
    );
    assert!(
        wp.monitor_bounds.contains_rect(wp.actual_window_rect),
        "window_placement.actual_window_rect {:?} is not strictly contained inside monitor_bounds {:?}",
        wp.actual_window_rect,
        wp.monitor_bounds
    );
    wp
}
