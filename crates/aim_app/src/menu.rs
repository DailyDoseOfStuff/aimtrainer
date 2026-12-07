use crate::audio::AudioConfig;
use crate::config::AppConfig;
use crate::theme::{
    self, calibre_card, category_badge, primary_pill_button, secondary_pill_button,
};
use aim_core::scenario::{
    MotionProfile, ScenarioCategory, ScenarioConfig, ScenarioKind, ScorecardMetrics, SessionStats,
};
use aim_core::sens_finder::{
    FINDER_MODE_CYCLE, PHASE1_CONFIDENCE_THRESHOLD, PHASE2_CONFIDENCE_TARGET_MIN, SensFinderConfig,
    SensFinderSession,
};
use aim_core::sensitivity::{GameId, R6S_DEFAULT_MULTIPLIER, SensitivityConfig};
use aim_core::telemetry::LatencySummary;
use aim_render::{
    ArenaTargetCosmetics, CrosshairBuilderConfig, LowLatencyRenderOptions, VramStats,
};

pub const MAX_RECENT_SESSIONS: usize = 20;

const WARMUP_PACK: [ScenarioKind; 4] = [
    ScenarioKind::Microshot,
    ScenarioKind::Strafetrack,
    ScenarioKind::Spidershot,
    ScenarioKind::Switchtrack,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NavTab {
    #[default]
    Play,
    Programs,
    Crosshair,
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
            Self::Flick => "Flick",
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
    OpenSettings { from_pause: bool },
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
    Quit,
}

#[derive(Debug, Default)]
pub struct UiFrameResult {
    pub action: Option<UiAction>,
    pub sens_changed: bool,
    pub rand_changed: bool,
    pub render_opts_changed: bool,
    pub audio_changed: bool,
}

pub struct UiState {
    pub phase: AppPhase,
    pub pre_pause_phase: Option<AppPhase>,
    pub nav_tab: NavTab,
    pub program_filter: ProgramFilter,
    pub inspected_scenario: ScenarioKind,
    pub countdown_secs: f64,
    pub selected_modes: Vec<ScenarioKind>,
    pub playlist_index: usize,
    pub playlist_results: Vec<ModeRunRecord>,
    pub recent_sessions: Vec<RecentSessionEntry>,
    pub finder_cfg: SensFinderConfig,
    pub finder_session: Option<SensFinderSession>,
    pub finder_applied: bool,
    pub saved_normal_duration_secs: Option<f64>,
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
            inspected_scenario: default_kind,
            countdown_secs: if is_scripted { 0.0 } else { 3.0 },
            selected_modes: vec![default_kind],
            playlist_index: 0,
            playlist_results: Vec::new(),
            recent_sessions: Vec::new(),
            finder_cfg: SensFinderConfig::default(),
            finder_session: None,
            finder_applied: false,
            saved_normal_duration_secs: None,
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

    pub fn push_recent_session(&mut self, entry: RecentSessionEntry) {
        self.recent_sessions.insert(0, entry);
        self.recent_sessions.truncate(MAX_RECENT_SESSIONS);
    }

    pub fn best_for_scenario(&self, kind: ScenarioKind) -> Option<(f64, i64)> {
        let mut best_acc: Option<f64> = None;
        let mut best_score: Option<i64> = None;
        for entry in self.recent_sessions.iter().filter(|e| e.kind == kind) {
            best_acc = Some(best_acc.map_or(entry.accuracy_pct, |b| b.max(entry.accuracy_pct)));
            best_score = Some(best_score.map_or(entry.score, |b| b.max(entry.score)));
        }
        best_acc.zip(best_score)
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
    pub scenario_cfg: &'a mut ScenarioConfig,
    pub crosshair_builder: &'a mut CrosshairBuilderConfig,
    pub cosmetics: &'a mut ArenaTargetCosmetics,
    pub render_options: &'a mut LowLatencyRenderOptions,
    pub audio_cfg: &'a mut AudioConfig,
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
    if !matches!(
        d.ui_state.phase,
        AppPhase::Playing | AppPhase::Countdown { .. }
    ) {
        theme::apply_calibre_visuals(ctx);
    }
    match d.ui_state.phase {
        AppPhase::MainMenu
        | AppPhase::Settings { .. }
        | AppPhase::SensFinderSetup
        | AppPhase::SensFinderRoundReview
        | AppPhase::SensFinderPhase1Prompt
        | AppPhase::SensFinderSummary => {
            let vp = ctx.content_rect();
            egui::Area::new(egui::Id::unique("calibre_workspace_root"))
                .order(egui::Order::Background)
                .fixed_pos(vp.min)
                .show(ctx, |ui| {
                    ui.set_min_size(vp.size());
                    ui.set_max_size(vp.size());
                    draw_top_command_bar(ui, d, &mut res);
                    egui::CentralPanel::default()
                        .frame(
                            egui::Frame::new()
                                .fill(theme::SURFACE)
                                .inner_margin(egui::Margin::symmetric(24, 20)),
                        )
                        .show(ui, |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt("calibre_workspace_scroll")
                                .show(ui, |ui| {
                                    let max_w = ui.available_width().min(1220.0);
                                    ui.vertical_centered(|ui| {
                                        ui.allocate_ui_with_layout(
                                            egui::vec2(max_w, 0.0),
                                            egui::Layout::top_down(egui::Align::Min),
                                            |ui| match d.ui_state.phase {
                                                AppPhase::MainMenu => match d.ui_state.nav_tab {
                                                    NavTab::Play => draw_hub_page(ui, d, &mut res),
                                                    NavTab::Programs => {
                                                        draw_programs_page(ui, d, &mut res)
                                                    }
                                                    NavTab::Crosshair => draw_crosshair_page(ui, d),
                                                    NavTab::Settings => draw_settings_content(
                                                        ui, d, false, &mut res,
                                                    ),
                                                },
                                                AppPhase::Settings { from_pause } => {
                                                    draw_settings_content(
                                                        ui, d, from_pause, &mut res,
                                                    );
                                                }
                                                AppPhase::SensFinderSetup => {
                                                    draw_sens_finder_setup(ui, d, &mut res);
                                                }
                                                AppPhase::SensFinderRoundReview => {
                                                    draw_sens_finder_round_review(ui, d, &mut res);
                                                }
                                                AppPhase::SensFinderPhase1Prompt => {
                                                    draw_sens_finder_phase1_prompt(ui, d, &mut res);
                                                }
                                                AppPhase::SensFinderSummary => {
                                                    draw_sens_finder_summary(ui, d, &mut res);
                                                }
                                                _ => {}
                                            },
                                        );
                                    });
                                });
                        });
                });
        }
        AppPhase::Countdown { remaining_secs, .. } => {
            draw_active_hud(ctx, d, Some(remaining_secs));
            draw_countdown_overlay(ctx, d, remaining_secs);
        }
        AppPhase::Playing => {
            draw_active_hud(ctx, d, None);
        }
        AppPhase::Paused => draw_pause_menu(ctx, d, &mut res),
        AppPhase::RoundComplete => draw_round_complete(ctx, d, &mut res),
        AppPhase::PlaylistComplete => draw_playlist_complete(ctx, d, &mut res),
    }
    res
}

fn draw_top_command_bar(ui: &mut egui::Ui, d: &mut UiDrawContext<'_>, res: &mut UiFrameResult) {
    egui::Panel::top("calibre_top_bar")
        .frame(
            egui::Frame::new()
                .fill(theme::SURFACE_CONTAINER_LOWEST)
                .stroke(egui::Stroke::new(1.0, theme::OUTLINE_VARIANT))
                .inner_margin(egui::Margin::symmetric(20, 10)),
        )
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                // Brand icon + CALIBRE wordmark
                let (icon_rect, _) =
                    ui.allocate_exact_size(egui::vec2(28.0, 28.0), egui::Sense::hover());
                let p = ui.painter_at(icon_rect);
                p.rect_filled(icon_rect, 6.0, theme::PRIMARY);
                let c = icon_rect.center();
                p.circle_stroke(c, 7.5, egui::Stroke::new(1.8, theme::ON_PRIMARY));
                p.circle_filled(c, 2.0, theme::ON_PRIMARY);
                ui.add_space(4.0);
                ui.label(theme::headline_sm("CALIBRE"));
                ui.add_space(12.0);

                // Navigation pill container
                let can_switch_tabs = matches!(
                    d.ui_state.phase,
                    AppPhase::MainMenu
                        | AppPhase::SensFinderSetup
                        | AppPhase::Settings { from_pause: false }
                );
                egui::Frame::new()
                    .fill(theme::SURFACE_CONTAINER_LOW)
                    .stroke(egui::Stroke::new(1.0, theme::OUTLINE_VARIANT))
                    .corner_radius(20.0)
                    .inner_margin(egui::Margin::symmetric(4, 3))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            let tabs = [
                                (NavTab::Play, "Play"),
                                (NavTab::Programs, "Programs"),
                                (NavTab::Crosshair, "Crosshair"),
                                (NavTab::Settings, "Settings"),
                            ];
                            for (tab, label) in tabs {
                                let active = match d.ui_state.phase {
                                    AppPhase::MainMenu => d.ui_state.nav_tab == tab,
                                    AppPhase::Settings { .. } => tab == NavTab::Settings,
                                    _ => false,
                                };
                                let btn = egui::Button::new(
                                    egui::RichText::new(label).size(12.5).strong().color(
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
                                .corner_radius(16.0);
                                if ui.add_enabled(can_switch_tabs, btn).clicked() {
                                    d.ui_state.nav_tab = tab;
                                    d.ui_state.phase = AppPhase::MainMenu;
                                }
                            }
                        });
                    });

                let finder_active = matches!(
                    d.ui_state.phase,
                    AppPhase::SensFinderSetup
                        | AppPhase::SensFinderRoundReview
                        | AppPhase::SensFinderPhase1Prompt
                        | AppPhase::SensFinderSummary
                );
                let ai_btn =
                    egui::Button::new(egui::RichText::new("AI Sens").size(12.0).strong().color(
                        if finder_active {
                            theme::ON_SECONDARY
                        } else {
                            theme::SECONDARY
                        },
                    ))
                    .fill(if finder_active {
                        theme::SECONDARY
                    } else {
                        theme::SURFACE_CONTAINER_LOW
                    })
                    .stroke(egui::Stroke::new(1.0, theme::OUTLINE_VARIANT))
                    .corner_radius(16.0);
                if ui
                    .add_enabled(d.ui_state.finder_session.is_none(), ai_btn)
                    .clicked()
                {
                    res.action = Some(UiAction::OpenSensFinderSetup);
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if secondary_pill_button(ui, "Quit").clicked() {
                        res.action = Some(UiAction::Quit);
                    }
                    egui::Frame::new()
                        .fill(theme::SURFACE_CONTAINER_LOW)
                        .stroke(egui::Stroke::new(1.0, theme::OUTLINE_VARIANT))
                        .corner_radius(16.0)
                        .inner_margin(egui::Margin::symmetric(10, 4))
                        .show(ui, |ui| {
                            ui.label(theme::label_md(format!(
                                "{} · {:.3} @ {:.0}",
                                d.sens_cfg.game.display_name(),
                                d.sens_cfg.in_game_sens,
                                d.sens_cfg.dpi
                            )));
                        });
                    egui::Frame::new()
                        .fill(theme::SURFACE_CONTAINER_LOW)
                        .stroke(egui::Stroke::new(1.0, theme::OUTLINE_VARIANT))
                        .corner_radius(16.0)
                        .inner_margin(egui::Margin::symmetric(10, 4))
                        .show(ui, |ui| {
                            ui.label(
                                theme::label_sm(format!("{:.1} CM/360", d.sens_cfg.cm_per_360()))
                                    .color(theme::SECONDARY),
                            );
                        });
                });
            });
        });
}

