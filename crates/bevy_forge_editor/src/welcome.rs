//! Welcome screen shown when no project is open: brand hero, project opener,
//! recent projects, starter scenes and demo hints.

use std::path::{Path, PathBuf};

use bevy_forge_core::{EditorConfig, ProjectTemplate};

use crate::action::Action;
use crate::theme;
use crate::widgets;

const FEATURES: &[(&str, &str)] = &[
    ("2D & 3D viewports", "pan, zoom and gizmos"),
    ("Hierarchy & inspector", "transforms, components, assets"),
    ("Undo, redo & validation", "safe scene edits"),
    ("Asset browser", "thumbnails and drag-to-place"),
    ("BSN & Rust export", "paste-ready Bevy 0.20 code"),
];

#[derive(Default)]
pub struct WelcomeState {
    pub project_path: String,
    pub error: Option<String>,
    /// Set once the path field has received initial focus.
    pub focus_requested: bool,
}

pub fn show(ctx: &egui::Context, state: &mut WelcomeState, config: &EditorConfig) -> Vec<Action> {
    let mut actions = Vec::new();
    let margin = 56.0;
    egui::TopBottomPanel::bottom("welcome_footer")
        .exact_height(36.0)
        .frame(
            egui::Frame::new()
                .fill(theme::BG)
                .inner_margin(egui::Margin::symmetric(0, 4)),
        )
        .show(ctx, |ui| footer(ui, margin));
    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(theme::BG))
        .show(ctx, |ui| {
            paint_backdrop(ui);
            let content_height = ui.available_height();
            let gap = 48.0;
            let inner_width = (ui.available_width() - 2.0 * margin - gap).max(520.0);
            let right_width = (inner_width * 0.43).clamp(360.0, 500.0);
            let left_width = inner_width - right_width;

            ui.allocate_ui_with_layout(
                egui::vec2(ui.available_width(), content_height),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.add_space(margin);
                    ui.allocate_ui_with_layout(
                        egui::vec2(left_width, content_height),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.add_space((content_height * 0.22).min(200.0));
                            brand_column(ui);
                        },
                    );
                    ui.add_space(gap);
                    ui.allocate_ui_with_layout(
                        egui::vec2(right_width, content_height),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            egui::ScrollArea::vertical()
                                .max_height(content_height)
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    ui.add_space((content_height * 0.27).min(240.0));
                                    project_card(ui, state, config, &mut actions);
                                });
                        },
                    );
                },
            );
        });
    actions
}

// ---------------------------------------------------------------------------
// Hero (left column)
// ---------------------------------------------------------------------------

fn brand_column(ui: &mut egui::Ui) {
    ui.horizontal(|ui| {
        diamond_mark(ui, 15.0, theme::ACCENT);
        ui.label(
            egui::RichText::new("BEVY FORGE")
                .size(11.5)
                .strong()
                .color(theme::MUTED),
        );
    });
    ui.add_space(2.0);
    ui.label(
        egui::RichText::new("Bevy Forge")
            .size(52.0)
            .strong()
            .color(theme::TEXT),
    );
    ui.add_space(2.0);
    ui.add(
        egui::Label::new(
            egui::RichText::new("Design Bevy scenes visually. Export real BSN code.")
                .size(18.0)
                .color(theme::MUTED),
        )
        .wrap(),
    );
    ui.add_space(16.0);
    let (rule, _) = ui.allocate_exact_size(egui::vec2(72.0, 2.0), egui::Sense::hover());
    ui.painter().rect_filled(rule, 1.0, theme::ACCENT);
    ui.add_space(16.0);

    for (lead, detail) in FEATURES {
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("•").size(14.0).color(theme::ACCENT));
            ui.label(
                egui::RichText::new(*lead)
                    .size(14.0)
                    .strong()
                    .color(theme::TEXT),
            );
            ui.label(egui::RichText::new(*detail).size(12.5).color(theme::MUTED));
        });
        ui.add_space(4.0);
    }

    ui.add_space(18.0);
    ui.horizontal(|ui| {
        badge(ui, "ALPHA");
        badge(ui, concat!("v", env!("CARGO_PKG_VERSION")));
        badge(ui, "Bevy 0.20 · BSN");
    });
    ui.add_space(6.0);
    ui.label(
        egui::RichText::new("Open source · MIT OR Apache-2.0")
            .size(10.5)
            .color(theme::FAINT),
    );
}

