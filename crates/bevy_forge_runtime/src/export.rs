//! Export the live scene to BSN or imperative Rust (T23, M2 Live).
//!
//! | Shortcut | Format | File |
//! |---|---|---|
//! | `Ctrl+E` | Bevy 0.20 BSN (`bsn!` / `bsn_list!`) | `exports/<slug>-bsn.rs` |
//! | `Ctrl+Shift+E` | Imperative `Commands::spawn` Rust | `exports/<slug>-rust.rs` |
//!
//! The generated code comes from the core exporters
//! ([`bevy_forge_core::codegen::ExportFormat`]); this module only decides when to
//! run them and where to write the result. Before generating, live ECS edits are
//! synced back into the document with [`sync_doc_from_ecs`], so an export matches
//! what the viewport currently shows (the same sync `Ctrl+S` performs).
//!
//! Files are always written below `project.root/exports/`: the slug is sanitised
//! with [`bevy_forge_core::project::slugify`] and the resolved directory is
//! canonicalised and checked against the project root before writing, so a
//! crafted scene name cannot escape the project. Exporting without a loaded
//! [`SceneDocument`] is a no-op.

use std::{
    ffi::OsString,
    fmt, io,
    path::{Component, Path, PathBuf},
};

use bevy::prelude::*;
use bevy_forge_core::{
    codegen::{CodegenOptions, ExportFormat},
    project::slugify,
    CodegenError,
};

use crate::{
    plugin::{editor_active, EditorState},
    scene::{sync_doc_from_ecs, SceneDocument},
};

/// Project-relative directory that receives generated files.
pub const EXPORTS_DIR: &str = "exports";

/// Paths of the most recent successful exports.
#[derive(Resource, Debug, Default)]
pub struct ExportState {
    /// Last file written by `Ctrl+E` (BSN).
    pub last_bsn: Option<PathBuf>,
    /// Last file written by `Ctrl+Shift+E` (Rust).
    pub last_rust: Option<PathBuf>,
}

/// Errors from an export attempt.
#[derive(Debug)]
pub enum ExportError {
    /// The core code generator rejected the document.
    Codegen(CodegenError),
    /// The generated file could not be written.
    Io(io::Error),
    /// The computed path would leave the project root.
    OutsideProject(PathBuf),
}

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Codegen(error) => write!(f, "code generation failed: {error}"),
            Self::Io(error) => write!(f, "write failed: {error}"),
            Self::OutsideProject(path) => write!(
                f,
                "refusing to write outside the project root: {}",
                path.display()
            ),
        }
    }
}

impl std::error::Error for ExportError {}

impl From<CodegenError> for ExportError {
    fn from(error: CodegenError) -> Self {
        Self::Codegen(error)
    }
}

impl From<io::Error> for ExportError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Installs the `Ctrl+E` / `Ctrl+Shift+E` export hotkeys.
pub struct ExportPlugin;

impl Plugin for ExportPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<ExportState>()
            // `EditorPlugin` installs this too; initializing it here keeps the
            // plugin self-contained for standalone apps and unit tests.
            .init_resource::<EditorState>()
            .add_systems(Update, export_shortcut.run_if(editor_active));
    }
}

/// Resolves the export hotkey; `None` when neither chord was pressed.
fn export_request(keys: &ButtonInput<KeyCode>) -> Option<ExportFormat> {
    if !keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight])
        || !keys.just_pressed(KeyCode::KeyE)
    {
        return None;
    }
    let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    Some(if shift {
        ExportFormat::Rust
    } else {
        ExportFormat::Bsn
    })
}

