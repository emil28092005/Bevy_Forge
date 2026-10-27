//! Bottom status bar: scene counts, selection, validation, view/save state and
//! the cursor position.
//!
//! Everything is 11 px muted text on a 25 px strip; long paths are elided in the
//! middle and shown in full in a tooltip. The panel itself never mutates state.

use bevy_forge_core::{validate_scene, SceneDoc, SceneStats, Severity, ValidationReport, Vec2};

use crate::state::{EditorContext, Selection};
use crate::theme;

/// Height of the status strip in pixels.
pub const STATUS_BAR_HEIGHT: f32 = 25.0;

pub fn show(ctx: &egui::Context, cx: &EditorContext<'_>) {
    egui::TopBottomPanel::bottom("status_bar")
        .exact_height(STATUS_BAR_HEIGHT)
        .frame(
            egui::Frame::new()
                .fill(theme::BG)
                .inner_margin(egui::Margin::symmetric(10, 0)),
        )
        .show(ctx, |ui| {
            // `validate_scene` is O(entities) and runs once per frame. Editor
            // scenes are small (well under 1k entities) and this keeps the badge
            // honest without any cache invalidation bugs; memoize only if a
            // profile ever shows it matters.
            let doc = cx.session.doc();
            let report = validate_scene(doc, Some(cx.assets));
            let stats = doc.stats();

            ui.horizontal_centered(|ui| {
                ui.label(
                    egui::RichText::new(counts_label(&stats))
                        .color(theme::MUTED)
                        .size(11.0),
                )
                .on_hover_text(stats_tooltip(&stats));

                ui.separator();

                let selection_color = if cx.ui.selection.is_empty() {
                    theme::FAINT
                } else {
                    theme::SELECTION
                };
                let selection = ui.label(
                    egui::RichText::new(selection_label(doc, &cx.ui.selection))
                        .color(selection_color)
                        .size(11.0),
                );
                if let Some(tooltip) = selection_tooltip(doc, &cx.ui.selection) {
                    selection.on_hover_text(tooltip);
                }

                ui.separator();

                let (validation, color) = validation_summary(&report);
                ui.label(egui::RichText::new(validation).color(color).size(11.0))
                    .on_hover_text(validation_tooltip(doc, &report));

                // The right cluster is laid out from the right edge inwards; the
                // status message is added last and therefore starts the cluster.
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    save_state(ui, cx);
                    ui.separator();
                    cursor_state(ui, cx.ui.cursor_world);
                    ui.separator();
                    snap_state(ui, cx.ui.snap_to_grid);
                    ui.separator();
                    grid_state(ui, cx.ui.show_grid, cx.ui.grid_size);
                    ui.separator();
                    ui.label(
                        egui::RichText::new(format!("{} view", cx.ui.view_mode.label()))
                            .color(theme::MUTED)
                            .size(11.0),
                    )
                    .on_hover_text("Viewport mode — press 2 or 3 to switch");
                    ui.separator();
                    project_state(ui, cx);
                    ui.separator();

                    let status = status_message(&cx.ui.status);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(shorten(&status, 80))
                                .color(theme::FAINT)
                                .size(11.0),
                        )
                        .truncate(),
                    )
                    .on_hover_text(&status);
                });
            });
        });
}

// ---------------------------------------------------------------------------
// Pure formatting helpers (unit-tested below)
// ---------------------------------------------------------------------------

fn plural(count: usize, singular: &str, plural: &str) -> String {
    if count == 1 {
        format!("{count} {singular}")
    } else {
        format!("{count} {plural}")
    }
}

fn counts_label(stats: &SceneStats) -> String {
    format!(
        "{} · {} · {} · {} · {}",
        plural(stats.entities, "entity", "entities"),
        plural(stats.roots, "root", "roots"),
        plural(stats.sprites, "sprite", "sprites"),
        plural(stats.meshes, "mesh", "meshes"),
        plural(stats.lights, "light", "lights"),
    )
}

