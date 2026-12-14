use super::{Breakpoint, UiAction, UiDrawContext, UiFrameResult, draw_benchmark_pill};
use crate::theme::{self, primary_pill_button, secondary_pill_button};
use aim_core::scenario::{ScenarioKind, ScorecardMetrics, SessionStats};
use aim_core::telemetry::LatencySummary;
use aim_render::VramStats;

pub fn modal(
    ctx: &egui::Context,
    id: egui::Id,
    max_w: f32,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    let screen = ctx.content_rect();
    egui::Area::new(id.with("backdrop"))
        .order(egui::Order::Middle)
        .interactable(true)
        .fixed_pos(screen.min)
        .show(ctx, |ui| {
            let (rect, _) = ui.allocate_exact_size(screen.size(), egui::Sense::click());
            ui.painter()
                .rect_filled(rect, 0.0, egui::Color32::from_black_alpha(160));
        });

    egui::Window::new("")
        .id(id)
        .title_bar(false)
        .collapsible(false)
        .resizable(false)
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
        .default_width(max_w)
        .max_width(max_w)
        .frame(
            egui::Frame::new()
                .fill(theme::SURFACE_CONTAINER_LOWEST)
                .stroke(egui::Stroke::new(1.0, theme::OUTLINE_VARIANT))
                .corner_radius(10.0)
                .inner_margin(theme::SP_XL),
        )
        .show(ctx, add_contents);
}

