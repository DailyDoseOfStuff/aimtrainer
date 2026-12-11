use super::{Breakpoint, UiAction, UiDrawContext, UiFrameResult};
use crate::audio::AudioConfig;
use crate::config::{HudMode, UiScaleSetting};
use crate::theme::{self, calibre_card, secondary_pill_button};
use aim_core::sensitivity::{
    AdsConfig, GameId, R6S_DEFAULT_MULTIPLIER, SensitivityConfig, SensitivityRandomizerConfig,
};
use aim_render::{ArenaTargetCosmetics, LowLatencyRenderOptions, WeaponHand};
use std::time::Instant;

fn section_header(ui: &mut egui::Ui, title: &str, can_reset: bool, on_reset: impl FnOnce()) {
    ui.horizontal(|ui| {
        ui.label(theme::headline_sm(title));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_enabled_ui(can_reset, |ui| {
                if ui
                    .add(
                        egui::Button::new(theme::label_sm("Reset section").color(theme::SECONDARY))
                            .frame(false),
                    )
                    .clicked()
                {
                    on_reset();
                }
            });
        });
    });
    ui.add_space(theme::SP_XS);
}

pub fn draw_settings_content(
    ui: &mut egui::Ui,
    d: &mut UiDrawContext<'_>,
    from_pause: bool,
    res: &mut UiFrameResult,
    bp: Breakpoint,
) {
    let finder_locked = d.ui_state.finder_session.is_some();
    if finder_locked {
        egui::Frame::new()
            .fill(theme::SURFACE_VARIANT)
            .stroke(egui::Stroke::new(1.0, theme::PRIMARY))
            .corner_radius(10.0)
            .inner_margin(theme::SP_M)
            .show(ui, |ui| {
                ui.add(
                    egui::Label::new(
                        theme::label_md(
                            "Sensitivity and Reset All are locked during active AI Sensitivity Finder calibration.",
                        )
                        .color(theme::PRIMARY),
                    )
                    .wrap(),
                );
            });
        ui.add_space(theme::SP_M);
    }

    let total_w = ui.available_width().max(260.0);
    let gap = theme::SP_L;
    let stacked = bp == Breakpoint::Compact;

    let draw_left = |ui: &mut egui::Ui, d: &mut UiDrawContext<'_>, res: &mut UiFrameResult| {
        calibre_card(ui, |ui| {
            section_header(
                ui,
                if from_pause {
                    "Sensitivity (Paused)"
                } else {
                    "Sensitivity"
                },
                !finder_locked,
                || {
                    let def = SensitivityConfig::default();
                    d.sens_cfg.game = def.game;
                    d.sens_cfg.in_game_sens = def.in_game_sens;
                    d.sens_cfg.sens_x = None;
                    d.sens_cfg.sens_y = None;
                    d.sens_cfg.dpi = def.dpi;
                    d.sens_cfg.fov_deg = def.fov_deg;
                    d.sens_cfg.invert_y = def.invert_y;
                    *d.r6_mult = R6S_DEFAULT_MULTIPLIER;
                    *d.selected_game_idx = GameId::ALL_PRESETS
                        .iter()
                        .position(|g| g.cli_name() == def.game.cli_name())
                        .unwrap_or(0);
                    res.sens_changed = true;
                },
            );
            draw_sensitivity_section(ui, d, res);

            ui.add_space(theme::SP_M);
            ui.separator();
            ui.add_space(theme::SP_S);

            section_header(ui, "ADS (Aim Down Sights)", !finder_locked, || {
                d.sens_cfg.ads = AdsConfig::default();
                res.sens_changed = true;
            });
            draw_ads_section(ui, d, res);

            ui.add_space(theme::SP_M);
            ui.separator();
            ui.add_space(theme::SP_S);

            section_header(ui, "Sensitivity Randomizer", !finder_locked, || {
                d.sens_cfg.randomizer = SensitivityRandomizerConfig::default();
                res.rand_changed = true;
            });
            draw_randomizer_section(ui, d, res);
        });

        ui.add_space(theme::SP_M);
        calibre_card(ui, |ui| {
            section_header(ui, "Visuals & Arena", true, || {
                *d.cosmetics = ArenaTargetCosmetics::default();
                res.cosmetics_changed = true;
            });
            draw_settings_visuals_section(ui, d, res);
        });
    };

    let draw_right = |ui: &mut egui::Ui, d: &mut UiDrawContext<'_>, res: &mut UiFrameResult| {
        calibre_card(ui, |ui| {
            section_header(ui, "Display & Performance", true, || {
                *d.render_options = LowLatencyRenderOptions::default();
                *d.ui_scale = UiScaleSetting::Auto;
                d.ui_state.countdown_secs = 3.0;
                res.render_opts_changed = true;
                res.prefs_changed = true;
            });
            draw_display_section(ui, d, res);

            ui.add_space(theme::SP_M);
            ui.separator();
            ui.add_space(theme::SP_S);

            section_header(ui, "HUD", true, || {
                *d.hud_mode = HudMode::Standard;
                res.prefs_changed = true;
            });
            draw_hud_section(ui, d, res);

            ui.add_space(theme::SP_M);
            ui.separator();
            ui.add_space(theme::SP_S);

            section_header(ui, "Audio", true, || {
                *d.audio_cfg = AudioConfig::default();
                res.audio_changed = true;
            });
            draw_audio_section(ui, d, res);
        });

        ui.add_space(theme::SP_M);
        super::drills::draw_profiles_card(ui, d);

        ui.add_space(theme::SP_M);
        calibre_card(ui, |ui| {
            ui.add(
                egui::Label::new(theme::mono_sm(format!(
                    "Conversion: {:.5}  ·  App Sens: {:.4}  ·  {:.2} cm/360°",
                    d.sens_cfg.conversion_factor(),
                    d.sens_cfg.app_sensitivity(),
                    d.sens_cfg.cm_per_360(),
                )))
                .wrap(),
            );
            ui.add_space(theme::SP_M);
            ui.horizontal_wrapped(|ui| {
                let back_label = if from_pause { "Back to Pause" } else { "Back" };
                if secondary_pill_button(ui, back_label).clicked() {
                    res.action = Some(UiAction::BackFromSettings);
                }
                ui.add_enabled_ui(!finder_locked, |ui| {
                    if secondary_pill_button(ui, "Reset All Defaults").clicked() {
                        res.action = Some(UiAction::ResetDefaults);
                    }
                });
                if let Some(until) = d.ui_state.saved_toast_until {
                    let now = Instant::now();
                    if until > now {
                        let alpha = ((until - now).as_secs_f32() / 2.0).clamp(0.0, 1.0);
                        let color = egui::Color32::from_rgba_unmultiplied(
                            theme::SUCCESS.r(),
                            theme::SUCCESS.g(),
                            theme::SUCCESS.b(),
                            (alpha * 255.0) as u8,
                        );
                        ui.label(theme::label_md("Saved").color(color));
                    } else {
                        d.ui_state.saved_toast_until = None;
                    }
                }
            });
        });
    };

    if stacked {
        draw_left(ui, d, res);
        ui.add_space(theme::SP_L);
        draw_right(ui, d, res);
    } else {
        let col_w = ((total_w - gap) * 0.5).max(280.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(col_w, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| draw_left(ui, d, res),
            );
            ui.add_space(gap);
            ui.allocate_ui_with_layout(
                egui::vec2(col_w, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| draw_right(ui, d, res),
            );
        });
    }
}

