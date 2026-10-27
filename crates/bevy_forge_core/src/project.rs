//! Opening Bevy projects and reading/writing `.forge.ron` scene files.

use crate::error::ProjectError;
use crate::scene::{SceneDoc, FORMAT_VERSION};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const SCENE_EXTENSION: &str = "forge.ron";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Project {
    pub root: PathBuf,
    pub name: String,
    pub assets_dir: PathBuf,
    pub bevy_version: Option<String>,
}

impl Project {
    /// Open a Bevy project rooted at `root`.
    ///
    /// A valid project has a `Cargo.toml` with a `bevy` dependency. The assets
    /// directory defaults to `<root>/assets` when it exists, otherwise `<root>`.
    pub fn open(root: impl AsRef<Path>) -> Result<Self, ProjectError> {
        let root = root
            .as_ref()
            .canonicalize()
            .map_err(|error| ProjectError::io(root.as_ref().to_path_buf(), error))?;
        let manifest_path = root.join("Cargo.toml");
        let manifest_text = std::fs::read_to_string(&manifest_path)
            .map_err(|_| ProjectError::NotAProject(root.clone()))?;
        let manifest: toml::Value = toml::from_str(&manifest_text)?;
        let bevy_version = bevy_dependency_version(&manifest);
        if bevy_version.is_none() {
            return Err(ProjectError::NotAProject(root));
        }
        let name = manifest
            .get("package")
            .and_then(|package| package.get("name"))
            .and_then(|name| name.as_str())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| {
                root.file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("Bevy project")
                    .to_string()
            });
        let assets_dir = if root.join("assets").is_dir() {
            root.join("assets")
        } else {
            root.clone()
        };
        Ok(Self {
            root,
            name,
            assets_dir,
            bevy_version,
        })
    }

    pub fn scenes_dir(&self) -> PathBuf {
        self.root.join("scenes")
    }

    pub fn forge_dir(&self) -> PathBuf {
        self.root.join(".forge")
    }

    pub fn autosave_path(&self) -> PathBuf {
        self.forge_dir().join("autosave.forge.ron")
    }

    /// Suggested path for a new scene with the given display name.
    pub fn scene_path(&self, name: &str) -> PathBuf {
        self.scenes_dir()
            .join(format!("{}.{SCENE_EXTENSION}", slugify(name)))
    }

    pub fn load_scene(&self, path: impl AsRef<Path>) -> Result<SceneDoc, ProjectError> {
        let path = path.as_ref();
        let text = std::fs::read_to_string(path)
            .map_err(|error| ProjectError::io(path.to_path_buf(), error))?;
        let mut doc: SceneDoc =
            ron::from_str(&text).map_err(|source| ProjectError::SceneParse {
                path: path.to_path_buf(),
                source,
            })?;
        // Be permissive with older files: normalise the format version but keep data.
        if doc.format_version == 0 {
            doc.format_version = FORMAT_VERSION;
        }
        Ok(doc)
    }

    /// Save a scene into the project's `scenes/` directory.
    ///
    /// Returns the path written. When `path` is `None`, the scene name is used.
    pub fn save_scene(&self, doc: &SceneDoc, path: Option<&Path>) -> Result<PathBuf, ProjectError> {
        let requested = match path {
            Some(path) if path.is_absolute() => path.to_path_buf(),
            Some(path) => self.root.join(path),
            None => self.scene_path(&doc.name),
        };
        let file_name = requested
            .file_name()
            .ok_or_else(|| ProjectError::SceneOutsideProject(requested.clone()))?
            .to_owned();
        if !file_name.to_string_lossy().ends_with(".forge.ron") {
            return Err(ProjectError::InvalidSceneExtension(requested));
        }

        // Reject lexical escapes before creating any directories outside the
        // project. `Path::starts_with` alone accepts `root/../outside`.
        let lexical = normalize_path(&requested);
        if !lexical.starts_with(&self.root) {
            return Err(ProjectError::SceneOutsideProject(lexical));
        }

        let parent = lexical.parent().unwrap_or(&self.root);
        // Check the nearest existing ancestor before creating directories, so a
        // symlinked parent cannot make us create directories outside the project
        // and only discover it afterwards.
        if let Some(existing) = nearest_existing_ancestor(parent) {
            let canonical = existing
                .canonicalize()
                .map_err(|error| ProjectError::io(existing.to_path_buf(), error))?;
            if !canonical.starts_with(&self.root) {
                return Err(ProjectError::SceneOutsideProject(lexical));
            }
        }
        std::fs::create_dir_all(parent)
            .map_err(|error| ProjectError::io(parent.to_path_buf(), error))?;
        // Resolve symlinks in the parent so an in-project symlink cannot redirect
        // the write outside the project.
        let canonical_parent = parent
            .canonicalize()
            .map_err(|error| ProjectError::io(parent.to_path_buf(), error))?;
        let path = canonical_parent.join(&file_name);
        if !path.starts_with(&self.root) {
            return Err(ProjectError::SceneOutsideProject(path));
        }

        let pretty = ron::ser::PrettyConfig::default()
            .new_line("\n".to_string())
            .indentor("  ".to_string())
            .struct_names(false);
        let text = ron::ser::to_string_pretty(doc, pretty)?;
        atomic_write(&path, text.as_bytes())
            .map_err(|error| ProjectError::io(path.clone(), error))?;
        Ok(path)
    }

    /// Resolve an editor-authored asset path (relative to `assets/`) to a file.
    pub fn resolve_asset(&self, asset_path: &str) -> PathBuf {
        self.assets_dir.join(asset_path)
    }

    /// Convert an absolute path inside the assets directory to a Bevy asset path.
    pub fn asset_path_for(&self, path: &Path) -> Option<String> {
        let relative = path.strip_prefix(&self.assets_dir).ok()?;
        let parts: Vec<String> = relative
            .components()
            .map(|component| component.as_os_str().to_string_lossy().to_string())
            .collect();
        Some(parts.join("/"))
    }

    /// All `.forge.ron` scenes directly inside `scenes/`.
    pub fn list_scenes(&self) -> Vec<PathBuf> {
        let mut scenes: Vec<PathBuf> = std::fs::read_dir(self.scenes_dir())
            .into_iter()
            .flatten()
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension().and_then(|ext| ext.to_str()) == Some("ron")
                    && path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .is_some_and(|name| name.ends_with(".forge.ron"))
            })
            .collect();
        scenes.sort();
        scenes
    }
}

