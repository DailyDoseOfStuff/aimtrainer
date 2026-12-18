pub mod crosshair;
pub mod drills;
pub mod hub;
pub mod hud;
pub mod modals;
pub mod programs;
pub mod progress;
pub mod sens_finder;
pub mod settings;

use crate::audio::AudioConfig;
use crate::config::{AppConfig, GameProfileEntry, HudMode, UiScaleSetting};
use crate::theme;
use aim_core::benchmarks::{AIMLABS_S2_TASKS, VoltaicDifficulty, voltaic_s5_scenarios};
use aim_core::scenario::{
    PlayerBoundsMode, ScenarioCategory, ScenarioConfig, ScenarioKind, ScorecardMetrics,
    SessionStats, TargetSizeTier,
};
use std::collections::BTreeMap;
use aim_core::scenario_history::ScenarioHistory;
use aim_core::sens_finder::{SensFinderConfig, SensFinderSession};
use aim_core::sensitivity::{GameId, R6S_DEFAULT_MULTIPLIER, SensitivityConfig};
use aim_core::telemetry::LatencySummary;
use aim_render::{
    ArenaTargetCosmetics, CrosshairBuilderConfig, LowLatencyRenderOptions, VramStats,
};
use std::time::Instant;

pub const MAX_RECENT_SESSIONS: usize = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Breakpoint {
    Compact,
    Medium,
    Wide,
}

