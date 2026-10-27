//! UI-wide state shared by panels, and the borrowed context passed to them.

use bevy_forge_core::{
    AssetIndex, AssetKind, Color, ExportFormat, Project, SceneDoc, Session, Vec2,
};
use std::collections::BTreeSet;
use std::path::PathBuf;

use crate::texture_cache::TextureCache;
use crate::toast::Toasts;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Screen {
    #[default]
    Welcome,
    Editor,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ViewMode {
    #[default]
    TwoD,
    ThreeD,
}

impl ViewMode {
    pub const fn label(self) -> &'static str {
        match self {
            Self::TwoD => "2D",
            Self::ThreeD => "3D",
        }
    }

    pub fn toggled(self) -> Self {
        match self {
            Self::TwoD => Self::ThreeD,
            Self::ThreeD => Self::TwoD,
        }
    }
}

/// Multi-selection with a primary entity for the inspector.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    ids: BTreeSet<u64>,
    primary: Option<u64>,
}

impl Selection {
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn contains(&self, id: u64) -> bool {
        self.ids.contains(&id)
    }

    pub fn ids(&self) -> impl Iterator<Item = u64> + '_ {
        self.ids.iter().copied()
    }

    pub fn as_set(&self) -> &BTreeSet<u64> {
        &self.ids
    }

    pub fn primary(&self) -> Option<u64> {
        self.primary
    }

    pub fn primary_or_single(&self) -> Option<u64> {
        self.primary.or_else(|| {
            if self.ids.len() == 1 {
                self.ids.iter().next().copied()
            } else {
                None
            }
        })
    }

    pub fn select_only(&mut self, id: u64) {
        self.ids.clear();
        self.ids.insert(id);
        self.primary = Some(id);
    }

    pub fn select_many(&mut self, ids: impl IntoIterator<Item = u64>, primary: Option<u64>) {
        self.ids = ids.into_iter().collect();
        self.primary = primary.or_else(|| self.ids.iter().next().copied());
    }

    pub fn add(&mut self, id: u64) {
        self.ids.insert(id);
        self.primary = Some(id);
    }

    pub fn remove(&mut self, id: u64) {
        self.ids.remove(&id);
        if self.primary == Some(id) {
            self.primary = self.ids.iter().next().copied();
        }
    }

    pub fn toggle(&mut self, id: u64) {
        if self.ids.contains(&id) {
            self.remove(id);
        } else {
            self.add(id);
        }
    }

    pub fn retain_existing(&mut self, doc: &SceneDoc) {
        self.ids.retain(|id| doc.entity(*id).is_some());
        if self.primary.is_some_and(|id| !self.ids.contains(&id)) {
            self.primary = self.ids.iter().next().copied();
        }
    }

    pub fn clear(&mut self) {
        self.ids.clear();
        self.primary = None;
    }
}

#[derive(Clone, Debug)]
pub struct UiState {
    pub selection: Selection,
    pub view_mode: ViewMode,
    pub show_assets: bool,
    pub show_grid: bool,
    pub snap_to_grid: bool,
    pub grid_size: f32,
    pub hierarchy_search: String,
    pub inspector_search: String,
    pub asset_search: String,
    pub asset_filter: Option<AssetKind>,
    pub cursor_world: Option<Vec2>,
    pub pointer_over_viewport: bool,
    pub viewport_rect: egui::Rect,
    pub status: String,
    pub error_banner: Option<String>,
    pub show_left_panel: bool,
    pub show_right_panel: bool,
    /// Consumed by the active viewport to frame scene content.
    pub fit_view_requested: bool,
}

impl Default for UiState {
    fn default() -> Self {
        Self {
            selection: Selection::default(),
            view_mode: ViewMode::TwoD,
            show_assets: true,
            show_grid: true,
            snap_to_grid: false,
            grid_size: 1.0,
            hierarchy_search: String::new(),
            inspector_search: String::new(),
            asset_search: String::new(),
            asset_filter: None,
            cursor_world: None,
            pointer_over_viewport: false,
            viewport_rect: egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(0.0, 0.0)),
            status: "Ready".into(),
            error_banner: None,
            show_left_panel: true,
            show_right_panel: true,
            fit_view_requested: false,
        }
    }
}

/// Drag-and-drop payload for dragging an asset from the browser into a viewport.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetDragPayload {
    pub path: String,
}

/// State of the export dialog and the last generated snippet.
#[derive(Clone, Debug)]
pub struct ExportState {
    pub dialog_open: bool,
    pub format: ExportFormat,
    pub function_name: String,
    pub path: String,
    pub code: Option<String>,
    pub error: Option<String>,
    pub copied: bool,
}

impl Default for ExportState {
    fn default() -> Self {
        Self {
            dialog_open: false,
            format: ExportFormat::Bsn,
            function_name: "scene".into(),
            path: String::new(),
            code: None,
            error: None,
            copied: false,
        }
    }
}

impl ExportState {
    pub fn regenerate(&mut self, doc: &SceneDoc) {
        let options = bevy_forge_core::CodegenOptions {
            function_name: self.function_name.clone(),
            include_header: true,
        };
        match self.format.generate(doc, &options) {
            Ok(code) => {
                self.code = Some(code);
                self.error = None;
            }
            Err(error) => {
                self.code = None;
                self.error = Some(error.to_string());
            }
        }
        self.copied = false;
    }
}

/// Data every panel needs. Panels never touch `ForgeApp` directly, which keeps
/// them independently testable and avoids borrow-checker acrobatics.
pub struct EditorContext<'a> {
    pub session: &'a mut Session,
    pub project: Option<&'a Project>,
    pub assets: &'a AssetIndex,
    pub textures: &'a mut TextureCache,
    pub ui: &'a mut UiState,
    pub toasts: &'a mut Toasts,
    pub export: &'a mut ExportState,
}

impl EditorContext<'_> {
    pub fn notify_info(&mut self, message: impl Into<String>) {
        self.toasts.info(message);
    }

    pub fn notify_success(&mut self, message: impl Into<String>) {
        self.toasts.success(message);
    }

    pub fn notify_error(&mut self, message: impl Into<String>) {
        self.toasts.error(message);
    }

    /// Asset paths of a given kind, relative to the Bevy `assets/` directory.
    pub fn assets_of_kind(&self, kind: AssetKind) -> Vec<String> {
        self.assets
            .by_kind(kind)
            .into_iter()
            .map(|asset| asset.path.clone())
            .collect()
    }

    pub fn image_assets(&self) -> Vec<String> {
        self.assets_of_kind(AssetKind::Image)
    }

    pub fn mesh_assets(&self) -> Vec<String> {
        self.assets_of_kind(AssetKind::Mesh)
    }

    /// Choose a sensible default component palette color for a new entity.
    pub fn default_color(&self) -> Color {
        Color::srgba(0.55, 0.72, 1.0, 1.0)
    }

    /// Path for saving/exporting, if a project is open.
    pub fn scenes_dir(&self) -> Option<PathBuf> {
        self.project.map(|project| project.scenes_dir())
    }
}