fn draw_sensitivity_section(ui: &mut egui::Ui, d: &mut UiDrawContext<'_>, res: &mut UiFrameResult) {
    ui.add_enabled_ui(d.ui_state.finder_session.is_none(), |ui| {
        egui::Grid::new("settings_sens_grid")
            .num_columns(2)
            .spacing([theme::SP_M, theme::SP_S])
            .show(ui, |ui| {
                ui.label("Game Preset")
                    .on_hover_text("Source game sensitivity scale used to convert to cm/360°.");
                let current_name = GameId::ALL_PRESETS[*d.selected_game_idx].display_name();
                egui::ComboBox::from_id_salt("settings_game_preset")
                    .selected_text(current_name)
                    .show_ui(ui, |ui| {
                        for (idx, preset) in GameId::ALL_PRESETS.iter().enumerate() {
                            if ui
                                .selectable_value(d.selected_game_idx, idx, preset.display_name())
                                .clicked()
                            {
                                d.sens_cfg.game = match preset {
                                    GameId::RainbowSixSiege { .. } => GameId::RainbowSixSiege {
                                        multiplier: *d.r6_mult,
                                    },
                                    other => *other,
                                };
                                res.sens_changed = true;
                            }
                        }
                    });
                ui.end_row();

                ui.label("Sensitivity")
                    .on_hover_text("In-game sensitivity value for the selected game preset.");
                if ui
                    .add(
                        egui::DragValue::new(&mut d.sens_cfg.in_game_sens)
                            .range(0.001..=100.0)
                            .speed(0.01),
                    )
                    .changed()
                {
                    d.sens_cfg.sens_x = None;
                    d.sens_cfg.sens_y = None;
                    res.sens_changed = true;
                }
                ui.end_row();

                if matches!(d.sens_cfg.game, GameId::RainbowSixSiege { .. }) {
                    ui.label("R6S Multiplier")
                        .on_hover_text("Rainbow Six Siege MouseSensitivityMultiplierUnit.");
                    if ui
                        .add(
                            egui::DragValue::new(d.r6_mult)
                                .range(0.0001..=1.0)
                                .speed(0.0001),
                        )
                        .changed()
                    {
                        d.sens_cfg.game = GameId::RainbowSixSiege {
                            multiplier: *d.r6_mult,
                        };
                        res.sens_changed = true;
                    }
                    ui.end_row();
                }

                ui.label("Mouse DPI")
                    .on_hover_text("Physical mouse CPI/DPI used for cm/360° calculations.");
                if ui
                    .add(
                        egui::DragValue::new(&mut d.sens_cfg.dpi)
                            .range(100.0..=16000.0)
                            .speed(10.0),
                    )
                    .changed()
                {
                    res.sens_changed = true;
                }
                ui.end_row();

                ui.label("Field of View")
                    .on_hover_text("Horizontal 16:9 FOV in degrees.");
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::DragValue::new(&mut d.sens_cfg.fov_deg)
                                .range(40.0..=150.0)
                                .speed(0.5)
                                .suffix("°"),
                        )
                        .changed()
                    {
                        res.sens_changed = true;
                    }
                    ui.label(theme::body_sm(format!(
                        "V-FOV: {:.2}°",
                        d.sens_cfg.vertical_fov_deg()
                    )));
                });
                ui.end_row();

                ui.label("Invert Y")
                    .on_hover_text("Invert vertical pitch mouse input.");
                if ui.checkbox(&mut d.sens_cfg.invert_y, "Enabled").changed() {
                    res.sens_changed = true;
                }
                ui.end_row();
            });
    });
}

