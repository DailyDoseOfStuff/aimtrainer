use super::{Breakpoint, UiDrawContext, UiFrameResult};
use crate::theme::{self, calibre_card, secondary_pill_button, slider_row};
use aim_render::{CrosshairBuilderConfig, build_crosshair_geometry};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PreviewBg {
    #[default]
    Arena,
    Sky,
    Target,
    Checker,
}

impl PreviewBg {
    pub const ALL: [Self; 4] = [Self::Arena, Self::Sky, Self::Target, Self::Checker];

    pub fn label(self) -> &'static str {
        match self {
            Self::Arena => "Arena",
            Self::Sky => "Sky",
            Self::Target => "Target",
            Self::Checker => "Checker",
        }
    }
}

const B64_ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64_encode(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64_ALPHABET[((triple >> 18) & 0x3F) as usize] as char);
        out.push(B64_ALPHABET[((triple >> 12) & 0x3F) as usize] as char);
        out.push(if chunk.len() > 1 {
            B64_ALPHABET[((triple >> 6) & 0x3F) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            B64_ALPHABET[(triple & 0x3F) as usize] as char
        } else {
            '='
        });
    }
    out
}

pub fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
    let cleaned: Vec<u8> = input.bytes().filter(|b| !b.is_ascii_whitespace()).collect();
    if cleaned.is_empty() || !cleaned.len().is_multiple_of(4) {
        return Err("invalid base64 length".to_string());
    }
    let val = |b: u8| -> Result<u8, String> {
        match b {
            b'A'..=b'Z' => Ok(b - b'A'),
            b'a'..=b'z' => Ok(b - b'a' + 26),
            b'0'..=b'9' => Ok(b - b'0' + 52),
            b'+' => Ok(62),
            b'/' => Ok(63),
            _ => Err(format!("invalid base64 character '{}'", b as char)),
        }
    };
    let mut out = Vec::with_capacity((cleaned.len() / 4) * 3);
    let (chunks, _) = cleaned.as_chunks::<4>();
    for (idx, chunk) in chunks.iter().enumerate() {
        let pad1 = chunk[2] == b'=';
        let pad2 = chunk[3] == b'=';
        if pad1 && !pad2 {
            return Err("invalid base64 padding".to_string());
        }
        if (pad1 || pad2) && (idx + 1) * 4 != cleaned.len() {
            return Err("unexpected base64 padding before end".to_string());
        }
        let v0 = val(chunk[0])? as u32;
        let v1 = val(chunk[1])? as u32;
        let v2 = if pad1 { 0 } else { val(chunk[2])? as u32 };
        let v3 = if pad2 { 0 } else { val(chunk[3])? as u32 };
        let triple = (v0 << 18) | (v1 << 12) | (v2 << 6) | v3;
        out.push(((triple >> 16) & 0xFF) as u8);
        if !pad1 {
            out.push(((triple >> 8) & 0xFF) as u8);
        }
        if !pad2 {
            out.push((triple & 0xFF) as u8);
        }
    }
    Ok(out)
}

pub fn encode_crosshair_code(ch: &CrosshairBuilderConfig) -> Result<String, String> {
    let json = serde_json::to_vec(ch).map_err(|e| format!("serialize crosshair failed: {e}"))?;
    Ok(base64_encode(&json))
}

pub fn decode_crosshair_code(code: &str) -> Result<CrosshairBuilderConfig, String> {
    let bytes = base64_decode(code)?;
    serde_json::from_slice::<CrosshairBuilderConfig>(&bytes)
        .map_err(|e| format!("invalid crosshair JSON: {e}"))
}

