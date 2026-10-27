//! Translate gizmo and editor camera.
//!
//! M0 scope:
//! - adopt the host app's placeholder `Camera3d` (or spawn one) and drive it with
//!   right-drag orbit, middle-drag pan and wheel zoom;
//! - draw world-aligned RGB axes on the selected entity's `GlobalTransform`;
//! - pick an axis in screen space, then drag it with a ray/plane calculation and
//!   write the result back to the selected entity's `Transform.translation`.
//!
//! M0 limit: the world-space drag delta is converted into parent-local space
//! with the parent's *inverse rotation* only. Parent scale is ignored, so a
//! scaled parent makes the gizmo travel at the wrong world-space rate. Generic
//! component editing, local-space gizmos and snapping are M1+.

use bevy::{
    input::mouse::{MouseMotion, MouseScrollUnit, MouseWheel},
    prelude::*,
    render::view::Tonemapping,
    window::PrimaryWindow,
};

use crate::{
    history::{History, TransformEdit},
    plugin::{editor_active, EditorState, Selection},
    ui::EditorLayout,
};

/// Screen-space distance (logical pixels) within which a click hits a gizmo axis.
pub const AXIS_PICK_RADIUS_PX: f32 = 12.0;

const GIZMO_LENGTH_PER_DISTANCE: f32 = 0.18;
const GIZMO_MIN_LENGTH: f32 = 0.8;
const GIZMO_MAX_LENGTH: f32 = 3.0;

const MIN_CAMERA_DISTANCE: f32 = 2.0;
const MAX_CAMERA_DISTANCE: f32 = 40.0;
const DEFAULT_CAMERA_DISTANCE: f32 = 12.5;
const MAX_CAMERA_PITCH: f32 = 85.0 * std::f32::consts::PI / 180.0;

const ORBIT_SENSITIVITY: f32 = 0.005;
const PAN_SENSITIVITY: f32 = 0.0015;
const ZOOM_STEP: f32 = 0.9;

const RAY_EPSILON: f32 = 1e-6;

/// Orbit/pan/zoom state of the one editor camera.
///
/// The camera position is derived from `focus`, `yaw`, `pitch` and `distance`
/// instead of being stored directly so the controls stay a simple orbit model.
#[derive(Component, Debug, Clone, Copy, PartialEq)]
pub struct EditorCamera {
    /// World-space point the camera orbits around and looks at.
    pub focus: Vec3,
    /// Rotation around `Vec3::Y`, radians.
    pub yaw: f32,
    /// Elevation above the focus plane, radians, clamped to ±85°.
    pub pitch: f32,
    /// Distance from `focus` to the camera, clamped to `2.0..=40.0`.
    pub distance: f32,
}

impl Default for EditorCamera {
    /// The M0 placeholder pose from the demo scene: eye `(6, 5, 10)`, looking
    /// at `(0, 0.5, 0)`.
    fn default() -> Self {
        let placeholder =
            Transform::from_xyz(6.0, 5.0, 10.0).looking_at(Vec3::new(0.0, 0.5, 0.0), Vec3::Y);
        editor_camera_from_transform(&placeholder)
    }
}

/// One of the three translate axes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GizmoAxis {
    /// World +X.
    X,
    /// World +Y.
    Y,
    /// World +Z.
    Z,
}

impl GizmoAxis {
    /// All axes in RGB order.
    pub const ALL: [Self; 3] = [Self::X, Self::Y, Self::Z];

    /// Unit world-space direction of this axis.
    pub fn direction(self) -> Vec3 {
        match self {
            Self::X => Vec3::X,
            Self::Y => Vec3::Y,
            Self::Z => Vec3::Z,
        }
    }
}

