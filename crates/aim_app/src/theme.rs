use aim_core::scenario::ScenarioCategory;
use egui::{Color32, CornerRadius, FontFamily, RichText, Stroke};

pub const PRIMARY: Color32 = Color32::from_rgb(0xF5, 0xB9, 0x42);
pub const ON_PRIMARY: Color32 = Color32::from_rgb(0x1A, 0x12, 0x00);
pub const PRIMARY_CONTAINER: Color32 = Color32::from_rgb(0xC8, 0x92, 0x2B);
pub const SECONDARY: Color32 = Color32::from_rgb(0xA3, 0xA8, 0xB0);
pub const TERTIARY: Color32 = Color32::from_rgb(0xA3, 0xA8, 0xB0);
pub const SUCCESS: Color32 = Color32::from_rgb(0x4A, 0xDE, 0x80);
pub const ERROR: Color32 = Color32::from_rgb(0xF8, 0x71, 0x71);

pub const SURFACE: Color32 = Color32::from_rgb(0x0E, 0x0F, 0x11);
pub const SURFACE_DIM: Color32 = Color32::from_rgb(0x0A, 0x0B, 0x0C);
pub const SURFACE_CONTAINER_LOWEST: Color32 = Color32::from_rgb(0x16, 0x18, 0x1B);
pub const SURFACE_CONTAINER_LOW: Color32 = Color32::from_rgb(0x16, 0x18, 0x1B);
pub const SURFACE_CONTAINER: Color32 = Color32::from_rgb(0x1F, 0x22, 0x26);
pub const SURFACE_CONTAINER_HIGH: Color32 = Color32::from_rgb(0x1F, 0x22, 0x26);
pub const SURFACE_VARIANT: Color32 = Color32::from_rgb(0x1F, 0x22, 0x26);

pub const ON_SURFACE: Color32 = Color32::from_rgb(0xEC, 0xED, 0xEF);
pub const ON_SURFACE_VARIANT: Color32 = Color32::from_rgb(0xA3, 0xA8, 0xB0);
pub const OUTLINE: Color32 = Color32::from_rgb(0x6B, 0x71, 0x7A);
pub const OUTLINE_VARIANT: Color32 = Color32::from_rgb(0x2A, 0x2E, 0x33);

pub const SP_XS: f32 = 4.0;
pub const SP_S: f32 = 8.0;
pub const SP_M: f32 = 12.0;
pub const SP_L: f32 = 16.0;
pub const SP_XL: f32 = 24.0;

pub fn display_lg(text: impl Into<String>) -> RichText {
    RichText::new(text)
        .family(FontFamily::Proportional)
        .size(28.0)
        .strong()
        .color(ON_SURFACE)
}

pub fn headline_lg(text: impl Into<String>) -> RichText {
    RichText::new(text)
        .family(FontFamily::Proportional)
        .size(28.0)
        .strong()
        .color(ON_SURFACE)
}

pub fn headline_md(text: impl Into<String>) -> RichText {
    RichText::new(text)
        .family(FontFamily::Proportional)
        .size(18.0)
        .strong()
        .color(ON_SURFACE)
}

pub fn headline_sm(text: impl Into<String>) -> RichText {
    RichText::new(text)
        .family(FontFamily::Proportional)
        .size(18.0)
        .strong()
        .color(ON_SURFACE)
}

pub fn body_md(text: impl Into<String>) -> RichText {
    RichText::new(text)
        .family(FontFamily::Proportional)
        .size(14.0)
        .color(ON_SURFACE)
}

pub fn body_sm(text: impl Into<String>) -> RichText {
    RichText::new(text)
        .family(FontFamily::Proportional)
        .size(14.0)
        .color(ON_SURFACE_VARIANT)
}

pub fn label_md(text: impl Into<String>) -> RichText {
    RichText::new(text)
        .family(FontFamily::Proportional)
        .size(14.0)
        .strong()
        .color(ON_SURFACE)
}

pub fn label_sm(text: impl Into<String>) -> RichText {
    RichText::new(text)
        .family(FontFamily::Proportional)
        .size(12.0)
        .strong()
        .color(ON_SURFACE_VARIANT)
}

pub fn mono_lg(text: impl Into<String>) -> RichText {
    RichText::new(text)
        .family(FontFamily::Monospace)
        .size(24.0)
        .strong()
        .color(ON_SURFACE)
}

