//! Valorant / Overwatch drills: per-game profiles + history state, the profiles card, the
//! drill HUD and the drill results panel. The running `Drill` itself lives on `AimApp`.

use super::{UiAction, UiDrawContext, UiFrameResult, modals::modal};
use crate::theme::{self, calibre_card, primary_pill_button, secondary_pill_button};
use aim_core::drills::{DrillKind, DrillMetrics, DrillTag};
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
    /// Profile in use (General drills run on the selected game's profile).
    pub game: Game,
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
    pub game: Game,
    pub metrics: DrillMetrics,
    pub outcome: RecordOutcome,
}

pub struct DrillUi {
    /// `None` = nothing is read or written (scripted runs, tests).
    pub prefs_dir: Option<PathBuf>,
    /// Selected game profile: the one General drills run with.
    pub game: Game,
    pub profiles: [GameProfile; 2],
    pub histories: [DrillHistory; 2],
    /// Load warnings, save errors and save confirmations, newest last.
    pub status: Vec<String>,
    pub hud: Option<DrillHud>,
    pub result: Option<DrillResult>,
    /// Running playlist (empty = none) and the index of the drill being played.
    pub playlist: Vec<DrillKind>,
    pub playlist_pos: usize,
    /// Per-game dirty flags for debounced autosave on slider/drag release.
    pub pending_save: [bool; 2],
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
            playlist: Vec::new(),
            playlist_pos: 0,
            pending_save: [false; 2],
        }
    }

    /// Starts a tag's playlist; returns its first drill.
    pub fn start_playlist(&mut self, tag: DrillTag) -> Option<DrillKind> {
        self.playlist = tag.playlist().to_vec();
        self.playlist_pos = 0;
        self.playlist.first().copied()
    }

    /// The playlist's next drill, if one is left after the current one.
    pub fn playlist_next(&self) -> Option<DrillKind> {
        if self.playlist.is_empty() {
            return None;
        }
        self.playlist.get(self.playlist_pos + 1).copied()
    }

    /// Moves the playlist on; returns the drill to start.
    pub fn advance_playlist(&mut self) -> Option<DrillKind> {
        let next = self.playlist_next()?;
        self.playlist_pos += 1;
        Some(next)
    }

    pub fn clear_playlist(&mut self) {
        self.playlist.clear();
        self.playlist_pos = 0;
    }

    pub fn profile(&self, game: Game) -> &GameProfile {
        &self.profiles[game_idx(game)]
    }

    pub fn profile_mut(&mut self, game: Game) -> &mut GameProfile {
        &mut self.profiles[game_idx(game)]
    }

    /// Picks the Overwatch hitscan weapon (`None` = each drill's default) and saves it.
    pub fn set_weapon(&mut self, game: Game, weapon: Option<String>) {
        let p = &mut self.profiles[game_idx(game)];
        if p.weapon == weapon {
            return;
        }
        p.weapon = weapon;
        self.save_profile(game);
    }

    pub fn history(&self, game: Game) -> &DrillHistory {
        &self.histories[game_idx(game)]
    }

    /// Records one finished run (in memory, and on disk when a prefs dir is set).
    /// `game` is the profile the run used, so General drills keep a history per game.
    pub fn record(&mut self, game: Game, kind: DrillKind, metrics: DrillMetrics) {
        let i = game_idx(game);
        let outcome = self.histories[i].record(kind, &metrics);
        if let Some(dir) = &self.prefs_dir {
            let path = DrillHistory::path(dir, game);
            if let Err(e) = self.histories[i].save(&path) {
                self.status
                    .push(format!("history save failed ({}): {e}", path.display()));
            }
        }
        self.result = Some(DrillResult {
            kind,
            game,
            metrics,
            outcome,
        });
    }

    pub fn save_profile(&mut self, game: Game) {
        let Some(dir) = self.prefs_dir.clone() else {
            return;
        };
        let p = &mut self.profiles[game_idx(game)];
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

    pub fn save_profiles(&mut self) {
        for game in Game::ALL {
            self.save_profile(game);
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

/// Settings section: both game profiles, editable, with cm/360 and debounced autosave.
pub fn draw_profiles_card(
    ui: &mut egui::Ui,
    d: &mut UiDrawContext<'_>,
    res: &mut UiFrameResult,
) {
    let dui = &mut d.ui_state.drill;
    let mut synced_profiles: Vec<(Game, f64, f64, f64)> = Vec::new();
    calibre_card(ui, |ui| {
        ui.label(theme::headline_sm("Game Profiles (Valorant & Overwatch 2)"));
        ui.label(theme::body_sm(
            "cm/360 = 360 / (dpi × sens × yaw) × 2.54. Persists per game and stays synced across drills and scenarios.",
        ));
        let mut weapon_pick = None;
        for p in &mut dui.profiles {
            let mut changed = false;
            ui.add_space(theme::SP_S);
            ui.label(theme::label_md(p.game.name()).color(theme::PRIMARY));
            egui::Grid::new(("profile_grid", p.game.slug()))
                .num_columns(2)
                .spacing([theme::SP_M, theme::SP_XS])
                .show(ui, |ui| {
                    ui.label("Sensitivity");
                    changed |= ui
                        .add(
                            egui::DragValue::new(&mut p.sens)
                                .range(0.001..=100.0)
                                .speed(0.005),
                        )
                        .changed();
                    ui.end_row();
                    ui.label("Mouse DPI");
                    changed |= ui
                        .add(
                            egui::DragValue::new(&mut p.dpi)
                                .range(100.0..=32000.0)
                                .speed(10.0),
                        )
                        .changed();
                    ui.end_row();
                    ui.label("FOV (horizontal)");
                    match p.game {
                        Game::Valorant => {
                            ui.label("103° (fixed)");
                        }
                        Game::Overwatch => {
                            changed |= ui
                                .add(egui::Slider::new(&mut p.fov_h, 80.0..=103.0).suffix("°"))
                                .changed();
                        }
                    }
                    ui.end_row();
                    match p.game {
                        Game::Valorant => {
                            ui.label("Zoom sens multiplier");
                            changed |= ui
                                .add(
                                    egui::DragValue::new(&mut p.zoom)
                                        .range(0.01..=5.0)
                                        .speed(0.01),
                                )
                                .changed();
                        }
                        Game::Overwatch => {
                            ui.label("Relative zoom sens %");
                            changed |= ui
                                .add(
                                    egui::DragValue::new(&mut p.zoom)
                                        .range(1.0..=100.0)
                                        .speed(0.5),
                                )
                                .changed();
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
                                    changed |= ui
                                        .selectable_value(&mut p.hero_class, k.clone(), k)
                                        .changed();
                                }
                            });
                        ui.end_row();
                        let choices = weapon_choices(p);
                        if !choices.is_empty() {
                            ui.label("Hitscan weapon");
                            let label = |w: &Option<String>| {
                                choices
                                    .iter()
                                    .find(|(k, _)| k == w)
                                    .map_or("Drill default".to_string(), |(_, l)| l.clone())
                            };
                            let mut pick = p.weapon.clone();
                            egui::ComboBox::from_id_salt("ow_weapon")
                                .selected_text(label(&pick))
                                .show_ui(ui, |ui| {
                                    for (k, l) in &choices {
                                        ui.selectable_value(&mut pick, k.clone(), l);
                                    }
                                })
                                .response
                                .on_hover_text(
                                    "Used by the hitscan drills; Drill default picks one per drill",
                                );
                            ui.end_row();
                            if pick != p.weapon {
                                weapon_pick = Some(pick);
                            }
                        }
                        if let Some(speed) = &mut p.projectile_speed {
                            ui.label("Projectile speed");
                            changed |= ui
                                .add(
                                    egui::DragValue::new(speed)
                                        .range(1.0..=200.0)
                                        .speed(0.5)
                                        .suffix(" m/s"),
                                )
                                .changed();
                            ui.end_row();
                        }
                    }
                    ui.label("cm/360");
                    ui.label(theme::mono_sm(format!("{:.2}", p.cm_per_360())));
                    ui.end_row();
                });
            if changed {
                dui.pending_save[game_idx(p.game)] = true;
                synced_profiles.push((p.game, p.sens, p.dpi, p.fov_h));
            }
        }
        if let Some(w) = weapon_pick {
            dui.set_weapon(Game::Overwatch, w);
        }
        let dragging = ui.ctx().dragged_id().is_some() || ui.ctx().input(|i| i.pointer.any_down());
        if dui.prefs_dir.is_some() && !dragging {
            for game in Game::ALL {
                let idx = game_idx(game);
                if dui.pending_save[idx] {
                    dui.pending_save[idx] = false;
                    dui.save_profile(game);
                }
            }
        }
        ui.add_space(theme::SP_S);
        let can_save = dui.prefs_dir.is_some();
        if ui
            .add_enabled_ui(can_save, |ui| secondary_pill_button(ui, "Save profiles"))
            .inner
            .on_disabled_hover_text("No preferences folder in this run")
            .clicked()
        {
            dui.pending_save = [false; 2];
            dui.save_profiles();
            res.prefs_changed = true;
        }
        draw_status(ui, &dui.status);
    });
    for (game, sens, dpi, fov_h) in synced_profiles {
        let game_id = match game {
            Game::Valorant => aim_core::sensitivity::GameId::Valorant,
            Game::Overwatch => aim_core::sensitivity::GameId::Overwatch,
        };
        let key = game_id.cli_name().to_string();
        let entry = d
            .game_profiles
            .entry(key)
            .or_insert_with(|| crate::config::GameProfileEntry::default_for_game(game_id));
        entry.in_game_sens = sens;
        entry.dpi = dpi;
        entry.fov_deg = fov_h;
        if d.sens_cfg.game.cli_name() == game_id.cli_name()
            && d.ui_state.drill.hud.is_none()
            && d.ui_state.finder_session.is_none()
        {
            d.sens_cfg.in_game_sens = sens;
            d.sens_cfg.dpi = dpi;
            d.sens_cfg.fov_deg = fov_h;
            res.sens_changed = true;
        }
        res.prefs_changed = true;
    }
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

/// Timer and score only; HUD mode Debug adds the drill details. The key hint shows during the
/// countdown (and in Debug).
pub fn draw_drill_hud(ctx: &egui::Context, h: &DrillHud, countdown: Option<f64>, debug: bool) {
    egui::Area::new(egui::Id::unique("drill_hud"))
        .interactable(false)
        .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, theme::SP_M))
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(egui::Color32::from_black_alpha(170))
                .corner_radius(10.0)
                .inner_margin(egui::Margin::symmetric(14, 8))
                .show(ui, |ui| {
                    let time = countdown.unwrap_or(h.time_left).max(0.0);
                    let line = if debug {
                        format!(
                            "{} L{}  ·  Time {:>4.1}s / {:.0}s  ·  Score {:.1} ({})  ·  Hits {}/{}  ·  Speed {:.1} m/s{}",
                            h.kind.name(),
                            h.level,
                            time,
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
                        )
                    } else {
                        format!(
                            "Time {:>4.1}s / {:.0}s  ·  Score {:.1}",
                            time, h.duration, h.score
                        )
                    };
                    ui.label(
                        egui::RichText::new(line)
                            .family(egui::FontFamily::Monospace)
                            .size(15.0)
                            .color(theme::ON_SURFACE)
                            .strong(),
                    );
                    if countdown.is_some() || debug {
                        ui.label(
                            egui::RichText::new(hud_key_hint(h.game))
                                .size(12.0)
                                .color(theme::ON_SURFACE_VARIANT),
                        );
                    }
                });
        });
}