/// Active translate-gizmo drag. Reset to `Default` when no drag is running.
#[derive(Resource, Default, Debug, Clone)]
pub struct GizmoDrag {
    /// Whether a drag is currently in progress.
    pub active: bool,
    /// The entity being moved.
    pub entity: Option<Entity>,
    /// The axis being dragged.
    pub axis: Option<GizmoAxis>,
    /// `Transform.translation` of the entity when the drag began (parent-local).
    pub start_translation: Vec3,
    /// Full `Transform` of the entity when the drag began, used to record one
    /// undo entry on release. `None` outside a drag.
    pub start_transform: Option<Transform>,
    /// First ray/plane hit in world space.
    pub start_world_hit: Vec3,
    /// World-space gizmo origin when the drag began.
    pub origin: Vec3,
    /// Unit world-space direction of the dragged axis.
    pub axis_world: Vec3,
    /// Normal of the drag plane (perpendicular to the axis).
    pub plane_normal: Vec3,
}

impl GizmoDrag {
    /// Ends the current drag and clears all stored state.
    pub fn clear(&mut self) {
        *self = Self::default();
    }
}

/// Adds the editor camera controls and the translate gizmo.
pub struct GizmoPlugin;

impl Plugin for GizmoPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<GizmoDrag>()
            // `PostStartup` deliberately runs after the host app's `Startup` scene
            // so the placeholder camera exists and can be adopted.
            .add_systems(PostStartup, ensure_editor_camera)
            .add_systems(
                Update,
                (
                    editor_camera_control,
                    log_selection,
                    begin_gizmo_drag,
                    update_gizmo_drag,
                    draw_gizmo,
                )
                    .chain()
                    .run_if(editor_active),
            )
            // Always clean up, even if the editor was disabled mid-drag.
            .add_systems(Update, end_gizmo_drag);
    }
}

/// Adopts the host app's placeholder `Camera3d`, or spawns one if there is none.
///
/// Adoption never touches the existing `Transform`, so the initial framing is
/// preserved; only the orbit state is derived from it. A spawned camera uses the
/// M0 placeholder pose and `Tonemapping::AcesFitted` (no LUT assets).
fn ensure_editor_camera(
    mut commands: Commands,
    existing: Query<(), With<EditorCamera>>,
    cameras: Query<(Entity, &Transform), With<Camera3d>>,
) {
    if !existing.is_empty() {
        info!("gizmo: camera ready");
        return;
    }

    if let Some((entity, transform)) = cameras.iter().next() {
        commands
            .entity(entity)
            .insert(editor_camera_from_transform(transform));
        debug!("gizmo: adopted camera {entity}");
        info!("gizmo: camera ready");
        return;
    }

    let editor = EditorCamera::default();
    let transform = camera_transform(&editor);
    commands.spawn((
        Name::new("Editor Camera"),
        Camera3d::default(),
        Tonemapping::AcesFitted,
        transform,
        GlobalTransform::from(transform),
        editor,
    ));
    debug!("gizmo: spawned camera");
    info!("gizmo: camera ready");
}

/// Derives orbit state from a camera transform by looking along its forward ray.
///
/// The distance is estimated as the camera's distance from the world origin,
/// which keeps the placeholder framing stable while giving the orbit controls a
/// sensible pivot. Returns the default distance for a camera at the origin.
pub fn editor_camera_from_transform(transform: &Transform) -> EditorCamera {
    let position = transform.translation;
    let mut distance = position.length();
    if !distance.is_finite() || distance < 0.01 {
        distance = DEFAULT_CAMERA_DISTANCE;
    }

    let focus = position + *transform.forward() * distance;
    let offset = position - focus;
    let horizontal = Vec2::new(offset.x, offset.z).length();
    let yaw = offset.x.atan2(offset.z);
    let pitch = offset
        .y
        .atan2(horizontal)
        .clamp(-MAX_CAMERA_PITCH, MAX_CAMERA_PITCH);

    EditorCamera {
        focus,
        yaw,
        pitch,
        distance,
    }
}

