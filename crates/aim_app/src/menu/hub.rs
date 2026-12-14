use super::crosshair::draw_crosshair_preview;
use super::{
    Breakpoint, MAX_RECENT_SESSIONS, NavTab, RecentSessionEntry, UiAction, UiDrawContext,
    UiFrameResult, WARMUP_PACK, benchmark_status_label, draw_benchmark_pill,
};
use crate::theme::{
    self, calibre_card, category_badge, primary_pill_button, secondary_pill_button,
};
use aim_core::scenario::ScenarioKind;

pub fn draw_hub_page(
    ui: &mut egui::Ui,
    d: &mut UiDrawContext<'_>,
    res: &mut UiFrameResult,
    bp: Breakpoint,
) {
    let total_w = ui.available_width().max(260.0);
    let gap = theme::SP_L;
    let stacked = bp == Breakpoint::Compact;
    let left_w = if stacked {
        total_w
    } else {
        ((total_w - gap) * 0.66).max(320.0)
    };
    let right_w = if stacked {
        total_w
    } else {
        (total_w - gap - left_w).max(240.0)
    };

    let draw_left = |ui: &mut egui::Ui, d: &mut UiDrawContext<'_>, res: &mut UiFrameResult| {
        // Hero Featured Warm-up Card
        calibre_card(ui, |ui| {
            let inner_w = ui.available_width().max(200.0);
            let stack_hero = bp == Breakpoint::Compact || inner_w < 540.0;
            let draw_hero_copy = |ui: &mut egui::Ui,
                                  d: &mut UiDrawContext<'_>,
                                  res: &mut UiFrameResult| {
                ui.horizontal(|ui| {
                    egui::Frame::new()
                        .fill(theme::SURFACE_VARIANT)
                        .corner_radius(10.0)
                        .inner_margin(egui::Margin::symmetric(8, 3))
                        .show(ui, |ui| {
                            ui.label(theme::label_sm(format!(
                                "DAILY ROUTINE · {} DRILLS",
                                WARMUP_PACK.len()
                            )));
                        });
                });
                ui.add_space(theme::SP_XS);
                ui.add(egui::Label::new(theme::display_lg("Precision Warm-up")).wrap());
                ui.add_space(theme::SP_XS);
                ui.add(
                    egui::Label::new(
                        theme::body_md(
                            "Four-stage sequence covering micro-flicks, reactive strafe tracking, radial resets, and 3D target switching.",
                        )
                        .color(theme::ON_SURFACE_VARIANT),
                    )
                    .wrap(),
                );
                ui.add_space(theme::SP_M);
                ui.horizontal_wrapped(|ui| {
                    if primary_pill_button(ui, "Launch Warm-up").clicked() {
                        d.ui_state.set_mode_pack(&WARMUP_PACK);
                        res.action = Some(UiAction::StartPlaylist);
                    }
                    if secondary_pill_button(ui, "Browse Programs").clicked() {
                        d.ui_state.nav_tab = NavTab::Programs;
                    }
                    if secondary_pill_button(ui, "AI Sensitivity Finder").clicked() {
                        res.action = Some(UiAction::OpenSensFinderSetup);
                    }
                });
            };

            if stack_hero {
                draw_hero_copy(ui, d, res);
                if bp != Breakpoint::Compact {
                    ui.add_space(theme::SP_M);
                    draw_hero_range_preview(ui, inner_w, 150.0);
                }
            } else {
                let text_w = (inner_w * 0.60).floor();
                let preview_w = (inner_w - text_w - theme::SP_L).max(120.0);
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(
                        egui::vec2(text_w, 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| draw_hero_copy(ui, d, res),
                    );
                    ui.add_space(theme::SP_M);
                    draw_hero_range_preview(ui, preview_w, 180.0);
                });
            }
        });

        ui.add_space(theme::SP_L);
        // Quick-start drills header
        ui.horizontal_wrapped(|ui| {
            ui.label(theme::headline_md("Quick-start drills"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(
                            theme::label_md(format!(
                                "View all {} scenarios ->",
                                ScenarioKind::ALL.len()
                            ))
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
        ui.add_space(theme::SP_S);

        // Quick-start drill cards: measure available width at call site and equalize row height
        let drills = [
            ScenarioKind::Gridshot,
            ScenarioKind::Strafetrack,
            ScenarioKind::Switchtrack,
        ];
        let card_gap = theme::SP_M;
        let avail_cards_w = ui.available_width().max(200.0);
        let cols = match bp {
            Breakpoint::Wide if avail_cards_w >= 540.0 => 3,
            Breakpoint::Compact => 1,
            _ if avail_cards_w >= 340.0 => 2,
            _ => 1,
        };
        let card_w = ((avail_cards_w - card_gap * (cols as f32 - 1.0)) / cols as f32).max(140.0);
        for (row_idx, row) in drills.chunks(cols).enumerate() {
            let row_id = egui::Id::unique(("hub_drill_row_top_h", cols, row_idx));
            let target_top_h = ui
                .ctx()
                .data(|data| data.get_temp::<f32>(row_id))
                .unwrap_or(112.0);
            let mut max_top_h = 0.0_f32;
            ui.horizontal_top(|ui| {
                for (idx, kind) in row.iter().copied().enumerate() {
                    if idx > 0 {
                        ui.add_space(card_gap);
                    }
                    ui.allocate_ui_with_layout(
                        egui::vec2(card_w, 0.0),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            calibre_card(ui, |ui| {
                                let top_resp = ui.vertical(|ui| {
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
                                    ui.add_space(theme::SP_XS);
                                    let (purpose, goal) = kind.training_purpose();
                                    ui.label(theme::headline_sm(kind.display_name()));
                                    ui.add(egui::Label::new(theme::body_sm(purpose)).wrap());
                                    ui.add(
                                        egui::Label::new(
                                            theme::label_sm(goal).color(theme::SECONDARY),
                                        )
                                        .wrap(),
                                    );
                                });
                                let top_h = top_resp.response.rect.height();
                                max_top_h = max_top_h.max(top_h);
                                ui.add_space((target_top_h - top_h).max(0.0) + theme::SP_S);
                                ui.separator();
                                ui.add_space(theme::SP_XS);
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
            if max_top_h > 0.0 {
                ui.ctx()
                    .data_mut(|data| data.insert_temp(row_id, max_top_h));
            }
            ui.add_space(card_gap);
        }

        ui.add_space(theme::SP_XS);
        // Recent Sessions table (drop low-value TTK column on Compact instead of nested horizontal scroll)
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
            ui.add_space(theme::SP_S);
            if d.ui_state.recent_sessions.is_empty() {
                ui.add(
                    egui::Label::new(theme::body_sm(
                        "Complete any scenario or warm-up run to populate session telemetry.",
                    ))
                    .wrap(),
                );
            } else {
                let show_ttk = bp != Breakpoint::Compact;
                let cols = if show_ttk { 4 } else { 3 };
                egui::Grid::new("recent_sessions_table")
                    .num_columns(cols)
                    .spacing([theme::SP_XL, theme::SP_XS])
                    .show(ui, |ui| {
                        ui.label(theme::label_sm("SCENARIO"));
                        ui.label(theme::label_sm("SCORE"));
                        ui.label(theme::label_sm("ACCURACY"));
                        if show_ttk {
                            ui.label(theme::label_sm("TTK AVG"));
                        }
                        ui.end_row();
                        for entry in d.ui_state.recent_sessions.iter().take(6) {
                            ui.add(
                                egui::Label::new(theme::body_md(entry.kind.display_name()))
                                    .truncate(),
                            );
                            ui.label(theme::mono_sm(format!("{}", entry.score)));
                            let acc_color = if entry.accuracy_pct >= 85.0 {
                                theme::SUCCESS
                            } else {
                                theme::ON_SURFACE
                            };
                            ui.label(
                                theme::mono_sm(format!("{:.1}%", entry.accuracy_pct))
                                    .color(acc_color),
                            );
                            if show_ttk {
                                let ttk_text = if entry.kind.is_tracking() {
                                    "OTR / --".to_string()
                                } else {
                                    format!("{:.0} ms", entry.time_per_kill_ms)
                                };
                                ui.label(theme::mono_sm(ttk_text).color(theme::ON_SURFACE_VARIANT));
                            }
                            ui.end_row();
                        }
                    });
                if let Some((entry, label)) = d
                    .ui_state
                    .recent_sessions
                    .iter()
                    .find_map(|e| benchmark_status_label(e.kind).map(|l| (e, l)))
                {
                    ui.add_space(theme::SP_S);
                    draw_benchmark_pill(
                        ui,
                        &format!(
                            "{label} · Score {} ({:.1}%)",
                            entry.score, entry.accuracy_pct
                        ),
                    );
                }
            }
        });
    };

    let draw_right = |ui: &mut egui::Ui, d: &mut UiDrawContext<'_>| {
        // Active Calibration Card
        calibre_card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(theme::headline_sm("Active calibration"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(theme::label_md("Edit").color(theme::SECONDARY))
                                .frame(false),
                        )
                        .clicked()
                    {
                        d.ui_state.nav_tab = NavTab::Settings;
                    }
                });
            });
            ui.add_space(theme::SP_S);
            let avail_w = ui.available_width();
            let cell_w = ((avail_w - theme::SP_M) * 0.5).max(110.0);
            egui::Grid::new("active_calibration_2x2")
                .num_columns(2)
                .min_col_width(cell_w)
                .spacing([theme::SP_M, theme::SP_M])
                .show(ui, |ui| {
                    metric_tile(
                        ui,
                        cell_w,
                        "SENSITIVITY",
                        &format!("{:.1}", d.sens_cfg.cm_per_360()),
                        Some("CM / 360"),
                    );
                    metric_tile(
                        ui,
                        cell_w,
                        "FIELD OF VIEW",
                        &format!("{:.0}°", d.sens_cfg.fov_deg),
                        Some("16:9 HORIZ"),
                    );
                    ui.end_row();
                    metric_tile(
                        ui,
                        cell_w,
                        "MOUSE DPI",
                        &format!("{:.0} DPI", d.sens_cfg.dpi),
                        None,
                    );
                    metric_tile(
                        ui,
                        cell_w,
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

        ui.add_space(theme::SP_M);
        // Active Crosshair Card
        calibre_card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(theme::headline_sm("Active crosshair"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(
                            egui::Button::new(theme::label_md("Tune").color(theme::SECONDARY))
                                .frame(false),
                        )
                        .clicked()
                    {
                        d.ui_state.nav_tab = NavTab::Crosshair;
                    }
                });
            });
            ui.add_space(theme::SP_S);
            draw_crosshair_preview(
                ui,
                *d.crosshair_builder,
                egui::vec2(ui.available_width(), 110.0),
                false,
                super::crosshair::PreviewBg::Arena,
                1,
                d.cosmetics.target_color,
            );
        });

        ui.add_space(theme::SP_M);
        // 7-bar accuracy chart
        calibre_card(ui, |ui| {
            draw_accuracy_chart(ui, &d.ui_state.recent_sessions);
        });
    };

    if stacked {
        draw_left(ui, d, res);
        ui.add_space(theme::SP_L);
        draw_right(ui, d);
    } else {
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(left_w, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| draw_left(ui, d, res),
            );
            ui.add_space(gap);
            ui.allocate_ui_with_layout(
                egui::vec2(right_w, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| draw_right(ui, d),
            );
        });
    }
}

fn metric_tile(ui: &mut egui::Ui, width: f32, label: &str, value: &str, sub: Option<&str>) {
    egui::Frame::new()
        .fill(theme::SURFACE_CONTAINER_LOW)
        .corner_radius(10.0)
        .inner_margin(theme::SP_M)
        .show(ui, |ui| {
            let inner_w = (width - theme::SP_XL).max(80.0);
            ui.set_min_width(inner_w);
            ui.set_max_width(inner_w);
            ui.vertical(|ui| {
                ui.label(theme::label_sm(label));
                let val_rich = if sub.is_some() {
                    theme::mono_lg(value)
                } else {
                    theme::mono_md(value)
                };
                ui.add(egui::Label::new(val_rich).truncate())
                    .on_hover_text(value);
                if let Some(sub_text) = sub {
                    ui.label(theme::label_sm(sub_text));
                }
            });
        });
}

fn draw_hero_range_preview(ui: &mut egui::Ui, width: f32, height: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    let p = ui.painter_at(rect);
    let t = ui.input(|i| i.time) as f32;
    p.rect_filled(rect, 10.0, theme::SURFACE_DIM);
    p.rect_stroke(
        rect,
        10.0,
        egui::Stroke::new(1.0, theme::OUTLINE_VARIANT),
        egui::StrokeKind::Inside,
    );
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
    let targets = [
        (0.28_f32, 0.42_f32, 13.0_f32, 0.0_f32),
        (0.54, 0.35, 16.0, 1.4),
        (0.75, 0.48, 11.0, 2.8),
    ];
    for (nx, ny, r, phase) in targets {
        let pulse = 0.5 + 0.5 * (t * 1.8 + phase).sin();
        let pos = egui::pos2(
            rect.left() + rect.width() * nx,
            rect.top() + rect.height() * ny + (t * 1.2 + phase).sin() * 2.5,
        );
        let halo_alpha = (60.0 + pulse * 80.0) as u8;
        p.circle_filled(
            pos,
            r + 4.0 + pulse * 2.0,
            egui::Color32::from_rgba_unmultiplied(
                theme::PRIMARY_CONTAINER.r(),
                theme::PRIMARY_CONTAINER.g(),
                theme::PRIMARY_CONTAINER.b(),
                halo_alpha,
            ),
        );
        p.circle_filled(pos, r, theme::PRIMARY_CONTAINER);
        p.circle_filled(
            pos - egui::vec2(r * 0.25, r * 0.25),
            r * 0.45,
            theme::PRIMARY,
        );
    }
    let c = rect.center();
    p.circle_stroke(c, 8.0, egui::Stroke::new(1.2, theme::SECONDARY));
    p.circle_filled(c, 1.8, theme::ON_SURFACE);
}

pub(super) fn draw_accuracy_chart(ui: &mut egui::Ui, recent: &[RecentSessionEntry]) {
    let mut entries: Vec<&RecentSessionEntry> = recent.iter().take(7).collect();
    entries.reverse();
    let delta_text = if entries.len() >= 2 {
        let d = entries[entries.len() - 1].accuracy_pct - entries[0].accuracy_pct;
        format!("{:+.1}%", d)
    } else if let Some(last) = entries.last() {
        format!("{:.1}%", last.accuracy_pct)
    } else {
        "NO DATA".to_string()
    };
    ui.horizontal(|ui| {
        ui.label(theme::headline_sm("Recent accuracy"));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let color = if entries.len() >= 2
                && entries[entries.len() - 1].accuracy_pct >= entries[0].accuracy_pct
            {
                theme::SUCCESS
            } else {
                theme::ON_SURFACE_VARIANT
            };
            ui.label(theme::label_sm(delta_text).color(color));
        });
    });
    ui.add_space(theme::SP_XS);
    let (rect, _) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 88.0), egui::Sense::hover());
    let p = ui.painter_at(rect);
    let slots = 7_usize;
    let gap = 6.0;
    let bar_w = ((rect.width() - gap * (slots as f32 - 1.0)) / slots as f32).max(8.0);
    let pad_start = slots.saturating_sub(entries.len());
    for i in 0..slots {
        let x = rect.left() + i as f32 * (bar_w + gap);
        let slot_entry = if i >= pad_start && !entries.is_empty() {
            Some(entries[i - pad_start])
        } else {
            None
        };
        let is_latest = slot_entry.is_some() && i == slots - 1;
        let label = match slot_entry {
            Some(e) => e.kind.display_name().chars().take(4).collect::<String>(),
            None => "—".to_string(),
        };
        if let Some(entry) = slot_entry {
            let v = entry.accuracy_pct.clamp(0.0, 100.0) as f32;
            let frac = (v / 100.0).clamp(0.08, 1.0);
            let bar_h = (rect.height() - 20.0) * frac;
            let bar_rect = egui::Rect::from_min_max(
                egui::pos2(x, rect.bottom() - 18.0 - bar_h),
                egui::pos2(x + bar_w, rect.bottom() - 18.0),
            );
            let fill = if is_latest {
                theme::PRIMARY
            } else {
                theme::SURFACE_CONTAINER_HIGH
            };
            p.rect_filled(bar_rect, 4.0, fill);
            let hit_resp = ui.interact(
                bar_rect,
                ui.scope_id().with(("acc_bar", i)),
                egui::Sense::hover(),
            );
            hit_resp.on_hover_text(format!(
                "{}: {:.1}% (Score {})",
                entry.kind.display_name(),
                entry.accuracy_pct,
                entry.score
            ));
        } else {
            let empty_h = (rect.height() - 20.0) * 0.25;
            let bar_rect = egui::Rect::from_min_max(
                egui::pos2(x, rect.bottom() - 18.0 - empty_h),
                egui::pos2(x + bar_w, rect.bottom() - 18.0),
            );
            p.rect_stroke(
                bar_rect,
                4.0,
                egui::Stroke::new(1.0, theme::OUTLINE_VARIANT),
                egui::StrokeKind::Inside,
            );
            let hit_resp = ui.interact(
                bar_rect,
                ui.scope_id().with(("acc_bar_empty", i)),
                egui::Sense::hover(),
            );
            hit_resp.on_hover_text("No session recorded");
        }
        p.text(
            egui::pos2(x + bar_w * 0.5, rect.bottom() - 1.0),
            egui::Align2::CENTER_BOTTOM,
            label,
            egui::FontId::proportional(12.0),
            if is_latest {
                theme::ON_SURFACE
            } else {
                theme::ON_SURFACE_VARIANT
            },
        );
    }
}