pub fn draw_drill_results(
    ctx: &egui::Context,
    d: &UiDrawContext<'_>,
    r: &DrillResult,
    res: &mut UiFrameResult,
) {
    let h = d.ui_state.drill.history(r.game);
    let max_w = (ctx.content_rect().width() - theme::SP_XL).clamp(280.0, 560.0);
    modal(ctx, egui::Id::unique("drill_results_modal"), max_w, |ui| {
        ui.label(theme::headline_md(format!(
            "{} — {}",
            r.game.name(),
            r.kind.name()
        )));
        let dui = &d.ui_state.drill;
        if !dui.playlist.is_empty() {
            ui.label(theme::body_sm(format!(
                "Playlist: drill {} of {}",
                dui.playlist_pos + 1,
                dui.playlist.len()
            )));
        }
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
            let dui = &d.ui_state.drill;
            if let Some(next) = dui.playlist_next() {
                if primary_pill_button(ui, &format!("Next: {}", next.name())).clicked() {
                    res.action = Some(UiAction::NextPlaylistDrill);
                }
                if secondary_pill_button(ui, "Retry").clicked() {
                    res.action = Some(UiAction::RestartRound);
                }
            } else {
                if !dui.playlist.is_empty() {
                    ui.label(theme::label_md("Playlist done").color(theme::SUCCESS));
                }
                if primary_pill_button(ui, "Retry").clicked() {
                    res.action = Some(UiAction::RestartRound);
                }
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
            game: Game::Overwatch,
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
    fn playlist_steps_then_stops() {
        let mut ui = DrillUi::load(None);
        assert!(ui.playlist_next().is_none() && ui.advance_playlist().is_none());
        let first = ui.start_playlist(DrillTag::General);
        assert_eq!(first, DrillTag::General.playlist().first().copied());
        let mut n = 1;
        while ui.advance_playlist().is_some() {
            n += 1;
        }
        assert_eq!(n, DrillTag::General.playlist().len());
        assert_eq!(ui.playlist_pos + 1, n);
        ui.clear_playlist();
        assert!(ui.playlist.is_empty() && ui.playlist_pos == 0);
    }

    #[test]
    fn default_ui_opens_on_play_with_valorant() {
        let s = super::super::UiState::new(aim_core::scenario::ScenarioKind::Gridshot, false);
        assert_eq!(s.nav_tab, super::super::NavTab::Play);
        assert_eq!(s.drill.game, Game::Valorant);
    }

    #[test]
    fn set_weapon_saves_only_the_target_game_profile() {
        let dir = std::env::temp_dir().join(format!(
            "aimtrainer_t4_drills_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let mut dui = DrillUi::load(Some(dir.clone()));
        dui.set_weapon(Game::Overwatch, Some("revolver".into()));

        assert!(
            GameProfile::path(&dir, Game::Overwatch).exists(),
            "overwatch profile should be saved"
        );
        assert!(
            !GameProfile::path(&dir, Game::Valorant).exists(),
            "set_weapon for Overwatch must not save Valorant profile"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
