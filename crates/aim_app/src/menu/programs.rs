use super::{Breakpoint, ProgramFilter, UiAction, UiDrawContext, UiFrameResult, info_pill};
use crate::config::ModeOptions;
use crate::theme::{
    self, calibre_card, category_badge, primary_pill_button, secondary_pill_button,
};
use aim_core::drills::{DrillCategory, DrillKind, DrillTag};
use aim_core::profile::Game;
use aim_core::scenario::{
    CategoryGroup, MapTheme, MotionProfile, PlayerBoundsMode, ScenarioCategory, ScenarioKind,
    SpawnerKind, TargetSizeTier, angular_diameter_deg,
};

/// The Play page's two tabs are the game split; General drills run with that game's profile.
pub fn group_of(game: Game) -> CategoryGroup {
    match game {
        Game::Valorant => CategoryGroup::Precision,
        Game::Overwatch => CategoryGroup::Movement,
    }
}

/// One item in the Play sidebar: a map (scenario) or a drill.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayCard {
    Map(ScenarioKind),
    Drill(DrillKind),
}

impl PlayCard {
    pub fn name(self) -> &'static str {
        match self {
            Self::Map(k) => k.display_name(),
            Self::Drill(k) => k.name(),
        }
    }

    pub fn summary(self) -> &'static str {
        match self {
            Self::Map(k) => k.summary(),
            Self::Drill(k) => k.purpose(),
        }
    }

    /// Click / Track / Switch. Drills map their menu category onto the same three.
    pub fn skill(self) -> ScenarioCategory {
        match self {
            Self::Map(k) => k.category(),
            Self::Drill(k) => match k.category() {
                DrillCategory::Tracking => ScenarioCategory::Track,
                DrillCategory::FlickAndTrack => ScenarioCategory::Switch,
                _ => ScenarioCategory::Flick,
            },
        }
    }

    /// The tab the card sits under; General drills follow `game`.
    pub fn group(self, game: Game) -> CategoryGroup {
        match self {
            Self::Map(k) => k.category_group(),
            Self::Drill(k) => k.category_group(game),
        }
    }

    /// Arena look, whether it has cover, and how many targets to draw (1..=3).
    fn preview(self, game: Game) -> (MapTheme, bool, usize) {
        match self {
            Self::Map(k) => {
                let rules = k.rules();
                (
                    k.map_theme(),
                    !rules.cover_boxes.is_empty(),
                    rules.target_count.clamp(1, 3),
                )
            }
            Self::Drill(k) => match k.category_group(game) {
                CategoryGroup::Precision => (MapTheme::PEEK, true, 1),
                CategoryGroup::Movement => (MapTheme::OPEN, false, 1),
            },
        }
    }
}

/// Linear colour to sRGB `Color32`.
fn srgb(c: [f32; 3]) -> egui::Color32 {
    let ch = |x: f32| (x.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0).round() as u8;
    egui::Color32::from_rgb(ch(c[0]), ch(c[1]), ch(c[2]))
}

/// Parameters for the live interactive arena preview in the right detail pane.
struct LivePreviewParams {
    look: MapTheme,
    cover: bool,
    target_count: usize,
    distance_m: f64,
    angular_deg: f64,
    varied_sizes: bool,
    is_grid: bool,
    hud_label: String,
}