fn stats_tooltip(stats: &SceneStats) -> String {
    format!(
        "Scene contents\n{} entities · {} roots\n{} sprites · {} meshes · {} lights\n{} cameras · {} custom components",
        stats.entities,
        stats.roots,
        stats.sprites,
        stats.meshes,
        stats.lights,
        stats.cameras,
        stats.custom_components,
    )
}

fn selection_label(doc: &SceneDoc, selection: &Selection) -> String {
    match selection.len() {
        0 => "No selection".to_owned(),
        1 => match selection.ids().next().and_then(|id| doc.entity(id)) {
            // Keep the strip short even for very long entity names; the tooltip
            // below always shows the full name.
            Some(node) => format!("Selected {}", shorten(&node.name, 28)),
            None => "1 selected".to_owned(),
        },
        count => match selection
            .primary_or_single()
            .and_then(|id| doc.entity(id))
            .map(|node| node.name.as_str())
        {
            Some(primary) => format!("{count} selected · {}", shorten(primary, 24)),
            None => format!("{count} selected"),
        },
    }
}

fn selection_tooltip(doc: &SceneDoc, selection: &Selection) -> Option<String> {
    if selection.is_empty() {
        return None;
    }
    let names: Vec<&str> = selection
        .ids()
        .filter_map(|id| doc.entity(id))
        .map(|node| node.name.as_str())
        .collect();
    if names.is_empty() {
        return None;
    }
    let mut text = format!("Selection ({} entities):", names.len());
    for name in names.iter().take(8) {
        text.push_str("\n• ");
        text.push_str(name);
    }
    if names.len() > 8 {
        text.push_str(&format!("\n… and {} more", names.len() - 8));
    }
    Some(text)
}

fn validation_summary(report: &ValidationReport) -> (String, egui::Color32) {
    let errors = report.errors();
    let warnings = report.warnings();
    if errors > 0 {
        // Errors dominate the color, but warnings stay visible in the text.
        let label = if warnings > 0 {
            format!(
                "{} · {}",
                plural(errors, "error", "errors"),
                plural(warnings, "warning", "warnings")
            )
        } else {
            plural(errors, "error", "errors")
        };
        (label, theme::ERROR)
    } else if warnings > 0 {
        (plural(warnings, "warning", "warnings"), theme::WARNING)
    } else {
        ("Valid".to_owned(), theme::SUCCESS)
    }
}

fn validation_tooltip(doc: &SceneDoc, report: &ValidationReport) -> String {
    let mut text = format!(
        "Validation\n{} · {} · {}",
        plural(report.errors(), "error", "errors"),
        plural(report.warnings(), "warning", "warnings"),
        plural(report.count(Severity::Info), "info", "info")
    );
    let issues = report.sorted();
    for issue in issues.iter().take(6) {
        text.push('\n');
        if let Some(entity) = issue.entity {
            let name = doc
                .entity(entity)
                .map(|node| node.name.as_str())
                .unwrap_or("missing entity");
            text.push_str(&format!(
                "{}: {name} — {}",
                issue.severity.label(),
                issue.message
            ));
        } else {
            text.push_str(&format!("{}: {}", issue.severity.label(), issue.message));
        }
    }
    if issues.len() > 6 {
        text.push_str(&format!("\n… and {} more", issues.len() - 6));
    }
    text
}

fn cursor_label(cursor: Option<Vec2>) -> String {
    match cursor {
        Some(pos) => format!("x {:.2}  y {:.2}", pos.x, pos.y),
        None => "x —  y —".to_owned(),
    }
}

fn grid_label(show_grid: bool, grid_size: f32) -> String {
    if show_grid {
        format!("Grid {}", trim_float(grid_size))
    } else {
        "Grid off".to_owned()
    }
}

fn snap_label(snap_to_grid: bool) -> String {
    if snap_to_grid {
        "Snap on".to_owned()
    } else {
        "Snap off".to_owned()
    }
}

