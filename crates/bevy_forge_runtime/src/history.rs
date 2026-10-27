//! Transform undo/redo history (T13).
//!
//! M1 undo/redo is Transform-only: the inspector sliders and the translate gizmo
//! record one [`TransformEdit`] per interaction, and `Ctrl+Z` / `Ctrl+Shift+Z` /
//! `Ctrl+Y` apply the recorded `before` / `after` transforms back to the live
//! entities.
//!
//! The history is intentionally a plain two-stack undo model:
//! - [`History::push`] clears the redo stack and caps the undo stack at
//!   [`HISTORY_LIMIT`] entries (the oldest edit is dropped);
//! - [`History::undo`] moves one edit from the undo to the redo stack;
//! - [`History::redo`] moves it back.
//!
//! Applying an edit to a missing entity is a no-op (the entry still moves
//! between the stacks), so undo/redo cannot panic after entities are despawned.

use bevy::prelude::*;

use crate::plugin::editor_active;

/// Maximum number of undo entries kept. Pushing past the cap drops the oldest.
pub const HISTORY_LIMIT: usize = 128;

/// One recorded Transform edit of a single entity.
#[derive(Debug, Clone)]
pub struct TransformEdit {
    /// Entity whose `Transform` was edited.
    pub entity: Entity,
    /// `Transform` before the interaction started.
    pub before: Transform,
    /// `Transform` after the interaction finished.
    pub after: Transform,
}

impl TransformEdit {
    /// Writes the pre-edit transform into `target` (undo direction).
    pub fn apply_before(&self, target: &mut Transform) {
        *target = self.before;
    }

    /// Writes the post-edit transform into `target` (redo direction).
    pub fn apply_after(&self, target: &mut Transform) {
        *target = self.after;
    }
}

/// Two-stack Transform undo/redo history, added by [`HistoryPlugin`].
#[derive(Resource, Debug, Default)]
pub struct History {
    undo: Vec<TransformEdit>,
    redo: Vec<TransformEdit>,
}

impl History {
    /// Records one edit, clears the redo stack and enforces [`HISTORY_LIMIT`].
    ///
    /// Logs `history: recorded {entity}` at info level — once per edit, never
    /// per frame.
    pub fn push(&mut self, edit: TransformEdit) {
        info!("history: recorded {}", edit.entity);
        self.redo.clear();
        self.undo.push(edit);
        if self.undo.len() > HISTORY_LIMIT {
            // Amortized cost is irrelevant here: the cap is exceeded by exactly
            // one entry per push, i.e. at most one shift per recorded edit.
            self.undo.remove(0);
        }
    }

    /// Pops the newest undo entry and moves it onto the redo stack.
    pub fn undo(&mut self) -> Option<TransformEdit> {
        let edit = self.undo.pop()?;
        self.redo.push(edit.clone());
        Some(edit)
    }

    /// Pops the newest redo entry and moves it back onto the undo stack.
    pub fn redo(&mut self) -> Option<TransformEdit> {
        let edit = self.redo.pop()?;
        self.undo.push(edit.clone());
        Some(edit)
    }

    /// Forgets every undo and redo entry.
    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }
}

/// Installs the transform history and its undo/redo hotkeys.
pub struct HistoryPlugin;

impl Plugin for HistoryPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<History>()
            .add_systems(Update, history_hotkeys.run_if(editor_active));
    }
}

/// Which history operation the current keyboard state requests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HistoryAction {
    /// `Ctrl+Z`.
    Undo,
    /// `Ctrl+Shift+Z` or `Ctrl+Y`.
    Redo,
}

/// Maps the keyboard state to a history action; `None` when no hotkey fired.
fn history_action(keys: &ButtonInput<KeyCode>) -> Option<HistoryAction> {
    let ctrl = keys.pressed(KeyCode::ControlLeft) || keys.pressed(KeyCode::ControlRight);
    if !ctrl {
        return None;
    }
    let shift = keys.pressed(KeyCode::ShiftLeft) || keys.pressed(KeyCode::ShiftRight);

    if keys.just_pressed(KeyCode::KeyZ) {
        return Some(if shift {
            HistoryAction::Redo
        } else {
            HistoryAction::Undo
        });
    }
    if keys.just_pressed(KeyCode::KeyY) {
        return Some(HistoryAction::Redo);
    }
    None
}

