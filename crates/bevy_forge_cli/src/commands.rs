//! Implementations of the `forge` subcommands.

use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use bevy_forge_core::{
    validate_scene, AssetIndex, CodegenOptions, ComponentData, ExportFormat, Issue, Project,
    SceneDoc, Severity,
};
use serde_json::{json, Value};

use crate::scaffold;
use crate::{Commands, FormatArg, TemplateArg};

/// Execute one `forge` subcommand, returning its process exit code.
pub(crate) fn run(command: Commands) -> Result<u8> {
    match command {
        Commands::New {
            dir,
            name,
            template,
        } => new_project(&dir, name.as_deref(), template),
        Commands::Validate {
            scene,
            project,
            json,
        } => validate(&scene, project.as_deref(), json),
        Commands::Export {
            scene,
            format,
            output,
            function,
        } => export(&scene, format, output.as_deref(), &function),
        Commands::Info { scene, json } => info(&scene, json),
        Commands::Scenes { project } => scenes(&project),
    }
}

// ---------------------------------------------------------------------------
// new
// ---------------------------------------------------------------------------

fn new_project(dir: &Path, name: Option<&str>, template: TemplateArg) -> Result<u8> {
    let project_template = template.into();
    let created = scaffold::create(dir, name, project_template)?;
    let mut output = String::new();
    output.push_str(&format!(
        "Created Bevy project `{}` at {}\n",
        created.name,
        created.root.display()
    ));
    output.push_str(&format!("  template: {}\n", template_label(template)));
    output.push_str(&format!("  scene:    {}\n", created.scene_path.display()));
    output.push_str("\nNext steps:\n");
    output.push_str(&format!("  cd {}\n", created.root.display()));
    output.push_str("  cargo run\n");
    output.push_str("  forge validate scenes/demo.forge.ron\n");
    if matches!(template, TemplateArg::Empty) {
        output
            .push_str("  # add entities in Bevy Forge before exporting the empty starter scene\n");
    } else {
        output.push_str("  forge export scenes/demo.forge.ron --format bsn -o src/scene.rs\n");
    }
    print_stdout(&output)?;
    Ok(0)
}

fn template_label(template: TemplateArg) -> &'static str {
    match template {
        TemplateArg::Empty => "empty",
        TemplateArg::TwoD => "2D",
        TemplateArg::ThreeD => "3D",
    }
}

// ---------------------------------------------------------------------------
// validate
// ---------------------------------------------------------------------------

fn validate(scene: &Path, project_arg: Option<&Path>, json: bool) -> Result<u8> {
    let project = resolve_project(scene, project_arg)?;
    let document = load_scene(scene, project.as_ref())?;
    let assets = project
        .as_ref()
        .map(|project| AssetIndex::scan(&project.assets_dir));
    if let Some(error) = assets.as_ref().and_then(|assets| assets.error.as_deref()) {
        eprintln!("forge: warning: could not scan assets: {error}");
    }
    let report = validate_scene(&document, assets.as_ref());

    if json {
        let issues: Vec<Value> = report.sorted().into_iter().map(issue_json).collect();
        let payload = json!({
            "valid": report.is_ok(),
            "errors": report.errors(),
            "warnings": report.warnings(),
            "issues": issues,
        });
        print_stdout(&format!("{}\n", serde_json::to_string(&payload)?))?;
    } else {
        let mut output = String::new();
        for issue in report.sorted() {
            output.push_str(&format_issue(issue));
            output.push('\n');
        }
        output.push_str(&format!(
            "Summary: {} errors, {} warnings, {} info — {}\n",
            report.errors(),
            report.warnings(),
            report.count(Severity::Info),
            if report.is_ok() { "valid" } else { "invalid" }
        ));
        print_stdout(&output)?;
    }

    Ok(if report.is_ok() { 0 } else { 1 })
}

fn format_issue(issue: &Issue) -> String {
    let mut line = issue.severity.label().to_string();
    if let Some(entity) = issue.entity {
        line.push_str(&format!(" [entity {entity}]"));
    }
    if let Some(field) = &issue.field {
        line.push_str(&format!(" [{field}]"));
    }
    line.push(' ');
    line.push_str(&issue.message);
    line
}

