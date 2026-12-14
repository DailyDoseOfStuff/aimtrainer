use super::{Breakpoint, UiAction, UiDrawContext, UiFrameResult, info_pill};
use crate::theme::{
    self, calibre_card, category_badge, primary_pill_button, secondary_pill_button,
};
use aim_core::profile::Game;
use aim_core::sens_finder::{
    PHASE1_CONFIDENCE_THRESHOLD, PHASE2_CONFIDENCE_TARGET_MIN, SensFinderSession, distinct_modes,
};

pub fn draw_sens_finder_setup(
    ui: &mut egui::Ui,
    d: &mut UiDrawContext<'_>,
    res: &mut UiFrameResult,
) {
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
        ui.add_space(theme::SP_XS);
        ui.label(theme::headline_lg("AI Sensitivity Finder"));
        ui.add(
            egui::Label::new(
                theme::body_md(
                    "Automatically cycles across dynamic flicking, precision micro-flicking, 3D continuous tracking, and multi-target switching. Phase 1 stops at >= 90% confidence with an option to apply or keep tuning to 96–97%.",
                )
                .color(theme::ON_SURFACE_VARIANT),
            )
            .wrap(),
        );
        ui.add_space(theme::SP_M);

        ui.horizontal_wrapped(|ui| {
            for kind in distinct_modes(d.sens_cfg.game) {
                egui::Frame::new()
                    .fill(theme::SURFACE_CONTAINER_LOW)
                    .stroke(egui::Stroke::new(1.0, theme::OUTLINE_VARIANT))
                    .corner_radius(10.0)
                    .inner_margin(theme::SP_M)
                    .show(ui, |ui| {
                        category_badge(ui, kind.category());
                        ui.label(theme::label_md(kind.display_name()));
                    });
            }
        });
        ui.add_space(theme::SP_M);

        egui::Grid::new("sens_finder_setup_grid")
            .num_columns(2)
            .spacing([theme::SP_M, theme::SP_S])
            .show(ui, |ui| {
                ui.label(theme::label_md("Starting Baseline"));
                ui.label(theme::mono_md(format!(
                    "{}  ·  Sens {:.3}  ·  {:.0} DPI  ·  {:.1} cm/360°",
                    d.sens_cfg.game.display_name(),
                    d.sens_cfg.in_game_sens,
                    d.sens_cfg.dpi,
                    d.sens_cfg.cm_per_360(),
                )));
                ui.end_row();

                let last = Game::from_game_id(d.sens_cfg.game)
                    .and_then(|g| d.ui_state.drill.profile(g).finder);
                if let Some(r) = last {
                    ui.label(theme::label_md("Last result"));
                    ui.label(theme::mono_md(format!(
                        "{:.1} cm/360 ({:.0}%)",
                        r.cm_per_360, r.confidence_pct
                    )));
                    ui.end_row();
                }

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

                ui.label(theme::label_md("Usable mousepad width (cm), 0 = skip"));
                ui.add(
                    egui::DragValue::new(&mut d.ui_state.finder_cfg.mousepad_cm)
                        .range(0.0..=120.0)
                        .speed(0.5)
                        .suffix(" cm"),
                );
                ui.end_row();
            });

        ui.add_space(theme::SP_L);
        ui.horizontal_wrapped(|ui| {
            if primary_pill_button(ui, "Start Calibration").clicked() {
                res.action = Some(UiAction::StartSensFinder);
            }
            if secondary_pill_button(ui, "Back to Main Menu").clicked() {
                res.action = Some(UiAction::BackToMainMenu);
            }
        });
    });
}