pub fn draw_countdown_overlay(ctx: &egui::Context, d: &UiDrawContext<'_>, remaining_secs: f64) {
    let digit = remaining_secs.ceil().max(1.0) as u32;
    let subtitle = if let Some(h) = &d.ui_state.drill.hud {
        format!(
            "{} · {} (level {})  |  {:.2} cm/360°",
            h.game.name(),
            h.kind.name(),
            h.level,
            d.sens_cfg.cm_per_360(),
        )
    } else if let Some(finder) = &d.ui_state.finder_session {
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

    let modal_max_w = (ctx.content_rect().width() - theme::SP_XL).clamp(240.0, 560.0);
    modal(
        ctx,
        egui::Id::unique("countdown_overlay"),
        modal_max_w,
        |ui| {
            ui.vertical_centered(|ui| {
                ui.label(theme::label_sm("GET READY").color(theme::PRIMARY));
                ui.add_space(theme::SP_XS);
                ui.label(
                    egui::RichText::new(format!("{digit}"))
                        .color(theme::ON_SURFACE)
                        .size(72.0)
                        .strong(),
                );
                ui.add_space(theme::SP_XS);
                ui.add(egui::Label::new(theme::body_md(subtitle)).wrap());
                ui.add_space(theme::SP_XS);
                ui.label(theme::body_sm("ESC to Pause"));
            });
        },
    );
}

pub fn draw_pause_menu(ctx: &egui::Context, d: &UiDrawContext<'_>, res: &mut UiFrameResult) {
    let max_w = (ctx.content_rect().width() - theme::SP_XL).clamp(260.0, 380.0);
    modal(ctx, egui::Id::unique("pause_menu_modal"), max_w, |ui| {
        ui.vertical_centered_justified(|ui| {
            ui.label(theme::headline_md("Paused"));
            ui.add_space(theme::SP_XS);
            ui.label(theme::body_sm(match &d.ui_state.drill.hud {
                Some(h) => format!("{}  ·  Score {:.1}", h.kind.name(), h.score),
                None => format!(
                    "{}  ·  Score {}  ·  Acc {:.1}%",
                    d.scenario_cfg.kind.display_name(),
                    d.stats.score,
                    d.stats.accuracy_pct,
                ),
            }));
            ui.add_space(theme::SP_M);
            if primary_pill_button(ui, "Resume").clicked() {
                res.action = Some(UiAction::Resume);
            }
            ui.add_space(theme::SP_XS);
            if secondary_pill_button(ui, "Restart Round").clicked() {
                res.action = Some(UiAction::RestartRound);
            }
            if secondary_pill_button(ui, "Settings").clicked() {
                res.action = Some(UiAction::OpenSettings { from_pause: true });
            }
            if secondary_pill_button(ui, "Back to Main Menu").clicked() {
                res.action = Some(UiAction::BackToMainMenu);
            }
            ui.add_space(theme::SP_XS);
            if ui
                .add(
                    egui::Button::new(theme::label_md("Quit").color(theme::ON_SURFACE_VARIANT))
                        .frame(false),
                )
                .clicked()
            {
                res.action = Some(UiAction::Quit);
            }
        });
    });
}

pub fn draw_scorecard_details(
    ui: &mut egui::Ui,
    kind: ScenarioKind,
    stats: SessionStats,
    scorecard: ScorecardMetrics,
    hud_summary: LatencySummary,
    hud_vram: VramStats,
    hud_mem: aim_render::ProcessMemoryStats,
) {
    let accuracy_detail = if kind.is_tracking() {
        format!("Accuracy: {:.2}%", stats.accuracy_pct)
    } else {
        format!(
            "Accuracy: {:.2}% ({} hits / {} misses / {} shots)",
            stats.accuracy_pct, stats.hits, stats.misses, stats.shots
        )
    };
    ui.add(
        egui::Label::new(theme::mono_md(format!(
            "Score: {}  |  {accuracy_detail}",
            stats.score
        )))
        .wrap(),
    );
    if let Some(bench) = super::benchmark_status_label(kind) {
        ui.add_space(theme::SP_XS);
        draw_benchmark_pill(ui, &bench);
    }
    if !kind.is_tracking() {
        ui.add_space(theme::SP_XS);
        ui.add(
            egui::Label::new(theme::body_md(format!(
                "Kills: {} ({:.2} KPS, TTK {:.1} ms)  |  Headshots: {}  |  Bodyshots: {}  |  Best Streak: {}",
                scorecard.kill_total,
                scorecard.kills_per_sec,
                scorecard.time_per_kill_ms,
                scorecard.headshots,
                scorecard.bodyshots,
                stats.best_streak
            )))
            .wrap(),
        );
    }
    ui.add_space(theme::SP_XS);
    ui.add(
        egui::Label::new(theme::body_sm(format!(
            "Flick Error: {} samples | Undershoot: {} | On-Target: {} | Overshoot: {} | Mean Err: {:.2}°",
            scorecard.flick_error.sample_count,
            scorecard.flick_error.undershoots,
            scorecard.flick_error.on_targets,
            scorecard.flick_error.overshoots,
            scorecard.flick_error.mean_error_deg
        )))
        .wrap(),
    );
    ui.add(
        egui::Label::new(theme::body_sm(format!(
            "8-Sector Acc (%): R {:.0} UR {:.0} U {:.0} UL {:.0} L {:.0} DL {:.0} D {:.0} DR {:.0}",
            scorecard.acc_sectors[0],
            scorecard.acc_sectors[1],
            scorecard.acc_sectors[2],
            scorecard.acc_sectors[3],
            scorecard.acc_sectors[4],
            scorecard.acc_sectors[5],
            scorecard.acc_sectors[6],
            scorecard.acc_sectors[7],
        )))
        .wrap(),
    );
    if kind.is_tracking() {
        ui.add(
            egui::Label::new(theme::body_sm(format!(
                "Tracking: OTR {:.1}% | Avg On/Off {:.0}/{:.0} ms | Max On/Off {:.0}/{:.0} ms | Smoothness {:.2}",
                scorecard.tracking.otr * 100.0,
                scorecard.tracking.avg_time_on_ms,
                scorecard.tracking.avg_time_off_ms,
                scorecard.tracking.max_time_on_ms,
                scorecard.tracking.max_time_off_ms,
                scorecard.tracking.smoothness
            )))
            .wrap(),
        );
    }
    ui.separator();
    ui.add(
        egui::Label::new(theme::label_sm(format!(
            "Frame Pacing: {:.1} FPS | mean {:.2} ms | p99 {:.2} ms | Input p99: {:.2} us | VRAM {:.1} MB | RAM {:.1} MB",
            hud_summary.fps,
            hud_summary.mean_frame_ms,
            hud_summary.p99_frame_ms,
            hud_summary.input_proc_p99_us,
            hud_vram.total_bytes as f64 / (1024.0 * 1024.0),
            hud_mem.working_set_bytes as f64 / (1024.0 * 1024.0),
        )))
        .wrap(),
    );
}

/// Short results for one finished map: score with the difference from the best before this run,
/// accuracy, one skill stat, the last 20 scores, the buttons; everything else under "Details".
/// With `next` the main button is "Next: <map>", otherwise Retry and Back.
fn draw_results_card(
    ui: &mut egui::Ui,
    d: &UiDrawContext<'_>,
    res: &mut UiFrameResult,
    max_h: f32,
    retry: UiAction,
    next: Option<&str>,
    extras: &[(&str, UiAction)],
) {
    let kind = d.scenario_cfg.kind;
    let (stats, sc) = (d.stats, d.scorecard);
    ui.horizontal(|ui| {
        ui.label(theme::headline_lg(stats.score.to_string()));
        if let Some(best) = d.ui_state.best_before_run {
            let diff = stats.score - best;
            let (text, color) = if diff >= 0 {
                (format!("+{diff}"), theme::SUCCESS)
            } else {
                (diff.to_string(), theme::ERROR)
            };
            ui.label(theme::headline_md(text).color(color));
        }
    });
    ui.label(theme::body_md(format!(
        "Accuracy {:.1}%",
        stats.accuracy_pct
    )));
    ui.label(theme::body_md(if kind.is_tracking() {
        format!("Time on target {:.0}%", sc.tracking.otr * 100.0)
    } else {
        format!("Time per kill {:.0} ms", sc.time_per_kill_ms)
    }));
    if let Some(r) = d.ui_state.scenario_history.record_of(kind) {
        let scores: Vec<i64> = r.runs.iter().map(|run| run.score).collect();
        draw_score_line(ui, &scores);
    }
    ui.add_space(theme::SP_XS);
    ui.label(theme::body_md(results_sentence(
        kind.is_tracking(),
        stats.accuracy_pct,
        &sc,
    )));
    ui.add_space(theme::SP_S);
    ui.horizontal_wrapped(|ui| {
        if let Some(next) = next {
            if primary_pill_button(ui, &format!("Next: {next}")).clicked() {
                res.action = Some(UiAction::NextPlaylistMode);
            }
            if secondary_pill_button(ui, "Retry").clicked() {
                res.action = Some(retry);
            }
        } else {
            if primary_pill_button(ui, "Retry").clicked() {
                res.action = Some(retry);
            }
            if secondary_pill_button(ui, "Back").clicked() {
                res.action = Some(UiAction::BackToMainMenu);
            }
        }
    });
    ui.add_space(theme::SP_XS);
    egui::CollapsingHeader::new("Details")
        .id_salt("results_details")
        .default_open(false)
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("results_details_scroll")
                .max_height(max_h)
                .show(ui, |ui| {
                    draw_scorecard_details(
                        ui,
                        kind,
                        stats,
                        sc,
                        d.hud_summary,
                        d.hud_vram,
                        d.hud_mem,
                    );
                });
            ui.separator();
            ui.horizontal_wrapped(|ui| {
                for &(label, action) in extras {
                    if secondary_pill_button(ui, label).clicked() {
                        res.action = Some(action);
                    }
                }
            });
            if let Some(status) = &d.ui_state.export_status {
                ui.add_space(theme::SP_XS);
                ui.label(theme::body_sm(status).color(theme::SECONDARY));
            }
        });
}