/// Interactive arena preview that scales target visual size and depth perspective in real time
/// as the user adjusts Distance (5–85m) and Target Size (Small / Medium / Big / Mixed).
fn draw_live_preview(ui: &egui::Ui, rect: egui::Rect, params: &LivePreviewParams) {
    let p = ui.painter_at(rect);
    let wall_col = srgb(params.look.wall);
    let floor_col = srgb(params.look.floor);
    let grid_col = srgb(params.look.grid);

    // Background walls
    p.rect_filled(rect, 8.0, wall_col);

    // Perspective horizon rises slightly as distance increases (5m..85m -> 0.0..1.0)
    let depth_t = ((params.distance_m - 5.0) / 80.0).clamp(0.0, 1.0) as f32;
    let floor_top = rect.bottom() - rect.height() * (0.34 - 0.10 * depth_t);
    p.rect_filled(
        egui::Rect::from_min_max(egui::pos2(rect.left(), floor_top), rect.max),
        egui::CornerRadius {
            nw: 0,
            ne: 0,
            sw: 8,
            se: 8,
        },
        floor_col,
    );

    // Subtle perspective back-wall inset that shrinks with distance to convey depth
    let inset_x = rect.width() * (0.06 + 0.18 * depth_t);
    let inset_top = rect.height() * (0.06 + 0.12 * depth_t);
    let back_rect = egui::Rect::from_min_max(
        egui::pos2(rect.left() + inset_x, rect.top() + inset_top),
        egui::pos2(rect.right() - inset_x, floor_top),
    );
    let grid_stroke = egui::Stroke::new(1.0, grid_col);
    p.rect_stroke(back_rect, 2.0, grid_stroke, egui::StrokeKind::Inside);

    // Corner perspective lines from outer frame to back wall
    for (outer, inner) in [
        (rect.left_top(), back_rect.left_top()),
        (rect.right_top(), back_rect.right_top()),
        (rect.left_bottom(), back_rect.left_bottom()),
        (rect.right_bottom(), back_rect.right_bottom()),
    ] {
        p.line_segment([outer, inner], grid_stroke);
    }

    // Back-wall grid lines
    for i in 1..=3 {
        let f = i as f32 / 4.0;
        let x = back_rect.left() + back_rect.width() * f;
        p.line_segment(
            [egui::pos2(x, back_rect.top()), egui::pos2(x, back_rect.bottom())],
            grid_stroke,
        );
    }
    for i in 1..=2 {
        let f = i as f32 / 3.0;
        let y = back_rect.top() + back_rect.height() * f;
        p.line_segment(
            [egui::pos2(back_rect.left(), y), egui::pos2(back_rect.right(), y)],
            grid_stroke,
        );
    }

    // Cover boxes if the scenario or drill uses cover
    if params.cover {
        let dark = srgb(params.look.wall.map(|x| x * 0.45));
        for (x, w) in [(0.16, 0.15), (0.68, 0.18)] {
            let left = rect.left() + rect.width() * x;
            p.rect_filled(
                egui::Rect::from_min_max(
                    egui::pos2(left, floor_top - rect.height() * 0.28),
                    egui::pos2(left + rect.width() * w, floor_top + rect.height() * 0.10),
                ),
                3.0,
                dark,
            );
        }
    }

    // Target radius in pixels derived from effective angular diameter (~103° horizontal FOV).
    let base_px = ((params.angular_deg / 103.0) * rect.width() as f64 * 1.45)
        .clamp(3.5, 28.0) as f32;

    let slots: &[(f32, f32)] = if params.is_grid {
        &[
            (0.32, 0.34),
            (0.68, 0.34),
            (0.50, 0.62),
            (0.32, 0.62),
            (0.68, 0.62),
            (0.50, 0.34),
        ]
    } else {
        &[
            (0.50, 0.48),
            (0.30, 0.38),
            (0.72, 0.44),
            (0.40, 0.64),
            (0.62, 0.30),
            (0.24, 0.58),
        ]
    };
    let varied_mults = [0.60_f32, 1.0, 1.55, 0.80, 1.35, 1.15];
    let count = params.target_count.clamp(1, slots.len());
    for (idx, &(ux, uy)) in slots.iter().take(count).enumerate() {
        let cx = back_rect.left() + back_rect.width() * ux;
        let cy = back_rect.top() + back_rect.height() * uy;
        let r = if params.varied_sizes {
            (base_px * varied_mults[idx % varied_mults.len()]).clamp(3.5, 30.0)
        } else {
            base_px
        };
        let center = egui::pos2(cx, cy);
        p.circle_filled(center, r, theme::PRIMARY);
        p.circle_stroke(
            center,
            r,
            egui::Stroke::new(1.2, egui::Color32::from_rgba_unmultiplied(255, 255, 255, 150)),
        );
    }

    // Bottom HUD badge showing live Distance + Size + Count
    let badge_h = 24.0;
    let badge_rect = egui::Rect::from_min_max(
        egui::pos2(rect.left() + 8.0, rect.bottom() - badge_h - 6.0),
        egui::pos2(rect.right() - 8.0, rect.bottom() - 6.0),
    );
    p.rect_filled(
        badge_rect,
        6.0,
        egui::Color32::from_rgba_unmultiplied(12, 14, 18, 195),
    );
    p.text(
        badge_rect.center(),
        egui::Align2::CENTER_CENTER,
        &params.hud_label,
        egui::FontId::proportional(11.5),
        egui::Color32::from_rgb(235, 240, 248),
    );
}

/// The chip word for a skill.
pub fn skill_word(skill: ScenarioCategory) -> &'static str {
    match skill {
        ScenarioCategory::Flick => "Click",
        ScenarioCategory::Track => "Track",
        ScenarioCategory::Switch => "Switch",
    }
}

/// Cards under the tab for `game`, after the skill chip and the search box.
pub fn play_cards(game: Game, filter: ProgramFilter, query: &str) -> Vec<PlayCard> {
    let q = query.trim().to_ascii_lowercase();
    ScenarioKind::ALL
        .into_iter()
        .map(PlayCard::Map)
        .chain(DrillKind::ALL.into_iter().map(PlayCard::Drill))
        .filter(|c| c.group(game) == group_of(game))
        .filter(|c| filter.matches(c.skill()))
        .filter(|c| {
            q.is_empty()
                || c.name().to_ascii_lowercase().contains(&q)
                || c.summary().to_ascii_lowercase().contains(&q)
        })
        .collect()
}

/// Cards shown in the revamped left scroll sidebar. When `show_all_groups` is true, every map
/// and drill across both Precision and Movement is listed together in the sidebar.
pub fn sidebar_cards(
    game: Game,
    filter: ProgramFilter,
    query: &str,
    show_all_groups: bool,
) -> Vec<PlayCard> {
    let q = query.trim().to_ascii_lowercase();
    ScenarioKind::ALL
        .into_iter()
        .map(PlayCard::Map)
        .chain(DrillKind::ALL.into_iter().map(PlayCard::Drill))
        .filter(|c| show_all_groups || c.group(game) == group_of(game))
        .filter(|c| filter.matches(c.skill()))
        .filter(|c| {
            q.is_empty()
                || c.name().to_ascii_lowercase().contains(&q)
                || c.summary().to_ascii_lowercase().contains(&q)
        })
        .collect()
}

/// Effective angular diameter in degrees for a scenario given its per-mode `ModeOptions`.
fn effective_preview_angular_deg(kind: ScenarioKind, opts: &ModeOptions) -> (f64, f64) {
    let base_depth = kind.arena_depth();
    let dist_m = opts
        .distance_override_m
        .unwrap_or(base_depth.nominal_distance_m)
        .clamp(3.0, 90.0);
    let scale = opts.target_size_scale.clamp(0.35, 2.5);
    let deg = if kind.supports_size_tier()
        && let Some(tier_deg) = opts.size_tier.angular_diameter_deg()
    {
        (tier_deg * scale).max(0.3)
    } else if opts.distance_override_m.is_some() {
        let r = kind.rules().target_radius * scale;
        angular_diameter_deg(r, dist_m).max(0.3)
    } else {
        (kind.effective_angular_diameter_deg(TargetSizeTier::Default) * scale).max(0.3)
    };
    (dist_m, deg)
}

