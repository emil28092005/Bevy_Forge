//! Minimal Bevy 0.20 app for the Bevy Forge demo project.
//!
//! Bevy Forge opens this directory as a Bevy project:
//!
//! ```text
//! cargo run -p bevy_forge_editor -- examples/demo-project
//! ```
//!
//! The files in `scenes/` are editor documents (`.forge.ron`), not runtime Bevy
//! assets. To run a scene, export it from Bevy Forge (or the `forge` CLI) and paste
//! the generated function into this file, then call it from a startup system:
//!
//! - a single-root scene uses `bsn!`, returns `impl Scene` and is spawned with
//!   `commands.spawn_scene(scene(..))`;
//! - a multi-root scene uses `bsn_list!`, returns `impl SceneList` and is spawned
//!   with `commands.spawn_scene_list(scene(..))`;
//! - generated mesh scenes take `&mut Assets<Mesh>` and
//!   `&mut Assets<StandardMaterial>` parameters; the imperative Rust export also
//!   takes `Commands` and `AssetServer`.
//!
//! The exported garden scene refers to the custom `forge_demo::Orbit` component, so
//! that type lives in this crate (see the module below). Keep it, or replace the
//! path in the generated code, when pasting an export here.

use bevy::prelude::*;

fn main() {
    App::new().add_plugins(DefaultPlugins).run();
}

/// Project-specific components used by the demo scenes.
///
/// `scenes/garden.forge.ron` attaches `forge_demo::Orbit` to the Orbit Crystal, and
/// the BSN export emits `forge_demo::Orbit { radius: 2.4, speed: 0.45 }`. Deriving
/// `Component` plus `Default`/`Clone` is enough for Bevy 0.20's `FromTemplate`
/// blanket implementation, so the pasted scene compiles in this crate.
pub mod forge_demo {
    use bevy::prelude::*;

    /// Animates an entity in a circle around its spawn point.
    #[derive(Component, Debug, Clone)]
    pub struct Orbit {
        /// Orbit radius in world units.
        pub radius: f32,
        /// Angular speed in radians per second.
        pub speed: f32,
    }

    impl Default for Orbit {
        fn default() -> Self {
            Self {
                radius: 2.4,
                speed: 0.45,
            }
        }
    }
}
