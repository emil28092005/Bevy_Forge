//! Project scaffolding for `forge new`.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use bevy_forge_core::codegen::{CodegenOptions, ExportFormat};
use bevy_forge_core::{samples, Project, ProjectTemplate};

/// Default scene written into a freshly scaffolded project.
const DEMO_SCENE_FILE: &str = "demo.forge.ron";

/// A project created by [`create`].
pub(crate) struct CreatedProject {
    pub name: String,
    pub root: PathBuf,
    pub scene_path: PathBuf,
}

/// Create a Bevy 0.20 project in `dir` with a starter scene for `template`.
///
/// `dir` must not exist yet or must be an empty directory. Existing content is
/// never overwritten: the emptiness check runs before the first write.
pub(crate) fn create(
    dir: &Path,
    name: Option<&str>,
    template: ProjectTemplate,
) -> Result<CreatedProject> {
    ensure_empty_target(dir)?;
    let package_name = match name {
        Some(name) => validate_package_name(name)?,
        None => default_package_name(dir),
    };

    fs::create_dir_all(dir)
        .with_context(|| format!("could not create target directory {}", dir.display()))?;
    for subdirectory in ["src", "assets", "scenes"] {
        fs::create_dir_all(dir.join(subdirectory))
            .with_context(|| format!("could not create {}", dir.join(subdirectory).display()))?;
    }

    write_file(&dir.join("Cargo.toml"), &manifest(&package_name))?;
    write_file(&dir.join("assets/.gitkeep"), "")?;
    write_file(&dir.join(".gitignore"), GITIGNORE)?;
    write_file(&dir.join("README.md"), &readme(&package_name, template))?;

    // Re-open the project so the starter scene goes through the same atomic
    // serialisation path the editor uses.
    let project = Project::open(dir).with_context(|| {
        format!(
            "could not open the newly created project at {}",
            dir.display()
        )
    })?;
    let document = samples::for_template(template);
    let scene_path = project.scenes_dir().join(DEMO_SCENE_FILE);
    project
        .save_scene(&document, Some(&scene_path))
        .with_context(|| {
            format!(
                "could not write the starter scene to {}",
                scene_path.display()
            )
        })?;

    // Make `cargo run` show the starter scene immediately instead of a blank
    // window: generate the BSN scene module and call it from a startup system.
    if template != ProjectTemplate::Empty {
        let code = ExportFormat::Bsn
            .generate(
                &document,
                &CodegenOptions {
                    function_name: "scene".to_string(),
                    include_header: true,
                },
            )
            .context("could not generate starter BSN scene")?;
        write_file(&dir.join("src/scene.rs"), &code)?;
        let needs_meshes = code.contains("meshes: &mut Assets<Mesh>");
        let main = if needs_meshes {
            r#"//! Bevy 0.20 app scaffolded by Bevy Forge.

mod scene;

use bevy::prelude::*;

fn main() {
    App::new()
        .add_plugins(DefaultPlugins)
        .add_systems(Startup, setup)
        .run();
}

fn setup(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    commands.spawn_scene_list(scene::scene(&mut meshes, &mut materials));
}
"#
        } else {
            r#"//! Bevy 0.20 app scaffolded by Bevy Forge.

mod scene;

use bevy::prelude::*;

fn main() {
    App::new()
        .add_plugins(DefaultPlugins)
        .add_systems(Startup, setup)
        .run();
}

fn setup(mut commands: Commands) {
    commands.spawn_scene_list(scene::scene());
}
"#
        };
        write_file(&dir.join("src/main.rs"), main)?;
    } else {
        write_file(&dir.join("src/main.rs"), MAIN_RS)?;
    }

    Ok(CreatedProject {
        name: project.name.clone(),
        root: project.root.clone(),
        scene_path,
    })
}

/// Refuse to scaffold into a non-empty directory.
fn ensure_empty_target(dir: &Path) -> Result<()> {
    if !dir.exists() {
        return Ok(());
    }
    if !dir.is_dir() {
        bail!(
            "target path exists and is not a directory: {}",
            dir.display()
        );
    }
    let mut entries = fs::read_dir(dir)
        .with_context(|| format!("could not read target directory {}", dir.display()))?;
    if let Some(entry) = entries.next() {
        let entry =
            entry.with_context(|| format!("could not read the contents of {}", dir.display()))?;
        bail!(
            "the target directory already exists and is not empty: {} (found {})",
            dir.display(),
            entry.file_name().to_string_lossy()
        );
    }
    Ok(())
}

/// Derive a Cargo package name from the target directory name.
fn default_package_name(dir: &Path) -> String {
    let base = dir
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("bevy-forge-project");
    let mut slug = String::new();
    let mut last_was_dash = false;
    for character in base.chars() {
        let character = character.to_ascii_lowercase();
        if character.is_ascii_alphanumeric() || character == '_' {
            slug.push(character);
            last_was_dash = false;
        } else if !last_was_dash && !slug.is_empty() {
            slug.push('-');
            last_was_dash = true;
        }
    }
    let slug = slug.trim_matches('-').to_string();
    if slug.is_empty() {
        "bevy-forge-project".to_string()
    } else if slug.starts_with(|character: char| character.is_ascii_digit()) {
        format!("forge-{slug}")
    } else {
        slug
    }
}

