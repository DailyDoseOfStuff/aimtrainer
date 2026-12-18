use crate::audio::{AudioConfig, AudioCueKind, AudioFeedback};
use crate::config::{
    AppConfig, GameProfileEntry, HudMode, UiScaleSetting, UserPrefs, present_mode_str,
    save_user_prefs,
};
use std::collections::BTreeMap;
use crate::menu::drills::game_idx;
use crate::menu::{
    AppPhase, ModeRunRecord, RecentSessionEntry, UiAction, UiDrawContext, UiState, draw_ui,
    reset_customizations_to_default,
};
use crate::monitor::{
    self, MonitorDescriptor, MonitorPreference, PlacementPlan, WindowPlacementReport,
};
use crate::pacing::FramePacer;
use crate::raw_input::{RawInputAction, RawInputManager, RawMouseEvent, drain_and_interleave};
use crate::scripted::ScriptedDriver;
use aim_core::camera::Camera;
use aim_core::drills::{Drill, DrillCustomConfig, DrillInput, DrillKind, look_angles};
use aim_core::hit::{HitZone, Ray};
use aim_core::profile::{FinderResult, Game};
use aim_core::replay::{
    CalibreReplay, CalibreReplayHeader, ChallengeProfileSnapshot, PERF_SCHEMA_VERSION, PerfEvent,
    PerfEventKind, PerfHeader, PerformanceFile, RawMouseDeltaRecord, ReplayEvent, ReplayEventKind,
    StatsCsvRow, export_stats_csv,
};
use aim_core::scenario::{
    BotArchetype, CategoryGroup, HIT_FLASH_DURATION_SECS, MapTheme, ScenarioConfig, ScenarioEngine,
    ScenarioPlayerInput, ScorecardMetrics, SessionStats, ShotOutcome,
};
use aim_core::scenario_history::{Run, ScenarioHistory};
use aim_core::sens_finder::{SensFinderSession, mode_cycle};
use aim_core::sensitivity::{GameId, SensitivityConfig, SensitivityRandomizer};
use aim_core::telemetry::{LatencySummary, TELEMETRY_CAPACITY, TelemetryRing};
use aim_core::weapon::{Kick, RecoilState, WeaponKind, apply_view_kick};
use aim_render::arena::MAX_TARGET_INSTANCES;
use aim_render::{
    ArenaTargetCosmetics, CrosshairBuilderConfig, CrosshairStyle, FrameEffects, HitEffectEvent,
    HitmarkerState, LowLatencyRenderOptions, RenderError, RenderSnapshot, Renderer, TargetMeshKind,
    TargetRenderInstance, VramStats, WeaponHand, WeaponViewmodelState,
};
use glam::{DVec3, Vec3};
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, KeyCode, NamedKey, PhysicalKey};
#[cfg(windows)]
use winit::platform::windows::WindowAttributesExtWindows;
#[cfg(windows)]
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::{CursorGrabMode, Window, WindowId};

#[derive(Debug, Clone, Copy, Serialize)]
pub struct MemoryReport {
    pub gpu_vram_bytes: u64,
    pub working_set_bytes: u64,
    pub private_bytes: u64,
    pub vram_stats: VramStats,
}

#[derive(Debug, Clone, Serialize)]
pub struct TelemetryReport {
    pub adapter_name: String,
    pub backend: String,
    pub present_mode: String,
    pub game: String,
    pub in_game_sens: f64,
    pub conversion_factor: f64,
    pub app_sens: f64,
    pub cm_per_360: f64,
    pub scenario: String,
    pub stats: SessionStats,
    pub telemetry: LatencySummary,
    pub memory: MemoryReport,
    // Additive F13 fields
    pub sens_x: f64,
    pub sens_y: f64,
    pub ads_enabled: bool,
    pub randomizer_enabled: bool,
    pub scorecard: ScorecardMetrics,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window_placement: Option<WindowPlacementReport>,
}

#[allow(dead_code)]
pub(crate) fn build_miss_hit_effect(camera: &Camera) -> HitEffectEvent {
    build_miss_hit_effect_with_color(camera, [1.0, 0.45, 0.25, 0.9])
}

pub(crate) fn build_miss_hit_effect_with_color(
    camera: &Camera,
    miss_color: [f32; 4],
) -> HitEffectEvent {
    build_miss_hit_effect_for_hand(camera, miss_color, WeaponHand::Right)
}

pub(crate) fn build_miss_hit_effect_for_hand(
    camera: &Camera,
    miss_color: [f32; 4],
    hand: WeaponHand,
) -> HitEffectEvent {
    let cam_pos = camera.position.as_vec3();
    let fwd = camera.forward().as_vec3().normalize();
    let right = camera.right().as_vec3().normalize();
    let muzzle = cam_pos + right * (0.06 * hand.sign_x()) + Vec3::new(0.0, -0.12, 0.0);
    let aim_point = cam_pos + fwd * 14.0;
    let delta = aim_point - muzzle;
    let tracer_len = delta.length().max(0.1);
    let dir = delta / tracer_len;
    HitEffectEvent::miss(muzzle, dir, tracer_len, miss_color)
}

/// Wrap an angle difference into [-PI, PI].
fn wrap_angle_rad(a: f64) -> f64 {
    (a + std::f64::consts::PI).rem_euclid(std::f64::consts::TAU) - std::f64::consts::PI
}

fn default_camera_pos() -> DVec3 {
    DVec3::new(0.0, 1.6, 0.0)
}

#[cfg(windows)]
fn extract_hwnd(window: &Window) -> isize {
    match window.window_handle() {
        Ok(handle) => match handle.as_raw() {
            RawWindowHandle::Win32(h) => h.hwnd.get(),
            _ => 0,
        },
        Err(_) => 0,
    }
}

#[cfg(not(windows))]
fn extract_hwnd(_window: &Window) -> isize {
    0
}

pub fn run(cfg: AppConfig) -> Result<(), String> {
    let event_loop = EventLoop::new().map_err(|e| format!("failed to create event loop: {e}"))?;
    event_loop.set_control_flow(ControlFlow::Poll);

    let mut app = AimApp::new(cfg);
    event_loop
        .run_app(&mut app)
        .map_err(|e| format!("event loop error: {e}"))?;

    if let Some(err) = app.fatal_error {
        return Err(err);
    }
    Ok(())
}

struct AimApp {
    cfg: AppConfig,
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    surface_size: (u32, u32),
    sens_cfg: SensitivityConfig,
    r6_multiplier: f64,
    ads_active: bool,
    randomizer: SensitivityRandomizer,
    scenario_cfg: ScenarioConfig,
    camera: Camera,
    engine: ScenarioEngine,
    telemetry: TelemetryRing,
    telemetry_scratch: Vec<u64>,
    hud_summary: LatencySummary,
    hud_vram_stats: VramStats,
    hud_mem_stats: aim_render::ProcessMemoryStats,
    hud_refresh_counter: u32,
    target_instances: Vec<TargetRenderInstance>,
    target_kinds: Vec<TargetMeshKind>,
    target_yaws_rad: Vec<f32>,
    target_head_flashes: Vec<f32>,
    target_health_ratios: Vec<f32>,
    target_pill_half_lengths: Vec<f32>,
    crosshair: CrosshairStyle,
    crosshair_builder: CrosshairBuilderConfig,
    world_brushes: Vec<aim_core::formats::BrushMesh>,
    replay_mouse_deltas: Vec<RawMouseDeltaRecord>,
    replay_events: Vec<ReplayEvent>,
    record_replay: bool,
    exports_written: bool,
    cosmetics: ArenaTargetCosmetics,
    render_options: LowLatencyRenderOptions,
    audio_cfg: AudioConfig,
    ui_scale: UiScaleSetting,
    hud_mode: HudMode,
    /// Aim recoil for the picked weapon (general scenarios only; drills keep their own).
    recoil: RecoilState,
    audio: AudioFeedback,
    raw_input: RawInputManager,
    raw_input_scratch: Vec<RawMouseEvent>,
    frame_pacer: FramePacer,
    ui_state: UiState,
    last_ui_interactive: bool,
    hitmarker: HitmarkerState,
    hitmarker_fade_rate: f32,
    weapon_recoil: f32,
    weapon_sway: [f32; 2],
    weapon_ads_blend: f32,
    left_mouse_held: bool,
    focused: bool,
    was_finished: bool,
    is_scripted: bool,
    background_mode: bool,
    window_hidden: bool,
    placement_plan: Option<PlacementPlan>,
    placement_verified: bool,
    monitors_snapshot: Vec<MonitorDescriptor>,
    occluded_scripted_frames: u32,
    scripted: ScriptedDriver,
    last_frame_start: Option<Instant>,
    last_frame_end: Option<Instant>,
    run_start_instant: Instant,
    run_start_qpc_ns: u64,
    telemetry_written: bool,
    exited: bool,
    fatal_error: Option<String>,
    selected_game_idx: usize,
    game_profiles: BTreeMap<String, GameProfileEntry>,
    show_boundary_walls: bool,
    /// Running Valorant/Overwatch drill; replaces `engine` for play while Some.
    drill: Option<Drill>,
    /// User state saved when a drill starts, restored when it ends.
    drill_saved: Option<DrillSaved>,
    drill_keys: DrillKeys,
    prefs_save_blocked: bool,
    pending_prefs_save: bool,
}

/// User sensitivity/camera/ADS/world saved while a drill (with its own profile) runs.
struct DrillSaved {
    sens_cfg: SensitivityConfig,
    camera: Camera,
    ads_active: bool,
    world_brushes: Vec<aim_core::formats::BrushMesh>,
}

#[derive(Debug, Default, Clone, Copy)]
struct DrillKeys {
    forward: bool,
    back: bool,
    left: bool,
    right: bool,
    jump: bool,
    crouch: bool,
}

impl AimApp {
    fn new(cfg: AppConfig) -> Self {
        let sens_cfg = cfg.sensitivity;
        let scenario_cfg = cfg.scenario;
        let mut camera = Camera::from_sensitivity_config(default_camera_pos(), &sens_cfg);
        camera.sync_from_sensitivity_config(&sens_cfg, cfg.ads_active);
        let engine = ScenarioEngine::new(scenario_cfg);
        let is_scripted = cfg.scripted_run;
        let background_mode = cfg.effective_background_mode();
        let scripted = ScriptedDriver::new(cfg.scripted_profile);
        let selected_game_idx = GameId::ALL_PRESETS
            .iter()
            .position(|g| g.cli_name() == sens_cfg.game.cli_name())
            .unwrap_or(0);
        let randomizer = SensitivityRandomizer::new(sens_cfg.randomizer);
        let audio = AudioFeedback::new(cfg.audio, is_scripted || background_mode);
        let raw_input = RawInputManager::new(!is_scripted && !background_mode);
        let frame_pacer = FramePacer::new();
        let crosshair = CrosshairStyle {
            size_px: cfg.crosshair.length_px,
            thickness_px: cfg.crosshair.thickness_px,
            gap_px: cfg.crosshair.center_gap_px,
            dot: cfg.crosshair.dot,
            color: cfg.crosshair.color,
        };

        let mut ui_state = UiState::new(scenario_cfg.kind, is_scripted);
        ui_state.weapon = cfg.weapon;
        ui_state.mode_options = cfg.mode_options.clone();
        ui_state.finder_cfg.mousepad_cm = cfg.mousepad_cm;
        ui_state.drill = crate::menu::drills::DrillUi::load(
            cfg.user_prefs_path
                .as_deref()
                .and_then(Path::parent)
                .map(Path::to_path_buf),
        );
        let mut game_profiles = cfg.game_profiles.clone();
        // Keep persistent game_profiles and drill profiles aligned on startup.
        for (game, game_id) in [(Game::Valorant, GameId::Valorant), (Game::Overwatch, GameId::Overwatch)] {
            let key = game_id.cli_name().to_string();
            if let Some(entry) = game_profiles.get(&key) {
                let dp = ui_state.drill.profile_mut(game);
                dp.sens = entry.in_game_sens;
                dp.dpi = entry.dpi;
                if game == Game::Overwatch {
                    dp.fov_h = entry.fov_deg.clamp(80.0, 103.0);
                }
            } else {
                let dp = ui_state.drill.profile(game);
                let mut entry = GameProfileEntry::default_for_game(game_id);
                entry.in_game_sens = dp.sens;
                entry.dpi = dp.dpi;
                entry.fov_deg = dp.fov_h;
                game_profiles.insert(key, entry);
            }
        }
        let show_boundary_walls = cfg.show_boundary_walls;
        if let Some(dir) = &ui_state.drill.prefs_dir {
            let (h, warn) = ScenarioHistory::load(&ScenarioHistory::path(dir));
            ui_state.scenario_history = h;
            ui_state.drill.status.extend(warn);
        }
        ui_state.countdown_secs = cfg.countdown_secs;
        let prefs_save_blocked = cfg.prefs_load_warning.is_some();
        if let Some(warn) = &cfg.prefs_load_warning {
            log::warn!("{warn}");
            ui_state.export_status = Some(warn.clone());
        }
        let last_ui_interactive = ui_state.is_ui_interactive(is_scripted);

        let mut app = Self {
            surface_size: (cfg.window_width, cfg.window_height),
            r6_multiplier: cfg.r6_multiplier,
            ads_active: cfg.ads_active,
            randomizer,
            crosshair_builder: cfg.crosshair,
            world_brushes: if cfg.world_brushes.is_empty() {
                engine.cover_meshes()
            } else {
                cfg.world_brushes.clone()
            },
            replay_mouse_deltas: Vec::new(),
            replay_events: Vec::new(),
            record_replay: cfg.export_replay_path.is_some() || cfg.export_perf_path.is_some(),
            exports_written: false,
            cosmetics: cfg.cosmetics,
            render_options: cfg.render_options,
            audio_cfg: cfg.audio,
            ui_scale: cfg.ui_scale,
            hud_mode: cfg.hud_mode,
            game_profiles,
            show_boundary_walls,
            recoil: RecoilState::new(
                scenario_cfg.kind.forced_weapon().unwrap_or(cfg.weapon),
                0xA11E,
            ),
            audio,
            raw_input,
            raw_input_scratch: Vec::with_capacity(256),
            frame_pacer,
            ui_state,
            last_ui_interactive,
            prefs_save_blocked,
            pending_prefs_save: false,
            cfg,
            window: None,
            renderer: None,
            sens_cfg,
            scenario_cfg,
            camera,
            engine,
            telemetry: TelemetryRing::new(),
            telemetry_scratch: Vec::with_capacity(TELEMETRY_CAPACITY),
            hud_summary: LatencySummary::default(),
            hud_vram_stats: VramStats::default(),
            hud_mem_stats: aim_render::ProcessMemoryStats::default(),
            hud_refresh_counter: 0,
            target_instances: Vec::with_capacity(MAX_TARGET_INSTANCES),
            target_kinds: Vec::with_capacity(MAX_TARGET_INSTANCES),
            target_yaws_rad: Vec::with_capacity(MAX_TARGET_INSTANCES),
            target_head_flashes: Vec::with_capacity(MAX_TARGET_INSTANCES),
            target_health_ratios: Vec::with_capacity(MAX_TARGET_INSTANCES),
            target_pill_half_lengths: Vec::with_capacity(MAX_TARGET_INSTANCES),
            crosshair,
            hitmarker: HitmarkerState::default(),
            hitmarker_fade_rate: 1.0 / 0.06,
            weapon_recoil: 0.0,
            weapon_sway: [0.0, 0.0],
            weapon_ads_blend: 0.0,
            left_mouse_held: false,
            focused: !background_mode,
            was_finished: false,
            is_scripted,
            background_mode,
            window_hidden: false,
            placement_plan: None,
            placement_verified: false,
            monitors_snapshot: Vec::new(),
            occluded_scripted_frames: 0,
            scripted,
            last_frame_start: None,
            last_frame_end: None,
            run_start_instant: Instant::now(),
            run_start_qpc_ns: crate::raw_input::now_qpc_ns(),
            telemetry_written: false,
            exited: false,
            fatal_error: None,
            selected_game_idx,
            drill: None,
            drill_saved: None,
            drill_keys: DrillKeys::default(),
        };
        if let Some(kind) = app.cfg.drill
            && app.is_scripted
        {
            app.start_drill(kind);
        }
        app
    }

    fn pause_active(&mut self) {
        if matches!(
            self.ui_state.phase,
            AppPhase::Playing | AppPhase::Countdown { .. }
        ) {
            self.ui_state.pre_pause_phase = Some(self.ui_state.phase);
            self.ui_state.phase = AppPhase::Paused;
            self.left_mouse_held = false;
            self.drill_keys = DrillKeys::default();
            if self.drill.is_none() && self.cfg.world_brushes.is_empty() {
                self.world_brushes = self.engine.cover_meshes();
                if let Some(renderer) = &mut self.renderer {
                    renderer.set_world_brushes(&self.world_brushes);
                }
            }
            self.sync_raw_input_capture();
        }
    }

    fn on_focus_changed(&mut self, focused: bool) {
        self.focused = !self.background_mode && focused;
        if !self.focused {
            self.left_mouse_held = false;
            self.drill_keys = DrillKeys::default();
            if self.drill.is_none() && self.cfg.world_brushes.is_empty() {
                self.world_brushes = self.engine.cover_meshes();
                if let Some(renderer) = &mut self.renderer {
                    renderer.set_world_brushes(&self.world_brushes);
                }
            }
            if !self.is_scripted && !self.background_mode {
                self.pause_active();
            }
        }
        self.sync_raw_input_capture();
    }

    fn handle_play_or_countdown_mouse_input(&mut self, button: MouseButton, state: ElementState) {
        if !self.is_scripted && self.is_active_play() {
            self.on_mouse_input(button, state);
        } else if !self.is_scripted
            && self.focused
            && matches!(self.ui_state.phase, AppPhase::Countdown { .. })
            && button == MouseButton::Left
        {
            self.left_mouse_held = state == ElementState::Pressed;
        }
    }

