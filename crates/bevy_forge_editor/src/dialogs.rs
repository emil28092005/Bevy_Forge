//! Modal dialogs: save-as, open project/scene, export preview, shortcuts, about
//! and the unsaved-changes confirmation.
//!
//! Dialogs are pure UI: they validate paths and function names, but never write
//! files or open projects themselves. Anything that touches the filesystem is
//! emitted as an [`Action`] and handled by `app.rs`.

use std::path::{Component, Path, PathBuf};

use bevy_forge_core::components::is_rust_ident;
use bevy_forge_core::{ExportFormat, Project};

use crate::action::Action;
use crate::state::EditorContext;
use crate::theme;
use crate::widgets;

#[derive(Default)]
pub struct DialogsState {
    pub save_as_open: bool,
    pub save_as_path: String,
    pub open_project_open: bool,
    pub open_project_path: String,
    pub open_scene_open: bool,
    pub open_scene_path: String,
    pub confirm_quit_open: bool,
    pub shortcuts_open: bool,
    pub about_open: bool,
    pub error: Option<String>,

    // Internal bookkeeping, public so headless tests can observe/reset it.
    pub save_as_was_open: bool,
    pub save_as_focus_pending: bool,
    pub save_as_attempted: bool,
    pub open_project_was_open: bool,
    pub open_project_focus_pending: bool,
    pub open_scene_was_open: bool,
    pub open_scene_focus_pending: bool,
    /// Snapshot of `project.list_scenes()` while the open-scene dialog is open.
    pub open_scene_list: Vec<PathBuf>,
    pub export_was_open: bool,
    pub export_focus_pending: bool,
    pub export_attempted: bool,
}

/// Render all currently open dialogs and return deferred actions.
pub fn show(
    ctx: &egui::Context,
    cx: &mut EditorContext<'_>,
    state: &mut DialogsState,
) -> Vec<Action> {
    let mut actions = Vec::new();
    save_as_dialog(ctx, cx, state, &mut actions);
    open_project_dialog(ctx, cx, state, &mut actions);
    open_scene_dialog(ctx, cx, state, &mut actions);
    export_dialog(ctx, cx, state, &mut actions);
    unsaved_changes_dialog(ctx, cx, state, &mut actions);
    shortcuts_dialog(ctx, state);
    about_dialog(ctx, state);
    actions
}

// ---------------------------------------------------------------------------
// Shared chrome
// ---------------------------------------------------------------------------

fn modal_id(name: &str) -> egui::Id {
    egui::Id::new(("forge_dialog", name))
}

fn dialog_area(name: &str) -> egui::Area {
    egui::Modal::default_area(modal_id(name)).anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
}

fn dialog_frame(ctx: &egui::Context) -> egui::Frame {
    egui::Frame::popup(&ctx.style())
        .fill(theme::PANEL)
        .stroke(egui::Stroke::new(1.0_f32, theme::BORDER))
        .corner_radius(egui::CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(18, 16))
}

fn title_row(ui: &mut egui::Ui, title: &str, subtitle: &str) {
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.label(
                egui::RichText::new(title)
                    .size(17.5)
                    .strong()
                    .color(theme::TEXT),
            );
            if !subtitle.is_empty() {
                ui.label(egui::RichText::new(subtitle).size(11.0).color(theme::FAINT));
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
            if ui
                .add(egui::Button::new(egui::RichText::new("×").size(16.0)).frame(false))
                .on_hover_text("Close (Esc)")
                .clicked()
            {
                ui.close();
            }
        });
    });
    ui.add_space(6.0);
}

fn error_box(ui: &mut egui::Ui, message: &str) {
    egui::Frame::new()
        .fill(egui::Color32::from_rgb(52, 24, 30))
        .stroke(egui::Stroke::new(1.0_f32, theme::ERROR))
        .corner_radius(egui::CornerRadius::same(5))
        .inner_margin(egui::Margin::symmetric(9, 6))
        .show(ui, |ui| {
            ui.add(
                egui::Label::new(egui::RichText::new(message).color(theme::ERROR).size(11.5))
                    .wrap(),
            );
        });
}

/// Draw the brand diamond. A painted shape avoids font-coverage surprises.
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

fn preview_path(ui: &mut egui::Ui, label: &str, path: &Path) {
    ui.label(egui::RichText::new(label).size(10.5).color(theme::FAINT));
    ui.add(
        egui::Label::new(
            egui::RichText::new(path.display().to_string())
                .monospace()
                .size(11.0)
                .color(theme::MUTED),
        )
        .wrap(),
    );
}

/// Whether a dialog switched from closed to open this frame.
fn opening(open: bool, was_open: &mut bool) -> bool {
    if !open {
        *was_open = false;
        return false;
    }
    let first = !*was_open;
    *was_open = true;
    first
}

// ---------------------------------------------------------------------------
// Path helpers (pure; unit-tested)
// ---------------------------------------------------------------------------