fn badge(ui: &mut egui::Ui, text: &str) {
    egui::Frame::new()
        .fill(theme::PANEL_ALT)
        .stroke(egui::Stroke::new(1.0_f32, theme::BORDER))
        .corner_radius(egui::CornerRadius::same(4))
        .inner_margin(egui::Margin::symmetric(7, 3))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(text).size(10.0).color(theme::MUTED));
        });
}

// ---------------------------------------------------------------------------
// Project card (right column)
// ---------------------------------------------------------------------------

fn project_card(
    ui: &mut egui::Ui,
    state: &mut WelcomeState,
    config: &EditorConfig,
    actions: &mut Vec<Action>,
) {
    egui::Frame::new()
        .fill(theme::PANEL_ALT)
        .stroke(egui::Stroke::new(1.0_f32, theme::BORDER))
        .corner_radius(egui::CornerRadius::same(12))
        .inner_margin(egui::Margin::symmetric(22, 20))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());

            widgets::section_label(ui, "Open a project");
            ui.label(
                egui::RichText::new("Start from a Bevy project")
                    .size(19.0)
                    .strong()
                    .color(theme::TEXT),
            );
            ui.add(
                egui::Label::new(theme::hint(
                    "Scenes load from <project>/scenes and assets from <project>/assets.",
                ))
                .wrap(),
            );
            ui.add_space(9.0);

            ui.horizontal(|ui| {
                let field_width = (ui.available_width() - 84.0).max(140.0);
                let response = ui.add_sized(
                    [field_width, 28.0],
                    egui::TextEdit::singleline(&mut state.project_path)
                        .id_salt("welcome_project_path")
                        .hint_text("/path/to/bevy-project")
                        .font(egui::TextStyle::Monospace)
                        .margin(egui::Margin::symmetric(7, 5)),
                );
                if !state.focus_requested {
                    response.request_focus();
                    state.focus_requested = true;
                }
                if response.changed() {
                    state.error = None;
                }
                let open_clicked = ui
                    .add_sized([76.0, 28.0], widgets::primary_button("Open"))
                    .clicked();
                let enter =
                    response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
                if open_clicked || enter {
                    try_open(state, actions);
                }
            });

            if let Some(error) = &state.error {
                ui.add_space(3.0);
                error_panel(ui, error);
            }

            let recents: Vec<&PathBuf> = config.recent_projects.iter().take(5).collect();
            if !recents.is_empty() {
                ui.add_space(10.0);
                ui.separator();
                widgets::section_label(ui, "Recent projects");
                for path in recents {
                    if recent_row(ui, path) {
                        actions.push(Action::OpenProject(path.clone()));
                    }
                }
            }

            ui.add_space(10.0);
            ui.separator();
            widgets::section_label(ui, "Start a new scene");
            let button_width = ((ui.available_width() - 8.0) / 2.0).max(120.0);
            ui.horizontal(|ui| {
                if ui
                    .add_sized(
                        [button_width, 30.0],
                        egui::Button::new(egui::RichText::new("2D starter").size(12.5)),
                    )
                    .clicked()
                {
                    actions.push(Action::NewScene(ProjectTemplate::TwoD));
                }
                if ui
                    .add_sized(
                        [button_width, 30.0],
                        egui::Button::new(egui::RichText::new("3D starter").size(12.5)),
                    )
                    .clicked()
                {
                    actions.push(Action::NewScene(ProjectTemplate::ThreeD));
                }
            });
            ui.add(
                egui::Label::new(theme::hint(
                    "New scenes open in the editor. Save them into a project with Ctrl+S.",
                ))
                .wrap(),
            );

            ui.add_space(10.0);
            ui.separator();
            widgets::section_label(ui, "Try the demo");
            ui.horizontal(|ui| {
                if ui
                    .button("Open demo project")
                    .on_hover_text("examples/demo-project — a Bevy 0.20 project with two scenes")
                    .clicked()
                {
                    actions.push(Action::OpenProject(demo_project_path()));
                }
                ui.label(theme::hint("garden (3D) + platformer (2D)"));
            });
            ui.add(
                egui::Label::new(
                    egui::RichText::new("cargo run -p bevy_forge_editor -- examples/demo-project")
                        .monospace()
                        .size(9.5)
                        .color(theme::FAINT),
                )
                .selectable(true)
                .truncate(),
            );
        });
}

