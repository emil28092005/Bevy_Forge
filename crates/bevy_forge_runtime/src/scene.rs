//! Bridge between a `bevy_forge_core` scene document and the live Bevy ECS.
//!
//! M1 scope: load a `.forge.ron` scene from the project selected by environment
//! variables and spawn the supported 3D components. 2D components, custom
//! components and asset-backed meshes are deliberately skipped with a warning;
//! they are outside the M1 slice. Saving, deleting and duplicating live in later
//! tasks that extend this module.

use std::collections::HashMap;
use std::path::PathBuf;

use bevy::{prelude::*, render::view::Tonemapping};
use bevy_forge_core::{
    math, ComponentData, EntityId, EntityNode, MaterialData, MeshSource, PrimitiveShape, Project,
    ProjectError, SceneDoc, Transform as CoreTransform, VisibilityMode,
};

use crate::plugin::Selection;

/// Environment variable selecting the Bevy project root.
pub const PROJECT_ENV: &str = "FORGE_PROJECT";
/// Environment variable selecting the scene path relative to the project root.
pub const SCENE_ENV: &str = "FORGE_SCENE";
/// Environment variable selecting the save path relative to the project root.
pub const SAVE_PATH_ENV: &str = "FORGE_SAVE_PATH";

/// Default project root, relative to the working directory.
pub const DEFAULT_PROJECT: &str = "examples/demo-project";
/// Default scene path, relative to the project root.
pub const DEFAULT_SCENE: &str = "scenes/garden.forge.ron";
/// Default save path, relative to the project root. Never the garden scene.
pub const DEFAULT_SAVE_PATH: &str = "scenes/edited.forge.ron";

/// Where the live editor loads its scene from.
///
/// Both paths are relative to [`SceneConfig::project_root`], matching
/// [`bevy_forge_core::Project::save_scene`].
#[derive(Resource, Debug, Clone, PartialEq, Eq)]
pub struct SceneConfig {
    /// Bevy project root (`Cargo.toml` with a `bevy` dependency).
    pub project_root: PathBuf,
    /// Scene to load, relative to `project_root`.
    pub scene_path: PathBuf,
    /// Where Ctrl+S writes the edited scene, relative to `project_root`.
    pub save_path: PathBuf,
}

impl SceneConfig {
    /// Reads `FORGE_PROJECT` / `FORGE_SCENE` / `FORGE_SAVE_PATH`.
    ///
    /// Returns `None` when both project and scene are unset (so the M0 example
    /// stays standalone) or when the user explicitly disabled loading with
    /// `FORGE_SCENE=""`. Unset or empty project/save values fall back to the
    /// defaults when loading is enabled.
    pub fn from_env() -> Option<Self> {
        let project = std::env::var(PROJECT_ENV).ok();
        let scene = std::env::var(SCENE_ENV).ok();
        let save_path = std::env::var(SAVE_PATH_ENV).ok();
        Self::from_values(project.as_deref(), scene.as_deref(), save_path.as_deref())
    }

    /// Pure parser behind [`SceneConfig::from_env`], kept separate so tests do
    /// not have to mutate the process environment.
    pub fn from_values(
        project: Option<&str>,
        scene: Option<&str>,
        save_path: Option<&str>,
    ) -> Option<Self> {
        // An explicitly empty scene disables loading. Unset project *and* scene
        // means "no scene plugin" so the standalone M0 example stays standalone.
        if scene == Some("") {
            return None;
        }
        let project = project.filter(|value| !value.is_empty());
        let scene = scene.filter(|value| !value.is_empty());
        if project.is_none() && scene.is_none() {
            return None;
        }
        Some(Self {
            project_root: non_empty_or(project, DEFAULT_PROJECT).into(),
            scene_path: non_empty_or(scene, DEFAULT_SCENE).into(),
            save_path: non_empty_or(save_path, DEFAULT_SAVE_PATH).into(),
        })
    }
}

/// The loaded scene plus the ECS entities spawned from it.
#[derive(Resource, Debug)]
pub struct SceneDocument {
    /// The authoring document. Later editor edits are written back into it.
    pub doc: SceneDoc,
    /// The opened project (canonical root and asset directory).
    pub project: Project,
    /// Loaded scene path, relative to `project.root`.
    pub scene_path: PathBuf,
    /// Save path, relative to `project.root`.
    pub save_path: PathBuf,
    /// Document entity id to live ECS entity.
    pub entities: HashMap<EntityId, Entity>,
    /// Whether the scene was spawned into the ECS.
    pub loaded: bool,
}