/// Builds a camera transform from orbit state. `looking_at` keeps roll at zero.
pub fn camera_transform(camera: &EditorCamera) -> Transform {
    let (sin_yaw, cos_yaw) = camera.yaw.sin_cos();
    let (sin_pitch, cos_pitch) = camera.pitch.sin_cos();
    let offset = Vec3::new(cos_pitch * sin_yaw, sin_pitch, cos_pitch * cos_yaw) * camera.distance;

    Transform::from_translation(camera.focus + offset).looking_at(camera.focus, Vec3::Y)
}

/// Gizmo axis length for a camera distance: roughly screen-constant, clamped.
pub fn gizmo_length(camera_distance: f32) -> f32 {
    (camera_distance * GIZMO_LENGTH_PER_DISTANCE).clamp(GIZMO_MIN_LENGTH, GIZMO_MAX_LENGTH)
}

/// Right-drag orbit, middle-drag pan, wheel zoom while the cursor is in the viewport.
fn editor_camera_control(
    windows: Query<&Window, With<PrimaryWindow>>,
    layout: Res<EditorLayout>,
    mouse: Res<ButtonInput<MouseButton>>,
    mut motion: MessageReader<MouseMotion>,
    mut wheel: MessageReader<MouseWheel>,
    mut cameras: Query<(&mut EditorCamera, &mut Transform)>,
) {
    // Consume input every frame so a dragged-then-released button does not leave
    // stale deltas queued for the next drag.
    let motion_delta = motion
        .read()
        .fold(Vec2::ZERO, |total, event| total + event.delta);
    let wheel_delta: f32 = wheel
        .read()
        .map(|event| match event.unit {
            MouseScrollUnit::Line => event.y,
            MouseScrollUnit::Pixel => event.y / 100.0,
        })
        .sum();

    let Ok(window) = windows.single() else {
        return;
    };
    let in_viewport = window
        .cursor_position()
        .is_some_and(|cursor| layout.viewport_rect(window).contains(cursor));
    if !in_viewport {
        return;
    }

    let Ok((mut camera, mut transform)) = cameras.single_mut() else {
        return;
    };
    let mut changed = false;

    if mouse.pressed(MouseButton::Right) && motion_delta != Vec2::ZERO {
        camera.yaw -= motion_delta.x * ORBIT_SENSITIVITY;
        camera.pitch = (camera.pitch + motion_delta.y * ORBIT_SENSITIVITY)
            .clamp(-MAX_CAMERA_PITCH, MAX_CAMERA_PITCH);
        changed = true;
    } else if mouse.pressed(MouseButton::Middle) && motion_delta != Vec2::ZERO {
        let right = *transform.right();
        let up = *transform.up();
        let scale = camera.distance * PAN_SENSITIVITY;
        camera.focus += (-right * motion_delta.x + up * motion_delta.y) * scale;
        changed = true;
    }

    if wheel_delta != 0.0 {
        camera.distance = (camera.distance * ZOOM_STEP.powf(wheel_delta))
            .clamp(MIN_CAMERA_DISTANCE, MAX_CAMERA_DISTANCE);
        changed = true;
    }

    if changed {
        *transform = camera_transform(&camera);
    }
}

/// Logs `gizmo: selected {entity}` once per selection, not once per frame.
fn log_selection(selection: Res<Selection>, mut last_logged: Local<Option<Entity>>) {
    if *last_logged == selection.0 {
        return;
    }
    *last_logged = selection.0;
    if let Some(entity) = selection.0 {
        info!("gizmo: selected {entity}");
    }
}

/// Draws the world-aligned axes at the selected entity's global position.
fn draw_gizmo(
    mut gizmos: Gizmos,
    selection: Res<Selection>,
    entities: Query<&GlobalTransform>,
    cameras: Query<&EditorCamera>,
) {
    let Some(entity) = selection.0 else {
        return;
    };
    let Ok(global) = entities.get(entity) else {
        return;
    };

    let distance = cameras
        .iter()
        .next()
        .map_or(DEFAULT_CAMERA_DISTANCE, |camera| camera.distance);
    let length = gizmo_length(distance);
    gizmos.axes(Transform::from_translation(global.translation()), length);
}

