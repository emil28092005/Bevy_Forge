//! 3D viewport: software-projected grid, primitive wireframes, orbit camera,
//! selection and ground-plane dragging.
//!
//! Everything is painted with egui's 2D painter — there is no GPU or renderer
//! dependency. The preview is deliberately schematic: meshes are wireframes,
//! sprites are translucent quads lying in the local XY plane (Bevy's 2D
//! convention), cameras and lights use small glyphs, and the ground grid fades
//! out towards its border so it reads as an infinite editor grid.

use bevy_forge_core::{
    math::{quat_from_euler_deg, quat_rotate_vec3},
    ComponentData, DirectionalLightData, EntityId, Mesh3dData, MeshSource, PointLightData,
    PrimitiveShape, SceneDoc, SpriteData, Text2dData, Transform, Vec3, VisibilityMode,
};
use egui::{
    Align2, Color32, CursorIcon, FontId, PointerButton, Pos2, Rect, Sense, Stroke, StrokeKind,
    Vec2 as EVec2,
};

use crate::action::Action;
use crate::state::{EditorContext, Selection};
use crate::{theme, widgets};

/// Nothing closer to the camera than this is drawn; keeps the projection finite.
const NEAR_PLANE: f32 = 0.1;
const MIN_PITCH: f32 = -89.0;
const MAX_PITCH: f32 = 89.0;
const MIN_DISTANCE: f32 = 0.5;
const MAX_DISTANCE: f32 = 500.0;
/// Screen-space radius (pixels) for click picking and drag grab tests.
const PICK_RADIUS: f32 = 18.0;
/// Half-size of the ground grid in world units (20 x 20 in total).
const GRID_EXTENT: f32 = 10.0;
const GRID_LINES: i32 = 10;
const CUSTOM_COLOR: Color32 = Color32::from_rgb(0xC6, 0x8C, 0xFF);
const RADIANS: f32 = std::f32::consts::TAU;

/// Orbit camera: position is derived from `target` and spherical coordinates.
///
/// `yaw_deg` rotates around world Y (`0` looks along `-Z` from the positive Z
/// side), `pitch_deg` is the elevation above the horizon and `distance` is the
/// radius of the orbit.
#[derive(Clone, Debug)]
pub struct OrbitCamera {
    pub yaw_deg: f32,
    pub pitch_deg: f32,
    pub distance: f32,
    pub target: Vec3,
    pub fov_deg: f32,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self {
            yaw_deg: 35.0,
            pitch_deg: 25.0,
            distance: 12.0,
            target: Vec3::ZERO,
            fov_deg: 45.0,
        }
    }
}

impl OrbitCamera {
    fn eye(&self) -> Vec3 {
        let yaw = self.yaw_deg.to_radians();
        let pitch = self.pitch_deg.clamp(MIN_PITCH, MAX_PITCH).to_radians();
        let horizontal = self.distance.clamp(MIN_DISTANCE, MAX_DISTANCE) * pitch.cos();
        self.target
            + Vec3::new(
                horizontal * yaw.sin(),
                pitch.sin() * self.distance,
                horizontal * yaw.cos(),
            )
    }

    /// Orbit by a screen-space drag delta. Dragging up raises the camera.
    fn orbit(&mut self, delta: EVec2) {
        if !delta.x.is_finite() || !delta.y.is_finite() {
            return;
        }
        self.yaw_deg = wrap_degrees(self.yaw_deg - delta.x * 0.35);
        self.pitch_deg = (self.pitch_deg - delta.y * 0.35).clamp(MIN_PITCH, MAX_PITCH);
    }

    /// Zoom by a wheel scroll amount: `distance *= exp(-scroll * 0.0015)`.
    fn zoom_by(&mut self, scroll: f32) {
        if !scroll.is_finite() {
            return;
        }
        let exponent = (-scroll * 0.0015).clamp(-1.5, 1.5);
        let factor = exponent.exp();
        if factor.is_finite() {
            self.distance = (self.distance * factor).clamp(MIN_DISTANCE, MAX_DISTANCE);
        }
    }

    /// Pan the orbit target in the camera plane so the scene follows the mouse.
    fn pan(&mut self, delta: EVec2, view: &CameraView) {
        if !delta.x.is_finite() || !delta.y.is_finite() {
            return;
        }
        let units_per_pixel = view.units_per_pixel(self.distance.max(NEAR_PLANE));
        self.target = self.target - view.right * (delta.x * units_per_pixel)
            + view.up * (delta.y * units_per_pixel);
    }

    fn set_preset(&mut self, yaw_deg: f32, pitch_deg: f32) {
        self.yaw_deg = wrap_degrees(yaw_deg);
        self.pitch_deg = pitch_deg.clamp(MIN_PITCH, MAX_PITCH);
    }
}

#[derive(Default)]
pub struct Viewport3dState {
    pub camera: OrbitCamera,
    pub dragging: Option<EntityId>,
    pub drag_before: Option<SceneDoc>,
    /// World Y of the horizontal plane the current drag slides along.
    drag_plane_y: f32,
    /// Entity world XZ when the drag started.
    drag_start_world: [f32; 2],
    /// Cursor ray/plane hit at the start of the drag.
    drag_start_hit: [f32; 2],
}

pub fn show(
    ui: &mut egui::Ui,
    cx: &mut EditorContext<'_>,
    state: &mut Viewport3dState,
) -> Vec<Action> {
    let actions = toolbar(ui, cx, state);
    ui.add_space(2.0);
    let (response, painter) = ui.allocate_painter(ui.available_size(), Sense::click_and_drag());
    let rect = response.rect;
    cx.ui.viewport_rect = rect;
    cx.ui.pointer_over_viewport = response.hovered() || response.dragged();
    // The status bar's 2D cursor readout is not meaningful in 3D.
    cx.ui.cursor_world = None;

    if rect.width() < 16.0 || rect.height() < 16.0 {
        painter.rect_filled(rect, 0.0, theme::BG);
        return actions;
    }

    let aspect = (rect.width() / rect.height().max(1.0)).clamp(0.05, 20.0);
    if cx.ui.fit_view_requested {
        cx.ui.fit_view_requested = false;
        fit_camera(&mut state.camera, cx.session.doc(), aspect);
        cx.ui.status = "Framed scene content".to_string();
    }

    let view = CameraView::new(&state.camera, rect);
    handle_pointer(ui, &response, &view, cx, state);
    // Input may have changed the camera; rebuild the projection for drawing.
    let view = CameraView::new(&state.camera, rect);

    paint_background(&painter, rect);
    paint_grid(&painter, &view, cx.ui.show_grid);
    let pointer = response
        .hover_pos()
        .or_else(|| response.interact_pointer_pos());
    let dragging = state.dragging.is_some();
    let cursor_plane = if dragging { state.drag_plane_y } else { 0.0 };
    paint_ground_cursor(&painter, &view, pointer, cursor_plane, dragging);

    let doc = cx.session.doc();
    let mut items = Vec::new();
    for id in doc.depth_first_ids() {
        entity_items(doc, &view, &cx.ui.selection, id, &mut items);
    }
    let empty_scene = doc.entities.is_empty();
    items.sort_by(|a, b| b.depth.total_cmp(&a.depth));
    draw_items(&painter, &view, &items);
    draw_axis_gizmo(&painter, &view, state.camera.distance);
    paint_overlays(
        &painter,
        &response,
        rect,
        empty_scene,
        &state.camera,
        dragging,
    );
    painter.rect_stroke(
        rect,
        0.0,
        Stroke::new(1.0_f32, theme::BORDER),
        StrokeKind::Inside,
    );

    actions
}

// ---------------------------------------------------------------------------
// Toolbar
// ---------------------------------------------------------------------------

fn toolbar(
    ui: &mut egui::Ui,
    cx: &mut EditorContext<'_>,
    state: &mut Viewport3dState,
) -> Vec<Action> {
    let mut actions = Vec::new();
    ui.spacing_mut().item_spacing.x = 6.0;
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new("3D").strong().color(theme::ACCENT));
        ui.label(theme::hint("Perspective"));
        ui.separator();
        if widgets::toolbar_toggle(ui, cx.ui.show_grid, "Grid", "Toggle the ground grid (G)")
            .clicked()
        {
            actions.push(Action::ToggleGrid);
        }
        if widgets::toolbar_toggle(
            ui,
            cx.ui.snap_to_grid,
            "Snap",
            "Snap dragged entities to the grid",
        )
        .clicked()
        {
            actions.push(Action::ToggleSnap);
        }
        if cx.ui.snap_to_grid {
            ui.add(
                egui::DragValue::new(&mut cx.ui.grid_size)
                    .speed(0.05)
                    .range(0.05..=10.0)
                    .fixed_decimals(2)
                    .prefix("step "),
            );
        }
        ui.separator();
        if ui
            .small_button("Fit")
            .on_hover_text("Frame all scene content (F)")
            .clicked()
        {
            actions.push(Action::FitView);
        }
        if ui
            .small_button("Reset")
            .on_hover_text("Reset the orbit camera")
            .clicked()
        {
            state.camera = OrbitCamera::default();
            cx.ui.status = "Reset 3D camera".to_string();
        }
        ui.separator();
        if ui
            .small_button("3D")
            .on_hover_text("Perspective preset")
            .clicked()
        {
            state.camera.set_preset(35.0, 25.0);
            cx.ui.status = "Perspective view".to_string();
        }
        if ui
            .small_button("Top")
            .on_hover_text("Look straight down")
            .clicked()
        {
            state.camera.set_preset(0.0, MAX_PITCH);
            cx.ui.status = "Top view".to_string();
        }
        if ui
            .small_button("Front")
            .on_hover_text("Look along -Z")
            .clicked()
        {
            state.camera.set_preset(0.0, 0.0);
            cx.ui.status = "Front view".to_string();
        }
        if ui.available_width() > 180.0 {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(theme::hint("MMB orbit  |  Shift+MMB pan  |  Wheel zoom"));
            });
        }
    });
    actions
}