/// Loads a `.forge.ron` scene at `Startup` when [`SceneConfig`] is present.
pub struct ScenePlugin;

impl Plugin for ScenePlugin {
    fn build(&self, app: &mut App) {
        if let Some(config) = SceneConfig::from_env() {
            app.insert_resource(config);
        }
        app.add_systems(Startup, load_scene);
    }
}

/// Opens the project, loads the document and spawns the supported 3D content.
///
/// A missing project or scene is a warning: the editor keeps running without a
/// [`SceneDocument`] so the M0 fallback camera still works.
fn load_scene(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    config: Option<Res<SceneConfig>>,
    selection: Option<ResMut<Selection>>,
) {
    let Some(config) = config else {
        return;
    };

    let project = match Project::open(&config.project_root) {
        Ok(project) => project,
        Err(error) => {
            warn!("scene: load failed: {error}");
            return;
        }
    };
    let doc = match project.load_scene(project.root.join(&config.scene_path)) {
        Ok(doc) => doc,
        Err(error) => {
            warn!("scene: load failed: {error}");
            return;
        }
    };

    warn_skipped_components(&doc);
    let spawned = spawn_document(&mut commands, &mut meshes, &mut materials, &doc);

    let selected = spawned.first_mesh.or(spawned.first_entity);
    if let Some(mut selection) = selection {
        selection.0 = selected;
    }

    info!(
        "scene: loaded {} ({} entities, {} roots)",
        doc.name,
        doc.entities.len(),
        doc.roots.len()
    );
    commands.insert_resource(SceneDocument {
        doc,
        project,
        scene_path: config.scene_path.clone(),
        save_path: config.save_path.clone(),
        entities: spawned.entities,
        loaded: true,
    });
}

/// Entities spawned for a document, in document order.
#[derive(Debug, Default)]
struct SpawnedScene {
    entities: HashMap<EntityId, Entity>,
    first_mesh: Option<Entity>,
    first_entity: Option<Entity>,
}

/// Spawns every node of `doc` in depth-first order, linking children to parents.
fn spawn_document(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    doc: &SceneDoc,
) -> SpawnedScene {
    let mut spawned = SpawnedScene::default();
    for id in doc.depth_first_ids() {
        let Some(node) = doc.entity(id) else {
            continue;
        };
        // `depth_first_ids` visits parents before children, so the parent has
        // already been spawned by the time a child is mapped.
        let parent = node
            .parent
            .and_then(|parent_id| spawned.entities.get(&parent_id).copied());
        let entity = spawn_entity_from_node(commands, meshes, materials, node, parent);

        spawned.first_entity.get_or_insert(entity);
        if spawned.first_mesh.is_none() && has_primitive_mesh(node) {
            spawned.first_mesh = Some(entity);
        }
        spawned.entities.insert(id, entity);
    }
    spawned
}

/// Spawns one document node with the M1 component mapping and returns its entity.
///
/// The mapping is shared by the scene loader and by the duplicate action, so both
/// produce identical component sets:
///
/// - `Name`, Bevy `Transform` (core XYZ Euler degrees converted to a quaternion);
/// - primitive `Mesh3d` + `MeshMaterial3d<StandardMaterial>`;
/// - `Camera3d` + `Tonemapping::AcesFitted`;
/// - `PointLight` / `DirectionalLight` with color, intensity and shadows;
/// - `Visibility`;
/// - `ChildOf` when `parent` is set.
///
/// Sprite, Text2d, Camera2d and custom components are skipped (the loader logs
/// one warning per skipped kind). An asset-backed mesh is skipped with a warning.
pub fn spawn_entity_from_node(
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
    node: &EntityNode,
    parent: Option<Entity>,
) -> Entity {
    let mut entity = commands.spawn((
        Name::new(node.name.clone()),
        transform_from_core(node.transform),
    ));
    if let Some(parent) = parent {
        entity.insert(ChildOf(parent));
    }

    for component in &node.components {
        match component {
            ComponentData::Mesh3d(mesh_data) => match &mesh_data.mesh {
                MeshSource::Primitive(shape) => {
                    entity.insert((
                        Mesh3d(meshes.add(primitive_mesh(shape))),
                        MeshMaterial3d(materials.add(material_from_core(&mesh_data.material))),
                    ));
                }
                MeshSource::Asset(path) => {
                    warn!(
                        "scene: skipping mesh asset '{path}' on '{}' (asset meshes are M1+ scope)",
                        node.name
                    );
                }
            },
            ComponentData::Camera3d => {
                entity.insert((Camera3d::default(), Tonemapping::AcesFitted));
            }
            ComponentData::PointLight(light) => {
                entity.insert(PointLight {
                    color: color_from_core(light.color),
                    intensity: light.intensity,
                    range: light.range,
                    shadow_maps_enabled: light.shadows,
                    ..default()
                });
            }
            ComponentData::DirectionalLight(light) => {
                entity.insert(DirectionalLight {
                    color: color_from_core(light.color),
                    illuminance: light.illuminance,
                    shadow_maps_enabled: light.shadows,
                    ..default()
                });
            }
            ComponentData::Visibility(mode) => {
                entity.insert(visibility_from_core(*mode));
            }
            // Out of M1 scope. The loader warns once per kind before spawning.
            ComponentData::Sprite(_)
            | ComponentData::Text2d(_)
            | ComponentData::Camera2d
            | ComponentData::Custom(_) => {}
        }
    }

    entity.id()
}