/// Picks the nearest axis on left press inside the viewport and starts a drag.
fn begin_gizmo_drag(
    mouse: Res<ButtonInput<MouseButton>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    layout: Res<EditorLayout>,
    selection: Res<Selection>,
    targets: Query<(&Transform, &GlobalTransform)>,
    cameras: Query<(&Camera, &GlobalTransform, &EditorCamera)>,
    mut drag: ResMut<GizmoDrag>,
) {
    if !mouse.just_pressed(MouseButton::Left) {
        return;
    }

    let Ok(window) = windows.single() else {
        return;
    };
    let Some(cursor) = window.cursor_position() else {
        return;
    };
    if !layout.viewport_rect(window).contains(cursor) {
        return;
    }

    let Some(entity) = selection.0 else {
        return;
    };
    let Ok((target_transform, target_global)) = targets.get(entity) else {
        return;
    };
    let Ok((camera, camera_global, editor_camera)) = cameras.single() else {
        return;
    };

    let origin = target_global.translation();
    let length = gizmo_length(editor_camera.distance);
    let Ok(origin_screen) = camera.world_to_viewport(camera_global, origin) else {
        return;
    };

    let mut endpoints = [(GizmoAxis::X, Vec2::ZERO); 3];
    let mut endpoint_count = 0;
    for axis in GizmoAxis::ALL {
        let world_end = origin + axis.direction() * length;
        if let Ok(screen_end) = camera.world_to_viewport(camera_global, world_end) {
            endpoints[endpoint_count] = (axis, screen_end);
            endpoint_count += 1;
        }
    }

    let Some(axis) = pick_axis(
        cursor,
        origin_screen,
        &endpoints[..endpoint_count],
        AXIS_PICK_RADIUS_PX,
    ) else {
        return;
    };

    let axis_world = axis.direction();
    let normal = axis_plane_normal(axis_world, *camera_global.forward());
    let Ok(ray) = camera.viewport_to_world(camera_global, cursor) else {
        return;
    };
    let Some(start_world_hit) = ray_plane_hit(ray.origin, *ray.direction, origin, normal) else {
        return;
    };

    *drag = GizmoDrag {
        active: true,
        entity: Some(entity),
        axis: Some(axis),
        start_translation: target_transform.translation,
        start_transform: Some(*target_transform),
        start_world_hit,
        origin,
        axis_world,
        plane_normal: normal,
    };
}

/// Updates the dragged translation while the left button stays held.
fn update_gizmo_drag(
    mouse: Res<ButtonInput<MouseButton>>,
    windows: Query<&Window, With<PrimaryWindow>>,
    layout: Res<EditorLayout>,
    cameras: Query<(&Camera, &GlobalTransform)>,
    parents: Query<&ChildOf>,
    globals: Query<&GlobalTransform>,
    mut transforms: Query<&mut Transform>,
    mut drag: ResMut<GizmoDrag>,
) {
    if !drag.active {
        return;
    }
    if !mouse.pressed(MouseButton::Left) {
        // The release itself is handled by `end_gizmo_drag`, which records the
        // single edit for the whole drag. A press state lost without a release
        // event (for example a lost window focus) just cancels the stale drag.
        if !mouse.just_released(MouseButton::Left) {
            drag.clear();
        }
        return;
    }
    let (Some(entity), Some(_axis)) = (drag.entity, drag.axis) else {
        drag.clear();
        return;
    };

    let Ok(window) = windows.single() else {
        return;
    };
    let Some(cursor) = window.cursor_position() else {
        return;
    };
    if !layout.viewport_rect(window).contains(cursor) {
        return;
    }
    let Ok((camera, camera_global)) = cameras.single() else {
        return;
    };
    let Ok(ray) = camera.viewport_to_world(camera_global, cursor) else {
        return;
    };
    let Some(hit) = ray_plane_hit(ray.origin, *ray.direction, drag.origin, drag.plane_normal)
    else {
        return;
    };

    let parent_rotation = parent_rotation_of(entity, &parents, &globals);
    let translation = dragged_translation(
        drag.start_translation,
        drag.start_world_hit,
        hit,
        drag.axis_world,
        parent_rotation,
    );

    let Ok(mut transform) = transforms.get_mut(entity) else {
        drag.clear();
        return;
    };
    transform.translation = translation;
}