fn draw_hub_page(ui: &mut egui::Ui, d: &mut UiDrawContext<'_>, res: &mut UiFrameResult) {
    let total_w = ui.available_width();
    let gap = 18.0;
    let left_w = ((total_w - gap) * 0.66).max(320.0);
    let right_w = (total_w - gap - left_w).max(240.0);

    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(left_w, 0.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                // Hero Featured Warm-up Card
                calibre_card(ui, |ui| {
                    let inner_w = ui.available_width();
                    let text_w = (inner_w * 0.60).max(220.0);
                    let preview_w = (inner_w - text_w - 16.0).max(120.0);
                    ui.horizontal_top(|ui| {
                        ui.allocate_ui_with_layout(
                            egui::vec2(text_w, 0.0),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                ui.horizontal(|ui| {
                                    egui::Frame::new()
                                        .fill(theme::SURFACE_VARIANT)
                                        .corner_radius(12.0)
                                        .inner_margin(egui::Margin::symmetric(8, 3))
                                        .show(ui, |ui| {
                                            ui.label(theme::label_sm("DAILY ROUTINE · 4 DRILLS"));
                                        });
                                });
                                ui.add_space(6.0);
                                ui.label(theme::display_lg("Precision Warm-up"));
                                ui.add_space(4.0);
                                ui.label(
                                    theme::body_md(
                                        "Four-stage sequence covering micro-flicks, reactive strafe tracking, radial resets, and 3D target switching.",
                                    )
                                    .color(theme::ON_SURFACE_VARIANT),
                                );
                                ui.add_space(12.0);
                                ui.horizontal_wrapped(|ui| {
                                    if primary_pill_button(ui, "Launch Warm-up").clicked() {
                                        d.ui_state.set_mode_pack(&WARMUP_PACK);
                                        res.action = Some(UiAction::StartPlaylist);
                                    }
                                    if secondary_pill_button(ui, "Browse Programs").clicked() {
                                        d.ui_state.nav_tab = NavTab::Programs;
                                    }
                                    if secondary_pill_button(ui, "AI Sensitivity Finder").clicked()
                                    {
                                        res.action = Some(UiAction::OpenSensFinderSetup);
                                    }
                                });
                            },
                        );
                        ui.add_space(12.0);
                        draw_hero_range_preview(ui, preview_w, 180.0);
                    });
                });

                ui.add_space(16.0);
                // Quick-start drills header
                ui.horizontal(|ui| {
                    ui.label(theme::headline_md("Quick-start drills"));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(
                                egui::Button::new(
                                    theme::label_md("View all 18 scenarios ->")
                                        .color(theme::SECONDARY),
                                )
                                .frame(false),
                            )
                            .clicked()
                        {
                            d.ui_state.nav_tab = NavTab::Programs;
                        }
                    });
                });
                ui.add_space(8.0);

                // 3 Quick-start drill cards
                let drills = [
                    ScenarioKind::Gridshot,
                    ScenarioKind::Strafetrack,
                    ScenarioKind::Switchtrack,
                ];
                let card_gap = 12.0;
                let card_w = ((left_w - card_gap * 2.0) / 3.0).max(140.0);
                ui.horizontal_top(|ui| {
                    for (idx, kind) in drills.iter().copied().enumerate() {
                        if idx > 0 {
                            ui.add_space(card_gap);
                        }
                        ui.allocate_ui_with_layout(
                            egui::vec2(card_w, 0.0),
                            egui::Layout::top_down(egui::Align::Min),
                            |ui| {
                                calibre_card(ui, |ui| {
                                    ui.set_min_height(155.0);
                                    ui.horizontal(|ui| {
                                        category_badge(ui, kind.category());
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                ui.label(theme::label_sm(format!(
                                                    "{:.0}S",
                                                    d.scenario_cfg.duration_secs
                                                )));
                                            },
                                        );
                                    });
                                    ui.add_space(6.0);
                                    ui.label(theme::headline_sm(kind.display_name()));
                                    ui.label(theme::body_sm(kind.summary()));
                                    ui.add_space(10.0);
                                    ui.separator();
                                    ui.horizontal(|ui| {
                                        let best_text = match d.ui_state.best_for_scenario(kind) {
                                            Some((acc, _)) => format!("{acc:.1}%"),
                                            None => "—".to_string(),
                                        };
                                        ui.vertical(|ui| {
                                            ui.label(theme::label_sm("BEST ACC"));
                                            ui.label(theme::mono_md(best_text));
                                        });
                                        ui.with_layout(
                                            egui::Layout::right_to_left(egui::Align::Center),
                                            |ui| {
                                                if secondary_pill_button(ui, "Play").clicked() {
                                                    d.ui_state.selected_modes = vec![kind];
                                                    res.action = Some(UiAction::StartPlaylist);
                                                }
                                            },
                                        );
                                    });
                                });
                            },
                        );
                    }
                });

                ui.add_space(16.0);
                // Recent Sessions table
                calibre_card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(theme::headline_sm("Recent sessions"));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(theme::label_sm(format!(
                                "{} / {} LOGGED",
                                d.ui_state.recent_sessions.len(),
                                MAX_RECENT_SESSIONS
                            )));
                        });
                    });
                    ui.add_space(8.0);
                    if d.ui_state.recent_sessions.is_empty() {
                        ui.label(theme::body_sm(
                            "Complete any scenario or warm-up run to populate session telemetry.",
                        ));
                    } else {
                        egui::Grid::new("recent_sessions_table")
                            .num_columns(4)
                            .spacing([24.0, 6.0])
                            .show(ui, |ui| {
                                ui.label(theme::label_sm("SCENARIO"));
                                ui.label(theme::label_sm("SCORE"));
                                ui.label(theme::label_sm("ACCURACY"));
                                ui.label(theme::label_sm("TTK AVG"));
                                ui.end_row();
                                for entry in d.ui_state.recent_sessions.iter().take(6) {
                                    ui.label(theme::body_md(entry.kind.display_name()));
                                    ui.label(theme::mono_md(format!("{}", entry.score)));
                                    let acc_color = if entry.accuracy_pct >= 85.0 {
                                        theme::SUCCESS
                                    } else {
                                        theme::ON_SURFACE
                                    };
                                    ui.label(
                                        theme::mono_md(format!("{:.1}%", entry.accuracy_pct))
                                            .color(acc_color),
                                    );
                                    ui.label(
                                        theme::mono_md(format!("{:.0} ms", entry.time_per_kill_ms))
                                            .color(theme::ON_SURFACE_VARIANT),
                                    );
                                    ui.end_row();
                                }
                            });
                    }
                });
            },
        );

        ui.add_space(gap);

        // Right 4/12 column
        ui.allocate_ui_with_layout(
            egui::vec2(right_w, 0.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                // Active Calibration Card
                calibre_card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(theme::headline_sm("Active calibration"));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        theme::label_md("Edit").color(theme::SECONDARY),
                                    )
                                    .frame(false),
                                )
                                .clicked()
                            {
                                d.ui_state.nav_tab = NavTab::Settings;
                            }
                        });
                    });
                    ui.add_space(8.0);
                    let tile_w = ((ui.available_width() - 10.0) * 0.5).max(90.0);
                    egui::Grid::new("active_calibration_2x2")
                        .num_columns(2)
                        .spacing([10.0, 10.0])
                        .show(ui, |ui| {
                            metric_tile(
                                ui,
                                tile_w,
                                "SENSITIVITY",
                                &format!("{:.1}", d.sens_cfg.cm_per_360()),
                                Some("CM / 360"),
                            );
                            metric_tile(
                                ui,
                                tile_w,
                                "FIELD OF VIEW",
                                &format!("{:.0}°", d.sens_cfg.fov_deg),
                                Some("16:9 HORIZ"),
                            );
                            ui.end_row();
                            metric_tile(
                                ui,
                                tile_w,
                                "MOUSE DPI",
                                &format!("{:.0} DPI", d.sens_cfg.dpi),
                                None,
                            );
                            metric_tile(
                                ui,
                                tile_w,
                                "PROFILE",
                                &format!(
                                    "{} {:.2}",
                                    d.sens_cfg.game.display_name(),
                                    d.sens_cfg.in_game_sens
                                ),
                                None,
                            );
                            ui.end_row();
                        });
                });

                ui.add_space(14.0);
                // Active Crosshair Card
                calibre_card(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(theme::headline_sm("Active crosshair"));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    egui::Button::new(
                                        theme::label_md("Tune").color(theme::SECONDARY),
                                    )
                                    .frame(false),
                                )
                                .clicked()
                            {
                                d.ui_state.nav_tab = NavTab::Crosshair;
                            }
                        });
                    });
                    ui.add_space(8.0);
                    draw_crosshair_preview(ui, *d.crosshair_builder, egui::vec2(ui.available_width(), 110.0), false);
                });

                ui.add_space(14.0);
                // 7-bar accuracy chart
                calibre_card(ui, |ui| {
                    draw_accuracy_chart(ui, &d.ui_state.recent_sessions);
                });
            },
        );
    });
}

fn metric_tile(ui: &mut egui::Ui, width: f32, label: &str, value: &str, sub: Option<&str>) {
    egui::Frame::new()
        .fill(theme::SURFACE_CONTAINER_LOW)
        .corner_radius(8.0)
        .inner_margin(10.0)
        .show(ui, |ui| {
            ui.set_min_width(width - 20.0);
            ui.label(theme::label_sm(label));
            if sub.is_some() {
                ui.label(theme::mono_lg(value));
            } else {
                ui.label(theme::mono_md(value));
            }
            if let Some(sub_text) = sub {
                ui.label(theme::label_sm(sub_text));
            }
        });
}

fn draw_hero_range_preview(ui: &mut egui::Ui, width: f32, height: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 10.0, theme::INVERSE_SURFACE);
    p.rect_stroke(
        rect,
        10.0,
        egui::Stroke::new(1.0, theme::OUTLINE_VARIANT),
        egui::StrokeKind::Inside,
    );
    // Perspective grid lines
    let grid_c = theme::SURFACE_CONTAINER_HIGH;
    let horizon_y = rect.top() + rect.height() * 0.58;
    p.line_segment(
        [
            egui::pos2(rect.left() + 8.0, horizon_y),
            egui::pos2(rect.right() - 8.0, horizon_y),
        ],
        egui::Stroke::new(1.0, grid_c),
    );
    for step in [-0.35_f32, 0.0, 0.35] {
        let bx = rect.center().x + step * rect.width();
        p.line_segment(
            [
                egui::pos2(rect.center().x + step * rect.width() * 0.35, horizon_y),
                egui::pos2(bx, rect.bottom() - 4.0),
            ],
            egui::Stroke::new(1.0, grid_c),
        );
    }
    // Stylized amber target spheres
    let targets = [
        (0.28_f32, 0.42_f32, 13.0_f32),
        (0.54, 0.35, 16.0),
        (0.75, 0.48, 11.0),
    ];
    for (nx, ny, r) in targets {
        let pos = egui::pos2(
            rect.left() + rect.width() * nx,
            rect.top() + rect.height() * ny,
        );
        p.circle_filled(pos, r + 4.0, theme::SURFACE_VARIANT);
        p.circle_filled(pos, r, theme::PRIMARY_CONTAINER);
        p.circle_filled(
            pos - egui::vec2(r * 0.25, r * 0.25),
            r * 0.45,
            theme::PRIMARY,
        );
    }
    // Subtle center reticle
    let c = rect.center();
    p.circle_stroke(c, 8.0, egui::Stroke::new(1.2, theme::SECONDARY));
    p.circle_filled(c, 1.8, theme::ON_SURFACE);
}