// ---------------------------------------------------------------------------
// Save / edit sync (T12)
// ---------------------------------------------------------------------------

/// Copies `Name`, `Transform` and `Visibility` edits from the live ECS back into
/// the document.
///
/// Only entities tracked in [`SceneDocument::entities`] that are still alive are
/// touched. These three fields are the only ones the M1 editor edits, so mesh,
/// light and custom component data is left exactly as loaded. Returns the number
/// of tracked entities that were updated.
///
/// The visibility rule is deliberate: an entity only gains an explicit
/// [`ComponentData::Visibility`] when the document already had one or the live
/// value differs from [`VisibilityMode::Inherited`]. This keeps a save of the
/// garden scene from turning every Bevy default visibility into document data.
pub fn sync_doc_from_ecs(
    document: &mut SceneDocument,
    names: &Query<&Name>,
    transforms: &Query<&Transform>,
    visibilities: &Query<&Visibility>,
) -> usize {
    let mut synced = 0;

    for (id, entity) in &document.entities {
        let mut touched = false;

        if let Ok(name) = names.get(*entity) {
            touched |= document.doc.rename(*id, name.as_str());
        }

        if let Ok(transform) = transforms.get(*entity) {
            if let Some(node) = document.doc.entity_mut(*id) {
                node.transform = core_transform_from_bevy(transform);
                touched = true;
            }
        }

        if let Ok(visibility) = visibilities.get(*entity) {
            let mode = visibility_to_core(*visibility);
            let had_visibility = document
                .doc
                .entity(*id)
                .is_some_and(|node| node.has_component("visibility"));
            if had_visibility || mode != VisibilityMode::Inherited {
                touched |= document
                    .doc
                    .set_component(*id, ComponentData::Visibility(mode));
            }
        }

        if touched {
            synced += 1;
        }
    }

    synced
}

/// Saves the document to [`SceneDocument::save_path`] and logs the result.
///
/// `save_path` is relative to the project root, so a normal run writes
/// `scenes/edited.forge.ron` (or `FORGE_SAVE_PATH`) and never the loaded garden
/// source unless the user explicitly points the variable at it.
pub fn save_scene(document: &SceneDocument) -> Result<PathBuf, ProjectError> {
    let path = document
        .project
        .save_scene(&document.doc, Some(&document.save_path))?;
    info!(
        "scene: saved {} ({} entities)",
        path.display(),
        document.doc.entities.len()
    );
    Ok(path)
}

/// Removes a document subtree and its tracked ECS entities from the map.
///
/// [`SceneDoc::remove_entity`] returns the document ids depth-first (parent
/// before children); the returned ECS entities follow the same order. Callers
/// that despawn the entities should iterate the result in reverse so children
/// are despawned before their parents.
pub fn remove_subtree_entities(document: &mut SceneDocument, id: EntityId) -> Vec<Entity> {
    let removed_ids = document.doc.remove_entity(id);
    let mut removed_entities = Vec::with_capacity(removed_ids.len());
    for removed_id in removed_ids {
        if let Some(entity) = document.entities.remove(&removed_id) {
            removed_entities.push(entity);
        }
    }
    removed_entities
}