/// Builds the single history edit for a finished gizmo drag.
///
/// The translate gizmo only edits `translation`, so a press/release without
/// movement records nothing; a changed drag records one `before`/`after` edit.
fn finished_drag_edit(
    entity: Entity,
    before: Transform,
    after: Transform,
) -> Option<TransformEdit> {
    (before.translation != after.translation).then_some(TransformEdit {
        entity,
        before,
        after,
    })
}

/// Ends the drag on left release and records one transform edit if the entity
/// actually moved. Runs even when the editor is disabled (the drag is always
/// cleaned up, but history is only recorded while the editor is enabled).
fn end_gizmo_drag(
    mouse: Res<ButtonInput<MouseButton>>,
    state: Res<EditorState>,
    mut history: ResMut<History>,
    transforms: Query<&Transform>,
    mut drag: ResMut<GizmoDrag>,
) {
    if !drag.active || !mouse.just_released(MouseButton::Left) {
        return;
    }

    if state.enabled {
        if let (Some(entity), Some(before)) = (drag.entity, drag.start_transform) {
            if let Ok(after) = transforms.get(entity) {
                if let Some(edit) = finished_drag_edit(entity, before, *after) {
                    history.push(edit);
                }
            }
        }
    }

    drag.clear();
}

/// Reads the parent's global rotation for a selected entity, or identity.
fn parent_rotation_of(
    entity: Entity,
    parents: &Query<&ChildOf>,
    globals: &Query<&GlobalTransform>,
) -> Quat {
    parents
        .get(entity)
        .ok()
        .and_then(|child_of| globals.get(child_of.parent()).ok())
        .map(GlobalTransform::rotation)
        .unwrap_or(Quat::IDENTITY)
}

/// Screen-space distance from `point` to the segment `start..end`.
pub fn point_segment_distance(point: Vec2, start: Vec2, end: Vec2) -> f32 {
    let segment = end - start;
    let length_squared = segment.length_squared();
    if length_squared <= f32::EPSILON {
        return point.distance(start);
    }
    let t = ((point - start).dot(segment) / length_squared).clamp(0.0, 1.0);
    point.distance(start + segment * t)
}

/// Picks the nearest axis segment within `max_distance_px`, independent of order.
pub fn pick_axis(
    cursor: Vec2,
    origin: Vec2,
    endpoints: &[(GizmoAxis, Vec2)],
    max_distance_px: f32,
) -> Option<GizmoAxis> {
    let mut best: Option<(GizmoAxis, f32)> = None;
    for &(axis, endpoint) in endpoints {
        let distance = point_segment_distance(cursor, origin, endpoint);
        if distance > max_distance_px {
            continue;
        }
        if best.is_none_or(|(_, best_distance)| distance < best_distance) {
            best = Some((axis, distance));
        }
    }
    best.map(|(axis, _)| axis)
}

/// Returns the drag-plane normal for an axis: camera forward projected onto the
/// plane perpendicular to the axis. Falls back to any perpendicular vector when
/// the view direction and the axis are (nearly) parallel.
pub fn axis_plane_normal(axis: Vec3, camera_forward: Vec3) -> Vec3 {
    let axis = axis.normalize_or_zero();
    let projected = camera_forward - axis * camera_forward.dot(axis);
    if projected.length_squared() > RAY_EPSILON * RAY_EPSILON {
        projected.normalize()
    } else {
        axis.any_orthonormal_vector()
    }
}