/// Walk up from `start` looking for a directory with a `Cargo.toml`.
pub fn find_project_root(start: &Path) -> Option<PathBuf> {
    let start = if start.is_file() {
        start.parent()?
    } else {
        start
    };
    let mut current = Some(start);
    while let Some(dir) = current {
        if dir.join("Cargo.toml").is_file() {
            return Some(dir.to_path_buf());
        }
        current = dir.parent();
    }
    None
}

/// Extract the Bevy dependency version from a parsed Cargo.toml.
pub fn bevy_dependency_version(manifest: &toml::Value) -> Option<String> {
    let candidates = [
        manifest
            .get("dependencies")
            .and_then(|deps| deps.get("bevy")),
        manifest
            .get("workspace")
            .and_then(|workspace| workspace.get("dependencies"))
            .and_then(|deps| deps.get("bevy")),
        manifest
            .get("dev-dependencies")
            .and_then(|deps| deps.get("bevy")),
    ];
    for candidate in candidates.into_iter().flatten() {
        match candidate {
            toml::Value::String(version) => return Some(version.clone()),
            toml::Value::Table(table) => {
                if let Some(version) = table.get("version").and_then(|v| v.as_str()) {
                    return Some(version.to_string());
                }
                if table.get("path").is_some() {
                    return Some("path".to_string());
                }
                if table
                    .get("workspace")
                    .and_then(|value| value.as_bool())
                    .unwrap_or(false)
                {
                    return Some("workspace".to_string());
                }
            }
            _ => {}
        }
    }
    None
}