/// `Ctrl+E` exports BSN; `Ctrl+Shift+E` exports imperative Rust.
///
/// The live ECS is synced into the document first when a [`SceneDocument`]
/// exists; without one the shortcut does nothing.
fn export_shortcut(
    keys: Res<ButtonInput<KeyCode>>,
    document: Option<ResMut<SceneDocument>>,
    mut state: ResMut<ExportState>,
    names: Query<&Name>,
    transforms: Query<&Transform>,
    visibilities: Query<&Visibility>,
) {
    let Some(format) = export_request(&keys) else {
        return;
    };
    let Some(mut document) = document else {
        return;
    };

    // Export what the viewport shows, not a stale document.
    let synced = sync_doc_from_ecs(&mut document, &names, &transforms, &visibilities);
    debug!("export: synced {synced} entities from the live ECS");

    match write_export(&document, format) {
        Ok((path, bytes)) => {
            info!("export: wrote {} ({bytes} bytes)", path.display());
            match format {
                ExportFormat::Bsn => state.last_bsn = Some(path),
                ExportFormat::Rust => state.last_rust = Some(path),
            }
        }
        Err(error) => warn!("export: failed: {error}"),
    }
}

/// Generates `format` from the document and writes it below `<root>/exports/`.
///
/// Returns the written path and the number of bytes written.
pub fn write_export(
    document: &SceneDocument,
    format: ExportFormat,
) -> Result<(PathBuf, usize), ExportError> {
    let code = format.generate(&document.doc, &CodegenOptions::default())?;
    let path = export_path(&document.project.root, &document.doc.name, format)?;
    let Some(directory) = path.parent() else {
        return Err(ExportError::OutsideProject(path));
    };
    std::fs::create_dir_all(directory)?;

    // Canonicalise the directory before writing so an in-project symlink cannot
    // redirect the export outside the root.
    let root = document.project.root.canonicalize()?;
    let directory = directory.canonicalize()?;
    if !directory.starts_with(&root) {
        return Err(ExportError::OutsideProject(directory));
    }
    let Some(file_name) = path.file_name().map(OsString::from) else {
        return Err(ExportError::OutsideProject(path));
    };
    let path = directory.join(file_name);
    std::fs::write(&path, code.as_bytes())?;
    Ok((path, code.len()))
}

/// Full path of the generated file for `scene_name` inside `project_root`.
///
/// The name is slugified, so separators and `..` cannot survive into the file
/// path; the result is additionally normalized and checked against the root.
pub fn export_path(
    project_root: &Path,
    scene_name: &str,
    format: ExportFormat,
) -> Result<PathBuf, ExportError> {
    let directory = project_root.join(EXPORTS_DIR);
    let path = normalize_lexical(&directory.join(export_file_name(scene_name, format)));
    if !path.starts_with(project_root) {
        return Err(ExportError::OutsideProject(path));
    }
    Ok(path)
}

/// File name (without the `exports/` directory) for one export format.
pub fn export_file_name(scene_name: &str, format: ExportFormat) -> String {
    let tag = match format {
        ExportFormat::Bsn => "bsn",
        ExportFormat::Rust => "rust",
    };
    format!("{}-{tag}.rs", slugify(scene_name))
}