/// Trim whitespace and strip matching surrounding quotes (paths dropped into a
/// text field are sometimes quoted).
fn clean_input(input: &str) -> &str {
    let trimmed = input.trim();
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2 {
        let first = bytes[0];
        let last = bytes[bytes.len() - 1];
        if (first == b'"' && last == b'"') || (first == b'\'' && last == b'\'') {
            return trimmed[1..trimmed.len() - 1].trim();
        }
    }
    trimmed
}

fn validate_input_text(input: &str) -> Result<&str, String> {
    if input.is_empty() {
        return Err("Enter a path first.".to_string());
    }
    if input.contains('\0') || input.contains('\n') || input.contains('\r') {
        return Err("Path contains an invalid character.".to_string());
    }
    Ok(input)
}

/// Expand a leading `~` using the current home directory.
fn expand_tilde(input: &str) -> PathBuf {
    let home = std::env::var_os("HOME")
        .filter(|home| !home.is_empty())
        .map(PathBuf::from);
    expand_tilde_with(input, home.as_deref())
}

fn expand_tilde_with(input: &str, home: Option<&Path>) -> PathBuf {
    if input == "~" {
        if let Some(home) = home {
            return home.to_path_buf();
        }
    }
    if let Some(rest) = input.strip_prefix("~/") {
        if let Some(home) = home {
            return home.join(rest);
        }
    }
    PathBuf::from(input)
}

/// Enforce the `.forge.ron` extension and reject folder paths.
fn normalize_scene_path(input: &str) -> Result<String, String> {
    let path = clean_input(input);
    validate_input_text(path)?;
    if path.ends_with('/') || path.ends_with('\\') {
        return Err("Enter a scene file name, not a folder.".to_string());
    }
    if path.ends_with(".forge.ron") {
        Ok(path.to_string())
    } else if let Some(stem) = path.strip_suffix(".ron") {
        Ok(format!("{stem}.forge.ron"))
    } else {
        Ok(format!("{path}.forge.ron"))
    }
}

/// Enforce the `.rs` extension for exported code.
fn normalize_export_path(input: &str) -> Result<String, String> {
    let path = clean_input(input);
    validate_input_text(path)?;
    if path.ends_with('/') || path.ends_with('\\') {
        return Err("Enter an output file name, not a folder.".to_string());
    }
    if path.ends_with(".rs") {
        Ok(path.to_string())
    } else {
        Ok(format!("{path}.rs"))
    }
}

/// Resolve a save-as path against the project root, rejecting paths outside it.
fn resolve_save_path(project: Option<&Project>, input: &str) -> Result<PathBuf, String> {
    let Some(project) = project else {
        return Err("Open a Bevy project before saving scenes.".to_string());
    };
    let normalized = normalize_scene_path(input)?;
    let path = PathBuf::from(normalized);
    if path
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Err("Scene paths cannot contain '..'.".to_string());
    }
    let resolved = if path.is_absolute() {
        path
    } else {
        project.root.join(path)
    };
    if !resolved.starts_with(&project.root) {
        return Err(format!(
            "Scene files must stay inside the project folder ({}).",
            project.root.display()
        ));
    }
    Ok(resolved)
}

/// Resolve a typed open-scene path. Bare file names are looked up in `scenes/`.
fn resolve_open_scene_path(project: Option<&Project>, input: &str) -> Result<PathBuf, String> {
    let Some(project) = project else {
        return Err("Open a Bevy project before opening scenes.".to_string());
    };
    let normalized = normalize_scene_path(input)?;
    let path = PathBuf::from(normalized);
    if path.is_absolute() {
        Ok(path)
    } else if path.components().count() <= 1 {
        Ok(project.scenes_dir().join(path))
    } else {
        Ok(project.root.join(path))
    }
}

/// Resolve an export path: relative paths are relative to the project root.
fn resolve_export_path(project: Option<&Project>, input: &str) -> Result<PathBuf, String> {
    let normalized = normalize_export_path(input)?;
    let path = PathBuf::from(normalized);
    if path.is_absolute() {
        Ok(path)
    } else if let Some(project) = project {
        Ok(project.root.join(path))
    } else {
        Ok(path)
    }
}

/// Validate the folder typed into the open-project dialog.
pub fn validate_project_input(input: &str) -> Result<PathBuf, String> {
    let path = clean_input(input);
    validate_input_text(path)?;
    Ok(expand_tilde(path))
}

fn valid_function_name(name: &str) -> bool {
    is_rust_ident(name.trim())
}

fn scene_name(path: &Path) -> String {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("scene");
    name.strip_suffix(".forge.ron").unwrap_or(name).to_string()
}

// ---------------------------------------------------------------------------
// Save as
// ---------------------------------------------------------------------------