/// One sentence of advice for the results card; the first rule that matches wins. `over` and
/// `under` are the share of flick samples that over- or undershot (0 with no samples).
fn results_sentence(tracking: bool, accuracy_pct: f64, sc: &ScorecardMetrics) -> &'static str {
    let f = &sc.flick_error;
    let (over, under) = if f.sample_count == 0 {
        (0.0, 0.0)
    } else {
        let n = f.sample_count as f64;
        (f.overshoots as f64 / n, f.undershoots as f64 / n)
    };
    if tracking && sc.tracking.otr * 100.0 < 50.0 {
        "Follow the target smoothly instead of flicking to it."
    } else if over - under > 0.10 {
        "You are overshooting. Stop on the target before you click."
    } else if under - over > 0.10 {
        "You are stopping short. Commit to the full flick."
    } else if accuracy_pct < 70.0 {
        "Slow down slightly and aim for accuracy."
    } else {
        "Solid run. Push for more speed."
    }
}

/// Small line chart of a map's stored scores, oldest first. Needs two runs to draw a line.
fn draw_score_line(ui: &mut egui::Ui, scores: &[i64]) {
    if scores.len() < 2 {
        return;
    }
    ui.add_space(theme::SP_XS);
    ui.label(theme::label_sm(format!("LAST {} RUNS", scores.len())));
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width().min(320.0), 48.0),
        egui::Sense::hover(),
    );
    let lo = scores.iter().copied().min().unwrap_or(0);
    let hi = scores.iter().copied().max().unwrap_or(0);
    let span = (hi - lo).max(1) as f32;
    let step = rect.width() / (scores.len() - 1) as f32;
    let points = scores
        .iter()
        .enumerate()
        .map(|(i, &s)| {
            egui::pos2(
                rect.left() + i as f32 * step,
                rect.bottom() - (s - lo) as f32 / span * rect.height(),
            )
        })
        .collect();
    ui.painter().add(egui::Shape::line(
        points,
        egui::Stroke::new(2.0, theme::PRIMARY),
    ));
}

