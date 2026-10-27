//! Play/pause/stop and the scene validation summary (T21, M2 Live).
//!
//! Play mode is a snapshot/restore demo, not a full game play mode:
//!
//! - entering play or pause from editing snapshots every tracked
//!   [`Transform`] once;
//! - while playing, tracked mesh entities rotate around their local Y axis;
//! - pause freezes the scene;
//! - stop restores every snapshotted transform exactly and clears the snapshot,
//!   so no live edit is lost.
//!
//! The overlay lives in the top-right corner of the 3D viewport, clear of the
//! inspector. Offsets come from [`EditorLayout`], so it also stays inside the
//! viewport when the window is resized.
//!
//! Shortcuts: `P` toggles play/pause, `Shift+P` or `Escape` stops and restores.

use bevy::{
    prelude::*,
    text::FontSize,
    ui_widgets::{Activate, Button as UiButton},
};
use bevy_forge_core::{validate_scene, Severity};

use crate::{
    gizmo::EditorCamera,
    plugin::EditorState,
    scene::SceneDocument,
    ui::{EditorLayout, UiTheme},
};

/// Radians per second applied to tracked meshes while playing.
const PLAY_SPIN_SPEED: f32 = 1.0;

/// Margin between the overlay and the viewport edges, in logical pixels.
const OVERLAY_MARGIN: f32 = 10.0;

/// Width of the overlay panel, in logical pixels.
const OVERLAY_WIDTH: f32 = 230.0;

/// The current play mode.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlayMode {
    /// Normal editing: nothing animates.
    #[default]
    Editing,
    /// The scene animates.
    Playing,
    /// The scene is frozen at its current pose.
    Paused,
}

impl PlayMode {
    /// Short label used by the overlay.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Editing => "Editing",
            Self::Playing => "Playing",
            Self::Paused => "Paused",
        }
    }
}

/// Play mode plus the pre-play transform snapshot.
///
/// The snapshot is taken once, when entering play or pause from
/// [`PlayMode::Editing`], and is kept across play/pause switches. It is only
/// cleared by stop (after restoring it).
#[derive(Resource, Debug, Default)]
pub struct PlayState {
    /// Current mode.
    pub mode: PlayMode,
    /// Pre-play transform snapshot, entity to transform.
    pub snapshot: Vec<(Entity, Transform)>,
}

/// Counts from the last [`validate_scene`] run for the loaded document.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ValidationSummary {
    /// Number of error-severity issues.
    pub errors: usize,
    /// Number of warning-severity issues.
    pub warnings: usize,
    /// Number of info-severity issues.
    pub infos: usize,
}

/// Root of the play overlay panel.
#[derive(Component)]
pub struct PlayOverlay;

/// Text node displaying the current [`PlayMode`].
#[derive(Component)]
pub struct PlayModeText;

/// Text node displaying the [`ValidationSummary`] counts.
#[derive(Component)]
pub struct ValidationText;

/// Overlay button that starts or resumes play.
#[derive(Component)]
pub struct PlayButton;

/// Overlay button that pauses the scene.
#[derive(Component)]
pub struct PauseButton;

/// Overlay button that stops and restores the scene.
#[derive(Component)]
pub struct StopButton;

/// Installs play/pause/stop controls, the scene animation and validation.
pub struct PlayPlugin;

impl Plugin for PlayPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PlayState>()
            .init_resource::<ValidationSummary>()
            // `EditorUiPlugin` installs these too. Initializing them here keeps
            // the plugin self-contained for standalone apps and unit tests.
            .init_resource::<UiTheme>()
            .init_resource::<EditorLayout>()
            .add_systems(Startup, build_play_overlay)
            .add_systems(
                Update,
                (
                    play_shortcuts,
                    animate_playing_scene,
                    validate_scene_document,
                    update_play_overlay,
                    sync_play_overlay_visibility,
                )
                    .chain(),
            );
    }
}

// ---------------------------------------------------------------------------
// Transitions
// ---------------------------------------------------------------------------