// ---------------------------------------------------------------------------
// Interaction
// ---------------------------------------------------------------------------

fn handle_pointer(
    ui: &egui::Ui,
    response: &egui::Response,
    view: &CameraView,
    cx: &mut EditorContext<'_>,
    state: &mut Viewport3dState,
) {
    let modifiers = ui.input(|input| input.modifiers);

    // Wheel zoom (not while dragging an entity, so the drag plane stays put).
    let scroll = ui.input(|input| input.smooth_scroll_delta.y);
    if state.dragging.is_none() && response.hovered() && scroll.abs() > 0.01 {
        state.camera.zoom_by(scroll);
        cx.ui.status = format!("Zoom - distance {:.1}", state.camera.distance);
    }

    let middle_drag = response.dragged_by(PointerButton::Middle);
    let primary_drag = response.dragged_by(PointerButton::Primary);
    if state.dragging.is_none() {
        if middle_drag && modifiers.shift {
            state.camera.pan(response.drag_delta(), view);
            cx.ui.status = "Panned camera".to_string();
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        } else if middle_drag || (primary_drag && modifiers.alt) {
            state.camera.orbit(response.drag_delta());
            cx.ui.status = format!(
                "Orbited camera - yaw {:.0}  pitch {:.0}",
                state.camera.yaw_deg, state.camera.pitch_deg
            );
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        }
    }

    // Entity drag (primary button, not the Alt+LMB orbit gesture).
    if response.drag_started_by(PointerButton::Primary) && !modifiers.alt {
        begin_entity_drag(response, view, cx, state);
    }
    if state.dragging.is_some() && primary_drag && !modifiers.alt {
        update_entity_drag(ui, response, view, cx, state);
    }
    if state.dragging.is_some() && !ui.input(|input| input.pointer.primary_down()) {
        finish_entity_drag(cx, state);
    }

    // Click selection: nearest projected origin within the pick radius.
    if response.clicked() {
        if let Some(pointer) = response.interact_pointer_pos() {
            let picked = {
                let doc = cx.session.doc();
                pick_entity(view, doc, pointer, PICK_RADIUS).map(|id| {
                    let name = doc
                        .entity(id)
                        .map(|node| node.name.clone())
                        .unwrap_or_default();
                    (id, name)
                })
            };
            match picked {
                Some((id, name)) => {
                    if modifiers.shift {
                        cx.ui.selection.toggle(id);
                        cx.ui.status = format!("Toggled {name}");
                    } else {
                        cx.ui.selection.select_only(id);
                        cx.ui.status = format!("Selected {name}");
                    }
                }
                None => {
                    if !modifiers.shift {
                        cx.ui.selection.clear();
                        cx.ui.status = "Selection cleared".to_string();
                    }
                }
            }
        }
    }

    // Double-click focuses the picked entity.
    if response.double_clicked() {
        if let Some(pointer) = response.interact_pointer_pos() {
            let focus = {
                let doc = cx.session.doc();
                pick_entity(view, doc, pointer, PICK_RADIUS).and_then(|id| {
                    doc.world_transform(id).map(|world| {
                        let name = doc
                            .entity(id)
                            .map(|node| node.name.clone())
                            .unwrap_or_default();
                        (world.translation, name)
                    })
                })
            };
            if let Some((position, name)) = focus {
                state.camera.target = position;
                state.camera.distance = (state.camera.distance * 0.35).clamp(2.0, 60.0);
                cx.ui.status = format!("Focused {name}");
            }
        }
    }
}

fn begin_entity_drag(
    response: &egui::Response,
    view: &CameraView,
    cx: &mut EditorContext<'_>,
    state: &mut Viewport3dState,
) {
    let Some(pointer) = response.interact_pointer_pos() else {
        return;
    };
    let Some(primary) = cx.ui.selection.primary() else {
        return;
    };
    let doc = cx.session.doc();
    let Some(node) = doc.entity(primary) else {
        return;
    };
    let name = node.name.clone();
    let locked = node.locked;
    let Some(world) = doc.world_transform(primary) else {
        return;
    };
    let Some(projected) = view.project(world.translation) else {
        return;
    };
    if projected.pos.distance(pointer) > PICK_RADIUS + 6.0 {
        return;
    }
    if locked {
        cx.ui.status = format!("{name} is locked - unlock it to move it");
        return;
    }
    let Some(hit) = intersect_plane_y(&view.ray(pointer), world.translation.y) else {
        cx.ui.status =
            "Cannot drag on this plane - tilt the camera away from the horizon".to_string();
        return;
    };
    state.dragging = Some(primary);
    state.drag_before = Some(doc.clone());
    state.drag_plane_y = world.translation.y;
    state.drag_start_world = [world.translation.x, world.translation.z];
    state.drag_start_hit = [hit.x, hit.z];
    cx.ui.status = format!("Dragging {name} - release to commit");
}

fn update_entity_drag(
    ui: &egui::Ui,
    response: &egui::Response,
    view: &CameraView,
    cx: &mut EditorContext<'_>,
    state: &mut Viewport3dState,
) {
    let Some(id) = state.dragging else {
        return;
    };
    let Some(pointer) = response.interact_pointer_pos() else {
        return;
    };
    let Some(hit) = intersect_plane_y(&view.ray(pointer), state.drag_plane_y) else {
        return;
    };
    let constrain = ui.input(|input| input.modifiers.shift);
    let snap = cx.ui.snap_to_grid;
    let grid = cx.ui.grid_size;

    let mut x = state.drag_start_world[0] + (hit.x - state.drag_start_hit[0]);
    let mut z = state.drag_start_world[1] + (hit.z - state.drag_start_hit[1]);
    if constrain {
        let dx = (x - state.drag_start_world[0]).abs();
        let dz = (z - state.drag_start_world[1]).abs();
        if dx >= dz {
            z = state.drag_start_world[1];
        } else {
            x = state.drag_start_world[0];
        }
    }
    if snap {
        x = snap_value(x, grid);
        z = snap_value(z, grid);
    }

    let doc = cx.session.doc();
    let Some(world) = doc.world_transform(id) else {
        return;
    };
    let parent = doc.parent_world_transform(id);
    let local = world_to_local(parent, Vec3::new(x, world.translation.y, z));
    let name = doc
        .entity(id)
        .map(|node| node.name.clone())
        .unwrap_or_default();
    if let Some(node) = cx.session.doc_mut().entity_mut(id) {
        if node.locked {
            return;
        }
        node.transform.translation = local;
        cx.ui.status = format!("Move {name} - x {x:.2}  z {z:.2}");
    }
}

fn finish_entity_drag(cx: &mut EditorContext<'_>, state: &mut Viewport3dState) {
    let Some(before) = state.drag_before.take() else {
        state.dragging = None;
        return;
    };
    let changed = cx.session.doc() != &before;
    let name = state
        .dragging
        .and_then(|id| cx.session.doc().entity(id).map(|node| node.name.clone()));
    cx.session.commit(before, "Move entity");
    state.dragging = None;
    cx.ui.status = match (changed, name) {
        (true, Some(name)) => format!("Moved {name}"),
        (true, None) => "Moved entity".to_string(),
        (false, _) => "Drag ended without changes".to_string(),
    };
}

// ---------------------------------------------------------------------------
// Camera math
// ---------------------------------------------------------------------------

#[derive(Clone, Debug)]
struct CameraView {
    eye: Vec3,
    forward: Vec3,
    right: Vec3,
    up: Vec3,
    tan_half: f32,
    aspect: f32,
    rect: Rect,
}

impl CameraView {
    fn new(camera: &OrbitCamera, rect: Rect) -> Self {
        let eye = camera.eye();
        let mut forward = (camera.target - eye).normalized_or_zero();
        if forward.length_squared() < 0.5 {
            forward = Vec3::new(0.0, 0.0, -1.0);
        }
        let mut right = forward.cross(Vec3::Y).normalized_or_zero();
        if right.length_squared() < 0.5 {
            right = Vec3::X;
        }
        let mut up = right.cross(forward).normalized_or_zero();
        if up.length_squared() < 0.5 {
            up = Vec3::Y;
        }
        let fov = camera.fov_deg.clamp(1.0, 179.0);
        let tan_half = (fov * 0.5).to_radians().tan().max(0.01);
        let width = rect.width().max(1.0);
        let height = rect.height().max(1.0);
        Self {
            eye,
            forward,
            right,
            up,
            tan_half,
            aspect: (width / height).clamp(0.05, 20.0),
            rect,
        }
    }

    fn depth(&self, point: Vec3) -> f32 {
        (point - self.eye).dot(self.forward)
    }

    fn units_per_pixel(&self, depth: f32) -> f32 {
        (2.0 * depth.max(NEAR_PLANE) * self.tan_half / self.rect.height().max(1.0)).max(0.0)
    }