impl Breakpoint {
    pub fn from_width(width: f32) -> Self {
        if width < 720.0 {
            Self::Compact
        } else if width < 1100.0 {
            Self::Medium
        } else {
            Self::Wide
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NavTab {
    #[default]
    Play,
    Progress,
    SensFinder,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ProgramFilter {
    #[default]
    All,
    Flick,
    Track,
    Switch,
}

impl ProgramFilter {
    pub const ALL: [Self; 4] = [Self::All, Self::Flick, Self::Track, Self::Switch];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Flick => "Click",
            Self::Track => "Track",
            Self::Switch => "Switch",
        }
    }

    pub fn matches(self, cat: ScenarioCategory) -> bool {
        match self {
            Self::All => true,
            Self::Flick => cat == ScenarioCategory::Flick,
            Self::Track => cat == ScenarioCategory::Track,
            Self::Switch => cat == ScenarioCategory::Switch,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RecentSessionEntry {
    pub kind: ScenarioKind,
    pub score: i64,
    pub accuracy_pct: f64,
    pub time_per_kill_ms: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AppPhase {
    MainMenu,
    Settings {
        from_pause: bool,
    },
    Countdown {
        remaining_secs: f64,
        total_secs: f64,
        last_beep_sec: Option<u32>,
    },
    Playing,
    Paused,
    RoundComplete,
    PlaylistComplete,
    SensFinderSetup,
    SensFinderRoundReview,
    SensFinderPhase1Prompt,
    SensFinderSummary,
}

#[derive(Debug, Clone)]
pub struct ModeRunRecord {
    pub kind: ScenarioKind,
    pub stats: SessionStats,
    pub scorecard: ScorecardMetrics,
    pub mean_fps: f64,
    pub cm_per_360: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiAction {
    StartPlaylist,
    OpenSettings {
        from_pause: bool,
    },
    OpenSensSettings,
    BackFromSettings,
    ResetDefaults,
    Resume,
    RestartRound,
    NextPlaylistMode,
    ReplayPlaylistMode,
    BackToMainMenu,
    OpenSensFinderSetup,
    StartSensFinder,
    NextSensFinderTrial,
    ContinueSensFinderPhase2,
    FinishSensFinderPhase1AndApply,
    ApplyRecommendedSens,
    TestRecommendedSens,
    ExportStatsCsv,
    StartDrill(aim_core::drills::DrillKind),
    /// Runs one tag's drills back to back.
    StartDrillPlaylist(aim_core::drills::DrillTag),
    NextPlaylistDrill,
    Quit,
}

#[derive(Debug, Default)]
pub struct UiFrameResult {
    pub action: Option<UiAction>,
    pub sens_changed: bool,
    pub rand_changed: bool,
    pub render_opts_changed: bool,
    pub audio_changed: bool,
    pub cosmetics_changed: bool,
    pub crosshair_changed: bool,
    pub prefs_changed: bool,
}

impl UiFrameResult {
    pub fn any_pref_changed(&self) -> bool {
        self.sens_changed
            || self.rand_changed
            || self.render_opts_changed
            || self.audio_changed
            || self.cosmetics_changed
            || self.crosshair_changed
            || self.prefs_changed
    }
}

pub struct UiState {
    pub phase: AppPhase,
    pub pre_pause_phase: Option<AppPhase>,
    pub nav_tab: NavTab,
    pub program_filter: ProgramFilter,
    pub program_search: String,
    /// Map whose details panel is open on the Play page.
    pub inspected_scenario: Option<ScenarioKind>,
    /// Currently selected item in the revamped left sidebar (Map or Drill).
    pub selected_card: programs::PlayCard,
    /// When true, the left sidebar shows all maps/drills across both Precision and Movement.
    pub sidebar_show_all: bool,
    pub scenario_size_tiers: std::collections::HashMap<ScenarioKind, TargetSizeTier>,
    /// Per-scenario saved customization options keyed by `ScenarioKind::as_str()`.
    pub mode_options: std::collections::BTreeMap<String, crate::config::ModeOptions>,
    pub countdown_secs: f64,
    pub selected_modes: Vec<ScenarioKind>,
    pub playlist_index: usize,
    pub playlist_results: Vec<ModeRunRecord>,
    pub recent_sessions: Vec<RecentSessionEntry>,
    pub finder_cfg: SensFinderConfig,
    pub finder_session: Option<SensFinderSession>,
    pub finder_applied: bool,
    pub saved_normal_duration_secs: Option<f64>,
    pub export_status: Option<String>,
    pub saved_toast_until: Option<Instant>,
    pub preview_bg: crosshair::PreviewBg,
    pub preview_zoom: u8,
    pub crosshair_code_status: Option<String>,
    pub paste_code_open: bool,
    pub paste_code_buf: String,
    pub drill: drills::DrillUi,
    /// Best score and recent runs per map; read and written only when `drill.prefs_dir` is set.
    pub scenario_history: ScenarioHistory,
    /// Map's best score before the last finished run (`None` on its first run); the results
    /// card shows the difference from it.
    pub best_before_run: Option<i64>,
    pub settings_section: settings::SettingsSection,
    /// Recoil profile picked in Settings; the app applies it after the UI pass.
    pub weapon: aim_core::weapon::WeaponKind,
}

impl UiState {
    pub fn new(default_kind: ScenarioKind, is_scripted: bool) -> Self {
        Self {
            phase: if is_scripted {
                AppPhase::Playing
            } else {
                AppPhase::MainMenu
            },
            pre_pause_phase: None,
            nav_tab: NavTab::Play,
            program_filter: ProgramFilter::All,
            program_search: String::new(),
            inspected_scenario: Some(default_kind),
            selected_card: programs::PlayCard::Map(default_kind),
            sidebar_show_all: true,
            scenario_size_tiers: std::collections::HashMap::new(),
            mode_options: std::collections::BTreeMap::new(),
            countdown_secs: if is_scripted { 0.0 } else { 3.0 },
            selected_modes: vec![default_kind],
            playlist_index: 0,
            playlist_results: Vec::new(),
            recent_sessions: Vec::new(),
            finder_cfg: SensFinderConfig::default(),
            finder_session: None,
            finder_applied: false,
            saved_normal_duration_secs: None,
            export_status: None,
            saved_toast_until: None,
            preview_bg: crosshair::PreviewBg::Arena,
            preview_zoom: 1,
            crosshair_code_status: None,
            paste_code_open: false,
            paste_code_buf: String::new(),
            drill: drills::DrillUi::load(None),
            scenario_history: ScenarioHistory::default(),
            best_before_run: None,
            settings_section: settings::SettingsSection::default(),
            weapon: aim_core::weapon::WeaponKind::Classic,
        }
    }

    pub fn is_ui_interactive(&self, is_scripted: bool) -> bool {
        !is_scripted && !matches!(self.phase, AppPhase::Playing | AppPhase::Countdown { .. })
    }

    pub fn allows_cursor_lock(&self, is_scripted: bool, focused: bool, finished: bool) -> bool {
        !is_scripted
            && focused
            && !finished
            && matches!(self.phase, AppPhase::Playing | AppPhase::Countdown { .. })
    }

    pub fn toggle_mode(&mut self, kind: ScenarioKind) {
        if let Some(pos) = self.selected_modes.iter().position(|&k| k == kind) {
            self.selected_modes.remove(pos);
        } else {
            self.selected_modes.push(kind);
        }
    }

    pub fn move_mode(&mut self, idx: usize, delta: isize) {
        let len = self.selected_modes.len();
        if idx >= len {
            return;
        }
        let target = idx as isize + delta;
        if target >= 0 && (target as usize) < len {
            self.selected_modes.swap(idx, target as usize);
        }
    }

    pub fn set_mode_pack(&mut self, pack: &[ScenarioKind]) {
        self.selected_modes.clear();
        for &kind in pack {
            if !self.selected_modes.contains(&kind) {
                self.selected_modes.push(kind);
            }
        }
    }

    pub fn current_playlist_mode(&self) -> Option<ScenarioKind> {
        self.selected_modes.get(self.playlist_index).copied()
    }

    pub fn mode_options_for(&self, kind: ScenarioKind) -> crate::config::ModeOptions {
        self.mode_options
            .get(kind.as_str())
            .cloned()
            .unwrap_or_default()
    }

    pub fn mode_options_mut(&mut self, kind: ScenarioKind) -> &mut crate::config::ModeOptions {
        self.mode_options
            .entry(kind.as_str().to_string())
            .or_default()
    }

    pub fn reset_mode_options(&mut self, kind: ScenarioKind) {
        self.mode_options.remove(kind.as_str());
        self.scenario_size_tiers.remove(&kind);
    }

    pub fn apply_mode_options(&self, kind: ScenarioKind, cfg: &mut ScenarioConfig) {
        let opts = self.mode_options_for(kind);
        let tier = if opts.size_tier != TargetSizeTier::Default {
            opts.size_tier
        } else {
            self.size_tier_for(kind)
        };
        cfg.size_tier = if kind.supports_size_tier() {
            tier
        } else {
            TargetSizeTier::Default
        };
        if (opts.target_size_scale - 1.0).abs() > 1e-6 {
            cfg.target_size_scale = opts.target_size_scale;
        }
        cfg.distance_override_m = opts.distance_override_m;
        if (opts.strafe_speed_scale - 1.0).abs() > 1e-6 {
            cfg.strafe_speed_scale = opts.strafe_speed_scale;
        }
        if let Some(secs) = opts.duration_secs {
            cfg.duration_secs = secs.clamp(5.0, 300.0);
        }
        if opts.target_count_override.is_some() {
            cfg.target_count_override = opts.target_count_override;
        }
        if opts.varied_target_sizes {
            cfg.varied_target_sizes = true;
        }
        if opts.allow_free_movement {
            cfg.allow_free_movement = true;
        }
    }

    pub fn size_tier_for(&self, kind: ScenarioKind) -> TargetSizeTier {
        if !kind.supports_size_tier() {
            return TargetSizeTier::Default;
        }
        if let Some(opts) = self.mode_options.get(kind.as_str())
            && opts.size_tier != TargetSizeTier::Default
        {
            return opts.size_tier;
        }
        self.scenario_size_tiers
            .get(&kind)
            .copied()
            .unwrap_or(TargetSizeTier::Default)
    }

    pub fn set_size_tier_for(&mut self, kind: ScenarioKind, tier: TargetSizeTier) {
        if !kind.supports_size_tier() || tier == TargetSizeTier::Default {
            self.scenario_size_tiers.remove(&kind);
            if let Some(opts) = self.mode_options.get_mut(kind.as_str()) {
                opts.size_tier = TargetSizeTier::Default;
            }
        } else {
            self.scenario_size_tiers.insert(kind, tier);
            self.mode_options_mut(kind).size_tier = tier;
        }
    }

    pub fn push_recent_session(&mut self, entry: RecentSessionEntry) {
        self.recent_sessions.insert(0, entry);
        self.recent_sessions.truncate(MAX_RECENT_SESSIONS);
    }

    pub fn best_for_scenario(&self, kind: ScenarioKind) -> Option<(f64, i64)> {
        self.scenario_history
            .record_of(kind)
            .map(|r| (r.best_accuracy, r.best_score))
    }

    pub fn playlist_totals(&self) -> (i64, u64, u64, f64) {
        let mut total_score = 0_i64;
        let mut total_hits = 0_u64;
        let mut total_shots = 0_u64;
        for rec in &self.playlist_results {
            total_score += rec.stats.score;
            total_hits += rec.stats.hits;
            total_shots += rec.stats.shots;
        }
        let acc = if total_shots > 0 {
            (total_hits as f64 / total_shots as f64) * 100.0
        } else {
            0.0
        };
        (total_score, total_hits, total_shots, acc)
    }

    pub fn begin_countdown_or_play(&mut self) -> bool {
        let secs = if self.countdown_secs.is_finite() {
            self.countdown_secs.clamp(0.0, 10.0)
        } else {
            0.0
        };
        if secs > 0.05 {
            self.phase = AppPhase::Countdown {
                remaining_secs: secs,
                total_secs: secs,
                last_beep_sec: None,
            };
            false
        } else {
            self.phase = AppPhase::Playing;
            true
        }
    }
}

pub struct UiDrawContext<'a> {
    pub ui_state: &'a mut UiState,
    pub sens_cfg: &'a mut SensitivityConfig,
    pub r6_mult: &'a mut f64,
    pub selected_game_idx: &'a mut usize,
    pub game_profiles: &'a mut BTreeMap<String, GameProfileEntry>,
    pub show_boundary_walls: &'a mut bool,
    pub scenario_cfg: &'a mut ScenarioConfig,
    pub crosshair_builder: &'a mut CrosshairBuilderConfig,
    pub cosmetics: &'a mut ArenaTargetCosmetics,
    pub render_options: &'a mut LowLatencyRenderOptions,
    pub audio_cfg: &'a mut AudioConfig,
    pub ui_scale: &'a mut UiScaleSetting,
    pub hud_mode: &'a mut HudMode,
    pub stats: SessionStats,
    pub scorecard: ScorecardMetrics,
    pub hud_summary: LatencySummary,
    pub hud_vram: VramStats,
    pub hud_mem: aim_render::ProcessMemoryStats,
    pub present_label: &'a str,
    pub ads_active: bool,
    pub rand_mult: f64,
    pub left_mouse_held: bool,
}

pub fn draw_ui(ctx: &egui::Context, d: &mut UiDrawContext<'_>) -> UiFrameResult {
    let mut res = UiFrameResult::default();
    let base_h = ctx.content_rect().height() * ctx.zoom_factor();
    let desired_zoom = d.ui_scale.resolved_zoom(base_h);
    if (ctx.zoom_factor() - desired_zoom).abs() > 0.005 {
        ctx.set_zoom_factor(desired_zoom);
    }

    if !matches!(
        d.ui_state.phase,
        AppPhase::Playing | AppPhase::Countdown { .. }
    ) {
        theme::apply_calibre_visuals(ctx);
    }

    let vp = ctx.content_rect();
    let bp = Breakpoint::from_width(vp.width());

    match d.ui_state.phase {
        AppPhase::MainMenu
        | AppPhase::Settings { .. }
        | AppPhase::SensFinderSetup
        | AppPhase::SensFinderRoundReview
        | AppPhase::SensFinderPhase1Prompt
        | AppPhase::SensFinderSummary => {
            let margin_x: i8 = if bp == Breakpoint::Compact {
                theme::SP_M as i8
            } else {
                theme::SP_XL as i8
            };
            let margin_y: i8 = if vp.height() < 640.0 {
                theme::SP_M as i8
            } else {
                theme::SP_L as i8
            };
            ctx.root_ui(|ui| {
                draw_top_command_bar(ui, d, &mut res, bp);
                egui::CentralPanel::default()
                    .frame(
                        egui::Frame::new()
                            .fill(theme::SURFACE)
                            .inner_margin(egui::Margin::symmetric(margin_x, margin_y)),
                    )
                    .show(ui, |ui| {
                        let avail = ui.available_size();
                        let is_split_page = matches!(d.ui_state.phase, AppPhase::MainMenu)
                            && d.ui_state.nav_tab == NavTab::Play
                            && bp != Breakpoint::Compact;
                        if is_split_page {
                            let max_w = avail.x.min(1560.0);
                            ui.vertical_centered(|ui| {
                                ui.allocate_ui_with_layout(
                                    egui::vec2(max_w, avail.y),
                                    egui::Layout::top_down(egui::Align::Min),
                                    |ui| programs::draw_programs_page(ui, d, &mut res, avail.y, bp),
                                );
                            });
                        } else {
                            egui::ScrollArea::vertical()
                                .id_salt("calibre_workspace_scroll")
                                .auto_shrink([false, false])
                                .show(ui, |ui| {
                                    let max_w = ui.available_width().min(1560.0);
                                    ui.vertical_centered(|ui| {
                                        ui.allocate_ui_with_layout(
                                            egui::vec2(max_w, 0.0),
                                            egui::Layout::top_down(egui::Align::Min),
                                            |ui| match d.ui_state.phase {
                                                AppPhase::MainMenu => match d.ui_state.nav_tab {
                                                    NavTab::Play => programs::draw_programs_page(
                                                        ui, d, &mut res, avail.y, bp,
                                                    ),
                                                    NavTab::Progress => {
                                                        progress::draw_progress_page(ui, d)
                                                    }
                                                    NavTab::SensFinder => {
                                                        sens_finder::draw_sens_finder_setup(
                                                            ui, d, &mut res,
                                                        )
                                                    }
                                                    NavTab::Settings => {
                                                        settings::draw_settings_content(
                                                            ui, d, false, &mut res, bp,
                                                        )
                                                    }
                                                },
                                                AppPhase::Settings { from_pause } => {
                                                    settings::draw_settings_content(
                                                        ui, d, from_pause, &mut res, bp,
                                                    );
                                                }
                                                AppPhase::SensFinderSetup => {
                                                    sens_finder::draw_sens_finder_setup(
                                                        ui, d, &mut res,
                                                    );
                                                }
                                                AppPhase::SensFinderRoundReview => {
                                                    sens_finder::draw_sens_finder_round_review(
                                                        ui, d, &mut res, bp,
                                                    );
                                                }
                                                AppPhase::SensFinderPhase1Prompt => {
                                                    sens_finder::draw_sens_finder_phase1_prompt(
                                                        ui, d, &mut res, bp,
                                                    );
                                                }
                                                AppPhase::SensFinderSummary => {
                                                    sens_finder::draw_sens_finder_summary(
                                                        ui, d, &mut res, bp,
                                                    );
                                                }
                                                _ => {}
                                            },
                                        );
                                    });
                                });
                        }
                    });
            });
        }
        AppPhase::Countdown { remaining_secs, .. } => {
            hud::draw_active_hud(ctx, d, Some(remaining_secs), bp);
            modals::draw_countdown_overlay(ctx, d, remaining_secs);
        }
        AppPhase::Playing => {
            hud::draw_active_hud(ctx, d, None, bp);
        }
        AppPhase::Paused => modals::draw_pause_menu(ctx, d, &mut res),
        AppPhase::RoundComplete => modals::draw_round_complete(ctx, d, &mut res),
        AppPhase::PlaylistComplete => modals::draw_playlist_complete(ctx, d, &mut res, bp),
    }
    res
}

fn draw_top_command_bar(
    ui: &mut egui::Ui,
    d: &mut UiDrawContext<'_>,
    res: &mut UiFrameResult,
    bp: Breakpoint,
) {
    let compact_bar = bp == Breakpoint::Compact;
    egui::Panel::top("calibre_top_bar")
        .frame(
            egui::Frame::new()
                .fill(theme::SURFACE_CONTAINER_LOWEST)
                .stroke(egui::Stroke::new(1.0, theme::OUTLINE_VARIANT))
                .inner_margin(egui::Margin::symmetric(
                    if compact_bar {
                        theme::SP_M as i8
                    } else {
                        theme::SP_L as i8
                    },
                    10,
                )),
        )
        .show(ui, |ui| {
            let draw_nav =
                |ui: &mut egui::Ui, d: &mut UiDrawContext<'_>, res: &mut UiFrameResult| {
                    let (icon_rect, _) =
                        ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::hover());
                    let p = ui.painter_at(icon_rect);
                    p.rect_filled(icon_rect, 6.0, theme::PRIMARY);
                    let c = icon_rect.center();
                    p.circle_stroke(c, 7.5, egui::Stroke::new(1.8, theme::ON_PRIMARY));
                    p.circle_filled(c, 2.0, theme::ON_PRIMARY);
                    ui.add_space(theme::SP_XS);
                    ui.label(theme::headline_sm("CALIBRE"));
                    ui.add_space(theme::SP_S);

                    let can_switch_tabs = matches!(
                        d.ui_state.phase,
                        AppPhase::MainMenu
                            | AppPhase::SensFinderSetup
                            | AppPhase::Settings { from_pause: false }
                    );
                    egui::Frame::new()
                        .fill(theme::SURFACE_CONTAINER_LOW)
                        .stroke(egui::Stroke::new(1.0, theme::OUTLINE_VARIANT))
                        .corner_radius(10.0)
                        .inner_margin(egui::Margin::symmetric(4, 3))
                        .show(ui, |ui| {
                            ui.horizontal_wrapped(|ui| {
                                let tabs = [
                                    (NavTab::Play, "Play", "Pick a map or drill and play it"),
                                    (
                                        NavTab::SensFinder,
                                        "Sens Finder",
                                        "Find your sensitivity for a game",
                                    ),
                                    (
                                        NavTab::Progress,
                                        "Progress",
                                        "Recent runs and best score per map",
                                    ),
                                    (
                                        NavTab::Settings,
                                        "Settings",
                                        "Sens, profiles, video, HUD, audio, controls",
                                    ),
                                ];
                                for (tab, label, tip) in tabs {
                                    let on_tab = d.ui_state.nav_tab == tab;
                                    let active = match d.ui_state.phase {
                                        AppPhase::MainMenu => on_tab,
                                        AppPhase::Settings { .. } => tab == NavTab::Settings,
                                        AppPhase::SensFinderSetup
                                        | AppPhase::SensFinderRoundReview
                                        | AppPhase::SensFinderPhase1Prompt
                                        | AppPhase::SensFinderSummary => tab == NavTab::SensFinder,
                                        _ => false,
                                    };
                                    let btn = egui::Button::new(
                                        egui::RichText::new(label).size(14.0).strong().color(
                                            if active {
                                                theme::ON_PRIMARY
                                            } else {
                                                theme::ON_SURFACE_VARIANT
                                            },
                                        ),
                                    )
                                    .fill(if active {
                                        theme::PRIMARY
                                    } else {
                                        egui::Color32::TRANSPARENT
                                    })
                                    .stroke(egui::Stroke::NONE)
                                    .corner_radius(10.0);
                                    if ui
                                        .add_enabled(can_switch_tabs, btn)
                                        .on_hover_text(tip)
                                        .clicked()
                                    {
                                        if tab == NavTab::SensFinder {
                                            // The finder is a flow of phases, not a page; keep the tab we came from.
                                            res.action = Some(UiAction::OpenSensFinderSetup);
                                        } else {
                                            d.ui_state.nav_tab = tab;
                                            d.ui_state.phase = AppPhase::MainMenu;
                                        }
                                    }
                                }
                            });
                        });
                };

            let draw_right_controls =
                |ui: &mut egui::Ui, d: &mut UiDrawContext<'_>, res: &mut UiFrameResult| {
                    if ui
                        .add(
                            egui::Button::new(
                                theme::label_md("Quit").color(theme::ON_SURFACE_VARIANT),
                            )
                            .frame(false),
                        )
                        .on_hover_text("Exit Calibre")
                        .clicked()
                    {
                        res.action = Some(UiAction::Quit);
                    }
                    if !compact_bar {
                        let pill_resp = egui::Frame::new()
                            .fill(theme::SURFACE_CONTAINER_LOW)
                            .stroke(egui::Stroke::new(1.0, theme::OUTLINE_VARIANT))
                            .corner_radius(10.0)
                            .inner_margin(egui::Margin::symmetric(10, 4))
                            .show(ui, |ui| {
                                ui.label(theme::label_md(format!(
                                    "{} · {:.3} @ {:.0} ({:.1} cm/360°)",
                                    d.sens_cfg.game.display_name(),
                                    d.sens_cfg.in_game_sens,
                                    d.sens_cfg.dpi,
                                    d.sens_cfg.cm_per_360(),
                                )));
                            })
                            .response
                            .interact(egui::Sense::click())
                            .on_hover_cursor(egui::CursorIcon::PointingHand)
                            .on_hover_text("Open Sensitivity Settings");
                        if pill_resp.clicked() {
                            res.action = Some(UiAction::OpenSensSettings);
                        }
                    }
                };

            if compact_bar {
                ui.horizontal_wrapped(|ui| {
                    draw_nav(ui, d, res);
                    if ui
                        .add(
                            egui::Button::new(
                                theme::label_md("Quit").color(theme::ON_SURFACE_VARIANT),
                            )
                            .frame(false),
                        )
                        .clicked()
                    {
                        res.action = Some(UiAction::Quit);
                    }
                });
            } else {
                ui.horizontal(|ui| {
                    draw_nav(ui, d, res);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        draw_right_controls(ui, d, res);
                    });
                });
            }
        });
}

pub fn info_pill(ui: &mut egui::Ui, text: &str) {
    egui::Frame::new()
        .fill(theme::SURFACE_CONTAINER_LOW)
        .stroke(egui::Stroke::new(1.0, theme::OUTLINE_VARIANT))
        .corner_radius(10.0)
        .inner_margin(egui::Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.label(theme::label_sm(text));
        });
}

