//! Headless end-to-end UI tests for Bevy Forge.
//!
//! These tests drive the real [`ForgeApp`] through `egui::Context::run` with no
//! window, GPU, display or network. They cover:
//!
//! * render smoke at 1440x900 and 1000x640 in both 2D and 3D view modes,
//! * every panel/drawer toggle plus the command palette and all dialogs,
//! * app-level actions (undo/redo/duplicate/delete/view mode/grid),
//! * `.forge.ron` save/load round-trips through a temporary Bevy project,
//! * the unsaved-changes close guard and quit flags.
//!
//! Only the public editor API is used; panel internals are intentionally not
//! inspected. The tests are deterministic and independent (each builds its own
//! context/app) and finish in well under a second of CPU time.

use std::path::{Path, PathBuf};
use std::sync::Once;

use bevy_forge_core::{samples, ComponentData, SceneDoc, SpriteData, Transform, Vec3};
use bevy_forge_editor::action::Action;
use bevy_forge_editor::app::ForgeApp;
use bevy_forge_editor::state::ViewMode;
use bevy_forge_editor::Screen;
use eframe::egui;

// ---------------------------------------------------------------------------
// Environment isolation
// ---------------------------------------------------------------------------

/// Point the editor config at a throwaway directory.
///
/// `ForgeApp::open_project` (and several toggle actions) persist the editor
/// preferences through `EditorConfig::save`, which honours `XDG_CONFIG_HOME`.
/// Keeping that inside a temp dir makes the tests hermetic and stops them from
/// adding temporary projects to the developer's real recent-projects list.
fn isolate_editor_config() {
    static INIT: Once = Once::new();
    INIT.call_once(|| {
        let dir =
            std::env::temp_dir().join(format!("bevy-forge-test-config-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create test config dir");
        std::env::set_var("XDG_CONFIG_HOME", &dir);
    });
}

// ---------------------------------------------------------------------------
// Headless frame driver
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
struct FrameStats {
    /// Number of top-level shapes emitted by egui this frame.
    shapes: usize,
    /// Number of tessellated, clipped primitives.
    clipped_primitives: usize,
    /// Number of tessellated meshes (text/rects/images become meshes).
    meshes: usize,
    /// Total vertex count across all tessellated meshes.
    vertices: usize,
    /// Area of the screen used by the panels this frame.
    used_rect: egui::Rect,
}

impl FrameStats {
    fn empty() -> Self {
        Self {
            shapes: 0,
            clipped_primitives: 0,
            meshes: 0,
            vertices: 0,
            used_rect: egui::Rect::NOTHING,
        }
    }
}

/// A `ForgeApp` plus the headless egui context driving it.
struct HeadlessEditor {
    ctx: egui::Context,
    app: ForgeApp,
    size: egui::Vec2,
    frame: u64,
}

impl HeadlessEditor {
    fn new(size: egui::Vec2, doc: SceneDoc) -> Self {
        let ctx = egui::Context::default();
        let app = ForgeApp::new_for_test(&ctx, doc);
        Self {
            ctx,
            app,
            size,
            frame: 0,
        }
    }

    fn dispatch(&mut self, action: Action) {
        let ctx = self.ctx.clone();
        self.app.dispatch_action(&ctx, action);
    }

    fn frame(&mut self) -> FrameStats {
        self.frame_with_events(Vec::new())
    }

    fn frame_with_events(&mut self, events: Vec<egui::Event>) -> FrameStats {
        self.frame += 1;
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.size));
        raw.viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(1.0);
        // Deterministic, monotonically increasing time keeps animations/toasts stable.
        raw.time = Some(self.frame as f64 / 60.0);
        raw.predicted_dt = 1.0 / 60.0;
        raw.events = events;

        let ctx = self.ctx.clone();
        let output = ctx.run(raw, |ctx| self.app.ui(ctx));
        let shape_count = output.shapes.len();
        let clipped = ctx.tessellate(output.shapes, output.pixels_per_point);
        let mut meshes = 0usize;
        let mut vertices = 0usize;
        for primitive in &clipped {
            if let egui::epaint::Primitive::Mesh(mesh) = &primitive.primitive {
                meshes += 1;
                vertices += mesh.vertices.len();
            }
        }
        FrameStats {
            shapes: shape_count,
            clipped_primitives: clipped.len(),
            meshes,
            vertices,
            used_rect: ctx.used_rect(),
        }
    }

    fn frames(&mut self, count: usize) -> FrameStats {
        let mut last = FrameStats::empty();
        for _ in 0..count {
            last = self.frame();
        }
        last
    }

    /// Render one frame and assert it painted something tessellable.
    fn expect_frame(&mut self, context: &str) -> FrameStats {
        let stats = self.frame();
        assert!(
            stats.shapes > 0,
            "{context}: the frame produced no egui shapes"
        );
        assert!(
            stats.clipped_primitives > 0,
            "{context}: tessellation produced no clipped primitives"
        );
        assert!(
            stats.meshes > 0 && stats.vertices > 0,
            "{context}: tessellation produced no mesh vertices"
        );
        assert!(
            stats.used_rect.is_finite(),
            "{context}: non-finite used rect {:?}",
            stats.used_rect
        );
        stats
    }
}