/// Handles `P` (toggle play/pause) and `Shift+P` / `Escape` (stop).
fn play_shortcuts(
    keys: Res<ButtonInput<KeyCode>>,
    document: Option<Res<SceneDocument>>,
    mut play: ResMut<PlayState>,
    mut transforms: Query<&mut Transform>,
) {
    let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);

    if keys.just_pressed(KeyCode::Escape) || (shift && keys.just_pressed(KeyCode::KeyP)) {
        stop_play(&mut play, &mut transforms);
        return;
    }

    if !keys.just_pressed(KeyCode::KeyP) {
        return;
    }

    match play.mode {
        PlayMode::Playing => pause_play(&mut play, document.as_deref(), &mut transforms),
        PlayMode::Editing | PlayMode::Paused => {
            start_or_resume_play(&mut play, document.as_deref(), &mut transforms);
        }
    }
}

/// Play button: enters play from editing (snapshotting) or resumes from pause.
fn on_play_activate(
    _activate: On<Activate>,
    document: Option<Res<SceneDocument>>,
    mut play: ResMut<PlayState>,
    mut transforms: Query<&mut Transform>,
) {
    start_or_resume_play(&mut play, document.as_deref(), &mut transforms);
}

/// Pause button: freezes the scene, snapshotting first when editing.
fn on_pause_activate(
    _activate: On<Activate>,
    document: Option<Res<SceneDocument>>,
    mut play: ResMut<PlayState>,
    mut transforms: Query<&mut Transform>,
) {
    pause_play(&mut play, document.as_deref(), &mut transforms);
}

/// Stop button: restores the snapshot and returns to editing.
fn on_stop_activate(
    _activate: On<Activate>,
    mut play: ResMut<PlayState>,
    mut transforms: Query<&mut Transform>,
) {
    stop_play(&mut play, &mut transforms);
}

/// Enters [`PlayMode::Playing`] from editing or paused.
///
/// Entering from editing snapshots every alive tracked transform. Switching
/// from paused to playing keeps the existing snapshot; pressing play while
/// already playing is a no-op.
fn start_or_resume_play(
    play: &mut PlayState,
    document: Option<&SceneDocument>,
    transforms: &mut Query<&mut Transform>,
) {
    let Some(document) = document else {
        return;
    };
    match play.mode {
        PlayMode::Playing => {}
        PlayMode::Paused => {
            play.mode = PlayMode::Playing;
            info!("play: resumed");
        }
        PlayMode::Editing => {
            play.snapshot = snapshot_transforms(document, transforms);
            play.mode = PlayMode::Playing;
            info!(
                "play: playing ({} transforms snapshotted)",
                play.snapshot.len()
            );
        }
    }
}

/// Enters [`PlayMode::Paused`], snapshotting first when coming from editing.
///
/// Switching from playing to paused keeps the existing snapshot.
fn pause_play(
    play: &mut PlayState,
    document: Option<&SceneDocument>,
    transforms: &mut Query<&mut Transform>,
) {
    let Some(document) = document else {
        return;
    };
    match play.mode {
        PlayMode::Paused => {}
        PlayMode::Editing => {
            play.snapshot = snapshot_transforms(document, transforms);
            play.mode = PlayMode::Paused;
            info!(
                "play: paused ({} transforms snapshotted)",
                play.snapshot.len()
            );
        }
        PlayMode::Playing => {
            play.mode = PlayMode::Paused;
            info!("play: paused");
        }
    }
}

/// Restores every snapshotted transform, clears the snapshot and goes back to
/// editing.
///
/// Entities that were despawned while playing are skipped. When the scene is
/// already in editing mode with no snapshot, this is a no-op.
fn stop_play(play: &mut PlayState, transforms: &mut Query<&mut Transform>) {
    if play.mode == PlayMode::Editing && play.snapshot.is_empty() {
        return;
    }

    let mut restored = 0;
    for (entity, transform) in std::mem::take(&mut play.snapshot) {
        if let Ok(mut current) = transforms.get_mut(entity) {
            *current = transform;
            restored += 1;
        }
    }
    play.mode = PlayMode::Editing;
    info!("play: stopped (restored {restored} transforms)");
}

