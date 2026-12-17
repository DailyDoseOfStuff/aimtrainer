use super::{Breakpoint, UiAction, UiDrawContext, UiFrameResult};
use crate::audio::AudioConfig;
use crate::config::{GameProfileEntry, HudMode, UiScaleSetting, switch_game_profile};
use crate::theme::{self, calibre_card, secondary_pill_button};
use aim_core::profile::Game;
use aim_core::scenario::PlayerBoundsMode;
use aim_core::sensitivity::{
    AdsConfig, GameId, R6S_DEFAULT_MULTIPLIER, SensitivityConfig, SensitivityRandomizerConfig,
};
use aim_core::weapon::WeaponKind;
use aim_render::{ArenaTargetCosmetics, LowLatencyRenderOptions, WeaponHand, WeaponSkin};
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

/// Settings page sections, shown one at a time from a side list (top chips when narrow).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsSection {
    #[default]
    Sensitivity,
    Profiles,
    Customization,
    Video,
    Crosshair,
    Hud,
    Audio,
    Controls,
}

impl SettingsSection {
    pub const ALL: [SettingsSection; 8] = [
        Self::Sensitivity,
        Self::Profiles,
        Self::Customization,
        Self::Video,
        Self::Crosshair,
        Self::Hud,
        Self::Audio,
        Self::Controls,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Sensitivity => "Sensitivity",
            Self::Profiles => "Game profiles",
            Self::Customization => "Gameplay & Custom",
            Self::Video => "Video & display",
            Self::Crosshair => "Crosshair",
            Self::Hud => "HUD",
            Self::Audio => "Audio",
            Self::Controls => "Controls",
        }
    }

    pub fn blurb(self) -> &'static str {
        match self {
            Self::Sensitivity => "Per-game sens, cm/360, ADS and the sens randomizer.",
            Self::Profiles => "VALORANT & Overwatch 2 profiles synced across drills and scenarios.",
            Self::Customization => "Target size, strafe speed, round duration, free movement & arena bounds.",
            Self::Video => "Display, frame rate, FOV and arena look.",
            Self::Crosshair => "Shape, colour and size, with a live preview.",
            Self::Hud => "How much the in-run HUD shows.",
            Self::Audio => "Hit, kill and UI sounds.",
            Self::Controls => "Keys and mouse buttons.",
        }
    }
}

/// Fixed key reference (no rebinding exists yet).
pub const CONTROLS: [(&str, &str); 7] = [
    ("Left mouse", "Fire"),
    ("Right mouse", "Aim down sights (toggle, when ADS is on)"),
    ("W / A / S / D", "Move (drills & movement scenarios)"),
    ("Space", "Jump (movement drills and maps)"),
    ("Ctrl / C", "Crouch (drills & movement scenarios)"),
    ("Esc", "Pause, or back out of a menu"),
    ("Mouse", "Look (raw input)"),
];

fn section_nav_button(ui: &mut egui::Ui, label: &str, active: bool) -> egui::Response {
    ui.add(
        egui::Button::selectable(
            active,
            egui::RichText::new(label)
                .size(14.0)
                .strong()
                .color(if active {
                    theme::ON_PRIMARY
                } else {
                    theme::ON_SURFACE_VARIANT
                }),
        )
        .corner_radius(10.0)
        .min_size(egui::vec2(0.0, 34.0)),
    )
}