pub fn benchmark_status_label(kind: ScenarioKind) -> Option<String> {
    let voltaic_name = match kind {
        ScenarioKind::Pasu => Some("Pasu"),
        ScenarioKind::Bounce180 => Some("Bounceshot"),
        ScenarioKind::WideWall => Some("ww5t"),
        ScenarioKind::GroundPlaza => Some("Plaza"),
        ScenarioKind::AirAether => Some("Air"),
        ScenarioKind::Controlstrafes => Some("Controlsphere"),
        ScenarioKind::KinTS => Some("KinTS"),
        _ => None,
    };
    if let Some(target) = voltaic_name
        && let Some(entry) = voltaic_s5_scenarios(VoltaicDifficulty::Intermediate)
            .into_iter()
            .find(|s| s.name.eq_ignore_ascii_case(target))
    {
        return Some(format!(
            "Voltaic S5 · {:?} ({})",
            entry.subcategory, entry.name
        ));
    }
    let aimlabs_name = match kind {
        ScenarioKind::Strafetrack => Some("Strafetrack"),
        ScenarioKind::ReflexFlick => Some("Reflexflick"),
        ScenarioKind::Microshot => Some("Microflick"),
        ScenarioKind::Spheretrack => Some("Swirltrack"),
        ScenarioKind::Speedtrack => Some("Dashtrack"),
        ScenarioKind::Switchtrack => Some("Centerswitch"),
        _ => None,
    };
    if let Some(target) = aimlabs_name
        && let Some(task) = AIMLABS_S2_TASKS
            .iter()
            .find(|t| t.name.eq_ignore_ascii_case(target))
    {
        return Some(format!("Aimlabs S2 · {:?} ({})", task.category, task.name));
    }
    None
}