pub fn mono_md(text: impl Into<String>) -> RichText {
    RichText::new(text)
        .family(FontFamily::Monospace)
        .size(16.0)
        .color(ON_SURFACE)
}

pub fn mono_sm(text: impl Into<String>) -> RichText {
    RichText::new(text)
        .family(FontFamily::Monospace)
        .size(14.0)
        .color(ON_SURFACE)
}

pub fn apply_calibre_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert(
        "inter_regular".to_owned(),
        egui::FontData::from_static(include_bytes!("../assets/fonts/Inter-Regular.ttf")).into(),
    );
    fonts.font_data.insert(
        "inter_semibold".to_owned(),
        egui::FontData::from_static(include_bytes!("../assets/fonts/Inter-SemiBold.ttf")).into(),
    );
    fonts.font_data.insert(
        "jetbrains_mono".to_owned(),
        egui::FontData::from_static(include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf"))
            .into(),
    );
    if let Some(prop) = fonts.families.get_mut(&FontFamily::Proportional) {
        prop.insert(0, "inter_regular".to_owned());
    }
    if let Some(mono) = fonts.families.get_mut(&FontFamily::Monospace) {
        mono.insert(0, "jetbrains_mono".to_owned());
    }
    ctx.set_fonts(fonts);
}

pub fn apply_calibre_visuals(ctx: &egui::Context) {
    if ctx.style_of(egui::Theme::Dark).visuals.panel_fill == SURFACE {
        return;
    }
    apply_calibre_fonts(ctx);
    ctx.set_theme(egui::Theme::Dark);
    ctx.style_mut_of(egui::Theme::Dark, |style| {
        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = SURFACE;
        visuals.window_fill = SURFACE_CONTAINER_LOWEST;
        visuals.extreme_bg_color = SURFACE_DIM;
        visuals.faint_bg_color = SURFACE_CONTAINER_LOW;
        visuals.code_bg_color = SURFACE_CONTAINER_LOW;
        visuals.window_stroke = Stroke::new(1.0, OUTLINE_VARIANT);
        visuals.window_corner_radius = CornerRadius::same(10);
        visuals.override_text_color = Some(ON_SURFACE);
        visuals.selection.bg_fill = PRIMARY;
        visuals.selection.stroke = Stroke::new(1.0, ON_PRIMARY);

        visuals.widgets.noninteractive.bg_fill = SURFACE_CONTAINER_LOWEST;
        visuals.widgets.noninteractive.weak_bg_fill = SURFACE_CONTAINER_LOW;
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, OUTLINE_VARIANT);
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, ON_SURFACE);
        visuals.widgets.noninteractive.corner_radius = CornerRadius::same(10);

        visuals.widgets.inactive.bg_fill = SURFACE_CONTAINER_LOW;
        visuals.widgets.inactive.weak_bg_fill = SURFACE_CONTAINER_LOW;
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, OUTLINE_VARIANT);
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, ON_SURFACE);
        visuals.widgets.inactive.corner_radius = CornerRadius::same(10);

        visuals.widgets.hovered.bg_fill = SURFACE_CONTAINER_HIGH;
        visuals.widgets.hovered.weak_bg_fill = SURFACE_CONTAINER;
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, OUTLINE);
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, ON_SURFACE);
        visuals.widgets.hovered.corner_radius = CornerRadius::same(10);

        visuals.widgets.active.bg_fill = SURFACE_VARIANT;
        visuals.widgets.active.weak_bg_fill = SURFACE_CONTAINER_HIGH;
        visuals.widgets.active.bg_stroke = Stroke::new(1.0, PRIMARY);
        visuals.widgets.active.fg_stroke = Stroke::new(1.0, PRIMARY);
        visuals.widgets.active.corner_radius = CornerRadius::same(10);

        style.visuals = visuals;
        style.spacing.item_spacing = egui::vec2(SP_S, SP_S);
        style.spacing.button_padding = egui::vec2(SP_M, 6.0);
        style.text_styles.insert(
            egui::TextStyle::Small,
            egui::FontId::new(12.0, FontFamily::Proportional),
        );
        style.text_styles.insert(
            egui::TextStyle::Body,
            egui::FontId::new(14.0, FontFamily::Proportional),
        );
        style.text_styles.insert(
            egui::TextStyle::Button,
            egui::FontId::new(14.0, FontFamily::Proportional),
        );
        style.text_styles.insert(
            egui::TextStyle::Heading,
            egui::FontId::new(20.0, FontFamily::Proportional),
        );
        style.text_styles.insert(
            egui::TextStyle::Monospace,
            egui::FontId::new(14.0, FontFamily::Monospace),
        );
    });
}