pub fn draw_settings_content(
    ui: &mut egui::Ui,
    d: &mut UiDrawContext<'_>,
    from_pause: bool,
    res: &mut UiFrameResult,
    bp: Breakpoint,
) {
    let finder_locked = d.ui_state.finder_session.is_some();
    let drill_locked = d.ui_state.drill.hud.is_some();
    let sens_locked = finder_locked || drill_locked;
    ui.label(theme::headline_md(if from_pause {
        "Settings (paused)"
    } else {
        "Settings"
    }));
    ui.add_space(theme::SP_S);
    if finder_locked || drill_locked {
        let notice = if finder_locked {
            "Sensitivity and Reset All are locked during active AI Sensitivity Finder calibration."
                .to_string()
        } else {
            format!(
                "Sensitivity and Reset All are locked during an active drill ({} profile).",
                d.sens_cfg.game.display_name()
            )
        };
        egui::Frame::new()
            .fill(theme::SURFACE_VARIANT)
            .stroke(egui::Stroke::new(1.0, theme::PRIMARY))
            .corner_radius(10.0)
            .inner_margin(theme::SP_M)
            .show(ui, |ui| {
                ui.add(egui::Label::new(theme::label_md(notice).color(theme::PRIMARY)).wrap());
            });
        ui.add_space(theme::SP_M);
    }

    let total_w = ui.available_width().max(260.0);
    let gap = theme::SP_L;
    let side_w = 200.0;
    let mut section = d.ui_state.settings_section;

    if bp == Breakpoint::Compact {
        ui.horizontal_wrapped(|ui| {
            for s in SettingsSection::ALL {
                if section_nav_button(ui, s.name(), s == section).clicked() {
                    section = s;
                }
            }
        });
        ui.add_space(theme::SP_M);
        draw_section(ui, d, section, sens_locked, res);
        ui.add_space(theme::SP_M);
        draw_footer(ui, d, from_pause, sens_locked, res);
    } else {
        let content_w = (total_w - side_w - gap).clamp(280.0, 860.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(side_w, 0.0),
                egui::Layout::top_down_justified(egui::Align::Min),
                |ui| {
                    ui.set_width(side_w);
                    for s in SettingsSection::ALL {
                        if section_nav_button(ui, s.name(), s == section)
                            .on_hover_text(s.blurb())
                            .clicked()
                        {
                            section = s;
                        }
                    }
                },
            );
            ui.add_space(gap);
            ui.allocate_ui_with_layout(
                egui::vec2(content_w, 0.0),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    ui.set_width(content_w);
                    draw_section(ui, d, section, sens_locked, res);
                    ui.add_space(theme::SP_M);
                    draw_footer(ui, d, from_pause, sens_locked, res);
                },
            );
        });
    }
    d.ui_state.settings_section = section;
}