/// Starts one map (applying its saved per-mode options) or one drill.
fn play(d: &mut UiDrawContext<'_>, res: &mut UiFrameResult, card: PlayCard) {
    match card {
        PlayCard::Map(kind) => {
            d.ui_state.selected_modes = vec![kind];
            d.ui_state.apply_mode_options(kind, d.scenario_cfg);
            res.action = Some(UiAction::StartPlaylist);
        }
        PlayCard::Drill(kind) => res.action = Some(UiAction::StartDrill(kind)),
    }
}

/// Compact tag summarizing any custom distance or size set for a map in the sidebar.
fn custom_badge_text(opts: &ModeOptions) -> Option<String> {
    if opts.is_default() {
        return None;
    }
    let mut parts = Vec::new();
    if let Some(dist) = opts.distance_override_m {
        parts.push(format!("{}m", dist.round() as i32));
    }
    if opts.varied_target_sizes {
        parts.push("Mix".to_string());
    } else if opts.size_tier != TargetSizeTier::Default {
        let short = match opts.size_tier {
            TargetSizeTier::Micro => "Micro",
            TargetSizeTier::FarMicro => "Far",
            TargetSizeTier::Small => "Small",
            TargetSizeTier::Standard => "Med",
            TargetSizeTier::Large => "Large",
            TargetSizeTier::Giant => "Big",
            TargetSizeTier::Default => "",
        };
        if !short.is_empty() {
            parts.push(short.to_string());
        }
    } else if (opts.target_size_scale - 1.0).abs() > 0.03 {
        parts.push(format!("{:.1}x", opts.target_size_scale));
    }
    if parts.is_empty() {
        Some("Custom".to_string())
    } else {
        Some(parts.join(" · "))
    }
}

/// One clickable row inside the left scroll sidebar.
fn draw_sidebar_row(
    ui: &mut egui::Ui,
    d: &mut UiDrawContext<'_>,
    card: PlayCard,
    selected: bool,
) {
    let skill = card.skill();
    let accent = theme::category_color(skill);
    let fill = if selected {
        theme::SURFACE_CONTAINER_HIGH
    } else {
        theme::SURFACE_CONTAINER_LOW
    };
    let stroke = if selected {
        egui::Stroke::new(1.5, theme::PRIMARY)
    } else {
        egui::Stroke::new(1.0, theme::OUTLINE_VARIANT)
    };

    let best = match card {
        PlayCard::Map(k) => d.ui_state.best_for_scenario(k).map(|(_, s)| s as f64),
        PlayCard::Drill(k) => {
            let dui = &d.ui_state.drill;
            dui.history(k.profile_game(dui.game)).best(k)
        }
    };
    let custom_tag = match card {
        PlayCard::Map(k) => d
            .ui_state
            .mode_options
            .get(k.as_str())
            .and_then(custom_badge_text),
        PlayCard::Drill(_) => None,
    };

    let resp = ui
        .scope_builder(egui::UiBuilder::new().sense(egui::Sense::click()), |ui| {
            egui::Frame::new()
                .fill(fill)
                .stroke(stroke)
                .corner_radius(8.0)
                .inner_margin(egui::Margin::symmetric(10, 7))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        // Colored skill indicator dot
                        let (dot_rect, _) =
                            ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                        ui.painter().circle_filled(dot_rect.center(), 4.0, accent);

                        let title_color = if selected {
                            theme::PRIMARY
                        } else {
                            theme::ON_SURFACE
                        };
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new(card.name())
                                    .size(13.0)
                                    .strong()
                                    .color(title_color),
                            )
                            .truncate(),
                        );
                    });
                    ui.horizontal(|ui| {
                        let kind_tag = match card {
                            PlayCard::Map(_) => skill_word(skill),
                            PlayCard::Drill(_) => "Drill",
                        };
                        ui.label(
                            egui::RichText::new(kind_tag)
                                .size(11.0)
                                .color(accent),
                        );
                        if let Some(tag) = &custom_tag {
                            ui.label(
                                egui::RichText::new(format!("• {tag}"))
                                    .size(11.0)
                                    .color(theme::PRIMARY),
                            );
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let best_txt = match best {
                                Some(b) => format!("Best {b:.0}"),
                                None => "—".to_string(),
                            };
                            ui.label(
                                egui::RichText::new(best_txt)
                                    .size(11.0)
                                    .color(theme::ON_SURFACE_VARIANT),
                            );
                        });
                    });
                });
        })
        .response
        .on_hover_cursor(egui::CursorIcon::PointingHand);

    if resp.clicked() {
        d.ui_state.selected_card = card;
        if let PlayCard::Map(kind) = card {
            d.ui_state.inspected_scenario = Some(kind);
            d.scenario_cfg.kind = kind;
            d.ui_state.apply_mode_options(kind, d.scenario_cfg);
        }
    }
}