fn draw_ads_section(ui: &mut egui::Ui, d: &mut UiDrawContext<'_>, res: &mut UiFrameResult) {
    ui.add_enabled_ui(d.ui_state.finder_session.is_none(), |ui| {
        egui::Grid::new("settings_ads_grid")
            .num_columns(2)
            .spacing([theme::SP_M, theme::SP_S])
            .show(ui, |ui| {
                ui.label("ADS Toggle (RMB)")
                    .on_hover_text("Enable right-mouse-button ADS zoom toggle.");
                if ui
                    .checkbox(&mut d.sens_cfg.ads.enabled, "Enabled")
                    .changed()
                {
                    res.sens_changed = true;
                }
                ui.end_row();

                ui.label("Zoom FOV")
                    .on_hover_text("Horizontal FOV while ADS is active.");
                if ui
                    .add(
                        egui::DragValue::new(&mut d.sens_cfg.ads.zoom_fov_deg)
                            .range(20.0..=140.0)
                            .speed(0.5)
                            .suffix("°"),
                    )
                    .changed()
                {
                    res.sens_changed = true;
                }
                ui.end_row();

                ui.label("Focal Scaling")
                    .on_hover_text("Scale ADS sensitivity proportionally to focal length.");
                if ui
                    .checkbox(
                        &mut d.sens_cfg.ads.focal_length_scaling,
                        "Match focal length",
                    )
                    .changed()
                {
                    res.sens_changed = true;
                }
                ui.end_row();

                ui.label("ADS Multiplier").on_hover_text(
                    "Additional sensitivity multiplier applied while ADS is active.",
                );
                if ui
                    .add(
                        egui::DragValue::new(&mut d.sens_cfg.ads.ads_multiplier)
                            .range(0.05..=5.0)
                            .speed(0.01)
                            .suffix("x"),
                    )
                    .changed()
                {
                    d.sens_cfg.ads.ads_sens_x = None;
                    d.sens_cfg.ads.ads_sens_y = None;
                    res.sens_changed = true;
                }
                ui.end_row();
            });
    });
}