fn save_as_dialog(
    ctx: &egui::Context,
    cx: &mut EditorContext<'_>,
    state: &mut DialogsState,
    actions: &mut Vec<Action>,
) {
    if !state.save_as_open {
        state.save_as_was_open = false;
        state.save_as_focus_pending = false;
        return;
    }
    if opening(state.save_as_open, &mut state.save_as_was_open) {
        state.save_as_focus_pending = true;
        state.save_as_attempted = false;
        state.error = None;
    }

    let mut submit = false;
    let mut close = false;
    let project = cx.project;
    let modal = egui::Modal::new(modal_id("save_as"))
        .area(dialog_area("save_as"))
        .frame(dialog_frame(ctx))
        .show(ctx, |ui| {
            ui.set_width(540.0);
            title_row(
                ui,
                "Save scene as",
                "Writes a .forge.ron scene inside the project's scenes folder.",
            );

            ui.label(theme::hint("Scene file"));
            let response = ui.add(
                egui::TextEdit::singleline(&mut state.save_as_path)
                    .id_salt("dialogs_save_as_path")
                    .hint_text("scenes/my-scene.forge.ron")
                    .desired_width(f32::INFINITY)
                    .font(egui::TextStyle::Monospace),
            );
            if state.save_as_focus_pending {
                response.request_focus();
                state.save_as_focus_pending = false;
            }
            if response.changed() {
                state.error = None;
                state.save_as_attempted = false;
            }

            ui.add_space(4.0);
            match resolve_save_path(project, &state.save_as_path) {
                Ok(path) => preview_path(ui, "Will write to", &path),
                Err(message) => {
                    if state.save_as_attempted {
                        error_box(ui, &message);
                    } else if project.is_none() {
                        ui.label(theme::hint(
                            "No project is open yet — open one before saving a scene.",
                        ));
                    } else {
                        ui.label(theme::hint(
                            "A relative path is resolved inside the project folder.",
                        ));
                    }
                }
            }
            if let Some(error) = &state.error {
                error_box(ui, error);
            }

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(project.is_some(), widgets::primary_button("Save"))
                    .clicked()
                {
                    submit = true;
                }
                if ui.button("Cancel").clicked() {
                    close = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    widgets::kbd(ui, "Enter");
                    ui.label(egui::RichText::new("save").size(10.5).color(theme::FAINT));
                });
            });

            if response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                submit = true;
            }
        });

    if submit {
        match resolve_save_path(project, &state.save_as_path) {
            Ok(path) => {
                actions.push(Action::SaveSceneTo(path));
                close = true;
            }
            Err(_message) => {
                state.save_as_attempted = true;
                state.error = None;
            }
        }
    }
    if modal.should_close() || close {
        state.save_as_open = false;
        state.save_as_was_open = false;
        state.save_as_focus_pending = false;
    }
}

// ---------------------------------------------------------------------------
// Open project
// ---------------------------------------------------------------------------

fn open_project_dialog(
    ctx: &egui::Context,
    _cx: &mut EditorContext<'_>,
    state: &mut DialogsState,
    actions: &mut Vec<Action>,
) {
    if !state.open_project_open {
        state.open_project_was_open = false;
        state.open_project_focus_pending = false;
        return;
    }
    if opening(state.open_project_open, &mut state.open_project_was_open) {
        state.open_project_focus_pending = true;
        state.error = None;
    }

    let mut submit = false;
    let mut close = false;
    let modal = egui::Modal::new(modal_id("open_project"))
        .area(dialog_area("open_project"))
        .frame(dialog_frame(ctx))
        .show(ctx, |ui| {
            ui.set_width(540.0);
            title_row(
                ui,
                "Open project",
                "Point Bevy Forge at a Bevy project folder.",
            );

            ui.label(theme::hint("Project folder"));
            let response = ui.add(
                egui::TextEdit::singleline(&mut state.open_project_path)
                    .id_salt("dialogs_open_project_path")
                    .hint_text("/home/me/games/my-bevy-game")
                    .desired_width(f32::INFINITY)
                    .font(egui::TextStyle::Monospace),
            );
            if state.open_project_focus_pending {
                response.request_focus();
                state.open_project_focus_pending = false;
            }
            if response.changed() {
                state.error = None;
            }

            if !clean_input(&state.open_project_path).is_empty() {
                preview_path(
                    ui,
                    "Folder",
                    &expand_tilde(clean_input(&state.open_project_path)),
                );
            }
            ui.add_space(3.0);
            ui.label(theme::hint(
                "A Bevy project has a Cargo.toml with a `bevy` dependency. Recent projects are on the welcome screen.",
            ));
            if let Some(error) = &state.error {
                error_box(ui, error);
            }

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.add(widgets::primary_button("Open")).clicked() {
                    submit = true;
                }
                if ui.button("Cancel").clicked() {
                    close = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    widgets::kbd(ui, "Enter");
                    ui.label(egui::RichText::new("open").size(10.5).color(theme::FAINT));
                });
            });

            if response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                submit = true;
            }
        });

    if submit {
        match validate_project_input(&state.open_project_path) {
            Ok(path) => {
                actions.push(Action::OpenProject(path));
                close = true;
            }
            Err(message) => state.error = Some(message),
        }
    }
    if modal.should_close() || close {
        state.open_project_open = false;
        state.open_project_was_open = false;
        state.open_project_focus_pending = false;
    }
}