/// Format a small float without trailing zeros (`1`, `0.5`, `0.25`).
fn trim_float(value: f32) -> String {
    let text = format!("{value:.2}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn status_message(status: &str) -> String {
    if status.trim().is_empty() {
        "Ready".to_owned()
    } else {
        status.to_owned()
    }
}

/// Shorten `text` to at most `max_chars` characters, eliding the middle so both
/// the operation ("Saved …") and the file name stay readable.
fn shorten(text: &str, max_chars: usize) -> String {
    let count = text.chars().count();
    if count <= max_chars || max_chars < 4 {
        return text.to_owned();
    }
    let keep_left = (max_chars - 1) / 2;
    let keep_right = max_chars - 1 - keep_left;
    let left: String = text.chars().take(keep_left).collect();
    let right: String = text.chars().skip(count - keep_right).collect();
    format!("{left}…{right}")
}

// ---------------------------------------------------------------------------
// Small drawing helpers
// ---------------------------------------------------------------------------

fn save_state(ui: &mut egui::Ui, cx: &EditorContext<'_>) {
    if cx.session.is_dirty() {
        ui.label(
            egui::RichText::new("• Unsaved changes")
                .color(theme::WARNING)
                .size(11.0),
        )
        .on_hover_text("The scene has unsaved changes — Ctrl+S saves it");
    } else {
        ui.label(
            egui::RichText::new("Saved")
                .color(theme::SUCCESS)
                .size(11.0),
        )
        .on_hover_text("All changes are saved");
    }
}

fn cursor_state(ui: &mut egui::Ui, cursor: Option<Vec2>) {
    ui.label(
        egui::RichText::new(cursor_label(cursor))
            .color(theme::MUTED)
            .monospace()
            .size(11.0),
    )
    .on_hover_text("Cursor position in world units (2D) or on the ground plane (3D)");
}

fn snap_state(ui: &mut egui::Ui, snap_to_grid: bool) {
    let color = if snap_to_grid {
        theme::ACCENT
    } else {
        theme::FAINT
    };
    ui.label(
        egui::RichText::new(snap_label(snap_to_grid))
            .color(color)
            .size(11.0),
    )
    .on_hover_text("Grid snapping — toggle with the hierarchy toolbar or Edit menu");
}

fn grid_state(ui: &mut egui::Ui, show_grid: bool, grid_size: f32) {
    let color = if show_grid {
        theme::MUTED
    } else {
        theme::FAINT
    };
    ui.label(
        egui::RichText::new(grid_label(show_grid, grid_size))
            .color(color)
            .size(11.0),
    )
    .on_hover_text("Grid visibility and spacing — G toggles the grid");
}

fn project_state(ui: &mut egui::Ui, cx: &EditorContext<'_>) {
    match cx.project {
        Some(project) => {
            ui.label(
                egui::RichText::new(shorten(&project.name, 28))
                    .color(theme::MUTED)
                    .size(11.0),
            )
            .on_hover_text(format!("Project: {}", project.root.display()));
        }
        None => {
            ui.label(
                egui::RichText::new("No project")
                    .color(theme::FAINT)
                    .size(11.0),
            )
            .on_hover_text("Open a Bevy project to save scenes and browse assets");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_forge_core::Issue;

    fn doc_with_two_entities() -> (SceneDoc, u64, u64) {
        let mut doc = SceneDoc::new("Status bar test");
        let parent = doc.add_entity("Player", None);
        let child = doc.add_entity("Hat", Some(parent));
        (doc, parent, child)
    }

    #[test]
    fn counts_are_pluralized() {
        let mut stats = SceneStats::default();
        stats.entities = 1;
        stats.roots = 2;
        stats.sprites = 0;
        stats.meshes = 3;
        stats.lights = 1;
        assert_eq!(
            counts_label(&stats),
            "1 entity · 2 roots · 0 sprites · 3 meshes · 1 light"
        );
    }

    #[test]
    fn selection_summary_uses_entity_names() {
        let (doc, parent, child) = doc_with_two_entities();
        let mut selection = Selection::default();
        assert_eq!(selection_label(&doc, &selection), "No selection");
        assert!(selection_tooltip(&doc, &selection).is_none());

        selection.select_only(parent);
        assert_eq!(selection_label(&doc, &selection), "Selected Player");

        selection.select_many([parent, child], Some(child));
        assert_eq!(selection_label(&doc, &selection), "2 selected · Hat");
        let tooltip = selection_tooltip(&doc, &selection).expect("tooltip for selection");
        assert!(tooltip.contains("Player"));
        assert!(tooltip.contains("Hat"));
    }

    #[test]
    fn long_selection_names_are_shortened_in_the_strip() {
        let mut doc = SceneDoc::new("Long names");
        let id = doc.add_entity("Extremely Long Player Character Name With Suffix", None);
        let mut selection = Selection::default();
        selection.select_only(id);
        let label = selection_label(&doc, &selection);
        assert!(
            label.len() < 60,
            "status strip label stays compact: {label}"
        );
        assert!(label.contains('…'), "the middle is elided: {label}");
        // The tooltip keeps the complete name.
        let tooltip = selection_tooltip(&doc, &selection).expect("tooltip");
        assert!(tooltip.contains("Extremely Long Player Character Name With Suffix"));
    }

    #[test]
    fn validation_summary_prefers_the_worst_severity() {
        let mut report = ValidationReport::default();
        assert_eq!(validation_summary(&report).0, "Valid");

        report.issues.push(Issue::warning("duplicate name"));
        let (label, color) = validation_summary(&report);
        assert_eq!(label, "1 warning");
        assert_eq!(color, theme::WARNING);

        report.issues.push(Issue::error("sprite missing image"));
        let (label, color) = validation_summary(&report);
        assert_eq!(label, "1 error · 1 warning");
        assert_eq!(color, theme::ERROR);

        let mut only_errors = ValidationReport::default();
        only_errors
            .issues
            .push(Issue::error("sprite missing image"));
        assert_eq!(validation_summary(&only_errors).0, "1 error");
    }

    #[test]
    fn validation_tooltip_lists_issues_with_entity_names() {
        let (doc, parent, _) = doc_with_two_entities();
        let mut report = ValidationReport::default();
        report
            .issues
            .push(Issue::error("scale is zero").with_entity(parent));
        let tooltip = validation_tooltip(&doc, &report);
        assert!(tooltip.contains("1 error · 0 warnings · 0 info"));
        assert!(tooltip.contains("Player"));
        assert!(tooltip.contains("scale is zero"));
    }

    #[test]
    fn shorten_elides_the_middle_unicode_safely() {
        assert_eq!(shorten("short", 20), "short");
        assert_eq!(shorten("abcdefghij", 6), "ab…hij");
        assert_eq!(
            shorten("Sauvegardé — jardin.forge.ron", 14).chars().count(),
            14
        );
        let unicode = shorten("Édition — café.forge.ron", 12);
        assert!(unicode.starts_with("Édit"));
        assert!(unicode.contains('…'));
    }

    #[test]
    fn cursor_grid_and_snap_labels_are_explicit() {
        assert_eq!(cursor_label(None), "x —  y —");
        assert_eq!(
            cursor_label(Some(Vec2::new(1.234, -5.0))),
            "x 1.23  y -5.00"
        );
        assert_eq!(grid_label(true, 1.0), "Grid 1");
        assert_eq!(grid_label(true, 0.5), "Grid 0.5");
        assert_eq!(grid_label(false, 1.0), "Grid off");
        assert_eq!(snap_label(true), "Snap on");
        assert_eq!(snap_label(false), "Snap off");
        assert_eq!(trim_float(0.25), "0.25");
    }
}
