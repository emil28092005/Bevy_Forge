//! Command palette (Ctrl+K): fuzzy command search with keyboard navigation.
//!
//! The palette only emits [`Action`]s; `app.rs` owns the actual behaviour. Commands
//! that cannot run in the current state (undo with no history, delete with no
//! selection, …) stay visible but are rendered as disabled.

use bevy_forge_core::{ExportFormat, Project, ProjectTemplate, Session};

use crate::action::Action;
use crate::state::{EditorContext, Selection, ViewMode};
use crate::theme;
use crate::widgets;

/// Maximum number of command rows visible before the list scrolls.
const MAX_VISIBLE_ROWS: usize = 10;
/// Height of a single command row, in points.
const ROW_HEIGHT: f32 = 32.0;

#[derive(Default)]
pub struct PaletteState {
    pub open: bool,
    pub query: String,
    pub selected: usize,
    /// Set once focus has been requested for the current opening.
    pub focus_requested: bool,
    /// Scroll the selected row into view on the next list pass.
    pub scroll_to_selected: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Category {
    File,
    Edit,
    View,
    Help,
}

impl Category {
    fn label(self) -> &'static str {
        match self {
            Self::File => "FILE",
            Self::Edit => "EDIT",
            Self::View => "VIEW",
            Self::Help => "HELP",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CommandId {
    NewEmptyScene,
    New2dScene,
    New3dScene,
    OpenProject,
    OpenScene,
    Save,
    SaveAs,
    ExportBsn,
    ExportRust,
    CopyBsn,
    ToggleBothPanels,
    ToggleHierarchy,
    ToggleInspector,
    Undo,
    Redo,
    Duplicate,
    Delete,
    FitView,
    ToggleGrid,
    ToggleSnap,
    ToggleAssets,
    View2d,
    View3d,
    Shortcuts,
    About,
    Quit,
}

#[derive(Clone, Copy, Debug)]
struct CommandSpec {
    id: CommandId,
    label: &'static str,
    category: Category,
    shortcut: Option<&'static str>,
    hint: &'static str,
}

const COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        id: CommandId::NewEmptyScene,
        label: "New empty scene",
        category: Category::File,
        shortcut: None,
        hint: "Start a blank scene with no entities.",
    },
    CommandSpec {
        id: CommandId::New2dScene,
        label: "New 2D scene",
        category: Category::File,
        shortcut: None,
        hint: "Create a 2D starter with a camera and sprites.",
    },
    CommandSpec {
        id: CommandId::New3dScene,
        label: "New 3D scene",
        category: Category::File,
        shortcut: None,
        hint: "Create a 3D starter with a camera, light and primitives.",
    },
    CommandSpec {
        id: CommandId::OpenProject,
        label: "Open project…",
        category: Category::File,
        shortcut: Some("Ctrl+O"),
        hint: "Open a Bevy project folder (Cargo.toml with a bevy dependency).",
    },
    CommandSpec {
        id: CommandId::OpenScene,
        label: "Open scene…",
        category: Category::File,
        shortcut: None,
        hint: "Pick one of the .forge.ron scenes in the current project.",
    },
    CommandSpec {
        id: CommandId::Save,
        label: "Save scene",
        category: Category::File,
        shortcut: Some("Ctrl+S"),
        hint: "Save the current scene into the project's scenes/ folder.",
    },
    CommandSpec {
        id: CommandId::SaveAs,
        label: "Save scene as…",
        category: Category::File,
        shortcut: Some("Ctrl+Shift+S"),
        hint: "Choose a path for the scene file.",
    },
    CommandSpec {
        id: CommandId::ExportBsn,
        label: "Export BSN…",
        category: Category::File,
        shortcut: Some("Ctrl+E"),
        hint: "Generate Bevy 0.20 BSN Rust code and copy or save it.",
    },
    CommandSpec {
        id: CommandId::ExportRust,
        label: "Export Rust…",
        category: Category::File,
        shortcut: None,
        hint: "Generate imperative Commands::spawn code.",
    },
    CommandSpec {
        id: CommandId::CopyBsn,
        label: "Copy BSN to clipboard",
        category: Category::File,
        shortcut: None,
        hint: "Copy the generated BSN snippet without opening the export dialog.",
    },
    CommandSpec {
        id: CommandId::Quit,
        label: "Quit Bevy Forge",
        category: Category::File,
        shortcut: None,
        hint: "Close the editor. Unsaved changes ask first.",
    },
    CommandSpec {
        id: CommandId::Undo,
        label: "Undo",
        category: Category::Edit,
        shortcut: Some("Ctrl+Z"),
        hint: "Revert the last scene edit.",
    },
    CommandSpec {
        id: CommandId::Redo,
        label: "Redo",
        category: Category::Edit,
        shortcut: Some("Ctrl+Shift+Z"),
        hint: "Reapply the last undone edit.",
    },
    CommandSpec {
        id: CommandId::Duplicate,
        label: "Duplicate selection",
        category: Category::Edit,
        shortcut: Some("Ctrl+D"),
        hint: "Deep-copy the selected entities.",
    },
    CommandSpec {
        id: CommandId::Delete,
        label: "Delete selection",
        category: Category::Edit,
        shortcut: Some("Del"),
        hint: "Remove the selected entities and their children.",
    },
    CommandSpec {
        id: CommandId::ToggleBothPanels,
        label: "Toggle both side panels",
        category: Category::View,
        shortcut: None,
        hint: "Show or hide the hierarchy and inspector together.",
    },
    CommandSpec {
        id: CommandId::ToggleHierarchy,
        label: "Toggle hierarchy panel",
        category: Category::View,
        shortcut: None,
        hint: "Show or hide the scene hierarchy on the left.",
    },
    CommandSpec {
        id: CommandId::ToggleInspector,
        label: "Toggle inspector panel",
        category: Category::View,
        shortcut: None,
        hint: "Show or hide the inspector on the right.",
    },
    CommandSpec {
        id: CommandId::FitView,
        label: "Fit view",
        category: Category::View,
        shortcut: Some("F"),
        hint: "Frame the scene content in the active viewport.",
    },
    CommandSpec {
        id: CommandId::ToggleGrid,
        label: "Toggle grid",
        category: Category::View,
        shortcut: Some("G"),
        hint: "Show or hide the viewport grid.",
    },
    CommandSpec {
        id: CommandId::ToggleSnap,
        label: "Toggle snap to grid",
        category: Category::View,
        shortcut: None,
        hint: "Snap transforms to the grid while dragging.",
    },
    CommandSpec {
        id: CommandId::ToggleAssets,
        label: "Toggle asset browser",
        category: Category::View,
        shortcut: None,
        hint: "Show or hide the asset browser panel.",
    },
    CommandSpec {
        id: CommandId::View2d,
        label: "Switch to 2D view",
        category: Category::View,
        shortcut: Some("2"),
        hint: "Use the orthographic 2D viewport.",
    },
    CommandSpec {
        id: CommandId::View3d,
        label: "Switch to 3D view",
        category: Category::View,
        shortcut: Some("3"),
        hint: "Use the 3D viewport with orbit controls.",
    },
    CommandSpec {
        id: CommandId::Shortcuts,
        label: "Keyboard shortcuts",
        category: Category::Help,
        shortcut: Some("F1"),
        hint: "Show every keyboard and mouse shortcut.",
    },
    CommandSpec {
        id: CommandId::About,
        label: "About Bevy Forge",
        category: Category::Help,
        shortcut: None,
        hint: "Version and project information.",
    },
];

/// Render the palette when open and return the commands chosen this frame.
pub fn show(
    ctx: &egui::Context,
    cx: &mut EditorContext<'_>,
    state: &mut PaletteState,
) -> Vec<Action> {
    if !state.open {
        // Never hold keyboard focus while closed.
        state.focus_requested = false;
        state.scroll_to_selected = false;
        return Vec::new();
    }

    let mut actions = Vec::new();
    let matches = filter_commands(&state.query);
    if matches.is_empty() {
        state.selected = 0;
    } else if state.selected >= matches.len() {
        state.selected = matches.len() - 1;
    }

    let id = egui::Id::new("forge_command_palette");
    let area =
        egui::Modal::default_area(id).anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 96.0));
    let mut executed = false;

    let modal = egui::Modal::new(id)
        .area(area)
        .frame(dialog_frame(ctx))
        .backdrop_color(egui::Color32::from_black_alpha(150))
        .show(ctx, |ui| {
            ui.set_width(520.0);
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("Command palette")
                        .size(14.0)
                        .strong()
                        .color(theme::TEXT),
                );
                ui.label(
                    egui::RichText::new("Bevy Forge")
                        .size(10.5)
                        .color(theme::FAINT),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    widgets::kbd(ui, "Esc");
                    ui.label(egui::RichText::new("close").size(10.5).color(theme::FAINT));
                });
            });
            ui.add_space(6.0);

            let search = ui.add(
                egui::TextEdit::singleline(&mut state.query)
                    .id_salt("forge_palette_query")
                    .hint_text("Search commands…")
                    .desired_width(f32::INFINITY)
                    .font(egui::TextStyle::Body)
                    .margin(egui::Margin::symmetric(8, 6)),
            );
            if !state.focus_requested {
                search.request_focus();
                state.focus_requested = true;
            }
            // Arrow keys and Enter are only handled while the palette owns the
            // keyboard, so the palette can never steal keys from another field.
            let owns_keyboard =
                search.has_focus() || search.lost_focus() || !ctx.wants_keyboard_input();
            if owns_keyboard {
                let down = ctx.input_mut(|input| {
                    input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown)
                });
                let up = ctx.input_mut(|input| {
                    input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp)
                });
                if down || up {
                    state.selected = step_selection(state.selected, matches.len(), down);
                    state.scroll_to_selected = true;
                }
                if ctx.input(|input| input.key_pressed(egui::Key::Enter)) {
                    if let Some(&command_index) = matches.get(state.selected) {
                        let command = &COMMANDS[command_index];
                        if command_enabled(command.id, cx.session, cx.project, &cx.ui.selection) {
                            actions.extend(command_actions(command.id));
                            executed = true;
                        }
                    }
                }
            }

            ui.add_space(4.0);
            ui.separator();

            if matches.is_empty() {
                widgets::empty_state(
                    ui,
                    "No commands match",
                    "Try “save”, “export”, “2D”, “undo” or “about”.",
                );
            } else {
                egui::ScrollArea::vertical()
                    .max_height(ROW_HEIGHT * MAX_VISIBLE_ROWS as f32)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        // Rows carry their own height; avoid gaps so exactly
                        // MAX_VISIBLE_ROWS rows fit in the scroll viewport.
                        ui.spacing_mut().item_spacing.y = 0.0;
                        for (visible_index, &command_index) in matches.iter().enumerate() {
                            let command = &COMMANDS[command_index];
                            let enabled = command_enabled(
                                command.id,
                                cx.session,
                                cx.project,
                                &cx.ui.selection,
                            );
                            let selected = visible_index == state.selected;
                            let response = command_row(ui, command, selected, enabled);
                            if selected && state.scroll_to_selected {
                                response.scroll_to_me(Some(egui::Align::Center));
                                state.scroll_to_selected = false;
                            }
                            if response.clicked() && enabled {
                                state.selected = visible_index;
                                actions.extend(command_actions(command.id));
                                executed = true;
                            }
                        }
                    });
            }

            ui.add_space(2.0);
            ui.separator();
            ui.horizontal(|ui| {
                let hint = matches
                    .get(state.selected)
                    .map(|&index| COMMANDS[index].hint)
                    .unwrap_or("Type to filter commands.");
                ui.label(egui::RichText::new(hint).size(10.5).color(theme::FAINT));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    widgets::kbd(ui, "Enter");
                    ui.label(egui::RichText::new("run").size(10.5).color(theme::FAINT));
                    widgets::kbd(ui, "Up/Down");
                    ui.label(
                        egui::RichText::new("navigate")
                            .size(10.5)
                            .color(theme::FAINT),
                    );
                });
            });
        });

    if executed || modal.should_close() {
        state.open = false;
        state.focus_requested = false;
        state.scroll_to_selected = false;
    }
    actions
}