    fn handle_escape_key(&mut self) -> bool {
        match self.ui_state.phase {
            AppPhase::Playing | AppPhase::Countdown { .. } => {
                self.pause_active();
                if let Some(w) = &self.window {
                    self.sync_cursor(w);
                }
                true
            }
            AppPhase::Paused => {
                self.apply_ui_action(UiAction::Resume);
                true
            }
            AppPhase::Settings { .. } => {
                self.apply_ui_action(UiAction::BackFromSettings);
                true
            }
            AppPhase::SensFinderSetup => {
                self.ui_state.phase = AppPhase::MainMenu;
                true
            }
            AppPhase::RoundComplete
            | AppPhase::PlaylistComplete
            | AppPhase::SensFinderRoundReview
            | AppPhase::SensFinderPhase1Prompt
            | AppPhase::SensFinderSummary => {
                self.apply_ui_action(UiAction::BackToMainMenu);
                true
            }
            _ => false,
        }
    }

    fn is_active_play(&self) -> bool {
        self.focused && self.ui_state.phase == AppPhase::Playing && !self.round_finished()
    }

    fn is_look_allowed(&self) -> bool {
        self.focused
            && !self.round_finished()
            && matches!(
                self.ui_state.phase,
                AppPhase::Playing | AppPhase::Countdown { .. }
            )
    }

    fn sync_raw_input_capture(&self) {
        let should_capture = !self.is_scripted && !self.background_mode && self.is_look_allowed();
        self.raw_input.set_capture_active(should_capture);
    }

    fn drain_raw_input(&mut self) {
        self.raw_input_scratch.clear();
        self.raw_input.drain_into(&mut self.raw_input_scratch);
        if self.raw_input_scratch.is_empty() {
            return;
        }
        if self.record_replay {
            self.replay_mouse_deltas
                .extend(self.raw_input_scratch.iter().map(|ev| RawMouseDeltaRecord {
                    timestamp_ns: ev.timestamp_ns.saturating_sub(self.run_start_qpc_ns),
                    dx: ev.dx,
                    dy: ev.dy,
                    button_flags: u32::from(ev.button_flags),
                }));
        }
        let mut scratch = std::mem::take(&mut self.raw_input_scratch);
        drain_and_interleave(scratch.iter().copied(), |action| match action {
            RawInputAction::Delta(dx, dy) => {
                if self.is_look_allowed() {
                    self.on_mouse_motion(dx as f64, dy as f64);
                }
            }
            RawInputAction::LeftDown => {
                self.handle_play_or_countdown_mouse_input(MouseButton::Left, ElementState::Pressed);
            }
            RawInputAction::LeftUp => {
                self.handle_play_or_countdown_mouse_input(
                    MouseButton::Left,
                    ElementState::Released,
                );
            }
            RawInputAction::RightDown => {
                self.handle_play_or_countdown_mouse_input(
                    MouseButton::Right,
                    ElementState::Pressed,
                );
            }
        });
        scratch.clear();
        self.raw_input_scratch = scratch;
    }

    fn apply_hit_feedback(&mut self, is_headshot: bool, is_kill: bool) {
        let (hm_color, hm_scale, hm_dur, cue) = if is_headshot {
            (
                [1.0, 0.24, 0.24, 1.0],
                1.4,
                0.10_f32,
                AudioCueKind::Headshot,
            )
        } else if is_kill {
            ([1.0, 0.84, 0.22, 1.0], 1.25, 0.085_f32, AudioCueKind::Kill)
        } else {
            ([1.0, 1.0, 1.0, 1.0], 1.0, 0.06_f32, AudioCueKind::Hit)
        };
        self.hitmarker = HitmarkerState {
            alpha: 1.0,
            color: hm_color,
            scale: hm_scale,
        };
        self.hitmarker_fade_rate = 1.0 / hm_dur;
        self.audio.emit_cue(cue, self.engine.stats().streak);
    }

    fn snapshot_target_centers(&self) -> ([(u64, DVec3); 8], usize) {
        let mut center_snap = [(0_u64, DVec3::ZERO); 8];
        let snap_len = self.engine.targets().len().min(8);
        for (slot, t) in center_snap[..snap_len]
            .iter_mut()
            .zip(self.engine.targets().iter())
        {
            *slot = (t.id, t.aim_point());
        }
        (center_snap, snap_len)
    }

    fn emit_shot_outcome_feedback(
        &mut self,
        outcome: ShotOutcome,
        ray: &Ray,
        center_snap: &[(u64, DVec3)],
        prev_headshots: u64,
        prev_kills: u64,
    ) {
        if !matches!(outcome, ShotOutcome::Ignored) {
            self.weapon_recoil = self.recoil.profile().visual_kick;
        }
        if self.record_replay {
            let timestamp_ns = self.run_start_instant.elapsed().as_nanos() as u64;
            let yaw_rad = ray.dir.x.atan2(ray.dir.z) as f32;
            let pitch_rad = (ray.dir.y.clamp(-1.0, 1.0)).asin() as f32;
            self.replay_events.push(ReplayEvent {
                timestamp_ns,
                kind: ReplayEventKind::ShotFired {
                    yaw_rad,
                    pitch_rad,
                    is_hit: matches!(outcome, ShotOutcome::Hit { .. }),
                },
            });
            if let ShotOutcome::Hit {
                target_id,
                distance,
            } = outcome
            {
                let impact = (ray.origin + ray.dir * distance).as_vec3().to_array();
                self.replay_events.push(ReplayEvent {
                    timestamp_ns,
                    kind: ReplayEventKind::TargetHit {
                        target_id: target_id as u32,
                        pos: impact,
                        damage: 100.0,
                        is_headshot: self.engine.stats().headshots > prev_headshots,
                    },
                });
                if self.engine.stats().kill_total > prev_kills {
                    self.replay_events.push(ReplayEvent {
                        timestamp_ns,
                        kind: ReplayEventKind::TargetKill {
                            target_id: target_id as u32,
                            ttk_ms: 0.0,
                        },
                    });
                }
            }
        }
        match outcome {
            ShotOutcome::Hit {
                target_id,
                distance,
            } => {
                let is_headshot = self.engine.stats().headshots > prev_headshots;
                let is_kill = self.engine.stats().kill_total > prev_kills;
                self.apply_hit_feedback(is_headshot, is_kill);

                let impact_pos = (ray.origin + ray.dir * distance).as_vec3();
                let radial_normal = center_snap
                    .iter()
                    .find(|(id, _)| *id == target_id)
                    .map(|(_, c)| (impact_pos - c.as_vec3()).normalize_or_zero())
                    .filter(|n| n.length_squared() > 1e-6)
                    .unwrap_or_else(|| (-ray.dir).as_vec3().normalize());
                let spark_color = if is_headshot {
                    [0.35, 0.95, 1.0, 1.0]
                } else {
                    [1.0, 0.85, 0.25, 1.0]
                };
                if let Some(renderer) = &mut self.renderer {
                    renderer.emit_hit_effect(HitEffectEvent::hit(
                        impact_pos,
                        radial_normal,
                        spark_color,
                    ));
                }
            }
            ShotOutcome::Miss => {
                self.audio.emit_cue(AudioCueKind::Miss, 0);
                if let Some(renderer) = &mut self.renderer {
                    renderer.emit_hit_effect(build_miss_hit_effect_for_hand(
                        &self.camera,
                        self.cosmetics.miss_target_color,
                        self.cosmetics.weapon_hand,
                    ));
                }
            }
            ShotOutcome::Ignored => {}
        }
    }

    fn sync_cursor(&self, window: &Window) {
        self.sync_raw_input_capture();
        if self.is_scripted || self.background_mode {
            return;
        }
        let should_grab =
            self.ui_state
                .allows_cursor_lock(self.is_scripted, self.focused, self.round_finished());
        if should_grab {
            if window.set_cursor_grab(CursorGrabMode::Locked).is_err() {
                let _ = window.set_cursor_grab(CursorGrabMode::Confined);
            }
            window.set_cursor_visible(false);
        } else {
            let _ = window.set_cursor_grab(CursorGrabMode::None);
            window.set_cursor_visible(true);
        }
    }

    fn on_mouse_motion(&mut self, dx: f64, dy: f64) {
        if dx == 0.0 && dy == 0.0 {
            return;
        }
        let t0 = Instant::now();
        let (ax, ay) = self
            .sens_cfg
            .app_sensitivity_xy(self.ads_active, self.randomizer.current_multiplier());
        let (yaw0, pitch0) = (self.camera.yaw_rad, self.camera.pitch_rad);
        self.camera.apply_raw_mouse_delta_xy(dx, dy, ax, ay);
        if self.recoil.profile().has_view_kick() {
            let dyaw = wrap_angle_rad(self.camera.yaw_rad - yaw0).to_degrees();
            let dpitch = (self.camera.pitch_rad - pitch0).to_degrees();
            self.recoil.absorb_player_input(dyaw, dpitch);
        }
        self.weapon_sway[0] = (self.weapon_sway[0] - (dx as f32) * 0.00010).clamp(-0.022, 0.022);
        self.weapon_sway[1] = (self.weapon_sway[1] + (dy as f32) * 0.00010).clamp(-0.018, 0.018);
        let proc_ns = t0.elapsed().as_nanos() as u64;
        self.telemetry.record_input_proc(proc_ns);
    }

    fn on_mouse_input(&mut self, button: MouseButton, state: ElementState) {
        if button == MouseButton::Right {
            if state == ElementState::Pressed && self.sens_cfg.ads.enabled {
                self.ads_active = !self.ads_active;
                self.camera
                    .sync_from_sensitivity_config(&self.sens_cfg, self.ads_active);
            }
            return;
        }
        if button != MouseButton::Left {
            return;
        }
        match state {
            ElementState::Pressed => {
                self.left_mouse_held = true;
                if self.drill.is_some() {
                    self.drill_shoot();
                } else if !self.engine.config().kind.is_tracking() {
                    if self.ui_state.phase == AppPhase::Playing {
                        // The weapon's fire rate decides whether this click fires.
                        if let Some(kick) = self.recoil.try_fire() {
                            self.fire_click_shot(Some(kick));
                        }
                    } else {
                        self.fire_click_shot(None);
                    }
                } else if self.ui_state.phase == AppPhase::Playing
                    && !self.recoil.is_automatic()
                    && self.recoil.profile().has_view_kick()
                    && let Some(kick) = self.recoil.try_fire()
                {
                    // Tracking: the gun "fires" on click so a heavy weapon still kicks.
                    self.apply_kick(kick);
                }
            }
            ElementState::Released => {
                self.left_mouse_held = false;
            }
        }
    }

    /// One click shot against the scenario. `kick` is the weapon's recoil for this
    /// shot; it lands after the shot so the bullet goes where the crosshair was.
    fn fire_click_shot(&mut self, kick: Option<Kick>) {
        // Snapshot up to 8 target centers on stack so we can compute exact radial normal
        // after handle_shot respawns the hit target.
        let (center_snap, snap_len) = self.snapshot_target_centers();

        let prev_headshots = self.engine.stats().headshots;
        let prev_kills = self.engine.stats().kill_total;
        let t0 = Instant::now();
        let ray = self.camera.ray();
        let now_ns = self.run_start_instant.elapsed().as_nanos() as u64;
        let outcome = self.engine.handle_shot(&ray, now_ns);
        let proc_ns = t0.elapsed().as_nanos() as u64;
        self.telemetry.record_input_proc(proc_ns);

        self.emit_shot_outcome_feedback(
            outcome,
            &ray,
            &center_snap[..snap_len],
            prev_headshots,
            prev_kills,
        );
        if let Some(kick) = kick
            && !matches!(outcome, ShotOutcome::Ignored)
        {
            self.apply_kick(kick);
        }
    }

    /// The recoil profile in play: the scenario's own (recoil practice) or the player's pick.
    fn effective_weapon(&self) -> WeaponKind {
        self.scenario_cfg
            .kind
            .forced_weapon()
            .unwrap_or(self.ui_state.weapon)
    }

    fn sync_weapon(&mut self) {
        let want = self.effective_weapon();
        if self.recoil.kind() != want {
            self.recoil = RecoilState::new(want, 0xA11E);
        }
    }

    fn apply_kick(&mut self, kick: Kick) {
        let [_, applied_pitch] = apply_view_kick(&mut self.camera, kick.yaw_deg, kick.pitch_deg);
        self.recoil
            .clip_outstanding_pitch(kick.pitch_deg, applied_pitch);
        self.weapon_recoil = self.weapon_recoil.max(kick.visual);
    }

    /// Full-auto weapons keep firing while the button is held.
    fn tick_weapon(&mut self, dt_secs: f64) {
        let [ry, rp] = self.recoil.tick(dt_secs);
        apply_view_kick(&mut self.camera, ry, rp);
        if !(self.left_mouse_held && self.recoil.is_automatic()) {
            return;
        }
        if self.engine.active_rules().auto_fire {
            // The scenario sets its own fire rate; the weapon only adds its kick.
            return;
        }
        let tracking = self.engine.config().kind.is_tracking();
        // A long frame can owe more than one round; cap it so a hitch can't dump a burst.
        for _ in 0..4 {
            let Some(kick) = self.recoil.try_fire() else {
                break;
            };
            if tracking {
                self.apply_kick(kick);
            } else {
                self.fire_click_shot(Some(kick));
            }
        }
    }

    fn reset_session(&mut self, window: Option<&Window>, enter_playing: bool) {
        self.engine = ScenarioEngine::new(self.scenario_cfg);
        self.ads_active = self.cfg.ads_active && self.drill.is_none();
        self.randomizer.reset();
        let cam_pos = self
            .drill
            .as_ref()
            .map_or_else(|| self.engine.eye(), Drill::eye);
        self.camera = Camera::from_sensitivity_config(cam_pos, &self.sens_cfg);
        self.drill_keys = DrillKeys::default();
        if self.drill.is_none() && self.cfg.world_brushes.is_empty() {
            self.world_brushes = self.engine.cover_meshes();
            if let Some(renderer) = &mut self.renderer {
                renderer.set_world_brushes(&self.world_brushes);
            }
        }
        self.camera
            .sync_from_sensitivity_config(&self.sens_cfg, self.ads_active);
        self.telemetry.clear();
        self.replay_mouse_deltas.clear();
        self.replay_events.clear();
        self.hud_summary = LatencySummary::default();
        self.hitmarker = HitmarkerState::default();
        self.weapon_recoil = 0.0;
        self.recoil.reset();
        self.sync_weapon();
        self.weapon_sway = [0.0, 0.0];
        self.weapon_ads_blend = if self.ads_active { 1.0 } else { 0.0 };
        self.left_mouse_held = false;
        self.was_finished = false;
        self.ui_state.pre_pause_phase = None;
        self.ui_state.export_status = None;
        if enter_playing {
            self.ui_state.phase = AppPhase::Playing;
        }
        self.last_frame_start = Some(Instant::now());
        self.last_frame_end = None;
        self.run_start_instant = Instant::now();
        self.run_start_qpc_ns = crate::raw_input::now_qpc_ns();
        if let Some(w) = window {
            self.sync_cursor(w);
        }
    }

    fn start_round_with_countdown(&mut self) {
        let win = self.window.clone();
        self.reset_session(win.as_deref(), false);
        let started_immediately = self.ui_state.begin_countdown_or_play();
        if started_immediately {
            self.audio.emit_cue(AudioCueKind::CountdownGo, 0);
        }
        if let Some(w) = &self.window {
            self.sync_cursor(w);
        }
    }

    fn restore_finder_baseline_if_needed(&mut self) {
        if let Some(finder) = self.ui_state.finder_session.take()
            && !self.ui_state.finder_applied
        {
            self.sens_cfg = finder.base_sens_cfg;
        }
        if let Some(dur) = self.ui_state.saved_normal_duration_secs.take() {
            self.scenario_cfg.duration_secs = dur;
        }
        if let Some(kind) = self.ui_state.current_playlist_mode() {
            self.scenario_cfg.kind = kind;
            self.scenario_cfg.size_tier = self.ui_state.size_tier_for(kind);
        }
        self.randomizer.set_config(self.sens_cfg.randomizer);
        if !self.sens_cfg.ads.enabled {
            self.ads_active = false;
        }
        self.camera
            .sync_from_sensitivity_config(&self.sens_cfg, self.ads_active);
        self.save_user_prefs_if_configured();
    }

    fn save_user_prefs_if_configured(&mut self) {
        if self.is_scripted || self.prefs_save_blocked {
            return;
        }
        let Some(path) = self.cfg.user_prefs_path.as_deref() else {
            return;
        };
        // Never persist a drill's temporary profile or an unapplied finder trial's sens/duration.
        let sens = if let Some(s) = self.drill_saved.as_ref() {
            &s.sens_cfg
        } else if let Some(finder) = self.ui_state.finder_session.as_ref()
            && !self.ui_state.finder_applied
        {
            &finder.base_sens_cfg
        } else {
            &self.sens_cfg
        };
        let duration_secs = self
            .ui_state
            .saved_normal_duration_secs
            .unwrap_or(self.scenario_cfg.duration_secs);
        let active_key = sens.game.cli_name().to_string();
        self.game_profiles.insert(
            active_key,
            GameProfileEntry::from_active(
                sens,
                self.r6_multiplier,
                self.ui_state.weapon,
                self.crosshair_builder,
            ),
        );
        let prefs = UserPrefs {
            game: sens.game.cli_name().to_string(),
            in_game_sens: sens.in_game_sens,
            dpi: sens.dpi,
            r6_multiplier: self.r6_multiplier,
            fov_deg: sens.fov_deg,
            invert_y: sens.invert_y,
            ads: sens.ads,
            randomizer: sens.randomizer,
            duration_secs,
            countdown_secs: self.ui_state.countdown_secs,
            crosshair: self.crosshair_builder,
            cosmetics: self.cosmetics,
            render_options: self.render_options,
            audio: self.audio_cfg,
            ui_scale: self.ui_scale,
            hud_mode: self.hud_mode,
            weapon: self.ui_state.weapon,
            mousepad_cm: self.ui_state.finder_cfg.mousepad_cm,
            game_profiles: self.game_profiles.clone(),
            target_size_scale: self.scenario_cfg.sanitized_target_size_scale(),
            strafe_speed_scale: self.scenario_cfg.sanitized_strafe_speed_scale(),
            allow_free_movement: self.scenario_cfg.allow_free_movement,
            target_count_override: self.scenario_cfg.target_count_override,
            bounds_mode: self.scenario_cfg.bounds_mode,
            show_boundary_walls: self.show_boundary_walls,
            varied_target_sizes: self.scenario_cfg.varied_target_sizes,
            mode_options: self.ui_state.mode_options.clone(),
        };
        match save_user_prefs(path, &prefs) {
            Ok(()) => {
                self.ui_state.saved_toast_until = Some(Instant::now() + Duration::from_secs(2));
            }
            Err(e) => {
                log::warn!("failed to save preferences to {}: {e}", path.display());
                self.ui_state.export_status = Some(format!("Prefs save failed: {e}"));
            }
        }
    }

