//! Top menu bar: File, Edit, View and Help menus plus the project/scene badge.
//!
//! Menu entries only emit deferred [`Action`]s; the app owns all state changes.
//! The context is borrowed immutably, so toggles edit local copies and emit the
//! matching toggle action. Every action item closes its menu with `ui.close()`.
//!
//! Shortcut hints use [`egui::Modifiers::COMMAND`] conventions (`Ctrl` on
//! Linux/Windows, `Cmd` on macOS) and match [`crate::shortcuts`].

use bevy_forge_core::{ExportFormat, ProjectTemplate};

use crate::action::Action;
use crate::state::{EditorContext, ViewMode};
use crate::theme;
use crate::widgets;

/// Label of the platform's primary command modifier.
const COMMAND: &str = if cfg!(target_os = "macos") {
    "Cmd"
} else {
    "Ctrl"
};

pub fn show(ctx: &egui::Context, cx: &EditorContext<'_>) -> Vec<Action> {
    let mut actions = Vec::new();

    egui::TopBottomPanel::top("menu_bar")
        .exact_height(32.0)
        .frame(
            egui::Frame::new()
                .fill(theme::BG)
                .inner_margin(egui::Margin::symmetric(10, 4)),
        )
        .show(ctx, |ui| {
            egui::MenuBar::new().ui(ui, |ui| {
                ui.label(
                    egui::RichText::new("◊ Bevy Forge")
                        .color(theme::ACCENT)
                        .strong()
                        .size(14.0),
                )
                .on_hover_text("Bevy Forge — visual scene editor for Bevy 0.20 BSN");
                ui.separator();

                file_menu(ui, cx, &mut actions);
                edit_menu(ui, cx, &mut actions);
                view_menu(ui, cx, &mut actions);
                help_menu(ui, &mut actions);

                project_badge(ui, cx);
            });
        });

    actions
}

// ---------------------------------------------------------------------------
// Menus
// ---------------------------------------------------------------------------

fn file_menu(ui: &mut egui::Ui, cx: &EditorContext<'_>, actions: &mut Vec<Action>) {
    let project_open = cx.project.is_some();

    ui.menu_button("File", |ui| {
        // A click inside the "New scene" submenu closes the submenu but not the
        // File menu (egui delegates close handling to the submenu), so remember
        // to close the parent as well.
        let mut close_file_menu = false;
        ui.menu_button("New scene", |ui| {
            if item(ui, "Empty scene", "")
                .on_hover_text("A blank scene with nothing in it")
                .clicked()
            {
                actions.push(Action::NewScene(ProjectTemplate::Empty));
                ui.close();
                close_file_menu = true;
            }
            if item(ui, "2D starter", "")
                .on_hover_text("Camera, light and a sprite to build on")
                .clicked()
            {
                actions.push(Action::NewScene(ProjectTemplate::TwoD));
                ui.close();
                close_file_menu = true;
            }
            if item(ui, "3D starter", "")
                .on_hover_text("Camera, sun, ground and primitive shapes")
                .clicked()
            {
                actions.push(Action::NewScene(ProjectTemplate::ThreeD));
                ui.close();
                close_file_menu = true;
            }
        });
        if close_file_menu {
            ui.close();
        }

        ui.separator();

        if item(ui, "Open project…", &shortcut(false, "O")).clicked() {
            actions.push(Action::OpenProjectDialog);
            ui.close();
        }
        if item_enabled(ui, project_open, "Open scene…", "")
            .on_disabled_hover_text("Open a project first")
            .clicked()
        {
            actions.push(Action::OpenSceneDialog);
            ui.close();
        }

        ui.separator();

        let save = item(ui, "Save", &shortcut(false, "S"));
        let save = if project_open {
            save.on_hover_text("Save the current scene")
        } else {
            save.on_hover_text("No project open — this opens the Save as dialog")
        };
        if save.clicked() {
            actions.push(Action::Save);
            ui.close();
        }
        if item(ui, "Save as…", &shortcut(true, "S")).clicked() {
            actions.push(Action::OpenSaveAsDialog);
            ui.close();
        }

        ui.separator();

        if item_enabled(ui, project_open, "Reload assets", "")
            .on_disabled_hover_text("Open a project first")
            .clicked()
        {
            actions.push(Action::ReloadAssets);
            ui.close();
        }

        ui.separator();

        if item(ui, "Export BSN…", &shortcut(false, "E"))
            .on_hover_text("Bevy 0.20 scene notation, ready to paste into a project")
            .clicked()
        {
            actions.push(Action::OpenExportDialog(ExportFormat::Bsn));
            ui.close();
        }
        if item(ui, "Export Rust…", &shortcut(true, "E"))
            .on_hover_text("Imperative Commands::spawn code")
            .clicked()
        {
            actions.push(Action::OpenExportDialog(ExportFormat::Rust));
            ui.close();
        }
        if item(ui, "Copy BSN", "")
            .on_hover_text("Generate BSN code and copy it to the clipboard")
            .clicked()
        {
            actions.push(Action::CopyExport(ExportFormat::Bsn));
            ui.close();
        }

        ui.separator();

        if item(ui, "Quit", "").clicked() {
            actions.push(Action::RequestQuit);
            ui.close();
        }
    });
}