// ---------------------------------------------------------------------------
// Open scene
// ---------------------------------------------------------------------------

fn open_scene_dialog(
    ctx: &egui::Context,
    cx: &mut EditorContext<'_>,
    state: &mut DialogsState,
    actions: &mut Vec<Action>,
) {
    if !state.open_scene_open {
        state.open_scene_was_open = false;
        state.open_scene_focus_pending = false;
        return;
    }
    let project = cx.project;
    if opening(state.open_scene_open, &mut state.open_scene_was_open) {
        state.open_scene_focus_pending = true;
        state.error = None;
        state.open_scene_list = project
            .map(|project| project.list_scenes())
            .unwrap_or_default();
    }

    let mut submit = false;
    let mut close = false;
    let mut picked: Option<PathBuf> = None;
    let modal = egui::Modal::new(modal_id("open_scene"))
        .area(dialog_area("open_scene"))
        .frame(dialog_frame(ctx))
        .show(ctx, |ui| {
            ui.set_width(560.0);
            title_row(
                ui,
                "Open scene",
                "Load a .forge.ron scene from the current project.",
            );

            ui.label(theme::hint("Scene file"));
            let response = ui.add(
                egui::TextEdit::singleline(&mut state.open_scene_path)
                    .id_salt("dialogs_open_scene_path")
                    .hint_text("scenes/garden.forge.ron")
                    .desired_width(f32::INFINITY)
                    .font(egui::TextStyle::Monospace),
            );
            if state.open_scene_focus_pending {
                response.request_focus();
                state.open_scene_focus_pending = false;
            }
            if response.changed() {
                state.error = None;
            }

            ui.add_space(2.0);
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(project.is_some(), widgets::primary_button("Open"))
                    .clicked()
                {
                    submit = true;
                }
                if ui.button("Cancel").clicked() {
                    close = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    widgets::kbd(ui, "Enter");
                    ui.label(egui::RichText::new("open").size(10.5).color(theme::FAINT));
                });
            });
            if let Some(error) = &state.error {
                ui.add_space(2.0);
                error_box(ui, error);
            }

            ui.add_space(6.0);
            ui.separator();
            widgets::section_label(ui, "Scenes in this project");
            match project {
                None => {
                    widgets::empty_state(
                        ui,
                        "No project is open",
                        "Open a Bevy project first — scenes live in its scenes/ folder.",
                    );
                }
                Some(project) => {
                    if state.open_scene_list.is_empty() {
                        widgets::empty_state(
                            ui,
                            "No scenes yet",
                            "Save the current scene with Ctrl+S, then it appears here.",
                        );
                    } else {
                        egui::ScrollArea::vertical()
                            .max_height(210.0)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                for scene_path in &state.open_scene_list {
                                    let relative = scene_path
                                        .strip_prefix(&project.root)
                                        .unwrap_or(scene_path)
                                        .display()
                                        .to_string();
                                    let selected =
                                        state.open_scene_path == scene_path.display().to_string();
                                    if scene_row(ui, &scene_name(scene_path), &relative, selected) {
                                        state.open_scene_path = scene_path.display().to_string();
                                        picked = Some(scene_path.clone());
                                    }
                                }
                            });
                    }
                }
            }

            if response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                submit = true;
            }
        });

    if let Some(path) = picked {
        actions.push(Action::OpenScene(path));
        close = true;
    } else if submit {
        match resolve_open_scene_path(project, &state.open_scene_path) {
            Ok(path) => {
                actions.push(Action::OpenScene(path));
                close = true;
            }
            Err(message) => state.error = Some(message),
        }
    }
    if modal.should_close() || close {
        state.open_scene_open = false;
        state.open_scene_was_open = false;
        state.open_scene_focus_pending = false;
    }
}

fn scene_row(ui: &mut egui::Ui, name: &str, relative: &str, selected: bool) -> bool {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(egui::vec2(width, 34.0), egui::Sense::click());
    let hovered = response.hovered();
    let painter = ui.painter();
    let row = rect.shrink2(egui::vec2(0.0, 1.0));
    painter.rect_filled(
        row,
        5.0,
        if selected {
            theme::ACCENT_DIM
        } else if hovered {
            theme::ELEVATED
        } else {
            theme::PANEL_ALT
        },
    );
    painter.text(
        egui::pos2(row.left() + 10.0, row.top() + 9.0),
        egui::Align2::LEFT_TOP,
        name,
        egui::FontId::proportional(12.5),
        theme::TEXT,
    );
    painter.text(
        egui::pos2(row.left() + 10.0, row.top() + 22.0),
        egui::Align2::LEFT_TOP,
        relative,
        egui::FontId::monospace(10.0),
        theme::FAINT,
    );
    painter.text(
        egui::pos2(row.right() - 10.0, row.center().y),
        egui::Align2::RIGHT_CENTER,
        "Open",
        egui::FontId::proportional(10.5),
        theme::ACCENT,
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, name));
    let response = response.on_hover_text(format!("Open {relative}"));
    response.clicked()
}