    fn process_pref_save(&mut self, pref_changed: bool, dragging: bool) {
        if pref_changed {
            self.pending_prefs_save = true;
        }
        if self.pending_prefs_save && !dragging {
            self.pending_prefs_save = false;
            self.save_user_prefs_if_configured();
        }
    }

    fn round_finished(&self) -> bool {
        self.drill
            .as_ref()
            .map_or_else(|| self.engine.is_finished(), Drill::is_finished)
    }

    /// Switches to the drill's game profile (sens, FOV, eye height, cover) and starts a round.
    fn start_drill(&mut self, kind: DrillKind) {
        if self.drill_saved.is_none() {
            self.drill_saved = Some(DrillSaved {
                sens_cfg: self.sens_cfg,
                camera: self.camera,
                ads_active: self.ads_active,
                world_brushes: std::mem::take(&mut self.world_brushes),
            });
        }
        let dui = &mut self.ui_state.drill;
        dui.result = None;
        // Game drills use their own profile; General drills the selected one.
        let game = kind.profile_game(dui.game);
        let mut profile = dui.profile(game).clone();
        let profile_key = match game {
            Game::Valorant => GameId::Valorant.cli_name(),
            Game::Overwatch => GameId::Overwatch.cli_name(),
        };
        if let Some(saved) = self.game_profiles.get(profile_key) {
            profile.sens = saved.in_game_sens;
            profile.dpi = saved.dpi;
            if game == Game::Overwatch {
                profile.fov_h = saved.fov_deg.clamp(80.0, 103.0);
            }
        }
        let level = dui.history(game).level(kind);
        let seed = if self.is_scripted {
            self.scenario_cfg.seed
        } else {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_nanos() as u64)
        };
        self.sens_cfg = profile.to_sensitivity_config();
        let drill_custom = DrillCustomConfig {
            strafe_speed_scale: self.scenario_cfg.sanitized_strafe_speed_scale(),
            target_size_scale: self.scenario_cfg.sanitized_target_size_scale(),
            bounds_mode: self.scenario_cfg.bounds_mode,
            show_boundary_walls: self.show_boundary_walls,
        };
        let drill = Drill::new(kind, profile, level, seed, self.scenario_cfg.duration_secs)
            .with_custom(drill_custom);
        if let Some(fov) = drill.scope_fov() {
            // Scoped weapon: aim-down-sights zooms to the weapon's FOV.
            self.sens_cfg.ads.zoom_fov_deg = fov;
        }
        self.world_brushes = drill.cover_meshes();
        if let Some(renderer) = &mut self.renderer {
            renderer.set_world_brushes(&self.world_brushes);
        }
        self.drill = Some(drill);
        self.randomizer.set_config(self.sens_cfg.randomizer);
        self.update_drill_hud();
        self.start_round_with_countdown();
    }

    /// Restores the user's sens/camera/ADS/world after a drill. No-op when none ran.
    fn end_drill(&mut self) {
        self.drill = None;
        self.drill_keys = DrillKeys::default();
        if self.drill.is_none() && self.cfg.world_brushes.is_empty() {
            self.world_brushes = self.engine.cover_meshes();
            if let Some(renderer) = &mut self.renderer {
                renderer.set_world_brushes(&self.world_brushes);
            }
        }
        self.ui_state.drill.hud = None;
        self.ui_state.drill.result = None;
        if let Some(s) = self.drill_saved.take() {
            self.sens_cfg = s.sens_cfg;
            self.camera = s.camera;
            self.ads_active = s.ads_active;
            self.world_brushes = s.world_brushes;
            self.randomizer.set_config(self.sens_cfg.randomizer);
        }
        if let Some(renderer) = &mut self.renderer {
            renderer.set_world_brushes(&self.world_brushes);
        }
    }

    fn frame_world_brushes(
        world_brushes: &[aim_core::formats::BrushMesh],
    ) -> Option<&[aim_core::formats::BrushMesh]> {
        Some(world_brushes)
    }

    fn drill_input(&self) -> DrillInput {
        let k = self.drill_keys;
        DrillInput {
            forward: k.forward,
            back: k.back,
            left: k.left,
            right: k.right,
            jump: k.jump,
            crouch: k.crouch,
            fire: self.left_mouse_held,
            aim: self.camera.ray(),
        }
    }

    fn scenario_player_input(&self) -> ScenarioPlayerInput {
        let k = self.drill_keys;
        ScenarioPlayerInput {
            forward: k.forward,
            back: k.back,
            left: k.left,
            right: k.right,
            jump: k.jump,
            crouch: k.crouch,
            aim_dir: self.camera.forward(),
        }
    }

    fn drill_shoot(&mut self) {
        let Some(drill) = &mut self.drill else {
            return;
        };
        if drill.is_finished() {
            return;
        }
        let zone = drill.shoot(self.camera.ray());
        self.weapon_recoil = 1.0;
        match zone {
            Some(HitZone::Head) => self.apply_hit_feedback(true, false),
            Some(HitZone::Body) => self.apply_hit_feedback(false, false),
            None => {
                self.audio.emit_cue(AudioCueKind::Miss, 0);
                if let Some(renderer) = &mut self.renderer {
                    renderer.emit_hit_effect(build_miss_hit_effect_for_hand(
                        &self.camera,
                        self.cosmetics.miss_target_color,
                        self.cosmetics.weapon_hand,
                    ));
                }
            }
        }
    }

    fn update_drill_hud(&mut self) {
        self.ui_state.drill.hud = self.drill.as_ref().map(|d| {
            let m = d.metrics();
            crate::menu::drills::DrillHud {
                kind: d.kind(),
                game: d.game(),
                level: d.level(),
                time_left: (d.duration() - d.elapsed()).max(0.0),
                duration: d.duration(),
                score: m.score,
                hits: m.hits,
                shots: m.shots,
                speed: d.player_speed(),
                recoil_deg: d.recoil_offset_deg().length(),
                weapon: d.weapon_label().map(str::to_string),
                charge: d.weapon_charge(),
            }
        });
    }

    /// Runs the end-of-round work exactly once per round (`was_finished` resets per round).
    fn handle_round_end_once(&mut self) {
        if !self.round_finished() || self.was_finished {
            return;
        }
        self.was_finished = true;
        self.left_mouse_held = false;
        self.drill_keys = DrillKeys::default();
        if self.drill.is_none() && self.cfg.world_brushes.is_empty() {
            self.world_brushes = self.engine.cover_meshes();
            if let Some(renderer) = &mut self.renderer {
                renderer.set_world_brushes(&self.world_brushes);
            }
        }
        self.sync_raw_input_capture();
        if self.drill.is_some() {
            self.update_drill_hud();
            if self.is_scripted {
                self.print_drill_metrics_json();
            } else {
                self.on_drill_round_finished();
            }
        } else if !self.is_scripted {
            self.on_interactive_round_finished();
        }
    }

    /// Scripted `--drill` run end: metrics JSON to stdout. Nothing is written to disk.
    fn print_drill_metrics_json(&self) {
        let Some(d) = &self.drill else {
            return;
        };
        let out = serde_json::json!({
            "drill": d.kind().slug(),
            "game": d.game().slug(),
            "level": d.level(),
            "duration_secs": d.duration(),
            "metrics": d.metrics(),
        });
        println!("{out}");
    }

    /// Interactive drill round end: record history once, show the results panel.
    fn on_drill_round_finished(&mut self) {
        let Some(d) = &self.drill else {
            return;
        };
        let (game, kind, metrics) = (d.game(), d.kind(), d.metrics());
        self.ui_state.drill.record(game, kind, metrics);
        self.ui_state.phase = AppPhase::RoundComplete;
        if let Some(window) = &self.window {
            self.sync_cursor(window);
        }
    }

    fn apply_finder_recommendation(&mut self) {
        let Some(finder) = &mut self.ui_state.finder_session else {
            return;
        };
        let rec = finder.recommend();
        let rec_cfg = finder.sens_config_for_multiplier(rec.recommended_multiplier);
        finder.base_sens_cfg.in_game_sens = rec_cfg.in_game_sens;
        finder.base_sens_cfg.sens_x = rec_cfg.sens_x;
        finder.base_sens_cfg.sens_y = rec_cfg.sens_y;
        self.sens_cfg = finder.base_sens_cfg;
        self.ui_state.finder_applied = true;
        self.randomizer.set_config(self.sens_cfg.randomizer);
        self.camera
            .sync_from_sensitivity_config(&self.sens_cfg, self.ads_active);
        self.save_user_prefs_if_configured();

        let Some(game) = Game::from_game_id(self.sens_cfg.game) else {
            return;
        };
        let p = &mut self.ui_state.drill.profiles[game_idx(game)];
        p.finder = Some(FinderResult {
            cm_per_360: rec.recommended_cm_per_360,
            confidence_pct: rec.confidence_pct,
        });
        // Same cm/360 at the profile's own DPI, so drills feel the same.
        p.sens = 360.0 * 2.54
            / (game.game_id().yaw_deg_per_count() * p.dpi * rec.recommended_cm_per_360);
        self.ui_state.drill.save_profile(game);
    }

    fn on_interactive_round_finished(&mut self) {
        let stats = *self.engine.stats();
        let scorecard = self.engine.scorecard();
        if let Some(finder) = &mut self.ui_state.finder_session {
            finder.record_trial_with_insights(
                &stats,
                &scorecard,
                Some(self.engine.kinematic_insights()),
            );
            if finder.is_awaiting_phase1_decision() {
                self.ui_state.phase = AppPhase::SensFinderPhase1Prompt;
            } else if finder.is_complete() {
                self.sens_cfg = finder.base_sens_cfg;
                self.randomizer.set_config(self.sens_cfg.randomizer);
                self.camera
                    .sync_from_sensitivity_config(&self.sens_cfg, self.ads_active);
                self.ui_state.phase = AppPhase::SensFinderSummary;
            } else {
                self.ui_state.phase = AppPhase::SensFinderRoundReview;
            }
        } else {
            self.ui_state.push_recent_session(RecentSessionEntry {
                kind: self.scenario_cfg.kind,
                score: stats.score,
                accuracy_pct: stats.accuracy_pct,
                time_per_kill_ms: scorecard.time_per_kill_ms,
            });
            self.ui_state.best_before_run = self
                .ui_state
                .best_for_scenario(self.scenario_cfg.kind)
                .map(|(_, score)| score);
            self.ui_state.scenario_history.record(
                self.scenario_cfg.kind,
                Run {
                    score: stats.score,
                    accuracy_pct: stats.accuracy_pct,
                    time_per_kill_ms: scorecard.time_per_kill_ms,
                },
            );
            if let Some(dir) = &self.ui_state.drill.prefs_dir {
                let path = ScenarioHistory::path(dir);
                if let Err(e) = self.ui_state.scenario_history.save(&path) {
                    log::warn!("failed to save {}: {e}", path.display());
                }
            }
            self.ui_state.playlist_results.push(ModeRunRecord {
                kind: self.scenario_cfg.kind,
                stats,
                scorecard,
                mean_fps: self.hud_summary.fps,
                cm_per_360: self.sens_cfg.cm_per_360(),
            });
            if self.ui_state.playlist_index + 1 < self.ui_state.selected_modes.len() {
                self.ui_state.phase = AppPhase::RoundComplete;
            } else {
                self.ui_state.phase = AppPhase::PlaylistComplete;
            }
        }
        if let Some(window) = &self.window {
            self.sync_cursor(window);
        }
    }

    fn handle_ui_action(&mut self, action: UiAction, event_loop: &ActiveEventLoop) {
        if action == UiAction::Quit {
            self.write_artifacts_if_needed();
            self.exited = true;
            event_loop.exit();
            return;
        }
        self.apply_ui_action(action);
    }

    fn apply_ui_action(&mut self, action: UiAction) {
        match action {
            UiAction::StartPlaylist => {
                if self.ui_state.selected_modes.is_empty() {
                    return;
                }
                self.end_drill();
                self.restore_finder_baseline_if_needed();
                self.ui_state.playlist_index = 0;
                self.ui_state.playlist_results.clear();
                if let Some(kind) = self.ui_state.current_playlist_mode() {
                    self.scenario_cfg.kind = kind;
                    self.ui_state.apply_mode_options(kind, &mut self.scenario_cfg);
                    self.start_round_with_countdown();
                }
            }
            UiAction::OpenSettings { from_pause } => {
                self.ui_state.phase = AppPhase::Settings { from_pause };
                if let Some(w) = &self.window {
                    self.sync_cursor(w);
                }
            }
            UiAction::OpenSensSettings => {
                self.ui_state.drill.clear_playlist();
                self.ui_state.playlist_index = 0;
                self.ui_state.playlist_results.clear();
                self.end_drill();
                self.restore_finder_baseline_if_needed();
                self.ui_state.nav_tab = crate::menu::NavTab::Settings;
                self.ui_state.settings_section =
                    crate::menu::settings::SettingsSection::Sensitivity;
                self.ui_state.phase = AppPhase::MainMenu;
                let win = self.window.clone();
                self.reset_session(win.as_deref(), false);
            }
            UiAction::BackFromSettings => {
                let from_pause =
                    matches!(self.ui_state.phase, AppPhase::Settings { from_pause: true });
                self.ui_state.phase = if from_pause {
                    AppPhase::Paused
                } else {
                    AppPhase::MainMenu
                };
            }
            UiAction::ResetDefaults => {
                if self.ui_state.finder_session.is_some() || self.drill.is_some() {
                    return;
                }
                reset_customizations_to_default(
                    &mut self.sens_cfg,
                    &mut self.r6_multiplier,
                    &mut self.selected_game_idx,
                    &mut self.scenario_cfg,
                    &mut self.crosshair_builder,
                    &mut self.cosmetics,
                    &mut self.render_options,
                    &mut self.audio_cfg,
                    &mut self.ui_state,
                );
                if !self.sens_cfg.ads.enabled {
                    self.ads_active = false;
                }
                self.camera
                    .sync_from_sensitivity_config(&self.sens_cfg, self.ads_active);
                self.randomizer.set_config(self.sens_cfg.randomizer);
                if let Some(renderer) = &mut self.renderer {
                    renderer.set_max_queued_frames(self.render_options.max_queued_frames);
                    renderer.set_post_processing_fx(self.render_options.post_processing_fx);
                }
                self.audio
                    .set_config(self.audio_cfg, self.is_scripted || self.background_mode);
                self.ui_scale = UiScaleSetting::Auto;
                self.hud_mode = HudMode::Standard;
                self.show_boundary_walls = true;
                self.save_user_prefs_if_configured();
            }
            UiAction::Resume => {
                let target_phase = self
                    .ui_state
                    .pre_pause_phase
                    .take()
                    .unwrap_or(AppPhase::Playing);
                self.ui_state.phase = target_phase;
                self.last_frame_start = Some(Instant::now());
                if let Some(w) = &self.window {
                    self.sync_cursor(w);
                }
            }
            UiAction::RestartRound => match self.drill.as_ref().map(Drill::kind) {
                Some(kind) => self.start_drill(kind),
                None => self.start_round_with_countdown(),
            },
            UiAction::StartDrill(kind) => {
                self.ui_state.drill.clear_playlist();
                self.start_drill(kind);
            }
            UiAction::StartDrillPlaylist(tag) => {
                if let Some(kind) = self.ui_state.drill.start_playlist(tag) {
                    self.start_drill(kind);
                }
            }
            UiAction::NextPlaylistDrill => {
                if let Some(kind) = self.ui_state.drill.advance_playlist() {
                    self.start_drill(kind);
                }
            }
            UiAction::NextPlaylistMode => {
                if self.ui_state.playlist_index + 1 < self.ui_state.selected_modes.len() {
                    self.ui_state.playlist_index += 1;
                    if let Some(kind) = self.ui_state.current_playlist_mode() {
                        self.scenario_cfg.kind = kind;
                        self.ui_state.apply_mode_options(kind, &mut self.scenario_cfg);
                        self.start_round_with_countdown();
                    }
                }
            }
            UiAction::ReplayPlaylistMode => {
                if self.ui_state.playlist_results.len() > self.ui_state.playlist_index {
                    self.ui_state.playlist_results.pop();
                }
                self.start_round_with_countdown();
            }
            UiAction::BackToMainMenu => {
                self.ui_state.drill.clear_playlist();
                self.ui_state.playlist_index = 0;
                self.ui_state.playlist_results.clear();
                self.end_drill();
                self.restore_finder_baseline_if_needed();
                self.ui_state.phase = AppPhase::MainMenu;
                let win = self.window.clone();
                self.reset_session(win.as_deref(), false);
            }
            UiAction::OpenSensFinderSetup => {
                self.ui_state.phase = AppPhase::SensFinderSetup;
            }
            UiAction::StartSensFinder => {
                self.end_drill();
                if self.ui_state.saved_normal_duration_secs.is_none() {
                    self.ui_state.saved_normal_duration_secs =
                        Some(self.scenario_cfg.duration_secs);
                }
                if let Some(prev) = self.ui_state.finder_session.take()
                    && !self.ui_state.finder_applied
                {
                    self.sens_cfg = prev.base_sens_cfg;
                }
                self.ui_state.finder_applied = false;
                let finder = SensFinderSession::new(self.ui_state.finder_cfg, self.sens_cfg);
                self.sens_cfg = finder.current_sens_config();
                self.randomizer.set_config(self.sens_cfg.randomizer);
                self.scenario_cfg.kind = finder.current_scenario_kind();
                self.scenario_cfg.size_tier = aim_core::scenario::TargetSizeTier::Default;
                self.scenario_cfg.duration_secs = finder.config.round_duration_secs;
                self.ui_state.finder_session = Some(finder);
                self.start_round_with_countdown();
            }
            UiAction::NextSensFinderTrial => {
                if let Some(finder) = &self.ui_state.finder_session {
                    self.sens_cfg = finder.current_sens_config();
                    self.randomizer.set_config(self.sens_cfg.randomizer);
                    self.scenario_cfg.kind = finder.current_scenario_kind();
                    self.scenario_cfg.size_tier = aim_core::scenario::TargetSizeTier::Default;
                    self.scenario_cfg.duration_secs = finder.config.round_duration_secs;
                    self.start_round_with_countdown();
                }
            }
            UiAction::ContinueSensFinderPhase2 => {
                if let Some(finder) = &mut self.ui_state.finder_session {
                    finder.continue_phase2();
                    self.sens_cfg = finder.current_sens_config();
                    self.randomizer.set_config(self.sens_cfg.randomizer);
                    self.scenario_cfg.kind = finder.current_scenario_kind();
                    self.scenario_cfg.size_tier = aim_core::scenario::TargetSizeTier::Default;
                    self.scenario_cfg.duration_secs = finder.config.round_duration_secs;
                    self.start_round_with_countdown();
                }
            }
            UiAction::FinishSensFinderPhase1AndApply => {
                if let Some(finder) = &mut self.ui_state.finder_session {
                    finder.finish_at_phase1();
                }
                self.apply_finder_recommendation();
                self.ui_state.phase = AppPhase::SensFinderSummary;
            }
            UiAction::ApplyRecommendedSens => {
                self.apply_finder_recommendation();
            }
            UiAction::TestRecommendedSens => {
                if !self.ui_state.finder_applied {
                    self.apply_finder_recommendation();
                }
                let drill_kind = self
                    .ui_state
                    .finder_session
                    .as_ref()
                    .and_then(|f| f.trials.last().map(|t| t.scenario_kind))
                    .unwrap_or(mode_cycle(self.sens_cfg.game)[0]);
                self.ui_state.finder_session = None;
                if let Some(dur) = self.ui_state.saved_normal_duration_secs.take() {
                    self.scenario_cfg.duration_secs = dur;
                }
                self.ui_state.selected_modes = vec![drill_kind];
                self.ui_state.playlist_index = 0;
                self.ui_state.playlist_results.clear();
                self.scenario_cfg.kind = drill_kind;
                self.scenario_cfg.size_tier = self.ui_state.size_tier_for(drill_kind);
                self.start_round_with_countdown();
            }
            UiAction::ExportStatsCsv => {
                self.export_stats_csv_for_current_view();
            }
            UiAction::Quit => {}
        }
    }

    fn build_telemetry_report(&mut self) -> Option<TelemetryReport> {
        let hwnd = self.window.as_deref().map(extract_hwnd).unwrap_or(0);
        let window_placement = self.placement_plan.as_ref().map(|plan| {
            let (actual_window_rect, foreground_untouched) =
                monitor::current_window_rect_and_fg(hwnd);
            WindowPlacementReport {
                device_name: plan.target.gdi_name.clone(),
                friendly_name: plan.target.friendly_name.clone(),
                device_id: plan.target.device_id.clone(),
                is_primary: plan.target.is_primary,
                is_internal: plan.target.is_internal,
                is_dell: plan.target.is_dell,
                background_mode: self.background_mode,
                hidden: self.window_hidden,
                window_x: plan.x,
                window_y: plan.y,
                window_width: plan.width,
                window_height: plan.height,
                monitor_bounds: plan.target.monitor_bounds,
                actual_window_rect,
                verified_on_target: self.placement_verified,
                foreground_untouched,
            }
        });
        let renderer = self.renderer.as_ref()?;
        let summary = self.telemetry.summarize_into(&mut self.telemetry_scratch);
        let info = renderer.adapter_info();
        let vram_stats = renderer.vram_stats();
        let mem_stats = renderer.process_memory_stats();
        let scorecard = self.engine.scorecard();
        Some(TelemetryReport {
            adapter_name: info.name.clone(),
            backend: format!("{:?}", info.backend),
            present_mode: present_mode_str(renderer.active_present_mode()).to_string(),
            game: self.sens_cfg.game.cli_name().to_string(),
            in_game_sens: self.sens_cfg.in_game_sens,
            conversion_factor: self.sens_cfg.conversion_factor(),
            app_sens: self.sens_cfg.app_sensitivity(),
            cm_per_360: self.sens_cfg.cm_per_360(),
            scenario: self.drill.as_ref().map_or_else(
                || self.engine.config().kind.as_str().to_string(),
                |d| format!("drill:{}", d.kind().slug()),
            ),
            stats: *self.engine.stats(),
            telemetry: summary,
            memory: MemoryReport {
                gpu_vram_bytes: vram_stats.total_bytes,
                working_set_bytes: mem_stats.working_set_bytes,
                private_bytes: mem_stats.private_bytes,
                vram_stats,
            },
            sens_x: self.sens_cfg.effective_sens_x(),
            sens_y: self.sens_cfg.effective_sens_y(),
            ads_enabled: self.sens_cfg.ads.enabled,
            randomizer_enabled: self.sens_cfg.randomizer.enabled,
            scorecard,
            window_placement,
        })
    }

    fn write_telemetry_if_needed(&mut self) {
        if self.telemetry_written {
            return;
        }
        let Some(path) = self.cfg.telemetry_json.clone() else {
            return;
        };
        let Some(report) = self.build_telemetry_report() else {
            return;
        };
        if let Err(err) = write_telemetry_json(&path, &report) {
            self.fatal_error = Some(err);
        } else {
            self.telemetry_written = true;
        }
    }

    fn write_exports_if_needed(&mut self) {
        if self.exports_written {
            return;
        }
        if self.cfg.export_replay_path.is_none() && self.cfg.export_perf_path.is_none() {
            self.exports_written = true;
            return;
        }

        let now_utc_secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let scenario_name = self.scenario_cfg.kind.display_name().to_string();
        let mut error = None;

        if let Some(path) = self.cfg.export_replay_path.clone() {
            let replay = CalibreReplay {
                header: CalibreReplayHeader {
                    scenario_name: scenario_name.clone(),
                    seed: self.scenario_cfg.seed,
                    tick_rate_hz: 240,
                    dpi: self.sens_cfg.dpi.round().max(0.0) as u32,
                    cm_per_360: self.sens_cfg.cm_per_360(),
                    hfov_deg: self.sens_cfg.fov_deg,
                    start_utc_ns: now_utc_secs.saturating_mul(1_000_000_000),
                },
                mouse_deltas: self.replay_mouse_deltas.clone(),
                events: self.replay_events.clone(),
            };
            match replay.encode() {
                Ok(bytes) => {
                    if let Err(e) = write_bytes_with_parent(&path, &bytes) {
                        error = Some(e);
                    }
                }
                Err(e) => error = Some(format!("failed to encode replay: {e}")),
            }
        }

        if let Some(path) = self.cfg.export_perf_path.clone() {
            let events = self
                .replay_events
                .iter()
                .map(|ev| {
                    let (kind, target_name, damage, yaw_deg, pitch_deg, distance_m) = match ev.kind
                    {
                        ReplayEventKind::ShotFired {
                            yaw_rad,
                            pitch_rad,
                            is_hit,
                        } => (
                            PerfEventKind::ShotFired,
                            if is_hit {
                                "hit".to_string()
                            } else {
                                "miss".to_string()
                            },
                            0.0,
                            yaw_rad.to_degrees(),
                            pitch_rad.to_degrees(),
                            0.0,
                        ),
                        ReplayEventKind::TargetHit {
                            target_id,
                            pos,
                            damage,
                            is_headshot,
                        } => (
                            PerfEventKind::TargetHit,
                            format!(
                                "target{target_id}{}",
                                if is_headshot { "_head" } else { "" }
                            ),
                            damage,
                            0.0,
                            pos[1],
                            0.0,
                        ),
                        ReplayEventKind::TargetKill { target_id, ttk_ms } => (
                            PerfEventKind::TargetKill,
                            format!("target{target_id}"),
                            0.0,
                            ttk_ms,
                            0.0,
                            0.0,
                        ),
                        ReplayEventKind::TargetSpawn {
                            target_id,
                            pos,
                            radius,
                        } => (
                            PerfEventKind::TargetSpawn,
                            format!("target{target_id}"),
                            radius,
                            0.0,
                            pos[1],
                            0.0,
                        ),
                    };
                    PerfEvent {
                        timestamp_ms: (ev.timestamp_ns / 1_000_000) as i64,
                        kind,
                        target_name,
                        damage,
                        yaw_deg,
                        pitch_deg,
                        distance_m,
                    }
                })
                .collect();
            let perf = PerformanceFile {
                header: PerfHeader {
                    scenario_name,
                    scenario_hash: self.scenario_cfg.kind.as_str().to_string(),
                    challenge_start_utc: now_utc_secs,
                    schema_version: PERF_SCHEMA_VERSION,
                    profile: ChallengeProfileSnapshot {
                        timelimit_secs: self.scenario_cfg.duration_secs as f32,
                        dpi: self.sens_cfg.dpi.round().max(0.0) as u32,
                        cm_per_360: self.sens_cfg.cm_per_360() as f32,
                        hfov_deg: self.sens_cfg.fov_deg as f32,
                        weapon_name: if self.scenario_cfg.kind.is_tracking() {
                            "Track".to_string()
                        } else {
                            "Click".to_string()
                        },
                    },
                },
                events,
            };
            if let Err(e) = write_bytes_with_parent(&path, &perf.encode_proto()) {
                error = Some(e);
            }
        }

        if let Some(err) = error {
            self.fatal_error = Some(err);
        } else {
            self.exports_written = true;
        }
    }

    fn write_artifacts_if_needed(&mut self) {
        self.write_telemetry_if_needed();
        self.write_exports_if_needed();
    }

    fn stats_csv_row_for_run(
        kind: aim_core::scenario::ScenarioKind,
        stats: &SessionStats,
        scorecard: &ScorecardMetrics,
    ) -> StatsCsvRow {
        StatsCsvRow {
            kill: stats.kill_total,
            timestamp_secs: stats.elapsed_secs,
            hit_count: stats.hits,
            miss_count: stats.misses,
            accuracy: stats.accuracy_pct / 100.0,
            damage_done: stats.hits as f64 * 100.0,
            damage_possible: stats.shots as f64 * 100.0,
            time_to_kill_secs: if kind.is_tracking() {
                0.0
            } else {
                scorecard.time_per_kill_ms / 1000.0
            },
            avg_distance: kind.arena_depth().nominal_distance_m,
            target_name: kind.display_name().to_string(),
            weapon_name: if kind.is_tracking() {
                "Track".to_string()
            } else {
                "Click".to_string()
            },
            player_health: 100.0,
            bot_health: 0.0,
        }
    }

    fn export_stats_csv_for_current_view(&mut self) {
        let stem = format!("telemetry_stats_{}", self.scenario_cfg.kind.as_str());
        let base_dir = self
            .cfg
            .telemetry_json
            .as_deref()
            .and_then(|p| p.parent())
            .filter(|dir| !dir.as_os_str().is_empty());
        let path_for = |name: String| {
            base_dir
                .map(|dir| dir.join(&name))
                .unwrap_or_else(|| PathBuf::from(&name))
        };
        let mut path = path_for(format!("{stem}.csv"));
        if path.exists() {
            let mut idx = 2_u32;
            loop {
                let candidate = path_for(format!("{stem}_{idx}.csv"));
                if !candidate.exists() {
                    path = candidate;
                    break;
                }
                idx += 1;
            }
        }

        let rows: Vec<StatsCsvRow> = if self.ui_state.phase == AppPhase::PlaylistComplete
            && self.ui_state.playlist_results.len() > 1
        {
            self.ui_state
                .playlist_results
                .iter()
                .map(|rec| Self::stats_csv_row_for_run(rec.kind, &rec.stats, &rec.scorecard))
                .collect()
        } else {
            vec![Self::stats_csv_row_for_run(
                self.scenario_cfg.kind,
                self.engine.stats(),
                &self.engine.scorecard(),
            )]
        };

        let csv = export_stats_csv(&rows);
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
            && let Err(e) = fs::create_dir_all(parent)
        {
            self.ui_state.export_status = Some(format!("Export failed: {e}"));
            return;
        }
        match fs::write(&path, csv) {
            Ok(()) => {
                self.ui_state.export_status = Some(format!("Exported {}", path.display()));
            }
            Err(e) => {
                self.ui_state.export_status = Some(format!("Export failed: {e}"));
            }
        }
    }

    fn handle_redraw(&mut self, event_loop: &ActiveEventLoop) {
        if self.exited || self.renderer.is_none() || self.window.is_none() {
            return;
        }

        let frame_start = Instant::now();
        let frame_start_ticks = self.frame_pacer.now_ticks();
        let dt_secs = self
            .last_frame_start
            .replace(frame_start)
            .map(|prev| frame_start.duration_since(prev).as_secs_f64())
            .unwrap_or(1.0 / 60.0)
            .clamp(1e-6, 0.1);

        if !self.is_scripted {
            self.drain_raw_input();
        }

        if self.ui_state.phase == AppPhase::MainMenu && self.drill.is_some() {
            // Any path back to the menu (e.g. the sens pill from pause settings) ends the drill.
            self.end_drill();
        }

        if self.is_scripted
            && self.ui_state.phase == AppPhase::Playing
            && let Some(a) = self.drill.as_ref().map(Drill::autopilot)
        {
            // Autopilot drives the real loop: look, movement keys, fire and shots.
            let (yaw, pitch) = look_angles(a.input.aim.dir);
            self.camera.yaw_rad = yaw.rem_euclid(std::f64::consts::TAU);
            self.camera.pitch_rad = pitch;
            self.drill_keys = DrillKeys {
                forward: a.input.forward,
                back: a.input.back,
                left: a.input.left,
                right: a.input.right,
                jump: a.input.jump,
                crouch: a.input.crouch,
            };
            self.left_mouse_held = a.input.fire;
            if a.shoot {
                self.drill_shoot();
            }
        } else if self.is_scripted && self.drill.is_none() && !self.engine.is_finished() {
            let step = self.scripted.step_with_xy(
                dt_secs,
                &self.camera,
                &self.sens_cfg,
                &self.engine,
                self.ads_active,
                self.randomizer.current_multiplier(),
            );
            self.drill_keys = DrillKeys {
                forward: step.forward,
                back: step.back,
                left: step.left,
                right: step.right,
                jump: step.jump,
                crouch: step.crouch,
            };
            self.on_mouse_motion(step.dx, step.dy);
            if let Some(btn_state) = step.mouse_button {
                self.on_mouse_input(MouseButton::Left, btn_state);
            }
        }

        if let AppPhase::Countdown {
            mut remaining_secs,
            total_secs,
            mut last_beep_sec,
        } = self.ui_state.phase
        {
            remaining_secs -= dt_secs;
            let ceil_sec = remaining_secs.ceil().max(0.0) as u32;
            if ceil_sec > 0 && Some(ceil_sec) != last_beep_sec {
                last_beep_sec = Some(ceil_sec);
                self.audio.emit_cue(AudioCueKind::CountdownTick, 0);
            }
            if remaining_secs <= 0.0 {
                self.ui_state.phase = AppPhase::Playing;
                self.audio.emit_cue(AudioCueKind::CountdownGo, 0);
                self.run_start_instant = Instant::now();
                self.run_start_qpc_ns = crate::raw_input::now_qpc_ns();
                self.last_frame_start = Some(Instant::now());
            } else {
                self.ui_state.phase = AppPhase::Countdown {
                    remaining_secs,
                    total_secs,
                    last_beep_sec,
                };
            }
        }

        if self.ui_state.phase == AppPhase::Playing
            && self.drill.as_ref().is_some_and(|d| !d.is_finished())
        {
            let input = self.drill_input();
            if let Some(d) = &mut self.drill {
                d.tick(dt_secs, &input);
                self.camera.position = d.eye();
            }
            self.update_drill_hud();
            self.hitmarker.alpha =
                (self.hitmarker.alpha - (dt_secs as f32) * self.hitmarker_fade_rate).max(0.0);
        } else if self.ui_state.phase == AppPhase::Playing
            && self.drill.is_none()
            && !self.engine.is_finished()
        {
            self.randomizer.tick(dt_secs);
            let prev_despawns = self.engine.stats().despawns;
            let player_input = self.scenario_player_input();
            self.engine.step_with_input(dt_secs, &player_input);
            if self.engine.active_rules().player_movement {
                self.camera.position = self.engine.eye();
            }
            if self.engine.stats().despawns > prev_despawns {
                self.audio.emit_cue(AudioCueKind::Spawn, 0);
            }
            for cue in self.engine.take_audio_cues() {
                let delta = cue.world_pos - self.camera.position;
                let fwd_dot = delta.dot(self.camera.forward());
                let rel_azimuth = delta.dot(self.camera.right()).atan2(fwd_dot) as f32;
                self.audio
                    .emit_spatial_cue(rel_azimuth, cue.distance_m as f32, fwd_dot < 0.0);
            }
            if self.engine.config().kind.is_tracking() {
                let prev_hits = self.engine.stats().hits;
                let prev_hs = self.engine.stats().headshots;
                self.engine.handle_tracking_sample(
                    &self.camera.ray(),
                    dt_secs,
                    self.left_mouse_held,
                );
                if self.engine.stats().hits > prev_hits {
                    let is_hs = self.engine.stats().headshots > prev_hs;
                    let (hm_color, hm_scale, hm_dur, cue) = if is_hs {
                        (
                            [1.0, 0.24, 0.24, 1.0],
                            1.25,
                            0.08_f32,
                            AudioCueKind::Headshot,
                        )
                    } else {
                        ([1.0, 1.0, 1.0, 1.0], 0.9, 0.06_f32, AudioCueKind::Hit)
                    };
                    self.hitmarker = HitmarkerState {
                        alpha: 0.75,
                        color: hm_color,
                        scale: hm_scale,
                    };
                    self.hitmarker_fade_rate = 1.0 / hm_dur;
                    self.audio.emit_cue(cue, self.engine.stats().streak);
                }
            } else {
                self.engine.record_aim_frame(&self.camera.ray(), dt_secs);
                if self.left_mouse_held && self.engine.active_rules().auto_fire {
                    let (center_snap, snap_len) = self.snapshot_target_centers();
                    let now_ns = self.run_start_instant.elapsed().as_nanos() as u64;
                    let prev_hs = self.engine.stats().headshots;
                    let prev_kills = self.engine.stats().kill_total;
                    let ray = self.camera.ray();
                    if let Some(outcome) = self.engine.handle_auto_fire(&ray, dt_secs, true, now_ns)
                    {
                        self.emit_shot_outcome_feedback(
                            outcome,
                            &ray,
                            &center_snap[..snap_len],
                            prev_hs,
                            prev_kills,
                        );
                        if self.recoil.profile().has_view_kick() {
                            let kick = self.recoil.fire_unlimited();
                            self.apply_kick(kick);
                        }
                    }
                }
            }
            self.tick_weapon(dt_secs);
            self.hitmarker.alpha =
                (self.hitmarker.alpha - (dt_secs as f32) * self.hitmarker_fade_rate).max(0.0);
        }

        let dt_f32 = dt_secs as f32;
        self.weapon_recoil = (self.weapon_recoil - dt_f32 * 6.5).max(0.0);
        let sway_decay = (-dt_f32 * 12.0).exp();
        self.weapon_sway[0] *= sway_decay;
        self.weapon_sway[1] *= sway_decay;
        let ads_target = if self.ads_active && self.sens_cfg.ads.enabled {
            1.0_f32
        } else {
            0.0_f32
        };
        self.weapon_ads_blend +=
            (ads_target - self.weapon_ads_blend) * (1.0 - (-dt_f32 * 14.0).exp());

        self.handle_round_end_once();

        if self.hud_refresh_counter.is_multiple_of(12) {
            self.hud_summary = self.telemetry.summarize_into(&mut self.telemetry_scratch);
            if let Some(renderer) = &self.renderer {
                self.hud_vram_stats = renderer.vram_stats();
                self.hud_mem_stats = renderer.process_memory_stats();
            }
        }
        self.hud_refresh_counter = self.hud_refresh_counter.wrapping_add(1);

        self.target_instances.clear();
        self.target_kinds.clear();
        self.target_yaws_rad.clear();
        self.target_head_flashes.clear();
        self.target_health_ratios.clear();
        self.target_pill_half_lengths.clear();
        let targets = self
            .drill
            .as_ref()
            .map_or_else(|| self.engine.targets(), Drill::targets);
        for target in targets {
            if let Some(mut inst) =
                TargetRenderInstance::from_target_state_with_cosmetics(target, &self.cosmetics)
            {
                let (kind, pill_half_len) = match target.archetype {
                    BotArchetype::Sphere => (TargetMeshKind::Sphere, 0.0),
                    BotArchetype::Headshot { .. } => (TargetMeshKind::Humanoid, 0.0),
                    BotArchetype::Pill { radius, height } => {
                        let r = if radius.is_finite() && radius > 0.0 {
                            radius as f32
                        } else {
                            inst.center_radius[3]
                        };
                        inst.center_radius[3] = r;
                        let half_len = 0.5 * (height as f32 - 2.0 * r).max(0.0);
                        (TargetMeshKind::Pill, half_len)
                    }
                };
                self.target_instances.push(inst);
                self.target_kinds.push(kind);
                self.target_pill_half_lengths.push(pill_half_len);
                self.target_yaws_rad.push(target.yaw_rad);
                let hf = if target.head_flash_secs.is_finite() && HIT_FLASH_DURATION_SECS > 0.0 {
                    (target.head_flash_secs / HIT_FLASH_DURATION_SECS).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                self.target_head_flashes.push(hf);
                self.target_health_ratios
                    .push(target.health_ratio_for_render());
            }
        }

        self.crosshair = CrosshairStyle {
            size_px: self.crosshair_builder.length_px,
            thickness_px: self.crosshair_builder.thickness_px,
            gap_px: self.crosshair_builder.center_gap_px,
            dot: self.crosshair_builder.dot,
            color: self.crosshair_builder.color,
        };

        let aspect = if self.surface_size.1 > 0 {
            self.surface_size.0 as f32 / self.surface_size.1 as f32
        } else {
            16.0 / 9.0
        };
        let ui_interactive = self.ui_state.is_ui_interactive(self.is_scripted);
        let ui_force_refresh = ui_interactive != self.last_ui_interactive;
        self.last_ui_interactive = ui_interactive;

        // Late latching: consume newest 8kHz raw mouse deltas/clicks right before building view_proj.
        if !self.is_scripted {
            self.drain_raw_input();
        }

        let snapshot = RenderSnapshot {
            view_proj: self.camera.view_proj_f32(aspect),
            targets: &self.target_instances,
            crosshair: self.crosshair,
            hitmarker_alpha: self.hitmarker.alpha,
            show_crosshair: !ui_interactive && (self.is_scripted || !self.round_finished()),
        };
        let mut depth = self.engine.effective_arena_depth();
        if let Some(drill) = &self.drill {
            let (min, max) = drill.arena_bounds();
            depth.arena_bounds_min = min;
            depth.arena_bounds_max = max;
        }
        let show_viewmodel = self.cosmetics.show_weapon
            && matches!(
                self.ui_state.phase,
                AppPhase::Playing | AppPhase::Countdown { .. } | AppPhase::Paused
            );
        let viewmodel = WeaponViewmodelState {
            visible: show_viewmodel,
            hand: self.cosmetics.weapon_hand,
            recoil: self.weapon_recoil,
            sway: self.weapon_sway,
            ads_blend: self.weapon_ads_blend,
        };
        let map_theme = match &self.drill {
            Some(d) => match d.kind().category_group(d.game()) {
                CategoryGroup::Precision => MapTheme::PEEK,
                CategoryGroup::Movement => MapTheme::OPEN,
            },
            None => self.engine.config().kind.map_theme(),
        };
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.set_map_theme(map_theme);
        }
        let effects = FrameEffects {
            dt_secs: dt_secs as f32,
            target_kinds: &self.target_kinds,
            target_yaws_rad: &self.target_yaws_rad,
            target_head_flashes: &self.target_head_flashes,
            target_health_ratios: &self.target_health_ratios,
            target_pill_half_lengths: &self.target_pill_half_lengths,
            impulses: &[],
            crosshair_override: Some(self.crosshair_builder),
            cosmetics_override: Some(self.cosmetics),
            post_processing_fx: Some(self.render_options.post_processing_fx),
            arena_bounds: Some((depth.arena_bounds_min, depth.arena_bounds_max)),
            world_brushes: Self::frame_world_brushes(&self.world_brushes),
            hitmarker: Some(self.hitmarker),
            shot_vision: None,
            viewmodel: Some(viewmodel),
            ui_max_hz: if ui_interactive { None } else { Some(90) },
            ui_force_refresh,
        };

        let stats = *self.engine.stats();
        let scorecard = self.engine.scorecard();
        let ads_active = self.ads_active;
        let left_mouse_held = self.left_mouse_held;
        let rand_mult = self.randomizer.current_multiplier();
        let hud_summary = self.hud_summary;
        let hud_vram = self.hud_vram_stats;
        let hud_mem = self.hud_mem_stats;
        let present_label = self
            .renderer
            .as_ref()
            .map(|r| present_mode_str(r.active_present_mode()))
            .unwrap_or("immediate");

        let mut ui_res = crate::menu::UiFrameResult::default();
        let mut ui_dragging = false;
        let ui_state = &mut self.ui_state;
        let sens_cfg = &mut self.sens_cfg;
        let r6_mult = &mut self.r6_multiplier;
        let selected_game_idx = &mut self.selected_game_idx;
        let game_profiles = &mut self.game_profiles;
        let show_boundary_walls = &mut self.show_boundary_walls;
        let scenario_cfg = &mut self.scenario_cfg;
        let crosshair_builder = &mut self.crosshair_builder;
        let cosmetics = &mut self.cosmetics;
        let render_options = &mut self.render_options;
        let audio_cfg = &mut self.audio_cfg;
        let ui_scale = &mut self.ui_scale;
        let hud_mode = &mut self.hud_mode;

        let render_result = {
            let renderer = self.renderer.as_mut().expect("renderer initialized");
            renderer.set_frame_dt(dt_secs as f32);
            renderer.render_with_effects(&snapshot, &effects, |ctx| {
                let mut draw_ctx = UiDrawContext {
                    ui_state,
                    sens_cfg,
                    r6_mult,
                    selected_game_idx,
                    game_profiles,
                    show_boundary_walls,
                    scenario_cfg,
                    crosshair_builder,
                    cosmetics,
                    render_options,
                    audio_cfg,
                    ui_scale,
                    hud_mode,
                    stats,
                    scorecard,
                    hud_summary,
                    hud_vram,
                    hud_mem,
                    present_label,
                    ads_active,
                    rand_mult,
                    left_mouse_held,
                };
                ui_res = draw_ui(ctx, &mut draw_ctx);
                ui_dragging = ctx.dragged_id().is_some() || ctx.input(|i| i.pointer.any_down());
            })
        };

        if ui_res.sens_changed {
            if !self.sens_cfg.ads.enabled {
                self.ads_active = false;
            }
            self.camera
                .sync_from_sensitivity_config(&self.sens_cfg, self.ads_active);
        }
        if ui_res.rand_changed {
            self.randomizer.set_config(self.sens_cfg.randomizer);
        }
        if ui_res.render_opts_changed
            && let Some(renderer) = &mut self.renderer
        {
            renderer.set_max_queued_frames(self.render_options.max_queued_frames);
            renderer.set_post_processing_fx(self.render_options.post_processing_fx);
        }
        if ui_res.audio_changed {
            self.audio
                .set_config(self.audio_cfg, self.is_scripted || self.background_mode);
        }
        self.sync_weapon();
        self.process_pref_save(ui_res.any_pref_changed(), ui_dragging);
        if let Some(action) = ui_res.action {
            self.handle_ui_action(action, event_loop);
            if self.exited {
                return;
            }
        }

        match render_result {
            Ok(timings) => {
                self.occluded_scripted_frames = 0;
                if !self.is_scripted && self.render_options.fps_limit > 0 {
                    let target_dur =
                        Duration::from_secs_f64(1.0 / self.render_options.fps_limit as f64);
                    let deadline_ticks = frame_start_ticks
                        .saturating_add(self.frame_pacer.duration_to_ticks(target_dur));
                    self.frame_pacer.wait_until_deadline(deadline_ticks);
                }
                let frame_end = Instant::now();
                let frame_ns = match self.last_frame_end.replace(frame_end) {
                    Some(prev_end) => frame_end.duration_since(prev_end).as_nanos() as u64,
                    None => frame_end.duration_since(frame_start).as_nanos() as u64,
                };
                self.telemetry
                    .record_frame(frame_ns, timings.encode_submit_ns);

                if self.is_scripted
                    && self.round_finished()
                    && self.telemetry.frame_sample_count() >= 1
                {
                    self.write_artifacts_if_needed();
                    self.exited = true;
                    event_loop.exit();
                }
            }
            Err(RenderError::SurfaceOccluded) => {
                if self.is_scripted {
                    self.occluded_scripted_frames = self.occluded_scripted_frames.saturating_add(1);
                    if self.background_mode
                        && self.window_hidden
                        && self.occluded_scripted_frames >= 3
                        && let (Some(window), Some(plan)) =
                            (self.window.as_ref(), self.placement_plan.as_ref())
                    {
                        let hwnd = extract_hwnd(window);
                        if let Err(err) =
                            monitor::apply_background_window_styles_and_pos(hwnd, plan, true)
                                .and_then(|()| {
                                    monitor::verify_window_placement(
                                        hwnd,
                                        plan,
                                        self.background_mode,
                                        &self.monitors_snapshot,
                                    )
                                    .map(|_| ())
                                })
                        {
                            self.fatal_error = Some(err);
                            self.exited = true;
                            event_loop.exit();
                            return;
                        }
                        self.window_hidden = false;
                        self.placement_verified = true;
                    } else if self.occluded_scripted_frames >= 120 {
                        self.fatal_error = Some(
                            "DX12 surface remained occluded during --scripted-run".to_string(),
                        );
                        self.exited = true;
                        event_loop.exit();
                    }
                }
            }
            Err(RenderError::SurfaceOutdated | RenderError::SurfaceTimeout) => {
                // Transient swapchain state; next redraw recovers.
            }
            Err(RenderError::SurfaceLost) => {
                if let Some(renderer) = &mut self.renderer {
                    renderer.resize(self.surface_size.0, self.surface_size.1);
                }
            }
            Err(err) => {
                self.fatal_error = Some(format!("render error: {err}"));
                self.exited = true;
                event_loop.exit();
            }
        }
    }
}

