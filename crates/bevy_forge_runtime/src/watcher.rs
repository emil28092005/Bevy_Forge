//! `.forge.ron` hot reload watcher (T23, M2 Live).
//!
//! The watcher polls the mtime of the loaded scene file about twice a second.
//! When it changes, the file is parsed with [`Project::load_scene`] and the
//! supported editor fields of the entities that still exist are copied into the
//! live ECS and the document:
//!
//! - `Transform` (core XYZ Euler degrees converted back to a quaternion),
//! - `Name`,
//! - `Visibility`.
//!
//! M2 deliberately does **not** support structural changes on reload: adding or
//! removing entities or components is reported once per reload with
//! `watcher: add/remove ignored`, and only the common entity IDs are updated.
//! The watcher never spawns or despawns anything, so the scene camera and the
//! [`EditorCamera`](crate::gizmo::EditorCamera) stay alive no matter what the
//! file says. Without a loaded [`SceneDocument`] the watcher is a no-op.
//!
//! Watching the save target is out of scope: `Ctrl+S` writes
//! [`SceneDocument::save_path`], which is normally a different file from the
//! loaded source scene.

use std::{collections::BTreeSet, time::SystemTime};

use bevy::prelude::*;
use bevy_forge_core::{ComponentData, EntityId, SceneDoc, VisibilityMode};

use crate::{
    plugin::{editor_active, EditorState},
    scene::{transform_from_core, SceneDocument},
};

/// Seconds between two mtime polls.
pub const WATCH_INTERVAL_SECS: f32 = 0.5;

/// Poll state for the loaded scene file.
#[derive(Resource, Debug)]
pub struct SceneWatcher {
    /// Mtime observed at the last poll; the first observation only establishes a
    /// baseline and does not trigger a reload.
    pub last_mtime: Option<SystemTime>,
    /// Seconds accumulated since the last poll.
    pub last_check: f32,
}

impl Default for SceneWatcher {
    fn default() -> Self {
        Self {
            last_mtime: None,
            last_check: 0.0,
        }
    }
}

/// Installs the scene file watcher.
pub struct WatcherPlugin;

impl Plugin for WatcherPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SceneWatcher>()
            // `EditorPlugin` installs this too; initializing it here keeps the
            // plugin self-contained for standalone apps and unit tests.
            .init_resource::<EditorState>()
            .add_systems(Update, poll_scene_file.run_if(editor_active));
    }
}

/// Classification of a freshly observed mtime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MtimeEvent {
    /// First observation: remember it, do not reload.
    Baseline,
    /// Same mtime as the previous poll: nothing happened.
    Unchanged,
    /// The file was modified since the previous poll.
    Changed,
}

/// Compares the stored mtime with a freshly observed one.
pub fn mtime_event(previous: Option<SystemTime>, current: SystemTime) -> MtimeEvent {
    match previous {
        None => MtimeEvent::Baseline,
        Some(previous) if previous == current => MtimeEvent::Unchanged,
        Some(_) => MtimeEvent::Changed,
    }
}

/// Whether a reloaded document has exactly the live document's entity IDs.
pub fn same_entity_ids(current: &SceneDoc, reloaded: &SceneDoc) -> bool {
    let current: BTreeSet<EntityId> = current.entities.keys().copied().collect();
    let reloaded: BTreeSet<EntityId> = reloaded.entities.keys().copied().collect();
    current == reloaded
}

/// Polls the scene mtime every [`WATCH_INTERVAL_SECS`] and reloads on change.
fn poll_scene_file(
    time: Res<Time>,
    document: Option<ResMut<SceneDocument>>,
    mut watcher: ResMut<SceneWatcher>,
    mut names: Query<&mut Name>,
    mut transforms: Query<&mut Transform>,
    mut visibilities: Query<&mut Visibility>,
) {
    watcher.last_check += time.delta_secs();
    if watcher.last_check < WATCH_INTERVAL_SECS {
        return;
    }
    watcher.last_check = 0.0;

    let Some(mut document) = document else {
        return;
    };
    let path = document.project.root.join(&document.scene_path);
    let mtime = std::fs::metadata(&path)
        .and_then(|metadata| metadata.modified())
        .ok();
    let Some(mtime) = mtime else {
        // A missing/unreadable scene is not fatal for the live editor; the next
        // poll simply tries again.
        return;
    };

    match mtime_event(watcher.last_mtime, mtime) {
        MtimeEvent::Unchanged => return,
        MtimeEvent::Baseline => {
            watcher.last_mtime = Some(mtime);
            info!("watcher: watching {}", path.display());
            return;
        }
        MtimeEvent::Changed => watcher.last_mtime = Some(mtime),
    }

    let reloaded = match document.project.load_scene(&path) {
        Ok(reloaded) => reloaded,
        Err(error) => {
            warn!("watcher: reload failed: {error}");
            return;
        }
    };

    if !same_entity_ids(&document.doc, &reloaded) {
        info!("watcher: add/remove ignored");
    }

    let reloaded_count = apply_reload(
        &mut document,
        &reloaded,
        &mut names,
        &mut transforms,
        &mut visibilities,
    );
    info!("watcher: reloaded transforms ({reloaded_count} entities)");
}