fn dialog_frame(ctx: &egui::Context) -> egui::Frame {
    egui::Frame::popup(&ctx.style())
        .fill(theme::PANEL)
        .stroke(egui::Stroke::new(1.0_f32, theme::BORDER))
        .corner_radius(egui::CornerRadius::same(10))
        .inner_margin(egui::Margin::symmetric(16, 14))
}

/// Move the selection by one row, wrapping around the ends.
fn step_selection(selected: usize, len: usize, down: bool) -> usize {
    if len == 0 {
        return 0;
    }
    if down {
        if selected + 1 >= len {
            0
        } else {
            selected + 1
        }
    } else if selected == 0 {
        len - 1
    } else {
        selected - 1
    }
}

/// Whether a command can run in the current editor state.
fn command_enabled(
    id: CommandId,
    session: &Session,
    project: Option<&Project>,
    selection: &Selection,
) -> bool {
    match id {
        CommandId::Undo => session.can_undo(),
        CommandId::Redo => session.can_redo(),
        CommandId::Duplicate | CommandId::Delete => !selection.is_empty(),
        CommandId::OpenScene => project.is_some(),
        _ => true,
    }
}

/// Actions produced by executing a command. Most commands map to one action;
/// "Toggle both side panels" is the exception.
fn command_actions(id: CommandId) -> Vec<Action> {
    match id {
        CommandId::NewEmptyScene => vec![Action::NewScene(ProjectTemplate::Empty)],
        CommandId::New2dScene => vec![Action::NewScene(ProjectTemplate::TwoD)],
        CommandId::New3dScene => vec![Action::NewScene(ProjectTemplate::ThreeD)],
        CommandId::OpenProject => vec![Action::OpenProjectDialog],
        CommandId::OpenScene => vec![Action::OpenSceneDialog],
        CommandId::Save => vec![Action::Save],
        CommandId::SaveAs => vec![Action::OpenSaveAsDialog],
        CommandId::ExportBsn => vec![Action::OpenExportDialog(ExportFormat::Bsn)],
        CommandId::ExportRust => vec![Action::OpenExportDialog(ExportFormat::Rust)],
        CommandId::CopyBsn => vec![Action::CopyExport(ExportFormat::Bsn)],
        CommandId::ToggleBothPanels => {
            vec![Action::ToggleLeftPanel, Action::ToggleRightPanel]
        }
        CommandId::ToggleHierarchy => vec![Action::ToggleLeftPanel],
        CommandId::ToggleInspector => vec![Action::ToggleRightPanel],
        CommandId::Undo => vec![Action::Undo],
        CommandId::Redo => vec![Action::Redo],
        CommandId::Duplicate => vec![Action::DuplicateSelection],
        CommandId::Delete => vec![Action::DeleteSelection],
        CommandId::FitView => vec![Action::FitView],
        CommandId::ToggleGrid => vec![Action::ToggleGrid],
        CommandId::ToggleSnap => vec![Action::ToggleSnap],
        CommandId::ToggleAssets => vec![Action::ToggleAssets],
        CommandId::View2d => vec![Action::SetViewMode(ViewMode::TwoD)],
        CommandId::View3d => vec![Action::SetViewMode(ViewMode::ThreeD)],
        CommandId::Shortcuts => vec![Action::ShowShortcuts],
        CommandId::About => vec![Action::ShowAbout],
        CommandId::Quit => vec![Action::RequestQuit],
    }
}