/// Intersects a ray with a plane. Returns `None` for parallel rays and hits
/// behind the ray origin.
pub fn ray_plane_hit(
    ray_origin: Vec3,
    ray_direction: Vec3,
    plane_origin: Vec3,
    plane_normal: Vec3,
) -> Option<Vec3> {
    let denominator = ray_direction.dot(plane_normal);
    if denominator.abs() <= RAY_EPSILON {
        return None;
    }
    let t = (plane_origin - ray_origin).dot(plane_normal) / denominator;
    if t < 0.0 {
        return None;
    }
    Some(ray_origin + ray_direction * t)
}

/// Scalar distance a plane hit moved along `axis`.
pub fn axis_delta(start_hit: Vec3, current_hit: Vec3, axis: Vec3) -> f32 {
    (current_hit - start_hit).dot(axis.normalize_or_zero())
}

/// Converts a world-space delta into the parent's local space.
///
/// M0 limit: only the parent's inverse rotation is applied; parent scale is
/// intentionally ignored. A scaled parent therefore changes the effective
/// world-space speed of the drag.
pub fn world_delta_to_local(world_delta: Vec3, parent_rotation: Quat) -> Vec3 {
    parent_rotation.inverse() * world_delta
}

/// Computes the new parent-local translation for a drag from two plane hits.
pub fn dragged_translation(
    start_translation: Vec3,
    start_hit: Vec3,
    current_hit: Vec3,
    axis_world: Vec3,
    parent_rotation: Quat,
) -> Vec3 {
    let scalar = axis_delta(start_hit, current_hit, axis_world);
    let world_delta = axis_world * scalar;
    start_translation + world_delta_to_local(world_delta, parent_rotation)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_approx(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 1e-4,
            "expected {expected}, got {actual}"
        );
    }

    fn assert_vec3_approx(actual: Vec3, expected: Vec3) {
        assert!(
            actual.abs_diff_eq(expected, 1e-4),
            "expected {expected:?}, got {actual:?}"
        );
    }

    #[test]
    fn point_segment_distance_inside_and_outside() {
        let start = Vec2::new(0.0, 0.0);
        let end = Vec2::new(10.0, 0.0);

        // Perpendicular projection lands inside the segment.
        assert_approx(point_segment_distance(Vec2::new(5.0, 3.0), start, end), 3.0);
        // Outside the segment, nearest point is the start cap.
        assert_approx(
            point_segment_distance(Vec2::new(-4.0, 3.0), start, end),
            5.0,
        );
        // Outside the segment, nearest point is the end cap.
        assert_approx(
            point_segment_distance(Vec2::new(14.0, -3.0), start, end),
            5.0,
        );
        // Degenerate segment.
        assert_approx(
            point_segment_distance(Vec2::new(3.0, 4.0), start, start),
            5.0,
        );
    }

    #[test]
    fn nearest_axis_is_picked_within_the_screen_threshold() {
        let origin = Vec2::new(100.0, 100.0);
        let endpoints = [
            (GizmoAxis::X, Vec2::new(160.0, 100.0)),
            (GizmoAxis::Y, Vec2::new(100.0, 40.0)),
            (GizmoAxis::Z, Vec2::new(40.0, 100.0)),
        ];

        assert_eq!(
            pick_axis(Vec2::new(140.0, 104.0), origin, &endpoints, 12.0),
            Some(GizmoAxis::X)
        );
        assert_eq!(
            pick_axis(Vec2::new(100.0, 44.0), origin, &endpoints, 12.0),
            Some(GizmoAxis::Y)
        );
        // Far away from every axis segment.
        assert_eq!(
            pick_axis(Vec2::new(100.0, 130.0), origin, &endpoints, 12.0),
            None
        );
    }

    #[test]
    fn ray_plane_hit_returns_expected_point_and_rejects_parallel() {
        let hit = ray_plane_hit(Vec3::new(0.0, 5.0, 0.0), Vec3::NEG_Y, Vec3::ZERO, Vec3::Y)
            .expect("downward ray should hit the XZ plane");
        assert_vec3_approx(hit, Vec3::ZERO);

        // Parallel ray never intersects the plane.
        assert_eq!(
            ray_plane_hit(Vec3::ZERO, Vec3::X, Vec3::new(0.0, 1.0, 0.0), Vec3::Y),
            None
        );

        // A hit behind the ray origin is not a valid hit.
        assert_eq!(
            ray_plane_hit(Vec3::new(0.0, 1.0, 0.0), Vec3::Y, Vec3::ZERO, Vec3::Y),
            None
        );
    }

    #[test]
    fn axis_delta_projects_a_plane_hit_onto_the_axis() {
        let start = Vec3::new(0.0, 0.0, 0.0);
        let current = Vec3::new(2.5, 9.0, -4.0);

        assert_approx(axis_delta(start, current, Vec3::X), 2.5);
        assert_approx(axis_delta(start, current, Vec3::Y), 9.0);
        // Non-normalized axis directions are normalized before projecting.
        assert_approx(axis_delta(start, current, Vec3::Z * 2.0), -4.0);
    }

    #[test]
    fn world_delta_to_local_uses_the_inverse_parent_rotation() {
        // Parent rotated +90° around Y: a world +X delta is local +Z.
        let parent_rotation = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
        let local = world_delta_to_local(Vec3::new(2.0, 0.0, 0.0), parent_rotation);
        assert_vec3_approx(local, Vec3::new(0.0, 0.0, 2.0));
    }

    #[test]
    fn drag_helper_changes_transform_by_expected_axis_delta() {
        let start_translation = Vec3::new(1.0, 2.0, 3.0);
        let start_hit = Vec3::ZERO;
        let current_hit = Vec3::new(2.0, 7.0, -3.0);

        let translation = dragged_translation(
            start_translation,
            start_hit,
            current_hit,
            Vec3::X,
            Quat::IDENTITY,
        );
        let mut transform = Transform::from_translation(start_translation);
        transform.translation = translation;
        assert_vec3_approx(transform.translation, Vec3::new(3.0, 2.0, 3.0));

        // Under a parent rotated +90° around Y, the same world delta becomes +2 on local Z.
        let parent_rotation = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2);
        let translation = dragged_translation(
            start_translation,
            start_hit,
            current_hit,
            Vec3::X,
            parent_rotation,
        );
        let mut transform = Transform::from_translation(start_translation);
        transform.translation = translation;
        assert_vec3_approx(transform.translation, Vec3::new(1.0, 2.0, 5.0));
    }

    #[test]
    fn gizmo_length_scales_with_distance_and_clamps() {
        assert_approx(gizmo_length(2.0), GIZMO_MIN_LENGTH);
        assert_approx(gizmo_length(12.5), 2.25);
        assert_approx(gizmo_length(40.0), GIZMO_MAX_LENGTH);
    }

    #[test]
    fn adopted_camera_keeps_its_position() {
        let transform =
            Transform::from_xyz(6.0, 5.0, 10.0).looking_at(Vec3::new(0.0, 0.5, 0.0), Vec3::Y);
        let camera = editor_camera_from_transform(&transform);
        let rebuilt = camera_transform(&camera);

        assert_vec3_approx(rebuilt.translation, transform.translation);
        assert_vec3_approx(*rebuilt.forward(), *transform.forward());
    }

    #[test]
    fn drag_state_starts_without_a_start_transform() {
        let drag = GizmoDrag::default();
        assert!(!drag.active);
        assert!(drag.start_transform.is_none());
    }

    #[test]
    fn finished_drag_edit_only_records_translation_changes() {
        let entity = Entity::PLACEHOLDER;
        let before = Transform::from_xyz(1.0, 2.0, 3.0);

        assert!(
            finished_drag_edit(entity, before, before).is_none(),
            "a press without movement must not record an edit"
        );

        let mut moved = before;
        moved.translation.x += 0.5;
        let recorded = finished_drag_edit(entity, before, moved)
            .expect("a drag that changed translation records one edit");
        assert_eq!(recorded.entity, entity);
        assert_eq!(recorded.before, before);
        assert_eq!(recorded.after, moved);
    }
}
