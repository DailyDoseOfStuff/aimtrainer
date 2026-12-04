use crate::audio::{AudioConfig, AudioCueKind, AudioFeedback};
use crate::config::{AppConfig, present_mode_str};
use crate::monitor::{
    self, MonitorDescriptor, MonitorPreference, PlacementPlan, WindowPlacementReport,
};
use crate::scripted::ScriptedDriver;
use aim_core::camera::Camera;
use aim_core::scenario::{
    BotArchetype, HIT_FLASH_DURATION_SECS, ScenarioConfig, ScenarioEngine, ScenarioKind,
    ScorecardMetrics, SessionStats, ShotOutcome,
};
use aim_core::sensitivity::{GameId, SensitivityConfig, SensitivityRandomizer};
use aim_core::telemetry::{LatencySummary, TELEMETRY_CAPACITY, TelemetryRing};
use aim_render::arena::MAX_TARGET_INSTANCES;
use aim_render::{
    ArenaTargetCosmetics, CrosshairBuilderConfig, CrosshairStyle, FrameEffects, HitEffectEvent,
    LowLatencyRenderOptions, RenderError, RenderSnapshot, Renderer, TargetMeshKind,
    TargetRenderInstance, VramStats,
};
use glam::{DVec3, Vec3};
use serde::Serialize;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
#[cfg(windows)]
use winit::platform::windows::WindowAttributesExtWindows;
#[cfg(windows)]
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::{CursorGrabMode, Window, WindowId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum PauseTab {
    #[default]
    GameplaySens,
    CrosshairVisuals,
    AudioLatency,
}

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
    let cam_pos = camera.position.as_vec3();
    let fwd = camera.forward().as_vec3().normalize();
    let right = camera.right().as_vec3().normalize();
    let muzzle = cam_pos + right * 0.06 + Vec3::new(0.0, -0.12, 0.0);
    let aim_point = cam_pos + fwd * 14.0;
    let delta = aim_point - muzzle;
    let tracer_len = delta.length().max(0.1);
    let dir = delta / tracer_len;
    HitEffectEvent::miss(muzzle, dir, tracer_len, miss_color)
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
    crosshair: CrosshairStyle,
    crosshair_builder: CrosshairBuilderConfig,
    cosmetics: ArenaTargetCosmetics,
    render_options: LowLatencyRenderOptions,
    audio_cfg: AudioConfig,
    audio: AudioFeedback,
    pause_tab: PauseTab,
    hitmarker_alpha: f32,
    left_mouse_held: bool,
    paused: bool,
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
    telemetry_written: bool,
    exited: bool,
    fatal_error: Option<String>,
    selected_game_idx: usize,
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
        let crosshair = CrosshairStyle {
            size_px: cfg.crosshair.length_px,
            thickness_px: cfg.crosshair.thickness_px,
            gap_px: cfg.crosshair.center_gap_px,
            dot: cfg.crosshair.dot,
            color: cfg.crosshair.color,
        };

        Self {
            surface_size: (cfg.window_width, cfg.window_height),
            r6_multiplier: cfg.r6_multiplier,
            ads_active: cfg.ads_active,
            randomizer,
            crosshair_builder: cfg.crosshair,
            cosmetics: cfg.cosmetics,
            render_options: cfg.render_options,
            audio_cfg: cfg.audio,
            audio,
            pause_tab: PauseTab::GameplaySens,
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
            crosshair,
            hitmarker_alpha: 0.0,
            left_mouse_held: false,
            paused: false,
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
            telemetry_written: false,
            exited: false,
            fatal_error: None,
            selected_game_idx,
        }
    }

    fn is_active_play(&self) -> bool {
        self.focused && !self.paused && !self.engine.is_finished()
    }

    fn sync_cursor(&self, window: &Window) {
        if self.is_scripted || self.background_mode {
            return;
        }
        let should_grab = self.focused && !self.paused && !self.engine.is_finished();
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
        self.camera.apply_raw_mouse_delta_xy(dx, dy, ax, ay);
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
                if !self.engine.config().kind.is_tracking() {
                    // Snapshot up to 8 target centers on stack so we can compute exact radial normal
                    // after handle_shot respawns the hit target.
                    let mut center_snap = [(0_u64, DVec3::ZERO); 8];
                    let snap_len = self.engine.targets().len().min(8);
                    for (slot, t) in center_snap[..snap_len]
                        .iter_mut()
                        .zip(self.engine.targets().iter())
                    {
                        *slot = (t.id, t.center());
                    }

                    let prev_headshots = self.engine.stats().headshots;
                    let prev_kills = self.engine.stats().kill_total;
                    let t0 = Instant::now();
                    let ray = self.camera.ray();
                    let now_ns = self.run_start_instant.elapsed().as_nanos() as u64;
                    let outcome = self.engine.handle_shot(&ray, now_ns);
                    let proc_ns = t0.elapsed().as_nanos() as u64;
                    self.telemetry.record_input_proc(proc_ns);

                    match outcome {
                        ShotOutcome::Hit {
                            target_id,
                            distance,
                        } => {
                            self.hitmarker_alpha = 1.0;
                            let is_headshot = self.engine.stats().headshots > prev_headshots;
                            let is_kill = self.engine.stats().kill_total > prev_kills;
                            let cue = if is_headshot {
                                AudioCueKind::Headshot
                            } else if is_kill {
                                AudioCueKind::Kill
                            } else {
                                AudioCueKind::Hit
                            };
                            self.audio.emit_cue(cue, self.engine.stats().streak);

                            let impact_pos = (ray.origin + ray.dir * distance).as_vec3();
                            let radial_normal = center_snap[..snap_len]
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
                                renderer.emit_hit_effect(build_miss_hit_effect_with_color(
                                    &self.camera,
                                    self.cosmetics.miss_target_color,
                                ));
                            }
                        }
                        ShotOutcome::Ignored => {}
                    }
                }
            }
            ElementState::Released => {
                self.left_mouse_held = false;
            }
        }
    }

    fn reset_session(&mut self, window: Option<&Window>) {
        self.engine = ScenarioEngine::new(self.scenario_cfg);
        self.ads_active = self.cfg.ads_active;
        self.randomizer.reset();
        self.camera = Camera::from_sensitivity_config(default_camera_pos(), &self.sens_cfg);
        self.camera
            .sync_from_sensitivity_config(&self.sens_cfg, self.ads_active);
        self.telemetry.clear();
        self.hud_summary = LatencySummary::default();
        self.hitmarker_alpha = 0.0;
        self.left_mouse_held = false;
        self.paused = false;
        self.was_finished = false;
        self.last_frame_start = Some(Instant::now());
        self.last_frame_end = None;
        self.run_start_instant = Instant::now();
        if let Some(w) = window {
            self.sync_cursor(w);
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
            scenario: self.engine.config().kind.as_str().to_string(),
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

    fn handle_redraw(&mut self, event_loop: &ActiveEventLoop) {
        if self.exited || self.renderer.is_none() || self.window.is_none() {
            return;
        }

        let frame_start = Instant::now();
        let dt_secs = self
            .last_frame_start
            .replace(frame_start)
            .map(|prev| frame_start.duration_since(prev).as_secs_f64())
            .unwrap_or(1.0 / 60.0)
            .clamp(1e-6, 0.1);

        if self.is_scripted && !self.engine.is_finished() {
            let step = self.scripted.step_with_xy(
                dt_secs,
                &self.camera,
                &self.sens_cfg,
                &self.engine,
                self.ads_active,
                self.randomizer.current_multiplier(),
            );
            self.on_mouse_motion(step.dx, step.dy);
            if let Some(btn_state) = step.mouse_button {
                self.on_mouse_input(MouseButton::Left, btn_state);
            }
        }

        if !self.paused && !self.engine.is_finished() {
            self.randomizer.tick(dt_secs);
            let prev_despawns = self.engine.stats().despawns;
            self.engine.tick(dt_secs);
            if self.engine.stats().despawns > prev_despawns {
                self.audio.emit_cue(AudioCueKind::Spawn, 0);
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
                    let cue = if self.engine.stats().headshots > prev_hs {
                        AudioCueKind::Headshot
                    } else {
                        AudioCueKind::Hit
                    };
                    self.audio.emit_cue(cue, self.engine.stats().streak);
                }
            }
            self.hitmarker_alpha = (self.hitmarker_alpha - (dt_secs as f32) * 5.0).max(0.0);
        }

        let just_finished = self.engine.is_finished() && !self.was_finished;
        if just_finished {
            self.was_finished = true;
            self.left_mouse_held = false;
            if !self.is_scripted
                && let Some(window) = &self.window
            {
                self.sync_cursor(window);
            }
        }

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
        for target in self.engine.targets() {
            if let Some(inst) =
                TargetRenderInstance::from_target_state_with_cosmetics(target, &self.cosmetics)
            {
                self.target_instances.push(inst);
                let kind = match target.archetype {
                    BotArchetype::Sphere => TargetMeshKind::Sphere,
                    BotArchetype::Headshot { .. } => TargetMeshKind::Humanoid,
                };
                self.target_kinds.push(kind);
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
        let snapshot = RenderSnapshot {
            view_proj: self.camera.view_proj_f32(aspect),
            targets: &self.target_instances,
            crosshair: self.crosshair,
            hitmarker_alpha: self.hitmarker_alpha,
            show_crosshair: !self.paused && (self.is_scripted || !self.engine.is_finished()),
        };
        let effects = FrameEffects {
            dt_secs: dt_secs as f32,
            target_kinds: &self.target_kinds,
            target_yaws_rad: &self.target_yaws_rad,
            target_head_flashes: &self.target_head_flashes,
            target_health_ratios: &self.target_health_ratios,
            impulses: &[],
            crosshair_override: Some(self.crosshair_builder),
            cosmetics_override: Some(self.cosmetics),
            post_processing_fx: Some(self.render_options.post_processing_fx),
        };

        let mut want_resume = false;
        let mut want_restart = false;
        let mut want_quit = false;
        let mut sens_changed = false;
        let mut rand_changed = false;
        let mut render_opts_changed = false;
        let mut audio_changed = false;
        let mut new_scenario_kind: Option<ScenarioKind> = None;

        let stats = *self.engine.stats();
        let scorecard = self.engine.scorecard();
        let finished = self.engine.is_finished();
        let paused = self.paused;
        let is_scripted = self.is_scripted;
        let ads_active = self.ads_active;
        let rand_mult = self.randomizer.current_multiplier();
        let hud_summary = self.hud_summary;
        let hud_vram = self.hud_vram_stats;
        let hud_mem = self.hud_mem_stats;
        let present_label = self
            .renderer
            .as_ref()
            .map(|r| present_mode_str(r.active_present_mode()))
            .unwrap_or("immediate");

        let sens_cfg = &mut self.sens_cfg;
        let r6_mult = &mut self.r6_multiplier;
        let selected_game_idx = &mut self.selected_game_idx;
        let scenario_cfg = &mut self.scenario_cfg;
        let crosshair_builder = &mut self.crosshair_builder;
        let cosmetics = &mut self.cosmetics;
        let render_options = &mut self.render_options;
        let audio_cfg = &mut self.audio_cfg;
        let pause_tab = &mut self.pause_tab;

        let render_result = {
            let renderer = self.renderer.as_mut().expect("renderer initialized");
            renderer.set_frame_dt(dt_secs as f32);
            renderer.render_with_effects(&snapshot, &effects, |ctx| {
                if !paused && (is_scripted || !finished) {
                    let remaining = (stats.duration_secs - stats.elapsed_secs).max(0.0);
                    let vram_mb = hud_vram.total_bytes as f64 / (1024.0 * 1024.0);
                    let ram_mb = hud_mem.working_set_bytes as f64 / (1024.0 * 1024.0);
                    let sx = sens_cfg.effective_sens_x();
                    let sy = sens_cfg.effective_sens_y();
                    let sens_str = if (sx - sy).abs() < 1e-6 {
                        format!("{:.3}", sx)
                    } else {
                        format!("{:.3}/{:.3}", sx, sy)
                    };
                    let ads_badge = if ads_active && sens_cfg.ads.enabled {
                        format!("  |  [ADS {:.0}°]", sens_cfg.ads.zoom_fov_deg)
                    } else {
                        String::new()
                    };
                    let rand_badge = if sens_cfg.randomizer.enabled {
                        format!("  |  [RAND x{:.2}]", rand_mult)
                    } else {
                        String::new()
                    };
                    let audio_badge = if audio_cfg.enabled { "Audio ON" } else { "Audio OFF" };

                    egui::Area::new(egui::Id::unique("aim_active_hud"))
                        .interactable(false)
                        .fixed_pos(egui::pos2(14.0, 14.0))
                        .show(ctx, |ui| {
                            egui::Frame::new()
                                .fill(egui::Color32::from_rgba_unmultiplied(12, 16, 22, 185))
                                .inner_margin(egui::Margin::same(10))
                                .corner_radius(6.0)
                                .show(ui, |ui| {
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "{}  |  sens {} (x{:.3})  |  {:.0} DPI  |  {:.2} cm/360{}{}",
                                            sens_cfg.game.display_name(),
                                            sens_str,
                                            sens_cfg.conversion_factor(),
                                            sens_cfg.dpi,
                                            sens_cfg.cm_per_360(),
                                            ads_badge,
                                            rand_badge,
                                        ))
                                        .color(egui::Color32::from_rgb(210, 225, 245))
                                        .size(13.0),
                                    );
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "{}  |  {}  |  {:.0} FPS ({:.2} ms)  |  VRAM {:.1} MB  |  RAM {:.1} MB  |  {}",
                                            scenario_cfg.kind,
                                            present_label,
                                            hud_summary.fps,
                                            hud_summary.mean_frame_ms,
                                            vram_mb,
                                            ram_mb,
                                            audio_badge,
                                        ))
                                        .color(egui::Color32::from_rgb(160, 205, 185))
                                        .size(12.5),
                                    );
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "Score {}  |  Acc {:.1}%  |  {}/{} hits  |  Kills {} (HS {})  |  Streak {}  |  Time {:.1}s",
                                            stats.score,
                                            stats.accuracy_pct,
                                            stats.hits,
                                            stats.shots,
                                            stats.kill_total,
                                            stats.headshots,
                                            stats.streak,
                                            remaining,
                                        ))
                                        .color(egui::Color32::WHITE)
                                        .size(14.0)
                                        .strong(),
                                    );
                                });
                        });
                } else if paused && !is_scripted && !finished {
                    egui::Window::new("Paused — Settings (ESC to Resume)")
                        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                        .collapsible(false)
                        .resizable(false)
                        .default_width(600.0)
                        .show(ctx, |ui| {
                            ui.horizontal(|ui| {
                                if ui.button("Resume").clicked() {
                                    want_resume = true;
                                }
                                if ui.button("Restart").clicked() {
                                    want_restart = true;
                                }
                                if ui.button("Quit").clicked() {
                                    want_quit = true;
                                }
                                ui.separator();
                                ui.selectable_value(
                                    pause_tab,
                                    PauseTab::GameplaySens,
                                    "Gameplay & Sens",
                                );
                                ui.selectable_value(
                                    pause_tab,
                                    PauseTab::CrosshairVisuals,
                                    "Crosshair & Visuals",
                                );
                                ui.selectable_value(
                                    pause_tab,
                                    PauseTab::AudioLatency,
                                    "Audio & Latency",
                                );
                            });
                            ui.separator();

                            egui::ScrollArea::vertical()
                                .max_height(460.0)
                                .show(ui, |ui| match *pause_tab {
                                    PauseTab::GameplaySens => {
                                        egui::Grid::new("settings_gameplay_grid")
                                            .num_columns(2)
                                            .spacing([14.0, 5.0])
                                            .show(ui, |ui| {
                                                ui.label("Game Preset");
                                                let current_name =
                                                    GameId::ALL_PRESETS[*selected_game_idx]
                                                        .display_name();
                                                egui::ComboBox::from_id_salt("pause_game_preset")
                                                    .selected_text(current_name)
                                                    .show_ui(ui, |ui| {
                                                        for (idx, preset) in
                                                            GameId::ALL_PRESETS.iter().enumerate()
                                                        {
                                                            if ui
                                                                .selectable_value(
                                                                    selected_game_idx,
                                                                    idx,
                                                                    preset.display_name(),
                                                                )
                                                                .clicked()
                                                            {
                                                                sens_cfg.game = match preset {
                                                                    GameId::RainbowSixSiege {
                                                                        ..
                                                                    } => GameId::RainbowSixSiege {
                                                                        multiplier: *r6_mult,
                                                                    },
                                                                    other => *other,
                                                                };
                                                                sens_changed = true;
                                                            }
                                                        }
                                                    });
                                                ui.end_row();

                                                ui.label("Base Sens");
                                                if ui
                                                    .add(
                                                        egui::DragValue::new(
                                                            &mut sens_cfg.in_game_sens,
                                                        )
                                                        .range(0.001..=100.0)
                                                        .speed(0.01),
                                                    )
                                                    .changed()
                                                {
                                                    sens_changed = true;
                                                }
                                                ui.end_row();

                                                ui.label("Sens X / Y");
                                                ui.horizontal(|ui| {
                                                    let mut sx = sens_cfg.effective_sens_x();
                                                    let mut sy = sens_cfg.effective_sens_y();
                                                    if ui
                                                        .add(
                                                            egui::DragValue::new(&mut sx)
                                                                .prefix("X: ")
                                                                .range(0.001..=100.0)
                                                                .speed(0.01),
                                                        )
                                                        .changed()
                                                    {
                                                        sens_cfg.sens_x = Some(sx);
                                                        sens_changed = true;
                                                    }
                                                    if ui
                                                        .add(
                                                            egui::DragValue::new(&mut sy)
                                                                .prefix("Y: ")
                                                                .range(0.001..=100.0)
                                                                .speed(0.01),
                                                        )
                                                        .changed()
                                                    {
                                                        sens_cfg.sens_y = Some(sy);
                                                        sens_changed = true;
                                                    }
                                                    if ui.button("Sync").clicked() {
                                                        sens_cfg.sens_x = None;
                                                        sens_cfg.sens_y = None;
                                                        sens_changed = true;
                                                    }
                                                });
                                                ui.end_row();

                                                if matches!(
                                                    sens_cfg.game,
                                                    GameId::RainbowSixSiege { .. }
                                                ) {
                                                    ui.label("R6S Multiplier");
                                                    if ui
                                                        .add(
                                                            egui::DragValue::new(r6_mult)
                                                                .range(0.0001..=1.0)
                                                                .speed(0.0001),
                                                        )
                                                        .changed()
                                                    {
                                                        sens_cfg.game = GameId::RainbowSixSiege {
                                                            multiplier: *r6_mult,
                                                        };
                                                        sens_changed = true;
                                                    }
                                                    ui.end_row();
                                                }

                                                ui.label("Mouse DPI");
                                                if ui
                                                    .add(
                                                        egui::DragValue::new(&mut sens_cfg.dpi)
                                                            .range(100.0..=16000.0)
                                                            .speed(10.0),
                                                    )
                                                    .changed()
                                                {
                                                    sens_changed = true;
                                                }
                                                ui.end_row();

                                                ui.label("FOV (16:9 Horiz / Vert)");
                                                ui.horizontal(|ui| {
                                                    if ui
                                                        .add(
                                                            egui::DragValue::new(
                                                                &mut sens_cfg.fov_deg,
                                                            )
                                                            .range(40.0..=150.0)
                                                            .speed(0.5),
                                                        )
                                                        .changed()
                                                    {
                                                        sens_changed = true;
                                                    }
                                                    ui.label(format!(
                                                        "V-FOV: {:.2}°",
                                                        sens_cfg.vertical_fov_deg()
                                                    ));
                                                });
                                                ui.end_row();

                                                ui.label("Invert Y");
                                                if ui.checkbox(&mut sens_cfg.invert_y, "").changed()
                                                {
                                                    sens_changed = true;
                                                }
                                                ui.end_row();

                                                ui.label("ADS (RMB Toggle)");
                                                ui.horizontal(|ui| {
                                                    if ui
                                                        .checkbox(
                                                            &mut sens_cfg.ads.enabled,
                                                            "Enabled",
                                                        )
                                                        .changed()
                                                    {
                                                        sens_changed = true;
                                                    }
                                                    if ui
                                                        .add(
                                                            egui::DragValue::new(
                                                                &mut sens_cfg.ads.zoom_fov_deg,
                                                            )
                                                            .prefix("Zoom FOV: ")
                                                            .range(20.0..=140.0)
                                                            .speed(0.5),
                                                        )
                                                        .changed()
                                                    {
                                                        sens_changed = true;
                                                    }
                                                    if ui
                                                        .checkbox(
                                                            &mut sens_cfg.ads.focal_length_scaling,
                                                            "Focal Scale",
                                                        )
                                                        .changed()
                                                    {
                                                        sens_changed = true;
                                                    }
                                                });
                                                ui.end_row();

                                                ui.label("ADS Mult / X / Y");
                                                ui.horizontal(|ui| {
                                                    if ui
                                                        .add(
                                                            egui::DragValue::new(
                                                                &mut sens_cfg.ads.ads_multiplier,
                                                            )
                                                            .prefix("Mult: ")
                                                            .range(0.05..=5.0)
                                                            .speed(0.01),
                                                        )
                                                        .changed()
                                                    {
                                                        sens_changed = true;
                                                    }
                                                    let mut ax = sens_cfg
                                                        .ads
                                                        .ads_sens_x
                                                        .unwrap_or_else(|| {
                                                            sens_cfg.effective_sens_x()
                                                        });
                                                    let mut ay = sens_cfg
                                                        .ads
                                                        .ads_sens_y
                                                        .unwrap_or_else(|| {
                                                            sens_cfg.effective_sens_y()
                                                        });
                                                    if ui
                                                        .add(
                                                            egui::DragValue::new(&mut ax)
                                                                .prefix("X: ")
                                                                .range(0.001..=100.0)
                                                                .speed(0.01),
                                                        )
                                                        .changed()
                                                    {
                                                        sens_cfg.ads.ads_sens_x = Some(ax);
                                                        sens_changed = true;
                                                    }
                                                    if ui
                                                        .add(
                                                            egui::DragValue::new(&mut ay)
                                                                .prefix("Y: ")
                                                                .range(0.001..=100.0)
                                                                .speed(0.01),
                                                        )
                                                        .changed()
                                                    {
                                                        sens_cfg.ads.ads_sens_y = Some(ay);
                                                        sens_changed = true;
                                                    }
                                                });
                                                ui.end_row();

                                                ui.label("Sens Randomizer");
                                                ui.horizontal(|ui| {
                                                    if ui
                                                        .checkbox(
                                                            &mut sens_cfg.randomizer.enabled,
                                                            "Active",
                                                        )
                                                        .changed()
                                                    {
                                                        rand_changed = true;
                                                    }
                                                    if ui
                                                        .add(
                                                            egui::DragValue::new(
                                                                &mut sens_cfg.randomizer.std_dev,
                                                            )
                                                            .prefix("SD: ")
                                                            .range(0.0..=1.0)
                                                            .speed(0.01),
                                                        )
                                                        .changed()
                                                    {
                                                        rand_changed = true;
                                                    }
                                                    if ui
                                                        .add(
                                                            egui::DragValue::new(
                                                                &mut sens_cfg
                                                                    .randomizer
                                                                    .interval_secs,
                                                            )
                                                            .prefix("Int(s): ")
                                                            .range(0.1..=30.0)
                                                            .speed(0.1),
                                                        )
                                                        .changed()
                                                    {
                                                        rand_changed = true;
                                                    }
                                                });
                                                ui.end_row();

                                                ui.label("Randomizer Bounds");
                                                ui.horizontal(|ui| {
                                                    if ui
                                                        .add(
                                                            egui::DragValue::new(
                                                                &mut sens_cfg
                                                                    .randomizer
                                                                    .min_multiplier,
                                                            )
                                                            .prefix("Min: ")
                                                            .range(0.1..=2.0)
                                                            .speed(0.02),
                                                        )
                                                        .changed()
                                                    {
                                                        if sens_cfg.randomizer.max_multiplier
                                                            < sens_cfg.randomizer.min_multiplier
                                                        {
                                                            sens_cfg.randomizer.max_multiplier =
                                                                sens_cfg.randomizer.min_multiplier;
                                                        }
                                                        rand_changed = true;
                                                    }
                                                    if ui
                                                        .add(
                                                            egui::DragValue::new(
                                                                &mut sens_cfg
                                                                    .randomizer
                                                                    .max_multiplier,
                                                            )
                                                            .prefix("Max: ")
                                                            .range(0.1..=5.0)
                                                            .speed(0.02),
                                                        )
                                                        .changed()
                                                    {
                                                        if sens_cfg.randomizer.max_multiplier
                                                            < sens_cfg.randomizer.min_multiplier
                                                        {
                                                            sens_cfg.randomizer.min_multiplier =
                                                                sens_cfg.randomizer.max_multiplier;
                                                        }
                                                        rand_changed = true;
                                                    }
                                                });
                                                ui.end_row();

                                                ui.label("Scenario");
                                                egui::ComboBox::from_id_salt("pause_scenario_kind")
                                                    .selected_text(scenario_cfg.kind.as_str())
                                                    .show_ui(ui, |ui| {
                                                        for kind in ScenarioKind::ALL {
                                                            if ui
                                                                .selectable_value(
                                                                    &mut scenario_cfg.kind,
                                                                    kind,
                                                                    kind.as_str(),
                                                                )
                                                                .clicked()
                                                            {
                                                                new_scenario_kind = Some(kind);
                                                            }
                                                        }
                                                    });
                                                ui.end_row();

                                                ui.label("Duration (applies on Restart)");
                                                ui.add(
                                                    egui::DragValue::new(
                                                        &mut scenario_cfg.duration_secs,
                                                    )
                                                    .range(1.0..=300.0)
                                                    .speed(0.5),
                                                );
                                                ui.end_row();
                                            });
                                    }
                                    PauseTab::CrosshairVisuals => {
                                        egui::Grid::new("settings_visuals_grid")
                                            .num_columns(2)
                                            .spacing([14.0, 5.0])
                                            .show(ui, |ui| {
                                                ui.label("Crosshair Dot / Size");
                                                ui.horizontal(|ui| {
                                                    ui.checkbox(&mut crosshair_builder.dot, "Dot");
                                                    ui.add(
                                                        egui::DragValue::new(
                                                            &mut crosshair_builder.dot_size_px,
                                                        )
                                                        .range(0.5..=24.0)
                                                        .speed(0.25),
                                                    );
                                                });
                                                ui.end_row();

                                                ui.label("Crosshair Arms (Len/Thick/Gap)");
                                                ui.horizontal(|ui| {
                                                    ui.add(
                                                        egui::DragValue::new(
                                                            &mut crosshair_builder.length_px,
                                                        )
                                                        .prefix("L: ")
                                                        .range(0.0..=40.0)
                                                        .speed(0.25),
                                                    );
                                                    ui.add(
                                                        egui::DragValue::new(
                                                            &mut crosshair_builder.thickness_px,
                                                        )
                                                        .prefix("T: ")
                                                        .range(1.0..=16.0)
                                                        .speed(0.25),
                                                    );
                                                    ui.add(
                                                        egui::DragValue::new(
                                                            &mut crosshair_builder.center_gap_px,
                                                        )
                                                        .prefix("G: ")
                                                        .range(0.0..=32.0)
                                                        .speed(0.25),
                                                    );
                                                });
                                                ui.end_row();

                                                ui.label("Circle Radius / Outline");
                                                ui.horizontal(|ui| {
                                                    ui.add(
                                                        egui::DragValue::new(
                                                            &mut crosshair_builder.circle_radius_px,
                                                        )
                                                        .prefix("R: ")
                                                        .range(0.0..=64.0)
                                                        .speed(0.5),
                                                    );
                                                    ui.add(
                                                        egui::DragValue::new(
                                                            &mut crosshair_builder.outline_opacity,
                                                        )
                                                        .prefix("Out: ")
                                                        .range(0.0..=1.0)
                                                        .speed(0.02),
                                                    );
                                                });
                                                ui.end_row();

                                                ui.label("Crosshair RGBA");
                                                ui.color_edit_button_rgba_unmultiplied(
                                                    &mut crosshair_builder.color,
                                                );
                                                ui.end_row();

                                                ui.label("Target / Hit / Miss Colors");
                                                ui.horizontal(|ui| {
                                                    ui.color_edit_button_rgba_unmultiplied(
                                                        &mut cosmetics.target_color,
                                                    );
                                                    ui.color_edit_button_rgba_unmultiplied(
                                                        &mut cosmetics.hit_target_color,
                                                    );
                                                    ui.color_edit_button_rgba_unmultiplied(
                                                        &mut cosmetics.miss_target_color,
                                                    );
                                                });
                                                ui.end_row();

                                                ui.label("Metallic / Smoothness");
                                                ui.horizontal(|ui| {
                                                    ui.add(
                                                        egui::DragValue::new(
                                                            &mut cosmetics.target_metallic,
                                                        )
                                                        .prefix("Met: ")
                                                        .range(0.0..=1.0)
                                                        .speed(0.02),
                                                    );
                                                    ui.add(
                                                        egui::DragValue::new(
                                                            &mut cosmetics.target_smoothness,
                                                        )
                                                        .prefix("Sm: ")
                                                        .range(0.0..=1.0)
                                                        .speed(0.02),
                                                    );
                                                });
                                                ui.end_row();

                                                ui.label("Healthbar Scale / Opacity");
                                                ui.horizontal(|ui| {
                                                    ui.add(
                                                        egui::DragValue::new(
                                                            &mut cosmetics.healthbar_scale,
                                                        )
                                                        .prefix("Scale: ")
                                                        .range(0.0..=3.0)
                                                        .speed(0.05),
                                                    );
                                                    ui.add(
                                                        egui::DragValue::new(
                                                            &mut cosmetics.healthbar_opacity,
                                                        )
                                                        .prefix("Op: ")
                                                        .range(0.0..=1.0)
                                                        .speed(0.02),
                                                    );
                                                });
                                                ui.end_row();

                                                ui.label("Arena Tile (Floor/Wall) & Fog");
                                                ui.horizontal(|ui| {
                                                    ui.add(
                                                        egui::DragValue::new(
                                                            &mut cosmetics.floor_tint[3],
                                                        )
                                                        .prefix("Flr: ")
                                                        .range(0.1..=2.0)
                                                        .speed(0.05),
                                                    );
                                                    ui.add(
                                                        egui::DragValue::new(
                                                            &mut cosmetics.wall_tint[3],
                                                        )
                                                        .prefix("Wall: ")
                                                        .range(0.1..=2.0)
                                                        .speed(0.05),
                                                    );
                                                    ui.add(
                                                        egui::DragValue::new(
                                                            &mut cosmetics.sky_tint[3],
                                                        )
                                                        .prefix("Fog: ")
                                                        .range(0.0..=2.0)
                                                        .speed(0.05),
                                                    );
                                                });
                                                ui.end_row();
                                            });
                                    }
                                    PauseTab::AudioLatency => {
                                        egui::Grid::new("settings_latency_grid")
                                            .num_columns(2)
                                            .spacing([14.0, 5.0])
                                            .show(ui, |ui| {
                                                ui.label("Present Mode");
                                                ui.label(present_label);
                                                ui.end_row();

                                                ui.label("Max Queued Frames (1..=3)");
                                                if ui
                                                    .add(
                                                        egui::DragValue::new(
                                                            &mut render_options.max_queued_frames,
                                                        )
                                                        .range(1..=3)
                                                        .speed(1),
                                                    )
                                                    .changed()
                                                {
                                                    render_opts_changed = true;
                                                }
                                                ui.end_row();

                                                ui.label("FPS Limit (0 = uncapped)");
                                                ui.add(
                                                    egui::DragValue::new(
                                                        &mut render_options.fps_limit,
                                                    )
                                                    .range(0..=1000)
                                                    .speed(5),
                                                );
                                                ui.end_row();

                                                ui.label("Post-Processing FX");
                                                if ui
                                                    .checkbox(
                                                        &mut render_options.post_processing_fx,
                                                        "Enable subtle vignette/contrast",
                                                    )
                                                    .changed()
                                                {
                                                    render_opts_changed = true;
                                                }
                                                ui.end_row();

                                                ui.label("Audio Hit Feedback");
                                                if ui
                                                    .checkbox(&mut audio_cfg.enabled, "Enabled")
                                                    .changed()
                                                {
                                                    audio_changed = true;
                                                }
                                                ui.end_row();

                                                ui.label("Hit Sound Cooldown (ms)");
                                                let mut cd_ms =
                                                    audio_cfg.hit_sound_cooldown_secs * 1000.0;
                                                if ui
                                                    .add(
                                                        egui::DragValue::new(&mut cd_ms)
                                                            .range(0.0..=500.0)
                                                            .speed(1.0),
                                                    )
                                                    .changed()
                                                {
                                                    audio_cfg.hit_sound_cooldown_secs =
                                                        cd_ms / 1000.0;
                                                    audio_changed = true;
                                                }
                                                ui.end_row();

                                                ui.label("Streak Pitch Scaling");
                                                if ui
                                                    .checkbox(
                                                        &mut audio_cfg.pitch_scaling,
                                                        "Scale pitch by streak",
                                                    )
                                                    .changed()
                                                {
                                                    audio_changed = true;
                                                }
                                                ui.end_row();
                                            });
                                    }
                                });

                            ui.separator();
                            ui.label(format!(
                                "Conv: {:.5}  |  App Sens X/Y: {:.4}/{:.4}  |  {:.2} cm/360°",
                                sens_cfg.conversion_factor(),
                                sens_cfg.app_sensitivity_x(),
                                sens_cfg.app_sensitivity_y(),
                                sens_cfg.cm_per_360(),
                            ));
                            ui.label(format!(
                                "FPS: {:.1}  |  p99: {:.2} ms  |  Input p99: {:.1} us  |  VRAM: {:.1} MB  |  RAM: {:.1} MB",
                                hud_summary.fps,
                                hud_summary.p99_frame_ms,
                                hud_summary.input_proc_p99_us,
                                hud_vram.total_bytes as f64 / (1024.0 * 1024.0),
                                hud_mem.working_set_bytes as f64 / (1024.0 * 1024.0),
                            ));
                        });
                } else if finished && !is_scripted {
                    egui::Window::new("Scenario Complete")
                        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
                        .collapsible(false)
                        .resizable(false)
                        .default_width(620.0)
                        .show(ctx, |ui| {
                            ui.heading(format!(
                                "{} — {} | {:.2} cm/360°",
                                scenario_cfg.kind,
                                sens_cfg.game.display_name(),
                                sens_cfg.cm_per_360()
                            ));
                            ui.separator();
                            egui::ScrollArea::vertical().max_height(500.0).show(ui, |ui| {
                                ui.label(format!(
                                    "Score: {}  |  Accuracy: {:.2}% ({} hits / {} misses / {} shots)",
                                    stats.score,
                                    stats.accuracy_pct,
                                    stats.hits,
                                    stats.misses,
                                    stats.shots
                                ));
                                ui.label(format!(
                                    "Kills: {} ({:.2} KPS, TTK {:.1} ms)  |  Headshots: {}  |  Bodyshots: {}  |  Best Streak: {}",
                                    scorecard.kill_total,
                                    scorecard.kills_per_sec,
                                    scorecard.time_per_kill_ms,
                                    scorecard.headshots,
                                    scorecard.bodyshots,
                                    stats.best_streak
                                ));
                                ui.label(format!(
                                    "Flick Error: {} samples | Undershoot: {} | On-Target: {} | Overshoot: {} | Mean Err: {:.2}°",
                                    scorecard.flick_error.sample_count,
                                    scorecard.flick_error.undershoots,
                                    scorecard.flick_error.on_targets,
                                    scorecard.flick_error.overshoots,
                                    scorecard.flick_error.mean_error_deg
                                ));
                                ui.label(format!(
                                    "8-Sector Acc (%): R {:.0} UR {:.0} U {:.0} UL {:.0} L {:.0} DL {:.0} D {:.0} DR {:.0}",
                                    scorecard.acc_sectors[0],
                                    scorecard.acc_sectors[1],
                                    scorecard.acc_sectors[2],
                                    scorecard.acc_sectors[3],
                                    scorecard.acc_sectors[4],
                                    scorecard.acc_sectors[5],
                                    scorecard.acc_sectors[6],
                                    scorecard.acc_sectors[7],
                                ));
                                ui.label(format!(
                                    "Miss Sectors: R {} UR {} U {} UL {} L {} DL {} D {} DR {}",
                                    scorecard.miss_sectors.right,
                                    scorecard.miss_sectors.up_right,
                                    scorecard.miss_sectors.up,
                                    scorecard.miss_sectors.up_left,
                                    scorecard.miss_sectors.left,
                                    scorecard.miss_sectors.down_left,
                                    scorecard.miss_sectors.down,
                                    scorecard.miss_sectors.down_right,
                                ));
                                if scenario_cfg.kind.is_tracking() {
                                    ui.label(format!(
                                        "Tracking: OTR {:.1}% | Avg On/Off {:.0}/{:.0} ms | Max On/Off {:.0}/{:.0} ms | Smoothness {:.2}",
                                        scorecard.tracking.otr * 100.0,
                                        scorecard.tracking.avg_time_on_ms,
                                        scorecard.tracking.avg_time_off_ms,
                                        scorecard.tracking.max_time_on_ms,
                                        scorecard.tracking.max_time_off_ms,
                                        scorecard.tracking.smoothness
                                    ));
                                }
                                ui.separator();
                                ui.label(format!(
                                    "Frame Pacing: {:.1} FPS | mean {:.2} ms | p50 {:.2} | p95 {:.2} | p99 {:.2} | max {:.2}",
                                    hud_summary.fps,
                                    hud_summary.mean_frame_ms,
                                    hud_summary.p50_frame_ms,
                                    hud_summary.p95_frame_ms,
                                    hud_summary.p99_frame_ms,
                                    hud_summary.max_frame_ms,
                                ));
                                ui.label(format!(
                                    "Input Latency: {} samples | mean {:.2} us | p99 {:.2} us | max {:.2} us",
                                    hud_summary.input_proc_samples,
                                    hud_summary.input_proc_mean_us,
                                    hud_summary.input_proc_p99_us,
                                    hud_summary.input_proc_max_us,
                                ));
                                ui.label(format!(
                                    "Memory: VRAM {:.2} MB | Working Set {:.2} MB | Private {:.2} MB",
                                    hud_vram.total_bytes as f64 / (1024.0 * 1024.0),
                                    hud_mem.working_set_bytes as f64 / (1024.0 * 1024.0),
                                    hud_mem.private_bytes as f64 / (1024.0 * 1024.0),
                                ));
                            });
                            ui.separator();
                            ui.horizontal(|ui| {
                                if ui.button("Restart").clicked() {
                                    want_restart = true;
                                }
                                if ui.button("Quit").clicked() {
                                    want_quit = true;
                                }
                            });
                        });
                }
            })
        };

        if sens_changed {
            self.camera
                .sync_from_sensitivity_config(&self.sens_cfg, self.ads_active);
        }
        if rand_changed {
            self.randomizer.set_config(self.sens_cfg.randomizer);
        }
        if render_opts_changed && let Some(renderer) = &mut self.renderer {
            renderer.set_max_queued_frames(self.render_options.max_queued_frames);
            renderer.set_post_processing_fx(self.render_options.post_processing_fx);
        }
        if audio_changed {
            self.audio
                .set_config(self.audio_cfg, self.is_scripted || self.background_mode);
        }
        if let Some(kind) = new_scenario_kind {
            self.scenario_cfg.kind = kind;
            let win = self.window.clone();
            self.reset_session(win.as_deref());
        } else if want_restart {
            let win = self.window.clone();
            self.reset_session(win.as_deref());
        } else if want_resume {
            self.paused = false;
            self.last_frame_start = Some(Instant::now());
            if let Some(w) = &self.window {
                self.sync_cursor(w);
            }
        }

        if want_quit {
            self.write_telemetry_if_needed();
            self.exited = true;
            event_loop.exit();
            return;
        }

        match render_result {
            Ok(timings) => {
                self.occluded_scripted_frames = 0;
                if !self.is_scripted && self.render_options.fps_limit > 0 {
                    let target_dur =
                        Duration::from_secs_f64(1.0 / self.render_options.fps_limit as f64);
                    let elapsed = frame_start.elapsed();
                    if elapsed < target_dur {
                        std::thread::sleep(target_dur - elapsed);
                    }
                }
                let frame_end = Instant::now();
                let frame_ns = match self.last_frame_end.replace(frame_end) {
                    Some(prev_end) => frame_end.duration_since(prev_end).as_nanos() as u64,
                    None => frame_end.duration_since(frame_start).as_nanos() as u64,
                };
                self.telemetry
                    .record_frame(frame_ns, timings.encode_submit_ns);

                if self.is_scripted
                    && self.engine.is_finished()
                    && self.telemetry.frame_sample_count() >= 1
                {
                    self.write_telemetry_if_needed();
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
            let mut attrs = Window::default_attributes()
                .with_title("aimtrainer")
                .with_position(PhysicalPosition::new(plan.x, plan.y))
                .with_inner_size(PhysicalSize::new(plan.width, plan.height))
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
            Window::default_attributes()
                .with_title("aimtrainer")
                .with_inner_size(LogicalSize::new(
                    self.cfg.window_width,
                    self.cfg.window_height,
                ))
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
                monitor::apply_background_window_styles_and_pos(hwnd, plan, show_window)
                    .and_then(|()| {
                        monitor::verify_window_placement(
                            hwnd,
                            plan,
                            self.background_mode,
                            &self.monitors_snapshot,
                        )
                    })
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
            && self.is_active_play()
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
                self.write_telemetry_if_needed();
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
                self.focused = !self.background_mode && focused;
                if !self.focused {
                    self.left_mouse_held = false;
                }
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
                    && !self.engine.is_finished()
                {
                    self.paused = !self.paused;
                    self.left_mouse_held = false;
                    self.sync_cursor(&window);
                    return;
                }
                if (self.paused || (!self.is_scripted && self.engine.is_finished()))
                    && let Some(renderer) = &mut self.renderer
                {
                    let _ = renderer.handle_window_event(&event);
                }
            }
            WindowEvent::MouseInput { button, state, .. } => {
                if self.paused || (!self.is_scripted && self.engine.is_finished()) {
                    if let Some(renderer) = &mut self.renderer {
                        let _ = renderer.handle_window_event(&event);
                    }
                } else if !self.is_scripted && self.is_active_play() {
                    self.on_mouse_input(button, state);
                }
            }
            WindowEvent::RedrawRequested => {
                self.handle_redraw(event_loop);
            }
            _ => {
                if (self.paused || (!self.is_scripted && self.engine.is_finished()))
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
    }
}