/// Applies the reloaded transform/name/visibility to the live ECS and the
/// document, returning the number of entities whose live `Transform` was
/// updated.
///
/// Only document IDs that exist in both documents are touched; entities that
/// were added or removed on disk are skipped, and nothing is spawned or
/// despawned.
fn apply_reload(
    document: &mut SceneDocument,
    reloaded: &SceneDoc,
    names: &mut Query<&mut Name>,
    transforms: &mut Query<&mut Transform>,
    visibilities: &mut Query<&mut Visibility>,
) -> usize {
    // Snapshot the mapping first so the document can be mutated in the loop.
    let mapped: Vec<(EntityId, Entity)> = document
        .entities
        .iter()
        .map(|(id, entity)| (*id, *entity))
        .collect();

    let mut reloaded_count = 0;
    for (id, entity) in mapped {
        let Some(reloaded_node) = reloaded.entity(id) else {
            continue;
        };

        if let Ok(mut transform) = transforms.get_mut(entity) {
            *transform = transform_from_core(reloaded_node.transform);
            reloaded_count += 1;
        }
        if let Ok(mut name) = names.get_mut(entity) {
            name.set(reloaded_node.name.clone());
        }
        if let Some(ComponentData::Visibility(mode)) = reloaded_node.component("visibility") {
            if let Ok(mut visibility) = visibilities.get_mut(entity) {
                *visibility = visibility_from_core(*mode);
            }
        }

        if let Some(node) = document.doc.entity_mut(id) {
            node.transform = reloaded_node.transform;
            node.name = reloaded_node.name.clone();
            if let Some(ComponentData::Visibility(mode)) = reloaded_node.component("visibility") {
                node.components
                    .retain(|component| component.key() != "visibility");
                node.components.push(ComponentData::Visibility(*mode));
            }
        }
    }
    reloaded_count
}

/// Mirrors [`crate::scene`]'s core-to-Bevy visibility mapping.
fn visibility_from_core(mode: VisibilityMode) -> Visibility {
    match mode {
        VisibilityMode::Inherited => Visibility::Inherited,
        VisibilityMode::Visible => Visibility::Visible,
        VisibilityMode::Hidden => Visibility::Hidden,
    }
}

#[cfg(test)]
mod tests {
    use std::{
        collections::HashMap,
        path::{Path, PathBuf},
        sync::atomic::{AtomicU64, Ordering},
        time::Duration,
    };

    use bevy::math::EulerRot;
    use bevy_forge_core::{
        math::Vec3 as CoreVec3, ComponentData, Project, SceneDoc, Transform as CoreTransform,
        VisibilityMode,
    };

    use super::*;
    use crate::scene::{SceneDocument, DEFAULT_SAVE_PATH};

    static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

    /// A throwaway Bevy project on disk, removed on drop.
    struct TempProject {
        root: PathBuf,
    }

    impl TempProject {
        fn new(label: &str) -> Self {
            let unique = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
            let root = std::env::temp_dir().join(format!(
                "forge-t23-watcher-{label}-{}-{unique}",
                std::process::id()
            ));
            std::fs::create_dir_all(root.join("scenes")).expect("create temp scenes dir");
            std::fs::write(
                root.join("Cargo.toml"),
                "[package]\nname = \"forge-t23-test\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nbevy = \"0.20\"\n",
            )
            .expect("write temp Cargo.toml");
            Self { root }
        }

        fn open(&self) -> Project {
            Project::open(&self.root).expect("temp project must open")
        }

        fn save(&self, doc: &SceneDoc) -> PathBuf {
            self.open()
                .save_scene(doc, Some(Path::new("scenes/test.forge.ron")))
                .expect("scene must save")
        }
    }

    impl Drop for TempProject {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    fn scene_document(project: Project, doc: SceneDoc) -> SceneDocument {
        SceneDocument {
            doc,
            project,
            scene_path: PathBuf::from("scenes/test.forge.ron"),
            save_path: PathBuf::from(DEFAULT_SAVE_PATH),
            entities: HashMap::new(),
            loaded: true,
        }
    }

    fn watcher_app(document: Option<SceneDocument>) -> App {
        let mut app = App::new();
        app.init_resource::<Time>();
        if let Some(document) = document {
            app.insert_resource(document);
        }
        app.add_plugins(WatcherPlugin);
        app
    }

