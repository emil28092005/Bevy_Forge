//! Global keyboard shortcuts.
//!
//! [`handle`] runs once per frame before the panels are drawn, turns key presses
//! into deferred [`Action`]s and consumes the matching events so nothing else
//! reacts to the same press. Two rules keep this predictable:
//!
//! * A focused text field (inline rename, search boxes, the command palette,
//!   dialogs) owns the keyboard: no shortcut fires while
//!   [`egui::Context::wants_keyboard_input`] is true. This also leaves `Escape`
//!   to the widget that has focus.
//! * Modifiers must match exactly. egui's `consume_key` deliberately ignores
//!   extra Shift/Alt modifiers, so `Ctrl+Shift+S` would otherwise count as
//!   `Ctrl+S`. The mapping below inspects key events and uses
//!   [`egui::Modifiers::matches_exact`] instead.
//!
//! Clearing the selection with `Escape` is a focus-local action owned by the
//! viewport that has the canvas focused: the frozen [`Action`] enum has no
//! clear-selection variant, and a global handler must not consume `Escape` from
//! the widgets that do own it.

use bevy_forge_core::{ExportFormat, Session};

use crate::action::Action;
use crate::state::ViewMode;

/// Human-readable shortcut reference shared with Help → Keyboard shortcuts.
///
/// `Ctrl` is `Cmd` on macOS: shortcuts are matched with
/// [`egui::Modifiers::COMMAND`], which maps to the platform convention.
pub const SHORTCUT_REFERENCE: &[(&str, &str)] = &[
    ("Ctrl+S", "Save the current scene"),
    ("Ctrl+Shift+S", "Save the scene as…"),
    ("Ctrl+O", "Open a project…"),
    ("Ctrl+K", "Command palette"),
    ("F1", "Keyboard shortcut reference"),
    ("Ctrl+Z", "Undo"),
    ("Ctrl+Shift+Z / Ctrl+Y", "Redo"),
    ("Ctrl+D", "Duplicate the selection"),
    ("Delete", "Delete the selection"),
    ("Ctrl+E", "Export BSN scene"),
    ("Ctrl+Shift+E", "Export imperative Rust"),
    ("F", "Fit the active viewport"),
    ("G", "Toggle the grid"),
    ("2 / 3", "Switch to the 2D / 3D viewport"),
    ("Ctrl+B", "Toggle the asset browser"),
    ("Ctrl+Shift+L", "Toggle the hierarchy panel"),
    ("Esc", "Clear the selection when the viewport has focus"),
];

/// Map one key press to the action it should emit.
///
/// Pure: no input state, no session and no UI. `modifiers` must match a binding
/// exactly, so `Ctrl+Alt+S` or `Shift+2` do not trigger the plain bindings.
/// Whether undo/redo are currently possible is checked by [`handle`], not here.
pub fn action_for(key: egui::Key, modifiers: egui::Modifiers) -> Option<Action> {
    use egui::{Key, Modifiers};

    // Keep the more specific binding first: `matches_exact` rejects extra
    // modifiers, so `Ctrl+Shift+Z` can never fall through to plain `Ctrl+Z`.
    match key {
        Key::S if modifiers.matches_exact(Modifiers::COMMAND | Modifiers::SHIFT) => {
            Some(Action::OpenSaveAsDialog)
        }
        Key::S if modifiers.matches_exact(Modifiers::COMMAND) => Some(Action::Save),
        Key::O if modifiers.matches_exact(Modifiers::COMMAND) => Some(Action::OpenProjectDialog),
        Key::K if modifiers.matches_exact(Modifiers::COMMAND) => Some(Action::OpenCommandPalette),
        Key::Z if modifiers.matches_exact(Modifiers::COMMAND | Modifiers::SHIFT) => {
            Some(Action::Redo)
        }
        Key::Z if modifiers.matches_exact(Modifiers::COMMAND) => Some(Action::Undo),
        Key::Y if modifiers.matches_exact(Modifiers::COMMAND) => Some(Action::Redo),
        Key::D if modifiers.matches_exact(Modifiers::COMMAND) => Some(Action::DuplicateSelection),
        Key::E if modifiers.matches_exact(Modifiers::COMMAND | Modifiers::SHIFT) => {
            Some(Action::OpenExportDialog(ExportFormat::Rust))
        }
        Key::E if modifiers.matches_exact(Modifiers::COMMAND) => {
            Some(Action::OpenExportDialog(ExportFormat::Bsn))
        }
        Key::B if modifiers.matches_exact(Modifiers::COMMAND) => Some(Action::ToggleAssets),
        Key::L if modifiers.matches_exact(Modifiers::COMMAND | Modifiers::SHIFT) => {
            Some(Action::ToggleLeftPanel)
        }

        // Plain keys: no modifier at all (Shift+2 must not switch viewports).
        Key::F1 if modifiers.matches_exact(Modifiers::NONE) => Some(Action::ShowShortcuts),
        Key::F if modifiers.matches_exact(Modifiers::NONE) => Some(Action::FitView),
        Key::G if modifiers.matches_exact(Modifiers::NONE) => Some(Action::ToggleGrid),
        Key::Delete if modifiers.matches_exact(Modifiers::NONE) => Some(Action::DeleteSelection),
        Key::Num2 if modifiers.matches_exact(Modifiers::NONE) => {
            Some(Action::SetViewMode(ViewMode::TwoD))
        }
        Key::Num3 if modifiers.matches_exact(Modifiers::NONE) => {
            Some(Action::SetViewMode(ViewMode::ThreeD))
        }
        _ => None,
    }
}