/// Top filter controls inside the left sidebar (All / Precision / Movement, Search, Skill).
fn draw_sidebar_filters(ui: &mut egui::Ui, d: &mut UiDrawContext<'_>) {
    ui.horizontal_wrapped(|ui| {
        for (label, all, game) in [
            ("All Maps", true, d.ui_state.drill.game),
            ("Precision", false, Game::Valorant),
            ("Movement", false, Game::Overwatch),
        ] {
            let active = if all {
                d.ui_state.sidebar_show_all
            } else {
                !d.ui_state.sidebar_show_all && d.ui_state.drill.game == game
            };
            let btn = egui::Button::new(theme::label_sm(label).color(if active {
                theme::ON_PRIMARY
            } else {
                theme::ON_SURFACE_VARIANT
            }))
            .fill(if active {
                theme::PRIMARY
            } else {
                theme::SURFACE_CONTAINER_LOW
            })
            .stroke(egui::Stroke::new(1.0, theme::OUTLINE_VARIANT))
            .corner_radius(8.0);
            if ui.add(btn).clicked() {
                d.ui_state.sidebar_show_all = all;
                if !all {
                    d.ui_state.drill.game = game;
                }
            }
        }
    });
    ui.add_space(theme::SP_XS);
    ui.add_sized(
        [ui.available_width(), 28.0],
        egui::TextEdit::singleline(&mut d.ui_state.program_search).hint_text("Search maps..."),
    );
    ui.add_space(theme::SP_XS);
    ui.horizontal_wrapped(|ui| {
        for filter in ProgramFilter::ALL {
            let active = d.ui_state.program_filter == filter;
            let btn = egui::Button::new(theme::label_sm(filter.label()).color(if active {
                theme::ON_PRIMARY
            } else {
                theme::ON_SURFACE_VARIANT
            }))
            .fill(if active {
                theme::PRIMARY
            } else {
                theme::SURFACE_CONTAINER_LOW
            })
            .stroke(egui::Stroke::new(1.0, theme::OUTLINE_VARIANT))
            .corner_radius(8.0);
            if ui.add(btn).clicked() {
                d.ui_state.program_filter = filter;
            }
        }
    });
    ui.add_space(theme::SP_S);
}