/// Copies every alive tracked transform, sorted by entity for determinism.
fn snapshot_transforms(
    document: &SceneDocument,
    transforms: &Query<&mut Transform>,
) -> Vec<(Entity, Transform)> {
    let mut snapshot: Vec<(Entity, Transform)> = document
        .entities
        .values()
        .filter_map(|entity| {
            transforms
                .get(*entity)
                .ok()
                .map(|transform| (*entity, *transform))
        })
        .collect();
    snapshot.sort_by_key(|(entity, _)| *entity);
    snapshot
}

// ---------------------------------------------------------------------------
// Animation
// ---------------------------------------------------------------------------

/// Rotates tracked mesh entities around their local Y axis while playing.
///
/// The ground plane, cameras (scene or editor) and lights are skipped. Entities
/// that are not mapped from [`SceneDocument::entities`] are skipped too, so
/// editor-owned meshes can never be animated. Editing and pause animate
/// nothing.
fn animate_playing_scene(
    time: Res<Time>,
    play: Res<PlayState>,
    document: Option<Res<SceneDocument>>,
    mut meshes: Query<
        (Entity, &Name, &mut Transform),
        (
            With<Mesh3d>,
            Without<Camera3d>,
            Without<EditorCamera>,
            Without<PointLight>,
            Without<DirectionalLight>,
        ),
    >,
) {
    if play.mode != PlayMode::Playing {
        return;
    }
    let Some(document) = document else {
        return;
    };

    let delta = time.delta_secs() * PLAY_SPIN_SPEED;
    if delta == 0.0 {
        return;
    }

    for (entity, name, mut transform) in &mut meshes {
        if name.as_str() == "Ground" {
            continue;
        }
        if !document.entities.values().any(|tracked| *tracked == entity) {
            continue;
        }
        transform.rotate_y(delta);
    }
}

// ---------------------------------------------------------------------------
// Validation
// ---------------------------------------------------------------------------

/// Runs [`validate_scene`] once whenever the document appears or changes.
fn validate_scene_document(
    document: Option<Res<SceneDocument>>,
    mut summary: ResMut<ValidationSummary>,
) {
    let Some(document) = document else {
        return;
    };
    if !document.is_changed() {
        return;
    }

    let report = validate_scene(&document.doc, None);
    *summary = ValidationSummary {
        errors: report.errors(),
        warnings: report.warnings(),
        infos: report.count(Severity::Info),
    };
    info!(
        "play: validation {} errors/{} warnings",
        summary.errors, summary.warnings
    );
}

// ---------------------------------------------------------------------------
// Overlay
// ---------------------------------------------------------------------------