fn draw_section(
    ui: &mut egui::Ui,
    d: &mut UiDrawContext<'_>,
    section: SettingsSection,
    sens_locked: bool,
    res: &mut UiFrameResult,
) {
    ui.label(theme::body_sm(section.blurb()).color(theme::ON_SURFACE_VARIANT));
    ui.add_space(theme::SP_S);
    let divider = |ui: &mut egui::Ui| {
        ui.add_space(theme::SP_M);
        ui.separator();
        ui.add_space(theme::SP_S);
    };
    match section {
        SettingsSection::Sensitivity => {
            calibre_card(ui, |ui| {
                ui.set_width(ui.available_width());
                section_header(ui, "Sensitivity", !sens_locked, || {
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
                });
                draw_sensitivity_section(ui, d, res);
                divider(ui);
                section_header(ui, "ADS (Aim Down Sights)", !sens_locked, || {
                    d.sens_cfg.ads = AdsConfig::default();
                    res.sens_changed = true;
                });
                draw_ads_section(ui, d, res);
                divider(ui);
                section_header(ui, "Sensitivity Randomizer", !sens_locked, || {
                    d.sens_cfg.randomizer = SensitivityRandomizerConfig::default();
                    res.rand_changed = true;
                });
                draw_randomizer_section(ui, d, res);
            });
        }
        SettingsSection::Profiles => super::drills::draw_profiles_card(ui, d, res),
        SettingsSection::Customization => {
            calibre_card(ui, |ui| {
                ui.set_width(ui.available_width());
                section_header(ui, "Gameplay & Customization", true, || {
                    d.scenario_cfg.target_size_scale = 1.0;
                    d.scenario_cfg.strafe_speed_scale = 1.0;
                    d.scenario_cfg.duration_secs = 60.0;
                    d.scenario_cfg.allow_free_movement = false;
                    d.scenario_cfg.target_count_override = None;
                    d.scenario_cfg.bounds_mode = PlayerBoundsMode::OpenArena;
                    d.scenario_cfg.varied_target_sizes = false;
                    *d.show_boundary_walls = true;
                    d.ui_state.countdown_secs = 3.0;
                    res.prefs_changed = true;
                });
                draw_customization_section(ui, d, res);
            });
        }
        SettingsSection::Video => {
            calibre_card(ui, |ui| {
                ui.set_width(ui.available_width());
                section_header(ui, "Display & Performance", true, || {
                    *d.render_options = LowLatencyRenderOptions::default();
                    *d.ui_scale = UiScaleSetting::Auto;
                    d.ui_state.countdown_secs = 3.0;
                    res.render_opts_changed = true;
                    res.prefs_changed = true;
                });
                draw_display_section(ui, d, res);
                divider(ui);
                section_header(ui, "Visuals & Arena", true, || {
                    *d.cosmetics = ArenaTargetCosmetics::default();
                    res.cosmetics_changed = true;
                });
                draw_settings_visuals_section(ui, d, res);
            });
        }
        SettingsSection::Crosshair => {
            // Stacked (Compact) layout: the settings column is narrow and already scrolls.
            super::crosshair::draw_crosshair_page(
                ui,
                d,
                res,
                ui.available_height(),
                Breakpoint::Compact,
            );
        }
        SettingsSection::Hud => {
            calibre_card(ui, |ui| {
                ui.set_width(ui.available_width());
                section_header(ui, "HUD", true, || {
                    *d.hud_mode = HudMode::Standard;
                    res.prefs_changed = true;
                });
                draw_hud_section(ui, d, res);
            });
        }
        SettingsSection::Audio => {
            calibre_card(ui, |ui| {
                ui.set_width(ui.available_width());
                section_header(ui, "Audio", true, || {
                    *d.audio_cfg = AudioConfig::default();
                    res.audio_changed = true;
                });
                draw_audio_section(ui, d, res);
            });
        }
        SettingsSection::Controls => {
            calibre_card(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(theme::headline_sm("Controls"));
                ui.add_space(theme::SP_XS);
                egui::Grid::new("settings_controls_grid")
                    .num_columns(2)
                    .spacing([theme::SP_XL, theme::SP_S])
                    .striped(true)
                    .show(ui, |ui| {
                        for (key, what) in CONTROLS {
                            ui.label(theme::mono_sm(key));
                            ui.label(theme::body_md(what));
                            ui.end_row();
                        }
                    });
                ui.add_space(theme::SP_S);
                ui.label(
                    theme::body_sm("Keys are fixed for now; movement uses physical key positions.")
                        .color(theme::ON_SURFACE_VARIANT),
                );
            });
        }
    }
}