/// Duplicates the document subtree rooted at `id` and spawns the copy.
///
/// The document copy is inserted right after the original among its siblings and
/// every copied node is spawned through [`spawn_entity_from_node`], preserving
/// the same component mapping as the scene loader. Returns the document id of the
/// new root (already mapped in [`SceneDocument::entities`]), or `None` when `id`
/// is unknown.
pub fn duplicate_subtree(
    document: &mut SceneDocument,
    id: EntityId,
    commands: &mut Commands,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
) -> Option<EntityId> {
    let new_root = document.doc.duplicate_entity(id)?;

    // `duplicate_entity` copies the whole subtree into the document; collect just
    // the new ids in depth-first order so parents are always spawned first.
    let new_ids: Vec<EntityId> = document
        .doc
        .depth_first_ids()
        .into_iter()
        .filter(|candidate| document.doc.is_ancestor(new_root, *candidate))
        .collect();

    for new_id in new_ids {
        let node = document.doc.entity(new_id)?.clone();
        // The copy keeps the original depth, so its parent is either unchanged
        // (already mapped) or a copied node spawned earlier in this loop.
        let parent = node
            .parent
            .and_then(|parent_id| document.entities.get(&parent_id).copied());
        let entity = spawn_entity_from_node(commands, meshes, materials, &node, parent);
        document.entities.insert(new_id, entity);
    }

    Some(new_root)
}

/// Converts a Bevy transform into the core transform (XYZ Euler degrees).
pub fn core_transform_from_bevy(transform: &Transform) -> CoreTransform {
    CoreTransform {
        translation: core_vec3(transform.translation),
        rotation: math::quat_to_euler_deg(transform.rotation.to_array()),
        scale: core_vec3(transform.scale),
    }
}

fn core_vec3(value: Vec3) -> bevy_forge_core::Vec3 {
    bevy_forge_core::Vec3::new(value.x, value.y, value.z)
}

/// Logs one warning per skipped component kind present in `doc`.
fn warn_skipped_components(doc: &SceneDoc) {
    let mut sprite = None;
    let mut text2d = None;
    let mut camera2d = None;
    let mut custom = None;

    for node in doc.entities.values() {
        for component in &node.components {
            match component {
                ComponentData::Sprite(_) => {
                    sprite.get_or_insert(node.name.as_str());
                }
                ComponentData::Text2d(_) => {
                    text2d.get_or_insert(node.name.as_str());
                }
                ComponentData::Camera2d => {
                    camera2d.get_or_insert(node.name.as_str());
                }
                ComponentData::Custom(data) => {
                    custom.get_or_insert((node.name.as_str(), data.type_path.as_str()));
                }
                _ => {}
            }
        }
    }

    if let Some(name) = sprite {
        warn!("scene: skipping Sprite on '{name}' (2D content is out of M1 scope)");
    }
    if let Some(name) = text2d {
        warn!("scene: skipping Text2d on '{name}' (2D content is out of M1 scope)");
    }
    if let Some(name) = camera2d {
        warn!("scene: skipping Camera2d on '{name}' (2D content is out of M1 scope)");
    }
    if let Some((name, type_path)) = custom {
        warn!(
            "scene: skipping custom component '{type_path}' on '{name}' (custom components are M1+ scope)"
        );
    }
}

/// Converts a core transform (XYZ Euler degrees) into a Bevy transform.
pub fn transform_from_core(transform: CoreTransform) -> Transform {
    let rotation = math::quat_from_euler_deg(transform.rotation);
    Transform {
        translation: Vec3::new(
            transform.translation.x,
            transform.translation.y,
            transform.translation.z,
        ),
        rotation: Quat::from_array(rotation),
        scale: Vec3::new(transform.scale.x, transform.scale.y, transform.scale.z),
    }
}

/// Builds the Bevy mesh for a core primitive, using the shape's real dimensions.
fn primitive_mesh(shape: &PrimitiveShape) -> Mesh {
    match shape {
        PrimitiveShape::Cuboid { size } => Cuboid::new(size.x, size.y, size.z).into(),
        PrimitiveShape::Sphere { radius } => Sphere::new(*radius).into(),
        PrimitiveShape::Plane { size } => Plane3d::default().mesh().size(size.x, size.y).into(),
        PrimitiveShape::Cylinder { radius, height } => Cylinder::new(*radius, *height).into(),
        PrimitiveShape::Capsule { radius, length } => Capsule3d::new(*radius, *length).into(),
    }
}

