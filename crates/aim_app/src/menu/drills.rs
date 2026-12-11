//! Valorant / Overwatch drills: per-game profiles + history state, the Drills tab, the
//! drill HUD and the drill results panel. The running `Drill` itself lives on `AimApp`.

use super::{UiAction, UiDrawContext, UiFrameResult, modals::modal};
use crate::theme::{self, calibre_card, primary_pill_button, secondary_pill_button};
use aim_core::drills::{DrillKind, DrillMetrics};
use aim_core::history::{DrillHistory, RecordOutcome};
use aim_core::profile::{Game, GameProfile};
use std::path::PathBuf;

pub fn game_idx(game: Game) -> usize {
    Game::ALL.iter().position(|&g| g == game).unwrap_or(0)
}

/// Live numbers the app copies in every frame while a drill runs.
#[derive(Debug, Clone, Copy)]
pub struct DrillHud {
    pub kind: DrillKind,
    pub level: u8,
    pub time_left: f64,
    pub duration: f64,
    pub score: f64,
    pub hits: u32,
    pub shots: u32,
    pub speed: f64,
    pub recoil_deg: f64,
}

#[derive(Debug, Clone)]
pub struct DrillResult {
    pub kind: DrillKind,
    pub metrics: DrillMetrics,
    pub outcome: RecordOutcome,
}

pub struct DrillUi {
    /// `None` = nothing is read or written (scripted runs, tests).
    pub prefs_dir: Option<PathBuf>,
    pub game: Game,
    pub profiles: [GameProfile; 2],
    pub histories: [DrillHistory; 2],
    /// Load warnings, save errors and save confirmations, newest last.
    pub status: Vec<String>,
    pub hud: Option<DrillHud>,
    pub result: Option<DrillResult>,
}

impl DrillUi {
    pub fn load(prefs_dir: Option<PathBuf>) -> Self {
        let mut status = Vec::new();
        let mut load = |game: Game| match &prefs_dir {
            Some(dir) => {
                let (p, pw) = GameProfile::load_or_default(dir, game);
                let (h, hw) = DrillHistory::load(&DrillHistory::path(dir, game));
                status.extend(pw.into_iter().chain(hw));
                (p, h)
            }
            None => (GameProfile::default_for(game), DrillHistory::default()),
        };
        let (vp, vh) = load(Game::Valorant);
        let (op, oh) = load(Game::Overwatch);
        Self {
            prefs_dir,
            game: Game::Valorant,
            profiles: [vp, op],
            histories: [vh, oh],
            status,
            hud: None,
            result: None,
        }
    }

    pub fn profile(&self, game: Game) -> &GameProfile {
        &self.profiles[game_idx(game)]
    }

    pub fn history(&self, game: Game) -> &DrillHistory {
        &self.histories[game_idx(game)]
    }

    /// Records one finished run (in memory, and on disk when a prefs dir is set).
    pub fn record(&mut self, kind: DrillKind, metrics: DrillMetrics) {
        let i = game_idx(kind.game());
        let outcome = self.histories[i].record(kind, &metrics);
        if let Some(dir) = &self.prefs_dir {
            let path = DrillHistory::path(dir, kind.game());
            if let Err(e) = self.histories[i].save(&path) {
                self.status
                    .push(format!("history save failed ({}): {e}", path.display()));
            }
        }
        self.result = Some(DrillResult {
            kind,
            metrics,
            outcome,
        });
    }

    pub fn save_profiles(&mut self) {
        let Some(dir) = self.prefs_dir.clone() else {
            return;
        };
        for p in &mut self.profiles {
            match p.save(&dir) {
                Ok(()) => self.status.push(format!(
                    "{} profile saved to {}",
                    p.game.name(),
                    GameProfile::path(&dir, p.game).display()
                )),
                Err(e) => self
                    .status
                    .push(format!("{} profile not saved: {e}", p.game.name())),
            }
        }
    }
}

fn fmt_opt(v: Option<f64>) -> String {
    v.map_or("-".to_string(), |v| format!("{v:.1}"))
}

fn draw_status(ui: &mut egui::Ui, status: &[String]) {
    for s in status.iter().rev().take(4) {
        ui.add(egui::Label::new(theme::body_sm(s).color(theme::SECONDARY)).wrap());
    }
}