pub fn draw_round_complete(ctx: &egui::Context, d: &UiDrawContext<'_>, res: &mut UiFrameResult) {
    if let Some(r) = &d.ui_state.drill.result {
        super::drills::draw_drill_results(ctx, d, r, res);
        return;
    }
    let cur_idx = d.ui_state.playlist_index;
    let total = d.ui_state.selected_modes.len();
    let next_name = d
        .ui_state
        .selected_modes
        .get(cur_idx + 1)
        .map(|&k| k.display_name())
        .unwrap_or("Next");

    let max_w = (ctx.content_rect().width() - theme::SP_XL).clamp(280.0, 640.0);
    let max_h = (ctx.content_rect().height() * 0.40).max(120.0);
    modal(ctx, egui::Id::unique("round_complete_modal"), max_w, |ui| {
        ui.label(theme::headline_md(format!(
            "Mode {}/{} Complete — {}",
            cur_idx + 1,
            total,
            d.scenario_cfg.kind.display_name()
        )));
        ui.add_space(theme::SP_S);
        draw_results_card(
            ui,
            d,
            res,
            max_h,
            UiAction::ReplayPlaylistMode,
            Some(next_name),
            &[
                ("Export Stats.csv", UiAction::ExportStatsCsv),
                ("Back to Main Menu", UiAction::BackToMainMenu),
            ],
        );
    });
}