pub fn draw_benchmark_pill(ui: &mut egui::Ui, text: &str) {
    egui::Frame::new()
        .fill(theme::SURFACE_VARIANT)
        .corner_radius(10.0)
        .inner_margin(egui::Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.label(theme::label_sm(text).color(theme::SECONDARY));
        });
}

#[allow(clippy::too_many_arguments)]
pub fn reset_customizations_to_default(
    sens_cfg: &mut SensitivityConfig,
    r6_mult: &mut f64,
    selected_game_idx: &mut usize,
    scenario_cfg: &mut ScenarioConfig,
    crosshair_builder: &mut CrosshairBuilderConfig,
    cosmetics: &mut ArenaTargetCosmetics,
    render_options: &mut LowLatencyRenderOptions,
    audio_cfg: &mut AudioConfig,
    ui_state: &mut UiState,
) {
    let def_app = AppConfig::default();
    *sens_cfg = def_app.sensitivity;
    *r6_mult = R6S_DEFAULT_MULTIPLIER;
    *selected_game_idx = GameId::ALL_PRESETS
        .iter()
        .position(|g| g.cli_name() == sens_cfg.game.cli_name())
        .unwrap_or(0);
    scenario_cfg.duration_secs = ScenarioConfig::default().duration_secs;
    scenario_cfg.size_tier = TargetSizeTier::Default;
    scenario_cfg.varied_target_sizes = false;
    scenario_cfg.distance_override_m = None;
    ui_state.mode_options.clear();
    scenario_cfg.target_size_scale = 1.0;
    scenario_cfg.strafe_speed_scale = 1.0;
    scenario_cfg.allow_free_movement = false;
    scenario_cfg.target_count_override = None;
    scenario_cfg.bounds_mode = PlayerBoundsMode::OpenArena;
    *crosshair_builder = def_app.crosshair;
    *cosmetics = def_app.cosmetics;
    *render_options = def_app.render_options;
    *audio_cfg = def_app.audio;
    ui_state.countdown_secs = 3.0;
    ui_state.weapon = aim_core::weapon::WeaponKind::Classic;
    ui_state.scenario_size_tiers.clear();
}

#[cfg(test)]
mod tests {
    use super::*;
    use aim_core::scenario::{FlickErrorSummary, TrackingMetrics};

    #[test]
    fn startup_starts_in_menu_for_interactive_and_playing_for_scripted() {
        let interactive = UiState::new(ScenarioKind::Gridshot, false);
        assert_eq!(interactive.phase, AppPhase::MainMenu);
        assert!(interactive.is_ui_interactive(false));
        assert!(!interactive.allows_cursor_lock(false, true, false));
        assert_eq!(interactive.countdown_secs, 3.0);

        let scripted = UiState::new(ScenarioKind::Gridshot, true);
        assert_eq!(scripted.phase, AppPhase::Playing);
        assert!(!scripted.is_ui_interactive(true));
        assert!(!scripted.allows_cursor_lock(true, true, false));
        assert_eq!(scripted.countdown_secs, 0.0);
    }

    #[test]
    fn multi_mode_selection_ordering_and_playlist_totals() {
        let mut ui = UiState::new(ScenarioKind::Gridshot, false);
        ui.toggle_mode(ScenarioKind::SmoothPill);
        ui.toggle_mode(ScenarioKind::TargetSwitch);
        assert_eq!(
            ui.selected_modes,
            vec![
                ScenarioKind::Gridshot,
                ScenarioKind::SmoothPill,
                ScenarioKind::TargetSwitch
            ]
        );

        ui.move_mode(2, -1);
        assert_eq!(
            ui.selected_modes,
            vec![
                ScenarioKind::Gridshot,
                ScenarioKind::TargetSwitch,
                ScenarioKind::SmoothPill
            ]
        );

        ui.toggle_mode(ScenarioKind::TargetSwitch);
        assert_eq!(
            ui.selected_modes,
            vec![ScenarioKind::Gridshot, ScenarioKind::SmoothPill]
        );

        ui.playlist_results.push(ModeRunRecord {
            kind: ScenarioKind::Gridshot,
            stats: SessionStats {
                score: 1200,
                hits: 15,
                shots: 20,
                ..SessionStats::default()
            },
            scorecard: ScorecardMetrics::default(),
            mean_fps: 240.0,
            cm_per_360: 46.6,
        });
        ui.playlist_results.push(ModeRunRecord {
            kind: ScenarioKind::SmoothPill,
            stats: SessionStats {
                score: 800,
                hits: 45,
                shots: 60,
                ..SessionStats::default()
            },
            scorecard: ScorecardMetrics::default(),
            mean_fps: 240.0,
            cm_per_360: 46.6,
        });
        let (total_score, hits, shots, acc) = ui.playlist_totals();
        assert_eq!(total_score, 2000);
        assert_eq!(hits, 60);
        assert_eq!(shots, 80);
        assert!((acc - 75.0).abs() < 1e-9);
    }