/// Builds a `StandardMaterial` from the document's material data.
fn material_from_core(material: &MaterialData) -> StandardMaterial {
    StandardMaterial {
        base_color: color_from_core(material.base_color),
        metallic: material.metallic,
        perceptual_roughness: material.perceptual_roughness,
        unlit: material.unlit,
        ..default()
    }
}

/// Converts the core sRGB color into a Bevy color.
fn color_from_core(color: bevy_forge_core::Color) -> Color {
    Color::srgba(color.r, color.g, color.b, color.a)
}

fn visibility_from_core(mode: VisibilityMode) -> Visibility {
    match mode {
        VisibilityMode::Inherited => Visibility::Inherited,
        VisibilityMode::Visible => Visibility::Visible,
        VisibilityMode::Hidden => Visibility::Hidden,
    }
}

fn visibility_to_core(visibility: Visibility) -> VisibilityMode {
    match visibility {
        Visibility::Inherited => VisibilityMode::Inherited,
        Visibility::Visible => VisibilityMode::Visible,
        Visibility::Hidden => VisibilityMode::Hidden,
    }
}

/// Whether the node has a `Mesh3d` component that produces a real Bevy mesh.
fn has_primitive_mesh(node: &EntityNode) -> bool {
    node.components.iter().any(|component| {
        matches!(
            component,
            ComponentData::Mesh3d(data) if matches!(data.mesh, MeshSource::Primitive(_))
        )
    })
}