fn issue_json(issue: &Issue) -> Value {
    json!({
        "severity": issue.severity.label(),
        "entity": issue.entity,
        "field": issue.field,
        "message": issue.message,
    })
}

// ---------------------------------------------------------------------------
// export
// ---------------------------------------------------------------------------

fn export(scene: &Path, format: FormatArg, output: Option<&Path>, function: &str) -> Result<u8> {
    let document = read_scene_file(scene)?;
    let export_format: ExportFormat = format.into();
    let options = CodegenOptions {
        function_name: function.to_string(),
        // The CLI contract requires exported files to start with the Bevy
        // prelude import; the editor adds its own attribution header for
        // previews.
        include_header: false,
    };
    let mut code = match export_format.generate(&document, &options) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("forge: export failed: {error}");
            return Ok(1);
        }
    };
    // The codegen contract promises a trailing newline; make sure we never
    // write a file without one even if a future generator forgets it.
    if !code.ends_with('\n') {
        code.push('\n');
    }

    match output {
        Some(path) => {
            if let Some(parent) = path.parent() {
                if !parent.as_os_str().is_empty() {
                    fs::create_dir_all(parent).with_context(|| {
                        format!("could not create output directory {}", parent.display())
                    })?;
                }
            }
            fs::write(path, code.as_bytes())
                .with_context(|| format!("could not write {}", path.display()))?;
            print_stdout(&format!(
                "Wrote {} to {}\n",
                export_format.label(),
                path.display()
            ))?;
        }
        None => print_stdout(&code)?,
    }
    Ok(0)
}

// ---------------------------------------------------------------------------
// info
// ---------------------------------------------------------------------------

fn info(scene: &Path, json: bool) -> Result<u8> {
    let project = discover_project(scene);
    let document = load_scene(scene, project.as_ref())?;
    let assets = project
        .as_ref()
        .map(|project| AssetIndex::scan(&project.assets_dir));
    if let Some(error) = assets.as_ref().and_then(|assets| assets.error.as_deref()) {
        eprintln!("forge: warning: could not scan assets: {error}");
    }
    let report = validate_scene(&document, assets.as_ref());
    let stats = document.stats();
    let path = display_path(scene);

    let mut component_counts: BTreeMap<String, usize> = BTreeMap::new();
    let mut asset_references: Vec<AssetReference> = Vec::new();
    for node in document.entities.values() {
        for component in &node.components {
            let key = component_key(component);
            *component_counts.entry(key).or_insert(0) += 1;
            for (field, path) in component.asset_references() {
                asset_references.push(AssetReference {
                    entity: node.id,
                    field,
                    path: path.to_string(),
                });
            }
        }
    }

    if json {
        let components: BTreeMap<&str, usize> = component_counts
            .iter()
            .map(|(key, count)| (key.as_str(), *count))
            .collect();
        let references: Vec<Value> = asset_references
            .iter()
            .map(|reference| {
                json!({
                    "entity": reference.entity,
                    "field": reference.field,
                    "path": reference.path,
                })
            })
            .collect();
        let project_json = project.as_ref().map(|project| {
            json!({
                "name": project.name,
                "root": path_string(&project.root),
            })
        });
        let payload = json!({
            "name": document.name,
            "path": path_string(&path),
            "format_version": document.format_version,
            "entities": stats.entities,
            "roots": stats.roots,
            "stats": {
                "sprites": stats.sprites,
                "meshes": stats.meshes,
                "lights": stats.lights,
                "cameras": stats.cameras,
                "custom_components": stats.custom_components,
            },
            "components": components,
            "asset_references": references,
            "project": project_json,
            "validation": {
                "valid": report.is_ok(),
                "errors": report.errors(),
                "warnings": report.warnings(),
                "info": report.count(Severity::Info),
            },
        });
        print_stdout(&format!("{}\n", serde_json::to_string(&payload)?))?;
    } else {
        let mut output = String::new();
        output.push_str(&format!("Scene:   {}\n", document.name));
        output.push_str(&format!("Path:    {}\n", path.display()));
        output.push_str(&format!("Format:  version {}\n", document.format_version));
        match &project {
            Some(project) => output.push_str(&format!(
                "Project: {} ({})\n",
                project.name,
                project.root.display()
            )),
            None => output.push_str("Project: (not found)\n"),
        }
        output.push_str(&format!(
            "Entities: {} (roots: {})\n",
            stats.entities, stats.roots
        ));
        output.push_str(&format!(
            "Stats: sprites {}, meshes {}, lights {}, cameras {}, custom components {}\n",
            stats.sprites, stats.meshes, stats.lights, stats.cameras, stats.custom_components
        ));
        if component_counts.is_empty() {
            output.push_str("Components: (none)\n");
        } else {
            output.push_str("Components:\n");
            for (key, count) in &component_counts {
                output.push_str(&format!("  {key}: {count}\n"));
            }
        }
        if asset_references.is_empty() {
            output.push_str("Asset references: (none)\n");
        } else {
            output.push_str("Asset references:\n");
            for reference in &asset_references {
                output.push_str(&format!(
                    "  [entity {}] {} {}\n",
                    reference.entity, reference.field, reference.path
                ));
            }
        }
        output.push_str(&format!(
            "Validation: {} errors, {} warnings, {} info ({})\n",
            report.errors(),
            report.warnings(),
            report.count(Severity::Info),
            if report.is_ok() { "valid" } else { "invalid" }
        ));
        print_stdout(&output)?;
    }

    Ok(0)
}

