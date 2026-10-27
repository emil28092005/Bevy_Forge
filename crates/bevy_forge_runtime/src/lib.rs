//! Bevy Forge live editor runtime (v2 M0 spike).
//!
//! [`EditorPlugin`] installs the editor resources, the fixed Bevy UI shell
//! (toolbar, hierarchy panel, inspector panel, status bar) and the module plugins
//! that provide hierarchy, inspector, gizmo and screenshot behavior.
//!
//! The plugin is designed to be added after `DefaultPlugins`:
//!
//! ```ignore
//! App::new()
//!     .add_plugins(DefaultPlugins)
//!     .add_plugins(EditorPlugin)
//!     .run();
//! ```

pub mod gizmo;
pub mod hierarchy;
pub mod inspector;
pub mod plugin;
pub mod screenshot;
pub mod ui;

pub use gizmo::GizmoPlugin;
pub use hierarchy::HierarchyPlugin;
pub use inspector::InspectorPlugin;
pub use plugin::{editor_active, EditorPlugin, EditorState, InspectorSource, Selection};
pub use screenshot::ScreenshotPlugin;
pub use ui::{
    EditorLayout, EditorRoot, HierarchyPanel, InspectorPanel, StatusBar, Toolbar, UiTheme,
};