/// Indices of commands matching `query`, best match first. An empty query keeps
/// the curated command order.
fn filter_commands(query: &str) -> Vec<usize> {
    let query = query.trim();
    if query.is_empty() {
        return (0..COMMANDS.len()).collect();
    }
    let mut scored: Vec<(usize, i32)> = COMMANDS
        .iter()
        .enumerate()
        .filter_map(|(index, command)| {
            command_score(command.label, query).map(|score| (index, score))
        })
        .collect();
    scored.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    scored.into_iter().map(|(index, _)| index).collect()
}

/// Score a label against a query. Substring matches always beat subsequence
/// matches; prefix and word-boundary matches get additional weight.
fn command_score(label: &str, query: &str) -> Option<i32> {
    let query = query.trim();
    if query.is_empty() {
        return Some(0);
    }
    let haystack = label.to_lowercase();
    let needle = query.to_lowercase();

    if let Some(position) = haystack.find(&needle) {
        let before = haystack[..position].chars().next_back();
        let at_start = position == 0;
        let at_boundary = at_start || before.is_some_and(|c| !c.is_alphanumeric());
        let mut score = 600 - position.min(240) as i32;
        if at_boundary {
            score += 250;
        }
        if at_start {
            score += 150;
        }
        return Some(score);
    }

    // Subsequence ("fuzzy") match.
    let mut haystack_chars = haystack.char_indices();
    let mut previous_end: Option<usize> = None;
    let mut score = 200_i32;
    for needle_char in needle.chars() {
        let mut found = None;
        for (index, haystack_char) in haystack_chars.by_ref() {
            if haystack_char == needle_char {
                found = Some(index);
                break;
            }
        }
        let index = found?;
        if let Some(previous) = previous_end {
            let gap = index.saturating_sub(previous + 1);
            score -= (gap.min(20) as i32) * 3;
            score += 2; // Reward contiguous runs.
        }
        previous_end = Some(index);
    }
    Some(score.max(1))
}

