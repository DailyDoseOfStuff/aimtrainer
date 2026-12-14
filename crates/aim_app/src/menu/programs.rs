use super::{Breakpoint, ProgramFilter, UiAction, UiDrawContext, UiFrameResult, info_pill};
use crate::theme::{
    self, calibre_card, category_badge, primary_pill_button, secondary_pill_button,
};
use aim_core::drills::{DrillCategory, DrillKind, DrillTag};
use aim_core::profile::Game;
use aim_core::scenario::{
    CategoryGroup, MapTheme, MotionProfile, ScenarioCategory, ScenarioKind, TargetSizeTier,
};

/// The Play page's two tabs are the game split; General drills run with that game's profile.
pub fn group_of(game: Game) -> CategoryGroup {
    match game {
        Game::Valorant => CategoryGroup::Precision,
        Game::Overwatch => CategoryGroup::Movement,
    }
}

/// One card on the Play page: a map or a drill.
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
}

impl PlayCard {
    /// Arena look, whether it has cover, and how many targets to draw (1..=3).
    /// Drills use the look the app gives them in a run.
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

/// Small arena sketch: walls, floor in the lower third, grid lines, cover, targets.
fn draw_preview(ui: &egui::Ui, rect: egui::Rect, look: MapTheme, cover: bool, targets: usize) {
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 6.0, srgb(look.wall));
    let floor_top = rect.bottom() - rect.height() / 3.0;
    p.rect_filled(
        egui::Rect::from_min_max(egui::pos2(rect.left(), floor_top), rect.max),
        egui::CornerRadius {
            nw: 0,
            ne: 0,
            sw: 6,
            se: 6,
        },
        srgb(look.floor),
    );
    let grid = egui::Stroke::new(1.0, srgb(look.grid));
    for i in 1..=4 {
        let x = rect.left() + rect.width() * i as f32 / 5.0;
        p.line_segment(
            [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
            grid,
        );
    }
    for i in 1..=2 {
        let y = rect.top() + rect.height() * i as f32 / 3.0;
        p.line_segment(
            [egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)],
            grid,
        );
    }
    if cover {
        let dark = srgb(look.wall.map(|x| x * 0.5));
        for (x, w) in [(0.18, 0.16), (0.66, 0.2)] {
            let left = rect.left() + rect.width() * x;
            p.rect_filled(
                egui::Rect::from_min_max(
                    egui::pos2(left, floor_top - rect.height() * 0.3),
                    egui::pos2(left + rect.width() * w, floor_top + rect.height() * 0.12),
                ),
                2.0,
                dark,
            );
        }
    }
    for &(x, y) in [(0.5, 0.42), (0.3, 0.3), (0.74, 0.36)].iter().take(targets) {
        let c = egui::pos2(
            rect.left() + rect.width() * x,
            rect.top() + rect.height() * y,
        );
        p.circle_filled(c, 6.0, theme::PRIMARY);
    }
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

/// Starts one map (same path as the old Play Now) or one drill.
fn play(d: &mut UiDrawContext<'_>, res: &mut UiFrameResult, card: PlayCard) {
    match card {
        PlayCard::Map(kind) => {
            d.ui_state.selected_modes = vec![kind];
            d.scenario_cfg.size_tier = d.ui_state.size_tier_for(kind);
            res.action = Some(UiAction::StartPlaylist);
        }
        PlayCard::Drill(kind) => res.action = Some(UiAction::StartDrill(kind)),
    }
}

fn draw_card(
    ui: &mut egui::Ui,
    d: &mut UiDrawContext<'_>,
    res: &mut UiFrameResult,
    card: PlayCard,
) {
    let resp = ui
        .scope_builder(egui::UiBuilder::new().sense(egui::Sense::click()), |ui| {
            calibre_card(ui, |ui| {
                ui.set_width(ui.available_width());
                let (rect, _) = ui.allocate_exact_size(
                    egui::vec2(ui.available_width(), 120.0),
                    egui::Sense::hover(),
                );
                let (look, cover, targets) = card.preview(d.ui_state.drill.game);
                draw_preview(ui, rect, look, cover, targets);
                ui.add_space(theme::SP_S);
                ui.label(theme::headline_sm(card.name()));
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(card.summary())
                            .size(12.0)
                            .color(theme::ON_SURFACE_VARIANT),
                    )
                    .truncate(),
                );
                let skill = card.skill();
                ui.label(theme::label_md(skill_word(skill)).color(theme::category_color(skill)));
                let best = match card {
                    PlayCard::Map(k) => d.ui_state.best_for_scenario(k).map(|(_, s)| s as f64),
                    PlayCard::Drill(k) => {
                        let dui = &d.ui_state.drill;
                        dui.history(k.profile_game(dui.game)).best(k)
                    }
                };
                ui.label(theme::label_sm(match best {
                    Some(b) => format!("Best {b:.0}"),
                    None => "Not played".to_string(),
                }));
                if primary_pill_button(ui, "Play").clicked() {
                    play(d, res, card);
                }
            });
        })
        .response;
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if let PlayCard::Map(kind) = card
        && resp.clicked()
    {
        d.ui_state.inspected_scenario = Some(kind);
    }
}