fn draw_crosshair_preview(
    ui: &mut egui::Ui,
    ch: CrosshairBuilderConfig,
    size: egui::Vec2,
    show_target: bool,
) {
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 10.0, theme::INVERSE_SURFACE);
    p.rect_stroke(
        rect,
        10.0,
        egui::Stroke::new(1.0, theme::OUTLINE_VARIANT),
        egui::StrokeKind::Inside,
    );
    let c = rect.center();
    if show_target {
        p.circle_filled(c, 28.0, theme::PRIMARY_CONTAINER);
        p.circle_stroke(c, 28.0, egui::Stroke::new(1.5, theme::PRIMARY));
    }
    let ch_color = egui::Color32::from_rgba_unmultiplied(
        (ch.color[0].clamp(0.0, 1.0) * 255.0) as u8,
        (ch.color[1].clamp(0.0, 1.0) * 255.0) as u8,
        (ch.color[2].clamp(0.0, 1.0) * 255.0) as u8,
        (ch.color[3].clamp(0.0, 1.0) * 255.0) as u8,
    );
    let outline_alpha = (ch.outline_opacity.clamp(0.0, 1.0) * 255.0) as u8;
    let outline_color = egui::Color32::from_rgba_unmultiplied(0, 0, 0, outline_alpha);
    if ch.circle_radius_px > 0.5 {
        if outline_alpha > 0 {
            p.circle_stroke(
                c,
                ch.circle_radius_px,
                egui::Stroke::new(ch.thickness_px + 2.0, outline_color),
            );
        }
        p.circle_stroke(
            c,
            ch.circle_radius_px,
            egui::Stroke::new(ch.thickness_px, ch_color),
        );
    }
    if ch.length_px > 0.25 {
        let gap = ch.center_gap_px;
        let len = ch.length_px;
        let arms = [
            [egui::pos2(c.x, c.y - gap), egui::pos2(c.x, c.y - gap - len)],
            [egui::pos2(c.x, c.y + gap), egui::pos2(c.x, c.y + gap + len)],
            [egui::pos2(c.x - gap, c.y), egui::pos2(c.x - gap - len, c.y)],
            [egui::pos2(c.x + gap, c.y), egui::pos2(c.x + gap + len, c.y)],
        ];
        for seg in arms {
            if outline_alpha > 0 {
                p.line_segment(seg, egui::Stroke::new(ch.thickness_px + 2.0, outline_color));
            }
            p.line_segment(seg, egui::Stroke::new(ch.thickness_px, ch_color));
        }
    }
    if ch.dot && ch.dot_size_px > 0.25 {
        let r = ch.dot_size_px * 0.5;
        if outline_alpha > 0 {
            p.circle_filled(c, r + 1.0, outline_color);
        }
        p.circle_filled(c, r, ch_color);
    }
    let summary = format!(
        "D:{} · L:{:.0} · T:{:.0} · G:{:.0}",
        u8::from(ch.dot),
        ch.length_px,
        ch.thickness_px,
        ch.center_gap_px
    );
    p.text(
        egui::pos2(rect.left() + 10.0, rect.bottom() - 10.0),
        egui::Align2::LEFT_BOTTOM,
        summary,
        egui::FontId::monospace(10.5),
        theme::ON_SURFACE_VARIANT,
    );
}

fn draw_accuracy_chart(ui: &mut egui::Ui, recent: &[RecentSessionEntry]) {
    let mut vals: Vec<f32> = recent
        .iter()
        .take(7)
        .map(|e| e.accuracy_pct.clamp(0.0, 100.0) as f32)
        .collect();
    vals.reverse();
    let delta_text = if vals.len() >= 2 {
        let d = vals[vals.len() - 1] - vals[0];
        format!("{:+.1}%", d)
    } else if let Some(last) = vals.last() {
        format!("{last:.1}%")
    } else {
        "NO DATA".to_string()
    };
    ui.horizontal(|ui| {
        ui.label(theme::headline_sm("Recent accuracy"));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let color = if vals.len() >= 2 && vals[vals.len() - 1] >= vals[0] {
                theme::SUCCESS
            } else {
                theme::ON_SURFACE_VARIANT
            };
            ui.label(theme::label_sm(delta_text).color(color));
        });
    });
    ui.add_space(6.0);
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 84.0), egui::Sense::hover());
    let p = ui.painter_at(rect);
    let slots = 7_usize;
    let gap = 6.0;
    let bar_w = ((rect.width() - gap * (slots as f32 - 1.0)) / slots as f32).max(8.0);
    let pad_start = slots.saturating_sub(vals.len());
    for i in 0..slots {
        let x = rect.left() + i as f32 * (bar_w + gap);
        let (frac, is_latest, has_data) = if i >= pad_start && !vals.is_empty() {
            let v = vals[i - pad_start];
            ((v / 100.0).clamp(0.12, 1.0), i == slots - 1, true)
        } else {
            (0.18, false, false)
        };
        let bar_h = (rect.height() - 18.0) * frac;
        let bar_rect = egui::Rect::from_min_max(
            egui::pos2(x, rect.bottom() - 16.0 - bar_h),
            egui::pos2(x + bar_w, rect.bottom() - 16.0),
        );
        let fill = if is_latest {
            theme::PRIMARY
        } else if has_data {
            theme::SURFACE_CONTAINER_HIGH
        } else {
            theme::SURFACE_CONTAINER_LOW
        };
        p.rect_filled(bar_rect, 4.0, fill);
        p.text(
            egui::pos2(x + bar_w * 0.5, rect.bottom() - 2.0),
            egui::Align2::CENTER_BOTTOM,
            format!("R{}", i + 1),
            egui::FontId::monospace(10.0),
            if is_latest {
                theme::ON_SURFACE
            } else {
                theme::ON_SURFACE_VARIANT
            },
        );
    }
}

fn draw_programs_page(ui: &mut egui::Ui, d: &mut UiDrawContext<'_>, res: &mut UiFrameResult) {
    let total_w = ui.available_width();
    let gap = 18.0;
    let left_w = ((total_w - gap) * 0.35).max(260.0);
    let right_w = (total_w - gap - left_w).max(320.0);

    ui.horizontal_top(|ui| {
        // Left 4/12: Filter pills + scrollable 18 scenario cards
        ui.allocate_ui_with_layout(
            egui::vec2(left_w, 0.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                calibre_card(ui, |ui| {
                    ui.label(theme::headline_md("Programs & Maps"));
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        for filter in ProgramFilter::ALL {
                            let active = d.ui_state.program_filter == filter;
                            let btn = egui::Button::new(theme::label_md(filter.label()).color(
                                if active {
                                    theme::ON_PRIMARY
                                } else {
                                    theme::ON_SURFACE_VARIANT
                                },
                            ))
                            .fill(if active {
                                theme::PRIMARY
                            } else {
                                theme::SURFACE_CONTAINER_LOW
                            })
                            .stroke(egui::Stroke::new(1.0, theme::OUTLINE_VARIANT))
                            .corner_radius(16.0);
                            if ui.add(btn).clicked() {
                                d.ui_state.program_filter = filter;
                            }
                        }
                    });
                    ui.add_space(8.0);
                    egui::ScrollArea::vertical()
                        .id_salt("programs_scenario_list")
                        .max_height(460.0)
                        .show(ui, |ui| {
                            for kind in ScenarioKind::ALL {
                                if !d.ui_state.program_filter.matches(kind.category()) {
                                    continue;
                                }
                                let selected = d.ui_state.inspected_scenario == kind;
                                let depth = kind.arena_depth();
                                let rules = kind.rules();
                                let resp = egui::Frame::new()
                                    .fill(if selected {
                                        theme::SURFACE_CONTAINER
                                    } else {
                                        theme::SURFACE_CONTAINER_LOW
                                    })
                                    .stroke(egui::Stroke::new(
                                        if selected { 1.5 } else { 1.0 },
                                        if selected {
                                            theme::PRIMARY
                                        } else {
                                            theme::OUTLINE_VARIANT
                                        },
                                    ))
                                    .corner_radius(10.0)
                                    .inner_margin(12.0)
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            category_badge(ui, kind.category());
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    let pb = match d
                                                        .ui_state
                                                        .best_for_scenario(kind)
                                                    {
                                                        Some((acc, _)) => format!("PB {acc:.1}%"),
                                                        None => "UNPLAYED".to_string(),
                                                    };
                                                    ui.label(theme::label_sm(pb));
                                                },
                                            );
                                        });
                                        ui.add_space(4.0);
                                        ui.label(theme::headline_sm(kind.display_name()));
                                        ui.label(theme::label_sm(format!(
                                            "{:.1}m dist · r={:.2}m · {}x",
                                            depth.nominal_distance_m,
                                            rules.target_radius,
                                            rules.target_count
                                        )));
                                    })
                                    .response
                                    .interact(egui::Sense::click());
                                if resp.clicked() {
                                    d.ui_state.inspected_scenario = kind;
                                }
                                ui.add_space(6.0);
                            }
                        });
                });
            },
        );

        ui.add_space(gap);

        // Right 8/12: Selected Scenario Detail Card + Playlist Queue Strip
        ui.allocate_ui_with_layout(
            egui::vec2(right_w, 0.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                let kind = d.ui_state.inspected_scenario;
                let depth = kind.arena_depth();
                let rules = kind.rules();
                let motion_label = match rules.motion {
                    MotionProfile::Static => "Static",
                    MotionProfile::Strafer { .. } => "Strafer",
                    MotionProfile::CircleTrack { .. } => "CircleTrack",
                    MotionProfile::RandomPath { .. } => "RandomPath 3D",
                    MotionProfile::Vertical { .. } => "Vertical",
                    MotionProfile::ForwardBack { .. } => "ForwardBack",
                    MotionProfile::Jumper { .. } => "Jumper",
                    MotionProfile::Chasing { .. } => "Chasing",
                };

                calibre_card(ui, |ui| {
                    ui.horizontal(|ui| {
                        category_badge(ui, kind.category());
                        info_pill(ui, &format!("Dist {:.1}m", depth.nominal_distance_m));
                        info_pill(ui, &format!("Radius {:.2}m", rules.target_radius));
                        info_pill(
                            ui,
                            &format!(
                                "Depth [{:.1}, {:.1}]m",
                                depth.depth_range_m[0], depth.depth_range_m[1]
                            ),
                        );
                        info_pill(ui, motion_label);
                        info_pill(ui, &format!("{} HP", rules.max_hp));
                    });
                    ui.add_space(8.0);
                    ui.label(theme::headline_lg(kind.display_name()));
                    ui.label(theme::body_md(kind.summary()).color(theme::ON_SURFACE_VARIANT));
                    ui.add_space(12.0);
                    draw_depth_schematic(ui, kind);
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if primary_pill_button(ui, "Play Now").clicked() {
                            d.ui_state.selected_modes = vec![kind];
                            res.action = Some(UiAction::StartPlaylist);
                        }
                        let in_queue = d.ui_state.selected_modes.contains(&kind);
                        let q_label = if in_queue {
                            "In Queue (Remove)"
                        } else {
                            "Add to Playlist"
                        };
                        if secondary_pill_button(ui, q_label).clicked() {
                            d.ui_state.toggle_mode(kind);
                        }
                    });
                });

                ui.add_space(14.0);
                // Playlist Queue Strip
                calibre_card(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(theme::headline_sm(format!(
                            "Playlist Queue ({})",
                            d.ui_state.selected_modes.len()
                        )));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.small_button("Clear").clicked() {
                                d.ui_state.selected_modes.clear();
                            }
                            if ui.small_button("All 18").clicked() {
                                d.ui_state.set_mode_pack(&ScenarioKind::ALL);
                            }
                            if ui.small_button("Track Pack").clicked() {
                                d.ui_state.set_mode_pack(&[
                                    ScenarioKind::Tracking,
                                    ScenarioKind::Strafetrack,
                                    ScenarioKind::Spheretrack,
                                    ScenarioKind::Speedtrack,
                                ]);
                            }
                            if ui.small_button("Flick Pack").clicked() {
                                d.ui_state.set_mode_pack(&[
                                    ScenarioKind::Gridshot,
                                    ScenarioKind::Flick,
                                    ScenarioKind::Sixshot,
                                    ScenarioKind::Spidershot,
                                ]);
                            }
                        });
                    });
                    ui.add_space(6.0);
                    if d.ui_state.selected_modes.is_empty() {
                        ui.label(theme::body_sm(
                            "Queue empty — add scenarios above or click Play Now.",
                        ));
                    } else {
                        ui.horizontal_wrapped(|ui| {
                            let len = d.ui_state.selected_modes.len();
                            for idx in 0..len {
                                let k = d.ui_state.selected_modes[idx];
                                ui.push_id(("queue_chip", idx, k), |ui| {
                                    egui::Frame::new()
                                        .fill(theme::SURFACE_CONTAINER_LOW)
                                        .stroke(egui::Stroke::new(1.0, theme::OUTLINE_VARIANT))
                                        .corner_radius(16.0)
                                        .inner_margin(egui::Margin::symmetric(10, 4))
                                        .show(ui, |ui| {
                                            ui.horizontal(|ui| {
                                                ui.label(theme::label_md(format!(
                                                    "{}. {}",
                                                    idx + 1,
                                                    k.display_name()
                                                )));
                                                if idx > 0 && ui.small_button("<").clicked() {
                                                    d.ui_state.move_mode(idx, -1);
                                                }
                                                if idx + 1 < len && ui.small_button(">").clicked() {
                                                    d.ui_state.move_mode(idx, 1);
                                                }
                                            });
                                        });
                                });
                            }
                        });
                    }
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label(theme::label_md("Mode Duration:"));
                        ui.add(
                            egui::DragValue::new(&mut d.scenario_cfg.duration_secs)
                                .range(5.0..=300.0)
                                .speed(1.0)
                                .suffix("s"),
                        );
                        for preset in [15.0, 30.0, 60.0] {
                            if ui.small_button(format!("{preset:.0}s")).clicked() {
                                d.scenario_cfg.duration_secs = preset;
                            }
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let n = d.ui_state.selected_modes.len();
                            ui.add_enabled_ui(n > 0, |ui| {
                                if primary_pill_button(ui, &format!("Start Playlist ({n})"))
                                    .clicked()
                                {
                                    res.action = Some(UiAction::StartPlaylist);
                                }
                            });
                        });
                    });
                });
            },
        );
    });
}