pub fn calibre_card<R>(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .fill(SURFACE_CONTAINER_LOWEST)
        .stroke(Stroke::new(1.0, OUTLINE_VARIANT))
        .corner_radius(10.0)
        .inner_margin(SP_L)
        .show(ui, add_contents)
        .inner
}

pub fn primary_pill_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(
            RichText::new(label)
                .family(FontFamily::Proportional)
                .size(14.0)
                .strong()
                .color(ON_PRIMARY),
        )
        .fill(PRIMARY)
        .stroke(Stroke::NONE)
        .corner_radius(10.0)
        .min_size(egui::vec2(0.0, 32.0)),
    )
}

pub fn secondary_pill_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(
            RichText::new(label)
                .family(FontFamily::Proportional)
                .size(14.0)
                .strong()
                .color(ON_SURFACE),
        )
        .fill(SURFACE_CONTAINER_LOW)
        .stroke(Stroke::new(1.0, OUTLINE_VARIANT))
        .corner_radius(10.0)
        .min_size(egui::vec2(0.0, 32.0)),
    )
}

pub fn slider_row(
    ui: &mut egui::Ui,
    label: &str,
    value: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    step: f64,
    suffix: &str,
    default: f32,
) -> bool {
    let mut changed = false;
    let total_w = ui.available_width().max(220.0);
    let label_w = (total_w * 0.30).clamp(84.0, 128.0);
    let drag_w = 56.0_f32;
    let reset_w = 24.0_f32;
    let slider_w = (total_w - label_w - drag_w - reset_w - SP_S * 3.0).max(60.0);

    ui.horizontal(|ui| {
        ui.add_sized(
            [label_w, 24.0],
            egui::Label::new(body_sm(label).color(ON_SURFACE)).truncate(),
        );
        ui.scope(|ui| {
            ui.spacing_mut().slider_width = slider_w;
            if ui
                .add(
                    egui::Slider::new(value, range.clone())
                        .show_value(false)
                        .step_by(step),
                )
                .changed()
            {
                changed = true;
            }
        });
        let decimals = if step >= 1.0 { 0 } else { 2 };
        if ui
            .add_sized(
                [drag_w, 24.0],
                egui::DragValue::new(value)
                    .range(range)
                    .speed(step * 0.5)
                    .fixed_decimals(decimals)
                    .suffix(suffix),
            )
            .changed()
        {
            changed = true;
        }
        let is_default = (*value - default).abs() < 1e-4;
        if ui
            .add_enabled(
                !is_default,
                egui::Button::new(label_sm("↺"))
                    .min_size(egui::vec2(reset_w, 24.0))
                    .frame(false),
            )
            .on_hover_text("Reset to default")
            .clicked()
        {
            *value = default;
            changed = true;
        }
    });
    if changed && step >= 1.0 {
        *value = value.round();
    }
    changed
}

pub fn category_color(category: ScenarioCategory) -> Color32 {
    match category {
        ScenarioCategory::Flick => Color32::from_rgb(0xF8, 0x71, 0x71),
        ScenarioCategory::Track => Color32::from_rgb(0x60, 0xA5, 0xFA),
        ScenarioCategory::Switch => Color32::from_rgb(0xC0, 0x84, 0xFC),
    }
}

pub fn category_badge(ui: &mut egui::Ui, category: ScenarioCategory) {
    let color = category_color(category);
    let label = match category {
        ScenarioCategory::Flick => "FLICKING",
        ScenarioCategory::Track => "TRACKING",
        ScenarioCategory::Switch => "SWITCHING",
    };
    egui::Frame::new()
        .fill(SURFACE_CONTAINER_LOW)
        .stroke(Stroke::new(1.0, OUTLINE_VARIANT))
        .corner_radius(10.0)
        .inner_margin(egui::Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.label(
                RichText::new(label)
                    .family(FontFamily::Proportional)
                    .size(12.0)
                    .strong()
                    .color(color),
            );
        });
}