fn command_row(
    ui: &mut egui::Ui,
    command: &CommandSpec,
    selected: bool,
    enabled: bool,
) -> egui::Response {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(width, ROW_HEIGHT),
        if enabled {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        },
    );
    let hovered = enabled && response.hovered();
    let background = if selected && enabled {
        theme::ACCENT_DIM
    } else if hovered {
        theme::ELEVATED
    } else {
        egui::Color32::TRANSPARENT
    };
    let painter = ui.painter();
    let row_rect = rect.shrink2(egui::vec2(0.0, 1.0));
    if background != egui::Color32::TRANSPARENT {
        painter.rect_filled(row_rect, 5.0, background);
    }
    if selected && enabled {
        painter.rect_stroke(
            row_rect,
            5.0,
            egui::Stroke::new(1.0_f32, theme::ACCENT),
            egui::StrokeKind::Inside,
        );
    }

    let text_color = if enabled { theme::TEXT } else { theme::FAINT };
    painter.text(
        egui::pos2(rect.left() + 10.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        command.category.label(),
        egui::FontId::proportional(9.0),
        theme::FAINT,
    );
    painter.text(
        egui::pos2(rect.left() + 66.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        command.label,
        egui::FontId::proportional(13.5),
        text_color,
    );
    if let Some(shortcut) = command.shortcut {
        draw_keycap(
            painter,
            rect.right_center() - egui::vec2(10.0, 0.0),
            shortcut,
            enabled,
        );
    }

    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, command.label)
    });
    response.on_hover_text(command.hint)
}