fn try_open(state: &mut WelcomeState, actions: &mut Vec<Action>) {
    match crate::dialogs::validate_project_input(&state.project_path) {
        Ok(path) => {
            state.error = None;
            actions.push(Action::OpenProject(path));
        }
        Err(message) => state.error = Some(message),
    }
}

fn error_panel(ui: &mut egui::Ui, message: &str) {
    egui::Frame::new()
        .fill(egui::Color32::from_rgb(52, 24, 30))
        .stroke(egui::Stroke::new(1.0_f32, theme::ERROR))
        .corner_radius(egui::CornerRadius::same(5))
        .inner_margin(egui::Margin::symmetric(9, 6))
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(egui::RichText::new(message).color(theme::ERROR).size(11.0))
                    .wrap(),
            );
        });
}

fn recent_row(ui: &mut egui::Ui, path: &Path) -> bool {
    let name = folder_name(path);
    let full = path.display().to_string();
    let subtitle = compact_path(&full, 52);
    let (rect, response) =
        ui.allocate_exact_size(egui::vec2(ui.available_width(), 36.0), egui::Sense::click());
    let hovered = response.hovered();
    let painter = ui.painter();
    let row = rect.shrink2(egui::vec2(0.0, 1.5));
    painter.rect_filled(
        row,
        6.0,
        if hovered {
            theme::ELEVATED
        } else {
            theme::PANEL
        },
    );
    painter.rect_stroke(
        row,
        6.0,
        egui::Stroke::new(1.0_f32, theme::BORDER),
        egui::StrokeKind::Inside,
    );
    painter.text(
        egui::pos2(row.left() + 9.0, row.top() + 6.0),
        egui::Align2::LEFT_TOP,
        &name,
        egui::FontId::proportional(12.5),
        theme::TEXT,
    );
    painter.text(
        egui::pos2(row.left() + 9.0, row.top() + 21.0),
        egui::Align2::LEFT_TOP,
        subtitle,
        egui::FontId::monospace(9.5),
        theme::FAINT,
    );
    painter.text(
        egui::pos2(row.right() - 9.0, row.center().y),
        egui::Align2::RIGHT_CENTER,
        "Open",
        egui::FontId::proportional(10.0),
        theme::ACCENT,
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, &name));
    let response = response.on_hover_text(full);
    response.clicked()
}

// ---------------------------------------------------------------------------
// Chrome
// ---------------------------------------------------------------------------

/// Draw the Bevy Forge diamond mark. Painted instead of a glyph so it renders
/// identically with every font configuration.
fn diamond_mark(ui: &mut egui::Ui, size: f32, color: egui::Color32) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
    let center = rect.center();
    let radius = size * 0.5;
    ui.painter().add(egui::Shape::convex_polygon(
        vec![
            egui::pos2(center.x, center.y - radius),
            egui::pos2(center.x + radius, center.y),
            egui::pos2(center.x, center.y + radius),
            egui::pos2(center.x - radius, center.y),
        ],
        color,
        egui::Stroke::NONE,
    ));
}

fn paint_backdrop(ui: &egui::Ui) {
    let rect = ui.max_rect();
    let painter = ui.painter();
    painter.rect_filled(rect, 0.0, theme::BG);
    painter.circle_filled(
        egui::pos2(
            rect.left() + rect.width() * 0.16,
            rect.top() + rect.height() * 0.22,
        ),
        rect.width() * 0.24,
        egui::Color32::from_rgba_unmultiplied(124, 156, 255, 10),
    );
    painter.circle_filled(
        egui::pos2(
            rect.left() + rect.width() * 0.88,
            rect.top() + rect.height() * 0.82,
        ),
        rect.width() * 0.18,
        egui::Color32::from_rgba_unmultiplied(66, 84, 140, 14),
    );
    painter.rect_filled(
        egui::Rect::from_min_size(rect.min, egui::vec2(rect.width(), 1.0)),
        0.0,
        theme::ACCENT_DIM,
    );
}

