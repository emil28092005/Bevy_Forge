//! Small reusable widgets shared by the inspector, hierarchy and viewports.

use bevy_forge_core::{Color, Vec2 as FVec2, Vec3 as FVec3};
use egui::{Response, RichText, Ui};

use crate::theme;

pub fn color32(color: Color) -> egui::Color32 {
    egui::Color32::from_rgba_unmultiplied(
        (color.r.clamp(0.0, 1.0) * 255.0).round() as u8,
        (color.g.clamp(0.0, 1.0) * 255.0).round() as u8,
        (color.b.clamp(0.0, 1.0) * 255.0).round() as u8,
        (color.a.clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}

pub fn color_from_egui(color: egui::Color32) -> Color {
    Color::from_rgba8(color.r(), color.g(), color.b(), color.a())
}

pub fn section_label(ui: &mut Ui, text: impl Into<String>) {
    ui.add_space(2.0);
    ui.label(
        RichText::new(text.into().to_uppercase())
            .color(theme::MUTED)
            .size(10.5)
            .strong(),
    );
}

pub fn field_label(ui: &mut Ui, text: &str) -> Response {
    ui.label(RichText::new(text).color(theme::MUTED).size(12.0))
}

pub fn help_marker(ui: &mut Ui, text: &str) {
    ui.label(RichText::new("?").color(theme::FAINT).size(11.0))
        .on_hover_text(text);
}

pub fn vec2_editor(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash,
    value: &mut FVec2,
    speed: f32,
) -> bool {
    ui.push_id(id_salt, |ui| {
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.label(RichText::new("X").color(theme::X_AXIS).size(11.0));
            changed |= ui
                .add(
                    egui::DragValue::new(&mut value.x)
                        .speed(speed)
                        .fixed_decimals(3),
                )
                .changed();
            ui.label(RichText::new("Y").color(theme::Y_AXIS).size(11.0));
            changed |= ui
                .add(
                    egui::DragValue::new(&mut value.y)
                        .speed(speed)
                        .fixed_decimals(3),
                )
                .changed();
        });
        changed
    })
    .inner
}

pub fn vec3_editor(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash,
    value: &mut FVec3,
    speed: f32,
) -> bool {
    ui.push_id(id_salt, |ui| {
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.label(RichText::new("X").color(theme::X_AXIS).size(11.0));
            changed |= ui
                .add(
                    egui::DragValue::new(&mut value.x)
                        .speed(speed)
                        .fixed_decimals(3),
                )
                .changed();
            ui.label(RichText::new("Y").color(theme::Y_AXIS).size(11.0));
            changed |= ui
                .add(
                    egui::DragValue::new(&mut value.y)
                        .speed(speed)
                        .fixed_decimals(3),
                )
                .changed();
            ui.label(RichText::new("Z").color(theme::Z_AXIS).size(11.0));
            changed |= ui
                .add(
                    egui::DragValue::new(&mut value.z)
                        .speed(speed)
                        .fixed_decimals(3),
                )
                .changed();
        });
        changed
    })
    .inner
}

pub fn color_editor(ui: &mut Ui, id_salt: impl std::hash::Hash, value: &mut Color) -> bool {
    ui.push_id(id_salt, |ui| {
        let mut changed = false;
        ui.horizontal(|ui| {
            let mut color = color32(*value);
            if ui.color_edit_button_srgba(&mut color).changed() {
                *value = color_from_egui(color);
                changed = true;
            }
            let mut hex = value.to_hex();
            let response = ui.add(
                egui::TextEdit::singleline(&mut hex)
                    .desired_width(78.0)
                    .font(egui::TextStyle::Monospace),
            );
            if response.changed() {
                if let Some(parsed) = Color::from_hex(&hex) {
                    *value = Color::srgba(parsed.r, parsed.g, parsed.b, value.a);
                    changed = true;
                }
            }
            if value.a < 1.0 {
                changed |= ui
                    .add(
                        egui::DragValue::new(&mut value.a)
                            .speed(0.01)
                            .range(0.0..=1.0)
                            .fixed_decimals(2),
                    )
                    .changed();
            }
        });
        changed
    })
    .inner
}

/// Asset combo box. Returns true when the selection changed. `current` is
/// `None` for "no asset"; the first entry clears the selection.
pub fn asset_picker(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash,
    current: &mut Option<String>,
    assets: &[String],
    placeholder: &str,
) -> bool {
    ui.push_id(id_salt, |ui| {
        let mut changed = false;
        egui::ComboBox::from_id_salt(ui.id())
            .selected_text(current.as_deref().unwrap_or(placeholder).to_string())
            .width(ui.available_width().min(260.0))
            .show_ui(ui, |ui| {
                if ui
                    .selectable_label(current.is_none(), format!("— {placeholder}"))
                    .clicked()
                {
                    *current = None;
                    changed = true;
                }
                for asset in assets {
                    let selected = current.as_deref() == Some(asset.as_str());
                    if ui.selectable_label(selected, asset).clicked() {
                        *current = Some(asset.clone());
                        changed = true;
                    }
                }
                if assets.is_empty() {
                    ui.label(theme::hint("No matching assets in this project"));
                }
            });
        changed
    })
    .inner
}

pub fn search_field(ui: &mut Ui, hint: &str, text: &mut String) -> Response {
    let response = ui.add(
        egui::TextEdit::singleline(text)
            .hint_text(hint)
            .desired_width(ui.available_width())
            .margin(egui::Margin::symmetric(6, 4)),
    );
    if !text.is_empty() && response.has_focus() {
        // Keep the field responsive; Escape clears via the global shortcut handler.
    }
    response
}

pub fn icon_button(ui: &mut Ui, icon: &str, tooltip: &str) -> Response {
    ui.add(egui::Button::new(RichText::new(icon).size(14.0)).frame(false))
        .on_hover_text(tooltip)
}

pub fn toolbar_toggle(ui: &mut Ui, selected: bool, label: &str, tooltip: &str) -> Response {
    ui.selectable_label(selected, label).on_hover_text(tooltip)
}

pub fn primary_button(text: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text).strong())
        .fill(theme::ACCENT_DIM)
        .stroke(egui::Stroke::new(1.0_f32, theme::ACCENT))
}

pub fn danger_button(text: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text).color(theme::ERROR))
        .fill(theme::PANEL_ALT)
        .stroke(egui::Stroke::new(1.0_f32, theme::ERROR))
}

pub fn kbd(ui: &mut Ui, keys: &str) {
    ui.label(
        RichText::new(keys)
            .color(theme::MUTED)
            .monospace()
            .size(11.0)
            .background_color(theme::BG),
    );
}

pub fn empty_state(ui: &mut Ui, title: &str, hint: &str) {
    ui.vertical_centered(|ui| {
        ui.add_space(18.0);
        ui.label(RichText::new(title).color(theme::MUTED).size(13.0));
        ui.add_space(3.0);
        ui.label(RichText::new(hint).color(theme::FAINT).size(11.5));
        ui.add_space(18.0);
    });
}