fn key_event(key: egui::Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }
}

fn assert_rendered(app: &ForgeApp, stats: &FrameStats, label: &str, size: egui::Vec2) {
    assert!(
        stats.shapes > 0,
        "{label} at {size:?}: expected at least one painted egui shape"
    );
    assert!(
        stats.clipped_primitives > 0 && stats.meshes > 0 && stats.vertices > 0,
        "{label} at {size:?}: tessellation was empty (shapes={}, prims={}, meshes={}, verts={})",
        stats.shapes,
        stats.clipped_primitives,
        stats.meshes,
        stats.vertices
    );
    assert!(
        stats.used_rect.is_finite() && stats.used_rect.is_positive(),
        "{label} at {size:?}: used rect is not a finite, positive area: {:?}",
        stats.used_rect
    );

    let viewport = app.ui.viewport_rect;
    assert!(
        viewport.is_finite(),
        "{label} at {size:?}: viewport rect is non-finite: {viewport:?}"
    );
    assert!(
        viewport.width() > 1.0 && viewport.height() > 1.0,
        "{label} at {size:?}: viewport rect has no area: {viewport:?}"
    );
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
    assert!(
        viewport.intersects(screen),
        "{label} at {size:?}: viewport rect {viewport:?} does not intersect the {size:?} screen"
    );
    eprintln!(
        "render-smoke {label} {size:?}: shapes={} prims={} meshes={} verts={} used={:?} viewport={:?}",
        stats.shapes, stats.clipped_primitives, stats.meshes, stats.vertices,
        stats.used_rect, viewport
    );
}

// ---------------------------------------------------------------------------
// 1. Render smoke
// ---------------------------------------------------------------------------

#[test]
fn render_smoke_both_sizes_and_view_modes() {
    isolate_editor_config();

    for size in [egui::vec2(1440.0, 900.0), egui::vec2(1000.0, 640.0)] {
        // 2D demo: starts in 2D, renders, then switches to the 3D viewport.
        let mut editor = HeadlessEditor::new(size, samples::platformer_demo());
        assert_eq!(editor.app.screen, Screen::Editor);
        assert_eq!(editor.app.ui.view_mode, ViewMode::TwoD);

        let stats = editor.frames(8);
        assert_rendered(&editor.app, &stats, "platformer demo (2D)", size);

        editor.dispatch(Action::SetViewMode(ViewMode::ThreeD));
        assert_eq!(editor.app.ui.view_mode, ViewMode::ThreeD);
        let stats = editor.frames(6);
        assert_rendered(&editor.app, &stats, "platformer demo (3D)", size);

        // 3D demo: the full garden scene rendered by the 3D viewport.
        let mut editor = HeadlessEditor::new(size, samples::garden_demo());
        editor.dispatch(Action::SetViewMode(ViewMode::ThreeD));
        assert_eq!(editor.app.ui.view_mode, ViewMode::ThreeD);
        let stats = editor.frames(8);
        assert_rendered(&editor.app, &stats, "garden demo (3D)", size);
    }
}