fn footer(ui: &mut egui::Ui, margin: f32) {
    ui.horizontal(|ui| {
        ui.add_space(margin);
        ui.label(
            egui::RichText::new("Bevy 0.20 · BSN")
                .size(11.0)
                .color(theme::FAINT),
        );
        ui.add_space(10.0);
        ui.label(egui::RichText::new("·").size(11.0).color(theme::BORDER));
        ui.add_space(10.0);
        ui.label(
            egui::RichText::new("Made for the Bevy community")
                .size(11.0)
                .color(theme::FAINT),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add_space(margin);
            ui.label(
                egui::RichText::new("command palette")
                    .size(11.0)
                    .color(theme::FAINT),
            );
            widgets::kbd(ui, "Ctrl+K");
            ui.add_space(10.0);
            ui.label(
                egui::RichText::new("shortcuts")
                    .size(11.0)
                    .color(theme::FAINT),
            );
            widgets::kbd(ui, "F1");
        });
    });
}

// ---------------------------------------------------------------------------
// Helpers (pure; unit-tested)
// ---------------------------------------------------------------------------

/// The bundled demo project, resolved at compile time from the crate location.
pub fn demo_project_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/demo-project")
}

fn folder_name(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .filter(|name| !name.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| path.display().to_string())
}

/// Shorten a path to its tail, keeping complete trailing components so recent
/// projects stay recognisable. Example: `…/bevy-forge/examples/demo-project`.
fn compact_path(path: &str, max_chars: usize) -> String {
    let count = path.chars().count();
    if count <= max_chars {
        return path.to_string();
    }
    if max_chars < 8 {
        return path.to_string();
    }
    let keep = max_chars - 2;
    let tail: String = path.chars().skip(count - keep).collect();
    // Drop the first (likely partial) component and keep the last components.
    let tail = tail
        .find('/')
        .map(|index| &tail[index..])
        .unwrap_or(tail.as_str());
    format!("…{tail}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compacts_long_paths_to_their_tail() {
        let path = "/home/emil/Documents/deepseek-harness/default-workspace/bevy-forge/examples/demo-project";
        let short = compact_path(path, 40);
        assert!(short.chars().count() <= 40);
        assert!(short.starts_with("…/"));
        assert!(short.ends_with("examples/demo-project"));
    }

    #[test]
    fn keeps_short_paths_unchanged() {
        assert_eq!(compact_path("/tmp/game", 40), "/tmp/game");
        assert_eq!(compact_path("/tmp/game", 4), "/tmp/game");
    }

    #[test]
    fn compacting_handles_multibyte_characters() {
        let path = "/home/émil/jeux/bevy-forge/examples/demo-project";
        let short = compact_path(path, 20);
        assert!(short.chars().count() <= 20);
        assert!(short.starts_with("…/"));
    }

    #[test]
    fn folder_name_prefers_the_last_component() {
        assert_eq!(folder_name(Path::new("/tmp/games/demo")), "demo");
        assert_eq!(folder_name(Path::new("/")), "/");
    }

    #[test]
    fn demo_project_path_points_at_the_bundled_example() {
        let path = demo_project_path();
        assert!(path.ends_with("examples/demo-project"));
    }

    #[test]
    fn project_validation_errors_are_human_readable() {
        let mut state = WelcomeState::default();
        let mut actions = Vec::new();
        try_open(&mut state, &mut actions);
        assert!(actions.is_empty());
        assert!(state.error.as_deref().unwrap_or("").contains("path"));

        state.project_path = "  /tmp/game  ".into();
        try_open(&mut state, &mut actions);
        assert_eq!(
            actions,
            vec![Action::OpenProject(PathBuf::from("/tmp/game"))]
        );
        assert!(state.error.is_none());
    }
}
