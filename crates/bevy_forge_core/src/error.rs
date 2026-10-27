//! Error types shared by the core, CLI and editor.

use crate::scene::EntityId;
use std::path::PathBuf;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum SceneError {
    #[error("entity {0} was not found")]
    EntityNotFound(EntityId),
    #[error("parent entity {0} was not found")]
    ParentNotFound(EntityId),
    #[error("entity {0} cannot be parented to itself")]
    SelfParent(EntityId),
    #[error("reparenting entity {entity} under {parent} would create a cycle")]
    Cycle { entity: EntityId, parent: EntityId },
}

#[derive(Debug, Error)]
pub enum ProjectError {
    #[error("not a Bevy project (Cargo.toml with a `bevy` dependency not found): {0}")]
    NotAProject(PathBuf),
    #[error("I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("could not parse Cargo.toml: {0}")]
    Manifest(#[from] toml::de::Error),
    #[error("could not parse scene {path}: {source}")]
    SceneParse {
        path: PathBuf,
        #[source]
        source: ron::de::SpannedError,
    },
    #[error("could not serialize scene: {0}")]
    SceneSerialize(#[from] ron::Error),
    #[error("scene path {0} is not inside the project")]
    SceneOutsideProject(PathBuf),
    #[error("invalid scene file extension (expected .forge.ron): {0}")]
    InvalidSceneExtension(PathBuf),
    #[error("the target directory already exists and is not empty: {0}")]
    DirectoryNotEmpty(PathBuf),
}

impl ProjectError {
    pub fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}

#[derive(Debug, Error)]
pub enum CodegenError {
    #[error("cannot generate code for a scene with no entities")]
    EmptyScene,
    #[error("non-finite {field} on entity {entity:?}: {value}")]
    NonFinite {
        entity: Option<EntityId>,
        field: String,
        value: f32,
    },
    #[error("invalid Rust identifier for {what}: {value:?}")]
    InvalidIdentifier { what: String, value: String },
    #[error("scene contains invalid custom component data: {0}")]
    InvalidCustomComponent(String),
    #[error("entity {entity} has more than one {key} component")]
    DuplicateComponent { entity: EntityId, key: String },
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("could not parse config {path}: {source}")]
    Parse {
        path: PathBuf,
        #[source]
        source: ron::de::SpannedError,
    },
    #[error("could not serialize config: {0}")]
    Serialize(#[from] ron::Error),
}