fn info_pill(ui: &mut egui::Ui, text: &str) {
    egui::Frame::new()
        .fill(theme::SURFACE_CONTAINER_LOW)
        .stroke(egui::Stroke::new(1.0, theme::OUTLINE_VARIANT))
        .corner_radius(12.0)
        .inner_margin(egui::Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.label(theme::label_sm(text));
        });
}

fn draw_depth_schematic(ui: &mut egui::Ui, kind: ScenarioKind) {
    let depth = kind.arena_depth();
    let rules = kind.rules();
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), 150.0),
        egui::Sense::hover(),
    );
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 10.0, theme::INVERSE_SURFACE);
    p.rect_stroke(
        rect,
        10.0,
        egui::Stroke::new(1.0, theme::OUTLINE_VARIANT),
        egui::StrokeKind::Inside,
    );

    let inner = rect.shrink2(egui::vec2(20.0, 18.0));
    let z_min = depth.arena_bounds_min[2].min(-36.0);
    let z_max = depth.arena_bounds_max[2].max(6.0);
    let x_half = depth.arena_bounds_max[0].abs().max(14.0);
    let map_pt = |wx: f32, wz: f32| {
        let tx = ((z_max - wz) / (z_max - z_min).max(1.0)).clamp(0.0, 1.0);
        let ty = 0.5 + (wx / (2.0 * x_half)).clamp(-0.48, 0.48);
        egui::pos2(
            inner.left() + tx * inner.width(),
            inner.top() + ty * inner.height(),
        )
    };

    // Arena boundary rectangle
    let a0 = map_pt(depth.arena_bounds_min[0], depth.arena_bounds_max[2]);
    let a1 = map_pt(depth.arena_bounds_max[0], depth.arena_bounds_min[2]);
    let arena_rect = egui::Rect::from_two_pos(a0, a1);
    p.rect_stroke(
        arena_rect,
        4.0,
        egui::Stroke::new(1.2, theme::OUTLINE_VARIANT),
        egui::StrokeKind::Inside,
    );

    // Target Z-depth band
    let d_far = depth.depth_range_m[0] as f32;
    let d_near = depth.depth_range_m[1] as f32;
    let band_l = map_pt(depth.arena_bounds_min[0] * 0.6, d_near).x;
    let band_r = map_pt(depth.arena_bounds_max[0] * 0.6, d_far).x;
    let band_rect = egui::Rect::from_min_max(
        egui::pos2(band_l.min(band_r), arena_rect.top() + 8.0),
        egui::pos2(
            (band_l.max(band_r)).max(band_l.min(band_r) + 4.0),
            arena_rect.bottom() - 8.0,
        ),
    );
    p.rect_filled(band_rect, 3.0, theme::SURFACE_VARIANT);

    // Camera origin & sightline to nominal distance
    let eye = map_pt(0.0, 0.0);
    let nom = map_pt(0.0, -(depth.nominal_distance_m as f32));
    p.line_segment([eye, nom], egui::Stroke::new(1.2, theme::SECONDARY));
    p.circle_filled(eye, 5.0, theme::SECONDARY);
    p.circle_filled(
        nom,
        (rules.target_radius as f32 * 16.0).clamp(4.0, 12.0),
        theme::category_color(kind.category()),
    );

    p.text(
        egui::pos2(rect.left() + 12.0, rect.top() + 8.0),
        egui::Align2::LEFT_TOP,
        format!(
            "TOP-DOWN ARENA BOUNDS: X[{:.0}, {:.0}]m  Z[{:.0}, {:.0}]m",
            depth.arena_bounds_min[0],
            depth.arena_bounds_max[0],
            depth.arena_bounds_min[2],
            depth.arena_bounds_max[2],
        ),
        egui::FontId::monospace(10.5),
        theme::ON_SURFACE_VARIANT,
    );
    p.text(
        egui::pos2(rect.right() - 12.0, rect.bottom() - 8.0),
        egui::Align2::RIGHT_BOTTOM,
        format!("Nominal {:.1}m", depth.nominal_distance_m),
        egui::FontId::monospace(10.5),
        theme::PRIMARY,
    );
}

fn draw_crosshair_page(ui: &mut egui::Ui, d: &mut UiDrawContext<'_>) {
    let total_w = ui.available_width();
    let gap = 18.0;
    let left_w = ((total_w - gap) * 0.42).max(260.0);
    let right_w = (total_w - gap - left_w).max(300.0);

    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(left_w, 0.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                calibre_card(ui, |ui| {
                    ui.label(theme::headline_md("Crosshair Preview"));
                    ui.label(theme::body_sm(
                        "Live reticle contrast preview over Calibre target.",
                    ));
                    ui.add_space(10.0);
                    draw_crosshair_preview(
                        ui,
                        *d.crosshair_builder,
                        egui::vec2(ui.available_width(), 240.0),
                        true,
                    );
                });
            },
        );
        ui.add_space(gap);
        ui.allocate_ui_with_layout(
            egui::vec2(right_w, 0.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                calibre_card(ui, |ui| {
                    ui.label(theme::headline_md("Reticle & Arena Cosmetics"));
                    ui.add_space(8.0);
                    draw_settings_visuals_tab(ui, d);
                });
            },
        );
    });
}

fn draw_settings_content(
    ui: &mut egui::Ui,
    d: &mut UiDrawContext<'_>,
    from_pause: bool,
    res: &mut UiFrameResult,
) {
    let finder_locked = d.ui_state.finder_session.is_some();
    if finder_locked {
        egui::Frame::new()
            .fill(theme::SURFACE_VARIANT)
            .stroke(egui::Stroke::new(1.0, theme::PRIMARY))
            .corner_radius(10.0)
            .inner_margin(12.0)
            .show(ui, |ui| {
                ui.label(
                    theme::label_md(
                        "Sensitivity, time limit, and Reset Defaults are locked during active AI Sensitivity Finder calibration.",
                    )
                    .color(theme::PRIMARY),
                );
            });
        ui.add_space(12.0);
    }

    let total_w = ui.available_width();
    let gap = 18.0;
    let col_w = ((total_w - gap) * 0.5).max(280.0);

    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(col_w, 0.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                calibre_card(ui, |ui| {
                    ui.label(theme::headline_md(if from_pause {
                        "Sensitivity & Game (Paused)"
                    } else {
                        "Sensitivity & Game"
                    }));
                    ui.add_space(8.0);
                    draw_settings_sens_tab(ui, d, res);
                });
            },
        );
        ui.add_space(gap);
        ui.allocate_ui_with_layout(
            egui::vec2(col_w, 0.0),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                calibre_card(ui, |ui| {
                    ui.label(theme::headline_md("Audio, Timer & Performance"));
                    ui.add_space(8.0);
                    draw_settings_audio_timer_tab(ui, d, res);
                });
                ui.add_space(12.0);
                calibre_card(ui, |ui| {
                    ui.label(theme::mono_md(format!(
                        "Conv: {:.5}  |  App X/Y: {:.4}/{:.4}  |  {:.2} cm/360°",
                        d.sens_cfg.conversion_factor(),
                        d.sens_cfg.app_sensitivity_x(),
                        d.sens_cfg.app_sensitivity_y(),
                        d.sens_cfg.cm_per_360(),
                    )));
                    ui.add_space(10.0);
                    ui.horizontal(|ui| {
                        let back_label = if from_pause { "Back to Pause" } else { "Back" };
                        if secondary_pill_button(ui, back_label).clicked() {
                            res.action = Some(UiAction::BackFromSettings);
                        }
                        ui.add_enabled_ui(!finder_locked, |ui| {
                            if secondary_pill_button(ui, "Reset Defaults").clicked() {
                                res.action = Some(UiAction::ResetDefaults);
                            }
                        });
                    });
                });
            },
        );
    });
}