// ---------------------------------------------------------------------------
// 2. Panels, palette and dialogs
// ---------------------------------------------------------------------------

#[test]
fn panel_toggles_palette_and_dialogs_render() {
    isolate_editor_config();

    let mut editor = HeadlessEditor::new(egui::vec2(1280.0, 800.0), samples::platformer_demo());
    editor.frames(4);

    // Assets drawer.
    assert!(
        editor.app.ui.show_assets,
        "assets drawer is visible by default"
    );
    editor.dispatch(Action::ToggleAssets);
    assert!(
        !editor.app.ui.show_assets,
        "ToggleAssets must hide the asset drawer"
    );
    editor.expect_frame("assets drawer hidden");
    editor.dispatch(Action::ToggleAssets);
    assert!(editor.app.ui.show_assets);
    editor.expect_frame("assets drawer visible");

    // Left hierarchy panel.
    assert!(editor.app.ui.show_left_panel);
    editor.dispatch(Action::ToggleLeftPanel);
    assert!(!editor.app.ui.show_left_panel);
    editor.expect_frame("hierarchy panel hidden");
    editor.dispatch(Action::ToggleLeftPanel);
    assert!(editor.app.ui.show_left_panel);
    editor.expect_frame("hierarchy panel visible");

    // Right inspector panel.
    assert!(editor.app.ui.show_right_panel);
    editor.dispatch(Action::ToggleRightPanel);
    assert!(!editor.app.ui.show_right_panel);
    editor.expect_frame("inspector panel hidden");
    editor.dispatch(Action::ToggleRightPanel);
    assert!(editor.app.ui.show_right_panel);
    editor.expect_frame("inspector panel visible");

    // Grid and snapping flags (both render in the viewport).
    let grid = editor.app.ui.show_grid;
    editor.dispatch(Action::ToggleGrid);
    assert_eq!(
        editor.app.ui.show_grid, !grid,
        "ToggleGrid must flip the flag"
    );
    editor.expect_frame("grid off");
    editor.dispatch(Action::ToggleGrid);
    assert_eq!(editor.app.ui.show_grid, grid);
    editor.expect_frame("grid on");

    let snap = editor.app.ui.snap_to_grid;
    editor.dispatch(Action::ToggleSnap);
    assert_eq!(
        editor.app.ui.snap_to_grid, !snap,
        "ToggleSnap must flip the flag"
    );
    editor.expect_frame("snap on");
    editor.dispatch(Action::ToggleSnap);
    assert_eq!(editor.app.ui.snap_to_grid, snap);

    // Command palette: opened by action, closed by Escape.
    editor.dispatch(Action::OpenCommandPalette);
    assert!(editor.app.palette.open, "palette must open");
    editor.expect_frame("command palette open");
    let stats = editor.frame_with_events(vec![key_event(egui::Key::Escape)]);
    assert!(
        !editor.app.palette.open,
        "Escape must close the command palette"
    );
    assert!(stats.shapes > 0, "closing frame must still paint");
    editor.expect_frame("command palette closed");

    // Save-as dialog.
    editor.dispatch(Action::OpenSaveAsDialog);
    assert!(editor.app.dialogs.save_as_open, "Save As must open");
    assert!(
        !editor.app.dialogs.save_as_path.is_empty(),
        "Save As pre-fills a path"
    );
    editor.expect_frame("save-as dialog open");
    editor.app.dialogs.save_as_open = false;
    editor.expect_frame("save-as dialog closed");

    // Open-project dialog.
    editor.dispatch(Action::OpenProjectDialog);
    assert!(editor.app.dialogs.open_project_open);
    editor.expect_frame("open-project dialog open");
    editor.app.dialogs.open_project_open = false;
    editor.expect_frame("open-project dialog closed");

    // Open-scene dialog.
    editor.dispatch(Action::OpenSceneDialog);
    assert!(editor.app.dialogs.open_scene_open);
    editor.expect_frame("open-scene dialog open");
    editor.app.dialogs.open_scene_open = false;
    editor.expect_frame("open-scene dialog closed");

    // Export dialog (exercises code generation for the preview).
    editor.dispatch(Action::OpenExportDialog(bevy_forge_core::ExportFormat::Bsn));
    assert!(editor.app.export.dialog_open, "export dialog must open");
    assert!(
        editor.app.export.code.is_some() || editor.app.export.error.is_some(),
        "export dialog must have a preview or an error"
    );
    editor.expect_frame("export dialog open");
    editor.app.export.dialog_open = false;
    editor.expect_frame("export dialog closed");

    // Shortcuts + about dialogs.
    editor.dispatch(Action::ShowShortcuts);
    assert!(editor.app.dialogs.shortcuts_open);
    editor.expect_frame("shortcuts dialog open");
    editor.app.dialogs.shortcuts_open = false;
    editor.expect_frame("shortcuts dialog closed");

    editor.dispatch(Action::ShowAbout);
    assert!(editor.app.dialogs.about_open);
    editor.expect_frame("about dialog open");
    editor.app.dialogs.about_open = false;
    let stats = editor.expect_frame("all dialogs closed");

    // Everything restored: the viewport is still laid out after all toggles.
    assert!(
        editor.app.ui.viewport_rect.is_positive(),
        "viewport rect must be laid out after all toggles: {:?}",
        editor.app.ui.viewport_rect
    );
    assert!(stats.shapes > 0);
}