/// Right-side panel for a selected Map: Live Preview + Per-Mode Options (Target Size, Distance 5–85m, Speed, etc.).
fn draw_map_detail_panel(
    ui: &mut egui::Ui,
    d: &mut UiDrawContext<'_>,
    res: &mut UiFrameResult,
    kind: ScenarioKind,
) {
    let rules = kind.rules();
    let opts = d.ui_state.mode_options_for(kind);
    let (dist_m, effective_deg) = effective_preview_angular_deg(kind, &opts);
    let target_count = opts.target_count_override.unwrap_or(rules.target_count);
    let varied_active = opts.varied_target_sizes || kind == ScenarioKind::GridshotMultiSize;
    let is_grid = matches!(rules.spawner, SpawnerKind::Grid { .. });

    let motion_label = match rules.motion {
        MotionProfile::Static => "Still",
        MotionProfile::Strafer { .. } => "Side to side",
        MotionProfile::SourceStrafe { .. } => "Strafing",
        MotionProfile::CircleTrack { .. } => "Circling",
        MotionProfile::RandomPath { .. } => "Weaving",
        MotionProfile::Vertical { .. } => "Up and down",
        MotionProfile::ForwardBack { .. } => "In and out",
        MotionProfile::Jumper { .. } => "Jumping",
        MotionProfile::Chasing { .. } => "Chasing",
        MotionProfile::Glider { .. } => "Gliding",
        MotionProfile::Chaos { .. } => "Erratic",
        MotionProfile::Whirl { .. } => "Orbiting",
    };

    let size_name = if varied_active {
        "Mixed Sizes".to_string()
    } else if opts.size_tier != TargetSizeTier::Default {
        opts.size_tier.label().to_string()
    } else {
        format!("{effective_deg:.2}°")
    };

    let hud_label = format!(
        "Distance: {:.0}m (VAL)   •   Target: {}   •   {} Target{}",
        dist_m,
        size_name,
        target_count,
        if target_count == 1 { "" } else { "s" }
    );

    // 1. Hero Preview & Action Card
    calibre_card(ui, |ui| {
        ui.set_width(ui.available_width());
        let (rect, _) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), 190.0),
            egui::Sense::hover(),
        );
        draw_live_preview(
            ui,
            rect,
            &LivePreviewParams {
                look: kind.map_theme(),
                cover: !rules.cover_boxes.is_empty(),
                target_count,
                distance_m: dist_m,
                angular_deg: effective_deg,
                varied_sizes: varied_active,
                is_grid,
                hud_label,
            },
        );
        ui.add_space(theme::SP_M);

        ui.horizontal_wrapped(|ui| {
            ui.label(theme::headline_lg(kind.display_name()));
            category_badge(ui, kind.category());
            info_pill(ui, &format!("{dist_m:.0}m"));
            info_pill(ui, &format!("{effective_deg:.2}°"));
            info_pill(ui, motion_label);
            info_pill(ui, &format!("{} HP", rules.max_hp));
            if let Some((acc, best)) = d.ui_state.best_for_scenario(kind) {
                info_pill(ui, &format!("Best {best} ({:.0}%)", acc * 100.0));
            }
        });
        ui.add_space(theme::SP_XS);
        ui.add(
            egui::Label::new(theme::body_md(kind.summary()).color(theme::ON_SURFACE_VARIANT))
                .wrap(),
        );
        let (purpose, goal) = kind.training_purpose();
        ui.add(
            egui::Label::new(
                theme::body_sm(format!("Purpose: {purpose}  |  Goal: {goal}"))
                    .color(theme::ON_SURFACE_VARIANT),
            )
            .wrap(),
        );
        ui.add_space(theme::SP_M);

        ui.horizontal_wrapped(|ui| {
            if primary_pill_button(ui, "Play Now").clicked() {
                play(d, res, PlayCard::Map(kind));
            }
            let in_queue = d.ui_state.selected_modes.contains(&kind);
            let q_label = if in_queue {
                "In Playlist (Remove)"
            } else {
                "Add to Playlist"
            };
            if secondary_pill_button(ui, q_label).clicked() {
                d.ui_state.toggle_mode(kind);
            }
            if !opts.is_default()
                && secondary_pill_button(ui, "Reset Mode").clicked()
            {
                d.ui_state.reset_mode_options(kind);
                d.scenario_cfg.size_tier = TargetSizeTier::Default;
                d.scenario_cfg.target_size_scale = 1.0;
                d.scenario_cfg.distance_override_m = None;
                d.scenario_cfg.strafe_speed_scale = 1.0;
                d.scenario_cfg.target_count_override = None;
                d.scenario_cfg.varied_target_sizes = false;
                d.scenario_cfg.allow_free_movement = false;
                res.prefs_changed = true;
            }
        });
    });

    ui.add_space(theme::SP_M);

    // 2. Per-Mode Options Card (Target Size, Distance 5-85m, Target Count, Speed, Duration, Movement)
    let mut changed = false;
    calibre_card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(theme::headline_sm(format!(
            "{} Options",
            kind.display_name()
        )));
        ui.add_space(theme::SP_S);

        // --- Target Size ---
        ui.label(theme::label_md("Target Size"));
        if kind.supports_size_tier() {
            let active_tier = d.ui_state.size_tier_for(kind);
            let native_deg = kind.effective_angular_diameter_deg(TargetSizeTier::Default);
            ui.horizontal_wrapped(|ui| {
                // Quick intuitive Small / Medium / Big presets + granular angular tiers
                let chips: [(TargetSizeTier, String); 7] = [
                    (TargetSizeTier::Micro, "Micro (0.35°)".to_string()),
                    (TargetSizeTier::Small, "Small (0.64°)".to_string()),
                    (
                        TargetSizeTier::Default,
                        format!("Medium / Default ({native_deg:.2}°)"),
                    ),
                    (TargetSizeTier::Standard, "Std (1.0°)".to_string()),
                    (TargetSizeTier::Large, "Large (2.2°)".to_string()),
                    (TargetSizeTier::Giant, "Big (4.6°)".to_string()),
                    (TargetSizeTier::FarMicro, "Far Micro (0.45°)".to_string()),
                ];
                for (tier, label) in chips {
                    let selected = active_tier == tier;
                    let btn = egui::Button::new(theme::label_sm(label).color(if selected {
                        theme::ON_PRIMARY
                    } else {
                        theme::ON_SURFACE_VARIANT
                    }))
                    .fill(if selected {
                        theme::PRIMARY
                    } else {
                        theme::SURFACE_CONTAINER_LOW
                    })
                    .stroke(egui::Stroke::new(1.0, theme::OUTLINE_VARIANT))
                    .corner_radius(8.0);
                    if ui.add(btn).clicked() {
                        d.ui_state.set_size_tier_for(kind, tier);
                        d.scenario_cfg.size_tier = tier;
                        changed = true;
                    }
                }
            });
        }
        ui.add_space(theme::SP_XS);
        ui.horizontal_wrapped(|ui| {
            let m = d.ui_state.mode_options_mut(kind);
            ui.label(theme::body_sm("Size Scale:"));
            if ui
                .add(
                    egui::Slider::new(&mut m.target_size_scale, 0.4..=2.5)
                        .fixed_decimals(2)
                        .suffix("x"),
                )
                .changed()
            {
                changed = true;
            }
            if ui
                .checkbox(&mut m.varied_target_sizes, "Mixed Sizes")
                .on_hover_text("Spawn small, medium, and large targets simultaneously.")
                .changed()
            {
                changed = true;
            }
        });

        ui.add_space(theme::SP_S);
        ui.separator();
        ui.add_space(theme::SP_S);

        // --- Distance (5–85m in VALORANT units) ---
        let base_dist = kind.arena_depth().nominal_distance_m;
        ui.horizontal(|ui| {
            ui.label(theme::label_md("Target Distance (5–85m VALORANT units)"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let txt = match d.ui_state.mode_options_for(kind).distance_override_m {
                    Some(v) => format!("{v:.0}m (Custom)"),
                    None => format!("{base_dist:.1}m (Default)"),
                };
                ui.label(theme::label_sm(txt).color(theme::PRIMARY));
            });
        });
        ui.horizontal_wrapped(|ui| {
            let mut slider_val = d
                .ui_state
                .mode_options_for(kind)
                .distance_override_m
                .unwrap_or(base_dist)
                .clamp(5.0, 85.0);
            if ui
                .add(
                    egui::Slider::new(&mut slider_val, 5.0..=85.0)
                        .step_by(1.0)
                        .fixed_decimals(0)
                        .suffix(" m"),
                )
                .changed()
            {
                d.ui_state.mode_options_mut(kind).distance_override_m = Some(slider_val);
                changed = true;
            }
        });
        ui.horizontal_wrapped(|ui| {
            let cur_dist = d.ui_state.mode_options_for(kind).distance_override_m;
            if ui
                .selectable_label(cur_dist.is_none(), format!("Default ({base_dist:.0}m)"))
                .clicked()
            {
                d.ui_state.mode_options_mut(kind).distance_override_m = None;
                changed = true;
            }
            for preset in [5.0_f64, 10.0, 20.0, 40.0, 60.0, 80.0] {
                let active = cur_dist.is_some_and(|v| (v - preset).abs() < 0.5);
                if ui
                    .selectable_label(active, format!("{}m", preset as u32))
                    .clicked()
                {
                    d.ui_state.mode_options_mut(kind).distance_override_m = Some(preset);
                    changed = true;
                }
            }
        });

        ui.add_space(theme::SP_S);
        ui.separator();
        ui.add_space(theme::SP_S);

        // --- Gameplay & Movement Options ---
        ui.label(theme::label_md("Mode Gameplay"));
        ui.horizontal_wrapped(|ui| {
            let cur_cnt = d.ui_state.mode_options_for(kind).target_count_override;
            ui.label(theme::body_sm("Targets:"));
            if ui
                .selectable_label(cur_cnt.is_none(), format!("Default ({})", rules.target_count))
                .clicked()
            {
                d.ui_state.mode_options_mut(kind).target_count_override = None;
                changed = true;
            }
            for n in [1_usize, 2, 3, 4, 5, 6] {
                if ui.selectable_label(cur_cnt == Some(n), format!("{n}")).clicked() {
                    d.ui_state.mode_options_mut(kind).target_count_override = Some(n);
                    changed = true;
                }
            }
        });

        ui.horizontal_wrapped(|ui| {
            let m = d.ui_state.mode_options_mut(kind);
            ui.label(theme::body_sm("Strafe Speed:"));
            if ui
                .add(
                    egui::Slider::new(&mut m.strafe_speed_scale, 0.25..=2.5)
                        .fixed_decimals(2)
                        .suffix("x"),
                )
                .changed()
            {
                changed = true;
            }
            for (lbl, val) in [("Slow", 0.5_f64), ("1.0x", 1.0), ("Fast", 1.5), ("Hyper", 2.0)] {
                let active = (m.strafe_speed_scale - val).abs() < 0.02;
                if ui.selectable_label(active, lbl).clicked() {
                    m.strafe_speed_scale = val;
                    changed = true;
                }
            }
        });

        ui.horizontal_wrapped(|ui| {
            let cur_dur = d.ui_state.mode_options_for(kind).duration_secs;
            ui.label(theme::body_sm("Duration:"));
            if ui.selectable_label(cur_dur.is_none(), "Default").clicked() {
                d.ui_state.mode_options_mut(kind).duration_secs = None;
                changed = true;
            }
            for secs in [15.0_f64, 30.0, 60.0, 90.0] {
                let active = cur_dur.is_some_and(|v| (v - secs).abs() < 0.5);
                if ui
                    .selectable_label(active, format!("{}s", secs as u32))
                    .clicked()
                {
                    d.ui_state.mode_options_mut(kind).duration_secs = Some(secs);
                    changed = true;
                }
            }
        });

        ui.horizontal_wrapped(|ui| {
            let m = d.ui_state.mode_options_mut(kind);
            if ui
                .checkbox(&mut m.allow_free_movement, "Free WASD Movement")
                .changed()
            {
                changed = true;
            }
            ui.label(theme::body_sm("Bounds:"));
            for mode in PlayerBoundsMode::ALL {
                let active = d.scenario_cfg.bounds_mode == mode;
                let lbl = match mode {
                    PlayerBoundsMode::OpenArena => "Open Arena",
                    PlayerBoundsMode::WalledZone => "Walled Zone",
                };
                if ui.selectable_label(active, lbl).clicked() {
                    d.scenario_cfg.bounds_mode = mode;
                    changed = true;
                }
            }
            if d.scenario_cfg.bounds_mode == PlayerBoundsMode::WalledZone
                && ui
                    .checkbox(d.show_boundary_walls, "Show Walls")
                    .changed()
            {
                changed = true;
            }
        });
    });

    if changed {
        d.ui_state.apply_mode_options(kind, d.scenario_cfg);
        res.prefs_changed = true;
    }
}

