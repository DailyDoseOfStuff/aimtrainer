use crate::config::{AppConfig, present_mode_str};
use crate::scripted::ScriptedDriver;
use aim_core::camera::{Camera, MAX_PITCH_RAD};
use aim_core::hit::Collider;
use aim_core::scenario::{ScenarioConfig, ScenarioEngine, ScenarioKind, ShotOutcome, SessionStats};
use aim_core::sensitivity::{GameId, SensitivityConfig};
use aim_core::telemetry::{LatencySummary, TELEMETRY_CAPACITY, TelemetryRing};
use aim_render::arena::MAX_TARGET_INSTANCES;
use aim_render::{
    CrosshairStyle, FrameEffects, HitEffectEvent, RenderError, RenderSnapshot, Renderer,
    TargetRenderInstance, VramStats,
};
use glam::{DVec3, Vec3};
use serde::Serialize;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;
use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, NamedKey};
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
}

pub(crate) fn build_miss_hit_effect(camera: &Camera) -> HitEffectEvent {
    let cam_pos = camera.position.as_vec3();
    let fwd = camera.forward().as_vec3().normalize();
    let right = camera.right().as_vec3().normalize();
    let muzzle = cam_pos + right * 0.06 + Vec3::new(0.0, -0.12, 0.0);
    let aim_point = cam_pos + fwd * 14.0;
    let delta = aim_point - muzzle;
    let tracer_len = delta.length().max(0.1);
    let dir = delta / tracer_len;
    HitEffectEvent::miss(muzzle, dir, tracer_len, [1.0, 0.45, 0.25, 0.9])
}