fn draw_randomizer_section(ui: &mut egui::Ui, d: &mut UiDrawContext<'_>, res: &mut UiFrameResult) {
    ui.add_enabled_ui(d.ui_state.finder_session.is_none(), |ui| {
        egui::Grid::new("settings_rand_grid")
            .num_columns(2)
            .spacing([theme::SP_M, theme::SP_S])
            .show(ui, |ui| {
                ui.label("Randomizer").on_hover_text(
                    "Smoothly vary sensitivity during play to build mouse adaptability.",
                );
                if ui
                    .checkbox(&mut d.sens_cfg.randomizer.enabled, "Active")
                    .changed()
                {
                    res.rand_changed = true;
                }
                ui.end_row();

                ui.label("Std Dev / Interval")
                    .on_hover_text("Gaussian standard deviation and resample interval in seconds.");
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::DragValue::new(&mut d.sens_cfg.randomizer.std_dev)
                                .prefix("SD: ")
                                .range(0.0..=1.0)
                                .speed(0.01),
                        )
                        .changed()
                    {
                        res.rand_changed = true;
                    }
                    if ui
                        .add(
                            egui::DragValue::new(&mut d.sens_cfg.randomizer.interval_secs)
                                .prefix("Int: ")
                                .range(0.1..=30.0)
                                .speed(0.1)
                                .suffix("s"),
                        )
                        .changed()
                    {
                        res.rand_changed = true;
                    }
                });
                ui.end_row();

                ui.label("Multiplier Bounds")
                    .on_hover_text("Minimum and maximum allowed sensitivity multiplier.");
                ui.horizontal(|ui| {
                    if ui
                        .add(
                            egui::DragValue::new(&mut d.sens_cfg.randomizer.min_multiplier)
                                .prefix("Min: ")
                                .range(0.1..=2.0)
                                .speed(0.02),
                        )
                        .changed()
                    {
                        if d.sens_cfg.randomizer.max_multiplier
                            < d.sens_cfg.randomizer.min_multiplier
                        {
                            d.sens_cfg.randomizer.max_multiplier =
                                d.sens_cfg.randomizer.min_multiplier;
                        }
                        res.rand_changed = true;
                    }
                    if ui
                        .add(
                            egui::DragValue::new(&mut d.sens_cfg.randomizer.max_multiplier)
                                .prefix("Max: ")
                                .range(0.1..=5.0)
                                .speed(0.02),
                        )
                        .changed()
                    {
                        if d.sens_cfg.randomizer.max_multiplier
                            < d.sens_cfg.randomizer.min_multiplier
                        {
                            d.sens_cfg.randomizer.min_multiplier =
                                d.sens_cfg.randomizer.max_multiplier;
                        }
                        res.rand_changed = true;
                    }
                });
                ui.end_row();
            });
    });
}