pub fn draw_drills_page(ui: &mut egui::Ui, d: &mut UiDrawContext<'_>, res: &mut UiFrameResult) {
    let dui = &mut d.ui_state.drill;
    ui.horizontal_wrapped(|ui| {
        ui.label(theme::headline_md("Drills"));
        ui.add_space(theme::SP_M);
        for g in Game::ALL {
            ui.selectable_value(&mut dui.game, g, g.name());
        }
    });
    let p = dui.profile(dui.game);
    ui.label(theme::body_sm(format!(
        "Profile: sens {:.3} @ {:.0} DPI · FOV {:.0}° · {:.1} cm/360 (edit in Settings)",
        p.sens,
        p.dpi,
        p.fov_h,
        p.cm_per_360()
    )));
    ui.label(theme::body_sm(
        "Move: W/A/S/D, jump: Space (physical keys). Step up a level after 3 runs over target.",
    ));
    draw_status(ui, &dui.status);
    ui.add_space(theme::SP_S);
    let h = dui.history(dui.game);
    for kind in DrillKind::for_game(dui.game) {
        let level = h.level(kind);
        calibre_card(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label(theme::headline_sm(kind.name()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary_pill_button(ui, "Start").clicked() {
                        res.action = Some(UiAction::StartDrill(kind));
                    }
                });
            });
            ui.add(egui::Label::new(theme::body_md(kind.purpose())).wrap());
            ui.label(theme::mono_sm(format!(
                "Level {level} ({} {:.2}) · Best {} · Avg(10) {} · Target {:.0} {}",
                kind.knob(),
                kind.knob_value(level),
                fmt_opt(h.best(kind)),
                fmt_opt(h.average(kind)),
                kind.target_score(),
                kind.score_label(),
            )));
        });
        ui.add_space(theme::SP_S);
    }
}

/// Settings section: both game profiles, editable, with cm/360 and Save.
pub fn draw_profiles_card(ui: &mut egui::Ui, d: &mut UiDrawContext<'_>) {
    let dui = &mut d.ui_state.drill;
    calibre_card(ui, |ui| {
        ui.label(theme::headline_sm("Game Profiles (Drills)"));
        ui.label(theme::body_sm(
            "cm/360 = 360 / (dpi × sens × yaw) × 2.54. Used only by drills.",
        ));
        for p in &mut dui.profiles {
            ui.add_space(theme::SP_S);
            ui.label(theme::label_md(p.game.name()).color(theme::PRIMARY));
            egui::Grid::new(("profile_grid", p.game.slug()))
                .num_columns(2)
                .spacing([theme::SP_M, theme::SP_XS])
                .show(ui, |ui| {
                    ui.label("Sensitivity");
                    ui.add(
                        egui::DragValue::new(&mut p.sens)
                            .range(0.001..=100.0)
                            .speed(0.005),
                    );
                    ui.end_row();
                    ui.label("Mouse DPI");
                    ui.add(
                        egui::DragValue::new(&mut p.dpi)
                            .range(100.0..=32000.0)
                            .speed(10.0),
                    );
                    ui.end_row();
                    ui.label("FOV (horizontal)");
                    match p.game {
                        Game::Valorant => {
                            ui.label("103° (fixed)");
                        }
                        Game::Overwatch => {
                            ui.add(egui::Slider::new(&mut p.fov_h, 80.0..=103.0).suffix("°"));
                        }
                    }
                    ui.end_row();
                    match p.game {
                        Game::Valorant => {
                            ui.label("Zoom sens multiplier");
                            ui.add(
                                egui::DragValue::new(&mut p.zoom)
                                    .range(0.01..=5.0)
                                    .speed(0.01),
                            );
                        }
                        Game::Overwatch => {
                            ui.label("Relative zoom sens %");
                            ui.add(
                                egui::DragValue::new(&mut p.zoom)
                                    .range(1.0..=100.0)
                                    .speed(0.5),
                            );
                        }
                    }
                    ui.end_row();
                    if p.game == Game::Overwatch {
                        ui.label("Hero class");
                        let keys: Vec<String> = p.hitboxes.keys().cloned().collect();
                        egui::ComboBox::from_id_salt(("hero_class", p.game.slug()))
                            .selected_text(p.hero_class.clone())
                            .show_ui(ui, |ui| {
                                for k in keys {
                                    ui.selectable_value(&mut p.hero_class, k.clone(), k);
                                }
                            });
                        ui.end_row();
                        if let Some(speed) = &mut p.projectile_speed {
                            ui.label("Projectile speed");
                            ui.add(
                                egui::DragValue::new(speed)
                                    .range(1.0..=200.0)
                                    .speed(0.5)
                                    .suffix(" m/s"),
                            );
                            ui.end_row();
                        }
                    }
                    ui.label("cm/360");
                    ui.label(theme::mono_sm(format!("{:.2}", p.cm_per_360())));
                    ui.end_row();
                });
        }
        ui.add_space(theme::SP_S);
        let can_save = dui.prefs_dir.is_some();
        if ui
            .add_enabled_ui(can_save, |ui| secondary_pill_button(ui, "Save profiles"))
            .inner
            .on_disabled_hover_text("No preferences folder in this run")
            .clicked()
        {
            dui.save_profiles();
        }
        draw_status(ui, &dui.status);
    });
}