/// Right-side panel for a selected Drill: Live Preview + Drill Options + Drill Playlists.
fn draw_drill_detail_panel(
    ui: &mut egui::Ui,
    d: &mut UiDrawContext<'_>,
    res: &mut UiFrameResult,
    kind: DrillKind,
) {
    let game = d.ui_state.drill.game;
    let (look, cover, targets) = PlayCard::Drill(kind).preview(game);
    let best = d
        .ui_state
        .drill
        .history(kind.profile_game(game))
        .best(kind);
    let hud_label = format!(
        "Drill  •  Hitbox {:.2}x  •  Bot Speed {:.2}x  •  {}",
        d.scenario_cfg.sanitized_target_size_scale(),
        d.scenario_cfg.sanitized_strafe_speed_scale(),
        d.scenario_cfg.bounds_mode.label()
    );

    calibre_card(ui, |ui| {
        ui.set_width(ui.available_width());
        let (rect, _) = ui.allocate_exact_size(
            egui::vec2(ui.available_width(), 190.0),
            egui::Sense::hover(),
        );
        draw_live_preview(
            ui,
            rect,
            &LivePreviewParams {
                look,
                cover,
                target_count: targets,
                distance_m: 15.0,
                angular_deg: 1.6 * d.scenario_cfg.sanitized_target_size_scale(),
                varied_sizes: false,
                is_grid: false,
                hud_label,
            },
        );
        ui.add_space(theme::SP_M);
        ui.horizontal_wrapped(|ui| {
            ui.label(theme::headline_lg(kind.name()));
            category_badge(ui, PlayCard::Drill(kind).skill());
            if let Some(b) = best {
                info_pill(ui, &format!("Best {b:.0}"));
            }
        });
        ui.add_space(theme::SP_XS);
        ui.add(
            egui::Label::new(theme::body_md(kind.purpose()).color(theme::ON_SURFACE_VARIANT))
                .wrap(),
        );
        ui.add_space(theme::SP_M);
        if primary_pill_button(ui, "Play Drill").clicked() {
            play(d, res, PlayCard::Drill(kind));
        }
    });

    ui.add_space(theme::SP_M);
    calibre_card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(theme::headline_sm("Drill Options"));
        ui.add_space(theme::SP_S);
        ui.horizontal_wrapped(|ui| {
            ui.label(theme::body_sm("Target / Hitbox Size:"));
            if ui
                .add(
                    egui::Slider::new(&mut d.scenario_cfg.target_size_scale, 0.4..=2.5)
                        .fixed_decimals(2)
                        .suffix("x"),
                )
                .changed()
            {
                res.prefs_changed = true;
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(theme::body_sm("Bot Strafe Speed:"));
            if ui
                .add(
                    egui::Slider::new(&mut d.scenario_cfg.strafe_speed_scale, 0.25..=2.5)
                        .fixed_decimals(2)
                        .suffix("x"),
                )
                .changed()
            {
                res.prefs_changed = true;
            }
            for (lbl, val) in [("Slow", 0.5_f64), ("1.0x", 1.0), ("Fast", 1.5), ("Hyper", 2.0)] {
                let active = (d.scenario_cfg.strafe_speed_scale - val).abs() < 0.02;
                if ui.selectable_label(active, lbl).clicked() {
                    d.scenario_cfg.strafe_speed_scale = val;
                    res.prefs_changed = true;
                }
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(theme::body_sm("Movement Bounds:"));
            for mode in PlayerBoundsMode::ALL {
                let active = d.scenario_cfg.bounds_mode == mode;
                if ui.selectable_label(active, mode.label()).clicked() {
                    d.scenario_cfg.bounds_mode = mode;
                    res.prefs_changed = true;
                }
            }
            if d.scenario_cfg.bounds_mode == PlayerBoundsMode::WalledZone
                && ui
                    .checkbox(d.show_boundary_walls, "Show Boundary Walls")
                    .changed()
            {
                res.prefs_changed = true;
            }
        });
        ui.add_space(theme::SP_S);
        ui.separator();
        ui.add_space(theme::SP_XS);
        ui.horizontal_wrapped(|ui| {
            ui.label(theme::label_md("DRILL PLAYLISTS").color(theme::ON_SURFACE_VARIANT));
            for t in DrillTag::ALL {
                let n = t.playlist().len();
                if secondary_pill_button(ui, &format!("{} ({n})", t.name())).clicked() {
                    res.action = Some(UiAction::StartDrillPlaylist(t));
                }
            }
        });
    });
}