fn draw_header(ui: &mut egui::Ui, d: &mut UiDrawContext<'_>, res: &mut UiFrameResult) {
    ui.horizontal_wrapped(|ui| {
        for (game, label) in [
            (Game::Valorant, "Precision (Valorant style)"),
            (Game::Overwatch, "Movement (Overwatch style)"),
        ] {
            let active = d.ui_state.drill.game == game;
            let btn = egui::Button::new(theme::headline_sm(label).color(if active {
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
            .corner_radius(10.0)
            .min_size(egui::vec2(0.0, 44.0));
            if ui.add(btn).clicked() {
                d.ui_state.drill.game = game;
            }
        }
    });
    ui.add_space(theme::SP_S);
    ui.horizontal_wrapped(|ui| {
        ui.add_sized(
            [ui.available_width().min(320.0), 28.0],
            egui::TextEdit::singleline(&mut d.ui_state.program_search).hint_text("Search maps..."),
        );
        for filter in ProgramFilter::ALL {
            let active = d.ui_state.program_filter == filter;
            let btn = egui::Button::new(theme::label_md(filter.label()).color(if active {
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
            .corner_radius(10.0);
            if ui.add(btn).clicked() {
                d.ui_state.program_filter = filter;
            }
        }
    });
    ui.add_space(theme::SP_S);
    ui.horizontal_wrapped(|ui| {
        ui.label(theme::label_md("DRILL PLAYLISTS").color(theme::ON_SURFACE_VARIANT));
        for t in DrillTag::ALL {
            let n = t.playlist().len();
            if secondary_pill_button(ui, &format!("{} ({n})", t.name()))
                .on_hover_text(format!(
                    "Play all {n} {} drills in order, one round each",
                    t.name()
                ))
                .clicked()
            {
                res.action = Some(UiAction::StartDrillPlaylist(t));
            }
        }
    });
    ui.add_space(theme::SP_M);
}

pub fn draw_programs_page(
    ui: &mut egui::Ui,
    d: &mut UiDrawContext<'_>,
    res: &mut UiFrameResult,
    panel_h: f32,
    bp: Breakpoint,
) {
    draw_header(ui, d, res);
    let panel_h = (panel_h - ui.min_rect().height()).max(240.0);
    let total_w = ui.available_width().max(260.0);
    let gap = theme::SP_L;
    let stacked = bp == Breakpoint::Compact;
    let right_w = if stacked {
        total_w
    } else {
        ((total_w - gap) * 0.34).clamp(300.0, 420.0)
    };
    let details = d.ui_state.inspected_scenario.is_some();
    let left_w = if stacked || !details {
        total_w
    } else {
        (total_w - gap - right_w).max(260.0)
    };
    let cols = match bp {
        Breakpoint::Wide => 3,
        Breakpoint::Medium => 2,
        Breakpoint::Compact => 1,
    };

    let draw_grid = |ui: &mut egui::Ui, d: &mut UiDrawContext<'_>, res: &mut UiFrameResult| {
        let cards = play_cards(
            d.ui_state.drill.game,
            d.ui_state.program_filter,
            &d.ui_state.program_search,
        );
        if cards.is_empty() {
            ui.label(theme::body_sm("No maps match your search."));
            return;
        }
        for row in cards.chunks(cols) {
            ui.columns(cols, |cols_ui| {
                for (i, &card) in row.iter().enumerate() {
                    draw_card(&mut cols_ui[i], d, res, card);
                }
            });
            ui.add_space(theme::SP_M);
        }
    };

    let draw_detail_and_queue = |ui: &mut egui::Ui,
                                 d: &mut UiDrawContext<'_>,
                                 res: &mut UiFrameResult| {
        let Some(kind) = d.ui_state.inspected_scenario else {
            return;
        };
        let depth = kind.arena_depth();
        let rules = kind.rules();
        let active_tier = d.ui_state.size_tier_for(kind);
        let effective_deg = kind.effective_angular_diameter_deg(active_tier);
        let effective_radius = kind.effective_radius(active_tier);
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

        calibre_card(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                if ui.small_button("Close").clicked() {
                    d.ui_state.inspected_scenario = None;
                }
                category_badge(ui, kind.category());
                info_pill(ui, &format!("Dist {:.1}m", depth.nominal_distance_m));
                info_pill(ui, &format!("Size {effective_deg:.2}°"));
                info_pill(ui, motion_label);
                info_pill(ui, &format!("{} HP", rules.max_hp));
            });
            let (purpose, goal) = kind.training_purpose();
            ui.add_space(theme::SP_S);
            ui.label(theme::headline_lg(kind.display_name()));
            ui.add(
                egui::Label::new(theme::body_md(kind.summary()).color(theme::ON_SURFACE_VARIANT))
                    .wrap(),
            );
            ui.add_space(theme::SP_XS);
            ui.add(egui::Label::new(theme::body_md(format!("Purpose: {purpose}"))).wrap());
            ui.add(egui::Label::new(theme::body_md(format!("Goal: {goal}"))).wrap());
            ui.add_space(theme::SP_M);
            draw_depth_schematic(
                ui,
                kind,
                effective_radius,
                (panel_h * 0.24).clamp(145.0, 240.0),
            );
            if kind.supports_size_tier() {
                ui.add_space(theme::SP_S);
                ui.horizontal_wrapped(|ui| {
                    ui.label(theme::label_md("Target Size:"));
                    if kind == ScenarioKind::Microshot {
                        let tiers = [
                            (TargetSizeTier::Standard, "1.0°"),
                            (TargetSizeTier::Small, "0.64° (Default)"),
                            (TargetSizeTier::FarMicro, "0.45°"),
                        ];
                        for (tier, label) in tiers {
                            let selected = match active_tier {
                                TargetSizeTier::Default => tier == TargetSizeTier::Small,
                                other => other == tier,
                            };
                            let btn =
                                egui::Button::new(theme::label_sm(label).color(if selected {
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
                                .corner_radius(10.0);
                            if ui.add(btn).clicked() {
                                let stored = if tier == TargetSizeTier::Small {
                                    TargetSizeTier::Default
                                } else {
                                    tier
                                };
                                d.ui_state.set_size_tier_for(kind, stored);
                                d.scenario_cfg.size_tier = stored;
                            }
                        }
                    } else {
                        let native_deg =
                            kind.effective_angular_diameter_deg(TargetSizeTier::Default);
                        for (tier, label) in [
                            (
                                TargetSizeTier::Default,
                                format!("Default ({native_deg:.2}°)"),
                            ),
                            (TargetSizeTier::Standard, "1.0°".to_string()),
                            (TargetSizeTier::Small, "0.64°".to_string()),
                            (TargetSizeTier::FarMicro, "0.45°".to_string()),
                        ] {
                            let selected = active_tier == tier;
                            let btn =
                                egui::Button::new(theme::label_sm(label).color(if selected {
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
                                .corner_radius(10.0);
                            if ui.add(btn).clicked() {
                                d.ui_state.set_size_tier_for(kind, tier);
                                d.scenario_cfg.size_tier = tier;
                            }
                        }
                    }
                });
            }
            ui.add_space(theme::SP_M);
            ui.horizontal_wrapped(|ui| {
                if primary_pill_button(ui, "Play").clicked() {
                    play(d, res, PlayCard::Map(kind));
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

        ui.add_space(theme::SP_M);
        // Playlist Queue Strip
        calibre_card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(theme::headline_sm(format!(
                    "Playlist Queue ({})",
                    d.ui_state.selected_modes.len()
                )));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Clear").clicked() {
                        d.ui_state.selected_modes.clear();
                    }
                });
            });
            ui.add_space(theme::SP_XS);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .small_button(format!("All {}", ScenarioKind::ALL.len()))
                    .clicked()
                {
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
                if ui.small_button("TacFPS").clicked() {
                    d.ui_state.set_mode_pack(&[
                        ScenarioKind::ValorantHeadPeek,
                        ScenarioKind::Cs2AngleHold,
                        ScenarioKind::Headshot,
                        ScenarioKind::Sixshot,
                        ScenarioKind::Microshot,
                    ]);
                }
                if ui.small_button("Reactive").clicked() {
                    d.ui_state.set_mode_pack(&[
                        ScenarioKind::CloseFastStrafes,
                        ScenarioKind::GroundPlaza,
                        ScenarioKind::AirAether,
                        ScenarioKind::Strafetrack,
                        ScenarioKind::Speedtrack,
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
                if ui.small_button("Cognition").clicked() {
                    d.ui_state.set_mode_pack(&[
                        ScenarioKind::ReflexFlick,
                        ScenarioKind::Decisionshot,
                        ScenarioKind::Audiospatial,
                    ]);
                }
            });
            ui.add_space(theme::SP_XS);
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
                                .corner_radius(10.0)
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
            ui.add_space(theme::SP_S);
            ui.horizontal_wrapped(|ui| {
                ui.label(theme::label_md("Round Duration:"));
                if ui
                    .add(
                        egui::DragValue::new(&mut d.scenario_cfg.duration_secs)
                            .range(5.0..=300.0)
                            .speed(1.0)
                            .suffix("s"),
                    )
                    .changed()
                {
                    res.prefs_changed = true;
                }
                for preset in [15.0, 30.0, 60.0] {
                    if ui.small_button(format!("{preset:.0}s")).clicked() {
                        d.scenario_cfg.duration_secs = preset;
                        res.prefs_changed = true;
                    }
                }
                let n = d.ui_state.selected_modes.len();
                ui.add_enabled_ui(n > 0, |ui| {
                    if primary_pill_button(ui, &format!("Start Playlist ({n})")).clicked() {
                        res.action = Some(UiAction::StartPlaylist);
                    }
                });
            });
        });
    };

    if stacked {
        if details {
            draw_detail_and_queue(ui, d, res);
            ui.add_space(theme::SP_L);
        }
        draw_grid(ui, d, res);
    } else {
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(left_w, panel_h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("play_card_grid")
                        .auto_shrink([false, false])
                        .show(ui, |ui| draw_grid(ui, d, res));
                },
            );
            if !details {
                return;
            }
            ui.add_space(gap);
            ui.allocate_ui_with_layout(
                egui::vec2(right_w, panel_h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("programs_detail_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| draw_detail_and_queue(ui, d, res));
                },
            );
        });
    }
}

fn draw_depth_schematic(ui: &mut egui::Ui, kind: ScenarioKind, effective_radius: f64, height: f32) {
    let depth = kind.arena_depth();
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense::hover(),
    );
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 10.0, theme::SURFACE_DIM);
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

    let a0 = map_pt(depth.arena_bounds_min[0], depth.arena_bounds_max[2]);
    let a1 = map_pt(depth.arena_bounds_max[0], depth.arena_bounds_min[2]);
    let arena_rect = egui::Rect::from_two_pos(a0, a1);
    p.rect_stroke(
        arena_rect,
        4.0,
        egui::Stroke::new(1.2, theme::OUTLINE_VARIANT),
        egui::StrokeKind::Inside,
    );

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

    let eye = map_pt(0.0, 0.0);
    let nom = map_pt(0.0, -(depth.nominal_distance_m as f32));
    p.line_segment([eye, nom], egui::Stroke::new(1.2, theme::SECONDARY));
    p.circle_filled(eye, 5.0, theme::SECONDARY);
    p.circle_filled(
        nom,
        (effective_radius as f32 * 16.0).clamp(3.0, 12.0),
        theme::category_color(kind.category()),
    );

    p.text(
        egui::pos2(rect.right() - theme::SP_M, rect.bottom() - theme::SP_S),
        egui::Align2::RIGHT_BOTTOM,
        format!("Nominal {:.1}m", depth.nominal_distance_m),
        egui::FontId::monospace(12.0),
        theme::PRIMARY,
    );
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
}