// ---------------------------------------------------------------------------
// 3. Actions
// ---------------------------------------------------------------------------

#[test]
fn actions_undo_redo_duplicate_delete_and_flags() {
    isolate_editor_config();

    let mut editor = HeadlessEditor::new(egui::vec2(1280.0, 800.0), samples::platformer_demo());
    editor.frames(2);

    let base_entities = editor.app.session.doc().entities.len();
    assert!(base_entities > 0, "demo scene must have entities");

    // -- Undo / redo after an edit -----------------------------------------
    let player = editor
        .app
        .session
        .doc()
        .find_by_name("Player")
        .expect("platformer demo contains a Player entity");
    editor.app.ui.selection.select_only(player);
    editor.app.session.edit("Rename Player", |doc| {
        doc.rename(player, "Hero");
    });
    assert!(editor.app.session.can_undo());
    assert!(editor.app.session.is_dirty());
    assert_eq!(editor.app.session.undo_label(), Some("Rename Player"));

    editor.dispatch(Action::Undo);
    assert!(
        editor.app.session.doc().find_by_name("Player").is_some(),
        "Undo must restore the original name"
    );
    assert!(
        editor.app.ui.selection.contains(player),
        "selection survives undo when the entity still exists"
    );
    assert!(editor.app.session.can_redo());
    assert_eq!(editor.app.session.redo_label(), Some("Rename Player"));
    editor.expect_frame("after undo");

    editor.dispatch(Action::Redo);
    assert!(
        editor.app.session.doc().find_by_name("Hero").is_some(),
        "Redo must reapply the renamed entity"
    );
    editor.expect_frame("after redo");

    // -- View mode flags ----------------------------------------------------
    editor.dispatch(Action::SetViewMode(ViewMode::ThreeD));
    assert_eq!(editor.app.ui.view_mode, ViewMode::ThreeD);
    editor.expect_frame("3D view mode");
    assert!(
        editor.app.ui.viewport_rect.is_positive(),
        "3D viewport rect must be laid out: {:?}",
        editor.app.ui.viewport_rect
    );
    editor.dispatch(Action::SetViewMode(ViewMode::TwoD));
    assert_eq!(editor.app.ui.view_mode, ViewMode::TwoD);
    editor.expect_frame("2D view mode");

    // -- Grid toggle --------------------------------------------------------
    let grid = editor.app.ui.show_grid;
    editor.dispatch(Action::ToggleGrid);
    assert_eq!(editor.app.ui.show_grid, !grid);
    editor.dispatch(Action::ToggleGrid);
    assert_eq!(editor.app.ui.show_grid, grid);

    // -- Duplicate (deep copy of Player + child Hat) ------------------------
    assert_eq!(editor.app.ui.selection.len(), 1);
    editor.dispatch(Action::DuplicateSelection);
    assert_eq!(
        editor.app.session.doc().entities.len(),
        base_entities + 2,
        "duplicating Player must also duplicate its child Hat"
    );
    let after_duplicate = editor.app.session.doc().entities.len();
    let selection_after_duplicate = editor.app.ui.selection.len();
    assert_eq!(
        editor.app.ui.selection.len(),
        1,
        "the duplicated subtree root becomes the selection"
    );
    let duplicate = editor
        .app
        .ui
        .selection
        .primary()
        .expect("duplicate becomes primary");
    assert_ne!(duplicate, player);
    assert!(editor.app.session.doc().entity(duplicate).is_some());
    assert_eq!(editor.app.session.undo_label(), Some("Duplicate entities"));
    editor.expect_frame("after duplicate");

    // -- Delete selection ---------------------------------------------------
    editor.dispatch(Action::DeleteSelection);
    assert_eq!(
        editor.app.session.doc().entities.len(),
        base_entities,
        "deleting the duplicate removes the copied subtree"
    );
    assert!(editor.app.ui.selection.is_empty());
    assert_eq!(editor.app.session.undo_label(), Some("Delete entities"));
    editor.expect_frame("after delete");
    let after_delete = editor.app.session.doc().entities.len();

    editor.dispatch(Action::Undo);
    assert_eq!(
        editor.app.session.doc().entities.len(),
        base_entities + 2,
        "undo restores the deleted duplicate subtree"
    );
    let after_undo_delete = editor.app.session.doc().entities.len();
    editor.dispatch(Action::Redo);
    assert_eq!(
        editor.app.session.doc().entities.len(),
        base_entities,
        "redo deletes it again"
    );
    eprintln!(
        "actions: base_entities={base_entities}, after_duplicate={after_duplicate} \
         selection_after_duplicate={selection_after_duplicate}, after_delete={after_delete}, \
         after_undo_delete={after_undo_delete}, after_redo_delete={}",
        editor.app.session.doc().entities.len()
    );

    // -- Palette command path ----------------------------------------------
    editor.dispatch(Action::OpenCommandPalette);
    assert!(editor.app.palette.open);
    editor.expect_frame("palette via action");
    editor.frame_with_events(vec![key_event(egui::Key::Escape)]);
    assert!(!editor.app.palette.open);

    // -- Save without a project must ask for a path -------------------------
    editor.dispatch(Action::Save);
    assert!(
        editor.app.dialogs.save_as_open,
        "Save without a project must open the Save As dialog"
    );
}