/// Compact Playlist Queue card shown below the selected map's options.
fn draw_playlist_queue_card(
    ui: &mut egui::Ui,
    d: &mut UiDrawContext<'_>,
    res: &mut UiFrameResult,
) {
    calibre_card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(theme::headline_sm(format!(
                "Playlist Queue ({})",
                d.ui_state.selected_modes.len()
            )));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let n = d.ui_state.selected_modes.len();
                ui.add_enabled_ui(n > 0, |ui| {
                    if primary_pill_button(ui, &format!("Start Playlist ({n})")).clicked() {
                        res.action = Some(UiAction::StartPlaylist);
                    }
                });
                if ui.small_button("Clear").clicked() {
                    d.ui_state.selected_modes.clear();
                }
            });
        });
        ui.add_space(theme::SP_XS);
        ui.horizontal_wrapped(|ui| {
            if ui.small_button("Flick Pack").clicked() {
                d.ui_state.set_mode_pack(&[
                    ScenarioKind::Gridshot,
                    ScenarioKind::GridshotBig,
                    ScenarioKind::GridshotSmall,
                    ScenarioKind::GridshotMultiSize,
                    ScenarioKind::GridshotLongRange,
                    ScenarioKind::Flick,
                    ScenarioKind::Sixshot,
                    ScenarioKind::Spidershot,
                ]);
            }
            if ui.small_button("Strafe Pack").clicked() {
                d.ui_state.set_mode_pack(&[
                    ScenarioKind::SlowStrafes,
                    ScenarioKind::MediumStrafes,
                    ScenarioKind::RapidStrafes,
                    ScenarioKind::Strafetrack,
                    ScenarioKind::CloseFastStrafes,
                ]);
            }
            if ui.small_button("Track Pack").clicked() {
                d.ui_state.set_mode_pack(&[
                    ScenarioKind::Tracking,
                    ScenarioKind::Strafetrack,
                    ScenarioKind::Spheretrack,
                    ScenarioKind::Speedtrack,
                ]);
            }
            if ui.small_button("TacFPS").clicked() {
                d.ui_state.set_mode_pack(&[
                    ScenarioKind::ValorantHeadPeek,
                    ScenarioKind::Cs2AngleHold,
                    ScenarioKind::Headshot,
                    ScenarioKind::Sixshot,
                    ScenarioKind::Microshot,
                ]);
            }
            if ui.small_button("Switch").clicked() {
                d.ui_state.set_mode_pack(&[
                    ScenarioKind::Pokeball,
                    ScenarioKind::VoxTargetSwitch,
                    ScenarioKind::KinTS,
                    ScenarioKind::Switchtrack,
                    ScenarioKind::TargetSwitch,
                ]);
            }
        });
        if !d.ui_state.selected_modes.is_empty() {
            ui.add_space(theme::SP_XS);
            ui.horizontal_wrapped(|ui| {
                let len = d.ui_state.selected_modes.len();
                for idx in 0..len {
                    let k = d.ui_state.selected_modes[idx];
                    ui.push_id(("queue_chip", idx, k), |ui| {
                        egui::Frame::new()
                            .fill(theme::SURFACE_CONTAINER_LOW)
                            .stroke(egui::Stroke::new(1.0, theme::OUTLINE_VARIANT))
                            .corner_radius(8.0)
                            .inner_margin(egui::Margin::symmetric(8, 3))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(theme::label_sm(format!(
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
    });
}

pub fn draw_programs_page(
    ui: &mut egui::Ui,
    d: &mut UiDrawContext<'_>,
    res: &mut UiFrameResult,
    panel_h: f32,
    bp: Breakpoint,
) {
    let panel_h = panel_h.max(300.0);
    let total_w = ui.available_width().max(260.0);
    let gap = theme::SP_M;
    let stacked = bp == Breakpoint::Compact;
    let sidebar_w = if stacked {
        total_w
    } else {
        (total_w * 0.28).clamp(250.0, 320.0)
    };
    let right_w = if stacked {
        total_w
    } else {
        (total_w - sidebar_w - gap).max(320.0)
    };

    // Keep selected_card synchronized if external code (e.g. tests) set inspected_scenario.
    if let Some(inspected) = d.ui_state.inspected_scenario
        && matches!(d.ui_state.selected_card, PlayCard::Map(k) if k != inspected)
    {
        d.ui_state.selected_card = PlayCard::Map(inspected);
    }

    let draw_sidebar = |ui: &mut egui::Ui, d: &mut UiDrawContext<'_>| {
        calibre_card(ui, |ui| {
            ui.set_width(ui.available_width());
            draw_sidebar_filters(ui, d);
            let cards = sidebar_cards(
                d.ui_state.drill.game,
                d.ui_state.program_filter,
                &d.ui_state.program_search,
                d.ui_state.sidebar_show_all,
            );
            let scroll_h = if stacked {
                220.0
            } else {
                (panel_h - 145.0).max(160.0)
            };
            egui::ScrollArea::vertical()
                .id_salt("play_maps_left_sidebar")
                .max_height(scroll_h)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if cards.is_empty() {
                        ui.label(theme::body_sm("No maps match your filter."));
                        return;
                    }
                    let selected = d.ui_state.selected_card;
                    for card in cards {
                        draw_sidebar_row(ui, d, card, card == selected);
                        ui.add_space(4.0);
                    }
                });
        });
    };

    let draw_right = |ui: &mut egui::Ui, d: &mut UiDrawContext<'_>, res: &mut UiFrameResult| {
        match d.ui_state.selected_card {
            PlayCard::Map(kind) => {
                draw_map_detail_panel(ui, d, res, kind);
                ui.add_space(theme::SP_M);
                draw_playlist_queue_card(ui, d, res);
            }
            PlayCard::Drill(kind) => {
                draw_drill_detail_panel(ui, d, res, kind);
            }
        }
    };

    if stacked {
        draw_sidebar(ui, d);
        ui.add_space(theme::SP_M);
        draw_right(ui, d, res);
    } else {
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(sidebar_w, panel_h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| draw_sidebar(ui, d),
            );
            ui.add_space(gap);
            ui.allocate_ui_with_layout(
                egui::vec2(right_w, panel_h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("play_map_detail_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| draw_right(ui, d, res));
                },
            );
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_card_sits_under_its_category_group_tab() {
        assert_eq!(group_of(Game::Valorant), CategoryGroup::Precision);
        assert_eq!(group_of(Game::Overwatch), CategoryGroup::Movement);
        for game in Game::ALL {
            for c in play_cards(game, ProgramFilter::All, "") {
                let g = match c {
                    PlayCard::Map(k) => k.category_group(),
                    PlayCard::Drill(k) => k.category_group(game),
                };
                assert_eq!(g, group_of(game), "{c:?} under the wrong tab");
            }
        }
        let tabs_with = |c: PlayCard| {
            Game::ALL
                .into_iter()
                .filter(|&g| play_cards(g, ProgramFilter::All, "").contains(&c))
                .count()
        };
        for k in ScenarioKind::ALL {
            assert_eq!(tabs_with(PlayCard::Map(k)), 1, "{k:?}");
        }
        for k in DrillKind::ALL {
            assert!(tabs_with(PlayCard::Drill(k)) >= 1, "{k:?}");
        }
    }

    #[test]
    fn skill_chip_and_search_narrow_the_cards() {
        for game in Game::ALL {
            let all = play_cards(game, ProgramFilter::All, "");
            let split: usize = ProgramFilter::ALL[1..]
                .iter()
                .map(|&f| play_cards(game, f, "").len())
                .sum();
            assert_eq!(split, all.len());
        }
        let first = play_cards(Game::Valorant, ProgramFilter::All, "")[0];
        assert!(play_cards(Game::Valorant, ProgramFilter::All, first.name()).contains(&first));
        assert!(play_cards(Game::Valorant, ProgramFilter::All, "zzzz no such map").is_empty());
    }

    #[test]
    fn preview_colours_are_gamma_encoded() {
        assert_eq!(srgb([0.0, 1.0, 0.5]), egui::Color32::from_rgb(0, 255, 186));
        for game in Game::ALL {
            for c in play_cards(game, ProgramFilter::All, "") {
                assert!((1..=3).contains(&c.preview(game).2), "{c:?}");
            }
        }
    }

    #[test]
    fn sidebar_all_maps_includes_every_scenario_and_preview_scales_with_distance() {
        let all = sidebar_cards(Game::Valorant, ProgramFilter::All, "", true);
        for k in ScenarioKind::ALL {
            assert!(
                all.contains(&PlayCard::Map(k)),
                "sidebar missing scenario {k:?}"
            );
        }
        let close = ModeOptions {
            distance_override_m: Some(5.0),
            ..ModeOptions::default()
        };
        let far = ModeOptions {
            distance_override_m: Some(80.0),
            ..ModeOptions::default()
        };
        let (d_close, deg_close) = effective_preview_angular_deg(ScenarioKind::Gridshot, &close);
        let (d_far, deg_far) = effective_preview_angular_deg(ScenarioKind::Gridshot, &far);
        assert!((d_close - 5.0).abs() < 1e-6);
        assert!((d_far - 80.0).abs() < 1e-6);
        assert!(deg_close > deg_far);
    }
}