pub fn draw_sens_finder_round_review(
    ui: &mut egui::Ui,
    d: &UiDrawContext<'_>,
    res: &mut UiFrameResult,
    bp: Breakpoint,
) {
    let Some(finder) = &d.ui_state.finder_session else {
        return;
    };
    let next_kind = finder.current_scenario_kind();
    let conf = finder.confidence_pct();
    calibre_card(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            category_badge(ui, next_kind.category());
            info_pill(ui, finder.phase().label());
            info_pill(ui, &format!("Round {} Complete", finder.trials.len()));
        });
        ui.add_space(theme::SP_XS);
        ui.label(theme::headline_lg(format!(
            "Next Mode: {}  ({:.1}% Confidence)",
            next_kind.display_name(),
            conf
        )));
        ui.add_space(theme::SP_S);
        draw_confidence_bar(ui, conf);
        ui.add_space(theme::SP_M);
        if let Some(last) = finder.trials.last() {
            ui.add(
                egui::Label::new(theme::mono_md(format!(
                    "Last Trial ({}): Sens {:.3} ({:.1} cm/360°)  ·  Acc {:.1}%  ·  AI Score {:.1}/100",
                    last.scenario_kind.display_name(),
                    last.in_game_sens,
                    last.cm_per_360,
                    last.accuracy_pct,
                    last.fitness_score
                )))
                .wrap(),
            );
        }
        ui.add_space(theme::SP_XS);
        ui.add(
            egui::Label::new(theme::body_md(&finder.last_rationale).color(theme::TERTIARY)).wrap(),
        );
        ui.add_space(theme::SP_M);
        draw_trials_table(ui, finder, bp);
        ui.add_space(theme::SP_L);
        ui.horizontal_wrapped(|ui| {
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

pub fn draw_sens_finder_phase1_prompt(
    ui: &mut egui::Ui,
    d: &UiDrawContext<'_>,
    res: &mut UiFrameResult,
    bp: Breakpoint,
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
        ui.add_space(theme::SP_XS);
        ui.label(theme::headline_lg(format!(
            "Preliminary {} Sens: {:.3}  ({:.1} cm/360°)",
            finder.base_sens_cfg.game.display_name(),
            rec.recommended_sens,
            rec.recommended_cm_per_360
        )));
        ui.add_space(theme::SP_S);
        draw_confidence_bar(ui, rec.confidence_pct);
        ui.add_space(theme::SP_S);
        ui.add(
            egui::Label::new(theme::mono_md(format!(
                "Confidence: {:.1}%  ·  Modes Tested: {}/4  ·  Range: {:.3} .. {:.3}  ·  {}",
                rec.confidence_pct,
                rec.distinct_modes_tested,
                rec.range_low_sens,
                rec.range_high_sens,
                rec.aim_profile
            )))
            .wrap(),
        );
        ui.add_space(theme::SP_XS);
        ui.add(
            egui::Label::new(theme::body_md(&rec.diagnosis).color(theme::ON_SURFACE_VARIANT))
                .wrap(),
        );
        ui.add_space(theme::SP_M);
        draw_trials_table(ui, finder, bp);
        ui.add_space(theme::SP_L);
        ui.horizontal_wrapped(|ui| {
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

pub fn draw_sens_finder_summary(
    ui: &mut egui::Ui,
    d: &UiDrawContext<'_>,
    res: &mut UiFrameResult,
    bp: Breakpoint,
) {
    let Some(finder) = &d.ui_state.finder_session else {
        return;
    };
    let rec = finder.recommend();
    calibre_card(ui, |ui| {
        ui.label(
            theme::label_sm("AI SENSITIVITY FINDER · FINAL RECOMMENDATION").color(theme::SUCCESS),
        );
        ui.add_space(theme::SP_XS);
        ui.label(theme::headline_lg(format!(
            "Recommended {} Sens: {:.3}  ({:.1} cm/360°)",
            finder.base_sens_cfg.game.display_name(),
            rec.recommended_sens,
            rec.recommended_cm_per_360
        )));
        ui.add_space(theme::SP_S);
        draw_confidence_bar(ui, rec.confidence_pct);
        ui.add_space(theme::SP_S);
        ui.add(
            egui::Label::new(theme::mono_md(format!(
                "Confidence: {:.1}%  ·  Comfort Range: {:.3} .. {:.3}  ·  Profile: {}",
                rec.confidence_pct, rec.range_low_sens, rec.range_high_sens, rec.aim_profile
            )))
            .wrap(),
        );
        ui.add_space(theme::SP_XS);
        ui.add(egui::Label::new(theme::body_md(&rec.diagnosis).color(theme::SUCCESS)).wrap());
        ui.add_space(theme::SP_M);
        draw_trials_table(ui, finder, bp);
        ui.add_space(theme::SP_L);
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
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 24.0), egui::Sense::hover());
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
            egui::FontId::monospace(12.0),
            theme::ON_SURFACE_VARIANT,
        );
    }
}

fn draw_trials_table(ui: &mut egui::Ui, finder: &SensFinderSession, bp: Breakpoint) {
    let compact = bp == Breakpoint::Compact;
    let cols = if compact { 4 } else { 7 };
    egui::Grid::new("sens_finder_trials_grid")
        .num_columns(cols)
        .spacing([theme::SP_M, theme::SP_XS])
        .show(ui, |ui| {
            ui.label(theme::label_sm("ROUND"));
            ui.label(theme::label_sm("MODE"));
            ui.label(theme::label_sm("SENS"));
            if !compact {
                ui.label(theme::label_sm("CM/360°"));
            }
            ui.label(theme::label_sm("ACC %"));
            if !compact {
                ui.label(theme::label_sm("KINEMATICS"));
                ui.label(theme::label_sm("AI SCORE"));
            }
            ui.end_row();
            for t in &finder.trials {
                ui.label(theme::mono_md(format!("#{}", t.round_index)));
                ui.label(theme::body_sm(t.scenario_kind.display_name()));
                ui.label(theme::mono_md(format!(
                    "{:.3} ({:.2}x)",
                    t.in_game_sens, t.multiplier
                )));
                if !compact {
                    ui.label(theme::mono_md(format!("{:.1}", t.cm_per_360)));
                }
                ui.label(theme::mono_md(format!("{:.1}%", t.accuracy_pct)));
                if !compact {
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
                }
                ui.end_row();
            }
        });
}
