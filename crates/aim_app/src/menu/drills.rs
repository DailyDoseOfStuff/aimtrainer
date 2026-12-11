//! Valorant / Overwatch drills: per-game profiles + history state, the Drills tab, the
//! drill HUD and the drill results panel. The running `Drill` itself lives on `AimApp`.

use super::{
    NavTab, UiAction, UiDrawContext, UiFrameResult, modals::modal, settings::SettingsSection,
};
use crate::theme::{self, calibre_card, primary_pill_button, secondary_pill_button};
use aim_core::drills::{DrillCategory, DrillKind, DrillMetrics};
use aim_core::history::{DrillHistory, RecordOutcome};
use aim_core::profile::{Game, GameProfile};
use std::path::PathBuf;

pub fn game_idx(game: Game) -> usize {
    Game::ALL.iter().position(|&g| g == game).unwrap_or(0)
}

/// Live numbers the app copies in every frame while a drill runs.
#[derive(Debug, Clone)]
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
    /// Overwatch hitscan drills: weapon label and charge 0..=1 (charge weapons).
    pub weapon: Option<String>,
    pub charge: Option<f64>,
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
    /// Category chip on the drills page; `None` = all.
    pub category: Option<DrillCategory>,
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
            category: None,
        }
    }

    pub fn profile(&self, game: Game) -> &GameProfile {
        &self.profiles[game_idx(game)]
    }

    /// Picks the Overwatch hitscan weapon (`None` = each drill's default) and saves it.
    pub fn set_weapon(&mut self, game: Game, weapon: Option<String>) {
        let p = &mut self.profiles[game_idx(game)];
        if p.weapon == weapon {
            return;
        }
        p.weapon = weapon;
        self.save_profiles();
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

/// Columns for the drill card grid: one per ~340 px, 1..=3. Pure so it can be tested.
pub fn grid_columns(width: f32) -> usize {
    (((width + theme::SP_M) / (340.0 + theme::SP_M)).floor() as usize).clamp(1, 3)
}

/// Avg(10) as a share of the target, for the card's progress bar (0 when no runs yet).
pub fn target_progress(avg: Option<f64>, target: f64) -> f32 {
    match avg {
        Some(a) if target > 0.0 => (a / target).clamp(0.0, 1.0) as f32,
        _ => 0.0,
    }
}

fn chip(ui: &mut egui::Ui, label: &str, active: bool) -> egui::Response {
    ui.add(
        egui::Button::selectable(
            active,
            egui::RichText::new(label)
                .size(13.0)
                .strong()
                .color(if active {
                    theme::ON_PRIMARY
                } else {
                    theme::ON_SURFACE_VARIANT
                }),
        )
        .corner_radius(16.0)
        .min_size(egui::vec2(0.0, 28.0)),
    )
}

fn stat(ui: &mut egui::Ui, label: &str, value: String) {
    ui.vertical(|ui| {
        ui.label(theme::label_sm(label).color(theme::ON_SURFACE_VARIANT));
        ui.label(theme::mono_sm(value));
    });
}

fn draw_drill_card(ui: &mut egui::Ui, kind: DrillKind, h: &DrillHistory, res: &mut UiFrameResult) {
    let level = h.level(kind);
    let avg = h.average(kind);
    calibre_card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(theme::headline_sm(kind.name()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                egui::Frame::new()
                    .fill(theme::SURFACE_CONTAINER_HIGH)
                    .corner_radius(10.0)
                    .inner_margin(egui::Margin::symmetric(8, 2))
                    .show(ui, |ui| {
                        ui.label(theme::label_sm(format!("Level {level}")).color(theme::PRIMARY));
                    });
            });
        });
        ui.add(
            egui::Label::new(theme::body_sm(kind.purpose()).color(theme::ON_SURFACE_VARIANT))
                .wrap(),
        );
        ui.add_space(theme::SP_S);
        ui.horizontal(|ui| {
            stat(ui, "Best", fmt_opt(h.best(kind)));
            ui.add_space(theme::SP_L);
            stat(ui, "Avg (10)", fmt_opt(avg));
            ui.add_space(theme::SP_L);
            stat(ui, "Target", format!("{:.0}", kind.target_score()));
        });
        let frac = target_progress(avg, kind.target_score());
        ui.add(
            egui::ProgressBar::new(frac)
                .desired_height(4.0)
                .fill(if frac >= 1.0 {
                    theme::SUCCESS
                } else {
                    theme::PRIMARY
                }),
        );
        ui.add(
            egui::Label::new(
                theme::label_sm(format!(
                    "Score: {} · {} {:.2}",
                    kind.score_label(),
                    kind.knob(),
                    kind.knob_value(level)
                ))
                .color(theme::ON_SURFACE_VARIANT),
            )
            .wrap(),
        );
        ui.add_space(theme::SP_XS);
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if primary_pill_button(ui, "Start")
                    .on_hover_text(format!("Start {} at level {level}", kind.name()))
                    .clicked()
                {
                    res.action = Some(UiAction::StartDrill(kind));
                }
            });
        });
    });
}

