//! Bevy Forge live editor runtime (v2 live editor, M1 core).
//!
//! [`EditorPlugin`] installs the editor resources, the fixed Bevy UI shell
//! (toolbar, hierarchy panel, inspector panel, status bar), the scene bridge that
//! loads a `.forge.ron` scene into the live ECS and the module plugins that
//! provide hierarchy, inspector, gizmo and screenshot behavior.
//!
//! The plugin is designed to be added after `DefaultPlugins`:
//!
//! ```ignore
//! App::new()
//!     .add_plugins(DefaultPlugins)
//!     .add_plugins(EditorPlugin)
//!     .run();
//! ```

pub mod assets;
pub mod export;
pub mod gizmo;
pub mod hierarchy;
pub mod history;
pub mod inspector;
pub mod play;
pub mod plugin;
pub mod scene;
pub mod screenshot;
pub mod shortcuts;
pub mod ui;
pub mod watcher;

pub use assets::AssetBrowserPlugin;
pub use export::ExportPlugin;
pub use gizmo::GizmoPlugin;
pub use hierarchy::HierarchyPlugin;
pub use history::HistoryPlugin;
pub use inspector::InspectorPlugin;
pub use play::PlayPlugin;
pub use plugin::{editor_active, EditorPlugin, EditorState, InspectorSource, Selection};
pub use scene::{SceneConfig, SceneDocument, ScenePlugin};
pub use screenshot::ScreenshotPlugin;
pub use shortcuts::ShortcutsPlugin;
pub use ui::{
    EditorLayout, EditorRoot, HierarchyPanel, InspectorPanel, StatusBar, Toolbar, UiTheme,
};
pub use watcher::WatcherPlugin;