// ---------------------------------------------------------------------------
// Export
// ---------------------------------------------------------------------------

fn export_dialog(
    ctx: &egui::Context,
    cx: &mut EditorContext<'_>,
    state: &mut DialogsState,
    actions: &mut Vec<Action>,
) {
    if !cx.export.dialog_open {
        state.export_was_open = false;
        state.export_focus_pending = false;
        return;
    }
    if opening(cx.export.dialog_open, &mut state.export_was_open) {
        state.export_focus_pending = true;
        state.export_attempted = false;
    }

    let project = cx.project;
    let mut regenerate = false;
    let mut submit = false;
    let mut copy = false;
    let mut close = false;

    let function_valid = valid_function_name(&cx.export.function_name);
    let path_result = resolve_export_path(project, &cx.export.path);

    let modal = egui::Modal::new(modal_id("export"))
        .area(dialog_area("export"))
        .frame(dialog_frame(ctx))
        .show(ctx, |ui| {
            ui.set_width(720.0);
            title_row(
                ui,
                "Export scene",
                "Generated code is never written until you save or copy it.",
            );

            ui.horizontal(|ui| {
                widgets::section_label(ui, "Format");
                let previous = cx.export.format;
                ui.selectable_value(&mut cx.export.format, ExportFormat::Bsn, "BSN (0.20)");
                ui.selectable_value(&mut cx.export.format, ExportFormat::Rust, "Rust commands");
                if cx.export.format != previous {
                    regenerate = true;
                }
            });
            ui.label(theme::hint(cx.export.format.description()));
            ui.add_space(8.0);

            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(96.0, 24.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.label(theme::hint("Function name"));
                    },
                );
                let response = ui.add(
                    egui::TextEdit::singleline(&mut cx.export.function_name)
                        .id_salt("dialogs_export_function")
                        .desired_width(260.0)
                        .font(egui::TextStyle::Monospace),
                );
                if state.export_focus_pending {
                    response.request_focus();
                    state.export_focus_pending = false;
                }
                if response.changed() {
                    regenerate = true;
                    cx.export.error = None;
                }
                if response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                    regenerate = true;
                }
            });
            ui.horizontal(|ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(96.0, 24.0),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.label(theme::hint("Output file"));
                    },
                );
                let path_response = ui.add(
                    egui::TextEdit::singleline(&mut cx.export.path)
                        .id_salt("dialogs_export_path")
                        .desired_width(ui.available_width())
                        .font(egui::TextStyle::Monospace),
                );
                if path_response.changed() {
                    state.export_attempted = false;
                }
            });

            if !function_valid {
                ui.label(
                    egui::RichText::new(if cx.export.function_name.trim().is_empty() {
                        "Function name is required."
                    } else {
                        "Function name must be a valid Rust identifier (letters, digits, underscores)."
                    })
                    .color(theme::ERROR)
                    .size(11.0),
                );
            }
            match &path_result {
                Ok(path) => preview_path(ui, "Will write to", path),
                Err(message) => {
                    if state.export_attempted {
                        error_box(ui, message);
                    }
                }
            }
            if let Some(error) = &cx.export.error {
                error_box(ui, error);
            }

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("Preview")
                        .strong()
                        .size(12.5)
                        .color(theme::TEXT),
                );
                ui.label(egui::RichText::new(cx.export.format.label()).size(10.5).color(theme::FAINT));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Regenerate").clicked() {
                        regenerate = true;
                    }
                });
            });
            egui::Frame::new()
                .fill(theme::BG)
                .stroke(egui::Stroke::new(1.0_f32, theme::BORDER))
                .corner_radius(egui::CornerRadius::same(6))
                .inner_margin(egui::Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    egui::ScrollArea::both()
                        .max_height(300.0)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            if let Some(code) = &cx.export.code {
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(code)
                                            .monospace()
                                            .size(11.0)
                                            .color(theme::TEXT),
                                    )
                                    .selectable(true)
                                    .extend(),
                                );
                            } else if let Some(error) = &cx.export.error {
                                ui.add(
                                    egui::Label::new(
                                        egui::RichText::new(error)
                                            .color(theme::ERROR)
                                            .size(11.5),
                                    )
                                    .wrap(),
                                );
                            } else {
                                ui.label(theme::hint(
                                    "No preview yet — press Regenerate to build the snippet.",
                                ));
                            }
                        });
                });

            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.button("Regenerate").clicked() {
                    regenerate = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled(
                            function_valid && path_result.is_ok(),
                            widgets::primary_button("Save to file"),
                        )
                        .clicked()
                    {
                        submit = true;
                    }
                    if ui
                        .add_enabled(function_valid, egui::Button::new("Copy"))
                        .on_hover_text("Copy the generated snippet to the clipboard")
                        .clicked()
                    {
                        copy = true;
                    }
                    if ui.button("Close").clicked() {
                        close = true;
                    }
                    if cx.export.copied {
                        ui.label(
                            egui::RichText::new("Copied to clipboard")
                                .color(theme::SUCCESS)
                                .size(11.0),
                        );
                    }
                });
            });
        });

    if regenerate {
        cx.export.regenerate(cx.session.doc());
    }
    if copy {
        cx.export.copied = true;
        actions.push(Action::CopyExport(cx.export.format));
    }
    if submit {
        let function_valid = valid_function_name(&cx.export.function_name);
        match resolve_export_path(project, &cx.export.path) {
            Ok(path) if function_valid => {
                actions.push(Action::ExportTo {
                    format: cx.export.format,
                    path,
                });
            }
            _ => state.export_attempted = true,
        }
    }
    if modal.should_close() || close {
        cx.export.dialog_open = false;
        state.export_was_open = false;
        state.export_focus_pending = false;
        state.export_attempted = false;
    }
}

