use super::{
    Breakpoint, ProgramFilter, ProgramSort, UiAction, UiDrawContext, UiFrameResult, info_pill,
};
use crate::theme::{
    self, calibre_card, category_badge, primary_pill_button, secondary_pill_button,
};
use aim_core::scenario::{MotionProfile, ScenarioKind, TargetSizeTier};

pub fn draw_programs_page(
    ui: &mut egui::Ui,
    d: &mut UiDrawContext<'_>,
    res: &mut UiFrameResult,
    panel_h: f32,
    bp: Breakpoint,
) {
    let total_w = ui.available_width().max(260.0);
    let gap = theme::SP_L;
    let stacked = bp == Breakpoint::Compact;
    let left_w = if stacked {
        total_w
    } else if bp == Breakpoint::Medium {
        ((total_w - gap) * 0.36).clamp(260.0, 360.0)
    } else {
        ((total_w - gap) * 0.34).clamp(280.0, 420.0)
    };
    let right_w = if stacked {
        total_w
    } else {
        (total_w - gap - left_w).max(320.0)
    };

    let draw_scenario_list_card = |ui: &mut egui::Ui, d: &mut UiDrawContext<'_>| {
        calibre_card(ui, |ui| {
            if !stacked {
                ui.set_min_height((panel_h - theme::SP_XL * 1.5).max(240.0));
            }
            ui.label(theme::headline_md("Programs & Maps"));
            ui.add_space(theme::SP_XS);
            ui.horizontal(|ui| {
                let search_w = (ui.available_width() - 110.0).max(120.0);
                ui.add_sized(
                    [search_w, 28.0],
                    egui::TextEdit::singleline(&mut d.ui_state.program_search)
                        .hint_text("Search scenarios..."),
                );
                egui::ComboBox::from_id_salt("programs_sort_combo")
                    .width(96.0)
                    .selected_text(d.ui_state.program_sort.label())
                    .show_ui(ui, |ui| {
                        for sort in ProgramSort::ALL {
                            ui.selectable_value(&mut d.ui_state.program_sort, sort, sort.label());
                        }
                    });
            });
            ui.add_space(theme::SP_XS);
            ui.horizontal_wrapped(|ui| {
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

            let query = d.ui_state.program_search.trim().to_ascii_lowercase();
            let mut filtered: Vec<ScenarioKind> = ScenarioKind::ALL
                .iter()
                .copied()
                .filter(|k| d.ui_state.program_filter.matches(k.category()))
                .filter(|k| {
                    query.is_empty()
                        || k.display_name().to_ascii_lowercase().contains(&query)
                        || k.as_str().to_ascii_lowercase().contains(&query)
                        || k.summary().to_ascii_lowercase().contains(&query)
                })
                .collect();
            match d.ui_state.program_sort {
                ProgramSort::Default => {}
                ProgramSort::Name => {
                    filtered.sort_by_key(|k| k.display_name());
                }
                ProgramSort::Pb => {
                    filtered.sort_by(|a, b| {
                        let pa = d
                            .ui_state
                            .best_for_scenario(*a)
                            .map(|(acc, _)| acc)
                            .unwrap_or(-1.0);
                        let pb = d
                            .ui_state
                            .best_for_scenario(*b)
                            .map(|(acc, _)| acc)
                            .unwrap_or(-1.0);
                        pb.total_cmp(&pa)
                            .then_with(|| a.display_name().cmp(b.display_name()))
                    });
                }
                ProgramSort::Category => {
                    filtered.sort_by(|a, b| {
                        let ca = format!("{:?}", a.category());
                        let cb = format!("{:?}", b.category());
                        ca.cmp(&cb)
                            .then_with(|| a.display_name().cmp(b.display_name()))
                    });
                }
            }

            let list_scroll = egui::ScrollArea::vertical()
                .id_salt("programs_scenario_list")
                .auto_shrink([false, false]);
            let list_scroll = if stacked {
                list_scroll.max_height((panel_h * 0.45).clamp(240.0, 420.0))
            } else {
                list_scroll
            };
            list_scroll.show(ui, |ui| {
                if filtered.is_empty() {
                    ui.label(theme::body_sm("No scenarios match your search."));
                    return;
                }
                for kind in filtered {
                    let selected = d.ui_state.inspected_scenario == kind;
                    let depth = kind.arena_depth();
                    let rules = kind.rules();
                    let item_id = ui.make_persistent_id(("scenario_row", kind));
                    let hovered_prev = ui
                        .ctx()
                        .data(|data| data.get_temp::<bool>(item_id))
                        .unwrap_or(false);
                    let focused_prev = ui.ctx().memory(|m| m.has_focus(item_id));
                    let fill = if selected || hovered_prev {
                        theme::SURFACE_CONTAINER
                    } else {
                        theme::SURFACE_CONTAINER_LOW
                    };
                    let stroke = if focused_prev {
                        egui::Stroke::new(1.5, theme::SECONDARY)
                    } else if selected {
                        egui::Stroke::new(1.5, theme::PRIMARY)
                    } else {
                        egui::Stroke::new(1.0, theme::OUTLINE_VARIANT)
                    };
                    let resp = egui::Frame::new()
                        .fill(fill)
                        .stroke(stroke)
                        .corner_radius(10.0)
                        .inner_margin(theme::SP_M)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                category_badge(ui, kind.category());
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        let pb = match d.ui_state.best_for_scenario(kind) {
                                            Some((acc, _)) => format!("PB {acc:.1}%"),
                                            None => "UNPLAYED".to_string(),
                                        };
                                        ui.label(theme::label_sm(pb));
                                    },
                                );
                            });
                            ui.add_space(theme::SP_XS);
                            ui.label(theme::headline_sm(kind.display_name()));
                            let tier = d.ui_state.size_tier_for(kind);
                            let deg = kind.effective_angular_diameter_deg(tier);
                            ui.label(theme::label_sm(format!(
                                "{:.1}m dist · {:.2}° · {}x",
                                depth.nominal_distance_m, deg, rules.target_count
                            )));
                        })
                        .response
                        .interact(egui::Sense::click());
                    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
                    ui.ctx()
                        .data_mut(|data| data.insert_temp(item_id, resp.hovered()));
                    if resp.clicked() {
                        d.ui_state.inspected_scenario = kind;
                    }
                    ui.add_space(theme::SP_S);
                }
            });
        });
    };

    let draw_detail_and_queue = |ui: &mut egui::Ui,
                                 d: &mut UiDrawContext<'_>,
                                 res: &mut UiFrameResult| {
        let kind = d.ui_state.inspected_scenario;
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
                category_badge(ui, kind.category());
                info_pill(ui, &format!("Dist {:.1}m", depth.nominal_distance_m));
                info_pill(ui, &format!("Size {effective_deg:.2}°"));
                info_pill(ui, &format!("Radius {effective_radius:.3}m"));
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
            let (purpose, goal) = kind.training_purpose();
            ui.add_space(theme::SP_S);
            ui.label(theme::headline_lg(kind.display_name()));
            ui.add(
                egui::Label::new(theme::body_md(kind.summary()).color(theme::ON_SURFACE_VARIANT))
                    .wrap(),
            );
            ui.add_space(theme::SP_XS);
            ui.horizontal_wrapped(|ui| {
                info_pill(ui, &format!("Purpose: {purpose}"));
                info_pill(ui, &format!("Goal: {goal}"));
            });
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
                if primary_pill_button(ui, "Play Now").clicked() {
                    d.ui_state.selected_modes = vec![kind];
                    d.scenario_cfg.size_tier = d.ui_state.size_tier_for(kind);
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
        draw_scenario_list_card(ui, d);
        ui.add_space(theme::SP_L);
        draw_detail_and_queue(ui, d, res);
    } else {
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(left_w, panel_h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| draw_scenario_list_card(ui, d),
            );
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
        egui::pos2(rect.left() + theme::SP_M, rect.top() + theme::SP_S),
        egui::Align2::LEFT_TOP,
        format!(
            "TOP-DOWN ARENA BOUNDS: X[{:.0}, {:.0}]m  Z[{:.0}, {:.0}]m",
            depth.arena_bounds_min[0],
            depth.arena_bounds_max[0],
            depth.arena_bounds_min[2],
            depth.arena_bounds_max[2],
        ),
        egui::FontId::monospace(12.0),
        theme::ON_SURFACE_VARIANT,
    );
    p.text(
        egui::pos2(rect.right() - theme::SP_M, rect.bottom() - theme::SP_S),
        egui::Align2::RIGHT_BOTTOM,
        format!("Nominal {:.1}m", depth.nominal_distance_m),
        egui::FontId::monospace(12.0),
        theme::PRIMARY,
    );
}