// ---------------------------------------------------------------------------
// 4. Persistence
// ---------------------------------------------------------------------------

/// Create a minimal Bevy project on disk and return its root.
fn write_temp_project(dir: &Path) -> PathBuf {
    std::fs::write(
        dir.join("Cargo.toml"),
        "[package]\n\
         name = \"forge-test\"\n\
         version = \"0.1.0\"\n\
         edition = \"2021\"\n\
         \n\
         [dependencies]\n\
         bevy = \"0.20.0\"\n",
    )
    .expect("write Cargo.toml");
    std::fs::create_dir_all(dir.join("assets")).expect("create assets dir");
    std::fs::create_dir_all(dir.join("scenes")).expect("create scenes dir");
    dir.to_path_buf()
}

#[test]
fn persistence_save_load_round_trip_and_corrupt_file() {
    isolate_editor_config();

    let temp = tempfile::tempdir().expect("temp dir");
    let root = write_temp_project(temp.path());

    // First session: open the project, author a scene, save it.
    let ctx = egui::Context::default();
    let mut app = ForgeApp::new_for_test(&ctx, samples::empty_scene());
    assert!(
        app.open_project(&root),
        "open_project must accept a Bevy project"
    );
    assert_eq!(app.screen, Screen::Editor);
    let project = app.project.clone().expect("project is open");
    assert_eq!(project.name, "forge-test");
    assert_eq!(app.assets.len(), 0, "project assets dir is empty");

    app.session.edit("Build round-trip scene", |doc| {
        doc.name = "Round Trip".into();
        let level = doc.add_entity("Level", None);
        let level_node = doc.entity_mut(level).expect("level exists");
        level_node.transform = Transform::from_xyz(1.5, -2.25, 3.75);

        let crate_id = doc.add_entity("Crate", Some(level));
        let crate_node = doc.entity_mut(crate_id).expect("crate exists");
        crate_node.transform = Transform {
            translation: Vec3::new(0.5, 1.0, -0.5),
            rotation: Vec3::new(0.0, 45.0, 0.0),
            scale: Vec3::new(2.0, 2.0, 2.0),
        };
        doc.add_component(crate_id, ComponentData::Sprite(SpriteData::default()));
        let camera = doc.add_entity("Camera", None);
        doc.add_component(camera, ComponentData::Camera2d);
    });
    assert!(app.session.is_dirty());

    let scene_path = project.scenes_dir().join("test.forge.ron");
    app.save_scene_to(&scene_path);
    assert!(
        scene_path.is_file(),
        "save_scene_to must write {}",
        scene_path.display()
    );
    assert!(!app.session.is_dirty(), "saving must clear the dirty flag");
    assert_eq!(
        app.current_scene_path.as_deref(),
        Some(scene_path.as_path()),
        "the saved path becomes the current scene"
    );
    assert_eq!(
        app.session.doc().check_integrity(),
        Vec::<String>::new(),
        "saved scene must be structurally valid"
    );
    eprintln!(
        "persistence: saved {} ({} entities, dirty={})",
        scene_path.display(),
        app.session.doc().entities.len(),
        app.session.is_dirty()
    );

    let saved_text = std::fs::read_to_string(&scene_path).expect("read saved scene");
    assert!(
        saved_text.contains("Round Trip"),
        "scene file must contain the scene name"
    );
    let loaded = project.load_scene(&scene_path).expect("reload scene");
    assert_eq!(loaded.name, "Round Trip");
    assert_eq!(loaded.entities.len(), 3);

    // Second session: reopen the project and the scene, compare the document.
    let ctx2 = egui::Context::default();
    let mut app2 = ForgeApp::new_for_test(&ctx2, samples::empty_scene());
    assert!(app2.open_project(&root), "reopen project");
    assert!(
        app2.current_scene_path.is_some(),
        "opening a project with a scene must auto-open it"
    );
    assert!(app2.open_scene(&scene_path), "explicitly reopen the scene");
    assert_eq!(app2.screen, Screen::Editor);
    assert!(!app2.session.is_dirty());

    let doc2 = app2.session.doc();
    assert_eq!(doc2.name, "Round Trip");
    assert_eq!(doc2.entities.len(), 3);
    assert_eq!(doc2.check_integrity(), Vec::<String>::new());

    let level = doc2.find_by_name("Level").expect("Level survives reload");
    let level_node = doc2.entity(level).expect("level node");
    assert_eq!(
        level_node.transform.translation,
        Vec3::new(1.5, -2.25, 3.75)
    );

    let crate_id = doc2.find_by_name("Crate").expect("Crate survives reload");
    let crate_node = doc2.entity(crate_id).expect("crate node");
    assert_eq!(crate_node.parent, Some(level));
    assert_eq!(crate_node.transform.translation, Vec3::new(0.5, 1.0, -0.5));
    assert_eq!(crate_node.transform.rotation, Vec3::new(0.0, 45.0, 0.0));
    assert_eq!(crate_node.transform.scale, Vec3::new(2.0, 2.0, 2.0));
    assert!(matches!(
        crate_node.component("sprite"),
        Some(ComponentData::Sprite(_))
    ));

    // Corrupt scene files must fail gracefully and leave the session untouched.
    let corrupt = root.join("scenes").join("corrupt.forge.ron");
    std::fs::write(&corrupt, "this is not a SceneDoc {{{").expect("write corrupt scene");
    app2.toasts.clear();
    let before_name = app2.session.doc().name.clone();
    let before_entities = app2.session.doc().entities.len();
    assert!(
        !app2.open_scene(&corrupt),
        "opening a corrupt scene must report failure"
    );
    assert_eq!(
        app2.session.doc().name,
        before_name,
        "session must be unchanged"
    );
    assert_eq!(
        app2.session.doc().entities.len(),
        before_entities,
        "session entity count must be unchanged"
    );
    assert_eq!(app2.screen, Screen::Editor, "the editor stays open");
    assert!(
        !app2.toasts.is_empty(),
        "a load failure must surface an error toast"
    );

    // Missing project / scene paths do not panic either.
    let mut bare = ForgeApp::new_for_test(&ctx2, samples::empty_scene());
    assert!(!bare.open_scene(&root.join("scenes/nope.forge.ron")));
    assert!(!bare.toasts.is_empty());
}