// ---------------------------------------------------------------------------
// Unsaved changes
// ---------------------------------------------------------------------------

fn unsaved_changes_dialog(
    ctx: &egui::Context,
    cx: &mut EditorContext<'_>,
    state: &mut DialogsState,
    actions: &mut Vec<Action>,
) {
    if !state.confirm_quit_open {
        return;
    }
    let scene_name = cx.session.doc().name.clone();
    let dirty = cx.session.is_dirty();
    let mut quit = false;
    let mut close = false;
    let modal = egui::Modal::new(modal_id("unsaved"))
        .area(dialog_area("unsaved"))
        .frame(dialog_frame(ctx))
        .show(ctx, |ui| {
            ui.set_width(470.0);
            title_row(ui, "Unsaved changes", "");
            ui.add(
                egui::Label::new(
                    egui::RichText::new(format!(
                        "“{scene_name}” has changes that have not been saved."
                    ))
                    .size(13.0)
                    .color(theme::TEXT),
                )
                .wrap(),
            );
            if !dirty {
                ui.label(theme::hint("The scene is currently marked as saved."));
            }
            ui.add_space(6.0);
            egui::Frame::new()
                .fill(theme::PANEL_ALT)
                .stroke(egui::Stroke::new(1.0_f32, theme::BORDER))
                .corner_radius(egui::CornerRadius::same(5))
                .inner_margin(egui::Margin::symmetric(9, 7))
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(
                                "Save first with Ctrl+S (or File → Save as…), then quit again. This dialog never saves silently.",
                            )
                            .size(11.0)
                            .color(theme::MUTED),
                        )
                        .wrap(),
                    );
                });
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() {
                    close = true;
                }
                if ui.add(widgets::danger_button("Quit without saving")).clicked() {
                    quit = true;
                }
            });
        });

    if quit {
        state.confirm_quit_open = false;
        actions.push(Action::QuitNow);
    }
    if modal.should_close() || close {
        state.confirm_quit_open = false;
    }
}

// ---------------------------------------------------------------------------
// Shortcuts
// ---------------------------------------------------------------------------

struct ShortcutGroup {
    title: &'static str,
    entries: &'static [(&'static str, &'static str)],
}

const SHORTCUT_GROUPS: &[ShortcutGroup] = &[
    ShortcutGroup {
        title: "File",
        entries: &[
            ("Ctrl+S", "Save scene"),
            ("Ctrl+Shift+S", "Save scene as…"),
            ("Ctrl+O", "Open project"),
            ("Ctrl+E", "Export BSN"),
            ("F1", "Keyboard shortcuts"),
        ],
    },
    ShortcutGroup {
        title: "Edit",
        entries: &[
            ("Ctrl+Z", "Undo"),
            ("Ctrl+Shift+Z", "Redo"),
            ("Ctrl+Y", "Redo (alternate)"),
            ("Ctrl+D", "Duplicate selection"),
            ("Delete", "Delete selection"),
            ("Ctrl+K", "Command palette"),
        ],
    },
    ShortcutGroup {
        title: "View",
        entries: &[
            ("2", "2D viewport"),
            ("3", "3D viewport"),
            ("F", "Fit view"),
            ("G", "Toggle grid"),
            ("Esc", "Close palette or dialog"),
        ],
    },
    ShortcutGroup {
        title: "Navigation",
        entries: &[
            ("Wheel", "Zoom the viewport"),
            ("Middle drag", "Pan (2D) / orbit (3D)"),
            ("Space + drag", "Pan the 2D viewport"),
            ("Shift + middle drag", "Pan the 3D viewport"),
            ("Alt + drag", "Orbit the 3D viewport"),
        ],
    },
];

