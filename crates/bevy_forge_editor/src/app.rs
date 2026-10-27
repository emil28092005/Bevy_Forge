//! Application shell: owns state, orders panels, dispatches deferred actions,
//! handles saving/exporting and the unsaved-changes close guard.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use bevy_forge_core::{
    samples, AssetIndex, EditorConfig, ExportFormat, Project, ProjectTemplate, SceneDoc, Session,
};
use eframe::egui;

use crate::action::Action;
use crate::assets_panel::AssetsPanelState;
use crate::dialogs::DialogsState;
use crate::hierarchy::HierarchyPanelState;
use crate::inspector::InspectorPanelState;
use crate::palette::PaletteState;
use crate::state::{EditorContext, ExportState, Screen, UiState, ViewMode};
use crate::texture_cache::TextureCache;
use crate::toast::Toasts;
use crate::viewport2d::Viewport2dState;
use crate::viewport3d::Viewport3dState;
use crate::welcome::WelcomeState;
use crate::{
    assets_panel, dialogs, hierarchy, inspector, menu, palette, shortcuts, status_bar, theme,
    viewport2d, viewport3d, welcome, widgets,
};

pub struct ForgeApp {
    pub session: Session,
    pub ui: UiState,
    pub project: Option<Project>,
    pub assets: AssetIndex,
    pub textures: TextureCache,
    pub toasts: Toasts,
    pub config: EditorConfig,
    pub export: ExportState,
    pub screen: Screen,
    pub hierarchy: HierarchyPanelState,
    pub inspector: InspectorPanelState,
    pub assets_panel: AssetsPanelState,
    pub viewport2d: Viewport2dState,
    pub viewport3d: Viewport3dState,
    pub palette: PaletteState,
    pub dialogs: DialogsState,
    pub welcome: WelcomeState,
    pub current_scene_path: Option<PathBuf>,
    pub last_title: String,
    pub allow_close: bool,
    pub quit_now: bool,
    last_autosave: Option<Instant>,
    /// Navigation interrupted by the unsaved-changes prompt.
    pending_navigation: Option<PendingNavigation>,
    /// If set, capture a PNG after the UI settles and quit (CI/screenshot mode).
    pub screenshot_path: Option<PathBuf>,
    screenshot_frames: u32,
    screenshot_requested: bool,
}

