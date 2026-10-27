//! # Bevy Forge Core
//!
//! Scene model, project handling, validation and code generation for
//! [Bevy Forge](https://git.shanaty.ru/Emil_Shanaty/Bevy_Forge), a visual scene editor
//! for the Bevy game engine (Bevy 0.20 BSN).
//!
//! Scene files use the `.forge.ron` extension and are human-readable RON. They are
//! intentionally independent from Bevy's dynamic scene serialization: the editor
//! exports BSN or imperative Rust code, which is compiled by the game.
//!
//! ```no_run
//! use bevy_forge_core::codegen::{CodegenOptions, ExportFormat};
//! use bevy_forge_core::samples;
//!
//! let doc = samples::starter_2d();
//! let code = ExportFormat::Bsn.generate(&doc, &CodegenOptions::default()).unwrap();
//! assert!(code.contains("bsn!"));
//! ```

pub mod assets;
pub mod codegen;
pub mod components;
pub mod config;
pub mod error;
pub mod history;
pub mod math;
pub mod project;
pub mod samples;
pub mod scene;
pub mod validation;

pub use assets::{AssetEntry, AssetIndex, AssetKind};
pub use codegen::{CodegenOptions, ExportFormat};
pub use components::{
    ComponentData, ComponentKind, CustomComponent, CustomField, DirectionalLightData, MaterialData,
    Mesh3dData, MeshSource, PointLightData, PrimitiveShape, SpriteData, Text2dData, VisibilityMode,
};
pub use config::EditorConfig;
pub use error::{CodegenError, ConfigError, ProjectError, SceneError};
pub use history::{History, Session, Snapshot};
pub use math::{Bounds2, Color, Transform, Vec2, Vec3};
pub use project::{Project, ProjectTemplate, SCENE_EXTENSION};
pub use scene::{EntityId, EntityNode, SceneDoc, SceneStats, FORMAT_VERSION};
pub use validation::{validate_scene, Issue, Severity, ValidationReport};