fn draw_active_hud(ctx: &egui::Context, d: &UiDrawContext<'_>, countdown: Option<f64>) {
    let stats = d.stats;
    let remaining = (stats.duration_secs - stats.elapsed_secs).max(0.0);
    let time_ratio = if stats.duration_secs > 0.0 {
        (remaining / stats.duration_secs).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    let vram_mb = d.hud_vram.total_bytes as f64 / (1024.0 * 1024.0);
    let ram_mb = d.hud_mem.working_set_bytes as f64 / (1024.0 * 1024.0);
    let sx = d.sens_cfg.effective_sens_x();
    let sy = d.sens_cfg.effective_sens_y();
    let sens_str = if (sx - sy).abs() < 1e-6 {
        format!("{:.3}", sx)
    } else {
        format!("{:.3}/{:.3}", sx, sy)
    };
    let ads_badge = if d.ads_active && d.sens_cfg.ads.enabled {
        format!("  |  [ADS {:.0}°]", d.sens_cfg.ads.zoom_fov_deg)
    } else {
        String::new()
    };
    let rand_badge = if d.sens_cfg.randomizer.enabled {
        format!("  |  [RAND x{:.2}]", d.rand_mult)
    } else {
        String::new()
    };
    let audio_badge = if d.audio_cfg.enabled {
        "Audio ON"
    } else {
        "Audio OFF"
    };

    let mode_tag = if let Some(finder) = &d.ui_state.finder_session {
        format!(
            "AI Sens Finder · Round {} ({}) · {:.0}% conf ({})",
            finder.current_round + 1,
            finder.phase().label(),
            finder.confidence_pct(),
            d.scenario_cfg.kind.display_name()
        )
    } else if d.ui_state.selected_modes.len() > 1 {
        format!(
            "Mode {}/{}: {}",
            d.ui_state.playlist_index + 1,
            d.ui_state.selected_modes.len(),
            d.scenario_cfg.kind.display_name()
        )
    } else {
        d.scenario_cfg.kind.display_name().to_string()
    };

    let hud_bg = egui::Color32::from_rgba_unmultiplied(
        theme::SURFACE_DIM.r(),
        theme::SURFACE_DIM.g(),
        theme::SURFACE_DIM.b(),
        210,
    );

    // Top-left sensitivity & engine telemetry bar (non-interactable!)
    egui::Area::new(egui::Id::unique("aim_active_hud_meta"))
        .interactable(false)
        .fixed_pos(egui::pos2(14.0, 14.0))
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(hud_bg)
                .stroke(egui::Stroke::new(1.0, theme::OUTLINE_VARIANT))
                .inner_margin(egui::Margin::same(10))
                .corner_radius(10.0)
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(format!(
                            "{}  |  sens {} (x{:.3})  |  {:.0} DPI  |  {:.2} cm/360{}{}",
                            d.sens_cfg.game.display_name(),
                            sens_str,
                            d.sens_cfg.conversion_factor(),
                            d.sens_cfg.dpi,
                            d.sens_cfg.cm_per_360(),
                            ads_badge,
                            rand_badge,
                        ))
                        .color(theme::ON_SURFACE)
                        .size(12.5),
                    );
                    ui.label(
                        egui::RichText::new(format!(
                            "{}  |  {}  |  {:.0} FPS ({:.2} ms)  |  VRAM {:.1} MB  |  RAM {:.1} MB  |  {}",
                            mode_tag,
                            d.present_label,
                            d.hud_summary.fps,
                            d.hud_summary.mean_frame_ms,
                            vram_mb,
                            ram_mb,
                            audio_badge,
                        ))
                        .color(theme::SECONDARY)
                        .size(12.0),
                    );
                });
        });

    // Top-center live Score, Accuracy, Time Limit & Progress bar (non-interactable!)
    egui::Area::new(egui::Id::unique("aim_active_hud_scoreboard"))
        .interactable(false)
        .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 14.0))
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(hud_bg)
                .stroke(egui::Stroke::new(1.0, theme::OUTLINE_VARIANT))
                .inner_margin(egui::Margin::symmetric(18, 8))
                .corner_radius(10.0)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let time_color = if countdown.is_some() {
                            theme::TERTIARY
                        } else if remaining <= 5.0 {
                            theme::ERROR
                        } else {
                            theme::ON_SURFACE
                        };
                        ui.label(
                            egui::RichText::new(format!("Score: {}", stats.score))
                                .color(theme::SUCCESS)
                                .size(17.0)
                                .strong(),
                        );
                        ui.separator();
                        ui.label(
                            egui::RichText::new(format!(
                                "Accuracy: {:.1}% ({}/{})",
                                stats.accuracy_pct, stats.hits, stats.shots
                            ))
                            .color(theme::PRIMARY)
                            .size(17.0)
                            .strong(),
                        );
                        ui.separator();
                        ui.label(
                            egui::RichText::new(format!(
                                "Time: {:.1}s / {:.0}s",
                                remaining, stats.duration_secs
                            ))
                            .color(time_color)
                            .size(17.0)
                            .strong(),
                        );
                    });
                    ui.add(
                        egui::ProgressBar::new(time_ratio)
                            .desired_width(390.0)
                            .desired_height(5.0)
                            .fill(theme::PRIMARY),
                    );
                    ui.horizontal(|ui| {
                        ui.label(
                            egui::RichText::new(format!(
                                "Kills: {} (HS {})  |  Streak: {}  |  ESC: Pause",
                                stats.kill_total, stats.headshots, stats.streak
                            ))
                            .color(theme::ON_SURFACE_VARIANT)
                            .size(12.0),
                        );
                        if countdown.is_none()
                            && d.scenario_cfg.kind.is_tracking()
                            && !d.left_mouse_held
                        {
                            ui.label(
                                egui::RichText::new("  |  Hold Left Click to track")
                                    .color(theme::PRIMARY)
                                    .size(12.0)
                                    .strong(),
                            );
                        }
                    });
                });
        });
}

fn draw_countdown_overlay(ctx: &egui::Context, d: &UiDrawContext<'_>, remaining_secs: f64) {
    let digit = remaining_secs.ceil().max(1.0) as u32;
    let subtitle = if let Some(finder) = &d.ui_state.finder_session {
        format!(
            "AI Sens Finder · Round {} ({}) · {:.0}% conf  |  {}  |  Sens {:.3} ({:.1} cm/360°)",
            finder.current_round + 1,
            finder.phase().label(),
            finder.confidence_pct(),
            d.scenario_cfg.kind.display_name(),
            d.sens_cfg.in_game_sens,
            d.sens_cfg.cm_per_360(),
        )
    } else if d.ui_state.selected_modes.len() > 1 {
        format!(
            "Mode {}/{}: {}  |  Time Limit: {:.0}s",
            d.ui_state.playlist_index + 1,
            d.ui_state.selected_modes.len(),
            d.scenario_cfg.kind.display_name(),
            d.scenario_cfg.duration_secs,
        )
    } else {
        format!(
            "{}  |  Time Limit: {:.0}s  |  {:.2} cm/360°",
            d.scenario_cfg.kind.display_name(),
            d.scenario_cfg.duration_secs,
            d.sens_cfg.cm_per_360(),
        )
    };

    egui::Window::new("countdown_overlay")
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .frame(
            egui::Frame::new()
                .fill(egui::Color32::from_rgba_unmultiplied(0x1A, 0x1B, 0x19, 230))
                .stroke(egui::Stroke::new(1.0, theme::OUTLINE_VARIANT))
                .inner_margin(egui::Margin::symmetric(36, 24))
                .corner_radius(12.0),
        )
        .show(ctx, |ui| {
            ui.vertical_centered(|ui| {
                ui.label(theme::label_sm("GET READY").color(theme::PRIMARY));
                ui.add_space(4.0);
                ui.label(
                    egui::RichText::new(format!("{digit}"))
                        .color(theme::ON_SURFACE)
                        .size(72.0)
                        .strong(),
                );
                ui.add_space(4.0);
                ui.label(theme::body_md(subtitle));
                ui.add_space(4.0);
                ui.label(theme::body_sm("ESC to Pause"));
            });
        });
}

fn draw_settings_sens_tab(ui: &mut egui::Ui, d: &mut UiDrawContext<'_>, res: &mut UiFrameResult) {
    ui.add_enabled_ui(d.ui_state.finder_session.is_none(), |ui| {
        egui::Grid::new("settings_gameplay_grid")
            .num_columns(2)
            .spacing([14.0, 6.0])
            .show(ui, |ui| {
                ui.label("Game Preset");
                let current_name = GameId::ALL_PRESETS[*d.selected_game_idx].display_name();
                egui::ComboBox::from_id_salt("settings_game_preset")
                    .selected_text(current_name)
                    .show_ui(ui, |ui| {
                        for (idx, preset) in GameId::ALL_PRESETS.iter().enumerate() {
                            if ui
                                .selectable_value(d.selected_game_idx, idx, preset.display_name())
                                .clicked()
                            {
                                d.sens_cfg.game = match preset {
                                    GameId::RainbowSixSiege { .. } => GameId::RainbowSixSiege {
                                        multiplier: *d.r6_mult,
                                    },
                                    other => *other,
                                };
                                res.sens_changed = true;
                            }
                        }
                    });
                ui.end_row();

                ui.label("Base Sens");
                if ui
                    .add(
                        egui::DragValue::new(&mut d.sens_cfg.in_game_sens)
                            .range(0.001..=100.0)
                            .speed(0.01),
                    )
                    .changed()
                {
                    res.sens_changed = true;
                }
                ui.end_row();

                ui.label("Sens X / Y");
                ui.horizontal(|ui| {
                    let mut sx = d.sens_cfg.effective_sens_x();
                    let mut sy = d.sens_cfg.effective_sens_y();
                    if ui
                        .add(
                            egui::DragValue::new(&mut sx)
                                .prefix("X: ")
                                .range(0.001..=100.0)
                                .speed(0.01),
                        )
                        .changed()
                    {
                        d.sens_cfg.sens_x = Some(sx);
                        res.sens_changed = true;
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
                        d.sens_cfg.sens_y = Some(sy);
                        res.sens_changed = true;
                    }
                    if ui.button("Sync").clicked() {
                        d.sens_cfg.sens_x = None;
                        d.sens_cfg.sens_y = None;
                        res.sens_changed = true;
                    }
                });
                ui.end_row();

                if matches!(d.sens_cfg.game, GameId::RainbowSixSiege { .. }) {
                    ui.label("R6S Multiplier");
                    if ui
                        .add(
                            egui::DragValue::new(d.r6_mult)
                                .range(0.0001..=1.0)
                                .speed(0.0001),
                        )
                        .changed()
                    {
                        d.sens_cfg.game = GameId::RainbowSixSiege {
                            multiplier: *d.r6_mult,
                        };
                        res.sens_changed = true;
                    }
                    ui.end_row();
                }

                ui.label("Mouse DPI");
                if ui
                    .add(
                        egui::DragValue::new(&mut d.sens_cfg.dpi)
                            .range(100.0..=16000.0)
                            .speed(10.0),
                    )
                    .changed()
                {
                    res.sens_changed = true;
                }
                ui.end_row();

                ui.label("FOV (16:9 Horiz / Vert)");
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::DragValue::new(&mut d.sens_cfg.fov_deg)
                                .range(40.0..=150.0)
                                .speed(0.5),
                        )
                        .changed()
                    {
                        res.sens_changed = true;
                    }
                    ui.label(format!("V-FOV: {:.2}°", d.sens_cfg.vertical_fov_deg()));
                });
                ui.end_row();

                ui.label("Invert Y");
                if ui.checkbox(&mut d.sens_cfg.invert_y, "").changed() {
                    res.sens_changed = true;
                }
                ui.end_row();

                ui.label("ADS (RMB Toggle)");
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .checkbox(&mut d.sens_cfg.ads.enabled, "Enabled")
                        .changed()
                    {
                        res.sens_changed = true;
                    }
                    if ui
                        .add(
                            egui::DragValue::new(&mut d.sens_cfg.ads.zoom_fov_deg)
                                .prefix("Zoom FOV: ")
                                .range(20.0..=140.0)
                                .speed(0.5),
                        )
                        .changed()
                    {
                        res.sens_changed = true;
                    }
                    if ui
                        .checkbox(&mut d.sens_cfg.ads.focal_length_scaling, "Focal Scale")
                        .changed()
                    {
                        res.sens_changed = true;
                    }
                });
                ui.end_row();

                ui.label("ADS Mult / X / Y");
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add(
                            egui::DragValue::new(&mut d.sens_cfg.ads.ads_multiplier)
                                .prefix("Mult: ")
                                .range(0.05..=5.0)
                                .speed(0.01),
                        )
                        .changed()
                    {
                        res.sens_changed = true;
                    }
                    let mut ax = d
                        .sens_cfg
                        .ads
                        .ads_sens_x
                        .unwrap_or_else(|| d.sens_cfg.effective_sens_x());
                    let mut ay = d
                        .sens_cfg
                        .ads
                        .ads_sens_y
                        .unwrap_or_else(|| d.sens_cfg.effective_sens_y());
                    if ui
                        .add(
                            egui::DragValue::new(&mut ax)
                                .prefix("X: ")
                                .range(0.001..=100.0)
                                .speed(0.01),
                        )
                        .changed()
                    {
                        d.sens_cfg.ads.ads_sens_x = Some(ax);
                        res.sens_changed = true;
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
                        d.sens_cfg.ads.ads_sens_y = Some(ay);
                        res.sens_changed = true;
                    }
                });
                ui.end_row();

                ui.label("Sens Randomizer");
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .checkbox(&mut d.sens_cfg.randomizer.enabled, "Active")
                        .changed()
                    {
                        res.rand_changed = true;
                    }
                    if ui
                        .add(
                            egui::DragValue::new(&mut d.sens_cfg.randomizer.std_dev)
                                .prefix("SD: ")
                                .range(0.0..=1.0)
                                .speed(0.01),
                        )
                        .changed()
                    {
                        res.rand_changed = true;
                    }
                    if ui
                        .add(
                            egui::DragValue::new(&mut d.sens_cfg.randomizer.interval_secs)
                                .prefix("Int(s): ")
                                .range(0.1..=30.0)
                                .speed(0.1),
                        )
                        .changed()
                    {
                        res.rand_changed = true;
                    }
                });
                ui.end_row();

                ui.label("Randomizer Bounds");
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::DragValue::new(&mut d.sens_cfg.randomizer.min_multiplier)
                                .prefix("Min: ")
                                .range(0.1..=2.0)
                                .speed(0.02),
                        )
                        .changed()
                    {
                        if d.sens_cfg.randomizer.max_multiplier
                            < d.sens_cfg.randomizer.min_multiplier
                        {
                            d.sens_cfg.randomizer.max_multiplier =
                                d.sens_cfg.randomizer.min_multiplier;
                        }
                        res.rand_changed = true;
                    }
                    if ui
                        .add(
                            egui::DragValue::new(&mut d.sens_cfg.randomizer.max_multiplier)
                                .prefix("Max: ")
                                .range(0.1..=5.0)
                                .speed(0.02),
                        )
                        .changed()
                    {
                        if d.sens_cfg.randomizer.max_multiplier
                            < d.sens_cfg.randomizer.min_multiplier
                        {
                            d.sens_cfg.randomizer.min_multiplier =
                                d.sens_cfg.randomizer.max_multiplier;
                        }
                        res.rand_changed = true;
                    }
                });
                ui.end_row();
            });
    });
}