fn presets() -> [(&'static str, CrosshairBuilderConfig); 6] {
    let def = CrosshairBuilderConfig::default();
    [
        ("Default", def),
        (
            "Dot",
            CrosshairBuilderConfig {
                dot: true,
                dot_size_px: 4.0,
                dot_opacity: 1.0,
                inner_enabled: false,
                outline_enabled: true,
                outline_thickness_px: 1.0,
                outline_opacity: 0.85,
                ..def
            },
        ),
        (
            "Classic Cross",
            CrosshairBuilderConfig {
                dot: false,
                inner_enabled: true,
                length_px: 6.0,
                thickness_px: 2.0,
                center_gap_px: 3.0,
                outline_enabled: true,
                outline_thickness_px: 1.0,
                outline_opacity: 0.8,
                ..def
            },
        ),
        (
            "T-Shape",
            CrosshairBuilderConfig {
                dot: false,
                inner_enabled: true,
                length_px: 5.0,
                thickness_px: 2.0,
                center_gap_px: 2.0,
                t_style: true,
                outline_enabled: true,
                outline_thickness_px: 1.0,
                outline_opacity: 0.75,
                ..def
            },
        ),
        (
            "Circle-Dot",
            CrosshairBuilderConfig {
                dot: true,
                dot_size_px: 2.0,
                dot_opacity: 1.0,
                inner_enabled: false,
                circle_enabled: true,
                circle_radius_px: 10.0,
                circle_thickness_px: 2.0,
                outline_enabled: true,
                outline_thickness_px: 1.0,
                outline_opacity: 0.75,
                ..def
            },
        ),
        (
            "Tiny Pro",
            CrosshairBuilderConfig {
                dot: false,
                inner_enabled: true,
                length_px: 3.0,
                thickness_px: 1.0,
                center_gap_px: 2.0,
                color: [0.0, 1.0, 1.0, 1.0],
                outline_enabled: true,
                outline_thickness_px: 1.0,
                outline_opacity: 0.9,
                ..def
            },
        ),
    ]
}

fn color_swatches() -> [(&'static str, [f32; 3]); 6] {
    [
        ("White", [1.0, 1.0, 1.0]),
        ("Green", [0.0, 1.0, 0.0]),
        ("Cyan", [0.0, 1.0, 1.0]),
        ("Yellow", [1.0, 1.0, 0.0]),
        ("Magenta", [1.0, 0.0, 1.0]),
        ("Red", [1.0, 0.2, 0.2]),
    ]
}

pub fn draw_crosshair_page(
    ui: &mut egui::Ui,
    d: &mut UiDrawContext<'_>,
    res: &mut UiFrameResult,
    panel_h: f32,
    bp: Breakpoint,
) {
    let total_w = ui.available_width().max(260.0);
    let gap = theme::SP_L;
    let stacked = bp == Breakpoint::Compact;
    let preview_h = if stacked {
        220.0
    } else {
        (panel_h * 0.44).clamp(240.0, 380.0)
    };

    if !d.ui_state.paste_code_open
        && let Some(pasted) = ui.input(|i| {
            i.events.iter().find_map(|ev| match ev {
                egui::Event::Paste(s) => Some(s.clone()),
                _ => None,
            })
        })
        && let Ok(parsed) = decode_crosshair_code(&pasted)
    {
        *d.crosshair_builder = parsed;
        res.crosshair_changed = true;
        d.ui_state.crosshair_code_status = Some("Applied pasted crosshair code".to_string());
    }

    let draw_preview_card = |ui: &mut egui::Ui, d: &mut UiDrawContext<'_>| {
        calibre_card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(theme::headline_md("Crosshair Preview"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(theme::label_sm("1:1 pixel accurate").color(theme::SECONDARY));
                });
            });
            ui.add_space(theme::SP_S);
            draw_crosshair_preview(
                ui,
                *d.crosshair_builder,
                egui::vec2(ui.available_width(), preview_h),
                d.ui_state.preview_bg != PreviewBg::Target,
                d.ui_state.preview_bg,
                d.ui_state.preview_zoom,
                d.cosmetics.target_color,
            );
            ui.add_space(theme::SP_M);
            ui.label(theme::label_sm("PREVIEW OPTIONS"));
            ui.add_space(theme::SP_XS);
            ui.horizontal_wrapped(|ui| {
                ui.label(theme::body_sm("Background:"));
                for bg in PreviewBg::ALL {
                    ui.selectable_value(&mut d.ui_state.preview_bg, bg, bg.label());
                }
            });
            ui.add_space(theme::SP_XS);
            ui.horizontal_wrapped(|ui| {
                ui.label(theme::body_sm("Zoom:"));
                for z in [1_u8, 2, 4] {
                    ui.selectable_value(&mut d.ui_state.preview_zoom, z, format!("{z}x"));
                }
            });
        });
    };

    let draw_controls_card = |ui: &mut egui::Ui,
                              d: &mut UiDrawContext<'_>,
                              res: &mut UiFrameResult| {
        let def = CrosshairBuilderConfig::default();
        calibre_card(ui, |ui| {
            // 1. Presets + Copy/Paste code
            ui.label(theme::headline_md("Crosshair Editor"));
            ui.add_space(theme::SP_S);
            ui.label(theme::label_sm("PRESETS & CODE"));
            ui.add_space(theme::SP_XS);
            ui.horizontal_wrapped(|ui| {
                for (name, preset) in presets() {
                    if ui.small_button(name).clicked() {
                        *d.crosshair_builder = preset;
                        res.crosshair_changed = true;
                    }
                }
            });
            ui.add_space(theme::SP_XS);
            ui.horizontal_wrapped(|ui| {
                if secondary_pill_button(ui, "Copy code").clicked() {
                    match encode_crosshair_code(d.crosshair_builder) {
                        Ok(code) => {
                            ui.ctx().copy_text(code);
                            d.ui_state.crosshair_code_status =
                                Some("Copied crosshair code to clipboard".to_string());
                        }
                        Err(err) => {
                            d.ui_state.crosshair_code_status = Some(err);
                        }
                    }
                }
                if secondary_pill_button(ui, "Paste code").clicked() {
                    d.ui_state.paste_code_open = !d.ui_state.paste_code_open;
                }
                if let Some(status) = &d.ui_state.crosshair_code_status {
                    ui.label(theme::body_sm(status).color(theme::SECONDARY));
                }
            });
            if d.ui_state.paste_code_open {
                ui.add_space(theme::SP_XS);
                ui.horizontal(|ui| {
                    let w = (ui.available_width() - 90.0).max(120.0);
                    ui.add_sized(
                        [w, 28.0],
                        egui::TextEdit::singleline(&mut d.ui_state.paste_code_buf)
                            .hint_text("Paste base64 crosshair code (Ctrl+V)..."),
                    );
                    if ui.button("Apply").clicked() {
                        match decode_crosshair_code(&d.ui_state.paste_code_buf) {
                            Ok(parsed) => {
                                *d.crosshair_builder = parsed;
                                res.crosshair_changed = true;
                                d.ui_state.paste_code_open = false;
                                d.ui_state.paste_code_buf.clear();
                                d.ui_state.crosshair_code_status =
                                    Some("Applied pasted crosshair code".to_string());
                            }
                            Err(err) => {
                                d.ui_state.crosshair_code_status = Some(err);
                            }
                        }
                    }
                });
            }

            ui.add_space(theme::SP_M);
            // 2. Color
            egui::CollapsingHeader::new(theme::headline_sm("Color"))
                .default_open(true)
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for (name, rgb) in color_swatches() {
                            let c32 = egui::Color32::from_rgb(
                                (rgb[0] * 255.0) as u8,
                                (rgb[1] * 255.0) as u8,
                                (rgb[2] * 255.0) as u8,
                            );
                            let btn = egui::Button::new("")
                                .fill(c32)
                                .stroke(egui::Stroke::new(1.0, theme::OUTLINE))
                                .min_size(egui::vec2(26.0, 22.0));
                            if ui.add(btn).on_hover_text(name).clicked() {
                                d.crosshair_builder.color[0] = rgb[0];
                                d.crosshair_builder.color[1] = rgb[1];
                                d.crosshair_builder.color[2] = rgb[2];
                                res.crosshair_changed = true;
                            }
                        }
                        if ui
                            .color_edit_button_rgba_unmultiplied(&mut d.crosshair_builder.color)
                            .changed()
                        {
                            res.crosshair_changed = true;
                        }
                    });
                    ui.add_space(theme::SP_XS);
                    if slider_row(
                        ui,
                        "Opacity",
                        &mut d.crosshair_builder.color[3],
                        0.0..=1.0,
                        0.05,
                        "",
                        def.color[3],
                    ) {
                        res.crosshair_changed = true;
                    }
                });

            // 3. Center dot
            egui::CollapsingHeader::new(theme::headline_sm("Center dot"))
                .default_open(true)
                .show(ui, |ui| {
                    if ui
                        .checkbox(&mut d.crosshair_builder.dot, "Enable center dot")
                        .changed()
                    {
                        res.crosshair_changed = true;
                    }
                    ui.add_enabled_ui(d.crosshair_builder.dot, |ui| {
                        if slider_row(
                            ui,
                            "Size",
                            &mut d.crosshair_builder.dot_size_px,
                            1.0..=10.0,
                            1.0,
                            " px",
                            def.dot_size_px,
                        ) {
                            res.crosshair_changed = true;
                        }
                        if slider_row(
                            ui,
                            "Opacity",
                            &mut d.crosshair_builder.dot_opacity,
                            0.0..=1.0,
                            0.05,
                            "",
                            def.dot_opacity,
                        ) {
                            res.crosshair_changed = true;
                        }
                    });
                });

            // 4. Inner lines
            egui::CollapsingHeader::new(theme::headline_sm("Inner lines"))
                .default_open(true)
                .show(ui, |ui| {
                    if ui
                        .checkbox(&mut d.crosshair_builder.inner_enabled, "Enable inner lines")
                        .changed()
                    {
                        res.crosshair_changed = true;
                    }
                    ui.add_enabled_ui(d.crosshair_builder.inner_enabled, |ui| {
                        if slider_row(
                            ui,
                            "Length",
                            &mut d.crosshair_builder.length_px,
                            0.0..=20.0,
                            1.0,
                            " px",
                            def.length_px,
                        ) {
                            res.crosshair_changed = true;
                        }
                        if slider_row(
                            ui,
                            "Thickness",
                            &mut d.crosshair_builder.thickness_px,
                            1.0..=10.0,
                            1.0,
                            " px",
                            def.thickness_px,
                        ) {
                            res.crosshair_changed = true;
                        }
                        if slider_row(
                            ui,
                            "Gap",
                            &mut d.crosshair_builder.center_gap_px,
                            -5.0..=20.0,
                            1.0,
                            " px",
                            def.center_gap_px,
                        ) {
                            res.crosshair_changed = true;
                        }
                        if ui
                            .checkbox(&mut d.crosshair_builder.t_style, "T-style (hide top arm)")
                            .changed()
                        {
                            res.crosshair_changed = true;
                        }
                    });
                });

            // 5. Outer lines
            egui::CollapsingHeader::new(theme::headline_sm("Outer lines"))
                .default_open(true)
                .show(ui, |ui| {
                    if ui
                        .checkbox(&mut d.crosshair_builder.outer_enabled, "Enable outer lines")
                        .changed()
                    {
                        if d.crosshair_builder.outer_enabled
                            && d.crosshair_builder.outer_length_px <= 0.0
                        {
                            d.crosshair_builder.outer_length_px = 4.0;
                            d.crosshair_builder.outer_thickness_px = 2.0;
                            d.crosshair_builder.outer_gap_px = 10.0;
                        }
                        res.crosshair_changed = true;
                    }
                    ui.add_enabled_ui(d.crosshair_builder.outer_enabled, |ui| {
                        if slider_row(
                            ui,
                            "Length",
                            &mut d.crosshair_builder.outer_length_px,
                            0.0..=20.0,
                            1.0,
                            " px",
                            4.0,
                        ) {
                            res.crosshair_changed = true;
                        }
                        if slider_row(
                            ui,
                            "Thickness",
                            &mut d.crosshair_builder.outer_thickness_px,
                            1.0..=10.0,
                            1.0,
                            " px",
                            2.0,
                        ) {
                            res.crosshair_changed = true;
                        }
                        if slider_row(
                            ui,
                            "Gap",
                            &mut d.crosshair_builder.outer_gap_px,
                            -5.0..=32.0,
                            1.0,
                            " px",
                            10.0,
                        ) {
                            res.crosshair_changed = true;
                        }
                    });
                });

            // 6. Outline
            egui::CollapsingHeader::new(theme::headline_sm("Outline"))
                .default_open(true)
                .show(ui, |ui| {
                    if ui
                        .checkbox(&mut d.crosshair_builder.outline_enabled, "Enable outline")
                        .changed()
                    {
                        if d.crosshair_builder.outline_enabled
                            && d.crosshair_builder.outline_opacity <= 0.01
                        {
                            d.crosshair_builder.outline_opacity = 0.85;
                        }
                        res.crosshair_changed = true;
                    }
                    ui.add_enabled_ui(d.crosshair_builder.outline_enabled, |ui| {
                        if slider_row(
                            ui,
                            "Thickness",
                            &mut d.crosshair_builder.outline_thickness_px,
                            1.0..=4.0,
                            1.0,
                            " px",
                            def.outline_thickness_px,
                        ) {
                            res.crosshair_changed = true;
                        }
                        if slider_row(
                            ui,
                            "Opacity",
                            &mut d.crosshair_builder.outline_opacity,
                            0.0..=1.0,
                            0.05,
                            "",
                            0.85,
                        ) {
                            res.crosshair_changed = true;
                        }
                    });
                });

            // 7. Circle
            egui::CollapsingHeader::new(theme::headline_sm("Circle"))
                .default_open(true)
                .show(ui, |ui| {
                    if ui
                        .checkbox(&mut d.crosshair_builder.circle_enabled, "Enable circle")
                        .changed()
                    {
                        if d.crosshair_builder.circle_enabled
                            && d.crosshair_builder.circle_radius_px <= 0.5
                        {
                            d.crosshair_builder.circle_radius_px = 12.0;
                        }
                        res.crosshair_changed = true;
                    }
                    ui.add_enabled_ui(d.crosshair_builder.circle_enabled, |ui| {
                        if slider_row(
                            ui,
                            "Radius",
                            &mut d.crosshair_builder.circle_radius_px,
                            2.0..=64.0,
                            1.0,
                            " px",
                            12.0,
                        ) {
                            res.crosshair_changed = true;
                        }
                        if slider_row(
                            ui,
                            "Thickness",
                            &mut d.crosshair_builder.circle_thickness_px,
                            1.0..=6.0,
                            1.0,
                            " px",
                            def.circle_thickness_px,
                        ) {
                            res.crosshair_changed = true;
                        }
                    });
                });

            // 8. Dynamic
            egui::CollapsingHeader::new(theme::headline_sm("Dynamic"))
                .default_open(true)
                .show(ui, |ui| {
                    if slider_row(
                        ui,
                        "Error / Bloom",
                        &mut d.crosshair_builder.dynamic_error_gap_px,
                        0.0..=24.0,
                        1.0,
                        " px",
                        def.dynamic_error_gap_px,
                    ) {
                        res.crosshair_changed = true;
                    }
                });

            ui.add_space(theme::SP_M);
            ui.separator();
            ui.add_space(theme::SP_S);
            if secondary_pill_button(ui, "Reset crosshair").clicked() {
                *d.crosshair_builder = CrosshairBuilderConfig::default();
                d.ui_state.crosshair_code_status = Some("Crosshair reset to defaults".to_string());
                res.crosshair_changed = true;
            }
        });
    };

    if stacked {
        draw_preview_card(ui, d);
        ui.add_space(theme::SP_L);
        draw_controls_card(ui, d, res);
    } else {
        let left_w = ((total_w - gap) * 0.45).max(260.0);
        let right_w = (total_w - gap - left_w).max(300.0);
        ui.horizontal_top(|ui| {
            ui.allocate_ui_with_layout(
                egui::vec2(left_w, panel_h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| draw_preview_card(ui, d),
            );
            ui.add_space(gap);
            ui.allocate_ui_with_layout(
                egui::vec2(right_w, panel_h),
                egui::Layout::top_down(egui::Align::Min),
                |ui| {
                    egui::ScrollArea::vertical()
                        .id_salt("crosshair_controls_scroll")
                        .auto_shrink([false, false])
                        .show(ui, |ui| draw_controls_card(ui, d, res));
                },
            );
        });
    }
}

