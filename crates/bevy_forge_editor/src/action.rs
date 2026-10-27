//! Deferred editor actions emitted by panels and handled in one place by the app.

use bevy_forge_core::{ExportFormat, ProjectTemplate};
use std::path::PathBuf;

use crate::state::ViewMode;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    NewScene(ProjectTemplate),
    OpenProjectDialog,
    OpenProject(PathBuf),
    OpenSceneDialog,
    OpenScene(PathBuf),
    Save,
    OpenSaveAsDialog,
    SaveSceneTo(PathBuf),
    OpenExportDialog(ExportFormat),
    ExportTo { format: ExportFormat, path: PathBuf },
    CopyExport(ExportFormat),
    Undo,
    Redo,
    DeleteSelection,
    DuplicateSelection,
    FocusSelection,
    SetViewMode(ViewMode),
    ToggleViewMode,
    FitView,
    ToggleGrid,
    ToggleSnap,
    ToggleAssets,
    ToggleLeftPanel,
    ToggleRightPanel,
    OpenCommandPalette,
    ShowShortcuts,
    ShowAbout,
    RequestQuit,
    QuitNow,
    ReloadAssets,
}