/// Reject `--name` values Cargo would refuse.
fn validate_package_name(name: &str) -> Result<String> {
    if name.is_empty() {
        bail!("invalid package name: the name must not be empty");
    }
    let valid_first = name
        .chars()
        .next()
        .is_some_and(|character| character.is_ascii_alphabetic() || character == '_');
    if !valid_first {
        bail!("invalid package name {name:?}: it must start with an ASCII letter or '_'");
    }
    if !name
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || character == '_' || character == '-')
    {
        bail!("invalid package name {name:?}: use letters, digits, '-' and '_' only");
    }
    Ok(name.to_string())
}

fn write_file(path: &Path, contents: &str) -> Result<()> {
    fs::write(path, contents).with_context(|| format!("could not write {}", path.display()))
}

fn manifest(package_name: &str) -> String {
    format!(
        "[package]\n\
         name = \"{package_name}\"\n\
         version = \"0.1.0\"\n\
         edition = \"2021\"\n\
         \n\
         [dependencies]\n\
         bevy = \"0.20\"\n"
    )
}

fn readme(package_name: &str, template: ProjectTemplate) -> String {
    let scene_hint = match template {
        ProjectTemplate::Empty => {
            "`scenes/demo.forge.ron` is an empty starter scene. Add entities in the Bevy Forge\n\
             editor, then export it to paste-ready Rust."
        }
        _ => {
            "`scenes/demo.forge.ron` is a starter scene. Open it with the Bevy Forge\n\
             editor, or export it to paste-ready Rust."
        }
    };
    let spawn_hint = match template {
        ProjectTemplate::Empty => {
            "Once the scene has entities, export it with `forge export`; an empty scene\n\
             cannot be exported until something is added."
        }
        _ => {
            "The starter scenes have multiple roots, so spawn the exported function with\n\
             `commands.spawn_scene_list(scene())`. A single-root scene uses\n\
             `commands.spawn_scene(scene())`; mesh scenes also need the `meshes` and\n\
             `materials` parameters. Add `use bevy::scene::SceneList` (or `Scene`) if the\n\
             trait is not already in scope."
        }
    };
    format!(
        "# {package_name}\n\
         \n\
         A Bevy 0.20 project scaffolded with [Bevy Forge](https://git.shanaty.ru/Emil_Shanaty/Bevy_Forge).\n\
         \n\
         ## Run\n\
         \n\
         ```sh\n\
         cargo run\n\
         ```\n\
         \n\
         ## Scene\n\
         \n\
         {scene_hint}\n\
         \n\
         ```sh\n\
         forge export scenes/demo.forge.ron --format bsn -o src/scene.rs\n\
         ```\n\
         \n\
         Generated BSN code is ordinary Rust for Bevy 0.20. {spawn_hint}\n"
    )
}

const MAIN_RS: &str = r#"//! Minimal Bevy 0.20 app scaffolded by Bevy Forge.

use bevy::prelude::*;

fn main() {
    App::new().add_plugins(DefaultPlugins).run();
}
"#;

const GITIGNORE: &str = "/target\n.forge/\n";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_name_validation_accepts_common_names() {
        assert_eq!(validate_package_name("my-game").unwrap(), "my-game");
        assert_eq!(validate_package_name("game_2").unwrap(), "game_2");
        assert!(validate_package_name("").is_err());
        assert!(validate_package_name("2fast").is_err());
        assert!(validate_package_name("my game").is_err());
        assert!(validate_package_name("game!").is_err());
    }

    #[test]
    fn default_package_name_sanitises_directory_names() {
        assert_eq!(
            default_package_name(Path::new("/tmp/My Game 2")),
            "my-game-2"
        );
        assert_eq!(
            default_package_name(Path::new("/tmp/***")),
            "bevy-forge-project"
        );
        assert_eq!(default_package_name(Path::new("/tmp/3d")), "forge-3d");
    }

    #[test]
    fn empty_target_is_accepted_but_non_empty_is_rejected() {
        let tmp = tempfile::tempdir().unwrap();
        assert!(ensure_empty_target(&tmp.path().join("fresh")).is_ok());
        let empty = tmp.path().join("empty-target");
        std::fs::create_dir_all(&empty).unwrap();
        assert!(ensure_empty_target(&empty).is_ok());
        std::fs::write(tmp.path().join("occupied.txt"), "x").unwrap();
        let error = ensure_empty_target(tmp.path()).unwrap_err().to_string();
        assert!(error.contains("not empty"), "unexpected error: {error}");
    }
}