    /// Advances Bevy's clock and runs one frame, so the poll interval elapses.
    fn tick_after(app: &mut App, seconds: f32) {
        app.world_mut()
            .resource_mut::<Time>()
            .advance_by(Duration::from_secs_f32(seconds));
        app.update();
    }

    /// Forces the next poll to observe a change regardless of filesystem mtime
    /// granularity.
    fn force_change(app: &mut App) {
        app.world_mut().resource_mut::<SceneWatcher>().last_mtime = Some(SystemTime::UNIX_EPOCH);
    }

    fn core_transform(translation: [f32; 3], rotation: [f32; 3], scale: [f32; 3]) -> CoreTransform {
        CoreTransform {
            translation: CoreVec3::new(translation[0], translation[1], translation[2]),
            rotation: CoreVec3::new(rotation[0], rotation[1], rotation[2]),
            scale: CoreVec3::new(scale[0], scale[1], scale[2]),
        }
    }

    #[test]
    fn mtime_events_detect_changes_and_baseline_the_first_poll() {
        let first = SystemTime::UNIX_EPOCH + Duration::from_millis(1_000);
        assert_eq!(mtime_event(None, first), MtimeEvent::Baseline);
        assert_eq!(mtime_event(Some(first), first), MtimeEvent::Unchanged);
        assert_eq!(
            mtime_event(Some(first), first + Duration::from_millis(1)),
            MtimeEvent::Changed
        );
    }

    #[test]
    fn reload_applies_transform_name_and_visibility() {
        let temp = TempProject::new("apply");
        let project = temp.open();

        let mut doc = SceneDoc::new("Watcher Apply");
        let root = doc.add_entity("Root", None);
        doc.add_component(root, ComponentData::Visibility(VisibilityMode::Hidden));
        temp.save(&doc);
        let loaded = project
            .load_scene(temp.root.join("scenes/test.forge.ron"))
            .expect("scene must load");

        let mut app = watcher_app(Some(scene_document(project.clone(), loaded)));
        let entity = {
            let world = app.world_mut();
            world
                .spawn((
                    Name::new("Root"),
                    Transform::default(),
                    Visibility::Inherited,
                ))
                .id()
        };
        app.world_mut()
            .resource_mut::<SceneDocument>()
            .entities
            .insert(root, entity);

        // First poll only records the baseline.
        tick_after(&mut app, 0.6);
        assert!(app.world().resource::<SceneWatcher>().last_mtime.is_some());
        assert_eq!(
            app.world().get::<Name>(entity).unwrap().as_str(),
            "Root",
            "baseline poll must not reload"
        );

        let transform = core_transform([2.0, 3.5, -4.0], [10.0, 20.0, -30.0], [2.0, 1.0, 0.5]);
        let mut changed = doc.clone();
        let node = changed.entity_mut(root).unwrap();
        node.name = "Root Renamed".into();
        node.transform = transform;
        changed.set_component(root, ComponentData::Visibility(VisibilityMode::Visible));
        temp.save(&changed);

        force_change(&mut app);
        tick_after(&mut app, 0.6);

        let live = *app.world().get::<Transform>(entity).unwrap();
        assert!(live
            .translation
            .abs_diff_eq(Vec3::new(2.0, 3.5, -4.0), 1e-5));
        let expected_rotation = Quat::from_euler(
            EulerRot::XYZ,
            10.0f32.to_radians(),
            20.0f32.to_radians(),
            (-30.0f32).to_radians(),
        );
        assert!(
            live.rotation.abs_diff_eq(expected_rotation, 1e-5),
            "expected Euler degrees converted back to a quaternion, got {:?}",
            live.rotation
        );
        assert!(live.scale.abs_diff_eq(Vec3::new(2.0, 1.0, 0.5), 1e-5));
        assert_eq!(
            app.world().get::<Name>(entity).unwrap().as_str(),
            "Root Renamed"
        );
        assert_eq!(
            app.world().get::<Visibility>(entity),
            Some(&Visibility::Visible)
        );

        let document = app.world().resource::<SceneDocument>();
        let node = document.doc.entity(root).unwrap();
        assert_eq!(node.name, "Root Renamed");
        assert_eq!(node.transform, transform);
        assert_eq!(node.visibility(), VisibilityMode::Visible);
        assert_eq!(
            app.world().resource::<SceneWatcher>().last_mtime,
            std::fs::metadata(temp.root.join("scenes/test.forge.ron"))
                .unwrap()
                .modified()
                .ok()
        );
    }

