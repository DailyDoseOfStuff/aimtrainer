use super::{UiDrawContext, hub::draw_accuracy_chart};
use crate::theme::{self, calibre_card};
use aim_core::scenario::ScenarioKind;

/// Recent runs, best score and accuracy per map, and the recent accuracy chart.
pub fn draw_progress_page(ui: &mut egui::Ui, d: &mut UiDrawContext<'_>) {
    calibre_card(ui, |ui| {
        ui.set_width(ui.available_width());
        draw_accuracy_chart(ui, &d.ui_state.recent_sessions);
    });

    ui.add_space(theme::SP_M);
    calibre_card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(theme::headline_sm("Recent runs"));
        ui.add_space(theme::SP_S);
        if d.ui_state.recent_sessions.is_empty() {
            ui.label(theme::body_sm("No runs yet. Finish a map to see it here."));
        } else {
            egui::Grid::new("progress_recent_runs")
                .num_columns(3)
                .spacing([theme::SP_XL, theme::SP_XS])
                .show(ui, |ui| {
                    ui.label(theme::label_sm("MAP"));
                    ui.label(theme::label_sm("SCORE"));
                    ui.label(theme::label_sm("ACCURACY"));
                    ui.end_row();
                    for e in &d.ui_state.recent_sessions {
                        ui.label(theme::body_md(e.kind.display_name()));
                        ui.label(theme::mono_sm(e.score.to_string()));
                        ui.label(theme::mono_sm(format!("{:.1}%", e.accuracy_pct)));
                        ui.end_row();
                    }
                });
        }
    });

    ui.add_space(theme::SP_M);
    calibre_card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(theme::headline_sm("Best per map"));
        ui.add_space(theme::SP_S);
        let played: Vec<_> = ScenarioKind::ALL
            .iter()
            .filter_map(|&k| d.ui_state.scenario_history.record_of(k).map(|r| (k, r)))
            .collect();
        if played.is_empty() {
            ui.label(theme::body_sm("No saved scores yet."));
        } else {
            egui::Grid::new("progress_best_per_map")
                .num_columns(4)
                .spacing([theme::SP_XL, theme::SP_XS])
                .show(ui, |ui| {
                    ui.label(theme::label_sm("MAP"));
                    ui.label(theme::label_sm("BEST SCORE"));
                    ui.label(theme::label_sm("BEST ACCURACY"));
                    ui.label(theme::label_sm("RUNS"));
                    ui.end_row();
                    for (kind, r) in played {
                        ui.label(theme::body_md(kind.display_name()));
                        ui.label(theme::mono_sm(r.best_score.to_string()));
                        ui.label(theme::mono_sm(format!("{:.1}%", r.best_accuracy)));
                        ui.label(theme::mono_sm(r.runs.len().to_string()));
                        ui.end_row();
                    }
                });
        }
    });
}