impl ForgeApp {
    pub fn new(cc: &eframe::CreationContext<'_>, initial: Option<PathBuf>) -> Self {
        theme::apply(&cc.egui_ctx);
        let config = EditorConfig::load_lossy();
        let mut app = Self::from_parts(SceneDoc::new("Untitled"), config);
        if let Some(initial) = initial {
            if initial.is_dir() {
                if !app.open_project(&initial) {
                    app.screen = Screen::Welcome;
                }
            } else {
                match bevy_forge_core::project::find_project_root(&initial) {
                    Some(root) => {
                        if app.open_project(&root) {
                            app.open_scene(&initial);
                        }
                    }
                    None => {
                        app.toasts.error(format!(
                            "Could not find a Bevy project containing {}",
                            initial.display()
                        ));
                    }
                }
            }
        } else if let Some(last) = app.config.last_project.clone() {
            app.welcome.project_path = last.display().to_string();
        }
        app.screenshot_path = std::env::var_os("BEVY_FORGE_SCREENSHOT")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from);
        if app.screenshot_path.is_some() {
            // Screenshot mode: never paint a pointer tooltip over the clean UI.
            cc.egui_ctx.style_mut(|style| {
                style.interaction.tooltip_delay = f32::INFINITY;
            });
        }
        app
    }

    /// Construct an editor with a preloaded scene, for headless UI tests.
    pub fn new_for_test(ctx: &egui::Context, doc: SceneDoc) -> Self {
        theme::apply(ctx);
        let mut app = Self::from_parts(doc, EditorConfig::default());
        app.screen = Screen::Editor;
        app
    }

    fn from_parts(doc: SceneDoc, config: EditorConfig) -> Self {
        let mut ui = UiState::default();
        ui.show_grid = config.show_grid;
        ui.snap_to_grid = config.snap_to_grid;
        ui.show_assets = config.show_assets;
        ui.grid_size = config.grid_size;
        Self {
            session: Session::new(doc),
            ui,
            project: None,
            assets: AssetIndex::default(),
            textures: TextureCache::new(),
            toasts: Toasts::new(),
            config,
            export: ExportState::default(),
            screen: Screen::Welcome,
            hierarchy: HierarchyPanelState::default(),
            inspector: InspectorPanelState::default(),
            assets_panel: AssetsPanelState::default(),
            viewport2d: Viewport2dState::default(),
            viewport3d: Viewport3dState::default(),
            palette: PaletteState::default(),
            dialogs: DialogsState::default(),
            welcome: WelcomeState::default(),
            current_scene_path: None,
            last_title: String::new(),
            allow_close: false,
            quit_now: false,
            last_autosave: Some(Instant::now()),
            pending_navigation: None,
            screenshot_path: None,
            screenshot_frames: 0,
            screenshot_requested: false,
        }
    }

    // ------------------------------------------------------------------
    // Project & scene lifecycle
    // ------------------------------------------------------------------

    pub fn open_project(&mut self, path: &Path) -> bool {
        match Project::open(path) {
            Ok(project) => {
                self.assets = AssetIndex::scan(&project.assets_dir);
                self.textures.clear();
                self.config.push_recent(&project.root);
                let _ = self.config.save();
                self.project = Some(project);
                self.current_scene_path = None;
                self.screen = Screen::Editor;
                self.ui.selection.clear();
                self.ui.error_banner = None;
                let first_scene = self
                    .project
                    .as_ref()
                    .and_then(|project| project.list_scenes().into_iter().next());
                if let Some(scene) = first_scene {
                    if !self.open_scene(&scene) {
                        // Never leave the previous project's document paired
                        // with the newly opened project after a failed load.
                        self.session.replace(samples::empty_scene());
                        self.current_scene_path = None;
                        self.ui.selection.clear();
                        self.apply_auto_view_mode();
                        self.ui.status = "Could not open the project's first scene".into();
                    }
                } else {
                    self.session.replace(samples::empty_scene());
                    self.current_scene_path = None;
                    self.ui.selection.clear();
                    self.apply_auto_view_mode();
                    self.ui.status = "New empty scene".into();
                }
                true
            }
            Err(error) => {
                self.toasts.error(error.to_string());
                self.welcome.error = Some(error.to_string());
                false
            }
        }
    }

    pub fn open_scene(&mut self, path: &Path) -> bool {
        let Some(project) = &self.project else {
            self.toasts
                .error("Open a Bevy project before opening a scene");
            return false;
        };
        match project.load_scene(path) {
            Ok(doc) => {
                self.session.replace(doc);
                self.current_scene_path = Some(path.to_path_buf());
                self.ui.selection.clear();
                if let Some(id) = choose_initial_selection(self.session.doc()) {
                    self.ui.selection.select_only(id);
                    self.hierarchy.scroll_to = Some(id);
                }
                self.screen = Screen::Editor;
                self.apply_auto_view_mode();
                // 2D auto-frames new scenes. 3D keeps its pleasant default orbit
                // camera; F/Fit frames the whole scene on demand.
                self.ui.fit_view_requested = false;
                self.ui.status = format!("Opened {}", path.display());
                self.toasts.success(format!("Opened {}", file_name(path)));
                true
            }
            Err(error) => {
                self.ui.error_banner = Some(error.to_string());
                self.toasts.error(error.to_string());
                false
            }
        }
    }

    pub fn new_scene(&mut self, template: ProjectTemplate) {
        let doc = samples::for_template(template);
        self.session.replace(doc);
        self.current_scene_path = None;
        self.screen = Screen::Editor;
        self.ui.selection.clear();
        if let Some(id) = choose_initial_selection(self.session.doc()) {
            self.ui.selection.select_only(id);
            self.hierarchy.scroll_to = Some(id);
        }
        self.apply_auto_view_mode();
        self.ui.fit_view_requested = false;
        self.ui.status = "New scene — remember to save".into();
    }

    pub fn save_scene(&mut self) {
        let Some(project) = &self.project else {
            self.open_save_as_dialog();
            return;
        };
        let path = self
            .current_scene_path
            .clone()
            .unwrap_or_else(|| project.scene_path(&self.session.doc().name));
        self.save_scene_to(&path);
    }

    pub fn save_scene_to(&mut self, path: &Path) {
        let Some(project) = &self.project else {
            self.toasts
                .error("Open a Bevy project before saving scenes");
            return;
        };
        let mut path = path.to_path_buf();
        if path.is_relative() {
            path = project.root.join(&path);
        }
        if !path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.ends_with(".forge.ron"))
        {
            self.toasts.error("Scene files must end with .forge.ron");
            self.ui.error_banner = Some("Scene files must end with .forge.ron".into());
            return;
        }
        match project.save_scene(self.session.doc(), Some(&path)) {
            Ok(written) => {
                self.session.mark_saved();
                self.current_scene_path = Some(written.clone());
                self.ui.status = format!("Saved {}", written.display());
                self.toasts
                    .success(format!("Saved {}", file_name(&written)));
            }
            Err(error) => self.toasts.error(error.to_string()),
        }
    }

    pub fn open_save_as_dialog(&mut self) {
        let default = self
            .project
            .as_ref()
            .map(|project| project.scene_path(&self.session.doc().name))
            .unwrap_or_else(|| {
                std::env::current_dir()
                    .unwrap_or_default()
                    .join(format!("{}.forge.ron", slug(&self.session.doc().name)))
            });
        self.dialogs.save_as_path = default.display().to_string();
        self.dialogs.save_as_open = true;
    }

    pub fn export(&mut self, format: ExportFormat, path: &Path) {
        self.export.format = format;
        let options = bevy_forge_core::CodegenOptions {
            function_name: self.export.function_name.clone(),
            include_header: true,
        };
        match format.generate(self.session.doc(), &options) {
            Ok(code) => {
                let path = if path.is_relative() {
                    self.project
                        .as_ref()
                        .map(|project| project.root.join(path))
                        .unwrap_or_else(|| path.to_path_buf())
                } else {
                    path.to_path_buf()
                };
                if let Some(parent) = path.parent() {
                    if let Err(error) = std::fs::create_dir_all(parent) {
                        self.toasts
                            .error(format!("Could not create export folder: {error}"));
                        return;
                    }
                }
                match std::fs::write(&path, code) {
                    Ok(()) => {
                        self.toasts
                            .success(format!("Exported {}", file_name(&path)));
                        self.ui.status = format!("Exported {}", path.display());
                        self.export.dialog_open = false;
                    }
                    Err(error) => {
                        self.export.error = Some(error.to_string());
                        self.toasts.error(format!("Export failed: {error}"));
                    }
                }
            }
            Err(error) => {
                self.export.error = Some(error.to_string());
                self.toasts.error(error.to_string());
            }
        }
    }

    pub fn open_export_dialog(&mut self, format: ExportFormat) {
        self.export.format = format;
        self.export.function_name = function_name_for(&self.session.doc().name);
        let path = self
            .project
            .as_ref()
            .map(|project| project.root.join("export"))
            .unwrap_or_else(|| PathBuf::from("export"));
        self.export.path = path
            .join(format!("{}.rs", self.export.function_name))
            .display()
            .to_string();
        self.export.regenerate(self.session.doc());
        self.export.dialog_open = true;
    }

    pub fn copy_export(&mut self, ctx: &egui::Context, format: ExportFormat) {
        let name = if self.export.function_name.trim().is_empty() {
            function_name_for(&self.session.doc().name)
        } else {
            self.export.function_name.clone()
        };
        let options = bevy_forge_core::CodegenOptions {
            function_name: name,
            include_header: true,
        };
        match format.generate(self.session.doc(), &options) {
            Ok(code) => {
                ctx.copy_text(code);
                self.toasts.success("Copied generated code");
            }
            Err(error) => self.toasts.error(error.to_string()),
        }
    }

    fn apply_auto_view_mode(&mut self) {
        let doc = self.session.doc();
        let is_3d = doc.entities.values().any(|node| {
            node.components.iter().any(|component| {
                matches!(
                    component,
                    bevy_forge_core::ComponentData::Mesh3d(_)
                        | bevy_forge_core::ComponentData::Camera3d
                        | bevy_forge_core::ComponentData::DirectionalLight(_)
                )
            })
        });
        self.ui.view_mode = if is_3d {
            ViewMode::ThreeD
        } else {
            ViewMode::TwoD
        };
    }

    // ------------------------------------------------------------------
    // Actions
    // ------------------------------------------------------------------

    fn delete_selection(&mut self) {
        let ids: Vec<_> = self.ui.selection.ids().collect();
        if ids.is_empty() {
            return;
        }
        self.session.edit("Delete entities", |doc| {
            for id in ids {
                doc.remove_entity(id);
            }
        });
        self.ui.selection.retain_existing(self.session.doc());
        self.ui.status = "Deleted entities".into();
    }

    fn duplicate_selection(&mut self) {
        let ids: Vec<_> = self.ui.selection.ids().collect();
        if ids.is_empty() {
            return;
        }
        let mut new_ids = Vec::new();
        self.session.edit("Duplicate entities", |doc| {
            for id in ids {
                if let Some(new_id) = doc.duplicate_entity(id) {
                    new_ids.push(new_id);
                }
            }
        });
        if let Some(primary) = new_ids.first().copied() {
            self.ui.selection.select_many(new_ids, Some(primary));
        }
        self.ui.status = "Duplicated entities".into();
    }

    fn request_navigation(&mut self, navigation: PendingNavigation) {
        if self.screen == Screen::Editor && self.session.is_dirty() {
            self.pending_navigation = Some(navigation);
            self.dialogs.confirm_quit_open = false;
        } else {
            self.perform_navigation(navigation);
        }
    }

    fn perform_navigation(&mut self, navigation: PendingNavigation) {
        match navigation {
            PendingNavigation::NewScene(template) => self.new_scene(template),
            PendingNavigation::OpenProject(path) => {
                self.open_project(&path);
            }
            PendingNavigation::OpenScene(path) => {
                self.open_scene(&path);
            }
        }
    }

    fn pending_navigation_ui(&mut self, ctx: &egui::Context) {
        let Some(navigation) = self.pending_navigation.clone() else {
            return;
        };
        let action = match &navigation {
            PendingNavigation::NewScene(_) => "Create a new scene",
            PendingNavigation::OpenProject(_) => "Open another project",
            PendingNavigation::OpenScene(_) => "Open another scene",
        };
        let can_save = self.project.is_some() && self.current_scene_path.is_some();
        let mut discard = false;
        let mut save_and_continue = false;
        let mut cancel = false;
        let response = egui::Modal::new(egui::Id::new("unsaved_navigation")).show(ctx, |ui| {
            ui.set_width(440.0);
            ui.heading("Unsaved changes");
            ui.add_space(4.0);
            ui.label(format!(
                "The current scene has unsaved changes and its undo history will be lost. {action} anyway?"
            ));
            if !can_save {
                ui.add_space(2.0);
                ui.label(
                    egui::RichText::new("This scene has no saved file yet; use Save As first if you want to keep it.")
                        .color(theme::MUTED)
                        .size(11.5),
                );
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if can_save
                    && ui
                        .button("Save and continue")
                        .on_hover_text("Save the current scene, then continue")
                        .clicked()
                {
                    save_and_continue = true;
                    ui.close();
                }
                if ui.add(widgets::danger_button("Discard and continue")).clicked() {
                    discard = true;
                    ui.close();
                }
                if ui.button("Cancel").clicked() {
                    cancel = true;
                    ui.close();
                }
            });
        });
        if response.should_close() && !discard && !save_and_continue {
            cancel = true;
        }
        if cancel {
            self.pending_navigation = None;
            self.ui.status = "Navigation cancelled".into();
        }
        if save_and_continue {
            self.save_scene();
            if !self.session.is_dirty() {
                self.pending_navigation = None;
                self.perform_navigation(navigation);
            }
            return;
        }
        if discard {
            self.pending_navigation = None;
            self.perform_navigation(navigation);
        }
    }

    fn handle_actions(&mut self, ctx: &egui::Context, actions: Vec<Action>) {
        // Keep only the last view-mode action if a menu produced several.
        for action in actions {
            match action {
                Action::NewScene(template) => {
                    self.request_navigation(PendingNavigation::NewScene(template))
                }
                Action::OpenProjectDialog => {
                    self.dialogs.open_project_open = true;
                    if self.welcome.project_path.is_empty() {
                        self.welcome.project_path = self
                            .project
                            .as_ref()
                            .map(|project| project.root.display().to_string())
                            .unwrap_or_default();
                    }
                    self.dialogs.open_project_path = self.welcome.project_path.clone();
                }
                Action::OpenProject(path) => {
                    self.request_navigation(PendingNavigation::OpenProject(path))
                }
                Action::OpenSceneDialog => {
                    self.dialogs.open_scene_path = self
                        .current_scene_path
                        .as_ref()
                        .map(|path| path.display().to_string())
                        .unwrap_or_default();
                    self.dialogs.open_scene_open = true;
                }
                Action::OpenScene(path) => {
                    self.request_navigation(PendingNavigation::OpenScene(path))
                }
                Action::Save => self.save_scene(),
                Action::OpenSaveAsDialog => self.open_save_as_dialog(),
                Action::SaveSceneTo(path) => {
                    self.dialogs.save_as_open = false;
                    self.save_scene_to(&path);
                }
                Action::OpenExportDialog(format) => self.open_export_dialog(format),
                Action::ExportTo { format, path } => {
                    self.export(format, &path);
                }
                Action::CopyExport(format) => self.copy_export(ctx, format),
                Action::Undo => {
                    if let Some(label) = self.session.undo() {
                        self.ui.selection.retain_existing(self.session.doc());
                        self.ui.status = format!("Undid {label}");
                    }
                }
                Action::Redo => {
                    if let Some(label) = self.session.redo() {
                        self.ui.selection.retain_existing(self.session.doc());
                        self.ui.status = format!("Redid {label}");
                    }
                }
                Action::DeleteSelection => self.delete_selection(),
                Action::DuplicateSelection => self.duplicate_selection(),
                Action::FocusSelection => {
                    self.ui.fit_view_requested = true;
                }
                Action::SetViewMode(mode) => self.ui.view_mode = mode,
                Action::ToggleViewMode => self.ui.view_mode = self.ui.view_mode.toggled(),
                Action::FitView => self.ui.fit_view_requested = true,
                Action::ToggleGrid => {
                    self.ui.show_grid = !self.ui.show_grid;
                    self.config.show_grid = self.ui.show_grid;
                    let _ = self.config.save();
                }
                Action::ToggleSnap => {
                    self.ui.snap_to_grid = !self.ui.snap_to_grid;
                    self.config.snap_to_grid = self.ui.snap_to_grid;
                    let _ = self.config.save();
                }
                Action::ToggleAssets => {
                    self.ui.show_assets = !self.ui.show_assets;
                    self.config.show_assets = self.ui.show_assets;
                    let _ = self.config.save();
                }
                Action::ToggleLeftPanel => self.ui.show_left_panel = !self.ui.show_left_panel,
                Action::ToggleRightPanel => self.ui.show_right_panel = !self.ui.show_right_panel,
                Action::OpenCommandPalette => {
                    self.palette.open = true;
                    self.palette.query.clear();
                    self.palette.selected = 0;
                }
                Action::ShowShortcuts => self.dialogs.shortcuts_open = true,
                Action::ShowAbout => self.dialogs.about_open = true,
                Action::RequestQuit => {
                    if self.session.is_dirty() {
                        self.dialogs.confirm_quit_open = true;
                    } else {
                        self.quit_now = true;
                    }
                }
                Action::QuitNow => {
                    self.allow_close = true;
                    self.quit_now = true;
                }
                Action::ReloadAssets => {
                    if let Some(project) = &self.project {
                        self.assets = AssetIndex::scan(&project.assets_dir);
                        self.toasts
                            .success(format!("Indexed {} assets", self.assets.len()));
                    }
                }
            }
        }
    }

    // ------------------------------------------------------------------
    // Rendering
    // ------------------------------------------------------------------

    fn editor_ui(&mut self, ctx: &egui::Context) {
        let mut actions = Vec::new();
        let modal_open = self.palette.open
            || self.dialogs.save_as_open
            || self.dialogs.open_project_open
            || self.dialogs.open_scene_open
            || self.dialogs.confirm_quit_open
            || self.dialogs.shortcuts_open
            || self.dialogs.about_open
            || self.export.dialog_open
            || self.pending_navigation.is_some();
        let mut cx = EditorContext {
            session: &mut self.session,
            project: self.project.as_ref(),
            assets: &self.assets,
            textures: &mut self.textures,
            ui: &mut self.ui,
            toasts: &mut self.toasts,
            export: &mut self.export,
        };

        actions.extend(menu::show(ctx, &cx));
        if let Some(error) = cx.ui.error_banner.clone() {
            let mut dismiss = false;
            egui::TopBottomPanel::top("error_banner")
                .frame(
                    egui::Frame::new()
                        .fill(egui::Color32::from_rgb(0x3a, 0x1f, 0x24))
                        .inner_margin(egui::Margin::symmetric(10, 5)),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new("⚠").color(theme::ERROR).strong());
                        ui.label(egui::RichText::new(error).color(theme::TEXT).size(12.0));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Dismiss").clicked() {
                                dismiss = true;
                            }
                        });
                    });
                });
            if dismiss {
                cx.ui.error_banner = None;
            }
        }
        if !modal_open {
            actions.extend(shortcuts::handle(ctx, cx.session));
        }
        status_bar::show(ctx, &cx);

        // Side panels come before the asset drawer so they keep the full editor
        // height; the drawer then occupies only the central column. This keeps
        // the selected hierarchy row and the inspector reachable at 1440x900
        // and at the 1000x640 minimum size.
        if cx.ui.show_left_panel {
            actions.extend(hierarchy::show(ctx, &mut cx, &mut self.hierarchy));
        }
        if cx.ui.show_right_panel {
            actions.extend(inspector::show(ctx, &mut cx, &mut self.inspector));
        }
        actions.extend(assets_panel::show(ctx, &mut cx, &mut self.assets_panel));

        let mode = cx.ui.view_mode;
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(theme::BG))
            .show(ctx, |ui| match mode {
                ViewMode::TwoD => {
                    actions.extend(viewport2d::show(ui, &mut cx, &mut self.viewport2d));
                }
                ViewMode::ThreeD => {
                    actions.extend(viewport3d::show(ui, &mut cx, &mut self.viewport3d));
                }
            });

        actions.extend(palette::show(ctx, &mut cx, &mut self.palette));
        actions.extend(dialogs::show(ctx, &mut cx, &mut self.dialogs));
        drop(cx);

        self.handle_actions(ctx, actions);
        self.autosave();
    }

    fn welcome_ui(&mut self, ctx: &egui::Context) {
        let actions = welcome::show(ctx, &mut self.welcome, &self.config);
        self.handle_actions(ctx, actions);
    }

    fn autosave(&mut self) {
        if self.config.autosave_secs == 0 || !self.session.is_dirty() {
            return;
        }
        let Some(project) = &self.project else {
            return;
        };
        let due = self
            .last_autosave
            .map(|last| last.elapsed().as_secs() >= self.config.autosave_secs)
            .unwrap_or(true);
        if !due {
            return;
        }
        let path = project.autosave_path();
        if project.save_scene(self.session.doc(), Some(&path)).is_ok() {
            self.last_autosave = Some(Instant::now());
            self.ui.status = format!("Autosaved to {}", path.display());
        }
    }

    fn update_title(&mut self, ctx: &egui::Context) {
        let title = match (&self.project, self.screen) {
            (Some(project), Screen::Editor) => format!(
                "Bevy Forge — {} — {}{}",
                project.name,
                self.session.doc().name,
                if self.session.is_dirty() { " *" } else { "" }
            ),
            _ => "Bevy Forge — Bevy scene editor".to_string(),
        };
        if title != self.last_title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.last_title = title;
        }
    }

    fn handle_screenshot(&mut self, ctx: &egui::Context) {
        let Some(path) = self.screenshot_path.clone() else {
            return;
        };
        if ctx.input(|input| {
            input
                .events
                .iter()
                .any(|event| matches!(event, egui::Event::Screenshot { .. }))
        }) {
            let image = ctx.input(|input| {
                input.events.iter().find_map(|event| match event {
                    egui::Event::Screenshot { image, .. } => Some(image.clone()),
                    _ => None,
                })
            });
            if let Some(image) = image {
                if let Some(parent) = path.parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                let result = image::save_buffer_with_format(
                    &path,
                    image.as_raw(),
                    image.width() as u32,
                    image.height() as u32,
                    image::ColorType::Rgba8,
                    image::ImageFormat::Png,
                );
                match result {
                    Ok(()) => eprintln!("bevy-forge: screenshot written to {}", path.display()),
                    Err(error) => eprintln!("bevy-forge: screenshot failed: {error}"),
                }
            }
            self.screenshot_path = None;
            self.allow_close = true;
            self.quit_now = true;
            return;
        }
        self.screenshot_frames = self.screenshot_frames.saturating_add(1);
        if self.screenshot_frames == 30 && !self.screenshot_requested {
            self.screenshot_requested = true;
            // Screenshot mode is for docs/CI: no transient toasts in the frame.
            self.toasts.clear();
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::UserData::default()));
        }
        if self.screenshot_frames < 32 {
            ctx.request_repaint();
        }
    }

    fn handle_close_request(&mut self, ctx: &egui::Context) {
        if ctx.input(|input| input.viewport().close_requested())
            && self.session.is_dirty()
            && !self.allow_close
            && self.screen == Screen::Editor
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.dialogs.confirm_quit_open = true;
        }
    }
}