pub fn draw_drill_hud(ctx: &egui::Context, h: &DrillHud, countdown: Option<f64>, minimal: bool) {
    egui::Area::new(egui::Id::unique("drill_hud"))
        .interactable(false)
        .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, theme::SP_M))
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(egui::Color32::from_black_alpha(170))
                .corner_radius(10.0)
                .inner_margin(egui::Margin::symmetric(14, 8))
                .show(ui, |ui| {
                    let line = format!(
                        "{} L{}  ·  Time {:>4.1}s / {:.0}s  ·  Score {:.1} ({})  ·  Hits {}/{}  ·  Speed {:.1} m/s{}",
                        h.kind.name(),
                        h.level,
                        countdown.unwrap_or(h.time_left).max(0.0),
                        h.duration,
                        h.score,
                        h.kind.score_label(),
                        h.hits,
                        h.shots,
                        h.speed,
                        if h.kind == DrillKind::MultiTap {
                            format!("  ·  Recoil {:.1}°", h.recoil_deg)
                        } else {
                            String::new()
                        },
                    );
                    ui.label(
                        egui::RichText::new(line)
                            .family(egui::FontFamily::Monospace)
                            .size(15.0)
                            .color(theme::ON_SURFACE)
                            .strong(),
                    );
                    if minimal {
                        return; // HUD mode Minimal: one line, no key hints
                    }
                    ui.label(
                        egui::RichText::new("W/A/S/D move · Space jump · ESC pause")
                            .size(12.0)
                            .color(theme::ON_SURFACE_VARIANT),
                    );
                });
        });
}

pub fn draw_drill_results(
    ctx: &egui::Context,
    d: &UiDrawContext<'_>,
    r: &DrillResult,
    res: &mut UiFrameResult,
) {
    let h = d.ui_state.drill.history(r.kind.game());
    let max_w = (ctx.content_rect().width() - theme::SP_XL).clamp(280.0, 560.0);
    modal(ctx, egui::Id::unique("drill_results_modal"), max_w, |ui| {
        ui.label(theme::headline_md(format!(
            "{} — {}",
            r.kind.game().name(),
            r.kind.name()
        )));
        ui.label(theme::body_sm(format!("Score = {}", r.kind.score_label())));
        ui.add_space(theme::SP_S);
        egui::Grid::new("drill_results_grid")
            .num_columns(2)
            .spacing([theme::SP_L, theme::SP_XS])
            .show(ui, |ui| {
                for (k, v) in r.metrics.rows() {
                    ui.label(k);
                    ui.label(theme::mono_sm(v));
                    ui.end_row();
                }
                ui.label("Best");
                ui.label(theme::mono_sm(fmt_opt(h.best(r.kind))));
                ui.end_row();
                ui.label("Avg (last 10)");
                ui.label(theme::mono_sm(fmt_opt(h.average(r.kind))));
                ui.end_row();
            });
        if r.outcome.new_best {
            ui.label(theme::label_md("New best!").color(theme::SUCCESS));
        }
        if r.outcome.leveled_up {
            ui.label(
                theme::label_md(format!(
                    "Level up: 3 runs over target. Next run is level {}.",
                    r.outcome.level
                ))
                .color(theme::SUCCESS),
            );
        }
        draw_status(ui, &d.ui_state.drill.status);
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            if primary_pill_button(ui, "Retry").clicked() {
                res.action = Some(UiAction::RestartRound);
            }
            if secondary_pill_button(ui, "Back").clicked() {
                res.action = Some(UiAction::BackToMainMenu);
            }
        });
    });
}