fn default_camera_pos() -> DVec3 {
    DVec3::new(0.0, 1.6, 0.0)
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
    crosshair: CrosshairStyle,
    hitmarker_alpha: f32,
    left_mouse_held: bool,
    paused: bool,
    focused: bool,
    was_finished: bool,
    is_scripted: bool,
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
        let camera = Camera::from_sensitivity_config(default_camera_pos(), &sens_cfg);
        let engine = ScenarioEngine::new(scenario_cfg);
        let is_scripted = cfg.scripted_run;
        let scripted = ScriptedDriver::new(cfg.scripted_profile);
        let selected_game_idx = GameId::ALL_PRESETS
            .iter()
            .position(|g| g.cli_name() == sens_cfg.game.cli_name())
            .unwrap_or(0);

        Self {
            surface_size: (cfg.window_width, cfg.window_height),
            r6_multiplier: cfg.r6_multiplier,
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
            crosshair: CrosshairStyle::default(),
            hitmarker_alpha: 0.0,
            left_mouse_held: false,
            paused: false,
            focused: true,
            was_finished: false,
            is_scripted,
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
        let should_grab = !self.is_scripted && self.focused && !self.paused && !self.engine.is_finished();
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
        self.camera
            .apply_raw_mouse_delta(dx, dy, self.sens_cfg.app_sensitivity());
        let proc_ns = t0.elapsed().as_nanos() as u64;
        self.telemetry.record_input_proc(proc_ns);
    }

    fn on_mouse_input(&mut self, button: MouseButton, state: ElementState) {
        if button != MouseButton::Left {
            return;
        }
        match state {
            ElementState::Pressed => {
                self.left_mouse_held = true;
                if self.engine.config().kind != ScenarioKind::Tracking {
                    // Snapshot up to 8 target centers on stack so we can compute exact radial normal
                    // after handle_shot respawns the hit target.
                    let mut center_snap = [(0_u64, DVec3::ZERO); 8];
                    let snap_len = self.engine.targets().len().min(8);
                    for (slot, t) in center_snap[..snap_len]
                        .iter_mut()
                        .zip(self.engine.targets().iter())
                    {
                        if let Collider::Sphere { center, .. } = t.collider {
                            *slot = (t.id, center);
                        }
                    }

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
                            let impact_pos = (ray.origin + ray.dir * distance).as_vec3();
                            let radial_normal = center_snap[..snap_len]
                                .iter()
                                .find(|(id, _)| *id == target_id)
                                .map(|(_, c)| (impact_pos - c.as_vec3()).normalize_or_zero())
                                .filter(|n| n.length_squared() > 1e-6)
                                .unwrap_or_else(|| (-ray.dir).as_vec3().normalize());
                            if let Some(renderer) = &mut self.renderer {
                                renderer.emit_hit_effect(HitEffectEvent::hit(
                                    impact_pos,
                                    radial_normal,
                                    [1.0, 0.85, 0.25, 1.0],
                                ));
                            }
                        }
                        ShotOutcome::Miss => {
                            if let Some(renderer) = &mut self.renderer {
                                renderer.emit_hit_effect(build_miss_hit_effect(&self.camera));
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
        self.camera = Camera::from_sensitivity_config(default_camera_pos(), &self.sens_cfg);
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
        let renderer = self.renderer.as_ref()?;
        let summary = self
            .telemetry
            .summarize_into(&mut self.telemetry_scratch);
        let info = renderer.adapter_info();
        let vram_stats = renderer.vram_stats();
        let mem_stats = renderer.process_memory_stats();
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
            let step = self
                .scripted
                .step(dt_secs, &self.camera, &self.sens_cfg, &self.engine);
            self.on_mouse_motion(step.dx, step.dy);
            if let Some(btn_state) = step.mouse_button {
                self.on_mouse_input(MouseButton::Left, btn_state);
            }
        }

        if !self.paused && !self.engine.is_finished() {
            self.engine.tick(dt_secs);
            if self.engine.config().kind == ScenarioKind::Tracking {
                self.engine.handle_tracking_sample(
                    &self.camera.ray(),
                    dt_secs,
                    self.left_mouse_held,
                );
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
            self.hud_summary = self
                .telemetry
                .summarize_into(&mut self.telemetry_scratch);
            if let Some(renderer) = &self.renderer {
                self.hud_vram_stats = renderer.vram_stats();
                self.hud_mem_stats = renderer.process_memory_stats();
            }
        }
        self.hud_refresh_counter = self.hud_refresh_counter.wrapping_add(1);

        self.target_instances.clear();
        for target in self.engine.targets() {
            if let Some(inst) = TargetRenderInstance::from_target_state(target) {
                self.target_instances.push(inst);
            }
        }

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

        let mut want_resume = false;
        let mut want_restart = false;
        let mut want_quit = false;
        let mut sens_changed = false;
        let mut new_scenario_kind: Option<ScenarioKind> = None;

        let stats = *self.engine.stats();
        let finished = self.engine.is_finished();
        let paused = self.paused;
        let is_scripted = self.is_scripted;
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

        let render_result = {
            let renderer = self.renderer.as_mut().expect("renderer initialized");
            renderer.set_frame_dt(dt_secs as f32);
            renderer.render_with_effects(&snapshot, &FrameEffects::default(), |ctx| {
                if !paused && (is_scripted || !finished) {
                    let remaining = (stats.duration_secs - stats.elapsed_secs).max(0.0);
                    let vram_mb = hud_vram.total_bytes as f64 / (1024.0 * 1024.0);
                    let ram_mb = hud_mem.working_set_bytes as f64 / (1024.0 * 1024.0);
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
                                            "{}  |  sens {:.3}  (x{:.3})  |  {:.0} DPI  |  {:.2} cm/360",
                                            sens_cfg.game.display_name(),
                                            sens_cfg.in_game_sens,
                                            sens_cfg.conversion_factor(),
                                            sens_cfg.dpi,
                                            sens_cfg.cm_per_360(),
                                        ))
                                        .color(egui::Color32::from_rgb(210, 225, 245))
                                        .size(13.0),
                                    );
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "{}  |  {}  |  {:.0} FPS ({:.2} ms)  |  VRAM {:.1} MB  |  RAM {:.1} MB",
                                            scenario_cfg.kind,
                                            present_label,
                                            hud_summary.fps,
                                            hud_summary.mean_frame_ms,
                                            vram_mb,
                                            ram_mb,
                                        ))
                                        .color(egui::Color32::from_rgb(160, 205, 185))
                                        .size(12.5),
                                    );
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "Score {}  |  Acc {:.1}%  |  {}/{} hits  |  Streak {}  |  Time {:.1}s",
                                            stats.score,
                                            stats.accuracy_pct,
                                            stats.hits,
                                            stats.shots,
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
                            });
                            ui.separator();

                            egui::Grid::new("settings_grid")
                                .num_columns(2)
                                .spacing([14.0, 6.0])
                                .show(ui, |ui| {
                                    ui.label("Game Preset");
                                    let current_name =
                                        GameId::ALL_PRESETS[*selected_game_idx].display_name();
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
                                                        GameId::RainbowSixSiege { .. } => {
                                                            GameId::RainbowSixSiege {
                                                                multiplier: *r6_mult,
                                                            }
                                                        }
                                                        other => *other,
                                                    };
                                                    sens_changed = true;
                                                }
                                            }
                                        });
                                    ui.end_row();

                                    ui.label("In-Game Sens");
                                    if ui
                                        .add(
                                            egui::DragValue::new(&mut sens_cfg.in_game_sens)
                                                .range(0.001..=100.0)
                                                .speed(0.01),
                                        )
                                        .changed()
                                    {
                                        sens_changed = true;
                                    }
                                    ui.end_row();

                                    if matches!(sens_cfg.game, GameId::RainbowSixSiege { .. }) {
                                        ui.label("R6S Multiplier");
                                        if ui
                                            .add(
                                                egui::DragValue::new(r6_mult)
                                                    .range(0.0001..=1.0)
                                                    .speed(0.0001),
                                            )
                                            .changed()
                                        {
                                            sens_cfg.game =
                                                GameId::RainbowSixSiege { multiplier: *r6_mult };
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

                                    ui.label("FOV (16:9 Horiz deg)");
                                    if ui
                                        .add(
                                            egui::DragValue::new(&mut sens_cfg.fov_deg)
                                                .range(40.0..=150.0)
                                                .speed(0.5),
                                        )
                                        .changed()
                                    {
                                        sens_changed = true;
                                    }
                                    ui.end_row();

                                    ui.label("Invert Y");
                                    if ui.checkbox(&mut sens_cfg.invert_y, "").changed() {
                                        sens_changed = true;
                                    }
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

                                    ui.label("Duration (s)");
                                    ui.add(
                                        egui::DragValue::new(&mut scenario_cfg.duration_secs)
                                            .range(1.0..=300.0)
                                            .speed(0.5),
                                    );
                                    ui.end_row();

                                    ui.label("Present Mode");
                                    ui.label(present_label);
                                    ui.end_row();
                                });

                            ui.separator();
                            ui.label(format!(
                                "Conversion Factor: {:.6}  |  App Sens: {:.4}  |  {:.2} cm/360°",
                                sens_cfg.conversion_factor(),
                                sens_cfg.app_sensitivity(),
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
                        .show(ctx, |ui| {
                            ui.heading(format!(
                                "{} — {} | {:.2} cm/360°",
                                scenario_cfg.kind,
                                sens_cfg.game.display_name(),
                                sens_cfg.cm_per_360()
                            ));
                            ui.separator();
                            ui.label(format!("Score: {}", stats.score));
                            ui.label(format!(
                                "Accuracy: {:.2}% ({} hits / {} misses / {} shots)",
                                stats.accuracy_pct, stats.hits, stats.misses, stats.shots
                            ));
                            ui.label(format!(
                                "Best Streak: {}  |  Mean TTK: {:.1} ms",
                                stats.best_streak, stats.mean_ttk_ms
                            ));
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
            self.camera.fov_y_rad = aim_core::camera::horizontal_fov_deg_to_vertical_rad(
                self.sens_cfg.fov_deg,
                aim_core::camera::REFERENCE_ASPECT_16_9,
            );
            self.camera.invert_y = self.sens_cfg.invert_y;
            self.camera.pitch_rad = self.camera.pitch_rad.clamp(-MAX_PITCH_RAD, MAX_PITCH_RAD);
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
                let frame_end = Instant::now();
                let frame_ns = match self.last_frame_end.replace(frame_end) {
                    Some(prev_end) => frame_end.duration_since(prev_end).as_nanos() as u64,
                    None => frame_end.duration_since(frame_start).as_nanos() as u64,
                };
                self.telemetry.record_frame(frame_ns, timings.encode_submit_ns);

                if self.is_scripted
                    && self.engine.is_finished()
                    && self.telemetry.frame_sample_count() >= 1
                {
                    self.write_telemetry_if_needed();
                    self.exited = true;
                    event_loop.exit();
                }
            }
            Err(RenderError::SurfaceOutdated | RenderError::SurfaceOccluded | RenderError::SurfaceTimeout) => {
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

        let attrs = Window::default_attributes()
            .with_title("aimtrainer")
            .with_inner_size(LogicalSize::new(
                self.cfg.window_width,
                self.cfg.window_height,
            ));

        let window = match event_loop.create_window(attrs) {
            Ok(w) => Arc::new(w),
            Err(err) => {
                self.fatal_error = Some(format!("failed to create window: {err}"));
                self.exited = true;
                event_loop.exit();
                return;
            }
        };

        let size = window.inner_size();
        self.surface_size = (size.width.max(1), size.height.max(1));

        match Renderer::new(Arc::clone(&window), self.cfg.renderer) {
            Ok(renderer) => {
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

        self.focused = window.has_focus();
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
                self.focused = focused;
                if !focused {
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
        };
        let json = serde_json::to_string_pretty(&report).unwrap();
        assert!(!json.contains("null"), "unexpected null in report: {json}");
        assert!(!json.contains("NaN"), "unexpected NaN in report: {json}");
    }
}