/// Applies one undo/redo entry to the live ECS.
///
/// A missing entity (or one without a `Transform`) is skipped; the entry has
/// already been moved between stacks by [`History::undo`] / [`History::redo`].
fn apply_history_entry(
    transforms: &mut Query<&mut Transform>,
    edit: &TransformEdit,
    action: HistoryAction,
) {
    let Ok(mut transform) = transforms.get_mut(edit.entity) else {
        debug!(
            "history: {} skipped missing entity {}",
            action_name(action),
            edit.entity
        );
        return;
    };

    match action {
        HistoryAction::Undo => {
            edit.apply_before(&mut transform);
            info!("history: undo {}", edit.entity);
        }
        HistoryAction::Redo => {
            edit.apply_after(&mut transform);
            info!("history: redo {}", edit.entity);
        }
    }
}

fn action_name(action: HistoryAction) -> &'static str {
    match action {
        HistoryAction::Undo => "undo",
        HistoryAction::Redo => "redo",
    }
}

/// `Ctrl+Z` undo, `Ctrl+Shift+Z` / `Ctrl+Y` redo while the editor is enabled.
///
/// Undo/redo never record new edits: they only move entries between the stacks.
fn history_hotkeys(
    keys: Res<ButtonInput<KeyCode>>,
    mut history: ResMut<History>,
    mut transforms: Query<&mut Transform>,
) {
    let Some(action) = history_action(&keys) else {
        return;
    };

    let edit = match action {
        HistoryAction::Undo => history.undo(),
        HistoryAction::Redo => history.redo(),
    };
    if let Some(edit) = edit {
        apply_history_entry(&mut transforms, &edit, action);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn transform_at(x: f32, y: f32, z: f32) -> Transform {
        Transform::from_xyz(x, y, z)
    }

    fn edit(entity: Entity, before: Transform, after: Transform) -> TransformEdit {
        TransformEdit {
            entity,
            before,
            after,
        }
    }

    #[test]
    fn undo_pops_edits_in_reverse_order_and_redo_replays_them() {
        let entity = Entity::PLACEHOLDER;
        let mut history = History::default();
        let first = edit(
            entity,
            transform_at(0.0, 0.0, 0.0),
            transform_at(1.0, 0.0, 0.0),
        );
        let second = edit(
            entity,
            transform_at(1.0, 0.0, 0.0),
            transform_at(2.0, 0.0, 0.0),
        );

        history.push(first.clone());
        history.push(second.clone());

        let undone = history.undo().expect("second edit should undo first");
        assert_eq!(undone.after.translation, Vec3::new(2.0, 0.0, 0.0));
        let undone = history.undo().expect("first edit should undo second");
        assert_eq!(undone.after.translation, Vec3::new(1.0, 0.0, 0.0));
        assert!(history.undo().is_none());

        let redone = history.redo().expect("first edit should redo first");
        assert_eq!(redone.after.translation, Vec3::new(1.0, 0.0, 0.0));
        let redone = history.redo().expect("second edit should redo second");
        assert_eq!(redone.after.translation, Vec3::new(2.0, 0.0, 0.0));
        assert!(history.redo().is_none());
    }

    #[test]
    fn undo_and_redo_on_empty_history_return_none() {
        let mut history = History::default();
        assert!(history.undo().is_none());
        assert!(history.redo().is_none());
    }

    #[test]
    fn push_clears_the_redo_stack() {
        let entity = Entity::PLACEHOLDER;
        let mut history = History::default();
        history.push(edit(
            entity,
            transform_at(0.0, 0.0, 0.0),
            transform_at(1.0, 0.0, 0.0),
        ));
        history.undo();
        assert_eq!(history.redo.len(), 1);

        history.push(edit(
            entity,
            transform_at(5.0, 0.0, 0.0),
            transform_at(6.0, 0.0, 0.0),
        ));

        assert!(history.redo.is_empty());
        assert_eq!(history.undo.len(), 1);
        assert!(history.redo().is_none());
    }

    #[test]
    fn clear_drops_undo_and_redo() {
        let entity = Entity::PLACEHOLDER;
        let mut history = History::default();
        history.push(edit(
            entity,
            transform_at(0.0, 0.0, 0.0),
            transform_at(1.0, 0.0, 0.0),
        ));
        history.push(edit(
            entity,
            transform_at(1.0, 0.0, 0.0),
            transform_at(2.0, 0.0, 0.0),
        ));
        history.undo();

        history.clear();

        assert!(history.undo.is_empty());
        assert!(history.redo.is_empty());
        assert!(history.undo().is_none());
        assert!(history.redo().is_none());
    }

    #[test]
    fn push_caps_history_at_the_limit_and_drops_the_oldest() {
        let entity = Entity::PLACEHOLDER;
        let mut history = History::default();
        for index in 0..HISTORY_LIMIT + 2 {
            let value = index as f32;
            history.push(edit(
                entity,
                transform_at(value, 0.0, 0.0),
                transform_at(value + 1.0, 0.0, 0.0),
            ));
        }

        assert_eq!(history.undo.len(), HISTORY_LIMIT);
        // The oldest two entries (before 0.0 and 1.0) were dropped; undoing to
        // the end leaves the edit whose `before` is 2.0.
        let mut last_undone = None;
        while let Some(entry) = history.undo() {
            last_undone = Some(entry);
        }
        assert_eq!(history.redo.len(), HISTORY_LIMIT);
        assert_eq!(
            last_undone
                .expect("history should contain entries")
                .before
                .translation,
            Vec3::new(2.0, 0.0, 0.0)
        );
    }

    #[test]
    fn before_and_after_helpers_apply_to_a_real_transform() {
        let mut world = World::new();
        let entity = world.spawn(transform_at(9.0, 9.0, 9.0)).id();
        let recorded = edit(
            entity,
            transform_at(1.0, 2.0, 3.0),
            transform_at(4.0, 5.0, 6.0),
        );

        let mut transform = world
            .get_mut::<Transform>(entity)
            .expect("spawned entity has a Transform");
        recorded.apply_before(&mut transform);
        assert_eq!(transform.translation, Vec3::new(1.0, 2.0, 3.0));
        recorded.apply_after(&mut transform);
        assert_eq!(transform.translation, Vec3::new(4.0, 5.0, 6.0));
    }

    #[test]
    fn undo_and_redo_on_a_missing_entity_move_the_entry_without_panicking() {
        let mut app = App::new();
        app.init_resource::<History>();
        app.init_resource::<ButtonInput<KeyCode>>();
        app.insert_resource(crate::plugin::EditorState::default());
        app.add_plugins(HistoryPlugin);

        let missing = Entity::PLACEHOLDER;
        app.world_mut().resource_mut::<History>().push(edit(
            missing,
            transform_at(0.0, 0.0, 0.0),
            transform_at(1.0, 0.0, 0.0),
        ));

        // Ctrl+Z: the entry leaves undo, but there is no entity to update.
        {
            let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
            keys.press(KeyCode::ControlLeft);
            keys.press(KeyCode::KeyZ);
        }
        app.update();
        assert!(app.world().resource::<History>().undo.is_empty());
        assert_eq!(app.world().resource::<History>().redo.len(), 1);

        // Ctrl+Shift+Z moves it back; still no entity and no panic.
        {
            let mut keys = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
            // Without `InputPlugin` nothing clears `pressed` between frames.
            keys.reset_all();
            keys.press(KeyCode::ControlLeft);
            keys.press(KeyCode::ShiftLeft);
            keys.press(KeyCode::KeyZ);
        }
        app.update();
        assert_eq!(app.world().resource::<History>().undo.len(), 1);
        assert!(app.world().resource::<History>().redo.is_empty());
    }

    #[test]
    fn hotkey_mapping_requires_ctrl_and_distinguishes_redo() {
        let mut keys = ButtonInput::<KeyCode>::default();
        assert_eq!(history_action(&keys), None);

        keys.press(KeyCode::KeyZ);
        assert_eq!(history_action(&keys), None, "Ctrl is required");

        keys.press(KeyCode::ControlLeft);
        assert_eq!(history_action(&keys), Some(HistoryAction::Undo));

        keys.press(KeyCode::ShiftLeft);
        assert_eq!(history_action(&keys), Some(HistoryAction::Redo));

        keys.clear();
        keys.press(KeyCode::ControlRight);
        keys.press(KeyCode::KeyY);
        assert_eq!(history_action(&keys), Some(HistoryAction::Redo));
    }
}