fn draw_footer(
    ui: &mut egui::Ui,
    d: &mut UiDrawContext<'_>,
    from_pause: bool,
    sens_locked: bool,
    res: &mut UiFrameResult,
) {
    calibre_card(ui, |ui| {
        ui.set_width(ui.available_width());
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
            if from_pause && secondary_pill_button(ui, "Back to Pause").clicked() {
                res.action = Some(UiAction::BackFromSettings);
            }
            ui.add_enabled_ui(!sens_locked, |ui| {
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
}

fn draw_sensitivity_section(ui: &mut egui::Ui, d: &mut UiDrawContext<'_>, res: &mut UiFrameResult) {
    let unlocked = d.ui_state.finder_session.is_none() && d.ui_state.drill.hud.is_none();
    ui.add_enabled_ui(unlocked, |ui| {
        egui::Grid::new("settings_sens_grid")
            .num_columns(2)
            .spacing([theme::SP_M, theme::SP_S])
            .show(ui, |ui| {
                ui.label("Game Preset")
                    .on_hover_text("Source game sensitivity scale used to convert to cm/360°.");
                let current_name = if d.ui_state.drill.hud.is_some() {
                    d.sens_cfg.game.display_name()
                } else {
                    GameId::ALL_PRESETS[*d.selected_game_idx].display_name()
                };
                egui::ComboBox::from_id_salt("settings_game_preset")
                    .selected_text(current_name)
                    .show_ui(ui, |ui| {
                        for (idx, preset) in GameId::ALL_PRESETS.iter().enumerate() {
                            if ui
                                .selectable_value(d.selected_game_idx, idx, preset.display_name())
                                .clicked()
                            {
                                let prev_game = d.sens_cfg.game;
                                let next_game = match preset {
                                    GameId::RainbowSixSiege { .. } => GameId::RainbowSixSiege {
                                        multiplier: *d.r6_mult,
                                    },
                                    other => *other,
                                };
                                switch_game_profile(
                                    d.game_profiles,
                                    prev_game,
                                    next_game,
                                    d.sens_cfg,
                                    d.r6_mult,
                                    &mut d.ui_state.weapon,
                                    d.crosshair_builder,
                                );
                                res.sens_changed = true;
                                res.prefs_changed = true;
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

        // Keep active game's persistent profile & drill profile in sync whenever sensitivity edits occur.
        if res.sens_changed {
            let active_key = d.sens_cfg.game.cli_name().to_string();
            d.game_profiles.insert(
                active_key,
                GameProfileEntry::from_active(
                    d.sens_cfg,
                    *d.r6_mult,
                    d.ui_state.weapon,
                    *d.crosshair_builder,
                ),
            );
            let drill_game = match d.sens_cfg.game {
                GameId::Valorant => Some(Game::Valorant),
                GameId::Overwatch => Some(Game::Overwatch),
                _ => None,
            };
            if let Some(g) = drill_game {
                let dp = d.ui_state.drill.profile_mut(g);
                dp.sens = d.sens_cfg.in_game_sens;
                dp.dpi = d.sens_cfg.dpi;
                if g == Game::Overwatch {
                    dp.fov_h = d.sens_cfg.fov_deg.clamp(80.0, 103.0);
                }
                let idx = if g == Game::Valorant { 0 } else { 1 };
                d.ui_state.drill.pending_save[idx] = true;
            }
        }

        ui.add_space(theme::SP_M);
        ui.label(theme::label_md("Quick Switch Per-Game Profiles"));
        ui.label(
            theme::body_sm(
                "Each game saves its own sensitivity, DPI, FOV, ADS, weapon, and crosshair independently.",
            )
            .color(theme::ON_SURFACE_VARIANT),
        );
        ui.add_space(theme::SP_XS);
        ui.horizontal_wrapped(|ui| {
            for quick_game in [GameId::Valorant, GameId::Overwatch, GameId::Cs2, GameId::ApexLegends] {
                let is_active = d.sens_cfg.game.cli_name() == quick_game.cli_name();
                let entry = d
                    .game_profiles
                    .get(quick_game.cli_name())
                    .cloned()
                    .unwrap_or_else(|| GameProfileEntry::default_for_game(quick_game));
                let cm = if is_active {
                    d.sens_cfg.cm_per_360()
                } else {
                    entry.cm_per_360(quick_game)
                };
                let label = format!(
                    "{} ({:.3} · {:.1}cm)",
                    quick_game.display_name(),
                    if is_active { d.sens_cfg.in_game_sens } else { entry.in_game_sens },
                    cm
                );
                let btn = egui::Button::selectable(is_active, theme::label_sm(label))
                    .corner_radius(10.0);
                if ui.add(btn).clicked() && !is_active {
                    let prev_game = d.sens_cfg.game;
                    switch_game_profile(
                        d.game_profiles,
                        prev_game,
                        quick_game,
                        d.sens_cfg,
                        d.r6_mult,
                        &mut d.ui_state.weapon,
                        d.crosshair_builder,
                    );
                    if let Some(idx) = GameId::ALL_PRESETS
                        .iter()
                        .position(|g| g.cli_name() == quick_game.cli_name())
                    {
                        *d.selected_game_idx = idx;
                    }
                    res.sens_changed = true;
                    res.prefs_changed = true;
                }
            }
        });
    });
}

fn draw_customization_section(
    ui: &mut egui::Ui,
    d: &mut UiDrawContext<'_>,
    res: &mut UiFrameResult,
) {
    egui::Grid::new("settings_custom_grid")
        .num_columns(2)
        .spacing([theme::SP_M, theme::SP_S])
        .show(ui, |ui| {
            ui.label("Target Size Scale")
                .on_hover_text("Scales target & hitbox sizes across scenarios and drills (1.0x = default).");
            ui.vertical(|ui| {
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
                ui.horizontal_wrapped(|ui| {
                    for (label, val) in [
                        ("0.45x Micro", 0.45_f64),
                        ("0.65x Small", 0.65),
                        ("1.0x Default", 1.0),
                        ("1.5x Large", 1.5),
                        ("2.0x Giant", 2.0),
                    ] {
                        let active = (d.scenario_cfg.target_size_scale - val).abs() < 0.02;
                        if ui.selectable_label(active, label).clicked() {
                            d.scenario_cfg.target_size_scale = val;
                            res.prefs_changed = true;
                        }
                    }
                });
            });
            ui.end_row();

            ui.label("Mixed Target Sizes")
                .on_hover_text("Spawn targets in a mix of sizes (0.55x to 1.85x) simultaneously in any scenario.");
            if ui
                .checkbox(
                    &mut d.scenario_cfg.varied_target_sizes,
                    "Spawn mixed small / medium / large targets at once",
                )
                .changed()
            {
                res.prefs_changed = true;
            }
            ui.end_row();

            ui.label("Strafe / Bot Speed")
                .on_hover_text("Multiplier for target & drill bot movement speed (0.25x to 2.5x).");
            ui.vertical(|ui| {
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
                ui.horizontal_wrapped(|ui| {
                    for (label, val) in [
                        ("0.5x Slow", 0.5_f64),
                        ("1.0x Normal", 1.0),
                        ("1.5x Fast", 1.5),
                        ("2.0x Hyper", 2.0),
                    ] {
                        let active = (d.scenario_cfg.strafe_speed_scale - val).abs() < 0.02;
                        if ui.selectable_label(active, label).clicked() {
                            d.scenario_cfg.strafe_speed_scale = val;
                            res.prefs_changed = true;
                        }
                    }
                });
            });
            ui.end_row();

            ui.label("Round Duration")
                .on_hover_text("Duration of each scenario or drill round in seconds.");
            ui.vertical(|ui| {
                if ui
                    .add(
                        egui::Slider::new(&mut d.scenario_cfg.duration_secs, 10.0..=180.0)
                            .step_by(5.0)
                            .suffix(" s"),
                    )
                    .changed()
                {
                    res.prefs_changed = true;
                }
                ui.horizontal_wrapped(|ui| {
                    for secs in [15.0_f64, 30.0, 60.0, 90.0, 120.0] {
                        let active = (d.scenario_cfg.duration_secs - secs).abs() < 0.5;
                        if ui
                            .selectable_label(active, format!("{}s", secs as u32))
                            .clicked()
                        {
                            d.scenario_cfg.duration_secs = secs;
                            res.prefs_changed = true;
                        }
                    }
                });
            });
            ui.end_row();

            ui.label("Pre-Round Countdown")
                .on_hover_text("Countdown before the timer starts (0s = instant start).");
            if ui
                .add(
                    egui::Slider::new(&mut d.ui_state.countdown_secs, 0.0..=5.0)
                        .step_by(1.0)
                        .suffix(" s"),
                )
                .changed()
            {
                res.prefs_changed = true;
            }
            ui.end_row();

            ui.label("Target Count Override")
                .on_hover_text("Override simultaneous target count for scenarios (leave unchecked for map default).");
            ui.horizontal(|ui| {
                let mut custom_on = d.scenario_cfg.target_count_override.is_some();
                if ui.checkbox(&mut custom_on, "Custom").changed() {
                    d.scenario_cfg.target_count_override = if custom_on { Some(3) } else { None };
                    res.prefs_changed = true;
                }
                if let Some(ref mut count) = d.scenario_cfg.target_count_override
                    && ui
                        .add(egui::DragValue::new(count).range(1..=12))
                        .changed()
                {
                    res.prefs_changed = true;
                }
            });
            ui.end_row();

            ui.label("Free Movement (WASD)")
                .on_hover_text("Enable WASD/Space/Crouch movement even on static or standing scenarios.");
            if ui
                .checkbox(
                    &mut d.scenario_cfg.allow_free_movement,
                    "Allow WASD on all scenarios",
                )
                .changed()
            {
                res.prefs_changed = true;
            }
            ui.end_row();

            ui.label("Strafe & Peek Bounds")
                .on_hover_text("Open Arena lets you move freely across the full room; Walled Zone keeps a compact box with visible walls.");
            ui.horizontal_wrapped(|ui| {
                for mode in PlayerBoundsMode::ALL {
                    let selected = d.scenario_cfg.bounds_mode == mode;
                    if ui
                        .selectable_label(selected, mode.label())
                        .on_hover_text(match mode {
                            PlayerBoundsMode::OpenArena => {
                                "Move freely across the entire visible room with solid cover collision."
                            }
                            PlayerBoundsMode::WalledZone => {
                                "Stay inside a compact strafe/peek box with visible perimeter walls."
                            }
                        })
                        .clicked()
                    {
                        d.scenario_cfg.bounds_mode = mode;
                        res.prefs_changed = true;
                    }
                }
            });
            ui.end_row();

            if d.scenario_cfg.bounds_mode == PlayerBoundsMode::WalledZone {
                ui.label("Show Boundary Walls")
                    .on_hover_text("Render visible perimeter walls around the Walled Zone so there are no invisible barriers.");
                if ui
                    .checkbox(d.show_boundary_walls, "Render visible zone walls")
                    .changed()
                {
                    res.prefs_changed = true;
                }
                ui.end_row();
            }
        });
}

fn draw_ads_section(ui: &mut egui::Ui, d: &mut UiDrawContext<'_>, res: &mut UiFrameResult) {
    let unlocked = d.ui_state.finder_session.is_none() && d.ui_state.drill.hud.is_none();
    ui.add_enabled_ui(unlocked, |ui| {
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
    let unlocked = d.ui_state.finder_session.is_none() && d.ui_state.drill.hud.is_none();
    ui.add_enabled_ui(unlocked, |ui| {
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

fn draw_weapon_skin_picker(
    ui: &mut egui::Ui,
    cosmetics: &mut ArenaTargetCosmetics,
    res: &mut UiFrameResult,
) {
    egui::ComboBox::from_id_salt("weapon_skin_combo")
        .selected_text(cosmetics.weapon_skin.label())
        .show_ui(ui, |ui| {
            for skin in WeaponSkin::ALL {
                if ui
                    .selectable_value(&mut cosmetics.weapon_skin, skin, skin.label())
                    .changed()
                {
                    res.cosmetics_changed = true;
                }
            }
        });
}

fn draw_weapon_recoil_picker(ui: &mut egui::Ui, weapon: &mut WeaponKind, res: &mut UiFrameResult) {
    egui::ComboBox::from_id_salt("weapon_recoil_combo")
        .selected_text(weapon.display_name())
        .show_ui(ui, |ui| {
            for kind in WeaponKind::ALL {
                if ui
                    .selectable_value(weapon, kind, kind.display_name())
                    .on_hover_text(kind.summary())
                    .changed()
                {
                    res.prefs_changed = true;
                }
            }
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

            ui.label("Weapon Skin")
                .on_hover_text("Finish for the first-person gun. Stock is the original look.");
            draw_weapon_skin_picker(ui, d.cosmetics, res);
            ui.end_row();

            ui.label("Recoil").on_hover_text(
                "How the gun kicks your aim in the regular scenarios. Classic only kicks the model; \
                 drills keep their own recoil.",
            );
            draw_weapon_recoil_picker(ui, &mut d.ui_state.weapon, res);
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

            ui.label("Floor grid size & tint")
                .on_hover_text("Arena floor grid size and RGB color tint.");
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

            ui.label("Wall grid size & tint")
                .on_hover_text("Arena wall grid size and RGB color tint.");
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
                .on_hover_text("Minimal and Standard: timer and score only. Debug: adds accuracy, kills, sens, FPS, VRAM/RAM and present mode.");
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
