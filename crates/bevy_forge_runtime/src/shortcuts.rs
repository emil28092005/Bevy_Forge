//! Editor keyboard shortcuts.
//!
//! M1 hotkeys:
//!
//! | Key | Action |
//! |---|---|
//! | `Ctrl+S` | sync the live ECS into the document and save the scene |
//! | `F` | move the [`EditorCamera`] focus to the selected entity |
//! | `Delete` | delete the selected subtree from the ECS and the document |
//! | `Ctrl+D` | duplicate the selected subtree and select the copy |
//!
//! Delete and duplicate are structural edits and are intentionally **not
//! undoable in M1**; only Transform edits from the inspector/gizmo go through
//! [`crate::history`]. All shortcuts are ignored while
//! [`crate::EditorState::enabled`] is false. Actions that need a selection are
//! also ignored when nothing is selected.

use bevy::prelude::*;
use bevy_forge_core::EntityId;

use crate::{
    gizmo::{camera_transform, EditorCamera},
    plugin::{editor_active, Selection},
    scene::{
        duplicate_subtree, remove_subtree_entities, save_scene, sync_doc_from_ecs, SceneDocument,
    },
};

/// Installs the editor hotkeys.
pub struct ShortcutsPlugin;

impl Plugin for ShortcutsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                save_scene_shortcut,
                focus_selected,
                delete_selected,
                duplicate_selected,
            )
                .chain()
                .run_if(editor_active),
        );
    }
}

/// `Ctrl+S`: sync `Name`/`Transform`/`Visibility` then write the scene.
fn save_scene_shortcut(
    keys: Res<ButtonInput<KeyCode>>,
    document: Option<ResMut<SceneDocument>>,
    names: Query<&Name>,
    transforms: Query<&Transform>,
    visibilities: Query<&Visibility>,
) {
    if !ctrl_held(&keys) || !keys.just_pressed(KeyCode::KeyS) {
        return;
    }
    let Some(mut document) = document else {
        return;
    };

    let synced = sync_doc_from_ecs(&mut document, &names, &transforms, &visibilities);
    match save_scene(&document) {
        Ok(path) => info!(
            "shortcut: saved {} ({synced} entities synced)",
            path.display()
        ),
        Err(error) => warn!("shortcut: save failed: {error}"),
    }
}

/// `F` (without any modifier): focus the editor camera on the selection.
fn focus_selected(
    keys: Res<ButtonInput<KeyCode>>,
    selection: Res<Selection>,
    globals: Query<&GlobalTransform>,
    mut cameras: Query<(&mut EditorCamera, &mut Transform)>,
) {
    if !keys.just_pressed(KeyCode::KeyF) || any_modifier_held(&keys) {
        return;
    }
    let Some(entity) = selection.0 else {
        return;
    };
    let Ok(global) = globals.get(entity) else {
        return;
    };
    let Ok((mut camera, mut transform)) = cameras.single_mut() else {
        return;
    };

    camera.focus = global.translation();
    // Keep the orbit model consistent so the camera actually moves this frame;
    // yaw, pitch and distance stay untouched.
    *transform = camera_transform(&camera);
    info!(
        "shortcut: focus {entity} at ({}, {}, {})",
        camera.focus.x, camera.focus.y, camera.focus.z
    );
}

/// `Delete`: remove the selected subtree from the document, the entity map and
/// the ECS, then clear the selection. Not undoable in M1.
fn delete_selected(
    keys: Res<ButtonInput<KeyCode>>,
    document: Option<ResMut<SceneDocument>>,
    mut selection: ResMut<Selection>,
    cameras: Query<(), Or<(With<EditorCamera>, With<Camera3d>)>>,
    mut commands: Commands,
) {
    if !keys.just_pressed(KeyCode::Delete) {
        return;
    }
    let Some(entity) = selection.0 else {
        return;
    };
    let Some(mut document) = document else {
        return;
    };
    let Some(id) = tracked_id(&document, entity) else {
        return;
    };
    if subtree_contains_camera(&document, id, &cameras) {
        warn!("shortcut: refusing to delete camera subtree {id} (editor camera must stay alive)");
        return;
    }

    let removed = remove_subtree_entities(&mut document, id);
    // `remove_subtree_entities` returns parent-first document order, so despawn
    // in reverse to take the children down before their parents.
    for removed_entity in removed.iter().rev() {
        commands.entity(*removed_entity).despawn();
    }
    selection.0 = None;
    info!("shortcut: deleted {id} ({} entities)", removed.len());
}

