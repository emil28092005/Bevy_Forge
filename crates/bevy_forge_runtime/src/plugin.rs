//! The root editor plugin and the shared editor resources.

use bevy::prelude::*;

use crate::{
    assets::AssetBrowserPlugin, export::ExportPlugin, gizmo::GizmoPlugin,
    hierarchy::HierarchyPlugin, history::HistoryPlugin, inspector::InspectorPlugin,
    play::PlayPlugin, scene::ScenePlugin, screenshot::ScreenshotPlugin, shortcuts::ShortcutsPlugin,
    ui::shell::EditorUiPlugin, watcher::WatcherPlugin,
};

/// Installs the Bevy Forge live editor on top of `DefaultPlugins`.
///
/// The plugin is usable exactly once per app. It does not overwrite the
/// [`EditorState`] or [`Selection`] resources when the host app has already
/// inserted them.
pub struct EditorPlugin;

impl Plugin for EditorPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<EditorState>()
            .init_resource::<Selection>()
            .add_plugins((
                EditorUiPlugin,
                ScenePlugin,
                ShortcutsPlugin,
                HistoryPlugin,
                PlayPlugin,
                AssetBrowserPlugin,
                ExportPlugin,
                WatcherPlugin,
                HierarchyPlugin,
                InspectorPlugin,
                GizmoPlugin,
                ScreenshotPlugin,
            ))
            .add_systems(Update, clear_dead_selection);
    }
}

/// Whether the editor UI and behavior are currently enabled.
#[derive(Resource, Debug, Clone)]
pub struct EditorState {
    /// `true` while the editor is shown. Defaults to `true`.
    pub enabled: bool,
}

impl Default for EditorState {
    fn default() -> Self {
        Self { enabled: true }
    }
}

impl EditorState {
    /// Flips the editor on or off.
    pub fn toggle(&mut self) {
        self.enabled = !self.enabled;
    }
}

/// Current single selection. `Selection(None)` means nothing is selected.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Selection(pub Option<Entity>);

/// Optional bridge between the inspector and host-app-specific reflection data.
///
/// M0 does not need a concrete implementation; T03 uses typed `Transform` /
/// `Name` / `Visibility` queries. The trait is part of the frozen public API so
/// M1 can plug in a component registry without changing the plugin surface.
pub trait InspectorSource {
    /// Returns the reflected component data for `entity`, if any.
    fn reflect_component(&self, entity: Entity) -> Option<&dyn Reflect>;
}

/// Run condition: systems gated on this only run while the editor is enabled.
pub fn editor_active(state: Res<EditorState>) -> bool {
    state.enabled
}

/// Clears [`Selection`] when the selected entity was despawned.
fn clear_dead_selection(mut selection: ResMut<Selection>, entities: Query<Entity>) {
    let cleared = clear_selection_if_dead(&mut selection, |entity| entities.get(entity).is_ok());
    if cleared {
        debug!("selection: cleared (entity no longer exists)");
    }
}

/// Clears the selection if `entity_alive` reports that it is gone.
///
/// Returns `true` when a selection was cleared. Extracted so the cleanup rule
/// can be unit tested without configuring a full app.
pub(crate) fn clear_selection_if_dead(
    selection: &mut Selection,
    entity_alive: impl Fn(Entity) -> bool,
) -> bool {
    let Some(entity) = selection.0 else {
        return false;
    };
    if entity_alive(entity) {
        return false;
    }
    selection.0 = None;
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editor_state_defaults_to_enabled() {
        assert!(EditorState::default().enabled);
    }

    #[test]
    fn editor_state_toggles() {
        let mut state = EditorState::default();
        state.toggle();
        assert!(!state.enabled);
        state.toggle();
        assert!(state.enabled);
    }

    #[test]
    fn selection_defaults_to_none() {
        assert_eq!(Selection::default().0, None);
    }

    #[test]
    fn dead_selection_is_cleared() {
        let mut selection = Selection(Some(Entity::PLACEHOLDER));
        assert!(clear_selection_if_dead(&mut selection, |_| false));
        assert_eq!(selection.0, None);
    }

    #[test]
    fn live_selection_is_kept() {
        let mut selection = Selection(Some(Entity::PLACEHOLDER));
        assert!(!clear_selection_if_dead(&mut selection, |_| true));
        assert_eq!(selection.0, Some(Entity::PLACEHOLDER));
    }

    #[test]
    fn no_selection_is_a_no_op() {
        let mut selection = Selection(None);
        assert!(!clear_selection_if_dead(&mut selection, |_| false));
        assert_eq!(selection.0, None);
    }

    #[test]
    fn plugin_registers_resources_without_overwriting_existing_ones() {
        let mut app = App::new();
        app.insert_resource(EditorState { enabled: false });
        app.add_plugins(EditorPlugin);

        assert!(app.world().contains_resource::<Selection>());
        assert_eq!(app.world().resource::<Selection>().0, None);
        assert!(!app.world().resource::<EditorState>().enabled);
    }
}