/// Builds the top-right viewport overlay.
///
/// The panel is a sibling of the editor shell root: it is positioned inside
/// [`EditorLayout::viewport_rect`] instead of overlapping the inspector, and it
/// hides itself when [`EditorState`] is disabled.
fn build_play_overlay(mut commands: Commands, theme: Res<UiTheme>, layout: Res<EditorLayout>) {
    let panel = (
        PlayOverlay,
        Node {
            position_type: PositionType::Absolute,
            top: px(layout.top + OVERLAY_MARGIN),
            right: px(layout.right + OVERLAY_MARGIN),
            width: px(OVERLAY_WIDTH),
            flex_direction: FlexDirection::Column,
            padding: UiRect::all(px(8)),
            row_gap: px(6),
            border: UiRect::all(px(1)),
            ..default()
        },
        BackgroundColor(theme.panel_bg),
        BorderColor::all(theme.border),
    );

    commands.spawn(panel).with_children(|overlay| {
        overlay
            .spawn(Node {
                flex_direction: FlexDirection::Row,
                align_items: AlignItems::Center,
                column_gap: px(6),
                ..default()
            })
            .with_children(|row| {
                row.spawn(label("Play", 13.0, theme.text));
                row.spawn((PlayModeText, label("Mode: Editing", 12.0, theme.accent)));
            });

        overlay
            .spawn(Node {
                flex_direction: FlexDirection::Row,
                column_gap: px(4),
                ..default()
            })
            .with_children(|row| {
                row.spawn((PlayButton, UiButton, button_node(&theme)))
                    .observe(on_play_activate)
                    .with_children(|button| {
                        button.spawn(label("Play", 12.0, theme.text));
                    });

                row.spawn((PauseButton, UiButton, button_node(&theme)))
                    .observe(on_pause_activate)
                    .with_children(|button| {
                        button.spawn(label("Pause", 12.0, theme.text));
                    });

                row.spawn((StopButton, UiButton, button_node(&theme)))
                    .observe(on_stop_activate)
                    .with_children(|button| {
                        button.spawn(label("Stop", 12.0, theme.danger));
                    });
            });

        overlay.spawn((
            ValidationText,
            label("Errors: 0  Warnings: 0  Infos: 0", 11.0, theme.text_muted),
        ));
        overlay.spawn(label("P play/pause · Shift+P stop", 10.0, theme.text_muted));
    });
}

/// Node bundle shared by the three overlay buttons.
fn button_node(theme: &UiTheme) -> impl Bundle {
    (
        Node {
            height: px(24),
            flex_grow: 1.0,
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            border: UiRect::all(px(1)),
            ..default()
        },
        BackgroundColor(theme.panel_bg_alt),
        BorderColor::all(theme.border),
    )
}

/// Builds a UI label with the split `Text` / `TextFont` / `TextColor` API.
fn label(value: impl Into<String>, size: f32, color: Color) -> impl Bundle {
    (
        Text::new(value.into()),
        TextFont {
            font: FontSource::default(),
            font_size: FontSize::Px(size),
            ..default()
        },
        TextColor(color),
    )
}

/// Updates the mode and validation labels when either resource changes.
fn update_play_overlay(
    play: Res<PlayState>,
    summary: Res<ValidationSummary>,
    theme: Res<UiTheme>,
    mut mode_texts: Query<
        (&mut Text, &mut TextColor),
        (With<PlayModeText>, Without<ValidationText>),
    >,
    mut validation_texts: Query<&mut Text, (With<ValidationText>, Without<PlayModeText>)>,
) {
    if !play.is_changed() && !summary.is_changed() {
        return;
    }

    let mode = format!("Mode: {}", play.mode.label());
    let mode_color = match play.mode {
        PlayMode::Editing => theme.accent,
        PlayMode::Playing => Color::srgb(0.45, 0.85, 0.55),
        PlayMode::Paused => Color::srgb(0.96, 0.75, 0.35),
    };
    for (mut text, mut color) in &mut mode_texts {
        if text.0 != mode {
            text.0 = mode.clone();
        }
        if color.0 != mode_color {
            color.0 = mode_color;
        }
    }

    let validation = format!(
        "Errors: {}  Warnings: {}  Infos: {}",
        summary.errors, summary.warnings, summary.infos
    );
    for mut text in &mut validation_texts {
        if text.0 != validation {
            text.0 = validation.clone();
        }
    }
}