// ---------------------------------------------------------------------------
// 5. Close guard / quit flags
// ---------------------------------------------------------------------------

#[test]
fn close_guard_requests_confirmation_and_quit_flags() {
    isolate_editor_config();
    let ctx = egui::Context::default();

    // A clean editor quits immediately.
    let mut clean = ForgeApp::new_for_test(&ctx, samples::starter_2d());
    let mut frame = 0u64;
    run_one(&ctx, &mut clean, &mut frame);
    assert!(!clean.session.is_dirty());
    clean.dispatch_action(&ctx, Action::RequestQuit);
    assert!(clean.quit_now, "a clean editor quits without prompting");
    assert!(
        !clean.dialogs.confirm_quit_open,
        "no confirmation for a clean document"
    );

    // A dirty document asks for confirmation instead of quitting.
    let mut dirty = ForgeApp::new_for_test(&ctx, samples::starter_2d());
    dirty.session.edit("Add entity", |doc| {
        doc.add_entity("Extra", None);
    });
    assert!(dirty.session.is_dirty());
    dirty.dispatch_action(&ctx, Action::RequestQuit);
    assert!(
        dirty.dialogs.confirm_quit_open,
        "RequestQuit on a dirty document must open the confirmation dialog"
    );
    assert!(!dirty.quit_now, "the app must not quit before confirmation");
    assert!(!dirty.allow_close, "the close guard must stay armed");

    // The confirmation dialog renders without closing the context.
    let mut frame = 2u64;
    let stats = run_one(&ctx, &mut dirty, &mut frame);
    assert!(stats.shapes > 0, "the unsaved-changes dialog must paint");

    // Confirming via QuitNow sets both flags; the test ends without a window.
    dirty.dispatch_action(&ctx, Action::QuitNow);
    assert!(dirty.allow_close, "QuitNow must allow the close");
    assert!(dirty.quit_now, "QuitNow must request the quit");
    let stats = run_one(&ctx, &mut dirty, &mut frame);
    assert!(
        stats.shapes > 0,
        "the app keeps painting until eframe closes"
    );
}

/// One deterministic headless frame for a bare `ForgeApp` (close-guard test).
fn run_one(ctx: &egui::Context, app: &mut ForgeApp, frame: &mut u64) -> FrameStats {
    let mut raw = egui::RawInput::default();
    raw.screen_rect = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(1200.0, 760.0),
    ));
    raw.viewports
        .entry(egui::ViewportId::ROOT)
        .or_default()
        .native_pixels_per_point = Some(1.0);
    *frame += 1;
    raw.time = Some(*frame as f64 / 60.0);
    raw.predicted_dt = 1.0 / 60.0;
    let output = ctx.run(raw, |ctx| app.ui(ctx));
    let shapes = output.shapes.len();
    let clipped = ctx.tessellate(output.shapes, output.pixels_per_point);
    let mut meshes = 0usize;
    let mut vertices = 0usize;
    for primitive in &clipped {
        if let egui::epaint::Primitive::Mesh(mesh) = &primitive.primitive {
            meshes += 1;
            vertices += mesh.vertices.len();
        }
    }
    FrameStats {
        shapes,
        clipped_primitives: clipped.len(),
        meshes,
        vertices,
        used_rect: ctx.used_rect(),
    }
}