pub fn draw_drills_page(ui: &mut egui::Ui, d: &mut UiDrawContext<'_>, res: &mut UiFrameResult) {
    let game = d.ui_state.drill.game;
    let cats = DrillCategory::for_game(game);
    if d.ui_state
        .drill
        .category
        .is_some_and(|c| !cats.contains(&c))
    {
        d.ui_state.drill.category = None;
    }

    // Header: game title + profile pill (opens Settings > Game profiles).
    let p = d.ui_state.drill.profile(game);
    let pill = format!(
        "{:.3} @ {:.0} DPI · {:.1} cm/360 · FOV {:.0}°",
        p.sens,
        p.dpi,
        p.cm_per_360(),
        p.fov_h
    );
    ui.horizontal_wrapped(|ui| {
        ui.label(theme::headline_md(format!("{} drills", game.name())));
        ui.add_space(theme::SP_M);
        let r = ui
            .add(
                egui::Button::new(theme::mono_sm(pill))
                    .fill(theme::SURFACE_CONTAINER_LOW)
                    .stroke(egui::Stroke::new(1.0, theme::OUTLINE_VARIANT))
                    .corner_radius(16.0),
            )
            .on_hover_text("Edit this game's profile in Settings");
        if r.clicked() {
            d.ui_state.nav_tab = NavTab::Settings;
            d.ui_state.settings_section = SettingsSection::Profiles;
        }
    });
    let p = d.ui_state.drill.profile(game);
    let choices = weapon_choices(p);
    if !choices.is_empty() {
        let current = p.weapon.clone();
        let label = |w: &Option<String>| {
            choices
                .iter()
                .find(|(k, _)| k == w)
                .map_or("Drill default".to_string(), |(_, l)| l.clone())
        };
        let mut pick = current.clone();
        ui.horizontal(|ui| {
            ui.label(theme::body_sm("Hitscan weapon").color(theme::ON_SURFACE_VARIANT));
            egui::ComboBox::from_id_salt("ow_weapon")
                .selected_text(label(&current))
                .show_ui(ui, |ui| {
                    for (k, l) in &choices {
                        ui.selectable_value(&mut pick, k.clone(), l);
                    }
                })
                .response
                .on_hover_text("Used by the hitscan drills; Drill default picks one per drill");
        });
        if pick != current {
            d.ui_state.drill.set_weapon(game, pick);
        }
    }
    ui.label(
        theme::body_sm("Pick a skill, press Start. Three runs over target moves you up a level.")
            .color(theme::ON_SURFACE_VARIANT),
    );
    ui.add_space(theme::SP_S);

    // Category chips.
    ui.horizontal_wrapped(|ui| {
        let dui = &mut d.ui_state.drill;
        if chip(ui, "All", dui.category.is_none()).clicked() {
            dui.category = None;
        }
        for &c in &cats {
            if chip(ui, c.name(), dui.category == Some(c)).clicked() {
                dui.category = Some(c);
            }
        }
    });
    draw_status(ui, &d.ui_state.drill.status);
    ui.add_space(theme::SP_M);

    let cols = grid_columns(ui.available_width());
    let dui = &d.ui_state.drill;
    let h = dui.history(game);
    for &c in cats
        .iter()
        .filter(|&&c| dui.category.is_none_or(|s| s == c))
    {
        ui.label(theme::label_md(c.name().to_uppercase()).color(theme::ON_SURFACE_VARIANT));
        ui.add_space(theme::SP_XS);
        let kinds: Vec<DrillKind> = DrillKind::for_game(game)
            .filter(|k| k.category() == c)
            .collect();
        for row in kinds.chunks(cols) {
            ui.columns(cols, |colui| {
                for (i, &k) in row.iter().enumerate() {
                    draw_drill_card(&mut colui[i], k, h, res);
                }
            });
            ui.add_space(theme::SP_M);
        }
        ui.add_space(theme::SP_S);
    }

    ui.separator();
    ui.label(
        theme::body_sm(if game == Game::Overwatch {
            "W/A/S/D move · Space jump · Left mouse fire · Esc pause"
        } else {
            "W/A/S/D move · Left mouse fire · Esc pause"
        })
        .color(theme::ON_SURFACE_VARIANT),
    );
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

/// Weapon picker entries: `(None, "Drill default")` then each profile weapon; empty when
/// the game has no hitscan weapons.
pub fn weapon_choices(p: &GameProfile) -> Vec<(Option<String>, String)> {
    let Some(ow) = p.ow_params() else {
        return Vec::new();
    };
    if ow.weapons.is_empty() {
        return Vec::new();
    }
    std::iter::once((None, "Drill default".to_string()))
        .chain(
            ow.weapons
                .iter()
                .map(|w| (Some(w.name.clone()), w.label.clone())),
        )
        .collect()
}

fn weapon_hud(h: &DrillHud) -> String {
    match (&h.weapon, h.charge) {
        (Some(w), Some(c)) => format!("  ·  {w} {:.0}%", c * 100.0),
        (Some(w), None) => format!("  ·  {w}"),
        _ => String::new(),
    }
}

/// HUD key line; jump only exists in Overwatch drills.
fn hud_key_hint(game: Game) -> &'static str {
    match game {
        Game::Overwatch => "W/A/S/D move · Space jump · ESC pause",
        Game::Valorant => "W/A/S/D move · ESC pause",
    }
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
                            weapon_hud(h)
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
                        egui::RichText::new(hud_key_hint(h.kind.game()))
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
                for (k, v) in r.metrics.rows().into_iter().filter(|(_, v)| v != "-") {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weapon_choices_list_ow_weapons_only() {
        let ow = weapon_choices(&GameProfile::default_for(Game::Overwatch));
        assert_eq!(ow[0], (None, "Drill default".to_string()));
        assert!(ow.len() >= 2, "{ow:?}");
        assert!(ow.iter().any(|(k, _)| k.as_deref() == Some("scoped")));
        assert!(weapon_choices(&GameProfile::default_for(Game::Valorant)).is_empty());
    }

    #[test]
    fn set_weapon_updates_the_profile() {
        let mut dui = DrillUi::load(None);
        dui.set_weapon(Game::Overwatch, Some("revolver".into()));
        assert_eq!(
            dui.profile(Game::Overwatch).weapon.as_deref(),
            Some("revolver")
        );
        let h = DrillHud {
            kind: DrillKind::ReactiveStrafe,
            level: 1,
            time_left: 1.0,
            duration: 30.0,
            score: 0.0,
            hits: 0,
            shots: 0,
            speed: 0.0,
            recoil_deg: 0.0,
            weapon: Some("Charge rail".into()),
            charge: Some(0.5),
        };
        assert!(weapon_hud(&h).contains("Charge rail 50%"));
    }

    #[test]
    fn hud_key_hint_offers_jump_only_where_it_works() {
        assert!(hud_key_hint(Game::Overwatch).contains("Space jump"));
        assert!(!hud_key_hint(Game::Valorant).contains("jump"));
    }

    #[test]
    fn grid_columns_follow_width() {
        assert_eq!(grid_columns(200.0), 1);
        assert_eq!(grid_columns(500.0), 1);
        assert_eq!(grid_columns(720.0), 2);
        assert_eq!(grid_columns(1100.0), 3);
        assert_eq!(grid_columns(4000.0), 3);
        assert_eq!(grid_columns(0.0), 1);
    }

    #[test]
    fn target_progress_clamps_and_handles_no_runs() {
        assert_eq!(target_progress(None, 60.0), 0.0);
        assert_eq!(target_progress(Some(30.0), 60.0), 0.5);
        assert_eq!(target_progress(Some(90.0), 60.0), 1.0);
        assert_eq!(target_progress(Some(-5.0), 60.0), 0.0);
        assert_eq!(target_progress(Some(5.0), 0.0), 0.0);
    }

    #[test]
    fn default_ui_opens_on_valorant_drills() {
        let s = super::super::UiState::new(aim_core::scenario::ScenarioKind::Gridshot, false);
        assert_eq!(s.nav_tab, NavTab::Drills);
        assert_eq!(s.drill.game, Game::Valorant);
        assert_eq!(s.drill.category, None);
    }
}