fn non_empty_or<'a>(value: Option<&'a str>, default: &'a str) -> &'a str {
    match value {
        Some(value) if !value.is_empty() => value,
        _ => default,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use bevy::math::EulerRot;
    use bevy_forge_core::{CustomComponent, CustomField, Mesh3dData, Vec3 as CoreVec3};

    use super::*;

    #[derive(Resource)]
    struct TestDoc(SceneDoc);

    #[derive(Resource)]
    struct TestSpawn {
        entities: HashMap<EntityId, Entity>,
        first_mesh: Option<Entity>,
    }

    fn demo_project_root() -> PathBuf {
        PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/demo-project"
        ))
    }

    fn garden_doc() -> (Project, SceneDoc) {
        let root = demo_project_root();
        let project = Project::open(&root).expect("demo project must open");
        let doc = project
            .load_scene(project.root.join(DEFAULT_SCENE))
            .expect("garden scene must load");
        (project, doc)
    }

    fn spawn_test_doc(
        mut commands: Commands,
        mut meshes: ResMut<Assets<Mesh>>,
        mut materials: ResMut<Assets<StandardMaterial>>,
        doc: Res<TestDoc>,
    ) {
        let spawned = spawn_document(&mut commands, &mut meshes, &mut materials, &doc.0);
        commands.insert_resource(TestSpawn {
            entities: spawned.entities,
            first_mesh: spawned.first_mesh,
        });
    }

    fn spawn_app(doc: SceneDoc) -> App {
        let mut app = App::new();
        app.init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>()
            .insert_resource(TestDoc(doc))
            .add_systems(Startup, spawn_test_doc);
        app.update();
        app
    }

    fn component_names(app: &App, entity: Entity) -> BTreeSet<String> {
        app.world()
            .inspect_entity(entity)
            .expect("entity must exist")
            .map(|(_, info)| info.name().to_string())
            .collect()
    }

    #[test]
    fn config_defaults_and_overrides_parse_without_touching_the_environment() {
        // Unset project and scene means "no scene"; this keeps the M0 example standalone.
        assert!(SceneConfig::from_values(None, None, None).is_none());
        let defaults = SceneConfig::from_values(Some("examples/demo-project"), None, None)
            .expect("explicit project enables the default scene");
        assert_eq!(defaults.project_root, PathBuf::from(DEFAULT_PROJECT));
        assert_eq!(defaults.scene_path, PathBuf::from(DEFAULT_SCENE));
        assert_eq!(defaults.save_path, PathBuf::from(DEFAULT_SAVE_PATH));
        assert_eq!(defaults.save_path, PathBuf::from("scenes/edited.forge.ron"));

        let custom = SceneConfig::from_values(
            Some("/tmp/demo"),
            Some("scenes/level.forge.ron"),
            Some("saves/level.forge.ron"),
        )
        .expect("explicit values enable loading");
        assert_eq!(custom.project_root, PathBuf::from("/tmp/demo"));
        assert_eq!(custom.scene_path, PathBuf::from("scenes/level.forge.ron"));
        assert_eq!(custom.save_path, PathBuf::from("saves/level.forge.ron"));

        // Empty project/save fall back, empty scene disables loading.
        let fallbacks = SceneConfig::from_values(Some(""), Some("scenes/x.forge.ron"), Some(""))
            .expect("empty project/save are not fatal");
        assert_eq!(fallbacks.project_root, PathBuf::from(DEFAULT_PROJECT));
        assert_eq!(fallbacks.save_path, PathBuf::from(DEFAULT_SAVE_PATH));
        assert!(SceneConfig::from_values(None, Some(""), None).is_none());
    }

    #[test]
    fn garden_scene_loads_nine_entities_and_seven_roots() {
        let (project, doc) = garden_doc();
        assert_eq!(project.name, "forge-demo");
        assert_eq!(doc.name, "Garden Demo");
        assert_eq!(doc.entities.len(), 9);
        assert_eq!(doc.roots.len(), 7);
        assert_eq!(doc.depth_first_ids().len(), 9);
        assert!(doc.check_integrity().is_empty());
    }

    #[test]
    fn garden_spawns_meshes_lights_camera_and_materials() {
        let (_, doc) = garden_doc();
        let mut app = spawn_app(doc);
        let world = app.world_mut();
        let spawned = world.resource::<TestSpawn>();

        assert_eq!(spawned.entities.len(), 9);
        // Six primitive meshes and their materials: Ground, Shrub, Flower Stem,
        // Flower Bloom, Orbit Crystal, Lantern Post.
        assert_eq!(world.resource::<Assets<Mesh>>().len(), 6);
        assert_eq!(world.resource::<Assets<StandardMaterial>>().len(), 6);
        // First mesh in depth-first order is Ground (Camera and Sun come first).
        assert_eq!(spawned.first_mesh, Some(spawned.entities[&3]));

        let camera = spawned.entities[&1];
        assert_eq!(world.get::<Name>(camera).unwrap().as_str(), "Camera");
        assert!(world.get::<Camera3d>(camera).is_some());
        assert_eq!(
            world.get::<Tonemapping>(camera),
            Some(&Tonemapping::AcesFitted)
        );
        let camera_transform = world.get::<Transform>(camera).unwrap();
        assert_eq!(camera_transform.translation, Vec3::new(7.5, 5.0, 12.0));
        let expected = Quat::from_euler(
            EulerRot::XYZ,
            (-16.0f32).to_radians(),
            30.0f32.to_radians(),
            0.0,
        );
        assert!(
            camera_transform.rotation.abs_diff_eq(expected, 1e-5),
            "expected XYZ Euler degrees converted to a quaternion, got {:?}",
            camera_transform.rotation
        );

        let sun = world.get::<DirectionalLight>(spawned.entities[&2]).unwrap();
        assert_eq!(sun.illuminance, 11_000.0);
        assert!(sun.shadow_maps_enabled);

        let glow = world.get::<PointLight>(spawned.entities[&9]).unwrap();
        assert_eq!(glow.intensity, 600.0);
        assert_eq!(glow.range, 12.0);
        assert!(glow.shadow_maps_enabled);

        let ground = spawned.entities[&3];
        assert!(world.get::<Mesh3d>(ground).is_some());
        assert!(world
            .get::<MeshMaterial3d<StandardMaterial>>(ground)
            .is_some());

        // The garden custom component is skipped, but the entity itself and its
        // mesh still spawn.
        let crystal = spawned.entities[&7];
        assert!(world.get::<Mesh3d>(crystal).is_some());
        assert_eq!(
            world.get::<Name>(crystal).unwrap().as_str(),
            "Orbit Crystal"
        );
    }

    #[test]
    fn garden_hierarchy_links_parent_and_child_entities() {
        let (_, doc) = garden_doc();
        let mut app = spawn_app(doc);
        let world = app.world_mut();
        let spawned = world.resource::<TestSpawn>();

        let stem = spawned.entities[&5];
        let bloom = spawned.entities[&6];
        let post = spawned.entities[&8];
        let glow = spawned.entities[&9];

        assert_eq!(world.get::<ChildOf>(bloom).map(ChildOf::parent), Some(stem));
        assert_eq!(world.get::<ChildOf>(glow).map(ChildOf::parent), Some(post));
        assert_eq!(world.get::<ChildOf>(stem), None);
        assert_eq!(world.get::<ChildOf>(spawned.entities[&1]), None);
        assert!(world.get::<Children>(stem).unwrap().contains(&bloom));
        assert!(world.get::<Children>(post).unwrap().contains(&glow));

        let root_count = world
            .query_filtered::<Entity, (With<Name>, With<Transform>, Without<ChildOf>)>()
            .iter(world)
            .count();
        let entity_count = world
            .query_filtered::<Entity, (With<Name>, With<Transform>)>()
            .iter(world)
            .count();
        assert_eq!(root_count, 7);
        assert_eq!(entity_count, 9);
    }

    #[test]
    fn custom_component_is_skipped_without_changing_the_component_set() {
        let mut doc = SceneDoc::new("Custom Skip");
        let with_custom = doc.add_entity("With Custom", None);
        let without_custom = doc.add_entity("Without Custom", None);
        for id in [with_custom, without_custom] {
            doc.add_component(
                id,
                ComponentData::Mesh3d(Mesh3dData {
                    mesh: MeshSource::Primitive(PrimitiveShape::Cuboid {
                        size: CoreVec3::ONE,
                    }),
                    material: MaterialData::default(),
                }),
            );
            doc.add_component(id, ComponentData::Visibility(VisibilityMode::Hidden));
        }
        doc.add_component(
            with_custom,
            ComponentData::Custom(CustomComponent {
                type_path: "forge_demo::Orbit".into(),
                fields: vec![CustomField {
                    name: "radius".into(),
                    expr: "2.4".into(),
                }],
            }),
        );

        let app = spawn_app(doc);
        let spawned = app.world().resource::<TestSpawn>();
        let a = spawned.entities[&with_custom];
        let b = spawned.entities[&without_custom];

        assert_eq!(component_names(&app, a), component_names(&app, b));
        assert_eq!(
            component_names(&app, a).len(),
            component_names(&app, b).len()
        );
        assert!(app.world().get::<Mesh3d>(a).is_some());
        assert_eq!(app.world().get::<Visibility>(a), Some(&Visibility::Hidden));
    }

    #[test]
    fn primitive_shapes_spawn_meshes_and_asset_meshes_are_skipped() {
        let mut doc = SceneDoc::new("Primitives");
        let primitives = [
            PrimitiveShape::Cuboid {
                size: CoreVec3::new(1.0, 2.0, 3.0),
            },
            PrimitiveShape::Sphere { radius: 0.5 },
            PrimitiveShape::Plane {
                size: bevy_forge_core::Vec2::new(4.0, 6.0),
            },
            PrimitiveShape::Cylinder {
                radius: 0.25,
                height: 2.0,
            },
            PrimitiveShape::Capsule {
                radius: 0.4,
                length: 1.2,
            },
        ];
        let mut ids = Vec::new();
        for (index, shape) in primitives.into_iter().enumerate() {
            let id = doc.add_entity(format!("Primitive {index}"), None);
            doc.add_component(
                id,
                ComponentData::Mesh3d(Mesh3dData {
                    mesh: MeshSource::Primitive(shape),
                    material: MaterialData::default(),
                }),
            );
            ids.push(id);
        }
        let asset = doc.add_entity("Asset Mesh", None);
        doc.add_component(
            asset,
            ComponentData::Mesh3d(Mesh3dData {
                mesh: MeshSource::Asset("models/robot.gltf#Mesh0".into()),
                material: MaterialData::default(),
            }),
        );

        let mut app = spawn_app(doc);
        let world = app.world_mut();
        let spawned = world.resource::<TestSpawn>();
        for id in &ids {
            assert!(
                world.get::<Mesh3d>(spawned.entities[id]).is_some(),
                "primitive {id} must spawn a Mesh3d"
            );
        }
        assert!(world.get::<Mesh3d>(spawned.entities[&asset]).is_none());
        assert_eq!(world.resource::<Assets<Mesh>>().len(), 5);
        assert_eq!(world.resource::<Assets<StandardMaterial>>().len(), 5);
    }
}