pub fn draw_playlist_complete(
    ctx: &egui::Context,
    d: &UiDrawContext<'_>,
    res: &mut UiFrameResult,
    bp: Breakpoint,
) {
    let max_w = (ctx.content_rect().width() - theme::SP_XL).clamp(280.0, 720.0);
    if d.ui_state.playlist_results.len() <= 1 {
        let max_h = (ctx.content_rect().height() * 0.40).max(120.0);
        modal(
            ctx,
            egui::Id::unique("playlist_complete_modal"),
            max_w,
            |ui| {
                ui.label(theme::headline_md(format!(
                    "Scenario Complete — {}",
                    d.scenario_cfg.kind.display_name()
                )));
                ui.add_space(theme::SP_S);
                draw_results_card(
                    ui,
                    d,
                    res,
                    max_h,
                    UiAction::StartPlaylist,
                    None,
                    &[
                        ("Export Stats.csv", UiAction::ExportStatsCsv),
                        ("Quit", UiAction::Quit),
                    ],
                );
            },
        );
        return;
    }
    let title = format!(
        "Playlist Complete ({} Modes)",
        d.ui_state.playlist_results.len()
    );
    let max_h = (ctx.content_rect().height() * 0.56).max(180.0);
    modal(
        ctx,
        egui::Id::unique("playlist_complete_modal"),
        max_w,
        |ui| {
            ui.label(theme::headline_md(title));
            ui.add_space(theme::SP_S);
            let (total_score, total_hits, total_shots, overall_acc) = d.ui_state.playlist_totals();
            ui.add(
                egui::Label::new(theme::headline_sm(format!(
                    "Total Score: {}  |  Overall Accuracy: {:.2}% ({}/{})",
                    total_score, overall_acc, total_hits, total_shots
                )))
                .wrap(),
            );
            ui.separator();
            let compact = bp == Breakpoint::Compact;
            let cols = if compact { 3 } else { 6 };
            egui::ScrollArea::vertical()
                .id_salt("playlist_complete_scroll")
                .max_height(max_h)
                .show(ui, |ui| {
                    egui::Grid::new("playlist_results_grid")
                        .num_columns(cols)
                        .spacing([theme::SP_M, theme::SP_XS])
                        .show(ui, |ui| {
                            ui.label(theme::label_sm("MODE"));
                            ui.label(theme::label_sm("SCORE"));
                            ui.label(theme::label_sm("ACCURACY"));
                            if !compact {
                                ui.label(theme::label_sm("KILLS / OTR"));
                                ui.label(theme::label_sm("FPS"));
                                ui.label(theme::label_sm("CM/360°"));
                            }
                            ui.end_row();
                            for rec in &d.ui_state.playlist_results {
                                ui.label(theme::body_md(rec.kind.display_name()));
                                ui.label(theme::mono_md(format!("{}", rec.stats.score)));
                                ui.label(theme::mono_md(if rec.kind.is_tracking() {
                                    format!("{:.1}%", rec.stats.accuracy_pct)
                                } else {
                                    format!(
                                        "{:.1}% ({}/{})",
                                        rec.stats.accuracy_pct, rec.stats.hits, rec.stats.shots
                                    )
                                }));
                                if !compact {
                                    if rec.kind.is_tracking() {
                                        ui.label(theme::mono_md(format!(
                                            "{:.1}% OTR",
                                            rec.scorecard.tracking.otr * 100.0
                                        )));
                                    } else {
                                        ui.label(theme::mono_md(format!(
                                            "{} ({:.2} KPS)",
                                            rec.stats.kill_total, rec.stats.kills_per_sec
                                        )));
                                    }
                                    ui.label(theme::mono_md(format!("{:.0}", rec.mean_fps)));
                                    ui.label(theme::mono_md(format!("{:.1} cm", rec.cm_per_360)));
                                }
                                ui.end_row();
                            }
                        });
                });
            ui.separator();

            ui.horizontal_wrapped(|ui| {
                if primary_pill_button(ui, "Play Playlist Again").clicked() {
                    res.action = Some(UiAction::StartPlaylist);
                }
                if secondary_pill_button(ui, "Export Stats.csv").clicked() {
                    res.action = Some(UiAction::ExportStatsCsv);
                }
                if secondary_pill_button(ui, "Back to Main Menu").clicked() {
                    res.action = Some(UiAction::BackToMainMenu);
                }
                if secondary_pill_button(ui, "Quit").clicked() {
                    res.action = Some(UiAction::Quit);
                }
            });
            if let Some(status) = &d.ui_state.export_status {
                ui.add_space(theme::SP_XS);
                ui.label(theme::body_sm(status).color(theme::SECONDARY));
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use aim_core::scenario::{FlickErrorSummary, TrackingMetrics};

    fn sc(samples: u64, over: u64, under: u64, otr: f64) -> ScorecardMetrics {
        ScorecardMetrics {
            flick_error: FlickErrorSummary {
                sample_count: samples,
                overshoots: over,
                undershoots: under,
                ..FlickErrorSummary::default()
            },
            tracking: TrackingMetrics {
                otr,
                ..TrackingMetrics::default()
            },
            ..ScorecardMetrics::default()
        }
    }

    #[test]
    fn results_sentence_low_time_on_target_on_tracking() {
        assert_eq!(
            results_sentence(true, 90.0, &sc(10, 5, 0, 0.4)),
            "Follow the target smoothly instead of flicking to it."
        );
    }

    #[test]
    fn results_sentence_overshooting() {
        assert_eq!(
            results_sentence(false, 90.0, &sc(10, 4, 2, 0.0)),
            "You are overshooting. Stop on the target before you click."
        );
    }

    #[test]
    fn results_sentence_stopping_short() {
        assert_eq!(
            results_sentence(true, 90.0, &sc(10, 1, 3, 0.8)),
            "You are stopping short. Commit to the full flick."
        );
    }

    #[test]
    fn results_sentence_low_accuracy() {
        assert_eq!(
            results_sentence(false, 65.0, &sc(10, 2, 2, 0.0)),
            "Slow down slightly and aim for accuracy."
        );
    }

    #[test]
    fn results_sentence_solid_run() {
        assert_eq!(
            results_sentence(false, 85.0, &sc(10, 2, 1, 0.0)),
            "Solid run. Push for more speed."
        );
    }

    #[test]
    fn results_sentence_no_flick_samples_does_not_divide_by_zero() {
        assert_eq!(
            results_sentence(false, 85.0, &sc(0, 3, 0, 0.0)),
            "Solid run. Push for more speed."
        );
    }
}