    #[test]
    fn countdown_enters_countdown_when_positive_and_skips_when_zero() {
        let mut ui = UiState::new(ScenarioKind::Flick, false);
        assert!(!ui.begin_countdown_or_play());
        assert!(matches!(
            ui.phase,
            AppPhase::Countdown {
                remaining_secs,
                ..
            } if (remaining_secs - 3.0).abs() < 1e-9
        ));
        assert!(ui.allows_cursor_lock(false, true, false));
        assert!(!ui.is_ui_interactive(false));

        ui.countdown_secs = 0.0;
        assert!(ui.begin_countdown_or_play());
        assert_eq!(ui.phase, AppPhase::Playing);
    }

    #[test]
    fn current_playlist_mode_handles_valid_empty_and_out_of_bounds() {
        let mut ui = UiState::new(ScenarioKind::Gridshot, false);
        assert_eq!(ui.current_playlist_mode(), Some(ScenarioKind::Gridshot));

        ui.toggle_mode(ScenarioKind::Flick);
        ui.playlist_index = 1;
        assert_eq!(ui.current_playlist_mode(), Some(ScenarioKind::Flick));

        ui.playlist_index = 5;
        assert_eq!(ui.current_playlist_mode(), None);

        ui.selected_modes.clear();
        ui.playlist_index = 0;
        assert_eq!(ui.current_playlist_mode(), None);
    }

    #[test]
    fn set_mode_pack_deduplicates_and_move_mode_ignores_boundaries() {
        let mut ui = UiState::new(ScenarioKind::Gridshot, false);
        ui.set_mode_pack(&[
            ScenarioKind::Flick,
            ScenarioKind::Tracking,
            ScenarioKind::Flick,
            ScenarioKind::SmoothPill,
            ScenarioKind::Tracking,
        ]);
        assert_eq!(
            ui.selected_modes,
            vec![
                ScenarioKind::Flick,
                ScenarioKind::Tracking,
                ScenarioKind::SmoothPill
            ]
        );

        let before = ui.selected_modes.clone();
        ui.move_mode(0, -1);
        assert_eq!(ui.selected_modes, before);

        ui.move_mode(2, 1);
        assert_eq!(ui.selected_modes, before);

        ui.move_mode(99, -1);
        assert_eq!(ui.selected_modes, before);
    }

    #[test]
    fn recent_sessions_caps_at_20_newest_first() {
        let mut ui = UiState::new(ScenarioKind::Gridshot, false);
        for i in 0..25_i64 {
            ui.push_recent_session(RecentSessionEntry {
                kind: ScenarioKind::Gridshot,
                score: i,
                accuracy_pct: 80.0,
                time_per_kill_ms: 250.0,
            });
        }
        assert_eq!(ui.recent_sessions.len(), MAX_RECENT_SESSIONS);
        assert_eq!(ui.recent_sessions[0].score, 24);
        assert_eq!(ui.recent_sessions[19].score, 5);
    }

    #[test]
    fn reset_customizations_to_default_restores_all_defaults() {
        let mut sens_cfg = SensitivityConfig {
            game: GameId::Overwatch,
            in_game_sens: 7.5,
            dpi: 1600.0,
            fov_deg: 120.0,
            ..Default::default()
        };
        sens_cfg.randomizer.enabled = true;
        let mut r6_mult = 0.01;
        let mut selected_game_idx = 3;
        let mut scenario_cfg = ScenarioConfig {
            kind: ScenarioKind::SmoothPill,
            duration_secs: 75.0,
            seed: 99,
            ..ScenarioConfig::default()
        };
        let mut crosshair_builder = CrosshairBuilderConfig {
            length_px: 22.0,
            dot: false,
            ..Default::default()
        };
        let mut cosmetics = ArenaTargetCosmetics {
            target_metallic: 0.9,
            ..Default::default()
        };
        let mut render_options = LowLatencyRenderOptions {
            max_queued_frames: 3,
            post_processing_fx: false,
            ..Default::default()
        };
        let mut audio_cfg = AudioConfig {
            enabled: false,
            hit_sound_cooldown_secs: 0.25,
            ..Default::default()
        };
        let mut ui_state = UiState::new(ScenarioKind::SmoothPill, false);
        ui_state.countdown_secs = 8.0;

        reset_customizations_to_default(
            &mut sens_cfg,
            &mut r6_mult,
            &mut selected_game_idx,
            &mut scenario_cfg,
            &mut crosshair_builder,
            &mut cosmetics,
            &mut render_options,
            &mut audio_cfg,
            &mut ui_state,
        );

        let def_app = AppConfig::default();
        assert_eq!(sens_cfg, def_app.sensitivity);
        assert!((r6_mult - R6S_DEFAULT_MULTIPLIER).abs() < 1e-12);
        assert_eq!(
            GameId::ALL_PRESETS[selected_game_idx].cli_name(),
            def_app.sensitivity.game.cli_name()
        );
        assert!((scenario_cfg.duration_secs - 30.0).abs() < 1e-9);
        assert_eq!(crosshair_builder, def_app.crosshair);
        assert_eq!(cosmetics, def_app.cosmetics);
        assert_eq!(render_options, def_app.render_options);
        assert_eq!(audio_cfg, def_app.audio);
        assert!((ui_state.countdown_secs - 3.0).abs() < 1e-9);
    }