/// `Ctrl+D`: deep-copy the selected subtree in the document and the ECS, then
/// select the copy. Not undoable in M1.
fn duplicate_selected(
    keys: Res<ButtonInput<KeyCode>>,
    document: Option<ResMut<SceneDocument>>,
    mut selection: ResMut<Selection>,
    cameras: Query<(), Or<(With<EditorCamera>, With<Camera3d>)>>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
) {
    if !ctrl_held(&keys) || !keys.just_pressed(KeyCode::KeyD) {
        return;
    }
    let Some(entity) = selection.0 else {
        return;
    };
    let Some(mut document) = document else {
        return;
    };
    let Some(id) = tracked_id(&document, entity) else {
        return;
    };
    if subtree_contains_camera(&document, id, &cameras) {
        warn!("shortcut: refusing to duplicate camera subtree {id} (only one editor camera)");
        return;
    }

    let Some(new_root) = duplicate_subtree(
        &mut document,
        id,
        &mut commands,
        &mut meshes,
        &mut materials,
    ) else {
        return;
    };
    if let Some(new_entity) = document.entities.get(&new_root).copied() {
        selection.0 = Some(new_entity);
    }
    info!("shortcut: duplicated {id} -> {new_root}");
}

/// Whether `id` or one of its descendants is a camera entity.
///
/// M1 refuses to delete or duplicate a camera subtree: the editor camera is
/// adopted from the scene, so removing it breaks gizmo/camera behavior, and a
/// duplicated `Camera3d` would leave two active cameras.
fn subtree_contains_camera(
    document: &SceneDocument,
    id: EntityId,
    cameras: &Query<(), Or<(With<EditorCamera>, With<Camera3d>)>>,
) -> bool {
    document.entities.iter().any(|(other_id, entity)| {
        (*other_id == id || document.doc.is_ancestor(id, *other_id)) && cameras.contains(*entity)
    })
}

fn ctrl_held(keys: &ButtonInput<KeyCode>) -> bool {
    keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight])
}

fn any_modifier_held(keys: &ButtonInput<KeyCode>) -> bool {
    keys.any_pressed([
        KeyCode::ControlLeft,
        KeyCode::ControlRight,
        KeyCode::AltLeft,
        KeyCode::AltRight,
        KeyCode::ShiftLeft,
        KeyCode::ShiftRight,
        KeyCode::SuperLeft,
        KeyCode::SuperRight,
    ])
}