fn shortcuts_dialog(ctx: &egui::Context, state: &mut DialogsState) {
    if !state.shortcuts_open {
        return;
    }
    let modal = egui::Modal::new(modal_id("shortcuts"))
        .area(dialog_area("shortcuts"))
        .frame(dialog_frame(ctx))
        .show(ctx, |ui| {
            ui.set_width(680.0);
            title_row(ui, "Keyboard shortcuts", "Work faster in Bevy Forge.");
            egui::ScrollArea::vertical()
                .max_height(470.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.columns(2, |columns| {
                        for (index, group) in SHORTCUT_GROUPS.iter().enumerate() {
                            let column = if index < 2 { 0 } else { 1 };
                            shortcut_group(&mut columns[column], group);
                        }
                    });
                });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button("Close").clicked() {
                    ui.close();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    widgets::kbd(ui, "Esc");
                    ui.label(egui::RichText::new("close").size(10.5).color(theme::FAINT));
                });
            });
        });
    if modal.should_close() {
        state.shortcuts_open = false;
    }
}

fn shortcut_group(ui: &mut egui::Ui, group: &ShortcutGroup) {
    widgets::section_label(ui, group.title);
    egui::Grid::new(("shortcuts", group.title))
        .num_columns(2)
        .spacing([16.0, 4.0])
        .show(ui, |ui| {
            for (keys, description) in group.entries {
                widgets::kbd(ui, keys);
                ui.label(
                    egui::RichText::new(*description)
                        .size(12.0)
                        .color(theme::TEXT),
                );
                ui.end_row();
            }
        });
    ui.add_space(8.0);
}

// ---------------------------------------------------------------------------
// About
// ---------------------------------------------------------------------------