/// Sanitise a scene name into a portable file stem.
pub fn slugify(name: &str) -> String {
    let mut slug = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if c.is_whitespace() || matches!(c, '-' | '_' | '.') {
            if !slug.ends_with('-') && !slug.is_empty() {
                slug.push('-');
            }
        }
    }
    let slug = slug.trim_matches('-').to_string();
    if slug.is_empty() {
        "scene".to_string()
    } else {
        slug
    }
}

fn nearest_existing_ancestor(path: &Path) -> Option<&Path> {
    let mut current = Some(path);
    while let Some(candidate) = current {
        if candidate.exists() {
            return Some(candidate);
        }
        current = candidate.parent();
    }
    None
}

/// Lexically remove `.` and `..` components without touching the filesystem.
fn normalize_path(path: &Path) -> PathBuf {
    use std::path::Component;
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

fn atomic_write(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("scene.forge.ron");
    let temp = parent.join(format!(".{file_name}.tmp-{}", std::process::id()));
    std::fs::write(&temp, contents)?;
    std::fs::rename(&temp, path)?;
    Ok(())
}

/// A template used by `forge new`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectTemplate {
    #[default]
    Empty,
    TwoD,
    ThreeD,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_project(dir: &Path, name: &str) -> Project {
        std::fs::write(
            dir.join("Cargo.toml"),
            format!(
                "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nbevy = \"0.20\"\n"
            ),
        )
        .unwrap();
        std::fs::create_dir_all(dir.join("assets/textures")).unwrap();
        Project::open(dir).unwrap()
    }

    #[test]
    fn opens_bevy_project_and_reads_version() {
        let tmp = tempfile::tempdir().unwrap();
        let project = write_project(tmp.path(), "demo");
        assert_eq!(project.name, "demo");
        assert_eq!(project.bevy_version.as_deref(), Some("0.20"));
        assert_eq!(project.assets_dir, tmp.path().join("assets"));
    }

    #[test]
    fn rejects_directory_without_bevy() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::write(tmp.path().join("Cargo.toml"), "[package]\nname=\"x\"\n").unwrap();
        assert!(matches!(
            Project::open(tmp.path()),
            Err(ProjectError::NotAProject(_))
        ));
    }

    #[test]
    fn scene_save_and_load_round_trip() {
        let tmp = tempfile::tempdir().unwrap();
        let project = write_project(tmp.path(), "demo");
        let mut doc = SceneDoc::new("Level 01");
        doc.add_entity("Player", None);
        let path = project.save_scene(&doc, None).unwrap();
        assert_eq!(path, project.scenes_dir().join("level-01.forge.ron"));
        let loaded = project.load_scene(&path).unwrap();
        assert_eq!(loaded, doc);
        assert_eq!(project.list_scenes(), vec![path]);
    }

    #[test]
    fn asset_paths_are_relative_to_assets_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let project = write_project(tmp.path(), "demo");
        let abs = project.assets_dir.join("textures/hero.png");
        assert_eq!(
            project.asset_path_for(&abs).as_deref(),
            Some("textures/hero.png")
        );
        assert_eq!(project.resolve_asset("textures/hero.png"), abs);
    }

    #[test]
    fn slugify_is_safe() {
        assert_eq!(slugify("Level 01"), "level-01");
        assert_eq!(slugify("My Scene!!"), "my-scene");
        assert_eq!(slugify("***"), "scene");
    }

    #[test]
    fn manifest_can_have_version_table() {
        let manifest: toml::Value =
            toml::from_str("[dependencies.bevy]\nversion = \"0.20\"\nfeatures = [\"2d\"]\n")
                .unwrap();
        assert_eq!(bevy_dependency_version(&manifest).as_deref(), Some("0.20"));
    }
}