/// Finds the document id mapped to a live ECS entity.
fn tracked_id(document: &SceneDocument, entity: Entity) -> Option<EntityId> {
    document
        .entities
        .iter()
        .find_map(|(id, candidate)| (*candidate == entity).then_some(*id))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    use bevy::math::EulerRot;
    use bevy_forge_core::{
        ComponentData, CustomComponent, CustomField, Mesh3dData, Project, SceneDoc,
        Transform as CoreTransform, VisibilityMode,
    };

    use super::*;
    use crate::{plugin::EditorState, scene::SceneDocument};

    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

    /// A throwaway Bevy project on disk, removed on drop.
    struct TempProject {
        root: PathBuf,
    }

    impl TempProject {
        fn new(label: &str) -> Self {
            let unique = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir()
                .join(format!("forge-t12-{label}-{}-{unique}", std::process::id()));
            std::fs::create_dir_all(root.join("scenes")).expect("create temp scenes dir");
            std::fs::write(
                root.join("Cargo.toml"),
                "[package]\nname = \"forge-t12-test\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nbevy = \"0.20\"\n",
            )
            .expect("write temp Cargo.toml");
            Self { root }
        }

        fn open(&self) -> Project {
            Project::open(&self.root).expect("temp project must open")
        }

        fn manifest(&self) -> String {
            std::fs::read_to_string(self.root.join("Cargo.toml")).expect("temp manifest")
        }
    }

    impl Drop for TempProject {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn dummy_project() -> Project {
        Project {
            root: PathBuf::from("/tmp/forge-t12"),
            name: "forge-t12-test".into(),
            assets_dir: PathBuf::from("/tmp/forge-t12"),
            bevy_version: Some("0.20".into()),
        }
    }

    fn scene_document(
        project: Project,
        doc: SceneDoc,
        entities: HashMap<EntityId, Entity>,
    ) -> SceneDocument {
        SceneDocument {
            doc,
            project,
            scene_path: PathBuf::from("scenes/test.forge.ron"),
            save_path: PathBuf::from("scenes/out.forge.ron"),
            entities,
            loaded: true,
        }
    }

    /// An app with the resources the real `DefaultPlugins` app provides for the
    /// shortcut systems, minus the window/renderer.
    fn headless_app() -> App {
        let mut app = App::new();
        app.init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>()
            .init_resource::<ButtonInput<KeyCode>>()
            .insert_resource(EditorState::default())
            .insert_resource(Selection(None));
        app
    }

    fn press(app: &mut App, keys: impl IntoIterator<Item = KeyCode>) {
        let mut input = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        input.clear();
        for key in keys {
            input.press(key);
        }
    }

    fn spawn_named(world: &mut World, name: &'static str, parent: Option<Entity>) -> Entity {
        let mut entity = world.spawn((
            Name::new(name),
            Transform::default(),
            GlobalTransform::default(),
        ));
        if let Some(parent) = parent {
            entity.insert(ChildOf(parent));
        }
        entity.id()
    }

    fn custom_component() -> CustomComponent {
        CustomComponent {
            type_path: "forge_t12::Marker".into(),
            fields: vec![CustomField {
                name: "value".into(),
                expr: "7".into(),
            }],
        }
    }

    fn assert_close(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 1e-3,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn shortcut_focus_sets_editor_camera_focus() {
        let mut app = headless_app();
        let target = app
            .world_mut()
            .spawn(GlobalTransform::from_translation(Vec3::new(2.0, 3.0, 4.0)))
            .id();
        let default_camera = EditorCamera::default();
        let camera_entity = app
            .world_mut()
            .spawn((
                default_camera,
                Transform::default(),
                GlobalTransform::default(),
            ))
            .id();
        app.world_mut().resource_mut::<Selection>().0 = Some(target);
        app.add_plugins(ShortcutsPlugin);

        press(&mut app, [KeyCode::KeyF]);
        app.update();

        let camera = *app.world().get::<EditorCamera>(camera_entity).unwrap();
        assert_eq!(camera.focus, Vec3::new(2.0, 3.0, 4.0));
        // Yaw/pitch/distance stay untouched by focus.
        assert_eq!(camera.yaw, default_camera.yaw);
        assert_eq!(camera.pitch, default_camera.pitch);
        assert_eq!(camera.distance, default_camera.distance);
        let transform = *app.world().get::<Transform>(camera_entity).unwrap();
        assert!(transform
            .translation
            .abs_diff_eq(camera_transform(&camera).translation, 1e-4));

        // `F` must not fire while a modifier is held.
        app.world_mut().resource_mut::<Selection>().0 = Some(target);
        press(&mut app, [KeyCode::ControlLeft, KeyCode::KeyF]);
        app.update();
        let camera = *app.world().get::<EditorCamera>(camera_entity).unwrap();
        assert_eq!(camera.focus, Vec3::new(2.0, 3.0, 4.0));
    }

    #[test]
    fn shortcut_delete_removes_selected_subtree_from_doc_and_map() {
        let mut doc = SceneDoc::new("Delete");
        let root = doc.add_entity("Root", None);
        let child = doc.add_entity("Child", Some(root));
        let sibling = doc.add_entity("Sibling", None);

        let mut app = headless_app();
        let (root_ecs, child_ecs, sibling_ecs) = {
            let world = app.world_mut();
            let root_ecs = spawn_named(world, "Root", None);
            let child_ecs = spawn_named(world, "Child", Some(root_ecs));
            let sibling_ecs = spawn_named(world, "Sibling", None);
            (root_ecs, child_ecs, sibling_ecs)
        };
        let mut entities = HashMap::new();
        entities.insert(root, root_ecs);
        entities.insert(child, child_ecs);
        entities.insert(sibling, sibling_ecs);

        app.insert_resource(scene_document(dummy_project(), doc, entities));
        app.insert_resource(Selection(Some(root_ecs)));
        app.add_plugins(ShortcutsPlugin);

        press(&mut app, [KeyCode::Delete]);
        app.update();

        let document = app.world().resource::<SceneDocument>();
        assert!(document.doc.entity(root).is_none());
        assert!(document.doc.entity(child).is_none());
        assert!(document.doc.entity(sibling).is_some());
        assert_eq!(document.entities.len(), 1);
        assert_eq!(document.entities.get(&sibling), Some(&sibling_ecs));
        assert_eq!(app.world().resource::<Selection>().0, None);

        let world = app.world();
        assert!(world.get::<Name>(root_ecs).is_none());
        assert!(world.get::<Name>(child_ecs).is_none());
        assert!(world.get::<Name>(sibling_ecs).is_some());
    }

    #[test]
    fn shortcut_duplicate_deep_copies_subtree_in_doc_and_map_and_selects_copy() {
        let mut doc = SceneDoc::new("Duplicate");
        let root = doc.add_entity("Root", None);
        doc.add_component(root, ComponentData::Mesh3d(Mesh3dData::default()));
        doc.add_component(root, ComponentData::Custom(custom_component()));
        let child = doc.add_entity("Child", Some(root));

        let mut app = headless_app();
        let (root_ecs, child_ecs) = {
            let world = app.world_mut();
            let root_ecs = spawn_named(world, "Root", None);
            let child_ecs = spawn_named(world, "Child", Some(root_ecs));
            (root_ecs, child_ecs)
        };
        let mut entities = HashMap::new();
        entities.insert(root, root_ecs);
        entities.insert(child, child_ecs);

        app.insert_resource(scene_document(dummy_project(), doc, entities));
        app.insert_resource(Selection(Some(root_ecs)));
        app.add_plugins(ShortcutsPlugin);

        press(&mut app, [KeyCode::ControlLeft, KeyCode::KeyD]);
        app.update();

        let document = app.world().resource::<SceneDocument>();
        assert_eq!(document.doc.entities.len(), 4);
        assert_eq!(document.doc.roots.len(), 2);
        let new_root = document.doc.roots[1];
        assert_ne!(new_root, root);
        let new_child = document.doc.entity(new_root).unwrap().children[0];
        assert!(document.doc.is_ancestor(new_root, new_child));
        assert_eq!(document.doc.entity(new_root).unwrap().name, "Root Copy");
        assert_eq!(document.doc.entity(new_child).unwrap().name, "Child");
        assert_eq!(document.entities.len(), 4);
        let new_root_ecs = document.entities[&new_root];
        let new_child_ecs = document.entities[&new_child];
        assert_eq!(document.entities[&root], root_ecs);
        assert_ne!(new_root_ecs, root_ecs);
        assert_eq!(app.world().resource::<Selection>().0, Some(new_root_ecs));

        // Deep copy keeps the custom component and the mesh component data.
        let copy = document.doc.entity(new_root).unwrap();
        assert_eq!(
            copy.component("custom:forge_t12::Marker"),
            Some(&ComponentData::Custom(custom_component()))
        );
        assert!(copy.component("mesh3d").is_some());

        let world = app.world();
        assert_eq!(
            world.get::<Name>(new_root_ecs).unwrap().as_str(),
            "Root Copy"
        );
        assert_eq!(
            world.get::<ChildOf>(new_child_ecs).map(ChildOf::parent),
            Some(new_root_ecs)
        );
        assert!(world.get::<Mesh3d>(new_root_ecs).is_some());
        assert!(world.get::<Name>(root_ecs).is_some());
    }

    #[test]
    fn shortcut_save_round_trips_ecs_edits_in_a_temp_project() {
        let temp = TempProject::new("save");
        let project = temp.open();
        let manifest_before = temp.manifest();

        let mut doc = SceneDoc::new("T12 Round Trip");
        let root = doc.add_entity("Root", None);
        doc.add_component(root, ComponentData::Mesh3d(Mesh3dData::default()));
        doc.add_component(root, ComponentData::Custom(custom_component()));
        doc.add_component(root, ComponentData::Visibility(VisibilityMode::Hidden));
        let child = doc.add_entity("Child", Some(root));

        let mut app = headless_app();
        let (root_ecs, child_ecs) = {
            let world = app.world_mut();
            let root_transform = Transform::from_xyz(1.5, -2.0, 3.25)
                .with_rotation(Quat::from_euler(
                    EulerRot::XYZ,
                    10.0f32.to_radians(),
                    20.0f32.to_radians(),
                    (-30.0f32).to_radians(),
                ))
                .with_scale(Vec3::new(2.0, 1.0, 0.5));
            let root_ecs = world
                .spawn((
                    Name::new("Renamed Root"),
                    root_transform,
                    Visibility::Hidden,
                ))
                .id();
            let child_ecs = world
                .spawn((
                    Name::new("Renamed Child"),
                    Transform::from_xyz(0.5, 1.0, -1.5),
                    ChildOf(root_ecs),
                ))
                .id();
            (root_ecs, child_ecs)
        };
        let mut entities = HashMap::new();
        entities.insert(root, root_ecs);
        entities.insert(child, child_ecs);

        app.insert_resource(scene_document(project.clone(), doc, entities));
        app.insert_resource(Selection(Some(root_ecs)));
        app.add_plugins(ShortcutsPlugin);

        press(&mut app, [KeyCode::ControlLeft, KeyCode::KeyS]);
        app.update();

        let save_path = temp.root.join("scenes/out.forge.ron");
        assert!(save_path.is_file(), "Ctrl+S must write the scene file");
        let loaded = project
            .load_scene(&save_path)
            .expect("saved scene must parse");
        assert_eq!(loaded.name, "T12 Round Trip");
        assert!(loaded.check_integrity().is_empty());

        let loaded_root = loaded.entity(root).expect("root must round-trip");
        assert_eq!(loaded_root.name, "Renamed Root");
        assert_core_transform(
            &loaded_root.transform,
            Vec3::new(1.5, -2.0, 3.25),
            [10.0, 20.0, -30.0],
            Vec3::new(2.0, 1.0, 0.5),
        );
        assert_eq!(
            loaded_root.component("visibility"),
            Some(&ComponentData::Visibility(VisibilityMode::Hidden))
        );
        assert_eq!(
            loaded_root.component("custom:forge_t12::Marker"),
            Some(&ComponentData::Custom(custom_component()))
        );
        assert!(loaded_root.component("mesh3d").is_some());

        let loaded_child = loaded.entity(child).expect("child must round-trip");
        assert_eq!(loaded_child.name, "Renamed Child");
        assert_core_transform(
            &loaded_child.transform,
            Vec3::new(0.5, 1.0, -1.5),
            [0.0, 0.0, 0.0],
            Vec3::ONE,
        );
        // No visibility component was created just because Bevy has a default
        // `Visibility` value.
        assert!(loaded_child.components.is_empty());

        // Only the requested scene was written; the project manifest is untouched.
        let mut scene_files: Vec<_> = std::fs::read_dir(temp.root.join("scenes"))
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        scene_files.sort();
        assert_eq!(scene_files, vec![std::ffi::OsString::from("out.forge.ron")]);
        assert_eq!(temp.manifest(), manifest_before);
    }

    #[test]
    fn shortcut_actions_are_ignored_when_editor_is_disabled() {
        let mut doc = SceneDoc::new("Disabled");
        let root = doc.add_entity("Root", None);
        let mut app = headless_app();
        let root_ecs = spawn_named(app.world_mut(), "Root", None);
        let mut entities = HashMap::new();
        entities.insert(root, root_ecs);

        app.insert_resource(scene_document(dummy_project(), doc, entities));
        app.insert_resource(Selection(Some(root_ecs)));
        app.world_mut().resource_mut::<EditorState>().enabled = false;
        app.add_plugins(ShortcutsPlugin);

        press(&mut app, [KeyCode::Delete]);
        app.update();

        assert!(app
            .world()
            .resource::<SceneDocument>()
            .doc
            .entity(root)
            .is_some());
        assert_eq!(app.world().resource::<Selection>().0, Some(root_ecs));
    }

    #[test]
    fn delete_refuses_a_camera_subtree() {
        let mut doc = SceneDoc::new("camera-scene");
        let id = doc.add_entity("Camera", None);
        assert!(doc.set_component(id, ComponentData::Camera3d));

        let mut app = headless_app();
        let camera = app.world_mut().spawn(Camera3d::default()).id();
        let entities = HashMap::from([(id, camera)]);
        app.insert_resource(scene_document(dummy_project(), doc, entities));
        app.insert_resource(Selection(Some(camera)));

        press(&mut app, [KeyCode::Delete]);
        app.update();

        let document = app.world().resource::<SceneDocument>();
        assert!(
            document.doc.entity(id).is_some(),
            "the camera node must stay in the document"
        );
        assert_eq!(
            document.entities.get(&id),
            Some(&camera),
            "the camera mapping must stay"
        );
        assert_eq!(app.world().resource::<Selection>().0, Some(camera));
    }

    fn assert_core_transform(
        transform: &CoreTransform,
        translation: Vec3,
        rotation_degrees: [f32; 3],
        scale: Vec3,
    ) {
        assert_close(transform.translation.x, translation.x);
        assert_close(transform.translation.y, translation.y);
        assert_close(transform.translation.z, translation.z);
        assert_close(transform.rotation.x, rotation_degrees[0]);
        assert_close(transform.rotation.y, rotation_degrees[1]);
        assert_close(transform.rotation.z, rotation_degrees[2]);
        assert_close(transform.scale.x, scale.x);
        assert_close(transform.scale.y, scale.y);
        assert_close(transform.scale.z, scale.z);
    }
}