fn draw_weapon_hand_controls(
    ui: &mut egui::Ui,
    cosmetics: &mut ArenaTargetCosmetics,
    res: &mut UiFrameResult,
) {
    ui.horizontal_wrapped(|ui| {
        if ui.checkbox(&mut cosmetics.show_weapon, "Deagle").changed() {
            res.cosmetics_changed = true;
        }
        if ui
            .selectable_value(&mut cosmetics.weapon_hand, WeaponHand::Right, "Right")
            .changed()
        {
            res.cosmetics_changed = true;
        }
        if ui
            .selectable_value(&mut cosmetics.weapon_hand, WeaponHand::Left, "Left")
            .changed()
        {
            res.cosmetics_changed = true;
        }
        ui.label(theme::label_sm("(H: Swap)"));
    });
}

fn edit_tint_rgb(ui: &mut egui::Ui, tint: &mut [f32; 4]) -> bool {
    let mut rgb = [
        tint[0].clamp(0.0, 1.0),
        tint[1].clamp(0.0, 1.0),
        tint[2].clamp(0.0, 1.0),
    ];
    if ui.color_edit_button_rgb(&mut rgb).changed() {
        tint[0] = rgb[0];
        tint[1] = rgb[1];
        tint[2] = rgb[2];
        true
    } else {
        false
    }
}

