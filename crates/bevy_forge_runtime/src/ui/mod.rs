//! Editor UI: the fixed shell, its layout metrics and the shared theme.

pub(crate) mod shell;
pub mod theme;

pub use shell::{
    EditorLayout, EditorRoot, EntityCountText, HierarchyPanel, InspectorPanel, StatusBar,
    StatusText, Toolbar,
};
pub use theme::UiTheme;