impl ForgeApp {
    /// Render one frame. Exposed so headless tests can drive the full UI without
    /// an eframe window or GPU.
    pub fn ui(&mut self, ctx: &egui::Context) {
        match self.screen {
            Screen::Welcome => self.welcome_ui(ctx),
            Screen::Editor => self.editor_ui(ctx),
        }
        self.pending_navigation_ui(ctx);
        self.toasts.show(ctx);
        // Autosave is time-based; without a periodic repaint an idle window
        // would never run the timer.
        if self.session.is_dirty() && self.project.is_some() && self.config.autosave_secs > 0 {
            ctx.request_repaint_after(Duration::from_secs(1));
        }
        self.update_title(ctx);
    }

    /// Dispatch a single deferred action (used by the palette, tests and menus).
    pub fn dispatch_action(&mut self, ctx: &egui::Context, action: Action) {
        self.handle_actions(ctx, vec![action]);
    }
}

impl eframe::App for ForgeApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.handle_close_request(ctx);
        self.ui(ctx);
        self.handle_screenshot(ctx);
        if self.quit_now {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

#[derive(Clone, Debug)]
enum PendingNavigation {
    NewScene(ProjectTemplate),
    OpenProject(PathBuf),
    OpenScene(PathBuf),
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("file")
        .to_string()
}

fn slug(name: &str) -> String {
    bevy_forge_core::project::slugify(name)
}

/// Pick the entity that makes the first frame most informative: a named content
/// entity (mesh/sprite) rather than a camera, a light or a giant backdrop.
fn choose_initial_selection(doc: &bevy_forge_core::SceneDoc) -> Option<bevy_forge_core::EntityId> {
    use bevy_forge_core::ComponentData;

    let mut best: Option<(i32, bevy_forge_core::EntityId)> = None;
    for node in doc.entities.values() {
        if node.is_hidden() {
            continue;
        }
        let mut score = 0;
        let mut area = 0.0;
        for component in &node.components {
            match component {
                ComponentData::Camera2d | ComponentData::Camera3d => score -= 120,
                ComponentData::DirectionalLight(_) | ComponentData::PointLight(_) => score -= 30,
                ComponentData::Mesh3d(_) => score += 50,
                ComponentData::Sprite(sprite) => {
                    score += 40;
                    if let Some(size) = sprite.custom_size {
                        area = (size.x * size.y).abs();
                    }
                }
                ComponentData::Text2d(_) => score += 15,
                ComponentData::Custom(_) => score += 20,
                _ => {}
            }
        }
        if !node.children.is_empty() {
            score += 30;
        }
        if node.name.eq_ignore_ascii_case("player")
            || node.name.to_ascii_lowercase().contains("crystal")
        {
            score += 100;
        }
        if area > 50_000.0 {
            score -= 60;
        }
        if score <= 0 {
            continue;
        }
        let candidate = (score, node.id);
        if best
            .map(|(best_score, _)| score > best_score)
            .unwrap_or(true)
        {
            best = Some(candidate);
        }
    }
    best.map(|(_, id)| id)
}

fn function_name_for(scene_name: &str) -> String {
    let mut name = slug(scene_name).replace('-', "_");
    if name
        .chars()
        .next()
        .map(|c| c.is_ascii_digit())
        .unwrap_or(true)
    {
        name = format!("scene_{name}");
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_project() -> (tempfile::TempDir, Project) {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("Cargo.toml"),
            "[package]\nname = \"autosave-test\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nbevy = \"0.20\"\n",
        )
        .unwrap();
        std::fs::create_dir_all(dir.path().join("assets")).unwrap();
        let project = Project::open(dir.path()).unwrap();
        (dir, project)
    }

    #[test]
    fn autosave_writes_when_due_and_dirty() {
        let ctx = egui::Context::default();
        let (_dir, project) = temp_project();
        let mut app = ForgeApp::new_for_test(&ctx, SceneDoc::new("Autosave"));
        app.assets = AssetIndex::scan(&project.assets_dir);
        app.project = Some(project);
        app.session.edit("add", |doc| {
            doc.add_entity("Root", None);
        });
        app.config.autosave_secs = 1;
        app.last_autosave = Some(Instant::now() - Duration::from_secs(5));
        app.autosave();
        let path = app.project.as_ref().unwrap().autosave_path();
        assert!(path.is_file(), "autosave file should exist at {path:?}");
    }

    #[test]
    fn dirty_navigation_is_prompted_before_replacing_the_scene() {
        let ctx = egui::Context::default();
        let mut app = ForgeApp::new_for_test(&ctx, SceneDoc::new("Dirty"));
        app.session.edit("add", |doc| {
            doc.add_entity("Keep me", None);
        });
        app.request_navigation(PendingNavigation::NewScene(ProjectTemplate::Empty));
        assert!(app.pending_navigation.is_some());
        assert_eq!(app.session.doc().entities.len(), 1);
        assert_eq!(app.session.doc().name, "Dirty");
    }
}