/// Lexically removes `.` / `..` components without touching the filesystem.
fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use std::{
        collections::HashMap,
        path::Path,
        sync::atomic::{AtomicU64, Ordering},
    };

    use super::*;
    use crate::scene::{SceneDocument, DEFAULT_SCENE};

    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

    /// A throwaway Bevy project on disk, removed on drop.
    struct TempProject {
        root: PathBuf,
    }

    impl TempProject {
        fn new(label: &str) -> Self {
            let unique = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!(
                "forge-t23-export-{label}-{}-{unique}",
                std::process::id()
            ));
            std::fs::create_dir_all(&root).expect("create temp project dir");
            std::fs::write(
                root.join("Cargo.toml"),
                "[package]\nname = \"forge-t23-test\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nbevy = \"0.20\"\n",
            )
            .expect("write temp Cargo.toml");
            Self { root }
        }

        fn open(&self) -> bevy_forge_core::Project {
            bevy_forge_core::Project::open(&self.root).expect("temp project must open")
        }
    }

    impl Drop for TempProject {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn demo_project_root() -> PathBuf {
        PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/demo-project"
        ))
    }

    fn garden_document(project: bevy_forge_core::Project) -> SceneDocument {
        let demo = bevy_forge_core::Project::open(demo_project_root()).expect("demo project");
        let doc = demo
            .load_scene(demo.root.join(DEFAULT_SCENE))
            .expect("garden scene must load");
        SceneDocument {
            doc,
            project,
            scene_path: PathBuf::from(DEFAULT_SCENE),
            save_path: PathBuf::from("scenes/out.forge.ron"),
            entities: HashMap::new(),
            loaded: true,
        }
    }

    /// A one-root document named like the garden demo, so the generated BSN
    /// uses `bsn!` and the output path is `garden-demo-{bsn,rust}.rs`.
    fn single_root_document(project: bevy_forge_core::Project) -> SceneDocument {
        use bevy_forge_core::{ComponentData, Mesh3dData, SceneDoc};

        let mut doc = SceneDoc::new("Garden Demo");
        let cube = doc.add_entity("Export Cube", None);
        doc.add_component(cube, ComponentData::Mesh3d(Mesh3dData::default()));
        SceneDocument {
            doc,
            project,
            scene_path: PathBuf::from(DEFAULT_SCENE),
            save_path: PathBuf::from("scenes/out.forge.ron"),
            entities: HashMap::new(),
            loaded: true,
        }
    }

    fn export_app(document: Option<SceneDocument>) -> App {
        let mut app = App::new();
        app.init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<EditorState>();
        if let Some(document) = document {
            app.insert_resource(document);
        }
        app.add_plugins(ExportPlugin);
        app
    }

    /// Runs one frame and clears `just_pressed`, matching `InputPlugin`.
    fn tick(app: &mut App) {
        app.update();
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .clear();
    }

    fn press(app: &mut App, keys: impl IntoIterator<Item = KeyCode>) {
        let mut input = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        input.reset_all();
        for key in keys {
            input.press(key);
        }
    }

    #[test]
    fn generated_bsn_contains_bsn_macro_and_rust_contains_commands() {
        // A single-root scene is the case where the core exporter emits `bsn!`;
        // multi-root scenes use `bsn_list!` (covered by the garden test below).
        let temp = TempProject::new("markers");
        let document = single_root_document(temp.open());

        let bsn = ExportFormat::Bsn
            .generate(&document.doc, &CodegenOptions::default())
            .expect("BSN generation must succeed");
        assert!(bsn.contains("bsn!"), "BSN export must use the bsn! macro");
        assert!(bsn.contains("Export Cube"));

        let rust = ExportFormat::Rust
            .generate(&document.doc, &CodegenOptions::default())
            .expect("Rust generation must succeed");
        assert!(rust.contains("Commands"), "Rust export must take Commands");
        assert!(rust.contains(".spawn("), "Rust export must spawn entities");
        assert!(rust.contains("Export Cube"));
    }

    #[test]
    fn garden_bsn_uses_list_macro_for_multiple_roots() {
        let demo = bevy_forge_core::Project::open(demo_project_root()).expect("demo project");
        let doc = demo
            .load_scene(demo.root.join(DEFAULT_SCENE))
            .expect("garden scene must load");
        assert!(doc.roots.len() > 1, "the garden scene has several roots");

        let bsn = ExportFormat::Bsn
            .generate(&doc, &CodegenOptions::default())
            .expect("BSN generation must succeed");
        assert!(
            bsn.contains("bsn_list!"),
            "multi-root scenes must use bsn_list!"
        );
        assert!(bsn.contains("Name(\"Camera\")"));
        assert!(bsn.contains("Name(\"Ground\")"));
    }

    #[test]
    fn slug_and_path_safety_keep_exports_inside_the_project() {
        let root = Path::new("/tmp/forge-t23/project");

        let bsn = export_path(root, "Garden Demo", ExportFormat::Bsn).expect("safe path");
        assert_eq!(bsn, root.join("exports/garden-demo-bsn.rs"));

        let rust = export_path(root, "Garden Demo", ExportFormat::Rust).expect("safe path");
        assert_eq!(rust, root.join("exports/garden-demo-rust.rs"));

        // Separators, dots and unicode never reach the file name.
        for name in [
            "../../etc/passwd",
            "..\\..\\windows\\system32",
            "My Scene!!",
            "***",
            "  ",
            "héllo/wörld",
        ] {
            let path = export_path(root, name, ExportFormat::Bsn).expect("slug must be safe");
            assert!(
                path.starts_with(root),
                "{name:?} must stay below the project root: {path:?}"
            );
            assert_eq!(
                path.parent(),
                Some(root.join("exports").as_path()),
                "{name:?} must stay in exports/"
            );
            let file_name = path.file_name().unwrap().to_string_lossy();
            assert!(
                file_name
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.'),
                "unsafe characters in {file_name:?}"
            );
            assert!(
                !file_name.contains(".."),
                "dot segments leaked into {path:?}"
            );
        }

        assert_eq!(export_file_name("***", ExportFormat::Bsn), "scene-bsn.rs");
        assert_eq!(
            export_file_name("../../evil Scene", ExportFormat::Rust),
            "evil-scene-rust.rs"
        );
    }

    #[test]
    fn ctrl_e_writes_bsn_and_ctrl_shift_e_writes_rust() {
        let temp = TempProject::new("write");
        let project = temp.open();
        let mut app = export_app(Some(single_root_document(project)));

        press(&mut app, [KeyCode::ControlLeft, KeyCode::KeyE]);
        tick(&mut app);

        let bsn_path = {
            let state = app.world().resource::<ExportState>();
            let path = state
                .last_bsn
                .clone()
                .expect("Ctrl+E must record the BSN path");
            assert!(state.last_rust.is_none());
            path
        };
        assert!(bsn_path.starts_with(&temp.root));
        assert!(bsn_path.ends_with("exports/garden-demo-bsn.rs"));
        let bsn = std::fs::read_to_string(&bsn_path).expect("BSN export file must exist");
        assert!(bsn.contains("bsn!"));
        assert_eq!(
            bsn.len(),
            std::fs::metadata(&bsn_path).unwrap().len() as usize
        );

        press(&mut app, [KeyCode::ControlLeft, KeyCode::KeyE]);
        tick(&mut app);
        // Without Shift the second press overwrites the BSN file.
        let state = app.world().resource::<ExportState>();
        assert_eq!(state.last_bsn.as_deref(), Some(bsn_path.as_path()));

        press(
            &mut app,
            [KeyCode::ControlLeft, KeyCode::ShiftLeft, KeyCode::KeyE],
        );
        tick(&mut app);

        let state = app.world().resource::<ExportState>();
        let rust_path = state
            .last_rust
            .clone()
            .expect("Ctrl+Shift+E must record the Rust path");
        assert!(rust_path.starts_with(&temp.root));
        assert!(rust_path.ends_with("exports/garden-demo-rust.rs"));
        let rust = std::fs::read_to_string(&rust_path).expect("Rust export file must exist");
        assert!(rust.contains("Commands"));
        assert!(rust.contains(".spawn("));

        // The garden source scene itself is untouched.
        let demo = bevy_forge_core::Project::open(demo_project_root()).expect("demo project");
        assert!(demo.root.join(DEFAULT_SCENE).is_file());
    }

    #[test]
    fn export_without_a_document_is_a_no_op() {
        let mut app = export_app(None);

        press(&mut app, [KeyCode::ControlLeft, KeyCode::KeyE]);
        tick(&mut app);
        press(
            &mut app,
            [KeyCode::ControlLeft, KeyCode::ShiftLeft, KeyCode::KeyE],
        );
        tick(&mut app);

        let state = app.world().resource::<ExportState>();
        assert!(state.last_bsn.is_none());
        assert!(state.last_rust.is_none());
    }

    #[test]
    fn export_is_ignored_while_the_editor_is_disabled() {
        let temp = TempProject::new("disabled");
        let project = temp.open();
        let mut app = export_app(Some(garden_document(project)));
        app.world_mut().resource_mut::<EditorState>().enabled = false;

        press(&mut app, [KeyCode::ControlLeft, KeyCode::KeyE]);
        tick(&mut app);

        assert!(app.world().resource::<ExportState>().last_bsn.is_none());
        assert!(
            !temp.root.join("exports/garden-demo-bsn.rs").exists(),
            "disabled editor must not write files"
        );
    }
}