    fn project(&self, point: Vec3) -> Option<ScreenPoint> {
        let depth = self.depth(point);
        if !depth.is_finite() || depth < NEAR_PLANE {
            return None;
        }
        let relative = point - self.eye;
        let camera_x = relative.dot(self.right);
        let camera_y = relative.dot(self.up);
        let ndc_x = camera_x / (depth * self.tan_half * self.aspect);
        let ndc_y = camera_y / (depth * self.tan_half);
        if !ndc_x.is_finite() || !ndc_y.is_finite() {
            return None;
        }
        let center = self.rect.center();
        Some(ScreenPoint {
            pos: egui::pos2(
                center.x + ndc_x * self.rect.width() * 0.5,
                center.y - ndc_y * self.rect.height() * 0.5,
            ),
            depth,
        })
    }

    /// Project a world segment, clipping it against the near plane (in camera
    /// space) and against the viewport (Liang–Barsky in screen space).
    fn segment(&self, a: Vec3, b: Vec3) -> Option<[Pos2; 2]> {
        let (a, b) = clip_near_plane(a, b, self.depth(a), self.depth(b))?;
        let start = self.project(a)?.pos;
        let end = self.project(b)?.pos;
        clip_segment_2d(start, end, self.rect)
    }

    fn ray(&self, screen: Pos2) -> Ray {
        let center = self.rect.center();
        let half_width = (self.rect.width() * 0.5).max(1.0);
        let half_height = (self.rect.height() * 0.5).max(1.0);
        let ndc_x = (screen.x - center.x) / half_width;
        let ndc_y = -(screen.y - center.y) / half_height;
        let mut direction = (self.forward
            + self.right * (ndc_x * self.tan_half * self.aspect)
            + self.up * (ndc_y * self.tan_half))
            .normalized_or_zero();
        if direction.length_squared() < 0.5 {
            direction = self.forward;
        }
        Ray {
            origin: self.eye,
            dir: direction,
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct ScreenPoint {
    pos: Pos2,
    depth: f32,
}

#[derive(Clone, Copy, Debug)]
struct Ray {
    origin: Vec3,
    dir: Vec3,
}

fn intersect_plane_y(ray: &Ray, plane_y: f32) -> Option<Vec3> {
    if !plane_y.is_finite() || !ray.dir.is_finite() || !ray.origin.is_finite() {
        return None;
    }
    // Parallel rays (or nearly parallel ones) never produce a stable hit.
    if ray.dir.y.abs() < 1e-6 {
        return None;
    }
    let t = (plane_y - ray.origin.y) / ray.dir.y;
    if !t.is_finite() || t <= 0.0 {
        return None;
    }
    let hit = ray.origin + ray.dir * t;
    if hit.is_finite() {
        Some(hit)
    } else {
        None
    }
}

fn clip_near_plane(a: Vec3, b: Vec3, depth_a: f32, depth_b: f32) -> Option<(Vec3, Vec3)> {
    if depth_a <= NEAR_PLANE && depth_b <= NEAR_PLANE {
        return None;
    }
    // Clip a hair in front of the near plane so the projection is stable.
    let plane = NEAR_PLANE * 1.01;
    if depth_a <= NEAR_PLANE {
        let t = (plane - depth_a) / (depth_b - depth_a);
        if !t.is_finite() {
            return None;
        }
        Some((a + (b - a) * t, b))
    } else if depth_b <= NEAR_PLANE {
        let t = (plane - depth_b) / (depth_a - depth_b);
        if !t.is_finite() {
            return None;
        }
        Some((a, b + (a - b) * t))
    } else {
        Some((a, b))
    }
}

fn clip_segment_2d(start: Pos2, end: Pos2, rect: Rect) -> Option<[Pos2; 2]> {
    let dx = end.x - start.x;
    let dy = end.y - start.y;
    let mut t0 = 0.0_f32;
    let mut t1 = 1.0_f32;
    let checks = [
        (-dx, start.x - rect.min.x),
        (dx, rect.max.x - start.x),
        (-dy, start.y - rect.min.y),
        (dy, rect.max.y - start.y),
    ];
    for (p, q) in checks {
        if p.abs() <= 1e-6 {
            if q < 0.0 {
                return None;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                if r > t1 {
                    return None;
                }
                if r > t0 {
                    t0 = r;
                }
            } else {
                if r < t0 {
                    return None;
                }
                if r < t1 {
                    t1 = r;
                }
            }
        }
    }
    if !t0.is_finite() || !t1.is_finite() || t0 > t1 {
        return None;
    }
    Some([
        egui::pos2(start.x + dx * t0, start.y + dy * t0),
        egui::pos2(start.x + dx * t1, start.y + dy * t1),
    ])
}

fn wrap_degrees(degrees: f32) -> f32 {
    if !degrees.is_finite() {
        return 0.0;
    }
    let wrapped = degrees.rem_euclid(360.0);
    if wrapped > 180.0 {
        wrapped - 360.0
    } else {
        wrapped
    }
}

fn snap_value(value: f32, grid: f32) -> f32 {
    if !value.is_finite() || !grid.is_finite() || grid <= 1e-4 {
        return value;
    }
    let snapped = (value / grid).round() * grid;
    if snapped.is_finite() {
        snapped
    } else {
        value
    }
}

/// Convert a world-space point into the local space of `parent`.
///
/// Degenerate (zero) parent scales are nudged instead of dividing by zero, so a
/// malformed transform can never produce non-finite drag results.
fn world_to_local(parent: Transform, world: Vec3) -> Vec3 {
    let rotation = quat_from_euler_deg(parent.rotation);
    let inverse = [-rotation[0], -rotation[1], -rotation[2], rotation[3]];
    let safe = |value: f32| {
        if value.abs() < 1e-6 {
            1e-6
        } else {
            value
        }
    };
    let relative = world - parent.translation;
    let unscaled = Vec3::new(
        relative.x / safe(parent.scale.x),
        relative.y / safe(parent.scale.y),
        relative.z / safe(parent.scale.z),
    );
    quat_rotate_vec3(inverse, unscaled)
}

// ---------------------------------------------------------------------------
// Scene queries: visibility, bounds, picking
// ---------------------------------------------------------------------------

fn effective_hidden(doc: &SceneDoc, id: EntityId) -> bool {
    let mut current = Some(id);
    let mut guard = 0;
    while let Some(current_id) = current {
        let Some(node) = doc.entity(current_id) else {
            return false;
        };
        if matches!(
            node.component("visibility"),
            Some(ComponentData::Visibility(VisibilityMode::Hidden))
        ) {
            return true;
        }
        current = node.parent;
        guard += 1;
        if guard > 256 {
            break;
        }
    }
    false
}

fn pick_entity(view: &CameraView, doc: &SceneDoc, pointer: Pos2, radius: f32) -> Option<EntityId> {
    let mut best: Option<(EntityId, f32)> = None;
    for id in doc.depth_first_ids() {
        if effective_hidden(doc, id) {
            continue;
        }
        let Some(world) = doc.world_transform(id) else {
            continue;
        };
        let Some(projected) = view.project(world.translation) else {
            continue;
        };
        if projected.pos.distance(pointer) <= radius
            && best.map_or(true, |(_, depth)| projected.depth < depth)
        {
            best = Some((id, projected.depth));
        }
    }
    best.map(|(id, _)| id)
}

#[derive(Clone, Copy, Debug)]
struct Bounds3 {
    min: Vec3,
    max: Vec3,
}

impl Bounds3 {
    fn empty() -> Self {
        Self {
            min: Vec3::splat(f32::INFINITY),
            max: Vec3::splat(f32::NEG_INFINITY),
        }
    }

    fn is_empty(&self) -> bool {
        self.min.x > self.max.x || self.min.y > self.max.y || self.min.z > self.max.z
    }

    fn include(&mut self, point: Vec3) {
        if !point.is_finite() {
            return;
        }
        self.min = Vec3::new(
            self.min.x.min(point.x),
            self.min.y.min(point.y),
            self.min.z.min(point.z),
        );
        self.max = Vec3::new(
            self.max.x.max(point.x),
            self.max.y.max(point.y),
            self.max.z.max(point.z),
        );
    }

    fn center(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    fn radius(&self) -> f32 {
        ((self.max - self.min) * 0.5).length()
    }
}

fn scene_bounds(doc: &SceneDoc) -> Bounds3 {
    let mut bounds = Bounds3::empty();
    for node in doc.entities.values() {
        let Some(world) = doc.world_transform(node.id) else {
            continue;
        };
        bounds.include(world.translation);
        for component in &node.components {
            match component {
                ComponentData::Mesh3d(mesh) => {
                    let half = match &mesh.mesh {
                        MeshSource::Primitive(shape) => shape.half_extents(),
                        MeshSource::Asset(_) => Vec3::splat(0.75),
                    };
                    for corner in local_box_corners(half) {
                        bounds.include(world.transform_point(corner));
                    }
                }
                ComponentData::Sprite(sprite) => {
                    let (width, height) = sprite_size(sprite);
                    for corner in sprite_corners(width, height) {
                        bounds.include(world.transform_point(corner));
                    }
                }
                ComponentData::Text2d(text) => {
                    let (width, height) = text_size(text);
                    for corner in sprite_corners(width, height) {
                        bounds.include(world.transform_point(corner));
                    }
                }
                ComponentData::PointLight(_) | ComponentData::DirectionalLight(_) => {
                    bounds.include(world.translation + Vec3::Y);
                }
                ComponentData::Camera2d
                | ComponentData::Camera3d
                | ComponentData::Custom(_)
                | ComponentData::Visibility(_) => {}
            }
        }
    }
    bounds
}

fn fit_camera(camera: &mut OrbitCamera, doc: &SceneDoc, aspect: f32) {
    let bounds = scene_bounds(doc);
    if bounds.is_empty() {
        return;
    }
    let center = bounds.center();
    if !center.is_finite() {
        return;
    }
    let radius = bounds.radius();
    if !radius.is_finite() || radius <= 0.0 {
        return;
    }
    let radius = radius.max(0.5);
    let fov = camera.fov_deg.clamp(1.0, 179.0);
    let tan_half = (fov * 0.5).to_radians().tan().max(0.01);
    let aspect = aspect.clamp(0.05, 20.0);
    let vertical = radius / tan_half;
    let horizontal = radius / (tan_half * aspect).max(0.01);
    camera.target = center;
    camera.distance = (vertical.max(horizontal) * 1.25 + 0.5).clamp(MIN_DISTANCE, MAX_DISTANCE);
}

// ---------------------------------------------------------------------------
// Drawing: background, grid, overlays
// ---------------------------------------------------------------------------

fn paint_background(painter: &egui::Painter, rect: Rect) {
    let top = Color32::from_rgb(0x17, 0x1a, 0x24);
    let mut mesh = egui::Mesh::default();
    let base = mesh.vertices.len() as u32;
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.right_bottom(), theme::BG);
    mesh.colored_vertex(rect.left_bottom(), theme::BG);
    mesh.add_triangle(base, base + 1, base + 2);
    mesh.add_triangle(base, base + 2, base + 3);
    painter.add(egui::Shape::mesh(mesh));
}

fn paint_grid(painter: &egui::Painter, view: &CameraView, show_grid: bool) {
    if !show_grid {
        return;
    }
    for index in -GRID_LINES..=GRID_LINES {
        let coordinate = index as f32;
        let major = index % 5 == 0;
        let base = if major {
            Color32::from_rgb(0x46, 0x51, 0x66)
        } else {
            Color32::from_rgb(0x30, 0x38, 0x48)
        };
        let fade = 1.0 - (coordinate.abs() / GRID_EXTENT);
        let peak = if major { 255.0 } else { 185.0 };
        let alpha = (fade * fade * peak) as u8;
        if alpha == 0 {
            continue;
        }
        let color = tint(base, alpha);
        let width: f32 = if major { 1.2 } else { 1.0 };
        if let Some(segment) = view.segment(
            Vec3::new(coordinate, 0.0, -GRID_EXTENT),
            Vec3::new(coordinate, 0.0, GRID_EXTENT),
        ) {
            painter.line_segment(segment, Stroke::new(width, color));
        }
        if let Some(segment) = view.segment(
            Vec3::new(-GRID_EXTENT, 0.0, coordinate),
            Vec3::new(GRID_EXTENT, 0.0, coordinate),
        ) {
            painter.line_segment(segment, Stroke::new(width, color));
        }
    }
    // Ground axes are tinted rather than saturated: the small origin gizmo
    // stays the brightest axis cue in the viewport.
    if let Some(segment) = view.segment(
        Vec3::new(-GRID_EXTENT, 0.0, 0.0),
        Vec3::new(GRID_EXTENT, 0.0, 0.0),
    ) {
        painter.line_segment(segment, Stroke::new(1.3_f32, tint(theme::X_AXIS, 145)));
    }
    if let Some(segment) = view.segment(
        Vec3::new(0.0, 0.0, -GRID_EXTENT),
        Vec3::new(0.0, 0.0, GRID_EXTENT),
    ) {
        painter.line_segment(segment, Stroke::new(1.3_f32, tint(theme::Z_AXIS, 145)));
    }
    if let Some(segment) = view.segment(Vec3::ZERO, Vec3::new(0.0, 2.5, 0.0)) {
        painter.line_segment(segment, Stroke::new(1.2_f32, tint(theme::Y_AXIS, 125)));
    }
}

fn paint_ground_cursor(
    painter: &egui::Painter,
    view: &CameraView,
    pointer: Option<Pos2>,
    plane_y: f32,
    dragging: bool,
) {
    let Some(pointer) = pointer else {
        return;
    };
    let Some(hit) = intersect_plane_y(&view.ray(pointer), plane_y) else {
        return;
    };
    let Some(projected) = view.project(hit) else {
        return;
    };
    let color = if dragging {
        theme::SELECTION
    } else {
        tint(theme::ACCENT, 175)
    };
    painter.circle_stroke(projected.pos, 7.0, Stroke::new(1.4_f32, color));
    painter.line_segment(
        [
            projected.pos + egui::vec2(-12.0, 0.0),
            projected.pos + egui::vec2(12.0, 0.0),
        ],
        Stroke::new(1.0_f32, tint(color, 110)),
    );
    painter.line_segment(
        [
            projected.pos + egui::vec2(0.0, -12.0),
            projected.pos + egui::vec2(0.0, 12.0),
        ],
        Stroke::new(1.0_f32, tint(color, 110)),
    );
    painter.text(
        projected.pos + egui::vec2(14.0, -14.0),
        Align2::LEFT_BOTTOM,
        format!("{:.2}, {:.2}", hit.x, hit.z),
        FontId::proportional(10.0),
        tint(theme::TEXT, 185),
    );
}

fn paint_overlays(
    painter: &egui::Painter,
    response: &egui::Response,
    rect: Rect,
    empty_scene: bool,
    camera: &OrbitCamera,
    dragging: bool,
) {
    if empty_scene {
        painter.text(
            rect.center(),
            Align2::CENTER_CENTER,
            "Empty 3D scene",
            FontId::proportional(16.0),
            theme::MUTED,
        );
        painter.text(
            rect.center() + egui::vec2(0.0, 22.0),
            Align2::CENTER_CENTER,
            "Create an entity in the hierarchy to preview it here",
            FontId::proportional(11.5),
            theme::FAINT,
        );
    }
    if rect.width() > 700.0 {
        painter.text(
            rect.right_top() + egui::vec2(-10.0, 8.0),
            Align2::RIGHT_TOP,
            format!(
                "perspective   yaw {:.0}\u{00b0}   pitch {:.0}\u{00b0}   dist {:.1}",
                camera.yaw_deg, camera.pitch_deg, camera.distance
            ),
            FontId::proportional(10.5),
            tint(theme::FAINT, 215),
        );
    }
    if response.hovered() || dragging {
        let hint = if dragging {
            "Drag on the ground plane - Shift constrains to one axis - release to commit"
        } else {
            "MMB orbit   Alt+LMB orbit   Shift+MMB pan   Wheel zoom   Click select   Drag to move"
        };
        painter.text(
            rect.left_bottom() + egui::vec2(10.0, -8.0),
            Align2::LEFT_BOTTOM,
            hint,
            FontId::proportional(10.5),
            tint(theme::MUTED, 205),
        );
    }
}

fn draw_axis_gizmo(painter: &egui::Painter, view: &CameraView, distance: f32) {
    let length = (distance * 0.12).clamp(0.6, 3.0);
    for (direction, color, label) in [
        (Vec3::X, theme::X_AXIS, "X"),
        (Vec3::Y, theme::Y_AXIS, "Y"),
        (Vec3::Z, theme::Z_AXIS, "Z"),
    ] {
        if let Some(segment) = view.segment(Vec3::ZERO, direction * length) {
            painter.line_segment(segment, Stroke::new(2.0_f32, color));
        }
        if let Some(tip) = view.project(direction * length) {
            painter.text(
                tip.pos,
                Align2::CENTER_CENTER,
                label,
                FontId::proportional(11.0),
                color,
            );
        }
    }
    if let Some(origin) = view.project(Vec3::ZERO) {
        painter.circle_filled(origin.pos, 2.4, theme::TEXT);
    }
}

// ---------------------------------------------------------------------------
// Drawing: scene items
// ---------------------------------------------------------------------------

struct RenderItem {
    /// Camera-space depth; larger is farther away (painted first).
    depth: f32,
    kind: ItemKind,
}

enum ItemKind {
    Wire {
        segments: Vec<[Vec3; 2]>,
        color: Color32,
        width: f32,
    },
    Fill {
        points: Vec<Vec3>,
        fill: Color32,
        stroke: Color32,
        width: f32,
    },
    Label {
        world: Vec3,
        offset: EVec2,
        text: String,
        color: Color32,
        size: f32,
        align: Align2,
        background: bool,
    },
    Dot {
        world: Vec3,
        radius: f32,
        color: Color32,
    },
    Sun {
        world: Vec3,
        color: Color32,
    },
    Lock {
        world: Vec3,
        color: Color32,
    },
    ScreenRing {
        world: Vec3,
        radius: f32,
        color: Color32,
        width: f32,
    },
}

fn entity_items(
    doc: &SceneDoc,
    view: &CameraView,
    selection: &Selection,
    id: EntityId,
    items: &mut Vec<RenderItem>,
) {
    let Some(node) = doc.entity(id) else {
        return;
    };
    if effective_hidden(doc, id) {
        return;
    }
    let Some(world) = doc.world_transform(id) else {
        return;
    };
    let selected = selection.contains(id);
    let mut visual_count = 0_usize;
    let mut custom_count = 0_usize;
    for component in &node.components {
        match component {
            ComponentData::Mesh3d(mesh) => {
                visual_count += 1;
                mesh_items(view, world, mesh, selected, items);
            }
            ComponentData::Sprite(sprite) => {
                visual_count += 1;
                sprite_items(view, world, sprite, selected, items);
            }
            ComponentData::Text2d(text) => {
                visual_count += 1;
                text2d_items(view, world, text, selected, items);
            }
            ComponentData::Camera2d => {
                visual_count += 1;
                camera_items(view, world, true, selected, items);
            }
            ComponentData::Camera3d => {
                visual_count += 1;
                camera_items(view, world, false, selected, items);
            }
            ComponentData::PointLight(light) => {
                visual_count += 1;
                point_light_items(view, world, light, selected, items);
            }
            ComponentData::DirectionalLight(light) => {
                visual_count += 1;
                directional_light_items(view, world, light, selected, items);
            }
            ComponentData::Custom(_) => custom_count += 1,
            ComponentData::Visibility(_) => {}
        }
    }
    if custom_count > 0 {
        push_dot(items, view, world.translation, 4.0, CUSTOM_COLOR);
    }
    if visual_count == 0 && custom_count == 0 {
        // Transform-only entity: a small dot keeps it visible (and pickable).
        push_dot(items, view, world.translation, 2.2, tint(theme::MUTED, 160));
    }
    if node.locked {
        push_lock(items, view, world.translation, theme::WARNING);
    }
    if selected {
        push_screen_ring(items, view, world.translation, 9.0, theme::SELECTION, 1.6);
        let label = if node.name.trim().is_empty() {
            "entity".to_string()
        } else {
            node.name.clone()
        };
        push_label(
            items,
            view,
            world.translation,
            EVec2::new(12.0, -10.0),
            label,
            theme::SELECTION,
            12.0,
            Align2::LEFT_BOTTOM,
            true,
            Some(-1.0),
        );
    }
}

fn mesh_items(
    view: &CameraView,
    world: Transform,
    mesh: &Mesh3dData,
    selected: bool,
    items: &mut Vec<RenderItem>,
) {
    let color = if selected {
        theme::SELECTION
    } else {
        ensure_visible(widgets::color32(mesh.material.base_color))
    };
    let width = if selected { 2.3 } else { 1.25 };
    match &mesh.mesh {
        MeshSource::Primitive(shape) => {
            push_wire(items, view, primitive_segments(shape, world), color, width);
        }
        MeshSource::Asset(path) => {
            push_wire(
                items,
                view,
                box_segments(world, Vec3::splat(0.75)),
                color,
                width,
            );
            push_label(
                items,
                view,
                world.translation,
                EVec2::new(0.0, -6.0),
                format!("mesh: {}", short_asset_name(path)),
                tint(theme::TEXT, 205),
                10.0,
                Align2::CENTER_BOTTOM,
                false,
                None,
            );
        }
    }
}

fn sprite_items(
    view: &CameraView,
    world: Transform,
    sprite: &SpriteData,
    selected: bool,
    items: &mut Vec<RenderItem>,
) {
    let (width, height) = sprite_size(sprite);
    let color = if selected {
        theme::SELECTION
    } else {
        ensure_visible(widgets::color32(sprite.color))
    };
    let points = sprite_corners(width, height)
        .iter()
        .map(|corner| world.transform_point(*corner))
        .collect::<Vec<_>>();
    push_fill(
        items,
        view,
        points,
        tint(color, if selected { 80 } else { 42 }),
        color,
        if selected { 2.2 } else { 1.4 },
    );
}

fn text2d_items(
    view: &CameraView,
    world: Transform,
    text: &Text2dData,
    selected: bool,
    items: &mut Vec<RenderItem>,
) {
    let color = if selected {
        theme::SELECTION
    } else {
        ensure_visible(widgets::color32(text.color))
    };
    push_dot(items, view, world.translation, 2.0, tint(color, 200));
    let label = if text.text.trim().is_empty() {
        "(empty text)".to_string()
    } else {
        truncate(&text.text, 32)
    };
    push_label(
        items,
        view,
        world.translation,
        EVec2::new(0.0, -9.0),
        label,
        color,
        11.5,
        Align2::CENTER_BOTTOM,
        false,
        None,
    );
}

fn camera_items(
    view: &CameraView,
    world: Transform,
    is_2d: bool,
    selected: bool,
    items: &mut Vec<RenderItem>,
) {
    let color = if selected {
        theme::SELECTION
    } else {
        theme::ACCENT
    };
    let width = if selected { 2.0 } else { 1.25 };
    let mut segments = Vec::new();
    if is_2d {
        let corners = [
            Vec3::new(-0.9, -0.55, 0.0),
            Vec3::new(0.9, -0.55, 0.0),
            Vec3::new(0.9, 0.55, 0.0),
            Vec3::new(-0.9, 0.55, 0.0),
        ];
        for index in 0..4 {
            segments.push([
                world.transform_point(corners[index]),
                world.transform_point(corners[(index + 1) % 4]),
            ]);
        }
        segments.push([
            world.transform_point(Vec3::new(-0.9, 0.0, 0.0)),
            world.transform_point(Vec3::new(0.9, 0.0, 0.0)),
        ]);
    } else {
        let apex = world.translation;
        let near = 0.35_f32;
        let far = 1.6_f32;
        let half_width = 0.55_f32;
        let half_height = 0.35_f32;
        let far_corners = [
            Vec3::new(-half_width, -half_height, -far),
            Vec3::new(half_width, -half_height, -far),
            Vec3::new(half_width, half_height, -far),
            Vec3::new(-half_width, half_height, -far),
        ];
        let near_scale = near / far;
        let near_corners = far_corners
            .map(|corner| Vec3::new(corner.x * near_scale, corner.y * near_scale, -near));
        for corner in far_corners {
            segments.push([apex, world.transform_point(corner)]);
        }
        for index in 0..4 {
            segments.push([
                world.transform_point(far_corners[index]),
                world.transform_point(far_corners[(index + 1) % 4]),
            ]);
            segments.push([
                world.transform_point(near_corners[index]),
                world.transform_point(near_corners[(index + 1) % 4]),
            ]);
            segments.push([
                world.transform_point(near_corners[index]),
                world.transform_point(far_corners[index]),
            ]);
        }
    }
    push_wire(items, view, segments, color, width);
    push_label(
        items,
        view,
        world.translation,
        EVec2::new(12.0, 10.0),
        if is_2d { "Camera2d" } else { "Camera3d" },
        tint(color, 225),
        10.5,
        Align2::LEFT_TOP,
        true,
        None,
    );
}

fn point_light_items(
    view: &CameraView,
    world: Transform,
    light: &PointLightData,
    selected: bool,
    items: &mut Vec<RenderItem>,
) {
    let color = if selected {
        theme::SELECTION
    } else {
        ensure_visible(widgets::color32(light.color))
    };
    push_dot(items, view, world.translation, 4.0, color);
    push_wire(
        items,
        view,
        circle_xz_segments(world.translation, light.range.abs().clamp(0.05, 30.0), 40),
        tint(color, 65),
        1.0,
    );
    push_label(
        items,
        view,
        world.translation,
        EVec2::new(10.0, -10.0),
        "PointLight",
        tint(color, 225),
        10.0,
        Align2::LEFT_BOTTOM,
        true,
        None,
    );
}

fn directional_light_items(
    view: &CameraView,
    world: Transform,
    light: &DirectionalLightData,
    selected: bool,
    items: &mut Vec<RenderItem>,
) {
    let color = if selected {
        theme::SELECTION
    } else {
        ensure_visible(widgets::color32(light.color))
    };
    push_sun(items, view, world.translation, color);
    let mut direction = world
        .transform_direction(Vec3::new(0.0, 0.0, -1.0))
        .normalized_or_zero();
    if direction.length_squared() < 0.5 {
        direction = Vec3::new(0.0, -1.0, 0.0);
    }
    let tip = world.translation + direction * 2.2;
    let mut side = direction.cross(Vec3::Y).normalized_or_zero();
    if side.length_squared() < 0.5 {
        side = Vec3::X;
    }
    let segments = vec![
        [world.translation, tip],
        [tip, tip - direction * 0.35 + side * 0.16],
        [tip, tip - direction * 0.35 - side * 0.16],
    ];
    push_wire(items, view, segments, tint(color, 150), 1.2);
    push_label(
        items,
        view,
        world.translation,
        EVec2::new(14.0, -12.0),
        "DirectionalLight",
        tint(color, 225),
        10.0,
        Align2::LEFT_BOTTOM,
        true,
        None,
    );
}

// ---------------------------------------------------------------------------
// Item construction helpers
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn push_label(
    items: &mut Vec<RenderItem>,
    view: &CameraView,
    world: Vec3,
    offset: EVec2,
    text: impl Into<String>,
    color: Color32,
    size: f32,
    align: Align2,
    background: bool,
    depth_override: Option<f32>,
) {
    let depth = match depth_override {
        Some(depth) => depth,
        None => {
            let depth = view.depth(world);
            if !depth.is_finite() || depth <= NEAR_PLANE {
                return;
            }
            depth
        }
    };
    items.push(RenderItem {
        depth,
        kind: ItemKind::Label {
            world,
            offset,
            text: text.into(),
            color,
            size,
            align,
            background,
        },
    });
}

fn push_wire(
    items: &mut Vec<RenderItem>,
    view: &CameraView,
    segments: Vec<[Vec3; 2]>,
    color: Color32,
    width: f32,
) {
    if segments.is_empty() {
        return;
    }
    let points = segments.iter().flat_map(|segment| segment.iter().copied());
    let Some(depth) = representative_depth(view, points) else {
        return;
    };
    items.push(RenderItem {
        depth,
        kind: ItemKind::Wire {
            segments,
            color,
            width,
        },
    });
}

fn push_fill(
    items: &mut Vec<RenderItem>,
    view: &CameraView,
    points: Vec<Vec3>,
    fill: Color32,
    stroke: Color32,
    width: f32,
) {
    if points.len() < 3 {
        return;
    }
    let Some(depth) = representative_depth(view, points.iter().copied()) else {
        return;
    };
    items.push(RenderItem {
        depth,
        kind: ItemKind::Fill {
            points,
            fill,
            stroke,
            width,
        },
    });
}

fn push_dot(
    items: &mut Vec<RenderItem>,
    view: &CameraView,
    world: Vec3,
    radius: f32,
    color: Color32,
) {
    let depth = view.depth(world);
    if !depth.is_finite() || depth <= NEAR_PLANE {
        return;
    }
    items.push(RenderItem {
        depth,
        kind: ItemKind::Dot {
            world,
            radius,
            color,
        },
    });
}

fn push_sun(items: &mut Vec<RenderItem>, view: &CameraView, world: Vec3, color: Color32) {
    let depth = view.depth(world);
    if !depth.is_finite() || depth <= NEAR_PLANE {
        return;
    }
    items.push(RenderItem {
        depth,
        kind: ItemKind::Sun { world, color },
    });
}

fn push_lock(items: &mut Vec<RenderItem>, view: &CameraView, world: Vec3, color: Color32) {
    if view.project(world).is_none() {
        return;
    }
    items.push(RenderItem {
        // Locks are always readable, even when the entity is behind geometry.
        depth: -0.7,
        kind: ItemKind::Lock { world, color },
    });
}

fn push_screen_ring(
    items: &mut Vec<RenderItem>,
    view: &CameraView,
    world: Vec3,
    radius: f32,
    color: Color32,
    width: f32,
) {
    if view.project(world).is_none() {
        return;
    }
    items.push(RenderItem {
        depth: -0.55,
        kind: ItemKind::ScreenRing {
            world,
            radius,
            color,
            width,
        },
    });
}

fn representative_depth(view: &CameraView, points: impl Iterator<Item = Vec3>) -> Option<f32> {
    let mut sum = 0.0_f32;
    let mut count = 0_u32;
    for point in points {
        let depth = view.depth(point);
        if depth.is_finite() && depth > 0.0 {
            sum += depth;
            count += 1;
        }
    }
    if count == 0 {
        None
    } else {
        Some(sum / count as f32)
    }
}

fn draw_items(painter: &egui::Painter, view: &CameraView, items: &[RenderItem]) {
    let clip = painter.clip_rect();
    let mut placed_labels: Vec<Rect> = Vec::new();
    for item in items {
        match &item.kind {
            ItemKind::Wire {
                segments,
                color,
                width,
            } => {
                let stroke = Stroke::new(*width, *color);
                for [a, b] in segments {
                    if let Some([start, end]) = view.segment(*a, *b) {
                        painter.line_segment([start, end], stroke);
                    }
                }
            }
            ItemKind::Fill {
                points,
                fill,
                stroke,
                width,
            } => {
                let projected = points
                    .iter()
                    .map(|point| view.project(*point).map(|projected| projected.pos))
                    .collect::<Option<Vec<Pos2>>>();
                if let Some(projected) = projected {
                    painter.add(egui::Shape::convex_polygon(
                        projected,
                        *fill,
                        Stroke::new(*width, *stroke),
                    ));
                }
            }
            ItemKind::Label {
                world,
                offset,
                text,
                color,
                size,
                align,
                background,
            } => {
                let Some(projected) = view.project(*world) else {
                    continue;
                };
                let galley =
                    painter.layout_no_wrap(text.clone(), FontId::proportional(*size), *color);
                let size = galley.size();
                let margin = 5.0;
                let base = projected.pos + *offset;
                let base = base.clamp(
                    clip.left_top() + egui::vec2(margin, margin),
                    (clip.right_bottom() - size - egui::vec2(margin, margin))
                        .max(clip.left_top() + egui::vec2(margin, margin)),
                );
                let label_rect = align.anchor_size(base, size);
                // Keep labels inside the viewport and nudge them apart instead
                // of letting long scene names collide with glyphs/each other.
                let candidates = [
                    egui::vec2(0.0, 0.0),
                    egui::vec2(0.0, 14.0),
                    egui::vec2(0.0, -14.0),
                    egui::vec2(14.0, 0.0),
                    egui::vec2(-14.0, 0.0),
                    egui::vec2(0.0, 28.0),
                ];
                let mut chosen = None;
                for delta in candidates {
                    let mut candidate = label_rect.translate(delta);
                    let shift = egui::vec2(
                        (clip.left() + margin - candidate.left()).max(0.0)
                            - (candidate.right() - clip.right() + margin).max(0.0),
                        (clip.top() + margin - candidate.top()).max(0.0)
                            - (candidate.bottom() - clip.bottom() + margin).max(0.0),
                    );
                    candidate = candidate.translate(shift);
                    let overlaps = placed_labels
                        .iter()
                        .any(|placed| placed.expand2(egui::vec2(3.0, 2.0)).intersects(candidate));
                    if !overlaps {
                        chosen = Some(candidate);
                        break;
                    }
                }
                let Some(label_rect) = chosen else {
                    continue;
                };
                placed_labels.push(label_rect);
                if *background {
                    painter.rect_filled(
                        label_rect.expand2(egui::vec2(4.0, 2.0)),
                        3.0,
                        Color32::from_black_alpha(170),
                    );
                }
                painter.galley(label_rect.min, galley, *color);
            }
            ItemKind::Dot {
                world,
                radius,
                color,
            } => {
                if let Some(projected) = view.project(*world) {
                    painter.circle_filled(projected.pos, *radius, *color);
                }
            }
            ItemKind::Sun { world, color } => {
                if let Some(projected) = view.project(*world) {
                    draw_sun_glyph(painter, projected.pos, *color);
                }
            }
            ItemKind::Lock { world, color } => {
                if let Some(projected) = view.project(*world) {
                    draw_lock_glyph(painter, projected.pos + egui::vec2(10.0, 6.0), *color);
                }
            }
            ItemKind::ScreenRing {
                world,
                radius,
                color,
                width,
            } => {
                if let Some(projected) = view.project(*world) {
                    painter.circle_stroke(projected.pos, *radius, Stroke::new(*width, *color));
                }
            }
        }
    }
}

fn draw_sun_glyph(painter: &egui::Painter, center: Pos2, color: Color32) {
    painter.circle_stroke(center, 5.0, Stroke::new(1.4_f32, color));
    painter.circle_filled(center, 1.8, color);
    for index in 0..8 {
        let angle = index as f32 / 8.0 * RADIANS;
        let direction = egui::vec2(angle.cos(), angle.sin());
        painter.line_segment(
            [center + direction * 7.0, center + direction * 11.0],
            Stroke::new(1.2_f32, color),
        );
    }
}

fn draw_lock_glyph(painter: &egui::Painter, center: Pos2, color: Color32) {
    let body = Rect::from_center_size(center + egui::vec2(0.0, 3.0), egui::vec2(9.0, 6.0));
    painter.rect_stroke(body, 2.0, Stroke::new(1.2_f32, color), StrokeKind::Middle);
    let mut shackle = Vec::with_capacity(9);
    for index in 0..=8 {
        let angle = std::f32::consts::PI + index as f32 / 8.0 * std::f32::consts::PI;
        shackle.push(
            center + egui::vec2(angle.cos() * 3.2, angle.sin() * 3.2) + egui::vec2(0.0, -1.0),
        );
    }
    painter.add(egui::Shape::line(shackle, Stroke::new(1.2_f32, color)));
}

// ---------------------------------------------------------------------------
// Geometry helpers
// ---------------------------------------------------------------------------

fn tint(color: Color32, alpha: u8) -> Color32 {
    let [red, green, blue, _] = color.to_srgba_unmultiplied();
    Color32::from_rgba_unmultiplied(red, green, blue, alpha)
}

fn ensure_visible(color: Color32) -> Color32 {
    let [red, green, blue, alpha] = color.to_srgba_unmultiplied();
    let luminance = 0.2126 * red as f32 + 0.7152 * green as f32 + 0.0722 * blue as f32;
    if luminance >= 70.0 {
        return color;
    }
    let amount = ((70.0 - luminance) / 255.0).clamp(0.0, 0.45);
    let mix = |channel: u8, target: u8| {
        (channel as f32 * (1.0 - amount) + target as f32 * amount)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Color32::from_rgba_unmultiplied(mix(red, 220), mix(green, 224), mix(blue, 235), alpha)
}

fn sprite_size(sprite: &SpriteData) -> (f32, f32) {
    match sprite.custom_size {
        Some(size) => (size.x.abs().max(0.02), size.y.abs().max(0.02)),
        None => (1.0, 1.0),
    }
}

fn text_size(text: &Text2dData) -> (f32, f32) {
    let font = text.font_size.abs().max(1.0);
    let characters = text.text.chars().count().max(1) as f32;
    ((characters * font * 0.55).max(font), font * 1.4)
}

fn sprite_corners(width: f32, height: f32) -> [Vec3; 4] {
    [
        Vec3::new(-width * 0.5, -height * 0.5, 0.0),
        Vec3::new(width * 0.5, -height * 0.5, 0.0),
        Vec3::new(width * 0.5, height * 0.5, 0.0),
        Vec3::new(-width * 0.5, height * 0.5, 0.0),
    ]
}

fn local_box_corners(half: Vec3) -> [Vec3; 8] {
    let h = Vec3::new(
        half.x.abs().max(0.001),
        half.y.abs().max(0.001),
        half.z.abs().max(0.001),
    );
    [
        Vec3::new(-h.x, -h.y, -h.z),
        Vec3::new(h.x, -h.y, -h.z),
        Vec3::new(h.x, h.y, -h.z),
        Vec3::new(-h.x, h.y, -h.z),
        Vec3::new(-h.x, -h.y, h.z),
        Vec3::new(h.x, -h.y, h.z),
        Vec3::new(h.x, h.y, h.z),
        Vec3::new(-h.x, h.y, h.z),
    ]
}

fn box_segments(world: Transform, half: Vec3) -> Vec<[Vec3; 2]> {
    let corners = local_box_corners(half).map(|corner| world.transform_point(corner));
    const EDGES: [(usize, usize); 12] = [
        (0, 1),
        (1, 2),
        (2, 3),
        (3, 0),
        (4, 5),
        (5, 6),
        (6, 7),
        (7, 4),
        (0, 4),
        (1, 5),
        (2, 6),
        (3, 7),
    ];
    EDGES
        .iter()
        .map(|(start, end)| [corners[*start], corners[*end]])
        .collect()
}

fn ring_segments(world: Transform, radius: f32, y: f32, count: usize) -> Vec<[Vec3; 2]> {
    let radius = radius.abs().max(0.01);
    let count = count.max(3);
    let mut segments = Vec::with_capacity(count);
    let mut previous: Option<Vec3> = None;
    for index in 0..=count {
        let angle = index as f32 / count as f32 * RADIANS;
        let point = world.transform_point(Vec3::new(angle.cos() * radius, y, angle.sin() * radius));
        if let Some(previous) = previous {
            segments.push([previous, point]);
        }
        previous = Some(point);
    }
    segments
}

fn circle_xz_segments(center: Vec3, radius: f32, count: usize) -> Vec<[Vec3; 2]> {
    let radius = radius.abs().clamp(0.05, 30.0);
    let count = count.max(3);
    let mut segments = Vec::with_capacity(count);
    let mut previous: Option<Vec3> = None;
    for index in 0..=count {
        let angle = index as f32 / count as f32 * RADIANS;
        let point = center + Vec3::new(angle.cos() * radius, 0.0, angle.sin() * radius);
        if let Some(previous) = previous {
            segments.push([previous, point]);
        }
        previous = Some(point);
    }
    segments
}

fn primitive_segments(shape: &PrimitiveShape, world: Transform) -> Vec<[Vec3; 2]> {
    match shape {
        PrimitiveShape::Cuboid { size } => box_segments(world, *size * 0.5),
        PrimitiveShape::Sphere { radius } => {
            let radius = radius.abs().max(0.01);
            let mut segments = Vec::with_capacity(48);
            for axis in 0..3 {
                let mut previous: Option<Vec3> = None;
                for index in 0..=16 {
                    let angle = index as f32 / 16.0 * RADIANS;
                    let (sin, cos) = angle.sin_cos();
                    let local = match axis {
                        0 => Vec3::new(cos * radius, sin * radius, 0.0),
                        1 => Vec3::new(0.0, cos * radius, sin * radius),
                        _ => Vec3::new(cos * radius, 0.0, sin * radius),
                    };
                    let point = world.transform_point(local);
                    if let Some(previous) = previous {
                        segments.push([previous, point]);
                    }
                    previous = Some(point);
                }
            }
            // Two latitude rings turn the three great circles into a readable globe.
            for latitude in [-0.55_f32, 0.55] {
                let ring_radius = radius * (1.0 - latitude * latitude).sqrt();
                let mut previous: Option<Vec3> = None;
                for index in 0..=16 {
                    let angle = index as f32 / 16.0 * RADIANS;
                    let (sin, cos) = angle.sin_cos();
                    let point = world.transform_point(Vec3::new(
                        cos * ring_radius,
                        latitude * radius,
                        sin * ring_radius,
                    ));
                    if let Some(previous) = previous {
                        segments.push([previous, point]);
                    }
                    previous = Some(point);
                }
            }
            segments
        }
        PrimitiveShape::Plane { size } => {
            let half_x = size.x.abs().max(0.005) * 0.5;
            let half_z = size.y.abs().max(0.005) * 0.5;
            let corners = [
                Vec3::new(-half_x, 0.0, -half_z),
                Vec3::new(half_x, 0.0, -half_z),
                Vec3::new(half_x, 0.0, half_z),
                Vec3::new(-half_x, 0.0, half_z),
            ]
            .map(|corner| world.transform_point(corner));
            let mut segments = Vec::with_capacity(4);
            for index in 0..4 {
                segments.push([corners[index], corners[(index + 1) % 4]]);
            }
            segments
        }
        PrimitiveShape::Cylinder { radius, height } => {
            let radius = radius.abs().max(0.01);
            let half_height = height.abs().max(0.01) * 0.5;
            let mut segments = ring_segments(world, radius, -half_height, 16);
            segments.extend(ring_segments(world, radius, half_height, 16));
            for index in 0..4 {
                let angle = index as f32 / 4.0 * RADIANS;
                let (sin, cos) = angle.sin_cos();
                segments.push([
                    world.transform_point(Vec3::new(cos * radius, -half_height, sin * radius)),
                    world.transform_point(Vec3::new(cos * radius, half_height, sin * radius)),
                ]);
            }
            segments
        }
        PrimitiveShape::Capsule { radius, length } => {
            let radius = radius.abs().max(0.01);
            let half_height = length.abs().max(0.0) * 0.5;
            let mut segments = ring_segments(world, radius, -half_height, 16);
            segments.extend(ring_segments(world, radius, half_height, 16));
            for index in 0..4 {
                let angle = index as f32 / 4.0 * RADIANS;
                let (sin, cos) = angle.sin_cos();
                segments.push([
                    world.transform_point(Vec3::new(cos * radius, -half_height, sin * radius)),
                    world.transform_point(Vec3::new(cos * radius, half_height, sin * radius)),
                ]);
            }
            for side in [-1.0_f32, 1.0] {
                for plane in 0..2 {
                    let mut previous: Option<Vec3> = None;
                    for index in 0..=8 {
                        let angle = index as f32 / 8.0 * std::f32::consts::PI;
                        let (sin, cos) = angle.sin_cos();
                        let local = if plane == 0 {
                            Vec3::new(0.0, side * (half_height + cos * radius), sin * radius)
                        } else {
                            Vec3::new(sin * radius, side * (half_height + cos * radius), 0.0)
                        };
                        let point = world.transform_point(local);
                        if let Some(previous) = previous {
                            segments.push([previous, point]);
                        }
                        previous = Some(point);
                    }
                }
            }
            segments
        }
    }
}

fn short_asset_name(path: &str) -> String {
    path.rsplit('/').next().unwrap_or(path).to_string()
}

fn truncate(text: &str, max_characters: usize) -> String {
    let flattened = text.replace(['\n', '\r'], " ");
    if flattened.chars().count() <= max_characters {
        flattened
    } else {
        let mut result: String = flattened
            .chars()
            .take(max_characters.saturating_sub(1))
            .collect();
        result.push('\u{2026}');
        result
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_forge_core::{Mesh3dData, Vec2 as FVec2};

    fn test_rect() -> Rect {
        Rect::from_min_size(Pos2::new(10.0, 20.0), EVec2::new(800.0, 600.0))
    }

    fn add_mesh(doc: &mut SceneDoc, name: &str, translation: Vec3) -> EntityId {
        let id = doc.add_entity(name, None);
        if let Some(node) = doc.entity_mut(id) {
            node.transform.translation = translation;
        }
        doc.add_component(id, ComponentData::Mesh3d(Mesh3dData::default()));
        id
    }

    fn mesh_doc() -> SceneDoc {
        let mut doc = SceneDoc::new("Viewport test");
        add_mesh(&mut doc, "Left", Vec3::new(-3.0, 0.0, 0.0));
        add_mesh(&mut doc, "Right", Vec3::new(3.0, 0.0, 0.0));
        doc
    }

    #[test]
    fn camera_basis_and_projection_centering() {
        let rect = test_rect();
        let camera = OrbitCamera::default();
        let view = CameraView::new(&camera, rect);
        assert!((view.eye - camera.eye()).length() < 1e-4);
        assert!((view.forward.length() - 1.0).abs() < 1e-4);
        assert!(view.forward.dot(view.right).abs() < 1e-4);
        assert!(view.forward.dot(view.up).abs() < 1e-4);
        assert!(view.right.dot(view.up).abs() < 1e-4);
        assert!(view.eye.y > 0.0, "default camera sits above the ground");

        let center = view.project(camera.target).expect("target projects");
        assert!(center.pos.distance(rect.center()) < 0.01);
        assert!((center.depth - camera.distance).abs() < 0.01);

        let right = view
            .project(camera.target + view.right * 2.0)
            .expect("right point projects");
        assert!(right.pos.x > rect.center().x);
        let up = view
            .project(camera.target + view.up * 2.0)
            .expect("up point projects");
        assert!(up.pos.y < rect.center().y);
    }

    #[test]
    fn near_plane_and_screen_clipping() {
        let rect = test_rect();
        let camera = OrbitCamera {
            yaw_deg: 0.0,
            pitch_deg: 0.0,
            distance: 10.0,
            target: Vec3::ZERO,
            fov_deg: 45.0,
        };
        let view = CameraView::new(&camera, rect);
        // Behind the camera.
        assert!(view.project(Vec3::new(0.0, 0.0, 25.0)).is_none());
        assert!(view
            .segment(Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 25.0))
            .is_some());
        assert!(view
            .segment(Vec3::new(0.0, 0.0, 15.0), Vec3::new(0.0, 0.0, 25.0))
            .is_none());

        // A segment crossing the whole screen is clipped to the viewport.
        let clipped = view
            .segment(Vec3::new(-500.0, 0.0, -5.0), Vec3::new(500.0, 0.0, -5.0))
            .expect("wide segment clips");
        let padded = rect.expand(0.5);
        assert!(padded.contains(clipped[0]));
        assert!(padded.contains(clipped[1]));
        assert!(clipped[1].x > clipped[0].x);
    }

    #[test]
    fn ray_plane_intersection_guards() {
        let rect = test_rect();
        let camera = OrbitCamera::default();
        let view = CameraView::new(&camera, rect);
        let hit = intersect_plane_y(&view.ray(rect.center()), 0.0).expect("center ray hits ground");
        assert!(hit.distance(camera.target) < 0.05);

        let up = Ray {
            origin: Vec3::new(0.0, 5.0, 0.0),
            dir: Vec3::new(0.0, 1.0, 0.0),
        };
        assert!(intersect_plane_y(&up, 0.0).is_none());
        let down = Ray {
            origin: Vec3::new(0.0, 5.0, 0.0),
            dir: Vec3::new(0.0, -1.0, 0.0),
        };
        assert!(intersect_plane_y(&down, 0.0).is_some());
        let parallel = Ray {
            origin: Vec3::new(0.0, 5.0, 0.0),
            dir: Vec3::new(1.0, 0.0, 0.0),
        };
        assert!(intersect_plane_y(&parallel, 0.0).is_none());

        let slanted = Ray {
            origin: Vec3::new(1.0, 5.0, 2.0),
            dir: Vec3::new(0.0, -1.0, 0.0),
        };
        let hit = intersect_plane_y(&slanted, 3.0).expect("higher plane hit");
        assert!(hit.distance(Vec3::new(1.0, 3.0, 2.0)) < 1e-5);
    }

    #[test]
    fn picking_uses_screen_distance_and_nearest_depth() {
        let rect = test_rect();
        let camera = OrbitCamera::default();
        let view = CameraView::new(&camera, rect);

        let mut doc = SceneDoc::new("Pick");
        let near_entity = add_mesh(&mut doc, "Near", Vec3::ZERO);
        let far_entity = add_mesh(&mut doc, "Far", Vec3::new(2.0, 0.0, 0.0));

        let center = view.project(Vec3::ZERO).expect("origin projects").pos;
        assert_eq!(
            pick_entity(&view, &doc, center, PICK_RADIUS),
            Some(near_entity)
        );
        assert_eq!(
            pick_entity(&view, &doc, center + EVec2::new(200.0, 0.0), PICK_RADIUS),
            None
        );

        // Two entities on the same view ray: the nearer one wins.
        let near_position = view.eye + view.forward * 4.0;
        let far_position = view.eye + view.forward * 9.0;
        if let Some(node) = doc.entity_mut(near_entity) {
            node.transform.translation = near_position;
        }
        if let Some(node) = doc.entity_mut(far_entity) {
            node.transform.translation = far_position;
        }
        let same_screen = view.project(near_position).expect("near projects").pos;
        let far_screen = view.project(far_position).expect("far projects").pos;
        assert!(same_screen.distance(far_screen) < 0.01);
        assert_eq!(
            pick_entity(&view, &doc, same_screen, PICK_RADIUS),
            Some(near_entity)
        );
    }

    #[test]
    fn picking_skips_hidden_entities() {
        let rect = test_rect();
        let camera = OrbitCamera::default();
        let view = CameraView::new(&camera, rect);
        let mut doc = SceneDoc::new("Hidden");
        let entity = doc.add_entity("Hidden", None);
        let center = view.project(Vec3::ZERO).expect("origin projects").pos;
        assert_eq!(pick_entity(&view, &doc, center, PICK_RADIUS), Some(entity));

        doc.add_component(entity, ComponentData::Visibility(VisibilityMode::Hidden));
        assert_eq!(pick_entity(&view, &doc, center, PICK_RADIUS), None);
    }

    #[test]
    fn hidden_state_is_inherited_from_parents() {
        let mut doc = SceneDoc::new("Hidden parent");
        let parent = doc.add_entity("Parent", None);
        let child = doc.add_entity("Child", Some(parent));
        assert!(!effective_hidden(&doc, child));
        doc.add_component(parent, ComponentData::Visibility(VisibilityMode::Hidden));
        assert!(effective_hidden(&doc, child));
    }

    #[test]
    fn fit_camera_frames_the_scene() {
        let rect = test_rect();
        let doc = mesh_doc();
        let mut camera = OrbitCamera::default();
        fit_camera(&mut camera, &doc, rect.width() / rect.height());
        assert!(camera.target.x.abs() < 0.01);
        assert!(camera.target.y.abs() < 0.01);
        assert!(camera.distance > 6.0);
        assert!(camera.distance <= MAX_DISTANCE);
        assert!(camera.eye().is_finite());

        let mut empty_camera = OrbitCamera::default();
        let before = empty_camera.distance;
        fit_camera(&mut empty_camera, &SceneDoc::new("Empty"), 1.6);
        assert!((empty_camera.distance - before).abs() < 1e-3);
    }

    #[test]
    fn snap_and_parent_inverse_helpers() {
        assert!((snap_value(1.24, 1.0) - 1.0).abs() < 1e-5);
        assert!((snap_value(-0.6, 1.0) + 1.0).abs() < 1e-5);
        assert!((snap_value(2.4, 0.0) - 2.4).abs() < 1e-5);
        assert!((snap_value(f32::NAN, 1.0)).is_nan());

        let parent = Transform::from_xyz(10.0, 2.0, -3.0)
            .with_rotation(Vec3::new(0.0, 0.0, 90.0))
            .with_scale(Vec3::new(2.0, 2.0, 2.0));
        let local = Vec3::new(1.5, -0.5, 4.0);
        let world = parent.transform_point(local);
        let round_trip = world_to_local(parent, world);
        assert!((round_trip - local).length() < 1e-4, "{round_trip:?}");
    }

    #[test]
    fn orbit_and_zoom_are_clamped() {
        let mut camera = OrbitCamera::default();
        camera.orbit(EVec2::new(10_000.0, 10_000.0));
        assert!(camera.yaw_deg >= -180.0 && camera.yaw_deg <= 180.0);
        assert!((camera.pitch_deg + MAX_PITCH).abs() < 1e-4);
        camera.orbit(EVec2::new(0.0, -100_000.0));
        assert!((camera.pitch_deg - MAX_PITCH).abs() < 1e-4);

        for _ in 0..50 {
            camera.zoom_by(1000.0);
        }
        assert!((camera.distance - MIN_DISTANCE).abs() < 1e-4);
        for _ in 0..80 {
            camera.zoom_by(-1000.0);
        }
        assert!((camera.distance - MAX_DISTANCE).abs() < 1e-4);
    }

    #[test]
    fn primitive_wireframes_are_finite_and_non_empty() {
        let world = Transform::IDENTITY;
        let cases = [
            PrimitiveShape::Cuboid { size: Vec3::ONE },
            PrimitiveShape::Sphere { radius: 1.0 },
            PrimitiveShape::Plane {
                size: FVec2::new(2.0, 4.0),
            },
            PrimitiveShape::Cylinder {
                radius: 0.5,
                height: 2.0,
            },
            PrimitiveShape::Capsule {
                radius: 0.4,
                length: 1.2,
            },
        ];
        for shape in cases {
            let segments = primitive_segments(&shape, world);
            assert!(!segments.is_empty(), "{shape:?} draws nothing");
            assert!(segments
                .iter()
                .all(|segment| segment[0].is_finite() && segment[1].is_finite()));
        }
        assert_eq!(box_segments(world, Vec3::ONE).len(), 12);
        // Degenerate sizes are sanitized instead of panicking.
        let degenerate = primitive_segments(&PrimitiveShape::Sphere { radius: 0.0 }, world);
        assert!(!degenerate.is_empty());
    }

    #[test]
    fn ground_drag_round_trip_creates_one_undo_entry() {
        use bevy_forge_core::Session;

        let mut doc = SceneDoc::new("Drag");
        let id = add_mesh(&mut doc, "Cube", Vec3::new(1.0, 0.0, 2.0));
        let mut session = Session::new(doc);
        let before = session.doc().clone();

        // Mirror the viewport drag path: snap the world XZ, convert through the
        // parent transform, then commit the snapshot taken on drag start.
        let parent = session.doc().parent_world_transform(id);
        let world = session.doc().world_transform(id).expect("entity exists");
        let target = Vec3::new(
            snap_value(world.translation.x + 1.4, 1.0),
            world.translation.y,
            snap_value(world.translation.z - 0.7, 1.0),
        );
        let local = world_to_local(parent, target);
        if let Some(node) = session.doc_mut().entity_mut(id) {
            node.transform.translation = local;
        }
        session.commit(before, "Move entity");

        assert_eq!(session.undo_label(), Some("Move entity"));
        let moved = session.doc().entity(id).expect("entity exists");
        assert!((moved.transform.translation.x - 2.0).abs() < 1e-4);
        assert!((moved.transform.translation.z - 1.0).abs() < 1e-4);

        assert_eq!(session.undo().as_deref(), Some("Move entity"));
        let restored = session.doc().entity(id).expect("entity exists");
        assert!((restored.transform.translation - Vec3::new(1.0, 0.0, 2.0)).length() < 1e-5);
        assert!(!session.can_undo(), "a drag produces exactly one entry");
    }
}