fn edit_menu(ui: &mut egui::Ui, cx: &EditorContext<'_>, actions: &mut Vec<Action>) {
    ui.menu_button("Edit", |ui| {
        let undo_label = match cx.session.undo_label() {
            Some(label) => format!("Undo {label}"),
            None => "Undo".to_owned(),
        };
        if item_enabled(
            ui,
            cx.session.can_undo(),
            &undo_label,
            &shortcut(false, "Z"),
        )
        .on_disabled_hover_text("Nothing to undo yet")
        .clicked()
        {
            actions.push(Action::Undo);
            ui.close();
        }

        let redo_label = match cx.session.redo_label() {
            Some(label) => format!("Redo {label}"),
            None => "Redo".to_owned(),
        };
        if item_enabled(
            ui,
            cx.session.can_redo(),
            &redo_label,
            &shortcut(false, "Y"),
        )
        .on_disabled_hover_text("Nothing to redo")
        .clicked()
        {
            actions.push(Action::Redo);
            ui.close();
        }

        ui.separator();

        let has_selection = !cx.ui.selection.is_empty();
        if item_enabled(ui, has_selection, "Duplicate", &shortcut(false, "D"))
            .on_disabled_hover_text("Select an entity first")
            .clicked()
        {
            actions.push(Action::DuplicateSelection);
            ui.close();
        }
        if item_enabled(ui, has_selection, "Delete", "Delete")
            .on_disabled_hover_text("Select an entity first")
            .clicked()
        {
            actions.push(Action::DeleteSelection);
            ui.close();
        }
    });
}

fn view_menu(ui: &mut egui::Ui, cx: &EditorContext<'_>, actions: &mut Vec<Action>) {
    ui.menu_button("View", |ui| {
        let mut mode = cx.ui.view_mode;
        let two_d = ui
            .radio_value(&mut mode, ViewMode::TwoD, "2D view")
            .on_hover_text("Switch to the 2D viewport (2)");
        let three_d = ui
            .radio_value(&mut mode, ViewMode::ThreeD, "3D view")
            .on_hover_text("Switch to the 3D viewport (3)");
        if (two_d.clicked() || three_d.clicked()) && mode != cx.ui.view_mode {
            actions.push(Action::SetViewMode(mode));
            ui.close();
        }

        ui.separator();

        let mut grid = cx.ui.show_grid;
        if ui
            .checkbox(&mut grid, "Grid")
            .on_hover_text("Show the grid (G)")
            .changed()
        {
            actions.push(Action::ToggleGrid);
            ui.close();
        }
        let mut snap = cx.ui.snap_to_grid;
        if ui
            .checkbox(&mut snap, "Snap to grid")
            .on_hover_text("Snap moves to whole grid steps")
            .changed()
        {
            actions.push(Action::ToggleSnap);
            ui.close();
        }

        ui.separator();

        let mut assets = cx.ui.show_assets;
        if ui
            .checkbox(&mut assets, "Asset browser")
            .on_hover_text(format!(
                "Toggle the asset browser ({})",
                shortcut(false, "B")
            ))
            .changed()
        {
            actions.push(Action::ToggleAssets);
            ui.close();
        }
        let mut left = cx.ui.show_left_panel;
        if ui
            .checkbox(&mut left, "Hierarchy panel")
            .on_hover_text(format!(
                "Toggle the hierarchy panel ({})",
                shortcut(true, "L")
            ))
            .changed()
        {
            actions.push(Action::ToggleLeftPanel);
            ui.close();
        }
        let mut right = cx.ui.show_right_panel;
        if ui
            .checkbox(&mut right, "Inspector panel")
            .on_hover_text("Toggle the inspector panel")
            .changed()
        {
            actions.push(Action::ToggleRightPanel);
            ui.close();
        }

        ui.separator();

        if item(ui, "Fit view", "F").clicked() {
            actions.push(Action::FitView);
            ui.close();
        }
        if item(ui, "Command palette…", &shortcut(false, "K")).clicked() {
            actions.push(Action::OpenCommandPalette);
            ui.close();
        }
    });
}