fn draw_settings_visuals_tab(ui: &mut egui::Ui, d: &mut UiDrawContext<'_>) {
    egui::Grid::new("settings_visuals_grid")
        .num_columns(2)
        .spacing([14.0, 6.0])
        .show(ui, |ui| {
            ui.label("Crosshair Dot / Size");
            ui.horizontal(|ui| {
                ui.checkbox(&mut d.crosshair_builder.dot, "Dot");
                ui.add(
                    egui::DragValue::new(&mut d.crosshair_builder.dot_size_px)
                        .range(0.5..=24.0)
                        .speed(0.25),
                );
            });
            ui.end_row();

            ui.label("Crosshair Arms (L/T/G)");
            ui.horizontal(|ui| {
                ui.add(
                    egui::DragValue::new(&mut d.crosshair_builder.length_px)
                        .prefix("L: ")
                        .range(0.0..=40.0)
                        .speed(0.25),
                );
                ui.add(
                    egui::DragValue::new(&mut d.crosshair_builder.thickness_px)
                        .prefix("T: ")
                        .range(1.0..=16.0)
                        .speed(0.25),
                );
                ui.add(
                    egui::DragValue::new(&mut d.crosshair_builder.center_gap_px)
                        .prefix("G: ")
                        .range(0.0..=32.0)
                        .speed(0.25),
                );
            });
            ui.end_row();

            ui.label("Circle Radius / Outline");
            ui.horizontal(|ui| {
                ui.add(
                    egui::DragValue::new(&mut d.crosshair_builder.circle_radius_px)
                        .prefix("R: ")
                        .range(0.0..=64.0)
                        .speed(0.5),
                );
                ui.add(
                    egui::DragValue::new(&mut d.crosshair_builder.outline_opacity)
                        .prefix("Out: ")
                        .range(0.0..=1.0)
                        .speed(0.02),
                );
            });
            ui.end_row();

            ui.label("Crosshair RGBA");
            ui.color_edit_button_rgba_unmultiplied(&mut d.crosshair_builder.color);
            ui.end_row();

            ui.label("Target / Hit / Miss Colors");
            ui.horizontal(|ui| {
                ui.color_edit_button_rgba_unmultiplied(&mut d.cosmetics.target_color);
                ui.color_edit_button_rgba_unmultiplied(&mut d.cosmetics.hit_target_color);
                ui.color_edit_button_rgba_unmultiplied(&mut d.cosmetics.miss_target_color);
            });
            ui.end_row();

            ui.label("Metallic / Smoothness");
            ui.horizontal(|ui| {
                ui.add(
                    egui::DragValue::new(&mut d.cosmetics.target_metallic)
                        .prefix("Met: ")
                        .range(0.0..=1.0)
                        .speed(0.02),
                );
                ui.add(
                    egui::DragValue::new(&mut d.cosmetics.target_smoothness)
                        .prefix("Sm: ")
                        .range(0.0..=1.0)
                        .speed(0.02),
                );
            });
            ui.end_row();

            ui.label("Healthbar Scale / Opacity");
            ui.horizontal(|ui| {
                ui.add(
                    egui::DragValue::new(&mut d.cosmetics.healthbar_scale)
                        .prefix("Scale: ")
                        .range(0.0..=3.0)
                        .speed(0.05),
                );
                ui.add(
                    egui::DragValue::new(&mut d.cosmetics.healthbar_opacity)
                        .prefix("Op: ")
                        .range(0.0..=1.0)
                        .speed(0.02),
                );
            });
            ui.end_row();

            ui.label("Arena Tile (Flr/Wall) & Fog");
            ui.horizontal(|ui| {
                ui.add(
                    egui::DragValue::new(&mut d.cosmetics.floor_tint[3])
                        .prefix("Flr: ")
                        .range(0.1..=2.0)
                        .speed(0.05),
                );
                ui.add(
                    egui::DragValue::new(&mut d.cosmetics.wall_tint[3])
                        .prefix("Wall: ")
                        .range(0.1..=2.0)
                        .speed(0.05),
                );
                ui.add(
                    egui::DragValue::new(&mut d.cosmetics.sky_tint[3])
                        .prefix("Fog: ")
                        .range(0.0..=2.0)
                        .speed(0.05),
                );
            });
            ui.end_row();
        });
}

fn draw_settings_audio_timer_tab(
    ui: &mut egui::Ui,
    d: &mut UiDrawContext<'_>,
    res: &mut UiFrameResult,
) {
    egui::Grid::new("settings_latency_grid")
        .num_columns(2)
        .spacing([14.0, 6.0])
        .show(ui, |ui| {
            ui.label("Pre-Round Countdown (s)");
            ui.horizontal(|ui| {
                ui.add(
                    egui::DragValue::new(&mut d.ui_state.countdown_secs)
                        .range(0.0..=10.0)
                        .speed(0.5)
                        .suffix("s"),
                );
                for preset in [0.0, 3.0, 5.0] {
                    if ui.small_button(format!("{preset:.0}s")).clicked() {
                        d.ui_state.countdown_secs = preset;
                    }
                }
            });
            ui.end_row();

            ui.label("Default Time Limit (s)");
            ui.add_enabled(
                d.ui_state.finder_session.is_none(),
                egui::DragValue::new(&mut d.scenario_cfg.duration_secs)
                    .range(5.0..=300.0)
                    .speed(1.0)
                    .suffix("s"),
            );
            ui.end_row();

            ui.label("Present Mode");
            ui.label(d.present_label);
            ui.end_row();

            ui.label("Max Queued Frames (1..=3)");
            if ui
                .add(
                    egui::DragValue::new(&mut d.render_options.max_queued_frames)
                        .range(1..=3)
                        .speed(1),
                )
                .changed()
            {
                res.render_opts_changed = true;
            }
            ui.end_row();

            ui.label("FPS Limit (0 = uncapped)");
            ui.add(
                egui::DragValue::new(&mut d.render_options.fps_limit)
                    .range(0..=1000)
                    .speed(5),
            );
            ui.end_row();

            ui.label("Post-Processing FX");
            if ui
                .checkbox(
                    &mut d.render_options.post_processing_fx,
                    "Enable subtle vignette/contrast",
                )
                .changed()
            {
                res.render_opts_changed = true;
            }
            ui.end_row();

            ui.label("Audio Hit & Countdown Feedback");
            if ui.checkbox(&mut d.audio_cfg.enabled, "Enabled").changed() {
                res.audio_changed = true;
            }
            ui.end_row();

            ui.label("Hit Sound Cooldown (ms)");
            let mut cd_ms = d.audio_cfg.hit_sound_cooldown_secs * 1000.0;
            if ui
                .add(
                    egui::DragValue::new(&mut cd_ms)
                        .range(0.0..=500.0)
                        .speed(1.0),
                )
                .changed()
            {
                d.audio_cfg.hit_sound_cooldown_secs = cd_ms / 1000.0;
                res.audio_changed = true;
            }
            ui.end_row();

            ui.label("Streak Pitch Scaling");
            if ui
                .checkbox(&mut d.audio_cfg.pitch_scaling, "Scale pitch by streak")
                .changed()
            {
                res.audio_changed = true;
            }
            ui.end_row();
        });
}

fn draw_pause_menu(ctx: &egui::Context, d: &UiDrawContext<'_>, res: &mut UiFrameResult) {
    egui::Window::new("Paused (ESC to Resume)")
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .collapsible(false)
        .resizable(false)
        .default_width(360.0)
        .frame(
            egui::Frame::new()
                .fill(theme::SURFACE_CONTAINER_LOWEST)
                .stroke(egui::Stroke::new(1.0, theme::OUTLINE_VARIANT))
                .corner_radius(12.0)
                .inner_margin(20.0),
        )
        .show(ctx, |ui| {
            ui.vertical_centered_justified(|ui| {
                ui.label(theme::headline_sm("Paused"));
                ui.label(theme::body_sm(format!(
                    "Active: {}  |  Score {}  |  Acc {:.1}%",
                    d.scenario_cfg.kind.display_name(),
                    d.stats.score,
                    d.stats.accuracy_pct,
                )));
                ui.add_space(10.0);
                if primary_pill_button(ui, "Resume").clicked() {
                    res.action = Some(UiAction::Resume);
                }
                if secondary_pill_button(ui, "Restart Round").clicked() {
                    res.action = Some(UiAction::RestartRound);
                }
                if secondary_pill_button(ui, "Settings").clicked() {
                    res.action = Some(UiAction::OpenSettings { from_pause: true });
                }
                if secondary_pill_button(ui, "Back to Main Menu").clicked() {
                    res.action = Some(UiAction::BackToMainMenu);
                }
                if secondary_pill_button(ui, "Quit").clicked() {
                    res.action = Some(UiAction::Quit);
                }
            });
        });
}