    #[test]
    fn entity_id_mismatch_applies_common_ids_and_never_spawns_or_despawns() {
        let temp = TempProject::new("mismatch");
        let project = temp.open();

        let mut doc = SceneDoc::new("Watcher Mismatch");
        let camera_id = doc.add_entity("Camera", None);
        doc.add_component(camera_id, ComponentData::Camera3d);
        let box_id = doc.add_entity("Box", None);
        temp.save(&doc);
        let loaded = project
            .load_scene(temp.root.join("scenes/test.forge.ron"))
            .expect("scene must load");
        assert!(same_entity_ids(&loaded, &doc));

        let mut app = watcher_app(Some(scene_document(project.clone(), loaded)));
        let (camera_entity, box_entity) = {
            let world = app.world_mut();
            let camera = world
                .spawn((
                    Name::new("Camera"),
                    Transform::default(),
                    Camera3d::default(),
                ))
                .id();
            let entity = world.spawn((Name::new("Box"), Transform::default())).id();
            (camera, entity)
        };
        {
            let mut document = app.world_mut().resource_mut::<SceneDocument>();
            document.entities.insert(camera_id, camera_entity);
            document.entities.insert(box_id, box_entity);
        }

        tick_after(&mut app, 0.6);

        // Add a new ID and remove an existing one on disk, and move the common
        // camera entity. Structural changes must be ignored.
        let mut changed = doc.clone();
        changed.remove_entity(box_id);
        let added = changed.add_entity("Added On Disk", None);
        changed.entity_mut(camera_id).unwrap().transform =
            core_transform([7.0, 8.0, 9.0], [0.0, 0.0, 0.0], [1.0, 1.0, 1.0]);
        temp.save(&changed);
        assert!(!same_entity_ids(&doc, &changed));

        force_change(&mut app);
        tick_after(&mut app, 0.6);

        {
            let world = app.world_mut();
            assert_eq!(
                world
                    .query_filtered::<Entity, With<Camera3d>>()
                    .iter(world)
                    .count(),
                1,
                "reload must never spawn a second Camera3d"
            );
            assert_eq!(
                world
                    .query_filtered::<Entity, With<Name>>()
                    .iter(world)
                    .count(),
                2,
                "an entity added on disk must not be spawned in M2"
            );
        }

        let world = app.world();
        assert_eq!(
            world.get::<Transform>(camera_entity).unwrap().translation,
            Vec3::new(7.0, 8.0, 9.0),
            "common IDs must still receive their transforms"
        );
        assert!(
            world.get::<Name>(box_entity).is_some(),
            "an entity removed on disk must not be despawned"
        );
        assert!(
            world.get::<Camera3d>(camera_entity).is_some(),
            "the camera must stay alive"
        );

        let document = world.resource::<SceneDocument>();
        assert_eq!(
            document.doc.entities.len(),
            2,
            "the document keeps its live ID set"
        );
        assert!(document.doc.entity(camera_id).is_some());
        assert!(document.doc.entity(box_id).is_some());
        assert!(
            document.doc.entity(added).is_none(),
            "new document IDs are not adopted in M2"
        );
        assert_eq!(
            document
                .doc
                .entity(camera_id)
                .unwrap()
                .transform
                .translation,
            CoreVec3::new(7.0, 8.0, 9.0)
        );
    }

    #[test]
    fn unchanged_mtime_does_not_reload() {
        let temp = TempProject::new("unchanged");
        let project = temp.open();

        let mut doc = SceneDoc::new("Watcher Unchanged");
        let id = doc.add_entity("Stable", None);
        temp.save(&doc);
        let loaded = project
            .load_scene(temp.root.join("scenes/test.forge.ron"))
            .expect("scene must load");

        let mut app = watcher_app(Some(scene_document(project, loaded)));
        let entity = app
            .world_mut()
            .spawn((Name::new("Stable"), Transform::default()))
            .id();
        app.world_mut()
            .resource_mut::<SceneDocument>()
            .entities
            .insert(id, entity);

        tick_after(&mut app, 0.6);
        // Move the live entity; an unchanged file must leave it alone.
        app.world_mut()
            .get_mut::<Transform>(entity)
            .unwrap()
            .translation = Vec3::new(9.0, 9.0, 9.0);
        tick_after(&mut app, 0.6);

        assert_eq!(
            app.world().get::<Transform>(entity).unwrap().translation,
            Vec3::new(9.0, 9.0, 9.0),
            "an unchanged mtime must not reload the scene"
        );
    }

    #[test]
    fn watcher_without_a_document_is_a_no_op() {
        let mut app = watcher_app(None);
        tick_after(&mut app, 0.6);
        tick_after(&mut app, 0.6);

        let watcher = app.world().resource::<SceneWatcher>();
        assert!(watcher.last_mtime.is_none());
    }
}