struct AssetReference {
    entity: u64,
    field: &'static str,
    path: String,
}

fn component_key(component: &ComponentData) -> String {
    match component {
        ComponentData::Custom(custom) => format!("custom:{}", custom.type_path),
        other => other.key(),
    }
}

// ---------------------------------------------------------------------------
// scenes
// ---------------------------------------------------------------------------

fn scenes(project_arg: &Path) -> Result<u8> {
    let project = Project::open(project_arg)?;
    let mut scenes = project.list_scenes();
    scenes.sort();
    let mut output = String::new();
    for scene in scenes {
        output.push_str(&path_string(&scene));
        output.push('\n');
    }
    print_stdout(&output)?;
    Ok(0)
}

// ---------------------------------------------------------------------------
// Shared helpers
// ---------------------------------------------------------------------------

/// Resolve the project for a scene: explicit flag first, then walk up.
fn resolve_project(scene: &Path, explicit: Option<&Path>) -> Result<Option<Project>> {
    match explicit {
        Some(root) => Ok(Some(Project::open(root)?)),
        None => Ok(discover_project(scene)),
    }
}

/// Walk up from `scene`, returning the first directory that opens as a Bevy project.
fn discover_project(scene: &Path) -> Option<Project> {
    let scene = std::path::absolute(scene).ok()?;
    let mut current = scene.parent();
    while let Some(directory) = current {
        if directory.join("Cargo.toml").is_file() {
            if let Ok(project) = Project::open(directory) {
                return Some(project);
            }
        }
        current = directory.parent();
    }
    None
}

/// Load a scene, using the project loader when a project is available.
fn load_scene(scene: &Path, project: Option<&Project>) -> Result<SceneDoc> {
    match project {
        Some(project) => Ok(project.load_scene(scene)?),
        None => read_scene_file(scene),
    }
}

/// Load a scene file that may live outside a Bevy project.
fn read_scene_file(scene: &Path) -> Result<SceneDoc> {
    // `Project::load_scene` is a pure RON file reader; a minimal project
    // description keeps parsing and version normalisation in one place for
    // standalone scenes as well.
    let root = scene
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf();
    let loader = Project {
        root: root.clone(),
        name: String::new(),
        assets_dir: root,
        bevy_version: None,
    };
    Ok(loader.load_scene(scene)?)
}

fn display_path(path: &Path) -> PathBuf {
    fs::canonicalize(path)
        .unwrap_or_else(|_| std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()))
}

fn path_string(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Write to stdout without panicking on a broken pipe.
fn print_stdout(text: &str) -> Result<()> {
    let stdout = std::io::stdout();
    let mut handle = stdout.lock();
    handle
        .write_all(text.as_bytes())
        .context("could not write to stdout")?;
    handle.flush().context("could not flush stdout")
}