fn draw_scorecard_details(
    ui: &mut egui::Ui,
    kind: ScenarioKind,
    stats: SessionStats,
    scorecard: ScorecardMetrics,
    hud_summary: LatencySummary,
    hud_vram: VramStats,
    hud_mem: aim_render::ProcessMemoryStats,
) {
    ui.label(theme::mono_md(format!(
        "Score: {}  |  Accuracy: {:.2}% ({} hits / {} misses / {} shots)",
        stats.score, stats.accuracy_pct, stats.hits, stats.misses, stats.shots
    )));
    ui.label(theme::body_md(format!(
        "Kills: {} ({:.2} KPS, TTK {:.1} ms)  |  Headshots: {}  |  Bodyshots: {}  |  Best Streak: {}",
        scorecard.kill_total,
        scorecard.kills_per_sec,
        scorecard.time_per_kill_ms,
        scorecard.headshots,
        scorecard.bodyshots,
        stats.best_streak
    )));
    ui.label(theme::body_sm(format!(
        "Flick Error: {} samples | Undershoot: {} | On-Target: {} | Overshoot: {} | Mean Err: {:.2}°",
        scorecard.flick_error.sample_count,
        scorecard.flick_error.undershoots,
        scorecard.flick_error.on_targets,
        scorecard.flick_error.overshoots,
        scorecard.flick_error.mean_error_deg
    )));
    ui.label(theme::body_sm(format!(
        "8-Sector Acc (%): R {:.0} UR {:.0} U {:.0} UL {:.0} L {:.0} DL {:.0} D {:.0} DR {:.0}",
        scorecard.acc_sectors[0],
        scorecard.acc_sectors[1],
        scorecard.acc_sectors[2],
        scorecard.acc_sectors[3],
        scorecard.acc_sectors[4],
        scorecard.acc_sectors[5],
        scorecard.acc_sectors[6],
        scorecard.acc_sectors[7],
    )));
    if kind.is_tracking() {
        ui.label(theme::body_sm(format!(
            "Tracking: OTR {:.1}% | Avg On/Off {:.0}/{:.0} ms | Max On/Off {:.0}/{:.0} ms | Smoothness {:.2}",
            scorecard.tracking.otr * 100.0,
            scorecard.tracking.avg_time_on_ms,
            scorecard.tracking.avg_time_off_ms,
            scorecard.tracking.max_time_on_ms,
            scorecard.tracking.max_time_off_ms,
            scorecard.tracking.smoothness
        )));
    }
    ui.separator();
    ui.label(theme::label_sm(format!(
        "Frame Pacing: {:.1} FPS | mean {:.2} ms | p99 {:.2} ms | Input p99: {:.2} us | VRAM {:.1} MB | RAM {:.1} MB",
        hud_summary.fps,
        hud_summary.mean_frame_ms,
        hud_summary.p99_frame_ms,
        hud_summary.input_proc_p99_us,
        hud_vram.total_bytes as f64 / (1024.0 * 1024.0),
        hud_mem.working_set_bytes as f64 / (1024.0 * 1024.0),
    )));
}

fn draw_round_complete(ctx: &egui::Context, d: &UiDrawContext<'_>, res: &mut UiFrameResult) {
    let cur_idx = d.ui_state.playlist_index;
    let total = d.ui_state.selected_modes.len();
    let next_name = d
        .ui_state
        .selected_modes
        .get(cur_idx + 1)
        .map(|&k| k.display_name())
        .unwrap_or("Next");

    egui::Window::new(format!(
        "Mode {}/{} Complete — {}",
        cur_idx + 1,
        total,
        d.scenario_cfg.kind.display_name()
    ))
    .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
    .collapsible(false)
    .resizable(false)
    .default_width(620.0)
    .frame(
        egui::Frame::new()
            .fill(theme::SURFACE_CONTAINER_LOWEST)
            .stroke(egui::Stroke::new(1.0, theme::OUTLINE_VARIANT))
            .corner_radius(12.0)
            .inner_margin(20.0),
    )
    .show(ctx, |ui| {
        draw_scorecard_details(
            ui,
            d.scenario_cfg.kind,
            d.stats,
            d.scorecard,
            d.hud_summary,
            d.hud_vram,
            d.hud_mem,
        );
        ui.separator();
        ui.horizontal(|ui| {
            if primary_pill_button(ui, &format!("Next Mode: {next_name}")).clicked() {
                res.action = Some(UiAction::NextPlaylistMode);
            }
            if secondary_pill_button(ui, "Replay This Mode").clicked() {
                res.action = Some(UiAction::ReplayPlaylistMode);
            }
            if secondary_pill_button(ui, "Back to Main Menu").clicked() {
                res.action = Some(UiAction::BackToMainMenu);
            }
        });
    });
}

fn draw_playlist_complete(ctx: &egui::Context, d: &UiDrawContext<'_>, res: &mut UiFrameResult) {
    let multi = d.ui_state.playlist_results.len() > 1;
    let title = if multi {
        format!(
            "Playlist Complete ({} Modes)",
            d.ui_state.playlist_results.len()
        )
    } else {
        format!("Scenario Complete — {}", d.scenario_cfg.kind.display_name())
    };

    egui::Window::new(title)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .collapsible(false)
        .resizable(false)
        .default_width(650.0)
        .frame(
            egui::Frame::new()
                .fill(theme::SURFACE_CONTAINER_LOWEST)
                .stroke(egui::Stroke::new(1.0, theme::OUTLINE_VARIANT))
                .corner_radius(12.0)
                .inner_margin(20.0),
        )
        .show(ctx, |ui| {
            if multi {
                let (total_score, total_hits, total_shots, overall_acc) =
                    d.ui_state.playlist_totals();
                ui.label(theme::headline_sm(format!(
                    "Total Score: {}  |  Overall Accuracy: {:.2}% ({}/{})",
                    total_score, overall_acc, total_hits, total_shots
                )));
                ui.separator();
                egui::Grid::new("playlist_results_grid")
                    .num_columns(6)
                    .spacing([14.0, 4.0])
                    .show(ui, |ui| {
                        ui.label(theme::label_sm("MODE"));
                        ui.label(theme::label_sm("SCORE"));
                        ui.label(theme::label_sm("ACCURACY"));
                        ui.label(theme::label_sm("KILLS / OTR"));
                        ui.label(theme::label_sm("FPS"));
                        ui.label(theme::label_sm("CM/360°"));
                        ui.end_row();
                        for rec in &d.ui_state.playlist_results {
                            ui.label(rec.kind.display_name());
                            ui.label(theme::mono_md(format!("{}", rec.stats.score)));
                            ui.label(format!(
                                "{:.1}% ({}/{})",
                                rec.stats.accuracy_pct, rec.stats.hits, rec.stats.shots
                            ));
                            if rec.kind.is_tracking() {
                                ui.label(format!("{:.1}% OTR", rec.scorecard.tracking.otr * 100.0));
                            } else {
                                ui.label(format!(
                                    "{} ({:.2} KPS)",
                                    rec.stats.kill_total, rec.stats.kills_per_sec
                                ));
                            }
                            ui.label(format!("{:.0}", rec.mean_fps));
                            ui.label(format!("{:.1} cm", rec.cm_per_360));
                            ui.end_row();
                        }
                    });
                ui.separator();
            } else {
                egui::ScrollArea::vertical()
                    .id_salt("single_complete_scroll")
                    .max_height(400.0)
                    .show(ui, |ui| {
                        draw_scorecard_details(
                            ui,
                            d.scenario_cfg.kind,
                            d.stats,
                            d.scorecard,
                            d.hud_summary,
                            d.hud_vram,
                            d.hud_mem,
                        );
                    });
                ui.separator();
            }

            ui.horizontal(|ui| {
                let replay_label = if multi {
                    "Play Playlist Again"
                } else {
                    "Restart"
                };
                if primary_pill_button(ui, replay_label).clicked() {
                    res.action = Some(UiAction::StartPlaylist);
                }
                if secondary_pill_button(ui, "Back to Main Menu").clicked() {
                    res.action = Some(UiAction::BackToMainMenu);
                }
                if secondary_pill_button(ui, "Quit").clicked() {
                    res.action = Some(UiAction::Quit);
                }
            });
        });
}

fn draw_sens_finder_setup(ui: &mut egui::Ui, d: &mut UiDrawContext<'_>, res: &mut UiFrameResult) {
    calibre_card(ui, |ui| {
        ui.horizontal(|ui| {
            egui::Frame::new()
                .fill(theme::SURFACE_VARIANT)
                .corner_radius(12.0)
                .inner_margin(egui::Margin::symmetric(8, 3))
                .show(ui, |ui| {
                    ui.label(theme::label_sm("TWO-PHASE AI CALIBRATION"));
                });
        });
        ui.add_space(6.0);
        ui.label(theme::headline_lg("AI Sensitivity Finder"));
        ui.label(
            theme::body_md(
                "Automatically cycles across dynamic flicking, precision micro-flicking, 3D continuous tracking, and multi-target switching. Phase 1 stops at >= 90% confidence with an option to apply or keep tuning to 96–97%.",
            )
            .color(theme::ON_SURFACE_VARIANT),
        );
        ui.add_space(12.0);

        ui.horizontal_wrapped(|ui| {
            for kind in FINDER_MODE_CYCLE {
                egui::Frame::new()
                    .fill(theme::SURFACE_CONTAINER_LOW)
                    .stroke(egui::Stroke::new(1.0, theme::OUTLINE_VARIANT))
                    .corner_radius(10.0)
                    .inner_margin(10.0)
                    .show(ui, |ui| {
                        category_badge(ui, kind.category());
                        ui.label(theme::label_md(kind.display_name()));
                    });
            }
        });
        ui.add_space(12.0);

        egui::Grid::new("sens_finder_setup_grid")
            .num_columns(2)
            .spacing([14.0, 8.0])
            .show(ui, |ui| {
                ui.label(theme::label_md("Starting Baseline"));
                ui.label(theme::mono_md(format!(
                    "{}  |  Sens {:.3}  |  {:.0} DPI  |  {:.1} cm/360°",
                    d.sens_cfg.game.display_name(),
                    d.sens_cfg.in_game_sens,
                    d.sens_cfg.dpi,
                    d.sens_cfg.cm_per_360(),
                )));
                ui.end_row();

                ui.label(theme::label_md("Stopping Target"));
                ui.label(theme::body_sm(
                    "Phase 1: >= 90% confidence -> Prompt  |  Phase 2: 96–97% convergence",
                ));
                ui.end_row();

                ui.label(theme::label_md("Seconds per Round"));
                ui.add(
                    egui::DragValue::new(&mut d.ui_state.finder_cfg.round_duration_secs)
                        .range(8.0..=30.0)
                        .speed(0.5)
                        .suffix("s"),
                );
                ui.end_row();
            });

        ui.add_space(14.0);
        ui.horizontal(|ui| {
            if primary_pill_button(ui, "Start Calibration").clicked() {
                res.action = Some(UiAction::StartSensFinder);
            }
            if secondary_pill_button(ui, "Back to Main Menu").clicked() {
                res.action = Some(UiAction::BackToMainMenu);
            }
        });
    });
}