    #[test]
    fn headless_egui_run_pass_renders_all_nav_tabs_and_app_phases_without_windows() {
        let ctx = egui::Context::default();
        let mut ui_state = UiState::new(ScenarioKind::Gridshot, false);
        ui_state.push_recent_session(RecentSessionEntry {
            kind: ScenarioKind::Gridshot,
            score: 1500,
            accuracy_pct: 92.5,
            time_per_kill_ms: 210.0,
        });
        ui_state.scenario_history.record(
            ScenarioKind::Gridshot,
            aim_core::scenario_history::Run {
                score: 1500,
                accuracy_pct: 92.5,
                time_per_kill_ms: 210.0,
            },
        );
        ui_state.playlist_results.push(ModeRunRecord {
            kind: ScenarioKind::Gridshot,
            stats: SessionStats {
                score: 1500,
                hits: 15,
                shots: 16,
                accuracy_pct: 93.75,
                ..SessionStats::default()
            },
            scorecard: ScorecardMetrics::default(),
            mean_fps: 240.0,
            cm_per_360: 46.6,
        });

        let mut sens_cfg = SensitivityConfig::default();
        let base_sens_cfg = sens_cfg;
        let mut r6_mult = R6S_DEFAULT_MULTIPLIER;
        let mut selected_game_idx = 0;
        let mut scenario_cfg = ScenarioConfig::default();
        let mut crosshair_builder = CrosshairBuilderConfig::default();
        let mut cosmetics = ArenaTargetCosmetics::default();
        let mut render_options = LowLatencyRenderOptions::default();
        let mut audio_cfg = AudioConfig::default();
        let mut ui_scale = UiScaleSetting::Auto;
        let mut hud_mode = HudMode::Standard;
        let mut game_profiles = BTreeMap::new();
        let mut show_boundary_walls = true;

        let screen = std::cell::Cell::new(egui::vec2(1280.0, 720.0));
        let mut run_frame = |ui_state: &mut UiState| {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, screen.get())),
                ..Default::default()
            };
            let mut output = ctx.run_pass(raw, |ctx| {
                let mut d = UiDrawContext {
                    ui_state,
                    sens_cfg: &mut sens_cfg,
                    r6_mult: &mut r6_mult,
                    selected_game_idx: &mut selected_game_idx,
                    game_profiles: &mut game_profiles,
                    show_boundary_walls: &mut show_boundary_walls,
                    scenario_cfg: &mut scenario_cfg,
                    crosshair_builder: &mut crosshair_builder,
                    cosmetics: &mut cosmetics,
                    render_options: &mut render_options,
                    audio_cfg: &mut audio_cfg,
                    ui_scale: &mut ui_scale,
                    hud_mode: &mut hud_mode,
                    stats: SessionStats {
                        duration_secs: 30.0,
                        elapsed_secs: 10.0,
                        score: 1200,
                        hits: 12,
                        shots: 14,
                        accuracy_pct: 85.7,
                        ..SessionStats::default()
                    },
                    scorecard: ScorecardMetrics::default(),
                    hud_summary: LatencySummary::default(),
                    hud_vram: VramStats::default(),
                    hud_mem: aim_render::ProcessMemoryStats::default(),
                    present_label: "immediate",
                    ads_active: false,
                    rand_mult: 1.0,
                    left_mouse_held: false,
                };
                let _ = draw_ui(ctx, &mut d);
            });
            assert!(!output.shapes.is_empty());
            output.textures_delta.clear();
        };

        for tab in [
            NavTab::Play,
            NavTab::Progress,
            NavTab::SensFinder,
            NavTab::Settings,
        ] {
            ui_state.phase = AppPhase::MainMenu;
            ui_state.nav_tab = tab;
            run_frame(&mut ui_state);
        }
        // Redesigned menu: every settings section and the Play page, narrow to wide.
        for size in [
            egui::vec2(600.0, 640.0),
            egui::vec2(960.0, 720.0),
            egui::vec2(1920.0, 1080.0),
        ] {
            screen.set(size);
            ui_state.nav_tab = NavTab::Settings;
            for s in settings::SettingsSection::ALL {
                ui_state.settings_section = s;
                run_frame(&mut ui_state);
            }
            ui_state.nav_tab = NavTab::Play;
            for game in aim_core::profile::Game::ALL {
                ui_state.drill.game = game;
                for f in ProgramFilter::ALL {
                    ui_state.program_filter = f;
                    run_frame(&mut ui_state);
                }
            }
            ui_state.program_filter = ProgramFilter::All;
            ui_state.inspected_scenario = Some(ScenarioKind::Microshot);
            run_frame(&mut ui_state);
            ui_state.inspected_scenario = Some(ScenarioKind::Strafetrack);
            run_frame(&mut ui_state);
            ui_state.inspected_scenario = None;
        }
        screen.set(egui::vec2(1280.0, 720.0));

        // Drill HUD (countdown, playing, paused) and the drill results panel.
        let kind = aim_core::drills::DrillKind::MultiTap;
        ui_state.drill.hud = Some(drills::DrillHud {
            kind,
            game: kind.profile_game(ui_state.drill.game),
            level: 1,
            time_left: 20.0,
            duration: 30.0,
            score: 12.5,
            hits: 4,
            shots: 6,
            speed: 0.0,
            recoil_deg: 1.2,
            weapon: Some("Charge rail".into()),
            charge: Some(0.4),
        });
        for phase in [
            AppPhase::Countdown {
                remaining_secs: 2.5,
                total_secs: 3.0,
                last_beep_sec: Some(3),
            },
            AppPhase::Playing,
            AppPhase::Paused,
        ] {
            ui_state.phase = phase;
            run_frame(&mut ui_state);
        }
        ui_state.drill.record(
            kind.profile_game(ui_state.drill.game),
            kind,
            aim_core::drills::DrillMetrics {
                score: 12.5,
                ..Default::default()
            },
        );
        assert!(ui_state.drill.result.is_some());
        ui_state.phase = AppPhase::RoundComplete;
        run_frame(&mut ui_state);
        ui_state.drill.hud = None;
        ui_state.drill.result = None;

        // Results card (T23): a second stored run draws the score line; the best before the
        // run gives no difference, a gain and a loss.
        ui_state.scenario_history.record(
            ScenarioKind::Gridshot,
            aim_core::scenario_history::Run {
                score: 1300,
                accuracy_pct: 88.0,
                time_per_kill_ms: 230.0,
            },
        );
        for best in [None, Some(1000), Some(1500)] {
            ui_state.best_before_run = best;
            for phase in [AppPhase::RoundComplete, AppPhase::PlaylistComplete] {
                ui_state.phase = phase;
                run_frame(&mut ui_state);
            }
        }

        for phase in [
            AppPhase::Settings { from_pause: false },
            AppPhase::Settings { from_pause: true },
            AppPhase::Countdown {
                remaining_secs: 2.5,
                total_secs: 3.0,
                last_beep_sec: Some(3),
            },
            AppPhase::Playing,
            AppPhase::Paused,
            AppPhase::RoundComplete,
            AppPhase::PlaylistComplete,
            AppPhase::SensFinderSetup,
        ] {
            ui_state.phase = phase;
            run_frame(&mut ui_state);
        }

        let mut session = SensFinderSession::new(SensFinderConfig::default(), base_sens_cfg);
        let click_stats = SessionStats {
            hits: 25,
            misses: 3,
            shots: 28,
            accuracy_pct: 89.3,
            kills_per_sec: 1.8,
            ..SessionStats::default()
        };
        let click_sc = ScorecardMetrics {
            flick_error: FlickErrorSummary {
                sample_count: 28,
                overshoots: 1,
                undershoots: 1,
                on_targets: 26,
                mean_error_deg: 0.0,
                mean_abs_error_deg: 0.4,
                ..FlickErrorSummary::default()
            },
            ..ScorecardMetrics::default()
        };
        let track_stats = SessionStats {
            hits: 75,
            shots: 100,
            accuracy_pct: 75.0,
            ..SessionStats::default()
        };
        let track_sc = ScorecardMetrics {
            tracking: TrackingMetrics {
                otr: 0.78,
                smoothness: 0.76,
                ..TrackingMetrics::default()
            },
            ..ScorecardMetrics::default()
        };

        for _ in 0..12 {
            if session.is_awaiting_phase1_decision() {
                break;
            }
            if session.current_scenario_kind().is_tracking() {
                session.record_trial(&track_stats, &track_sc);
            } else {
                session.record_trial(&click_stats, &click_sc);
            }
            if !session.is_awaiting_phase1_decision() {
                ui_state.finder_session = Some(session.clone());
                ui_state.phase = AppPhase::SensFinderRoundReview;
                run_frame(&mut ui_state);
            }
        }
        assert!(session.is_awaiting_phase1_decision());
        ui_state.finder_session = Some(session.clone());
        ui_state.phase = AppPhase::SensFinderPhase1Prompt;
        run_frame(&mut ui_state);

        session.continue_phase2();
        for _ in 0..12 {
            if session.is_complete() {
                break;
            }
            if session.current_scenario_kind().is_tracking() {
                session.record_trial(&track_stats, &track_sc);
            } else {
                session.record_trial(&click_stats, &click_sc);
            }
        }
        assert!(session.is_complete());
        ui_state.finder_session = Some(session);
        ui_state.phase = AppPhase::SensFinderSummary;
        run_frame(&mut ui_state);
    }

    #[test]
    fn benchmarks_and_tracking_recent_sessions_and_layered_crosshair_render() {
        assert!(benchmark_status_label(ScenarioKind::Pasu).is_some());
        assert!(benchmark_status_label(ScenarioKind::Strafetrack).is_some());
        assert!(benchmark_status_label(ScenarioKind::Gridshot).is_none());

        let ctx = egui::Context::default();
        let mut ui_state = UiState::new(ScenarioKind::Strafetrack, false);
        ui_state.push_recent_session(RecentSessionEntry {
            kind: ScenarioKind::Strafetrack,
            score: 4200,
            accuracy_pct: 78.5,
            time_per_kill_ms: 0.0,
        });
        ui_state.export_status = Some("Exported telemetry_stats_strafetrack.csv".to_string());

        let mut sens_cfg = SensitivityConfig::default();
        let mut r6_mult = R6S_DEFAULT_MULTIPLIER;
        let mut selected_game_idx = 0;
        let mut scenario_cfg = ScenarioConfig {
            kind: ScenarioKind::Strafetrack,
            ..Default::default()
        };
        let mut crosshair_builder = CrosshairBuilderConfig {
            inner_enabled: true,
            inner_length_px: 4.0,
            inner_thickness_px: 1.5,
            inner_gap_px: 2.0,
            outer_enabled: true,
            outer_length_px: 6.0,
            outer_thickness_px: 2.0,
            outer_gap_px: 10.0,
            dynamic_error_gap_px: 3.0,
            ..Default::default()
        };
        let mut cosmetics = ArenaTargetCosmetics::default();
        let mut render_options = LowLatencyRenderOptions::default();
        let mut audio_cfg = AudioConfig::default();
        let mut ui_scale = UiScaleSetting::Auto;
        let mut hud_mode = HudMode::Standard;

        for (phase, tab) in [
            (AppPhase::MainMenu, NavTab::Play),
            (AppPhase::MainMenu, NavTab::Progress),
            (AppPhase::MainMenu, NavTab::SensFinder),
            (AppPhase::MainMenu, NavTab::Settings),
            (AppPhase::Playing, NavTab::Play),
            (
                AppPhase::Countdown {
                    remaining_secs: 2.0,
                    total_secs: 3.0,
                    last_beep_sec: Some(2),
                },
                NavTab::Play,
            ),
            (AppPhase::Paused, NavTab::Play),
            (AppPhase::RoundComplete, NavTab::Play),
            (AppPhase::PlaylistComplete, NavTab::Play),
            (AppPhase::SensFinderSetup, NavTab::Play),
        ] {
            for size in [
                egui::vec2(640.0, 480.0),
                egui::vec2(1093.0, 614.0),
                egui::vec2(1280.0, 720.0),
                egui::vec2(1920.0, 1080.0),
                egui::vec2(2560.0, 1440.0),
                egui::vec2(3840.0, 2160.0),
            ] {
                for ppp in [1.0_f32, 1.5_f32] {
                    ui_state.phase = phase;
                    ui_state.nav_tab = tab;
                    let mut raw = egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size / ppp)),
                        ..Default::default()
                    };
                    raw.viewports
                        .entry(egui::ViewportId::ROOT)
                        .or_default()
                        .native_pixels_per_point = Some(ppp);
                    let mut game_profiles = BTreeMap::new();
                    let mut show_boundary_walls = true;
                    let mut output = ctx.run_pass(raw, |ctx| {
                        let mut d = UiDrawContext {
                            ui_state: &mut ui_state,
                            sens_cfg: &mut sens_cfg,
                            r6_mult: &mut r6_mult,
                            selected_game_idx: &mut selected_game_idx,
                            game_profiles: &mut game_profiles,
                            show_boundary_walls: &mut show_boundary_walls,
                            scenario_cfg: &mut scenario_cfg,
                            crosshair_builder: &mut crosshair_builder,
                            cosmetics: &mut cosmetics,
                            render_options: &mut render_options,
                            audio_cfg: &mut audio_cfg,
                            ui_scale: &mut ui_scale,
                            hud_mode: &mut hud_mode,
                            stats: SessionStats::default(),
                            scorecard: ScorecardMetrics::default(),
                            hud_summary: LatencySummary::default(),
                            hud_vram: VramStats::default(),
                            hud_mem: aim_render::ProcessMemoryStats::default(),
                            present_label: "immediate",
                            ads_active: false,
                            rand_mult: 1.0,
                            left_mouse_held: false,
                        };
                        let _ = draw_ui(ctx, &mut d);
                    });
                    assert!(!output.shapes.is_empty());
                    output.textures_delta.clear();
                }
            }
        }
    }

    #[test]
    fn crosshair_code_round_trips_and_rejects_invalid_input() {
        let ch = CrosshairBuilderConfig {
            dot: true,
            dot_size_px: 3.0,
            dot_opacity: 0.75,
            inner_enabled: true,
            length_px: 5.0,
            thickness_px: 2.0,
            center_gap_px: -2.0,
            t_style: true,
            outer_enabled: true,
            outer_length_px: 4.0,
            outer_thickness_px: 1.0,
            outer_gap_px: 12.0,
            outline_enabled: true,
            outline_thickness_px: 2.0,
            outline_opacity: 0.9,
            circle_enabled: true,
            circle_radius_px: 18.0,
            circle_thickness_px: 3.0,
            color: [0.0, 1.0, 1.0, 0.85],
            dynamic_error_gap_px: 4.0,
            ..CrosshairBuilderConfig::default()
        };
        let code = crosshair::encode_crosshair_code(&ch).unwrap();
        let decoded = crosshair::decode_crosshair_code(&code).unwrap();
        assert_eq!(decoded, ch);

        assert!(crosshair::decode_crosshair_code("").is_err());
        assert!(crosshair::decode_crosshair_code("not!valid!base64").is_err());
        assert!(crosshair::decode_crosshair_code("e30=").is_ok()); // "{}" uses defaults
        assert!(crosshair::decode_crosshair_code("AAAA").is_err());
    }

    fn find_text_center_in_shapes(
        shapes: &[egui::epaint::ClippedShape],
        needle: &str,
    ) -> Option<egui::Pos2> {
        fn walk(shape: &egui::Shape, needle: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(t) => {
                    if t.galley.text().contains(needle) {
                        let rect = t.galley.rect.translate(t.pos.to_vec2());
                        return Some(rect.center());
                    }
                    None
                }
                egui::Shape::Vec(vec) => vec.iter().find_map(|s| walk(s, needle)),
                _ => None,
            }
        }
        shapes.iter().find_map(|cs| walk(&cs.shape, needle))
    }

    fn run_ui_frame(
        ctx: &egui::Context,
        ui_state: &mut UiState,
        sens_cfg: &mut SensitivityConfig,
        events: Vec<egui::Event>,
    ) -> (UiFrameResult, egui::FullOutput) {
        let mut r6_mult = R6S_DEFAULT_MULTIPLIER;
        let mut selected_game_idx = 0;
        let mut scenario_cfg = ScenarioConfig::default();
        let mut crosshair_builder = CrosshairBuilderConfig::default();
        let mut cosmetics = ArenaTargetCosmetics::default();
        let mut render_options = LowLatencyRenderOptions::default();
        let mut audio_cfg = AudioConfig::default();
        let mut ui_scale = UiScaleSetting::Fixed(1.0);
        let mut hud_mode = HudMode::Standard;
        let mut game_profiles = BTreeMap::new();
        let mut show_boundary_walls = true;
        let mut res = UiFrameResult::default();
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 1400.0),
            )),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_pass(raw, |ctx| {
            let mut d = UiDrawContext {
                ui_state,
                sens_cfg,
                r6_mult: &mut r6_mult,
                selected_game_idx: &mut selected_game_idx,
                game_profiles: &mut game_profiles,
                show_boundary_walls: &mut show_boundary_walls,
                scenario_cfg: &mut scenario_cfg,
                crosshair_builder: &mut crosshair_builder,
                cosmetics: &mut cosmetics,
                render_options: &mut render_options,
                audio_cfg: &mut audio_cfg,
                ui_scale: &mut ui_scale,
                hud_mode: &mut hud_mode,
                stats: SessionStats::default(),
                scorecard: ScorecardMetrics::default(),
                hud_summary: LatencySummary::default(),
                hud_vram: VramStats::default(),
                hud_mem: aim_render::ProcessMemoryStats::default(),
                present_label: "immediate",
                ads_active: false,
                rand_mult: 1.0,
                left_mouse_held: false,
            };
            res = draw_ui(ctx, &mut d);
        });
        out.textures_delta.clear();
        (res, out)
    }

    fn click_at(pos: egui::Pos2) -> Vec<egui::Event> {
        vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            },
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            },
        ]
    }

    #[test]
    fn t6_h5_top_bar_sens_pill_emits_action_instead_of_escaping_finder() {
        let ctx = egui::Context::default();
        let mut ui_state = UiState::new(ScenarioKind::Gridshot, false);
        let mut sens_cfg = SensitivityConfig::default();
        ui_state.finder_session = Some(SensFinderSession::new(
            SensFinderConfig::default(),
            sens_cfg,
        ));
        ui_state.phase = AppPhase::SensFinderPhase1Prompt;

        let (_, out) = run_ui_frame(&ctx, &mut ui_state, &mut sens_cfg, vec![]);
        let pill_pos = find_text_center_in_shapes(&out.shapes, "cm/360°)")
            .expect("top-bar sens pill should render");

        let (res, _) = run_ui_frame(&ctx, &mut ui_state, &mut sens_cfg, click_at(pill_pos));
        assert!(
            res.action.is_some(),
            "clicking top-bar sens pill during active finder must emit a cleanup UiAction rather than mutating phase directly"
        );
    }

    #[test]
    fn t6_m3_sensitivity_controls_disabled_during_active_drill() {
        let ctx = egui::Context::default();
        let mut ui_state = UiState::new(ScenarioKind::Gridshot, false);
        ui_state.phase = AppPhase::Settings { from_pause: true };
        ui_state.settings_section = settings::SettingsSection::Sensitivity;
        ui_state.drill.hud = Some(drills::DrillHud {
            kind: aim_core::drills::DrillKind::PreAimWalk,
            game: aim_core::profile::Game::Valorant,
            level: 1,
            time_left: 20.0,
            duration: 30.0,
            score: 0.0,
            hits: 0,
            shots: 0,
            speed: 0.0,
            recoil_deg: 0.0,
            weapon: None,
            charge: None,
        });
        let mut sens_cfg = SensitivityConfig {
            in_game_sens: 2.5,
            ..SensitivityConfig::default()
        };

        let (_, out) = run_ui_frame(&ctx, &mut ui_state, &mut sens_cfg, vec![]);
        let reset_pos = find_text_center_in_shapes(&out.shapes, "Reset section")
            .expect("Reset section button should be visible");

        let (res, _) = run_ui_frame(&ctx, &mut ui_state, &mut sens_cfg, click_at(reset_pos));
        assert!(
            !res.sens_changed && (sens_cfg.in_game_sens - 2.5).abs() < 1e-9,
            "Sensitivity Reset section must be disabled while a drill is active"
        );
    }

    #[test]
    fn t6_m4_reset_all_defaults_disabled_during_active_drill() {
        let ctx = egui::Context::default();
        let mut ui_state = UiState::new(ScenarioKind::Gridshot, false);
        ui_state.phase = AppPhase::Settings { from_pause: true };
        ui_state.drill.hud = Some(drills::DrillHud {
            kind: aim_core::drills::DrillKind::PreAimWalk,
            game: aim_core::profile::Game::Valorant,
            level: 1,
            time_left: 20.0,
            duration: 30.0,
            score: 0.0,
            hits: 0,
            shots: 0,
            speed: 0.0,
            recoil_deg: 0.0,
            weapon: None,
            charge: None,
        });
        let mut sens_cfg = SensitivityConfig::default();

        let (_, out) = run_ui_frame(&ctx, &mut ui_state, &mut sens_cfg, vec![]);
        let reset_all_pos = find_text_center_in_shapes(&out.shapes, "Reset All Defaults")
            .expect("Reset All Defaults button should render");

        let (res, _) = run_ui_frame(&ctx, &mut ui_state, &mut sens_cfg, click_at(reset_all_pos));
        assert_ne!(
            res.action,
            Some(UiAction::ResetDefaults),
            "Reset All Defaults must be disabled while a drill is active"
        );
    }

    #[test]
    fn t6_m5_settings_tab_does_not_show_dead_back_button() {
        let ctx = egui::Context::default();
        let mut ui_state = UiState::new(ScenarioKind::Gridshot, false);
        ui_state.phase = AppPhase::MainMenu;
        ui_state.nav_tab = NavTab::Settings;
        let mut sens_cfg = SensitivityConfig::default();

        let (_, out) = run_ui_frame(&ctx, &mut ui_state, &mut sens_cfg, vec![]);
        assert!(
            find_text_center_in_shapes(&out.shapes, "Back").is_none(),
            "dead Back button must not appear on main-menu Settings tab"
        );
    }

    #[test]
    fn t6_m6_drill_profile_edits_autosave_without_manual_save_button() {
        let dir = std::env::temp_dir().join(format!(
            "aimtrainer_menu_t6_m6_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = egui::Context::default();
        let mut ui_state = UiState::new(ScenarioKind::Gridshot, false);
        ui_state.drill = drills::DrillUi::load(Some(dir.clone()));
        ui_state.phase = AppPhase::MainMenu;
        ui_state.nav_tab = NavTab::Settings;
        ui_state.settings_section = settings::SettingsSection::Profiles;
        let mut sens_cfg = SensitivityConfig::default();

        let (_, out) = run_ui_frame(&ctx, &mut ui_state, &mut sens_cfg, vec![]);
        // Drag the Valorant sensitivity DragValue (default 0.289) across frames, then release.
        let sens_val_pos = find_text_center_in_shapes(&out.shapes, "0.289")
            .expect("Valorant sensitivity value should render in Profiles");

        let _ = run_ui_frame(
            &ctx,
            &mut ui_state,
            &mut sens_cfg,
            vec![
                egui::Event::PointerMoved(sens_val_pos),
                egui::Event::PointerButton {
                    pos: sens_val_pos,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
        let _ = run_ui_frame(
            &ctx,
            &mut ui_state,
            &mut sens_cfg,
            vec![egui::Event::PointerMoved(
                sens_val_pos + egui::vec2(40.0, 0.0),
            )],
        );
        // Release pointer on next frame -> should trigger debounced autosave.
        let _ = run_ui_frame(
            &ctx,
            &mut ui_state,
            &mut sens_cfg,
            vec![egui::Event::PointerButton {
                pos: sens_val_pos + egui::vec2(40.0, 0.0),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        let _ = run_ui_frame(&ctx, &mut ui_state, &mut sens_cfg, vec![]);

        let val_path =
            aim_core::profile::GameProfile::path(&dir, aim_core::profile::Game::Valorant);
        let ow_path =
            aim_core::profile::GameProfile::path(&dir, aim_core::profile::Game::Overwatch);
        assert!(
            val_path.exists(),
            "editing Valorant drill profile must autosave without clicking Save profiles"
        );
        assert!(
            !ow_path.exists(),
            "editing Valorant drill profile must not write Overwatch profile"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn t8_l6_reset_customizations_resets_weapon_to_classic() {
        let mut sens_cfg = SensitivityConfig::default();
        let mut r6_mult = R6S_DEFAULT_MULTIPLIER;
        let mut selected_game_idx = 0;
        let mut scenario_cfg = ScenarioConfig::default();
        let mut crosshair_builder = CrosshairBuilderConfig::default();
        let mut cosmetics = ArenaTargetCosmetics::default();
        let mut render_options = LowLatencyRenderOptions::default();
        let mut audio_cfg = AudioConfig::default();
        let mut ui_state = UiState::new(ScenarioKind::Gridshot, false);
        ui_state.weapon = aim_core::weapon::WeaponKind::TacticalRifle;

        reset_customizations_to_default(
            &mut sens_cfg,
            &mut r6_mult,
            &mut selected_game_idx,
            &mut scenario_cfg,
            &mut crosshair_builder,
            &mut cosmetics,
            &mut render_options,
            &mut audio_cfg,
            &mut ui_state,
        );
        assert_eq!(ui_state.weapon, aim_core::weapon::WeaponKind::Classic);
    }

    #[test]
    fn t13_microshot_tier_selector_updates_scenario_size_tier() {
        let mut ui_state = UiState::new(ScenarioKind::Microshot, false);
        assert_eq!(
            ui_state.size_tier_for(ScenarioKind::Microshot),
            TargetSizeTier::Default
        );
        assert!(
            (ScenarioKind::Microshot.effective_angular_diameter_deg(TargetSizeTier::Default)
                - 0.64)
                .abs()
                < 1e-6
        );
        ui_state.set_size_tier_for(ScenarioKind::Microshot, TargetSizeTier::FarMicro);
        assert_eq!(
            ui_state.size_tier_for(ScenarioKind::Microshot),
            TargetSizeTier::FarMicro
        );
        assert_eq!(
            ui_state.size_tier_for(ScenarioKind::Gridshot),
            TargetSizeTier::Default
        );
        assert!(
            (ScenarioKind::Microshot.effective_angular_diameter_deg(TargetSizeTier::FarMicro)
                - 0.45)
                .abs()
                < 1e-6
        );
        assert!(
            (ScenarioKind::Microshot.effective_angular_diameter_deg(TargetSizeTier::Standard)
                - 1.0)
                .abs()
                < 1e-6
        );
    }
}