fn draw_keycap(painter: &egui::Painter, right_center: egui::Pos2, text: &str, enabled: bool) {
    let color = if enabled { theme::MUTED } else { theme::FAINT };
    let galley = painter.layout_no_wrap(text.to_owned(), egui::FontId::monospace(10.0), color);
    let padding = egui::vec2(6.0, 2.0);
    let size = galley.size() + padding * 2.0;
    let rect = egui::Rect::from_min_size(
        egui::pos2(right_center.x - size.x, right_center.y - size.y * 0.5),
        size,
    );
    painter.rect_filled(rect, 3.0, theme::BG);
    painter.rect_stroke(
        rect,
        3.0,
        egui::Stroke::new(1.0_f32, theme::BORDER),
        egui::StrokeKind::Inside,
    );
    painter.galley(rect.min + padding, galley, color);
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_forge_core::SceneDoc;

    fn label_of(index: usize) -> &'static str {
        COMMANDS[index].label
    }

    #[test]
    fn empty_query_keeps_all_commands_in_order() {
        let all = filter_commands("");
        assert_eq!(all.len(), COMMANDS.len());
        assert_eq!(all.first().copied(), Some(0));
        assert!(all.windows(2).all(|pair| pair[0] < pair[1]));
        assert_eq!(filter_commands("   ").len(), COMMANDS.len());
    }

    #[test]
    fn prefix_match_ranks_first() {
        let matches = filter_commands("save");
        assert!(!matches.is_empty());
        assert_eq!(label_of(matches[0]), "Save scene");
        // "Save scene as…" is also a substring match and stays in the list.
        assert!(matches
            .iter()
            .any(|&index| label_of(index) == "Save scene as…"));
    }

    #[test]
    fn substring_beats_fuzzy_match() {
        // "undo" is a prefix of "Undo"; "U…n…d…o" also fuzzy-matches several labels.
        let matches = filter_commands("undo");
        assert_eq!(label_of(matches[0]), "Undo");
        let scene_search = filter_commands("ne3");
        // "New 3D scene" must fuzzy-match while "New empty scene" must not.
        assert!(scene_search
            .iter()
            .any(|&index| label_of(index) == "New 3D scene"));
        assert!(!scene_search
            .iter()
            .any(|&index| label_of(index) == "New empty scene"));
    }

    #[test]
    fn fuzzy_subsequence_matches() {
        let matches = filter_commands("oprj");
        assert!(
            matches
                .iter()
                .any(|&index| label_of(index) == "Open project…"),
            "expected a fuzzy match for Open project…, got {:?}",
            matches.iter().map(|&i| label_of(i)).collect::<Vec<_>>()
        );
    }

    #[test]
    fn unmatched_query_returns_nothing() {
        assert!(filter_commands("zzzzzz").is_empty());
        assert!(command_score("Save scene", "zzzzzz").is_none());
    }

    #[test]
    fn boundary_matches_score_above_mid_word_matches() {
        let boundary = command_score("Open scene", "scene").unwrap();
        let mid_word = command_score("Obscene thing", "scene").unwrap();
        assert!(boundary > mid_word);
    }

    #[test]
    fn selection_step_wraps() {
        assert_eq!(step_selection(0, 3, true), 1);
        assert_eq!(step_selection(2, 3, true), 0);
        assert_eq!(step_selection(0, 3, false), 2);
        assert_eq!(step_selection(1, 3, false), 0);
        assert_eq!(step_selection(0, 0, true), 0);
    }

    #[test]
    fn every_command_has_an_action_and_unique_id() {
        for (index, command) in COMMANDS.iter().enumerate() {
            assert!(!command.label.is_empty());
            assert!(!command_actions(command.id).is_empty());
            assert!(
                COMMANDS[..index].iter().all(|other| other.id != command.id),
                "duplicate command id {:?}",
                command.id
            );
        }
        assert!(COMMANDS.len() >= 20);
    }

    #[test]
    fn availability_tracks_history_and_selection() {
        let mut session = Session::new(SceneDoc::new("Test"));
        let mut selection = Selection::default();
        assert!(!command_enabled(
            CommandId::Undo,
            &session,
            None,
            &selection
        ));
        assert!(!command_enabled(
            CommandId::Delete,
            &session,
            None,
            &selection
        ));
        session.edit("Add entity", |doc| {
            doc.add_entity("Cube", None);
        });
        selection.select_only(session.doc().roots[0]);
        assert!(command_enabled(CommandId::Undo, &session, None, &selection));
        assert!(command_enabled(
            CommandId::Delete,
            &session,
            None,
            &selection
        ));
        assert!(command_enabled(
            CommandId::New2dScene,
            &session,
            None,
            &selection
        ));
        assert!(!command_enabled(
            CommandId::OpenScene,
            &session,
            None,
            &selection
        ));
    }
}