fn draw_sens_finder_round_review(
    ui: &mut egui::Ui,
    d: &UiDrawContext<'_>,
    res: &mut UiFrameResult,
) {
    let Some(finder) = &d.ui_state.finder_session else {
        return;
    };
    let next_kind = finder.current_scenario_kind();
    let conf = finder.confidence_pct();
    calibre_card(ui, |ui| {
        ui.horizontal(|ui| {
            category_badge(ui, next_kind.category());
            info_pill(ui, finder.phase().label());
            info_pill(ui, &format!("Round {} Complete", finder.trials.len()));
        });
        ui.add_space(6.0);
        ui.label(theme::headline_lg(format!(
            "Next Mode: {}  ({:.1}% Confidence)",
            next_kind.display_name(),
            conf
        )));
        ui.add_space(8.0);
        draw_confidence_bar(ui, conf);
        ui.add_space(10.0);
        if let Some(last) = finder.trials.last() {
            ui.label(theme::mono_md(format!(
                "Last Trial ({}): Sens {:.3} ({:.1} cm/360°)  |  Acc {:.1}%  |  AI Score {:.1}/100",
                last.scenario_kind.display_name(),
                last.in_game_sens,
                last.cm_per_360,
                last.accuracy_pct,
                last.fitness_score
            )));
        }
        ui.add_space(4.0);
        ui.label(theme::body_md(&finder.last_rationale).color(theme::TERTIARY));
        ui.add_space(10.0);
        draw_trials_table(ui, finder);
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            if primary_pill_button(
                ui,
                &format!("Start Next Round ({})", next_kind.display_name()),
            )
            .clicked()
            {
                res.action = Some(UiAction::NextSensFinderTrial);
            }
            if secondary_pill_button(ui, "Cancel").clicked() {
                res.action = Some(UiAction::BackToMainMenu);
            }
        });
    });
}

fn draw_sens_finder_phase1_prompt(
    ui: &mut egui::Ui,
    d: &UiDrawContext<'_>,
    res: &mut UiFrameResult,
) {
    let Some(finder) = &d.ui_state.finder_session else {
        return;
    };
    let rec = finder.recommend();
    calibre_card(ui, |ui| {
        ui.horizontal(|ui| {
            egui::Frame::new()
                .fill(theme::SURFACE_VARIANT)
                .corner_radius(12.0)
                .inner_margin(egui::Margin::symmetric(8, 3))
                .show(ui, |ui| {
                    ui.label(
                        theme::label_sm("PHASE 1 COMPLETE · >= 90% CONFIDENCE")
                            .color(theme::PRIMARY),
                    );
                });
        });
        ui.add_space(6.0);
        ui.label(theme::headline_lg(format!(
            "Preliminary {} Sens: {:.3}  ({:.1} cm/360°)",
            finder.base_sens_cfg.game.display_name(),
            rec.recommended_sens,
            rec.recommended_cm_per_360
        )));
        ui.add_space(8.0);
        draw_confidence_bar(ui, rec.confidence_pct);
        ui.add_space(8.0);
        ui.label(theme::mono_md(format!(
            "Confidence: {:.1}%  |  Modes Tested: {}/4  |  Range: {:.3} .. {:.3}  |  {}",
            rec.confidence_pct,
            rec.distinct_modes_tested,
            rec.range_low_sens,
            rec.range_high_sens,
            rec.aim_profile
        )));
        ui.add_space(4.0);
        ui.label(theme::body_md(&rec.diagnosis).color(theme::ON_SURFACE_VARIANT));
        ui.add_space(10.0);
        draw_trials_table(ui, finder);
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            if primary_pill_button(ui, "Keep Tuning (96–97%)").clicked() {
                res.action = Some(UiAction::ContinueSensFinderPhase2);
            }
            if secondary_pill_button(ui, "Apply & Stop").clicked() {
                res.action = Some(UiAction::FinishSensFinderPhase1AndApply);
            }
            if secondary_pill_button(ui, "Cancel").clicked() {
                res.action = Some(UiAction::BackToMainMenu);
            }
        });
    });
}

fn draw_sens_finder_summary(ui: &mut egui::Ui, d: &UiDrawContext<'_>, res: &mut UiFrameResult) {
    let Some(finder) = &d.ui_state.finder_session else {
        return;
    };
    let rec = finder.recommend();
    calibre_card(ui, |ui| {
        ui.label(
            theme::label_sm("AI SENSITIVITY FINDER · FINAL RECOMMENDATION").color(theme::SUCCESS),
        );
        ui.add_space(4.0);
        ui.label(theme::headline_lg(format!(
            "Recommended {} Sens: {:.3}  ({:.1} cm/360°)",
            finder.base_sens_cfg.game.display_name(),
            rec.recommended_sens,
            rec.recommended_cm_per_360
        )));
        ui.add_space(8.0);
        draw_confidence_bar(ui, rec.confidence_pct);
        ui.add_space(8.0);
        ui.label(theme::mono_md(format!(
            "Confidence: {:.1}%  |  Comfort Range: {:.3} .. {:.3}  |  Profile: {}",
            rec.confidence_pct, rec.range_low_sens, rec.range_high_sens, rec.aim_profile
        )));
        ui.add_space(4.0);
        ui.label(theme::body_md(&rec.diagnosis).color(theme::SUCCESS));
        ui.add_space(10.0);
        draw_trials_table(ui, finder);
        ui.add_space(14.0);
        ui.horizontal_wrapped(|ui| {
            let apply_text = if d.ui_state.finder_applied {
                "Applied to Settings"
            } else {
                "Apply Recommended Sens"
            };
            ui.add_enabled_ui(!d.ui_state.finder_applied, |ui| {
                if primary_pill_button(ui, apply_text).clicked() {
                    res.action = Some(UiAction::ApplyRecommendedSens);
                }
            });
            if secondary_pill_button(ui, "Test Recommended Sens").clicked() {
                res.action = Some(UiAction::TestRecommendedSens);
            }
            if secondary_pill_button(ui, "Run Again").clicked() {
                res.action = Some(UiAction::StartSensFinder);
            }
            if secondary_pill_button(ui, "Back to Main Menu").clicked() {
                res.action = Some(UiAction::BackToMainMenu);
            }
        });
    });
}

fn draw_confidence_bar(ui: &mut egui::Ui, confidence_pct: f64) {
    let frac = (confidence_pct as f32 / 100.0).clamp(0.0, 1.0);
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 22.0), egui::Sense::hover());
    let p = ui.painter_at(rect);
    let bar_rect = egui::Rect::from_min_max(
        egui::pos2(rect.left(), rect.top() + 4.0),
        egui::pos2(rect.right(), rect.top() + 14.0),
    );
    p.rect_filled(bar_rect, 5.0, theme::SURFACE_CONTAINER_LOW);
    let fill_color = if confidence_pct >= PHASE2_CONFIDENCE_TARGET_MIN {
        theme::SUCCESS
    } else if confidence_pct >= PHASE1_CONFIDENCE_THRESHOLD {
        theme::PRIMARY
    } else {
        theme::SECONDARY
    };
    let fill_w = bar_rect.width() * frac;
    if fill_w > 1.0 {
        p.rect_filled(
            egui::Rect::from_min_size(bar_rect.min, egui::vec2(fill_w, bar_rect.height())),
            5.0,
            fill_color,
        );
    }
    // 90% Phase 1 and 96.5% Phase 2 markers
    for (pct, label) in [(0.90_f32, "90%"), (0.965, "96.5%")] {
        let mx = bar_rect.left() + bar_rect.width() * pct;
        p.line_segment(
            [
                egui::pos2(mx, bar_rect.top() - 2.0),
                egui::pos2(mx, bar_rect.bottom() + 2.0),
            ],
            egui::Stroke::new(1.5, theme::ON_SURFACE),
        );
        p.text(
            egui::pos2(mx, rect.bottom()),
            egui::Align2::CENTER_BOTTOM,
            label,
            egui::FontId::monospace(9.5),
            theme::ON_SURFACE_VARIANT,
        );
    }
}

fn draw_trials_table(ui: &mut egui::Ui, finder: &SensFinderSession) {
    egui::Grid::new("sens_finder_trials_grid")
        .num_columns(7)
        .spacing([14.0, 5.0])
        .show(ui, |ui| {
            ui.label(theme::label_sm("ROUND"));
            ui.label(theme::label_sm("MODE"));
            ui.label(theme::label_sm("SENS"));
            ui.label(theme::label_sm("CM/360°"));
            ui.label(theme::label_sm("ACC %"));
            ui.label(theme::label_sm("KINEMATICS"));
            ui.label(theme::label_sm("AI SCORE"));
            ui.end_row();
            for t in &finder.trials {
                ui.label(theme::mono_md(format!("#{}", t.round_index)));
                ui.label(theme::body_sm(t.scenario_kind.display_name()));
                ui.label(theme::mono_md(format!(
                    "{:.3} ({:.2}x)",
                    t.in_game_sens, t.multiplier
                )));
                ui.label(theme::mono_md(format!("{:.1}", t.cm_per_360)));
                ui.label(theme::mono_md(format!("{:.1}%", t.accuracy_pct)));
                if t.scenario_kind.is_tracking() {
                    ui.label(theme::body_sm(format!(
                        "OTR {:.0}% / Sm {:.2}",
                        t.tracking_otr * 100.0,
                        t.tracking_smoothness
                    )));
                } else {
                    ui.label(theme::body_sm(format!(
                        "Over {:.0}% / Under {:.0}%",
                        t.overshoot_ratio * 100.0,
                        t.undershoot_ratio * 100.0
                    )));
                }
                ui.label(theme::mono_md(format!("{:.1}", t.fitness_score)));
                ui.end_row();
            }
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
    *crosshair_builder = def_app.crosshair;
    *cosmetics = def_app.cosmetics;
    *render_options = def_app.render_options;
    *audio_cfg = def_app.audio;
    ui_state.countdown_secs = 3.0;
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

        let mut run_frame = |ui_state: &mut UiState| {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 720.0),
                )),
                ..Default::default()
            };
            let mut output = ctx.run_pass(raw, |ctx| {
                let mut d = UiDrawContext {
                    ui_state,
                    sens_cfg: &mut sens_cfg,
                    r6_mult: &mut r6_mult,
                    selected_game_idx: &mut selected_game_idx,
                    scenario_cfg: &mut scenario_cfg,
                    crosshair_builder: &mut crosshair_builder,
                    cosmetics: &mut cosmetics,
                    render_options: &mut render_options,
                    audio_cfg: &mut audio_cfg,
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

        // All 4 NavTabs in MainMenu
        for tab in [
            NavTab::Play,
            NavTab::Programs,
            NavTab::Crosshair,
            NavTab::Settings,
        ] {
            ui_state.phase = AppPhase::MainMenu;
            ui_state.nav_tab = tab;
            run_frame(&mut ui_state);
        }

        // Settings from pause & normal, Countdown, Playing, Paused, RoundComplete, PlaylistComplete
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

        // Full 2-phase SensFinderSession UI render pass: RoundReview -> Phase1Prompt -> Phase2 -> Summary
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

        // Advance through Phase 1 until Phase1Prompt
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

        // Continue Phase 2 until Complete -> SensFinderSummary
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
}
