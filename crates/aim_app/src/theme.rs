use aim_core::scenario::ScenarioCategory;
use egui::{Color32, CornerRadius, FontFamily, RichText, Stroke};

pub const PRIMARY: Color32 = Color32::from_rgb(0xFF, 0xB6, 0x8E);
pub const ON_PRIMARY: Color32 = Color32::from_rgb(0x53, 0x22, 0x00);
pub const PRIMARY_CONTAINER: Color32 = Color32::from_rgb(0xDF, 0x73, 0x2D);
pub const SECONDARY: Color32 = Color32::from_rgb(0xB7, 0xC4, 0xFF);
pub const ON_SECONDARY: Color32 = Color32::from_rgb(0x00, 0x26, 0x82);
pub const TERTIARY: Color32 = Color32::from_rgb(0x9F, 0xCA, 0xFF);
#[allow(dead_code)]
pub const ON_TERTIARY: Color32 = Color32::from_rgb(0x00, 0x32, 0x59);
pub const SUCCESS: Color32 = Color32::from_rgb(0x4A, 0xDE, 0x80);
pub const ERROR: Color32 = Color32::from_rgb(0xFF, 0xB4, 0xAB);

pub const SURFACE: Color32 = Color32::from_rgb(0x13, 0x14, 0x12);
pub const SURFACE_DIM: Color32 = Color32::from_rgb(0x0E, 0x0E, 0x0D);
pub const INVERSE_SURFACE: Color32 = Color32::from_rgb(0x0E, 0x0F, 0x0D);
pub const SURFACE_CONTAINER_LOWEST: Color32 = Color32::from_rgb(0x1A, 0x1B, 0x19);
pub const SURFACE_CONTAINER_LOW: Color32 = Color32::from_rgb(0x21, 0x22, 0x20);
pub const SURFACE_CONTAINER: Color32 = Color32::from_rgb(0x26, 0x27, 0x25);
pub const SURFACE_CONTAINER_HIGH: Color32 = Color32::from_rgb(0x2E, 0x2F, 0x2D);
pub const SURFACE_VARIANT: Color32 = Color32::from_rgb(0x3E, 0x2D, 0x23);

pub const ON_SURFACE: Color32 = Color32::from_rgb(0xE4, 0xE2, 0xDF);
pub const ON_SURFACE_VARIANT: Color32 = Color32::from_rgb(0xDD, 0xC1, 0xB3);
pub const OUTLINE: Color32 = Color32::from_rgb(0xA4, 0x8C, 0x7F);
pub const OUTLINE_VARIANT: Color32 = Color32::from_rgb(0x3D, 0x39, 0x35);

pub fn display_lg(text: impl Into<String>) -> RichText {
    RichText::new(text)
        .family(FontFamily::Proportional)
        .size(38.0)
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
        .size(22.0)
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
        .size(12.0)
        .color(ON_SURFACE_VARIANT)
}

pub fn label_md(text: impl Into<String>) -> RichText {
    RichText::new(text)
        .family(FontFamily::Proportional)
        .size(12.0)
        .strong()
        .color(ON_SURFACE)
}

pub fn label_sm(text: impl Into<String>) -> RichText {
    RichText::new(text)
        .family(FontFamily::Monospace)
        .size(11.0)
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
        .size(14.0)
        .color(ON_SURFACE)
}