fn draw_settings_visuals_section(
    ui: &mut egui::Ui,
    d: &mut UiDrawContext<'_>,
    res: &mut UiFrameResult,
) {
    egui::Grid::new("settings_visuals_only_grid")
        .num_columns(2)
        .spacing([theme::SP_M, theme::SP_S])
        .show(ui, |ui| {
            ui.label("Viewmodel")
                .on_hover_text("Toggle first-person Deagle viewmodel and handedness (H in-game).");
            draw_weapon_hand_controls(ui, d.cosmetics, res);
            ui.end_row();

            ui.label("Target / Hit / Miss Colors")
                .on_hover_text("Base target color, hit flash color, and miss tracer color.");
            ui.horizontal(|ui| {
                if ui
                    .color_edit_button_rgba_unmultiplied(&mut d.cosmetics.target_color)
                    .changed()
                {
                    res.cosmetics_changed = true;
                }
                if ui
                    .color_edit_button_rgba_unmultiplied(&mut d.cosmetics.hit_target_color)
                    .changed()
                {
                    res.cosmetics_changed = true;
                }
                if ui
                    .color_edit_button_rgba_unmultiplied(&mut d.cosmetics.miss_target_color)
                    .changed()
                {
                    res.cosmetics_changed = true;
                }
            });
            ui.end_row();

            ui.label("Target Material")
                .on_hover_text("PBR metallic and smoothness factors for target spheres/bots.");
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::DragValue::new(&mut d.cosmetics.target_metallic)
                            .prefix("Met: ")
                            .range(0.0..=1.0)
                            .speed(0.02),
                    )
                    .changed()
                {
                    res.cosmetics_changed = true;
                }
                if ui
                    .add(
                        egui::DragValue::new(&mut d.cosmetics.target_smoothness)
                            .prefix("Smooth: ")
                            .range(0.0..=1.0)
                            .speed(0.02),
                    )
                    .changed()
                {
                    res.cosmetics_changed = true;
                }
            });
            ui.end_row();

            ui.label("Healthbar")
                .on_hover_text("Floating healthbar size scale and opacity above multi-HP targets.");
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::DragValue::new(&mut d.cosmetics.healthbar_scale)
                            .prefix("Scale: ")
                            .range(0.0..=3.0)
                            .speed(0.05),
                    )
                    .changed()
                {
                    res.cosmetics_changed = true;
                }
                if ui
                    .add(
                        egui::DragValue::new(&mut d.cosmetics.healthbar_opacity)
                            .prefix("Op: ")
                            .range(0.0..=1.0)
                            .speed(0.02),
                    )
                    .changed()
                {
                    res.cosmetics_changed = true;
                }
            });
            ui.end_row();

            ui.label("Floor brightness & tint")
                .on_hover_text("Arena floor grid scale/brightness and RGB color tint.");
            ui.horizontal(|ui| {
                if edit_tint_rgb(ui, &mut d.cosmetics.floor_tint) {
                    res.cosmetics_changed = true;
                }
                if ui
                    .add(egui::Slider::new(&mut d.cosmetics.floor_tint[3], 0.1..=2.0).step_by(0.05))
                    .changed()
                {
                    res.cosmetics_changed = true;
                }
            });
            ui.end_row();

            ui.label("Wall brightness & tint")
                .on_hover_text("Arena wall grid scale/brightness and RGB color tint.");
            ui.horizontal(|ui| {
                if edit_tint_rgb(ui, &mut d.cosmetics.wall_tint) {
                    res.cosmetics_changed = true;
                }
                if ui
                    .add(egui::Slider::new(&mut d.cosmetics.wall_tint[3], 0.1..=2.0).step_by(0.05))
                    .changed()
                {
                    res.cosmetics_changed = true;
                }
            });
            ui.end_row();

            ui.label("Fog density & sky tint")
                .on_hover_text("Arena atmospheric fog density and sky/fog color tint.");
            ui.horizontal(|ui| {
                if edit_tint_rgb(ui, &mut d.cosmetics.sky_tint) {
                    res.cosmetics_changed = true;
                }
                if ui
                    .add(egui::Slider::new(&mut d.cosmetics.sky_tint[3], 0.0..=2.0).step_by(0.05))
                    .changed()
                {
                    res.cosmetics_changed = true;
                }
            });
            ui.end_row();
        });
}

fn draw_display_section(ui: &mut egui::Ui, d: &mut UiDrawContext<'_>, res: &mut UiFrameResult) {
    egui::Grid::new("settings_display_grid")
        .num_columns(2)
        .spacing([theme::SP_M, theme::SP_S])
        .show(ui, |ui| {
            ui.label("UI Scale").on_hover_text(
                "Scale menus for your display. Auto adapts smoothly to window height.",
            );
            ui.horizontal_wrapped(|ui| {
                let is_auto = matches!(d.ui_scale, UiScaleSetting::Auto);
                if ui.selectable_label(is_auto, "Auto").clicked() {
                    *d.ui_scale = UiScaleSetting::Auto;
                    res.prefs_changed = true;
                }
                let mut fixed_val = match *d.ui_scale {
                    UiScaleSetting::Auto => 1.0_f32,
                    UiScaleSetting::Fixed(v) => v,
                };
                if ui
                    .add(
                        egui::Slider::new(&mut fixed_val, 0.75..=1.5)
                            .step_by(0.05)
                            .suffix("x"),
                    )
                    .changed()
                {
                    *d.ui_scale = UiScaleSetting::Fixed(fixed_val.clamp(0.75, 1.5));
                    res.prefs_changed = true;
                }
            });
            ui.end_row();

            ui.label("Pre-Round Countdown")
                .on_hover_text("Countdown seconds before each round begins (0 = instant start).");
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::DragValue::new(&mut d.ui_state.countdown_secs)
                            .range(0.0..=10.0)
                            .speed(0.5)
                            .suffix("s"),
                    )
                    .changed()
                {
                    res.prefs_changed = true;
                }
                for preset in [0.0, 3.0, 5.0] {
                    if ui.small_button(format!("{preset:.0}s")).clicked() {
                        d.ui_state.countdown_secs = preset;
                        res.prefs_changed = true;
                    }
                }
            });
            ui.end_row();

            ui.label("Present Mode")
                .on_hover_text("Active swapchain presentation mode (set via CLI --present-mode).");
            ui.label(theme::mono_sm(d.present_label));
            ui.end_row();

            ui.label("Max Queued Frames").on_hover_text(
                "Swapchain latency queue depth (1 = lowest latency, 2-3 = smoother pacing).",
            );
            if ui
                .add(
                    egui::DragValue::new(&mut d.render_options.max_queued_frames)
                        .range(1..=3)
                        .speed(1),
                )
                .changed()
            {
                res.render_opts_changed = true;
            }
            ui.end_row();

            ui.label("FPS Limit")
                .on_hover_text("Frame rate cap in FPS (0 = uncapped).");
            if ui
                .add(
                    egui::DragValue::new(&mut d.render_options.fps_limit)
                        .range(0..=1000)
                        .speed(5),
                )
                .changed()
            {
                res.render_opts_changed = true;
            }
            ui.end_row();

            ui.label("Post-Processing FX")
                .on_hover_text("Subtle arena vignette and contrast pass.");
            if ui
                .checkbox(
                    &mut d.render_options.post_processing_fx,
                    "Enable vignette/contrast",
                )
                .changed()
            {
                res.render_opts_changed = true;
            }
            ui.end_row();
        });
}