impl ApplicationHandler for AimApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }

        let target_pref = self.cfg.effective_monitor();
        let needs_targeted_placement =
            self.background_mode || target_pref != MonitorPreference::Auto;

        let attrs = if needs_targeted_placement {
            let monitors = match monitor::enumerate_monitors() {
                Ok(m) => m,
                Err(err) => {
                    self.fatal_error = Some(err);
                    self.exited = true;
                    event_loop.exit();
                    return;
                }
            };
            let plan = match monitor::resolve_target_monitor(
                &monitors,
                &target_pref,
                self.background_mode,
                self.cfg.window_width,
                self.cfg.window_height,
            ) {
                Ok(p) => p,
                Err(err) => {
                    self.fatal_error = Some(err);
                    self.exited = true;
                    event_loop.exit();
                    return;
                }
            };

            // Create hidden first so winit's on_create() never calls ShowWindow at CW_USEDEFAULT on Dell.
            let min_w = 960.0_f64.min(self.cfg.window_width as f64);
            let min_h = 600.0_f64.min(self.cfg.window_height as f64);
            let mut attrs = Window::default_attributes()
                .with_title("aimtrainer")
                .with_position(PhysicalPosition::new(plan.x, plan.y))
                .with_inner_size(PhysicalSize::new(plan.width, plan.height))
                .with_min_inner_size(LogicalSize::new(min_w, min_h))
                .with_visible(false)
                .with_active(!self.background_mode);
            #[cfg(windows)]
            {
                attrs = attrs.with_skip_taskbar(self.background_mode);
            }
            self.monitors_snapshot = monitors;
            self.placement_plan = Some(plan);
            attrs
        } else {
            let min_w = 960.0_f64.min(self.cfg.window_width as f64);
            let min_h = 600.0_f64.min(self.cfg.window_height as f64);
            Window::default_attributes()
                .with_title("aimtrainer")
                .with_inner_size(LogicalSize::new(
                    self.cfg.window_width,
                    self.cfg.window_height,
                ))
                .with_min_inner_size(LogicalSize::new(min_w, min_h))
        };

        let window = match event_loop.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(err) => {
                self.fatal_error = Some(format!("failed to create window: {err}"));
                self.exited = true;
                event_loop.exit();
                return;
            }
        };

        let hwnd = extract_hwnd(&window);

        if let Some(plan) = &self.placement_plan {
            // Empirical DX12 verification on RTX 3050 Ti + AMD Radeon showed WS_VISIBLE == 0
            // stalls WM_PAINT/DXGI presentation (>6s hang). In background mode, show strictly via
            // SW_SHOWNOACTIVATE ONLY AFTER synchronous placement onto the verified non-Dell target
            // monitor + WS_EX_NOACTIVATE + HWND_BOTTOM; interactive targeted launches show normally
            // and activate via SW_SHOWNORMAL + SetForegroundWindow.
            let show_window = true;
            if let Err(err) =
                monitor::apply_background_window_styles_and_pos(hwnd, plan, show_window).and_then(
                    |()| {
                        monitor::verify_window_placement(
                            hwnd,
                            plan,
                            self.background_mode,
                            &self.monitors_snapshot,
                        )
                    },
                )
            {
                self.fatal_error = Some(err);
                self.exited = true;
                event_loop.exit();
                return;
            }
            self.placement_verified = true;
            self.window_hidden = !show_window;
        }

        let size = window.inner_size();
        self.surface_size = (size.width.max(1), size.height.max(1));

        match Renderer::new(Arc::clone(&window), self.cfg.renderer) {
            Ok(mut renderer) => {
                renderer.set_crosshair_builder(Some(self.crosshair_builder));
                renderer.set_cosmetics(self.cosmetics);
                renderer.set_max_queued_frames(self.render_options.max_queued_frames);
                renderer.set_post_processing_fx(self.render_options.post_processing_fx);
                self.hud_vram_stats = renderer.vram_stats();
                self.hud_mem_stats = renderer.process_memory_stats();
                self.renderer = Some(renderer);
            }
            Err(err) => {
                self.fatal_error = Some(format!("failed to initialize GPU renderer: {err}"));
                self.exited = true;
                event_loop.exit();
                return;
            }
        }

        self.focused =
            !self.background_mode && (window.has_focus() || monitor::is_window_foreground(hwnd));
        self.sync_cursor(&window);
        // Initialize timers AFTER Renderer::new so one-time pipeline compile does not skew percentiles.
        self.last_frame_start = None;
        self.last_frame_end = None;
        self.run_start_instant = Instant::now();
        window.request_redraw();
        self.window = Some(window);
    }

    fn device_event(
        &mut self,
        _event_loop: &ActiveEventLoop,
        _device_id: DeviceId,
        event: DeviceEvent,
    ) {
        if !self.is_scripted
            && self.is_look_allowed()
            && !self.raw_input.is_capture_active()
            && let DeviceEvent::MouseMotion { delta: (dx, dy) } = event
        {
            self.on_mouse_motion(dx, dy);
        }
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        window_id: WindowId,
        event: WindowEvent,
    ) {
        let Some(window) = self.window.as_ref().map(Arc::clone) else {
            return;
        };
        if window.id() != window_id {
            return;
        }

        match event {
            WindowEvent::CloseRequested => {
                self.write_artifacts_if_needed();
                self.exited = true;
                event_loop.exit();
            }
            WindowEvent::Resized(size) => {
                if let Some(renderer) = &mut self.renderer {
                    let _ = renderer.handle_window_event(&event);
                    renderer.resize(size.width, size.height);
                }
                self.surface_size = (size.width, size.height);
            }
            WindowEvent::Focused(focused) => {
                self.on_focus_changed(focused);
                if let Some(renderer) = &mut self.renderer {
                    let _ = renderer.handle_window_event(&event);
                }
                self.sync_cursor(&window);
            }
            WindowEvent::KeyboardInput {
                event: ref key_ev,
                is_synthetic,
                ..
            } => {
                if !is_synthetic
                    && key_ev.state == ElementState::Pressed
                    && !key_ev.repeat
                    && key_ev.logical_key == Key::Named(NamedKey::Escape)
                    && !self.is_scripted
                    && self.handle_escape_key()
                {
                    return;
                }
                if !is_synthetic
                    && !self.is_scripted
                    && let PhysicalKey::Code(code) = key_ev.physical_key
                {
                    let down = key_ev.state == ElementState::Pressed
                        && self.focused
                        && matches!(
                            self.ui_state.phase,
                            AppPhase::Playing | AppPhase::Countdown { .. }
                        );
                    let k = &mut self.drill_keys;
                    match code {
                        KeyCode::KeyW => k.forward = down,
                        KeyCode::KeyS => k.back = down,
                        KeyCode::KeyA => k.left = down,
                        KeyCode::KeyD => k.right = down,
                        KeyCode::Space => k.jump = down,
                        KeyCode::ControlLeft | KeyCode::ControlRight | KeyCode::KeyC => {
                            k.crouch = down
                        }
                        _ => {}
                    }
                }
                if !is_synthetic
                    && key_ev.state == ElementState::Pressed
                    && !key_ev.repeat
                    && !self.is_scripted
                    && matches!(
                        self.ui_state.phase,
                        AppPhase::Playing | AppPhase::Countdown { .. } | AppPhase::Paused
                    )
                    && matches!(key_ev.logical_key, Key::Character(ref c) if c.eq_ignore_ascii_case("h"))
                {
                    self.cosmetics.weapon_hand = self.cosmetics.weapon_hand.toggled();
                    if let Some(renderer) = &mut self.renderer {
                        renderer.set_cosmetics(self.cosmetics);
                    }
                    return;
                }
                if self.ui_state.is_ui_interactive(self.is_scripted)
                    && let Some(renderer) = &mut self.renderer
                {
                    let _ = renderer.handle_window_event(&event);
                }
            }
            WindowEvent::MouseInput { button, state, .. } => {
                if self.ui_state.is_ui_interactive(self.is_scripted) {
                    if let Some(renderer) = &mut self.renderer {
                        let _ = renderer.handle_window_event(&event);
                    }
                } else if !self.raw_input.is_capture_active()
                    || !matches!(button, MouseButton::Left | MouseButton::Right)
                {
                    self.handle_play_or_countdown_mouse_input(button, state);
                }
            }
            WindowEvent::RedrawRequested => {
                self.handle_redraw(event_loop);
            }
            _ => {
                if self.ui_state.is_ui_interactive(self.is_scripted)
                    && let Some(renderer) = &mut self.renderer
                {
                    let _ = renderer.handle_window_event(&event);
                }
            }
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if !event_loop.exiting()
            && !self.exited
            && let Some(window) = &self.window
        {
            window.request_redraw();
        }
    }
}

