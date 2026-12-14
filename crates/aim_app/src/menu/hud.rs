use super::{Breakpoint, UiDrawContext};
use crate::config::HudMode;
use crate::theme;

pub fn draw_active_hud(
    ctx: &egui::Context,
    d: &UiDrawContext<'_>,
    countdown: Option<f64>,
    bp: Breakpoint,
) {
    if let Some(h) = &d.ui_state.drill.hud {
        super::drills::draw_drill_hud(ctx, h, countdown, *d.hud_mode == HudMode::Debug);
        return;
    }
    let stats = d.stats;
    // During a run only timer and score show; HUD mode Debug keeps every other line.
    let debug = *d.hud_mode == HudMode::Debug;
    let screen = ctx.content_rect();
    let remaining = (stats.duration_secs - stats.elapsed_secs).max(0.0);
    let time_ratio = if stats.duration_secs > 0.0 {
        (remaining / stats.duration_secs).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };

    let hud_bg = egui::Color32::from_rgba_unmultiplied(
        theme::SURFACE_DIM.r(),
        theme::SURFACE_DIM.g(),
        theme::SURFACE_DIM.b(),
        215,
    );

    let bar_w = (screen.width() * 0.34).clamp(200.0, 390.0);
    let scoreboard_max_w = (screen.width() - theme::SP_XL).max(220.0);
    let stat_font = if bp == Breakpoint::Compact {
        14.0
    } else {
        17.0
    };

    // Top-center live Score, Time Limit & Progress bar (non-interactable)
    let scoreboard_resp = egui::Area::new(egui::Id::unique("aim_active_hud_scoreboard"))
        .interactable(false)
        .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, theme::SP_M))
        .show(ctx, |ui| {
            ui.set_max_width(scoreboard_max_w);
            egui::Frame::new()
                .fill(hud_bg)
                .stroke(egui::Stroke::new(1.0, theme::OUTLINE_VARIANT))
                .inner_margin(egui::Margin::symmetric(14, 8))
                .corner_radius(10.0)
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let time_color = if countdown.is_some() {
                            theme::TERTIARY
                        } else if remaining <= 5.0 {
                            theme::ERROR
                        } else {
                            theme::ON_SURFACE
                        };
                        ui.label(
                            egui::RichText::new(format!("Score: {:>6}", stats.score))
                                .family(egui::FontFamily::Monospace)
                                .color(theme::SUCCESS)
                                .size(stat_font)
                                .strong(),
                        );
                        if debug {
                            ui.separator();
                            let accuracy_text = if d.scenario_cfg.kind.is_tracking() {
                                format!("Acc: {:>5.1}%", stats.accuracy_pct)
                            } else {
                                format!(
                                    "Acc: {:>5.1}% ({}/{})",
                                    stats.accuracy_pct, stats.hits, stats.shots
                                )
                            };
                            ui.label(
                                egui::RichText::new(accuracy_text)
                                    .family(egui::FontFamily::Monospace)
                                    .color(theme::PRIMARY)
                                    .size(stat_font)
                                    .strong(),
                            );
                        }
                        ui.separator();
                        ui.label(
                            egui::RichText::new(format!(
                                "Time: {:>5.1}s / {:.0}s",
                                remaining, stats.duration_secs
                            ))
                            .family(egui::FontFamily::Monospace)
                            .color(time_color)
                            .size(stat_font)
                            .strong(),
                        );
                    });
                    ui.add(
                        egui::ProgressBar::new(time_ratio)
                            .desired_width(bar_w)
                            .desired_height(5.0)
                            .fill(theme::PRIMARY),
                    );
                    if !debug {
                        return;
                    }
                    ui.horizontal_wrapped(|ui| {
                        let detail = if d.scenario_cfg.kind.is_tracking() {
                            format!(
                                "OTR: {:>5.1}%  ·  On/Off: {:>3.0}/{:>3.0} ms  ·  ESC: Pause",
                                d.scorecard.tracking.otr * 100.0,
                                d.scorecard.tracking.avg_time_on_ms,
                                d.scorecard.tracking.avg_time_off_ms,
                            )
                        } else {
                            format!(
                                "Kills: {} (HS {})  ·  Streak: {}  ·  ESC: Pause",
                                stats.kill_total, stats.headshots, stats.streak
                            )
                        };
                        ui.label(
                            egui::RichText::new(detail)
                                .color(theme::ON_SURFACE_VARIANT)
                                .size(12.0),
                        );
                        if countdown.is_none()
                            && d.scenario_cfg.kind.is_tracking()
                            && !d.left_mouse_held
                        {
                            ui.label(
                                egui::RichText::new("  ·  Hold Left Click to track")
                                    .color(theme::PRIMARY)
                                    .size(12.0)
                                    .strong(),
                            );
                        }
                    });
                });
        });

    if !debug {
        return;
    }

    let scoreboard_rect = scoreboard_resp.response.rect;
    let left_space = scoreboard_rect.left() - screen.left() - theme::SP_M - theme::SP_L;
    let place_beside = bp != Breakpoint::Compact && left_space >= 240.0;

    let mode_tag = if let Some(finder) = &d.ui_state.finder_session {
        format!(
            "AI Finder R{} ({:.0}%)",
            finder.current_round + 1,
            finder.confidence_pct(),
        )
    } else if d.ui_state.selected_modes.len() > 1 {
        format!(
            "Mode {}/{}: {}",
            d.ui_state.playlist_index + 1,
            d.ui_state.selected_modes.len(),
            d.scenario_cfg.kind.display_name()
        )
    } else {
        d.scenario_cfg.kind.display_name().to_string()
    };

    let (meta_area, meta_max_w) = if place_beside {
        (
            egui::Area::new(egui::Id::unique("aim_active_hud_meta"))
                .interactable(false)
                .fixed_pos(egui::pos2(
                    screen.left() + theme::SP_M,
                    screen.top() + theme::SP_M,
                )),
            left_space.min(360.0),
        )
    } else {
        let top_offset = (scoreboard_rect.bottom() - screen.top() + theme::SP_S).max(96.0);
        (
            egui::Area::new(egui::Id::unique("aim_active_hud_meta"))
                .interactable(false)
                .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, top_offset)),
            (screen.width() - theme::SP_XL).max(220.0),
        )
    };

    let vram_mb = d.hud_vram.total_bytes as f64 / (1024.0 * 1024.0);
    let ram_mb = d.hud_mem.working_set_bytes as f64 / (1024.0 * 1024.0);
    let audio_label = if d.audio_cfg.enabled { "ON" } else { "OFF" };

    meta_area.show(ctx, |ui| {
        ui.set_max_width(meta_max_w);
        egui::Frame::new()
            .fill(hud_bg)
            .stroke(egui::Stroke::new(1.0, theme::OUTLINE_VARIANT))
            .inner_margin(egui::Margin::same(10))
            .corner_radius(10.0)
            .show(ui, |ui| {
                egui::Grid::new("hud_meta_grid")
                    .num_columns(2)
                    .spacing([theme::SP_M, theme::SP_XS])
                    .show(ui, |ui| {
                        ui.label(theme::label_sm("SENS"));
                        let mut sens_line = format!(
                            "{} {:.3} · {:.0} DPI · {:.1} cm/360°",
                            d.sens_cfg.game.display_name(),
                            d.sens_cfg.in_game_sens,
                            d.sens_cfg.dpi,
                            d.sens_cfg.cm_per_360(),
                        );
                        if d.ads_active && d.sens_cfg.ads.enabled {
                            sens_line
                                .push_str(&format!(" [ADS {:.0}°]", d.sens_cfg.ads.zoom_fov_deg));
                        }
                        if d.sens_cfg.randomizer.enabled {
                            sens_line.push_str(&format!(" [RAND x{:.2}]", d.rand_mult));
                        }
                        ui.label(
                            egui::RichText::new(sens_line)
                                .family(egui::FontFamily::Monospace)
                                .size(12.0)
                                .color(theme::ON_SURFACE),
                        );
                        ui.end_row();

                        ui.label(theme::label_sm("MODE"));
                        ui.label(
                            egui::RichText::new(format!("{mode_tag} · Audio {audio_label}"))
                                .size(12.0)
                                .color(theme::SECONDARY),
                        );
                        ui.end_row();

                        ui.label(theme::label_sm("FRAME"));
                        ui.label(
                            egui::RichText::new(format!(
                                "{:>4.0} FPS  ({:>5.2} ms)",
                                d.hud_summary.fps, d.hud_summary.mean_frame_ms,
                            ))
                            .family(egui::FontFamily::Monospace)
                            .size(12.0)
                            .color(theme::ON_SURFACE),
                        );
                        ui.end_row();

                        ui.label(theme::label_sm("ENGINE"));
                        ui.label(
                            egui::RichText::new(format!(
                                "{} · Conv x{:.3} · VRAM {:>5.1} MB · RAM {:>5.1} MB",
                                d.present_label,
                                d.sens_cfg.conversion_factor(),
                                vram_mb,
                                ram_mb,
                            ))
                            .family(egui::FontFamily::Monospace)
                            .size(12.0)
                            .color(theme::ON_SURFACE_VARIANT),
                        );
                        ui.end_row();
                    });
            });
    });
}