/// Translate keyboard input into at most one action per binding per frame.
pub fn handle(ctx: &egui::Context, session: &Session) -> Vec<Action> {
    // Never steal keys from a focused text field (rename, search, palette,
    // dialogs): the widget gets its own Ctrl+Z/Delete/Escape handling.
    if ctx.wants_keyboard_input() {
        return Vec::new();
    }

    let mut actions = Vec::new();
    ctx.input_mut(|input| take_shortcut_events(input, session, &mut actions));
    actions
}

/// Remove matching key events from `input` and record their actions.
///
/// Events are consumed even when the action is currently disabled (no undo
/// history, no redo history) so a disabled shortcut never leaks into a panel.
fn take_shortcut_events(
    input: &mut egui::InputState,
    session: &Session,
    actions: &mut Vec<Action>,
) {
    input.events.retain(|event| {
        let egui::Event::Key {
            key,
            pressed: true,
            modifiers,
            ..
        } = event
        else {
            return true;
        };
        let Some(action) = action_for(*key, *modifiers) else {
            return true;
        };
        let enabled = match action {
            Action::Undo => session.can_undo(),
            Action::Redo => session.can_redo(),
            _ => true,
        };
        // Several repeats in one frame still produce a single action.
        if enabled && !actions.contains(&action) {
            actions.push(action);
        }
        false
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_forge_core::SceneDoc;
    use egui::{Key, Modifiers};

    fn key_event(key: Key, modifiers: Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    #[test]
    fn command_shortcuts_map_to_actions() {
        let cmd = Modifiers::COMMAND;
        assert_eq!(action_for(Key::S, cmd), Some(Action::Save));
        assert_eq!(action_for(Key::O, cmd), Some(Action::OpenProjectDialog));
        assert_eq!(action_for(Key::K, cmd), Some(Action::OpenCommandPalette));
        assert_eq!(action_for(Key::D, cmd), Some(Action::DuplicateSelection));
        assert_eq!(action_for(Key::B, cmd), Some(Action::ToggleAssets));
        assert_eq!(
            action_for(Key::E, cmd),
            Some(Action::OpenExportDialog(ExportFormat::Bsn))
        );
        assert_eq!(
            action_for(Key::E, cmd | Modifiers::SHIFT),
            Some(Action::OpenExportDialog(ExportFormat::Rust))
        );
        assert_eq!(
            action_for(Key::L, cmd | Modifiers::SHIFT),
            Some(Action::ToggleLeftPanel)
        );
    }

    #[test]
    fn undo_and_redo_require_exact_modifiers() {
        assert_eq!(action_for(Key::Z, Modifiers::COMMAND), Some(Action::Undo));
        assert_eq!(
            action_for(Key::Z, Modifiers::COMMAND | Modifiers::SHIFT),
            Some(Action::Redo),
            "Ctrl+Shift+Z is redo, never undo"
        );
        assert_eq!(action_for(Key::Y, Modifiers::COMMAND), Some(Action::Redo));
        // Extra modifiers must not match a binding.
        assert_eq!(
            action_for(Key::Z, Modifiers::COMMAND | Modifiers::ALT),
            None
        );
        assert_eq!(
            action_for(Key::S, Modifiers::COMMAND | Modifiers::ALT),
            None
        );
    }

    #[test]
    fn plain_shortcuts_map_to_view_and_selection_actions() {
        assert_eq!(
            action_for(Key::F1, Modifiers::NONE),
            Some(Action::ShowShortcuts)
        );
        assert_eq!(action_for(Key::F, Modifiers::NONE), Some(Action::FitView));
        assert_eq!(
            action_for(Key::G, Modifiers::NONE),
            Some(Action::ToggleGrid)
        );
        assert_eq!(
            action_for(Key::Delete, Modifiers::NONE),
            Some(Action::DeleteSelection)
        );
        assert_eq!(
            action_for(Key::Num2, Modifiers::NONE),
            Some(Action::SetViewMode(ViewMode::TwoD))
        );
        assert_eq!(
            action_for(Key::Num3, Modifiers::NONE),
            Some(Action::SetViewMode(ViewMode::ThreeD))
        );
        // Shift+2/Shift+3 and Ctrl+F are not plain bindings.
        assert_eq!(action_for(Key::Num2, Modifiers::SHIFT), None);
        assert_eq!(action_for(Key::Num3, Modifiers::SHIFT), None);
        assert_eq!(action_for(Key::F, Modifiers::COMMAND), None);
    }

    #[test]
    fn disabled_undo_is_consumed_without_emitting_an_action() {
        let mut input = egui::InputState::default();
        input.events.push(key_event(Key::Z, Modifiers::COMMAND));
        let session = Session::new(SceneDoc::new("Empty"));
        let mut actions = Vec::new();
        take_shortcut_events(&mut input, &session, &mut actions);

        assert!(actions.is_empty(), "nothing to undo yet");
        assert!(
            input.events.is_empty(),
            "the key press must still be consumed"
        );
    }

    #[test]
    fn undo_action_is_emitted_once_when_history_exists() {
        let mut session = Session::new(SceneDoc::new("Empty"));
        session.edit("Add entity", |doc| {
            doc.add_entity("Cube", None);
        });
        assert!(session.can_undo());

        let mut input = egui::InputState::default();
        input.events.push(key_event(Key::Z, Modifiers::COMMAND));
        input.events.push(key_event(Key::Z, Modifiers::COMMAND));
        let mut actions = Vec::new();
        take_shortcut_events(&mut input, &session, &mut actions);

        assert_eq!(actions, vec![Action::Undo], "repeat events are collapsed");
        assert!(input.events.is_empty());
    }

    #[test]
    fn redo_action_requires_redo_history() {
        let mut session = Session::new(SceneDoc::new("Empty"));
        session.edit("Add entity", |doc| {
            doc.add_entity("Cube", None);
        });
        // Without an undo the redo stack is empty.
        let mut input = egui::InputState::default();
        input.events.push(key_event(Key::Y, Modifiers::COMMAND));
        let mut actions = Vec::new();
        take_shortcut_events(&mut input, &session, &mut actions);
        assert!(actions.is_empty());

        session.undo();
        assert!(session.can_redo());
        let mut input = egui::InputState::default();
        input.events.push(key_event(Key::Y, Modifiers::COMMAND));
        let mut actions = Vec::new();
        take_shortcut_events(&mut input, &session, &mut actions);
        assert_eq!(actions, vec![Action::Redo]);
    }

    #[test]
    fn consumed_events_do_not_leak_unknown_keys() {
        let input_session = Session::new(SceneDoc::new("Empty"));
        let mut input = egui::InputState::default();
        input.events.push(key_event(Key::A, Modifiers::COMMAND));
        let mut actions = Vec::new();
        take_shortcut_events(&mut input, &input_session, &mut actions);
        assert!(actions.is_empty());
        assert_eq!(input.events.len(), 1, "unbound keys stay available");
    }

    #[test]
    fn text_field_focus_suppresses_every_shortcut() {
        // Reproduce an inline rename: a text field owns the keyboard and the user
        // presses Ctrl+S. No action may fire, and the key must not be consumed
        // from the widget.
        let ctx = egui::Context::default();
        let mut rename_buffer = String::from("Cube");
        let session = Session::new(SceneDoc::new("Typing"));
        let mut actions = vec![Action::DeleteSelection]; // poison: must be reset

        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(960.0, 640.0),
            )),
            events: vec![key_event(Key::S, Modifiers::COMMAND)],
            ..Default::default()
        };
        let _ = ctx.run(raw_input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                let response = ui.add(egui::TextEdit::singleline(&mut rename_buffer));
                response.request_focus();
                assert!(ctx.wants_keyboard_input(), "the rename field has focus");
                actions = handle(ctx, &session);
            });
        });

        assert!(
            actions.is_empty(),
            "Ctrl+S must not fire while renaming, got {actions:?}"
        );
    }

    #[test]
    fn app_dispatches_one_shortcut_action_per_press() {
        // End-to-end: raw key events -> shortcuts::handle -> Action -> ForgeApp.
        // One Ctrl+D must duplicate exactly once (no double-dispatch), Ctrl+Z must
        // undo it, and Delete must delete the selected entity.
        use crate::app::ForgeApp;

        let ctx = egui::Context::default();
        let mut doc = SceneDoc::new("Shortcut pipeline");
        let id = doc.add_entity("Cube", None);
        let mut app = ForgeApp::new_for_test(&ctx, doc);
        app.ui.selection.select_only(id);

        let frame = |events: Vec<egui::Event>| egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1440.0, 900.0),
            )),
            events,
            ..Default::default()
        };

        // Warm-up frame: let the panels lay out and load fonts.
        let _ = ctx.run(frame(Vec::new()), |ctx| app.ui(ctx));
        assert_eq!(app.session.doc().entities.len(), 1);

        let _ = ctx.run(frame(vec![key_event(Key::D, Modifiers::COMMAND)]), |ctx| {
            app.ui(ctx)
        });
        assert_eq!(
            app.session.doc().entities.len(),
            2,
            "Ctrl+D duplicates exactly once"
        );

        let _ = ctx.run(frame(vec![key_event(Key::Z, Modifiers::COMMAND)]), |ctx| {
            app.ui(ctx)
        });
        assert_eq!(
            app.session.doc().entities.len(),
            1,
            "Ctrl+Z undoes the duplicate"
        );

        app.ui.selection.select_only(id);
        let _ = ctx.run(
            frame(vec![key_event(Key::Delete, Modifiers::NONE)]),
            |ctx| app.ui(ctx),
        );
        assert!(
            app.session.doc().entity(id).is_none(),
            "Delete removes the selected entity"
        );
    }
}