fn write_telemetry_json(path: &Path, report: &TelemetryReport) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create directory '{}': {e}", parent.display()))?;
    }
    let json = serde_json::to_string_pretty(report)
        .map_err(|e| format!("failed to serialize telemetry JSON: {e}"))?;
    fs::write(path, json)
        .map_err(|e| format!("failed to write telemetry JSON '{}': {e}", path.display()))
}

fn write_bytes_with_parent(path: &Path, bytes: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create directory '{}': {e}", parent.display()))?;
    }
    fs::write(path, bytes).map_err(|e| format!("failed to write '{}': {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use aim_core::telemetry::TELEMETRY_CAPACITY;

    #[test]
    fn miss_hit_effect_has_non_collinear_muzzle_offset() {
        let mut cam = Camera::default();
        cam.apply_raw_mouse_delta(350.0, -120.0, 1.0);
        let ev = build_miss_hit_effect(&cam);
        assert_eq!(ev.kind(), aim_render::HitEffectKind::Miss);

        let cam_pos = cam.position.as_vec3();
        let muzzle = Vec3::new(ev.origin_kind[0], ev.origin_kind[1], ev.origin_kind[2]);
        let dir = Vec3::new(ev.dir_power[0], ev.dir_power[1], ev.dir_power[2]);
        let offset = muzzle - cam_pos;
        assert!(offset.length() > 0.1, "muzzle offset must be non-zero");
        assert!(
            offset.cross(dir).length() > 0.05,
            "miss tracer must not be collinear with camera view ray"
        );
        // Tracer endpoint should match camera aim point at 14m
        let endpoint = muzzle + dir * ev.dir_power[3];
        let expected_aim = cam_pos + cam.forward().as_vec3().normalize() * 14.0;
        assert!((endpoint - expected_aim).length() < 1e-4);
    }

    #[test]
    fn telemetry_scratch_preallocation_keeps_zero_reallocation_and_valid_json() {
        let mut ring = TelemetryRing::new();
        for i in 1..=512_u64 {
            ring.record_frame(i * 5_000, i * 1_000);
            ring.record_input_proc(i * 100);
        }
        let mut scratch = Vec::with_capacity(TELEMETRY_CAPACITY);
        let initial_cap = scratch.capacity();
        assert_eq!(initial_cap, TELEMETRY_CAPACITY);
        let summary = ring.summarize_into(&mut scratch);
        assert_eq!(scratch.capacity(), initial_cap);
        assert_eq!(summary.sample_count, 512);

        let report = TelemetryReport {
            adapter_name: "Test GPU".to_string(),
            backend: "Dx12".to_string(),
            present_mode: "immediate".to_string(),
            game: "valorant".to_string(),
            in_game_sens: 0.3,
            conversion_factor: 0.07 / 0.022,
            app_sens: 0.3 * (0.07 / 0.022),
            cm_per_360: 54.42857142857143,
            scenario: "gridshot".to_string(),
            stats: *ScenarioEngine::new(ScenarioConfig::default()).stats(),
            telemetry: summary,
            memory: MemoryReport {
                gpu_vram_bytes: 1_000_000,
                working_set_bytes: 20_000_000,
                private_bytes: 15_000_000,
                vram_stats: VramStats {
                    static_geometry_bytes: 100,
                    target_buffers_bytes: 200,
                    particle_buffers_bytes: 300,
                    uniform_bytes: 400,
                    render_target_bytes: 999_000,
                    total_bytes: 1_000_000,
                },
            },
            sens_x: 0.3,
            sens_y: 0.3,
            ads_enabled: true,
            randomizer_enabled: false,
            scorecard: ScenarioEngine::new(ScenarioConfig::default()).scorecard(),
            window_placement: None,
        };
        let json = serde_json::to_string_pretty(&report).unwrap();
        assert!(!json.contains("null"), "unexpected null in report: {json}");
        assert!(!json.contains("NaN"), "unexpected NaN in report: {json}");
        assert!(json.contains("\"scorecard\""));
        assert!(json.contains("\"acc_sectors\""));
        assert!(json.contains("\"flick_error\""));
        assert!(json.contains("\"tracking\""));
    }

    #[test]
    fn rmb_ads_toggle_and_xy_sens_update_camera_and_fov() {
        let mut cfg = AppConfig::default();
        cfg.sensitivity.sens_x = Some(0.5);
        cfg.sensitivity.sens_y = Some(0.25);
        cfg.sensitivity.ads.enabled = true;
        cfg.sensitivity.ads.zoom_fov_deg = 60.0;
        let mut app = AimApp::new(cfg);

        let hip_fov = app.camera.fov_y_rad;
        app.on_mouse_motion(100.0, -100.0);
        let hip_yaw = app.camera.yaw_rad.to_degrees();
        let hip_pitch = app.camera.pitch_rad.to_degrees();
        assert!((hip_yaw - 100.0 * 0.5 * 0.07).abs() < 1e-9);
        assert!((hip_pitch - 100.0 * 0.25 * 0.07).abs() < 1e-9);

        // RMB press toggles ADS ON -> updates camera FOV & reduces sens by focal scale
        app.on_mouse_input(MouseButton::Right, ElementState::Pressed);
        assert!(app.ads_active);
        assert!(app.camera.fov_y_rad < hip_fov);

        let prev_yaw = app.camera.yaw_rad.to_degrees();
        app.on_mouse_motion(100.0, 0.0);
        let ads_delta_yaw = app.camera.yaw_rad.to_degrees() - prev_yaw;
        assert!(ads_delta_yaw < hip_yaw && ads_delta_yaw > 0.0);

        // RMB press again toggles ADS OFF -> restores hipfire FOV
        app.on_mouse_input(MouseButton::Right, ElementState::Pressed);
        assert!(!app.ads_active);
        assert!((app.camera.fov_y_rad - hip_fov).abs() < 1e-12);
    }

    #[test]
    fn background_mode_initializes_unfocused_with_suppressed_audio() {
        let cfg = AppConfig {
            scripted_run: true,
            ..Default::default()
        };
        let app = AimApp::new(cfg);
        assert!(app.background_mode);
        assert!(!app.window_hidden);
        assert!(!app.focused);
        assert!(!app.audio.is_device_active());
        assert_eq!(app.ui_state.phase, AppPhase::Playing);
    }

    #[test]
    fn interactive_app_starts_in_main_menu_and_runs_playlist_and_finder_states() {
        let cfg = AppConfig::default();
        let mut app = AimApp::new(cfg);
        assert_eq!(app.ui_state.phase, AppPhase::MainMenu);
        assert!(!app.is_active_play());

        // Add a second mode to the playlist and start countdown
        app.ui_state
            .toggle_mode(aim_core::scenario::ScenarioKind::SmoothPill);
        app.start_round_with_countdown();
        assert!(matches!(app.ui_state.phase, AppPhase::Countdown { .. }));
        assert!(!app.is_active_play());

        // Simulate Mode 1 completion -> RoundComplete (since Mode 2 remains)
        app.ui_state.phase = AppPhase::Playing;
        app.on_interactive_round_finished();
        assert_eq!(app.ui_state.phase, AppPhase::RoundComplete);
        assert_eq!(app.ui_state.playlist_results.len(), 1);

        // Advance to Mode 2 -> finishes to PlaylistComplete
        app.ui_state.playlist_index = 1;
        app.scenario_cfg.kind = aim_core::scenario::ScenarioKind::SmoothPill;
        app.ui_state.phase = AppPhase::Playing;
        app.on_interactive_round_finished();
        assert_eq!(app.ui_state.phase, AppPhase::PlaylistComplete);
        assert_eq!(app.ui_state.playlist_results.len(), 2);
    }

    #[test]
    fn finished_round_is_saved_to_scenario_history() {
        let dir = std::env::temp_dir().join(format!("aim_app_scen_hist_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut app = AimApp::new(AppConfig::default());
        app.ui_state.drill.prefs_dir = Some(dir.clone());
        let kind = app.scenario_cfg.kind;
        app.ui_state.phase = AppPhase::Playing;
        simulate_engine_round(&mut app);
        app.on_interactive_round_finished();
        let (saved, warn) = ScenarioHistory::load(&ScenarioHistory::path(&dir));
        assert!(warn.is_none());
        let r = saved.record_of(kind).expect("round recorded");
        assert_eq!(r.runs.len(), 1);
        assert_eq!(r.best_score, app.engine.stats().score);
        // The results card compares with the best from before the run.
        assert_eq!(app.ui_state.best_before_run, None);
        app.ui_state.phase = AppPhase::Playing;
        app.on_interactive_round_finished();
        assert_eq!(app.ui_state.best_before_run, Some(r.best_score));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn best_score_survives_restart() {
        use aim_core::scenario::ScenarioKind;
        let dir = std::env::temp_dir().join(format!("aim_app_pb_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut h = ScenarioHistory::default();
        h.record(
            ScenarioKind::Microshot,
            Run {
                score: 900,
                accuracy_pct: 88.0,
                time_per_kill_ms: 400.0,
            },
        );
        h.save(&ScenarioHistory::path(&dir)).unwrap();
        let app = AimApp::new(AppConfig {
            user_prefs_path: Some(dir.join("user_config.json")),
            ..AppConfig::default()
        });
        assert_eq!(
            app.ui_state.best_for_scenario(ScenarioKind::Microshot),
            Some((88.0, 900))
        );
        assert_eq!(app.ui_state.best_for_scenario(ScenarioKind::Gridshot), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn drill_playlist_runs_in_order_and_general_drills_use_the_selected_profile() {
        use aim_core::drills::DrillTag;
        use aim_core::profile::Game;
        let mut app = AimApp::new(AppConfig {
            background_test: true,
            ..Default::default()
        });
        app.scenario_cfg.duration_secs = 5.0;
        let finish = |app: &mut AimApp| {
            app.ui_state.phase = AppPhase::Playing;
            let d = app.drill.as_mut().unwrap();
            while !d.is_finished() {
                let a = d.autopilot();
                d.tick(0.05, &a.input);
            }
            app.handle_round_end_once();
            assert_eq!(app.ui_state.phase, AppPhase::RoundComplete);
        };

        // General playlist on the Overwatch profile: every drill runs with OW sens.
        app.ui_state.drill.game = Game::Overwatch;
        app.apply_ui_action(UiAction::StartDrillPlaylist(DrillTag::General));
        let list = DrillTag::General.playlist();
        for (i, &kind) in list.iter().enumerate() {
            let d = app.drill.as_ref().unwrap();
            assert_eq!((d.kind(), d.game()), (kind, Game::Overwatch));
            finish(&mut app);
            let r = app.ui_state.drill.result.as_ref().unwrap();
            assert_eq!(r.game, Game::Overwatch);
            let last = i + 1 == list.len();
            assert_eq!(app.ui_state.drill.playlist_next().is_none(), last);
            app.apply_ui_action(UiAction::NextPlaylistDrill);
        }
        // Past the end nothing new starts; the selected game was never changed.
        assert_eq!(app.drill.as_ref().unwrap().kind(), *list.last().unwrap());
        assert_eq!(app.ui_state.drill.game, Game::Overwatch);
        let ow = app.ui_state.drill.history(Game::Overwatch);
        assert!(ow.record_of(DrillKind::MicroFlick).is_some());
        assert!(
            app.ui_state
                .drill
                .history(Game::Valorant)
                .record_of(DrillKind::MicroFlick)
                .is_none()
        );

        // A game drill keeps its own profile whatever is selected, and Back ends the playlist.
        app.apply_ui_action(UiAction::StartDrillPlaylist(DrillTag::Valorant));
        assert_eq!(app.drill.as_ref().unwrap().game(), Game::Valorant);
        app.apply_ui_action(UiAction::BackToMainMenu);
        assert!(app.ui_state.drill.playlist.is_empty());
        // A single Start drops any playlist.
        app.apply_ui_action(UiAction::StartDrillPlaylist(DrillTag::Overwatch));
        app.apply_ui_action(UiAction::StartDrill(DrillKind::ReactiveStrafe));
        assert!(app.ui_state.drill.playlist_next().is_none());
    }

    #[test]
    fn drill_uses_profile_sens_then_restores_user_state_and_records_history_once() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "calibre_drill_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&tmp_dir).unwrap();
        let prefs_path = tmp_dir.join("prefs.json");
        // background_test: no raw-input worker (its OS registration is process-wide and
        // would race the raw_input unit test).
        let mut cfg = AppConfig {
            user_prefs_path: Some(prefs_path.clone()),
            background_test: true,
            ..Default::default()
        };
        cfg.sensitivity.in_game_sens = 7.77;
        cfg.scenario.duration_secs = 5.0;
        let mut app = AimApp::new(cfg);
        let user_sens = app.sens_cfg;
        app.camera.yaw_rad = 1.0;
        app.ads_active = true;

        let kind = DrillKind::CounterStrafeClick;
        app.apply_ui_action(UiAction::StartDrill(kind));
        assert!(app.drill.is_some());
        assert_ne!(app.sens_cfg, user_sens);
        assert!(!app.ads_active);
        assert!((app.camera.position - app.drill.as_ref().unwrap().eye()).length() < 1e-9);

        // Any prefs save during the drill (e.g. pause-menu settings) keeps the user's sens.
        app.save_user_prefs_if_configured();
        let saved: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&prefs_path).unwrap()).unwrap();
        assert_eq!(saved["in_game_sens"].as_f64(), Some(7.77));

        app.ui_state.phase = AppPhase::Playing;
        let d = app.drill.as_mut().unwrap();
        while !d.is_finished() {
            let a = d.autopilot();
            d.tick(0.05, &a.input);
            if a.shoot {
                d.shoot(a.input.aim);
            }
        }
        app.handle_round_end_once();
        app.handle_round_end_once();
        assert_eq!(app.ui_state.phase, AppPhase::RoundComplete);
        assert!(app.ui_state.drill.result.is_some());
        let hist_path =
            aim_core::history::DrillHistory::path(&tmp_dir, aim_core::profile::Game::Valorant);
        let (hist, warn) = aim_core::history::DrillHistory::load(&hist_path);
        assert!(warn.is_none());
        assert_eq!(hist.record_of(kind).map(|r| r.runs.len()), Some(1));

        app.apply_ui_action(UiAction::BackToMainMenu);
        assert!(app.drill.is_none());
        assert_eq!(app.sens_cfg, user_sens);
        assert!(app.world_brushes.is_empty());
        assert!((app.camera.position - default_camera_pos()).length() < 1e-9);
        app.save_user_prefs_if_configured();
        let saved: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&prefs_path).unwrap()).unwrap();
        assert_eq!(saved["in_game_sens"].as_f64(), Some(7.77));
        let _ = fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn countdown_pause_resume_and_settings_back_from_pause() {
        let mut app = AimApp::new(AppConfig::default());
        app.ui_state.phase = AppPhase::Countdown {
            remaining_secs: 2.2,
            total_secs: 3.0,
            last_beep_sec: Some(3),
        };
        assert!(app.handle_escape_key());
        assert_eq!(app.ui_state.phase, AppPhase::Paused);
        assert!(matches!(
            app.ui_state.pre_pause_phase,
            Some(AppPhase::Countdown { remaining_secs, .. }) if (remaining_secs - 2.2).abs() < 1e-9
        ));

        app.apply_ui_action(UiAction::Resume);
        assert!(matches!(
            app.ui_state.phase,
            AppPhase::Countdown { remaining_secs, .. } if (remaining_secs - 2.2).abs() < 1e-9
        ));

        app.ui_state.phase = AppPhase::Playing;
        assert!(app.handle_escape_key());
        assert_eq!(app.ui_state.phase, AppPhase::Paused);
        assert_eq!(app.ui_state.pre_pause_phase, Some(AppPhase::Playing));

        app.apply_ui_action(UiAction::OpenSettings { from_pause: true });
        assert_eq!(app.ui_state.phase, AppPhase::Settings { from_pause: true });

        app.apply_ui_action(UiAction::BackFromSettings);
        assert_eq!(app.ui_state.phase, AppPhase::Paused);

        app.apply_ui_action(UiAction::Resume);
        assert_eq!(app.ui_state.phase, AppPhase::Playing);
    }

    #[test]
    fn focus_loss_auto_pauses_interactive_and_ignores_background_or_scripted() {
        let mut interactive = AimApp::new(AppConfig::default());
        interactive.focused = true;
        interactive.left_mouse_held = true;
        interactive.ui_state.phase = AppPhase::Playing;
        interactive.on_focus_changed(false);
        assert!(!interactive.focused);
        assert!(!interactive.left_mouse_held);
        assert_eq!(interactive.ui_state.phase, AppPhase::Paused);
        assert_eq!(
            interactive.ui_state.pre_pause_phase,
            Some(AppPhase::Playing)
        );

        interactive.focused = true;
        interactive.ui_state.phase = AppPhase::Countdown {
            remaining_secs: 1.5,
            total_secs: 3.0,
            last_beep_sec: Some(2),
        };
        interactive.on_focus_changed(false);
        assert_eq!(interactive.ui_state.phase, AppPhase::Paused);
        assert!(matches!(
            interactive.ui_state.pre_pause_phase,
            Some(AppPhase::Countdown { remaining_secs, .. }) if (remaining_secs - 1.5).abs() < 1e-9
        ));

        let bg_cfg = AppConfig {
            background_test: true,
            ..Default::default()
        };
        let mut bg = AimApp::new(bg_cfg);
        bg.ui_state.phase = AppPhase::Playing;
        bg.on_focus_changed(false);
        assert_eq!(bg.ui_state.phase, AppPhase::Playing);

        let scripted_cfg = AppConfig {
            scripted_run: true,
            ..Default::default()
        };
        let mut scripted = AimApp::new(scripted_cfg);
        scripted.on_focus_changed(false);
        assert_eq!(scripted.ui_state.phase, AppPhase::Playing);
    }

    #[test]
    fn countdown_lmb_hold_updates_state_without_firing_click_shots() {
        let mut app = AimApp::new(AppConfig::default());
        app.focused = true;
        app.ui_state.phase = AppPhase::Countdown {
            remaining_secs: 2.0,
            total_secs: 3.0,
            last_beep_sec: Some(2),
        };
        app.handle_play_or_countdown_mouse_input(MouseButton::Left, ElementState::Pressed);
        assert!(app.left_mouse_held);
        assert_eq!(app.engine.stats().shots, 0);

        app.handle_play_or_countdown_mouse_input(MouseButton::Left, ElementState::Released);
        assert!(!app.left_mouse_held);
        assert_eq!(app.engine.stats().shots, 0);
    }

    #[test]
    fn replay_playlist_mode_pops_only_current_mode_record_and_restarts_countdown() {
        let mut app = AimApp::new(AppConfig::default());
        app.ui_state.set_mode_pack(&[
            aim_core::scenario::ScenarioKind::Gridshot,
            aim_core::scenario::ScenarioKind::Flick,
            aim_core::scenario::ScenarioKind::SmoothPill,
        ]);
        app.apply_ui_action(UiAction::StartPlaylist);
        assert_eq!(
            app.scenario_cfg.kind,
            aim_core::scenario::ScenarioKind::Gridshot
        );

        app.ui_state.phase = AppPhase::Playing;
        app.on_interactive_round_finished();
        assert_eq!(app.ui_state.phase, AppPhase::RoundComplete);
        assert_eq!(app.ui_state.playlist_results.len(), 1);

        app.apply_ui_action(UiAction::NextPlaylistMode);
        assert_eq!(app.ui_state.playlist_index, 1);
        assert_eq!(
            app.scenario_cfg.kind,
            aim_core::scenario::ScenarioKind::Flick
        );

        app.ui_state.phase = AppPhase::Playing;
        app.on_interactive_round_finished();
        assert_eq!(app.ui_state.phase, AppPhase::RoundComplete);
        assert_eq!(app.ui_state.playlist_results.len(), 2);

        app.apply_ui_action(UiAction::ReplayPlaylistMode);
        assert_eq!(app.ui_state.playlist_index, 1);
        assert_eq!(app.ui_state.playlist_results.len(), 1);
        assert_eq!(
            app.ui_state.playlist_results[0].kind,
            aim_core::scenario::ScenarioKind::Gridshot
        );
        assert_eq!(
            app.scenario_cfg.kind,
            aim_core::scenario::ScenarioKind::Flick
        );
        assert!(matches!(app.ui_state.phase, AppPhase::Countdown { .. }));
    }

    fn simulate_engine_round(app: &mut AimApp) {
        let origin = default_camera_pos();
        let is_tracking = app.engine.config().kind.is_tracking();
        for step in 0..30_u64 {
            app.engine.tick(0.1);
            if let Some(target) = app.engine.targets().first() {
                let dir = (target.center() - origin).normalize_or_zero();
                let ray = aim_core::hit::Ray { origin, dir };
                if is_tracking {
                    app.engine.handle_tracking_sample(&ray, 0.1, true);
                } else {
                    app.engine.handle_shot(&ray, (step + 1) * 100_000_000);
                }
            }
        }
    }

    #[test]
    fn sens_finder_full_flow_preserves_randomizer_on_apply_and_restores_on_cancel() {
        let mut cfg = AppConfig::default();
        cfg.sensitivity.game = GameId::Overwatch;
        cfg.sensitivity.in_game_sens = 4.0;
        cfg.sensitivity.sens_x = Some(4.2);
        cfg.sensitivity.sens_y = Some(3.8);
        cfg.sensitivity.dpi = 1600.0;
        cfg.sensitivity.fov_deg = 110.0;
        cfg.sensitivity.ads.enabled = true;
        cfg.sensitivity.randomizer.enabled = true;
        cfg.sensitivity.randomizer.std_dev = 0.15;
        cfg.scenario.kind = aim_core::scenario::ScenarioKind::Gridshot;
        cfg.scenario.duration_secs = 45.0;

        let mut app = AimApp::new(cfg);
        app.ui_state.finder_cfg.round_duration_secs = 10.0;

        app.apply_ui_action(UiAction::OpenSensFinderSetup);
        assert_eq!(app.ui_state.phase, AppPhase::SensFinderSetup);

        app.apply_ui_action(UiAction::StartSensFinder);
        assert!(app.ui_state.finder_session.is_some());
        assert_eq!(app.ui_state.saved_normal_duration_secs, Some(45.0));
        assert!(!app.sens_cfg.randomizer.enabled);
        assert!(!app.randomizer.config().enabled);
        assert!((app.randomizer.current_multiplier() - 1.0).abs() < 1e-12);
        // Overwatch round list starts on WideSwingFlick
        assert_eq!(
            app.scenario_cfg.kind,
            aim_core::scenario::ScenarioKind::WideSwingFlick
        );
        assert!((app.scenario_cfg.duration_secs - 10.0).abs() < 1e-9);

        // ResetDefaults must be ignored while SensFinder is active
        app.apply_ui_action(UiAction::ResetDefaults);
        assert!(app.ui_state.finder_session.is_some());
        assert!((app.scenario_cfg.duration_secs - 10.0).abs() < 1e-9);

        // Round 1 -> RoundReview -> NextSensFinderTrial (cycles to VerticalArcFlyer)
        app.ui_state.phase = AppPhase::Playing;
        simulate_engine_round(&mut app);
        app.on_interactive_round_finished();
        assert_eq!(app.ui_state.phase, AppPhase::SensFinderRoundReview);

        app.apply_ui_action(UiAction::NextSensFinderTrial);
        assert!(!app.randomizer.config().enabled);
        assert!(matches!(app.ui_state.phase, AppPhase::Countdown { .. }));
        assert_eq!(
            app.scenario_cfg.kind,
            aim_core::scenario::ScenarioKind::VerticalArcFlyer
        );

        // Cancel via BackToMainMenu without applying -> restores baseline sens, randomizer, duration, and mode
        app.apply_ui_action(UiAction::BackToMainMenu);
        assert_eq!(app.ui_state.phase, AppPhase::MainMenu);
        assert!(app.ui_state.finder_session.is_none());
        assert!((app.sens_cfg.in_game_sens - 4.0).abs() < 1e-9);
        assert!(app.sens_cfg.randomizer.enabled);
        assert!(app.randomizer.config().enabled);
        assert!((app.scenario_cfg.duration_secs - 45.0).abs() < 1e-9);
        assert_eq!(
            app.scenario_cfg.kind,
            aim_core::scenario::ScenarioKind::Gridshot
        );

        // Second run: complete Phase 1 -> SensFinderPhase1Prompt -> ContinueSensFinderPhase2 -> Phase 2 -> Summary
        app.apply_ui_action(UiAction::StartSensFinder);
        for _ in 0..12 {
            app.ui_state.phase = AppPhase::Playing;
            simulate_engine_round(&mut app);
            app.on_interactive_round_finished();
            if app.ui_state.phase == AppPhase::SensFinderPhase1Prompt {
                break;
            }
            if app.ui_state.phase == AppPhase::SensFinderRoundReview {
                app.apply_ui_action(UiAction::NextSensFinderTrial);
            }
        }
        assert_eq!(app.ui_state.phase, AppPhase::SensFinderPhase1Prompt);
        assert!(
            app.ui_state
                .finder_session
                .as_ref()
                .unwrap()
                .confidence_pct()
                >= 90.0
        );

        app.apply_ui_action(UiAction::ContinueSensFinderPhase2);
        assert!(matches!(app.ui_state.phase, AppPhase::Countdown { .. }));
        for _ in 0..12 {
            app.ui_state.phase = AppPhase::Playing;
            simulate_engine_round(&mut app);
            app.on_interactive_round_finished();
            if app.ui_state.phase == AppPhase::SensFinderSummary {
                break;
            }
            if app.ui_state.phase == AppPhase::SensFinderRoundReview {
                app.apply_ui_action(UiAction::NextSensFinderTrial);
            }
        }
        assert_eq!(app.ui_state.phase, AppPhase::SensFinderSummary);
        let expected_rec = app
            .ui_state
            .finder_session
            .as_ref()
            .unwrap()
            .recommend()
            .recommended_sens;

        app.apply_ui_action(UiAction::ApplyRecommendedSens);
        assert!(app.ui_state.finder_applied);
        assert!((app.sens_cfg.in_game_sens - expected_rec).abs() < 1e-6);
        assert!(app.sens_cfg.randomizer.enabled);
        assert!((app.sens_cfg.randomizer.std_dev - 0.15).abs() < 1e-12);
        assert!(app.randomizer.config().enabled);
        assert_eq!(app.sens_cfg.game, GameId::Overwatch);
        assert!((app.sens_cfg.dpi - 1600.0).abs() < 1e-9);
        assert!((app.sens_cfg.fov_deg - 110.0).abs() < 1e-9);
        assert!(app.sens_cfg.ads.enabled);
        assert!(app.sens_cfg.sens_x.is_some());
        assert!(app.sens_cfg.sens_y.is_some());

        // TestRecommendedSens clears finder_session, restores duration, starts single-mode countdown
        app.apply_ui_action(UiAction::TestRecommendedSens);
        assert!(app.ui_state.finder_session.is_none());
        assert!((app.scenario_cfg.duration_secs - 45.0).abs() < 1e-9);
        assert!(!app.ui_state.selected_modes.is_empty());
        assert!(matches!(app.ui_state.phase, AppPhase::Countdown { .. }));
        assert!((app.sens_cfg.in_game_sens - expected_rec).abs() < 1e-6);
        assert!(app.randomizer.config().enabled);
    }

    #[test]
    fn phase1_apply_and_stop_and_back_to_main_menu_preserve_sens_and_randomizer() {
        let mut cfg = AppConfig::default();
        cfg.sensitivity.in_game_sens = 1.0;
        cfg.sensitivity.randomizer.enabled = true;
        cfg.scenario.kind = aim_core::scenario::ScenarioKind::Flick;
        cfg.scenario.duration_secs = 60.0;

        let mut app = AimApp::new(cfg);
        app.apply_ui_action(UiAction::StartSensFinder);
        for _ in 0..12 {
            app.ui_state.phase = AppPhase::Playing;
            simulate_engine_round(&mut app);
            app.on_interactive_round_finished();
            if app.ui_state.phase == AppPhase::SensFinderPhase1Prompt {
                break;
            }
            if app.ui_state.phase == AppPhase::SensFinderRoundReview {
                app.apply_ui_action(UiAction::NextSensFinderTrial);
            }
        }
        assert_eq!(app.ui_state.phase, AppPhase::SensFinderPhase1Prompt);
        let rec_sens = app
            .ui_state
            .finder_session
            .as_ref()
            .unwrap()
            .recommend()
            .recommended_sens;

        app.apply_ui_action(UiAction::FinishSensFinderPhase1AndApply);
        assert_eq!(app.ui_state.phase, AppPhase::SensFinderSummary);
        assert!(app.ui_state.finder_applied);
        assert!((app.sens_cfg.in_game_sens - rec_sens).abs() < 1e-6);
        assert!(app.sens_cfg.randomizer.enabled);
        assert!(app.randomizer.config().enabled);

        app.apply_ui_action(UiAction::BackToMainMenu);
        assert_eq!(app.ui_state.phase, AppPhase::MainMenu);
        assert!(app.ui_state.finder_session.is_none());
        assert!((app.sens_cfg.in_game_sens - rec_sens).abs() < 1e-6);
        assert!(app.sens_cfg.randomizer.enabled);
        assert!(app.randomizer.config().enabled);
        assert_eq!(
            app.scenario_cfg.kind,
            aim_core::scenario::ScenarioKind::Flick
        );
        assert!((app.scenario_cfg.duration_secs - 60.0).abs() < 1e-9);
    }

    #[test]
    fn recent_sessions_populated_on_round_finish_and_arena_depth_varies_by_mode() {
        let mut app = AimApp::new(AppConfig::default());
        for i in 0..22 {
            app.scenario_cfg.kind = if i % 2 == 0 {
                aim_core::scenario::ScenarioKind::Gridshot
            } else {
                aim_core::scenario::ScenarioKind::SmoothPill
            };
            app.ui_state.selected_modes = vec![app.scenario_cfg.kind];
            app.reset_session(None, true);
            simulate_engine_round(&mut app);
            app.on_interactive_round_finished();
        }
        assert_eq!(app.ui_state.recent_sessions.len(), 20);
        assert_ne!(
            aim_core::scenario::ScenarioKind::Gridshot.arena_depth(),
            aim_core::scenario::ScenarioKind::SmoothPill.arena_depth()
        );
    }

    #[test]
    fn escape_in_sens_finder_review_and_summary_returns_to_main_menu_cleanly() {
        let mut cfg = AppConfig::default();
        cfg.sensitivity.in_game_sens = 1.75;
        let mut app = AimApp::new(cfg);

        for phase in [
            AppPhase::SensFinderRoundReview,
            AppPhase::SensFinderPhase1Prompt,
            AppPhase::SensFinderSummary,
        ] {
            app.apply_ui_action(UiAction::StartSensFinder);
            app.ui_state.phase = phase;
            assert!(app.handle_escape_key());
            assert_eq!(app.ui_state.phase, AppPhase::MainMenu);
            assert!(app.ui_state.finder_session.is_none());
            assert!((app.sens_cfg.in_game_sens - 1.75).abs() < 1e-9);
        }
    }

    #[test]
    fn export_stats_csv_action_writes_sibling_csv_and_sets_status() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "calibre_csv_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let cfg = AppConfig {
            telemetry_json: Some(tmp_dir.join("run.json")),
            ..Default::default()
        };
        let mut app = AimApp::new(cfg);
        app.ui_state.phase = AppPhase::PlaylistComplete;
        simulate_engine_round(&mut app);

        app.apply_ui_action(UiAction::ExportStatsCsv);
        let csv_path = tmp_dir.join("telemetry_stats_gridshot.csv");
        assert!(csv_path.exists());
        let contents = fs::read_to_string(&csv_path).unwrap();
        assert!(contents.starts_with(aim_core::replay::STATS_CSV_HEADER));
        assert!(contents.contains("Gridshot"));
        assert!(
            app.ui_state
                .export_status
                .as_deref()
                .unwrap_or_default()
                .starts_with("Exported ")
        );
        let _ = fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn replay_and_perf_exports_and_world_brushes_are_wired() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "calibre_export_test_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let replay_path = tmp_dir.join("run.calibre_replay");
        let perf_path = tmp_dir.join("run.perf");
        let cfg = AppConfig {
            export_replay_path: Some(replay_path.clone()),
            export_perf_path: Some(perf_path.clone()),
            world_brushes: vec![aim_core::formats::BrushMesh {
                vertices: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
                normals: vec![[0.0, 0.0, 1.0]; 3],
                indices: vec![0, 1, 2],
            }],
            ..Default::default()
        };
        let mut app = AimApp::new(cfg);
        assert_eq!(app.world_brushes.len(), 1);
        assert!(app.record_replay);

        let origin = default_camera_pos();
        let ray = app
            .engine
            .targets()
            .first()
            .map(|t| {
                let dir = (t.aim_point() - origin).normalize_or_zero();
                Ray { origin, dir }
            })
            .unwrap_or(Ray {
                origin,
                dir: DVec3::NEG_Z,
            });
        let outcome = app.engine.handle_shot(&ray, 1);
        app.emit_shot_outcome_feedback(outcome, &ray, &[], 0, 0);
        app.write_artifacts_if_needed();

        assert!(replay_path.exists());
        let decoded = CalibreReplay::decode(&fs::read(&replay_path).unwrap()).unwrap();
        assert_eq!(decoded.events, app.replay_events);
        assert!(perf_path.exists());
        assert!(!fs::read(&perf_path).unwrap().is_empty());
        let _ = fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn deagle_hand_swap_flips_miss_muzzle_and_shot_triggers_recoil() {
        let mut app = AimApp::new(AppConfig::default());
        assert_eq!(app.cosmetics.weapon_hand, WeaponHand::Right);
        assert!(app.cosmetics.show_weapon);

        app.ui_state.phase = AppPhase::Playing;
        app.focused = true;
        app.on_mouse_input(MouseButton::Left, ElementState::Pressed);
        assert!(
            (app.weapon_recoil - 1.0).abs() < 1e-6,
            "shot should trigger full Deagle recoil kick"
        );

        let right_miss = build_miss_hit_effect_for_hand(
            &app.camera,
            app.cosmetics.miss_target_color,
            WeaponHand::Right,
        );
        let left_miss = build_miss_hit_effect_for_hand(
            &app.camera,
            app.cosmetics.miss_target_color,
            WeaponHand::Left,
        );
        assert!(right_miss.origin_kind[0] > 0.0);
        assert!(left_miss.origin_kind[0] < 0.0);
        assert!((right_miss.origin_kind[0] + left_miss.origin_kind[0]).abs() < 1e-5);
    }

    fn playing_app_with(weapon: aim_core::weapon::WeaponKind) -> AimApp {
        let cfg = AppConfig {
            weapon,
            ..AppConfig::default()
        };
        let mut app = AimApp::new(cfg);
        app.ui_state.phase = AppPhase::Playing;
        app.focused = true;
        app
    }

    #[test]
    fn classic_weapon_never_moves_the_view() {
        let mut app = playing_app_with(aim_core::weapon::WeaponKind::Classic);
        let (y0, p0) = (app.camera.yaw_rad, app.camera.pitch_rad);
        for _ in 0..5 {
            app.on_mouse_input(MouseButton::Left, ElementState::Pressed);
            app.on_mouse_input(MouseButton::Left, ElementState::Released);
            app.tick_weapon(0.05);
        }
        assert_eq!(app.engine.stats().shots, 5);
        assert_eq!((app.camera.yaw_rad, app.camera.pitch_rad), (y0, p0));
    }

    #[test]
    fn revolver_click_kicks_up_limits_fire_rate_and_recovers() {
        let mut app = playing_app_with(aim_core::weapon::WeaponKind::Revolver);
        let p0 = app.camera.pitch_rad;
        app.on_mouse_input(MouseButton::Left, ElementState::Pressed);
        app.on_mouse_input(MouseButton::Left, ElementState::Released);
        assert_eq!(app.engine.stats().shots, 1);
        let kicked = (app.camera.pitch_rad - p0).to_degrees();
        assert!(
            kicked > 1.5,
            "revolver should kick the view up, got {kicked}"
        );
        assert!(app.weapon_recoil > 1.0, "heavy viewmodel kick");
        // Spam-clicking faster than the hammer allows doesn't fire.
        app.on_mouse_input(MouseButton::Left, ElementState::Pressed);
        app.on_mouse_input(MouseButton::Left, ElementState::Released);
        assert_eq!(app.engine.stats().shots, 1);
        // After a second the view has settled back to where it was.
        for _ in 0..60 {
            app.tick_weapon(1.0 / 60.0);
        }
        assert!((app.camera.pitch_rad - p0).to_degrees().abs() < 0.05);
        app.on_mouse_input(MouseButton::Left, ElementState::Pressed);
        assert_eq!(app.engine.stats().shots, 2);
    }

    #[test]
    fn tactical_rifle_sprays_while_held_and_climbs() {
        let mut app = playing_app_with(aim_core::weapon::WeaponKind::TacticalRifle);
        let p0 = app.camera.pitch_rad;
        app.on_mouse_input(MouseButton::Left, ElementState::Pressed);
        for _ in 0..60 {
            app.tick_weapon(1.0 / 60.0);
        }
        let shots = app.engine.stats().shots;
        assert!(
            (9..=11).contains(&shots),
            "about 9.5 rounds a second, got {shots}"
        );
        let climb = (app.camera.pitch_rad - p0).to_degrees();
        assert!(climb > 1.0, "spray should climb, got {climb}");
        app.on_mouse_input(MouseButton::Left, ElementState::Released);
        for _ in 0..120 {
            app.tick_weapon(1.0 / 60.0);
        }
        assert_eq!(app.engine.stats().shots, shots, "no shots after release");
        assert!((app.camera.pitch_rad - p0).to_degrees().abs() < 0.05);
    }

    #[test]
    fn pulling_down_against_recoil_cancels_it() {
        let mut app = playing_app_with(aim_core::weapon::WeaponKind::Revolver);
        let p0 = app.camera.pitch_rad;
        app.on_mouse_input(MouseButton::Left, ElementState::Pressed);
        let kicked = app.camera.pitch_rad - p0;
        // Player pulls the view back down by the full kick.
        app.recoil.absorb_player_input(0.0, -kicked.to_degrees());
        app.camera.pitch_rad = p0;
        for _ in 0..60 {
            app.tick_weapon(1.0 / 60.0);
        }
        assert!(
            (app.camera.pitch_rad - p0).to_degrees().abs() < 0.01,
            "recovery must not drag the view below where the player put it"
        );
    }

    #[test]
    fn wrap_angle_handles_the_yaw_seam() {
        let d = wrap_angle_rad(0.01 - (std::f64::consts::TAU - 0.01));
        assert!((d - 0.02).abs() < 1e-12);
    }

    #[test]
    fn recoil_practice_scenarios_force_their_weapon_but_keep_the_saved_pick() {
        let cfg = AppConfig {
            weapon: aim_core::weapon::WeaponKind::Classic,
            scenario: aim_core::scenario::ScenarioConfig {
                kind: aim_core::scenario::ScenarioKind::HandCannon,
                ..aim_core::scenario::ScenarioConfig::default()
            },
            ..AppConfig::default()
        };
        let mut app = AimApp::new(cfg);
        assert_eq!(app.recoil.kind(), aim_core::weapon::WeaponKind::Revolver);
        assert_eq!(app.ui_state.weapon, aim_core::weapon::WeaponKind::Classic);
        app.scenario_cfg.kind = aim_core::scenario::ScenarioKind::Gridshot;
        app.reset_session(None, true);
        assert_eq!(app.recoil.kind(), aim_core::weapon::WeaponKind::Classic);
        app.scenario_cfg.kind = aim_core::scenario::ScenarioKind::SprayControl;
        app.reset_session(None, true);
        assert_eq!(
            app.recoil.kind(),
            aim_core::weapon::WeaponKind::TacticalRifle
        );
    }

    #[test]
    fn corrupt_prefs_load_blocks_autosave_from_wiping_file() {
        let dir = std::env::temp_dir().join(format!(
            "aimtrainer_app_t2_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("user_config.json");
        let corrupt = "{corrupt json without closing brace";
        fs::write(&path, corrupt).unwrap();

        let mut cfg = crate::config::parse_and_load_with_env_and_loader(
            &[],
            |_| None,
            |_| unreachable!(),
            Some(path.clone()),
        )
        .unwrap();
        cfg.background_test = true;
        let mut app = AimApp::new(cfg);
        app.save_user_prefs_if_configured();

        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            corrupt,
            "autosave after parse error must not wipe user_config.json"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn prefs_save_debounces_until_drag_release() {
        let dir = std::env::temp_dir().join(format!(
            "aimtrainer_app_t2_debounce_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("user_config.json");
        let cfg = AppConfig {
            user_prefs_path: Some(path.clone()),
            background_test: true,
            ..Default::default()
        };
        let mut app = AimApp::new(cfg);

        // Active drag defers disk write.
        app.sens_cfg.in_game_sens = 0.55;
        app.process_pref_save(true, true);
        assert!(!path.exists(), "must not write while slider drag is active");
        assert!(app.pending_prefs_save);

        // Release on a subsequent frame with no new value change flushes once.
        app.process_pref_save(false, false);
        assert!(path.exists(), "must flush on drag release");
        assert!(!app.pending_prefs_save);
        let saved: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(saved["in_game_sens"].as_f64(), Some(0.55));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn t6_h3_apply_finder_recommendation_saves_user_prefs() {
        let dir = std::env::temp_dir().join(format!(
            "aimtrainer_app_t6_h3_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("user_config.json");
        let mut cfg = AppConfig {
            user_prefs_path: Some(path.clone()),
            background_test: true,
            ..Default::default()
        };
        cfg.sensitivity.in_game_sens = 0.35;
        let mut app = AimApp::new(cfg);

        app.apply_ui_action(UiAction::StartSensFinder);
        app.ui_state.phase = AppPhase::Playing;
        simulate_engine_round(&mut app);
        app.on_interactive_round_finished();
        let expected_sens = app
            .ui_state
            .finder_session
            .as_ref()
            .map(|f| {
                let rec = f.recommend();
                f.sens_config_for_multiplier(rec.recommended_multiplier)
                    .in_game_sens
            })
            .unwrap();

        app.apply_ui_action(UiAction::ApplyRecommendedSens);
        assert!(
            path.exists(),
            "ApplyRecommendedSens must persist recommended sensitivity to user_config.json"
        );
        let saved: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert!(
            (saved["in_game_sens"].as_f64().unwrap() - expected_sens).abs() < 1e-9,
            "saved sens should match finder recommendation {expected_sens}, got {:?}",
            saved["in_game_sens"]
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn apply_finder_saves_result_to_game_profile_at_its_own_dpi() {
        for game in Game::ALL {
            let mut cfg = AppConfig::default();
            cfg.sensitivity.game = game.game_id();
            cfg.sensitivity.dpi = 800.0;
            cfg.sensitivity.in_game_sens = match game {
                Game::Valorant => 0.35,
                Game::Overwatch => 5.0,
            };
            let mut app = AimApp::new(cfg);
            app.ui_state.drill.prefs_dir = None;
            app.ui_state.drill.profiles[game_idx(game)].dpi = 1600.0;

            app.apply_ui_action(UiAction::StartSensFinder);
            app.ui_state.phase = AppPhase::Playing;
            simulate_engine_round(&mut app);
            app.on_interactive_round_finished();
            let rec = app.ui_state.finder_session.as_ref().unwrap().recommend();

            app.apply_ui_action(UiAction::ApplyRecommendedSens);
            let p = &app.ui_state.drill.profiles[game_idx(game)];
            assert_eq!(p.dpi, 1600.0);
            assert_eq!(
                p.finder,
                Some(FinderResult {
                    cm_per_360: rec.recommended_cm_per_360,
                    confidence_pct: rec.confidence_pct,
                })
            );
            let rel =
                (p.cm_per_360() - rec.recommended_cm_per_360).abs() / rec.recommended_cm_per_360;
            assert!(
                rel < 0.005,
                "{game:?}: profile {} vs rec {}",
                p.cm_per_360(),
                rec.recommended_cm_per_360
            );
        }
    }

    #[test]
    fn t6_h4_save_prefs_during_finder_preserves_base_sens_and_duration() {
        let dir = std::env::temp_dir().join(format!(
            "aimtrainer_app_t6_h4_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("user_config.json");
        let mut cfg = AppConfig {
            user_prefs_path: Some(path.clone()),
            background_test: true,
            ..Default::default()
        };
        cfg.sensitivity.in_game_sens = 0.42;
        cfg.scenario.duration_secs = 45.0;
        let mut app = AimApp::new(cfg);
        app.ui_state.finder_cfg.round_duration_secs = 15.0;

        app.apply_ui_action(UiAction::StartSensFinder);
        // Simulate running at a trial sens (!= 0.42) and finder duration (15.0).
        app.sens_cfg.in_game_sens = 1.25;
        assert!((app.scenario_cfg.duration_secs - 15.0).abs() < 1e-9);

        app.save_user_prefs_if_configured();
        let saved: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
        assert!(
            (saved["in_game_sens"].as_f64().unwrap() - 0.42).abs() < 1e-9,
            "saving unrelated prefs during finder must not persist trial sens, got {:?}",
            saved["in_game_sens"]
        );
        assert!(
            (saved["duration_secs"].as_f64().unwrap() - 45.0).abs() < 1e-9,
            "saving unrelated prefs during finder must not persist finder round duration, got {:?}",
            saved["duration_secs"]
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn t6_h2_end_drill_passes_empty_slice_not_none_for_world_brushes() {
        let mut app = AimApp::new(AppConfig::default());
        app.start_drill(aim_core::drills::DrillKind::PreAimWalk);
        assert!(
            !app.world_brushes.is_empty(),
            "PreAimWalk should populate world_brushes"
        );
        app.end_drill();
        assert_eq!(
            AimApp::frame_world_brushes(&app.world_brushes).map(<[_]>::len),
            Some(0),
            "end_drill must pass Some(&[]) so renderer clears stale cover boxes"
        );
    }

    #[test]
    fn t6_h5_open_sens_settings_cleans_up_finder_and_drill() {
        let mut cfg = AppConfig::default();
        cfg.sensitivity.in_game_sens = 0.42;
        cfg.scenario.duration_secs = 45.0;
        let mut app = AimApp::new(cfg);
        app.ui_state.finder_cfg.round_duration_secs = 15.0;

        app.apply_ui_action(UiAction::StartSensFinder);
        app.sens_cfg.in_game_sens = 1.5;
        app.apply_ui_action(UiAction::OpenSensSettings);

        assert!(app.ui_state.finder_session.is_none());
        assert_eq!(app.ui_state.phase, AppPhase::MainMenu);
        assert_eq!(app.ui_state.nav_tab, crate::menu::NavTab::Settings);
        assert_eq!(
            app.ui_state.settings_section,
            crate::menu::settings::SettingsSection::Sensitivity
        );
        assert!((app.sens_cfg.in_game_sens - 0.42).abs() < 1e-9);
        assert!((app.scenario_cfg.duration_secs - 45.0).abs() < 1e-9);
    }

    #[test]
    fn t7_8_rifle_spray_at_pitch_cap_does_not_over_recover_below_start() {
        let mut app = playing_app_with(aim_core::weapon::WeaponKind::TacticalRifle);
        app.camera.pitch_rad = 88.94_f64.to_radians();
        let start_deg = app.camera.pitch_rad.to_degrees();

        app.on_mouse_input(MouseButton::Left, ElementState::Pressed);
        for _ in 0..180 {
            app.tick_weapon(1.0 / 60.0);
        }
        app.on_mouse_input(MouseButton::Left, ElementState::Released);
        for _ in 0..180 {
            app.tick_weapon(1.0 / 60.0);
        }
        let end_deg = app.camera.pitch_rad.to_degrees();
        assert!(
            (end_deg - start_deg).abs() < 0.15,
            "spraying near 89° pitch cap must not over-recover below start ({start_deg:.2}° -> {end_deg:.2}°)"
        );
    }

    #[test]
    fn t8_l1_escape_on_round_or_playlist_complete_returns_to_main_menu() {
        for phase in [AppPhase::RoundComplete, AppPhase::PlaylistComplete] {
            let mut app = AimApp::new(AppConfig::default());
            app.ui_state.phase = phase;
            assert!(
                app.handle_escape_key(),
                "Esc on {phase:?} must be handled and return to MainMenu"
            );
            assert_eq!(app.ui_state.phase, AppPhase::MainMenu);
        }
    }

    #[test]
    fn t8_l2_reset_session_clears_replay_buffers() {
        let mut app = AimApp::new(AppConfig {
            export_replay_path: Some(PathBuf::from("dummy.calibre_replay")),
            ..Default::default()
        });
        app.replay_mouse_deltas.push(RawMouseDeltaRecord {
            timestamp_ns: 1234,
            dx: 5,
            dy: -3,
            button_flags: 0,
        });
        app.replay_events.push(ReplayEvent {
            timestamp_ns: 1234,
            kind: ReplayEventKind::ShotFired {
                yaw_rad: 0.0,
                pitch_rad: 0.0,
                is_hit: false,
            },
        });
        app.reset_session(None, false);
        assert!(
            app.replay_mouse_deltas.is_empty(),
            "reset_session must clear replay_mouse_deltas"
        );
        assert!(
            app.replay_events.is_empty(),
            "reset_session must clear replay_events"
        );
    }

    #[test]
    fn t8_l4_failed_prefs_save_surfaces_status_message() {
        let dir = std::env::temp_dir().join(format!(
            "aimtrainer_app_t8_l4_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        fs::create_dir_all(&dir).unwrap();
        let blocker_file = dir.join("not_a_dir");
        fs::write(&blocker_file, b"file").unwrap();
        let cfg = AppConfig {
            user_prefs_path: Some(blocker_file.join("user_config.json")),
            background_test: true,
            ..Default::default()
        };
        let mut app = AimApp::new(cfg);
        app.save_user_prefs_if_configured();
        assert!(
            app.ui_state.export_status.is_some(),
            "failed prefs save must surface an error message in export_status"
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn t8_l10_csv_export_does_not_overwrite_existing_file() {
        let tmp_dir = std::env::temp_dir().join(format!(
            "aimtrainer_app_t8_l10_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let cfg = AppConfig {
            telemetry_json: Some(tmp_dir.join("run.json")),
            ..Default::default()
        };
        let mut app = AimApp::new(cfg);
        app.ui_state.phase = AppPhase::PlaylistComplete;
        simulate_engine_round(&mut app);

        app.apply_ui_action(UiAction::ExportStatsCsv);
        let first_csv = tmp_dir.join("telemetry_stats_gridshot.csv");
        assert!(first_csv.exists());
        let first_bytes = fs::read_to_string(&first_csv).unwrap();

        // Second export after another round must not overwrite the first CSV file.
        app.reset_session(None, true);
        app.ui_state.phase = AppPhase::PlaylistComplete;
        app.apply_ui_action(UiAction::ExportStatsCsv);

        assert_eq!(
            fs::read_to_string(&first_csv).unwrap(),
            first_bytes,
            "second CSV export must not clobber existing telemetry_stats_gridshot.csv"
        );
        let csv_count = fs::read_dir(&tmp_dir)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|e| e.path().extension().and_then(|s| s.to_str()) == Some("csv"))
            .count();
        assert_eq!(csv_count, 2, "expected 2 distinct CSV export files");
        let _ = fs::remove_dir_all(&tmp_dir);
    }
}