fn about_dialog(ctx: &egui::Context, state: &mut DialogsState) {
    if !state.about_open {
        return;
    }
    let modal = egui::Modal::new(modal_id("about"))
        .area(dialog_area("about"))
        .frame(dialog_frame(ctx))
        .show(ctx, |ui| {
            ui.set_width(480.0);
            title_row(ui, "About", "");
            ui.horizontal(|ui| {
                diamond_mark(ui, 26.0, theme::ACCENT);
                ui.add_space(2.0);
                ui.vertical(|ui| {
                    ui.label(
                        egui::RichText::new("Bevy Forge")
                            .size(24.0)
                            .strong()
                            .color(theme::TEXT),
                    );
                    ui.label(
                        egui::RichText::new(format!("version {}", env!("CARGO_PKG_VERSION")))
                            .size(11.0)
                            .color(theme::FAINT),
                    );
                });
            });
            ui.add_space(6.0);
            ui.add(
                egui::Label::new(
                    egui::RichText::new(
                        "A visual scene editor for the Bevy engine. Arrange 2D and 3D scenes, edit components, then export paste-ready BSN (Bevy 0.20) or Rust code.",
                    )
                    .size(12.5)
                    .color(theme::MUTED),
                )
                .wrap(),
            );
            ui.add_space(10.0);
            egui::Grid::new("about_facts")
                .num_columns(2)
                .spacing([18.0, 5.0])
                .show(ui, |ui| {
                    for (label, value) in [
                        ("Bevy target", "0.20 · BSN scene notation"),
                        ("License", "MIT OR Apache-2.0"),
                        ("Editor UI", "egui / eframe 0.32"),
                        ("Scene format", ".forge.ron (RON)"),
                    ] {
                        ui.label(theme::hint(label));
                        ui.label(
                            egui::RichText::new(value)
                                .size(12.0)
                                .color(theme::TEXT),
                        );
                        ui.end_row();
                    }
                });
            ui.add_space(8.0);
            egui::Frame::new()
                .fill(theme::PANEL_ALT)
                .stroke(egui::Stroke::new(1.0_f32, theme::BORDER))
                .corner_radius(egui::CornerRadius::same(5))
                .inner_margin(egui::Margin::symmetric(9, 7))
                .show(ui, |ui| {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(
                                "BSN scenes are Rust code in Bevy 0.20: paste generated snippets into your game and build them with `bsn!` / `bsn_list!`. The editor itself has no Bevy dependency.",
                            )
                            .size(11.0)
                            .color(theme::MUTED),
                        )
                        .wrap(),
                    );
                });
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if ui.button("Close").clicked() {
                    ui.close();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(
                        egui::RichText::new("Made for the Bevy community")
                            .size(11.0)
                            .color(theme::ACCENT),
                    );
                });
            });
        });
    if modal.should_close() {
        state.about_open = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_project() -> Project {
        Project {
            root: PathBuf::from("/tmp/forge-project"),
            name: "forge-project".into(),
            assets_dir: PathBuf::from("/tmp/forge-project/assets"),
            bevy_version: Some("0.20".into()),
        }
    }

    #[test]
    fn scene_extension_is_appended_or_normalised() {
        assert_eq!(
            normalize_scene_path("scenes/level").unwrap(),
            "scenes/level.forge.ron"
        );
        assert_eq!(
            normalize_scene_path("scenes/level.ron").unwrap(),
            "scenes/level.forge.ron"
        );
        assert_eq!(
            normalize_scene_path("scenes/level.forge.ron").unwrap(),
            "scenes/level.forge.ron"
        );
        assert!(normalize_scene_path("   ").is_err());
        assert!(normalize_scene_path("scenes/").is_err());
        assert_eq!(
            normalize_scene_path("\"scenes/quoted\"").unwrap(),
            "scenes/quoted.forge.ron"
        );
    }

    #[test]
    fn export_extension_is_enforced() {
        assert_eq!(
            normalize_export_path("export/scene").unwrap(),
            "export/scene.rs"
        );
        assert_eq!(
            normalize_export_path("export/scene.rs").unwrap(),
            "export/scene.rs"
        );
        assert!(normalize_export_path("").is_err());
        assert!(normalize_export_path("export/").is_err());
    }

    #[test]
    fn save_path_requires_a_project() {
        let error = resolve_save_path(None, "scenes/a.forge.ron").unwrap_err();
        assert!(error.contains("Open a Bevy project"));
    }

    #[test]
    fn save_path_resolves_inside_project() {
        let project = test_project();
        let resolved = resolve_save_path(Some(&project), "scenes/a").unwrap();
        assert_eq!(
            resolved,
            PathBuf::from("/tmp/forge-project/scenes/a.forge.ron")
        );
        let absolute = resolve_save_path(
            Some(&project),
            "/tmp/forge-project/scenes/absolute.forge.ron",
        )
        .unwrap();
        assert_eq!(
            absolute,
            PathBuf::from("/tmp/forge-project/scenes/absolute.forge.ron")
        );
    }

    #[test]
    fn save_path_rejects_paths_outside_project() {
        let project = test_project();
        assert!(resolve_save_path(Some(&project), "/tmp/elsewhere/a.forge.ron").is_err());
        assert!(resolve_save_path(Some(&project), "../escape.forge.ron").is_err());
        assert!(resolve_save_path(Some(&project), "scenes/../../escape.forge.ron").is_err());
    }

    #[test]
    fn open_scene_paths_are_project_relative() {
        let project = test_project();
        assert_eq!(
            resolve_open_scene_path(Some(&project), "garden").unwrap(),
            PathBuf::from("/tmp/forge-project/scenes/garden.forge.ron")
        );
        assert_eq!(
            resolve_open_scene_path(Some(&project), "scenes/garden").unwrap(),
            PathBuf::from("/tmp/forge-project/scenes/garden.forge.ron")
        );
        assert!(resolve_open_scene_path(None, "garden").is_err());
    }

    #[test]
    fn project_input_is_validated_and_tilde_expanded() {
        assert!(validate_project_input("").is_err());
        assert!(validate_project_input("   ").is_err());
        assert_eq!(
            validate_project_input("  /tmp/game  ").unwrap(),
            PathBuf::from("/tmp/game")
        );
        assert_eq!(
            expand_tilde_with("~/games/demo", Some(Path::new("/home/emil"))),
            PathBuf::from("/home/emil/games/demo")
        );
        assert_eq!(
            expand_tilde_with("/tmp/game", Some(Path::new("/home/emil"))),
            PathBuf::from("/tmp/game")
        );
        assert_eq!(
            expand_tilde_with("~", Some(Path::new("/home/emil"))),
            PathBuf::from("/home/emil")
        );
    }

    #[test]
    fn export_paths_are_resolved_against_the_project() {
        let project = test_project();
        assert_eq!(
            resolve_export_path(Some(&project), "export/scene").unwrap(),
            PathBuf::from("/tmp/forge-project/export/scene.rs")
        );
        assert_eq!(
            resolve_export_path(None, "export/scene").unwrap(),
            PathBuf::from("export/scene.rs")
        );
        assert!(resolve_export_path(Some(&project), "").is_err());
    }

    #[test]
    fn function_name_validation_matches_rust_identifiers() {
        assert!(valid_function_name("scene"));
        assert!(valid_function_name("_spawn_garden2"));
        assert!(!valid_function_name(""));
        assert!(!valid_function_name("2scene"));
        assert!(!valid_function_name("my scene"));
        assert!(valid_function_name("  scene  "));
    }

    #[test]
    fn scene_names_drop_the_extension() {
        assert_eq!(
            scene_name(Path::new("/tmp/forge/scenes/garden.forge.ron")),
            "garden"
        );
        assert_eq!(
            scene_name(Path::new("/tmp/forge/scenes/other.ron")),
            "other.ron"
        );
    }

    #[test]
    fn opening_flag_detects_transitions() {
        let mut was_open = false;
        assert!(opening(true, &mut was_open));
        assert!(!opening(true, &mut was_open));
        assert!(!opening(false, &mut was_open));
        assert!(opening(true, &mut was_open));
    }
}
