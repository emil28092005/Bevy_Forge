//! M1 live editor: the editor plugin on top of `DefaultPlugins`, loading a real
//! `.forge.ron` scene selected through the environment.
//!
//! Run the garden demo from the repository root:
//!
//! ```text
//! FORGE_PROJECT=examples/demo-project \
//! FORGE_SCENE=scenes/garden.forge.ron \
//! cargo run -p bevy_forge_runtime --example editor_live
//! ```
//!
//! `FORGE_SCENE=""` disables scene loading. With no scene (or a load failure)
//! the editor still starts with its placeholder camera and empty hierarchy.

use std::path::PathBuf;

use bevy::{prelude::*, window::WindowResolution};
use bevy_forge_runtime::EditorPlugin;

fn main() {
    // Let AssetServer resolve project-relative paths (`textures/coin.png`) from the
    // demo project's assets directory, not from the runtime crate's own assets.
    let project =
        std::env::var("FORGE_PROJECT").unwrap_or_else(|_| "examples/demo-project".to_string());
    let project = std::fs::canonicalize(&project).unwrap_or_else(|_| PathBuf::from(&project));
    if project.join("assets").is_dir() {
        std::env::set_var("BEVY_ASSET_ROOT", &project);
    }

    App::new()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "Bevy Forge — M2 Live".into(),
                resolution: WindowResolution::new(1440, 900).with_scale_factor_override(1.0),
                ..default()
            }),
            ..default()
        }))
        .add_plugins(EditorPlugin)
        .run();
}
