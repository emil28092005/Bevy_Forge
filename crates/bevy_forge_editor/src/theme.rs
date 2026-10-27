//! Bevy Forge's visual identity: a calm, dark, slightly blue editor theme.

use egui::{Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle, Visuals};

pub const BG: Color32 = Color32::from_rgb(0x13, 0x15, 0x1c);
pub const PANEL: Color32 = Color32::from_rgb(0x1a, 0x1d, 0x27);
pub const PANEL_ALT: Color32 = Color32::from_rgb(0x20, 0x24, 0x30);
pub const ELEVATED: Color32 = Color32::from_rgb(0x27, 0x2c, 0x3a);
pub const BORDER: Color32 = Color32::from_rgb(0x33, 0x39, 0x49);
pub const TEXT: Color32 = Color32::from_rgb(0xe8, 0xea, 0xf2);
pub const MUTED: Color32 = Color32::from_rgb(0x94, 0x9c, 0xb2);
pub const FAINT: Color32 = Color32::from_rgb(0x7f, 0x87, 0x9b);
pub const ACCENT: Color32 = Color32::from_rgb(0x7c, 0x9c, 0xff);
pub const ACCENT_DIM: Color32 = Color32::from_rgb(0x42, 0x54, 0x8c);
pub const SELECTION: Color32 = Color32::from_rgb(0xff, 0xd1, 0x66);
pub const ERROR: Color32 = Color32::from_rgb(0xff, 0x6b, 0x6b);
pub const WARNING: Color32 = Color32::from_rgb(0xff, 0xc8, 0x57);
pub const SUCCESS: Color32 = Color32::from_rgb(0x6e, 0xe7, 0xa0);
pub const X_AXIS: Color32 = Color32::from_rgb(0xff, 0x6b, 0x7a);
pub const Y_AXIS: Color32 = Color32::from_rgb(0x7e, 0xe7, 0x87);
pub const Z_AXIS: Color32 = Color32::from_rgb(0x6c, 0xa8, 0xff);
pub const GRID_MINOR: Color32 = Color32::from_rgb(0x22, 0x26, 0x31);
pub const GRID_MAJOR: Color32 = Color32::from_rgb(0x2d, 0x33, 0x42);

pub fn apply(ctx: &egui::Context) {
    // Force the dark theme even when the OS prefers light; `set_visuals` only
    // affects the currently active theme.
    ctx.set_theme(egui::ThemePreference::Dark);
    let mut visuals = Visuals::dark();
    visuals.panel_fill = PANEL;
    visuals.window_fill = PANEL;
    visuals.extreme_bg_color = BG;
    visuals.faint_bg_color = PANEL_ALT;
    visuals.code_bg_color = BG;
    visuals.override_text_color = Some(TEXT);
    visuals.selection.bg_fill = ACCENT_DIM;
    visuals.selection.stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.window_stroke = Stroke::new(1.0_f32, BORDER);
    visuals.widgets.noninteractive.bg_fill = PANEL;
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    visuals.widgets.inactive.bg_fill = PANEL_ALT;
    visuals.widgets.inactive.weak_bg_fill = PANEL_ALT;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    visuals.widgets.inactive.corner_radius = CornerRadius::same(5);
    visuals.widgets.hovered.bg_fill = ELEVATED;
    visuals.widgets.hovered.weak_bg_fill = ELEVATED;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT_DIM);
    visuals.widgets.hovered.corner_radius = CornerRadius::same(5);
    visuals.widgets.active.bg_fill = ACCENT_DIM;
    visuals.widgets.active.weak_bg_fill = ACCENT_DIM;
    visuals.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    visuals.widgets.active.corner_radius = CornerRadius::same(5);
    visuals.widgets.open.bg_fill = ELEVATED;
    visuals.window_corner_radius = CornerRadius::same(8);
    visuals.menu_corner_radius = CornerRadius::same(6);
    ctx.set_visuals(visuals);

    let mut style = (*ctx.style()).clone();
    style.spacing.item_spacing = egui::vec2(8.0, 6.0);
    style.spacing.button_padding = egui::vec2(8.0, 4.0);
    style.spacing.indent = 16.0;
    style.spacing.interact_size.y = 24.0;
    style.spacing.scroll.bar_width = 8.0;
    style.text_styles.insert(
        TextStyle::Heading,
        FontId::new(19.0, FontFamily::Proportional),
    );
    style
        .text_styles
        .insert(TextStyle::Body, FontId::new(13.5, FontFamily::Proportional));
    style.text_styles.insert(
        TextStyle::Button,
        FontId::new(13.0, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Small,
        FontId::new(11.5, FontFamily::Proportional),
    );
    style.text_styles.insert(
        TextStyle::Monospace,
        FontId::new(12.5, FontFamily::Monospace),
    );
    ctx.set_style(style);
}

pub fn card_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(PANEL_ALT)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(CornerRadius::same(7))
        .inner_margin(egui::Margin::symmetric(10, 8))
}

pub fn inset_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(BG)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(egui::Margin::symmetric(8, 6))
}

pub fn subtle_button(text: impl Into<egui::WidgetText>) -> egui::Button<'static> {
    egui::Button::new(text).frame(false)
}

/// Muted secondary text used for hints and counts.
pub fn hint(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text).color(MUTED).size(11.5)
}

pub fn accent_text(text: impl Into<String>) -> egui::RichText {
    egui::RichText::new(text).color(ACCENT)
}