fn help_menu(ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    ui.menu_button("Help", |ui| {
        if item(ui, "Keyboard shortcuts", "F1").clicked() {
            actions.push(Action::ShowShortcuts);
            ui.close();
        }
        if item(ui, "About Bevy Forge", "").clicked() {
            actions.push(Action::ShowAbout);
            ui.close();
        }
        ui.separator();
        ui.hyperlink_to("Bevy 0.20 documentation", "https://bevy.org")
            .on_hover_text("Open bevy.org in your browser");
    });
}

// ---------------------------------------------------------------------------
// Project / scene badge on the right
// ---------------------------------------------------------------------------

fn project_badge(ui: &mut egui::Ui, cx: &EditorContext<'_>) {
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        widgets::help_marker(
            ui,
            "Ctrl+K opens the command palette · F1 lists every shortcut",
        );

        if cx.session.is_dirty() {
            ui.label(
                egui::RichText::new("• unsaved")
                    .color(theme::WARNING)
                    .size(11.0),
            )
            .on_hover_text("Unsaved changes — Ctrl+S saves the scene");
        }

        let scene = &cx.session.doc().name;
        ui.add(
            egui::Label::new(
                egui::RichText::new(shorten(scene, 36))
                    .color(theme::TEXT)
                    .size(12.0),
            )
            .truncate(),
        )
        .on_hover_text(format!("Scene: {scene}"));

        ui.separator();

        match cx.project {
            Some(project) => {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(shorten(&project.name, 24))
                            .color(theme::MUTED)
                            .size(11.5),
                    )
                    .truncate(),
                )
                .on_hover_text(format!("Project: {}", project.root.display()));
            }
            None => {
                ui.label(
                    egui::RichText::new("No project")
                        .color(theme::FAINT)
                        .size(11.0),
                )
                .on_hover_text("Open a Bevy project to save scenes, browse assets and export");
            }
        }

        ui.separator();
    });
}

// ---------------------------------------------------------------------------
// Small helpers
// ---------------------------------------------------------------------------

/// Standard menu item with a right-aligned shortcut hint.
fn item(ui: &mut egui::Ui, label: &str, shortcut_text: &str) -> egui::Response {
    let button = egui::Button::new(label);
    let button = if shortcut_text.is_empty() {
        button
    } else {
        button.shortcut_text(shortcut_text)
    };
    ui.add(button)
}

/// Menu item that can be greyed out, with an explanation on hover.
fn item_enabled(
    ui: &mut egui::Ui,
    enabled: bool,
    label: &str,
    shortcut_text: &str,
) -> egui::Response {
    let button = egui::Button::new(label);
    let button = if shortcut_text.is_empty() {
        button
    } else {
        button.shortcut_text(shortcut_text)
    };
    ui.add_enabled(enabled, button)
}

/// `Ctrl+Z`-style hint for the menu (with `Shift` when requested).
fn shortcut(shift: bool, key: &str) -> String {
    if shift {
        format!("{COMMAND}+Shift+{key}")
    } else {
        format!("{COMMAND}+{key}")
    }
}

/// Elide the middle of a long scene/project name so both ends stay readable.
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{ExportState, UiState};
    use crate::texture_cache::TextureCache;
    use crate::toast::Toasts;
    use bevy_forge_core::{AssetIndex, SceneDoc, Session};

    #[test]
    fn shortcut_hints_use_the_platform_command_key() {
        assert_eq!(shortcut(false, "S"), format!("{COMMAND}+S"));
        assert_eq!(shortcut(true, "S"), format!("{COMMAND}+Shift+S"));
        assert!(shortcut(false, "Z").ends_with('Z'));
    }

    #[test]
    fn scene_names_are_shortened_in_the_middle() {
        assert_eq!(shorten("garden", 20), "garden");
        assert_eq!(shorten("abcdefghij", 6), "ab…hij");
        assert_eq!(
            shorten("Édition — jardin.forge.ron", 14).chars().count(),
            14
        );
    }

    #[test]
    fn menu_draws_headlessly_without_a_project() {
        let ctx = egui::Context::default();
        theme::apply(&ctx);

        let mut session = Session::new(SceneDoc::new("Untitled"));
        let assets = AssetIndex::default();
        let mut textures = TextureCache::new();
        let mut ui_state = UiState::default();
        let mut toasts = Toasts::new();
        let mut export = ExportState::default();
        let mut actions = Vec::new();

        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1440.0, 900.0),
            )),
            ..Default::default()
        };
        let _ = ctx.run(raw_input, |ctx| {
            let cx = EditorContext {
                session: &mut session,
                project: None,
                assets: &assets,
                textures: &mut textures,
                ui: &mut ui_state,
                toasts: &mut toasts,
                export: &mut export,
            };
            actions = show(ctx, &cx);
        });

        assert!(actions.is_empty(), "opening the menu bar emits no action");
    }
}