pub fn apply_calibre_visuals(ctx: &egui::Context) {
    if ctx.style_of(egui::Theme::Dark).visuals.panel_fill == SURFACE {
        return;
    }
    ctx.set_theme(egui::Theme::Dark);
    ctx.style_mut_of(egui::Theme::Dark, |style| {
        let mut visuals = egui::Visuals::dark();
        visuals.panel_fill = SURFACE;
        visuals.window_fill = SURFACE_CONTAINER_LOWEST;
        visuals.extreme_bg_color = INVERSE_SURFACE;
        visuals.faint_bg_color = SURFACE_CONTAINER_LOW;
        visuals.code_bg_color = SURFACE_CONTAINER_LOW;
        visuals.window_stroke = Stroke::new(1.0, OUTLINE_VARIANT);
        visuals.window_corner_radius = CornerRadius::same(12);
        visuals.override_text_color = Some(ON_SURFACE);
        visuals.selection.bg_fill = PRIMARY;
        visuals.selection.stroke = Stroke::new(1.0, ON_PRIMARY);

        visuals.widgets.noninteractive.bg_fill = SURFACE_CONTAINER_LOWEST;
        visuals.widgets.noninteractive.weak_bg_fill = SURFACE_CONTAINER_LOW;
        visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0, OUTLINE_VARIANT);
        visuals.widgets.noninteractive.fg_stroke = Stroke::new(1.0, ON_SURFACE);
        visuals.widgets.noninteractive.corner_radius = CornerRadius::same(8);

        visuals.widgets.inactive.bg_fill = SURFACE_CONTAINER_LOW;
        visuals.widgets.inactive.weak_bg_fill = SURFACE_CONTAINER_LOW;
        visuals.widgets.inactive.bg_stroke = Stroke::new(1.0, OUTLINE_VARIANT);
        visuals.widgets.inactive.fg_stroke = Stroke::new(1.0, ON_SURFACE);
        visuals.widgets.inactive.corner_radius = CornerRadius::same(8);

        visuals.widgets.hovered.bg_fill = SURFACE_CONTAINER_HIGH;
        visuals.widgets.hovered.weak_bg_fill = SURFACE_CONTAINER;
        visuals.widgets.hovered.bg_stroke = Stroke::new(1.0, OUTLINE);
        visuals.widgets.hovered.fg_stroke = Stroke::new(1.0, ON_SURFACE);
        visuals.widgets.hovered.corner_radius = CornerRadius::same(8);

        visuals.widgets.active.bg_fill = SURFACE_VARIANT;
        visuals.widgets.active.weak_bg_fill = SURFACE_CONTAINER_HIGH;
        visuals.widgets.active.bg_stroke = Stroke::new(1.0, PRIMARY);
        visuals.widgets.active.fg_stroke = Stroke::new(1.0, PRIMARY);
        visuals.widgets.active.corner_radius = CornerRadius::same(8);

        style.visuals = visuals;
        style.spacing.item_spacing = egui::vec2(10.0, 8.0);
        style.spacing.button_padding = egui::vec2(12.0, 6.0);
    });
}

pub fn calibre_card<R>(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::new()
        .fill(SURFACE_CONTAINER_LOWEST)
        .stroke(Stroke::new(1.0, OUTLINE_VARIANT))
        .corner_radius(12.0)
        .inner_margin(20.0)
        .show(ui, add_contents)
        .inner
}

pub fn primary_pill_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(
            RichText::new(label)
                .family(FontFamily::Proportional)
                .size(13.0)
                .strong()
                .color(ON_PRIMARY),
        )
        .fill(PRIMARY)
        .stroke(Stroke::NONE)
        .corner_radius(20.0)
        .min_size(egui::vec2(0.0, 32.0)),
    )
}

pub fn secondary_pill_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add(
        egui::Button::new(
            RichText::new(label)
                .family(FontFamily::Proportional)
                .size(13.0)
                .strong()
                .color(ON_SURFACE),
        )
        .fill(SURFACE_CONTAINER_LOW)
        .stroke(Stroke::new(1.0, OUTLINE_VARIANT))
        .corner_radius(20.0)
        .min_size(egui::vec2(0.0, 32.0)),
    )
}

pub fn category_color(category: ScenarioCategory) -> Color32 {
    match category {
        ScenarioCategory::Flick => PRIMARY,
        ScenarioCategory::Track => SECONDARY,
        ScenarioCategory::Switch => TERTIARY,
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
        .corner_radius(12.0)
        .inner_margin(egui::Margin::symmetric(8, 2))
        .show(ui, |ui| {
            ui.label(
                RichText::new(label)
                    .family(FontFamily::Monospace)
                    .size(10.5)
                    .strong()
                    .color(color),
            );
        });
}