/// Hides the overlay while the editor is disabled (`F1`).
fn sync_play_overlay_visibility(
    editor: Option<Res<EditorState>>,
    mut overlays: Query<&mut Node, With<PlayOverlay>>,
) {
    let enabled = editor.as_deref().map_or(true, |state| state.enabled);
    let display = if enabled {
        Display::Flex
    } else {
        Display::None
    };
    for mut node in &mut overlays {
        if node.display != display {
            node.display = display;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{collections::HashMap, path::PathBuf, time::Duration};

    use bevy_forge_core::{ComponentData, EntityId, Mesh3dData, Project, SceneDoc};

    use super::*;

    fn play_app() -> App {
        let mut app = App::new();
        app.init_resource::<ButtonInput<KeyCode>>()
            .init_resource::<Time>()
            .add_plugins(PlayPlugin);
        app
    }

    /// Runs one frame and clears `just_pressed`, matching `InputPlugin`'s
    /// per-frame reset that a headless test app does not install.
    fn tick(app: &mut App) {
        app.update();
        app.world_mut()
            .resource_mut::<ButtonInput<KeyCode>>()
            .clear();
    }

    fn scene_document(doc: SceneDoc, entities: HashMap<EntityId, Entity>) -> SceneDocument {
        SceneDocument {
            doc,
            project: Project {
                root: PathBuf::from("/tmp/forge-t21"),
                name: "forge-t21-test".into(),
                assets_dir: PathBuf::from("/tmp/forge-t21/assets"),
                bevy_version: Some("0.20".into()),
            },
            scene_path: PathBuf::from("scenes/test.forge.ron"),
            save_path: PathBuf::from("scenes/out.forge.ron"),
            entities,
            loaded: true,
        }
    }

    /// Presses keys for the next update, clearing stale `just_pressed` flags.
    fn press(app: &mut App, keys: impl IntoIterator<Item = KeyCode>) {
        let mut input = app.world_mut().resource_mut::<ButtonInput<KeyCode>>();
        input.reset_all();
        for key in keys {
            input.press(key);
        }
    }

    /// Triggers an overlay button's `Activate` event like a pointer click does.
    fn activate<C: Component>(app: &mut App) {
        let button = {
            let mut query = app.world_mut().query_filtered::<Entity, With<C>>();
            query
                .single(app.world())
                .expect("the overlay must contain this button")
        };
        app.world_mut()
            .entity_mut(button)
            .trigger(|entity| Activate { entity });
    }

    fn spawn_tracked<const N: usize>(
        app: &mut App,
        doc: &mut SceneDoc,
        transforms: [Transform; N],
    ) -> (HashMap<EntityId, Entity>, Vec<(Entity, Transform)>) {
        let mut entities = HashMap::new();
        let mut originals = Vec::new();
        for (index, transform) in transforms.into_iter().enumerate() {
            let id = doc.add_entity(format!("Entity {index}"), None);
            let entity = app.world_mut().spawn(transform).id();
            entities.insert(id, entity);
            originals.push((entity, transform));
        }
        (entities, originals)
    }

    #[test]
    fn snapshot_and_restore_are_exact() {
        let mut app = play_app();
        let mut doc = SceneDoc::new("Snapshot");
        let (entities, originals) = spawn_tracked(
            &mut app,
            &mut doc,
            [
                Transform::from_xyz(1.5, -2.0, 3.25),
                Transform::from_xyz(-4.0, 0.5, 2.0)
                    .with_rotation(Quat::from_rotation_y(0.75))
                    .with_scale(Vec3::new(2.0, 0.5, 1.25)),
            ],
        );
        app.insert_resource(scene_document(doc, entities));
        tick(&mut app);

        press(&mut app, [KeyCode::KeyP]);
        tick(&mut app);

        let play = app.world().resource::<PlayState>();
        assert_eq!(play.mode, PlayMode::Playing);
        assert_eq!(play.snapshot.len(), originals.len());

        // Move the live transforms far away from the snapshot while playing.
        for (entity, _) in &originals {
            let mut transform = app.world_mut().get_mut::<Transform>(*entity).unwrap();
            transform.translation += Vec3::new(11.0, 22.0, 33.0);
            transform.rotation = Quat::from_rotation_z(1.25);
            transform.scale *= 3.0;
        }

        press(&mut app, [KeyCode::ShiftLeft, KeyCode::KeyP]);
        tick(&mut app);

        let play = app.world().resource::<PlayState>();
        assert_eq!(play.mode, PlayMode::Editing);
        assert!(play.snapshot.is_empty(), "stop must clear the snapshot");
        for (entity, original) in &originals {
            assert_eq!(
                app.world().get::<Transform>(*entity),
                Some(original),
                "stop must restore the exact pre-play transform"
            );
        }
    }

    #[test]
    fn transition_editing_playing_paused_playing_stop_keeps_one_snapshot() {
        let mut app = play_app();
        let mut doc = SceneDoc::new("Transitions");
        let (entities, originals) =
            spawn_tracked(&mut app, &mut doc, [Transform::from_xyz(1.0, 2.0, 3.0)]);
        app.insert_resource(scene_document(doc, entities));
        tick(&mut app);

        assert_eq!(app.world().resource::<PlayState>().mode, PlayMode::Editing);

        // Editing -> Playing snapshots exactly once.
        press(&mut app, [KeyCode::KeyP]);
        tick(&mut app);
        let snapshot = app.world().resource::<PlayState>().snapshot.clone();
        assert_eq!(app.world().resource::<PlayState>().mode, PlayMode::Playing);
        assert_eq!(snapshot.len(), 1);

        // Playing -> Paused keeps the snapshot.
        press(&mut app, [KeyCode::KeyP]);
        tick(&mut app);
        assert_eq!(app.world().resource::<PlayState>().mode, PlayMode::Paused);
        assert_eq!(app.world().resource::<PlayState>().snapshot, snapshot);

        // Paused -> Playing keeps the same snapshot (does not re-snapshot).
        press(&mut app, [KeyCode::KeyP]);
        tick(&mut app);
        assert_eq!(app.world().resource::<PlayState>().mode, PlayMode::Playing);
        assert_eq!(app.world().resource::<PlayState>().snapshot, snapshot);

        // Playing -> Editing by Escape restores and clears.
        press(&mut app, [KeyCode::Escape]);
        tick(&mut app);
        let play = app.world().resource::<PlayState>();
        assert_eq!(play.mode, PlayMode::Editing);
        assert!(play.snapshot.is_empty());
        assert_eq!(
            app.world().get::<Transform>(originals[0].0),
            Some(&originals[0].1)
        );
    }

    #[test]
    fn overlay_buttons_drive_the_same_transitions() {
        let mut app = play_app();
        let mut doc = SceneDoc::new("Buttons");
        let (entities, originals) =
            spawn_tracked(&mut app, &mut doc, [Transform::from_xyz(2.0, 0.0, -1.0)]);
        app.insert_resource(scene_document(doc, entities));
        tick(&mut app);

        activate::<PlayButton>(&mut app);
        assert_eq!(app.world().resource::<PlayState>().mode, PlayMode::Playing);
        assert_eq!(app.world().resource::<PlayState>().snapshot.len(), 1);

        activate::<PauseButton>(&mut app);
        assert_eq!(app.world().resource::<PlayState>().mode, PlayMode::Paused);

        activate::<PlayButton>(&mut app);
        assert_eq!(app.world().resource::<PlayState>().mode, PlayMode::Playing);

        activate::<StopButton>(&mut app);
        let play = app.world().resource::<PlayState>();
        assert_eq!(play.mode, PlayMode::Editing);
        assert!(play.snapshot.is_empty());
        assert_eq!(
            app.world().get::<Transform>(originals[0].0),
            Some(&originals[0].1)
        );

        // Pause from editing snapshots and enters pause, per contract.
        activate::<PauseButton>(&mut app);
        assert_eq!(app.world().resource::<PlayState>().mode, PlayMode::Paused);
        assert_eq!(app.world().resource::<PlayState>().snapshot.len(), 1);
        activate::<StopButton>(&mut app);
        assert_eq!(app.world().resource::<PlayState>().mode, PlayMode::Editing);
    }

    #[test]
    fn play_without_a_document_is_a_no_op() {
        let mut app = play_app();
        tick(&mut app);

        press(&mut app, [KeyCode::KeyP]);
        tick(&mut app);

        let play = app.world().resource::<PlayState>();
        assert_eq!(play.mode, PlayMode::Editing);
        assert!(play.snapshot.is_empty());

        press(&mut app, [KeyCode::ShiftLeft, KeyCode::KeyP]);
        tick(&mut app);
        assert_eq!(app.world().resource::<PlayState>().mode, PlayMode::Editing);
    }

    #[test]
    fn validation_summary_counts_errors_warnings_and_infos() {
        let mut app = play_app();
        let mut doc = SceneDoc::new("Validation");
        let twin_a = doc.add_entity("Twin", None);
        let twin_b = doc.add_entity("Twin", None);
        let flat = doc.add_entity("Flat", None);
        let broken = doc.add_entity("Broken", None);
        doc.entity_mut(flat).unwrap().transform.scale = bevy_forge_core::Vec3::new(1.0, 0.0, 1.0);
        doc.entity_mut(broken).unwrap().transform.translation.x = f32::NAN;

        let mut entities = HashMap::new();
        for id in [twin_a, twin_b, flat, broken] {
            entities.insert(id, app.world_mut().spawn(Transform::default()).id());
        }
        app.insert_resource(scene_document(doc, entities));
        tick(&mut app);

        // 2 duplicate-name warnings + 1 zero-scale warning, 1 non-finite error,
        // 1 info per component-less entity + 1 "scene has no camera" info.
        let summary = *app.world().resource::<ValidationSummary>();
        assert_eq!(summary.errors, 1);
        assert_eq!(summary.warnings, 3);
        assert_eq!(summary.infos, 5);
    }

    #[test]
    fn validation_runs_again_when_the_document_changes() {
        let mut app = play_app();
        let mut doc = SceneDoc::new("Revalidate");
        let id = doc.add_entity("Only", None);
        let mut entities = HashMap::new();
        entities.insert(id, app.world_mut().spawn(Transform::default()).id());
        app.insert_resource(scene_document(doc, entities));
        tick(&mut app);
        assert_eq!(app.world().resource::<ValidationSummary>().warnings, 0);

        // Mutating the document marks the resource changed and revalidates.
        {
            let entity = app.world_mut().spawn(Transform::default()).id();
            let mut document = app.world_mut().resource_mut::<SceneDocument>();
            let duplicate = document.doc.add_entity("Only", None);
            document.entities.insert(duplicate, entity);
        }
        tick(&mut app);
        assert_eq!(app.world().resource::<ValidationSummary>().warnings, 2);
    }

    #[test]
    fn playing_rotates_tracked_meshes_and_skips_ground_camera_and_lights() {
        let mut app = play_app();
        let mut doc = SceneDoc::new("Animate");
        let mut entities = HashMap::new();

        let spawn_mesh =
            |app: &mut App, doc: &mut SceneDoc, name: &'static str| -> (EntityId, Entity) {
                let id = doc.add_entity(name, None);
                doc.add_component(id, ComponentData::Mesh3d(Mesh3dData::default()));
                (
                    id,
                    app.world_mut()
                        .spawn((Name::new(name), Mesh3d::default(), Transform::default()))
                        .id(),
                )
            };

        let (spinner_id, spinner) = spawn_mesh(&mut app, &mut doc, "Spinner");
        entities.insert(spinner_id, spinner);
        let (ground_id, ground) = spawn_mesh(&mut app, &mut doc, "Ground");
        entities.insert(ground_id, ground);

        let camera_id = doc.add_entity("Camera", None);
        doc.add_component(camera_id, ComponentData::Mesh3d(Mesh3dData::default()));
        let camera = app
            .world_mut()
            .spawn((
                Name::new("Camera"),
                Camera3d::default(),
                Transform::default(),
            ))
            .id();
        entities.insert(camera_id, camera);

        let sun_id = doc.add_entity("Sun", None);
        let sun = app
            .world_mut()
            .spawn((
                Name::new("Sun"),
                DirectionalLight::default(),
                Mesh3d::default(),
                Transform::default(),
            ))
            .id();
        entities.insert(sun_id, sun);

        // A mesh outside the document must never be animated.
        let untracked = app
            .world_mut()
            .spawn((
                Name::new("Untracked"),
                Mesh3d::default(),
                Transform::default(),
            ))
            .id();

        app.insert_resource(scene_document(doc, entities));
        tick(&mut app);

        activate::<PlayButton>(&mut app);
        app.world_mut()
            .resource_mut::<Time>()
            .advance_by(Duration::from_secs_f32(1.0));
        tick(&mut app);

        let spinner_rotation = app.world().get::<Transform>(spinner).unwrap().rotation;
        assert_ne!(
            spinner_rotation,
            Quat::IDENTITY,
            "tracked mesh must rotate while playing"
        );
        assert_eq!(
            app.world().get::<Transform>(ground).unwrap().rotation,
            Quat::IDENTITY,
            "Ground must be skipped"
        );
        assert_eq!(
            app.world().get::<Transform>(camera).unwrap().rotation,
            Quat::IDENTITY,
            "cameras must be skipped"
        );
        assert_eq!(
            app.world().get::<Transform>(sun).unwrap().rotation,
            Quat::IDENTITY,
            "lights must be skipped"
        );
        assert_eq!(
            app.world().get::<Transform>(untracked).unwrap().rotation,
            Quat::IDENTITY,
            "entities outside the document must be skipped"
        );

        // Pause freezes the scene, even with a large time delta.
        press(&mut app, [KeyCode::KeyP]);
        tick(&mut app);
        app.world_mut()
            .resource_mut::<Time>()
            .advance_by(Duration::from_secs_f32(1.0));
        tick(&mut app);
        assert_eq!(
            app.world().get::<Transform>(spinner).unwrap().rotation,
            spinner_rotation,
            "paused scenes must not animate"
        );

        // Stop restores the pre-play rotation exactly.
        press(&mut app, [KeyCode::ShiftLeft, KeyCode::KeyP]);
        tick(&mut app);
        assert_eq!(
            app.world().get::<Transform>(spinner).unwrap().rotation,
            Quat::IDENTITY
        );
    }

    #[test]
    fn overlay_sits_in_the_viewport_top_right_and_shows_state_and_counts() {
        let mut app = play_app();
        tick(&mut app);

        let mut overlays = app
            .world_mut()
            .query_filtered::<Entity, With<PlayOverlay>>();
        assert_eq!(overlays.iter(app.world()).count(), 1);
        drop(overlays);

        for count in [
            app.world_mut()
                .query_filtered::<Entity, With<PlayButton>>()
                .iter(app.world())
                .count(),
            app.world_mut()
                .query_filtered::<Entity, With<PauseButton>>()
                .iter(app.world())
                .count(),
            app.world_mut()
                .query_filtered::<Entity, With<StopButton>>()
                .iter(app.world())
                .count(),
        ] {
            assert_eq!(count, 1, "overlay must contain exactly one of each button");
        }

        let layout = *app.world().resource::<EditorLayout>();
        let overlay = app
            .world_mut()
            .query_filtered::<Entity, With<PlayOverlay>>()
            .single(app.world())
            .unwrap();
        let node = app.world().get::<Node>(overlay).unwrap();
        assert_eq!(node.top, px(layout.top + OVERLAY_MARGIN));
        assert_eq!(node.right, px(layout.right + OVERLAY_MARGIN));

        let mode_text = app
            .world_mut()
            .query_filtered::<&Text, With<PlayModeText>>()
            .single(app.world())
            .unwrap();
        assert_eq!(mode_text.0, "Mode: Editing");
        let validation_text = app
            .world_mut()
            .query_filtered::<&Text, With<ValidationText>>()
            .single(app.world())
            .unwrap();
        assert_eq!(validation_text.0, "Errors: 0  Warnings: 0  Infos: 0");
    }
}