fn draw_hud_section(ui: &mut egui::Ui, d: &mut UiDrawContext<'_>, res: &mut UiFrameResult) {
    egui::Grid::new("settings_hud_grid")
        .num_columns(2)
        .spacing([theme::SP_M, theme::SP_S])
        .show(ui, |ui| {
            ui.label("HUD Detail")
                .on_hover_text("Minimal: score/acc/time only. Standard: adds sens & FPS. Debug: adds VRAM/RAM/present mode.");
            ui.horizontal_wrapped(|ui| {
                for mode in HudMode::ALL {
                    if ui.selectable_value(d.hud_mode, mode, mode.label()).changed() {
                        res.prefs_changed = true;
                    }
                }
            });
            ui.end_row();
        });
}

fn draw_audio_section(ui: &mut egui::Ui, d: &mut UiDrawContext<'_>, res: &mut UiFrameResult) {
    egui::Grid::new("settings_audio_grid")
        .num_columns(2)
        .spacing([theme::SP_M, theme::SP_S])
        .show(ui, |ui| {
            ui.label("Hit & Countdown Audio")
                .on_hover_text("Low-latency synthesized hit, kill, and countdown audio cues.");
            if ui.checkbox(&mut d.audio_cfg.enabled, "Enabled").changed() {
                res.audio_changed = true;
            }
            ui.end_row();

            ui.label("Hit Sound Cooldown").on_hover_text(
                "Minimum interval between consecutive tracking/rapid-fire hit sounds.",
            );
            let mut cd_ms = d.audio_cfg.hit_sound_cooldown_secs * 1000.0;
            if ui
                .add(
                    egui::DragValue::new(&mut cd_ms)
                        .range(0.0..=500.0)
                        .speed(1.0)
                        .suffix(" ms"),
                )
                .changed()
            {
                d.audio_cfg.hit_sound_cooldown_secs = cd_ms / 1000.0;
                res.audio_changed = true;
            }
            ui.end_row();

            ui.label("Streak Pitch Scaling")
                .on_hover_text("Raise hit sound pitch subtly as consecutive hit streak increases.");
            if ui
                .checkbox(&mut d.audio_cfg.pitch_scaling, "Scale pitch by streak")
                .changed()
            {
                res.audio_changed = true;
            }
            ui.end_row();
        });
}