fn rgba_to_c32(rgba: [f32; 4]) -> egui::Color32 {
    egui::Color32::from_rgba_unmultiplied(
        (rgba[0].clamp(0.0, 1.0) * 255.0) as u8,
        (rgba[1].clamp(0.0, 1.0) * 255.0) as u8,
        (rgba[2].clamp(0.0, 1.0) * 255.0) as u8,
        (rgba[3].clamp(0.0, 1.0) * 255.0) as u8,
    )
}

pub fn draw_crosshair_preview(
    ui: &mut egui::Ui,
    ch: CrosshairBuilderConfig,
    size: egui::Vec2,
    show_target: bool,
    bg: PreviewBg,
    zoom: u8,
    target_color: [f32; 4],
) {
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let p = ui.painter_at(rect);
    let bg_fill = match bg {
        PreviewBg::Arena => theme::SURFACE_DIM,
        PreviewBg::Sky => egui::Color32::from_rgb(0xC8, 0xD6, 0xE5),
        PreviewBg::Target => egui::Color32::from_rgb(
            (target_color[0].clamp(0.0, 1.0) * 255.0) as u8,
            (target_color[1].clamp(0.0, 1.0) * 255.0) as u8,
            (target_color[2].clamp(0.0, 1.0) * 255.0) as u8,
        ),
        PreviewBg::Checker => theme::SURFACE_CONTAINER_LOWEST,
    };
    p.rect_filled(rect, 10.0, bg_fill);
    if bg == PreviewBg::Checker {
        let tile = 16.0;
        let cols = (rect.width() / tile).ceil() as i32;
        let rows = (rect.height() / tile).ceil() as i32;
        for ry in 0..rows {
            for rx in 0..cols {
                if (rx + ry) % 2 == 0 {
                    let r = egui::Rect::from_min_size(
                        egui::pos2(
                            rect.left() + rx as f32 * tile,
                            rect.top() + ry as f32 * tile,
                        ),
                        egui::vec2(tile, tile),
                    )
                    .intersect(rect);
                    p.rect_filled(r, 0.0, theme::SURFACE_CONTAINER);
                }
            }
        }
    }

    let c = rect.center();
    if show_target && bg != PreviewBg::Target {
        let tc = rgba_to_c32([target_color[0], target_color[1], target_color[2], 1.0]);
        p.circle_filled(c, 28.0, tc);
        p.circle_stroke(c, 28.0, egui::Stroke::new(1.5, theme::ON_SURFACE));
    }

    let ppp = ui.ctx().pixels_per_point().max(0.5);
    let scale = (zoom.max(1) as f32) / ppp;

    if zoom >= 4 {
        let step = scale.max(2.0);
        let grid_col = egui::Color32::from_rgba_unmultiplied(255, 255, 255, 16);
        let mut x = c.x - ((c.x - rect.left()) / step).floor() * step;
        while x < rect.right() {
            p.line_segment(
                [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
                egui::Stroke::new(1.0 / ppp, grid_col),
            );
            x += step;
        }
        let mut y = c.y - ((c.y - rect.top()) / step).floor() * step;
        while y < rect.bottom() {
            p.line_segment(
                [egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)],
                egui::Stroke::new(1.0 / ppp, grid_col),
            );
            y += step;
        }
    }

    let geom = build_crosshair_geometry(ch, c.x, c.y, scale);

    if let Some(circle) = geom.circle {
        let c32 = rgba_to_c32(circle.color);
        if circle.outline_opacity > 0.001 {
            let out_c = egui::Color32::from_rgba_unmultiplied(
                0,
                0,
                0,
                (circle.outline_opacity * circle.color[3].clamp(0.0, 1.0) * 255.0) as u8,
            );
            p.circle_stroke(
                egui::pos2(circle.cx, circle.cy),
                circle.radius,
                egui::Stroke::new(
                    circle.half_thick * 2.0 + circle.outline_thickness * 2.0,
                    out_c,
                ),
            );
        }
        p.circle_stroke(
            egui::pos2(circle.cx, circle.cy),
            circle.radius,
            egui::Stroke::new(circle.half_thick * 2.0, c32),
        );
    }

    for q in geom.quads {
        let r = egui::Rect::from_center_size(
            egui::pos2(q.cx, q.cy),
            egui::vec2(q.half_w * 2.0, q.half_h * 2.0),
        );
        p.rect_filled(r, 0.0, rgba_to_c32(q.color));
    }

    if let Some(dot) = geom.dot {
        let center = egui::pos2(dot.cx, dot.cy);
        if dot.outline_opacity > 0.001 {
            let out_c = egui::Color32::from_rgba_unmultiplied(
                0,
                0,
                0,
                (dot.outline_opacity * dot.color[3].clamp(0.0, 1.0) * 255.0) as u8,
            );
            p.circle_filled(center, dot.radius + dot.outline_thickness, out_c);
        }
        p.circle_filled(center, dot.radius, rgba_to_c32(dot.color));
    }

    p.rect_stroke(
        rect,
        10.0,
        egui::Stroke::new(1.0, theme::OUTLINE_VARIANT),
        egui::StrokeKind::Inside,
    );
}
