//! 2D viewport: grid, textured sprites, selection, pan/zoom and translate gizmo.
//!
//! The viewport is a pure egui canvas: a world/screen camera around a pan/zoom
//! centre, a grid, textured sprites drawn from the lazily loaded [`TextureCache`],
//! markers for non-visual components, click selection, drag-to-move, a constant
//! screen-space X/Y translate gizmo and asset drag-and-drop.
//!
//! Scene mutations only happen through [`Session::edit`](bevy_forge_core::Session)
//! (asset drops) or a snapshot plus [`Session::commit`](bevy_forge_core::Session)
//! (drags), so one gesture is always exactly one undo entry. Pan/zoom/fit only
//! change [`Camera2dState`].

use std::collections::HashMap;
use std::path::Path;

use bevy_forge_core::math::{quat_from_euler_deg, quat_normalize, quat_rotate_vec3};
use bevy_forge_core::{
    Bounds2, ComponentData, EntityId, Project, SceneDoc, SpriteData, Text2dData, Transform, Vec2,
    Vec3,
};
use egui::{
    pos2, vec2, Align2, Color32, CursorIcon, FontId, Key, Modifiers, Pos2, Rect, Sense, Stroke,
    StrokeKind, TextureHandle, Ui,
};

use crate::action::Action;
use crate::state::{AssetDragPayload, EditorContext, Selection};
use crate::texture_cache::TextureCache;
use crate::{theme, widgets};

/// Default camera zoom, also used as the 100% reference in the toolbar.
pub const DEFAULT_ZOOM: f32 = 64.0;
/// Smallest interactive zoom in pixels per world unit.
pub const ZOOM_MIN: f32 = 2.0;
/// Largest zoom in pixels per world unit.
pub const ZOOM_MAX: f32 = 1024.0;
/// Fit may zoom further out than [`ZOOM_MIN`] so pixel-scale demo scenes (a
/// 960x540 backdrop is wider than the whole viewport at 2 px/unit) can actually
/// be framed. Once the user zooms back above [`ZOOM_MIN`] the regular limit
/// applies again.
pub const FIT_ZOOM_MIN: f32 = 0.05;
/// Empty space left around fitted content.
const FIT_PADDING: f32 = 40.0;
/// Screen-space length of the translate gizmo arrows.
const GIZMO_LEN: f32 = 58.0;
/// Gap between the gizmo centre and the arrow shafts.
const GIZMO_GAP: f32 = 13.0;
/// Picking radius for camera/light/custom component markers.
const MARKER_HIT_RADIUS: f32 = 14.0;
/// Number of screen cells used per axis for a missing-texture checker.
const CHECKER_CELLS: usize = 22;

#[derive(Clone, Debug)]
pub struct Camera2dState {
    /// World-space position at the center of the viewport.
    pub center: Vec2,
    /// Pixels per world unit.
    pub zoom: f32,
}

impl Default for Camera2dState {
    fn default() -> Self {
        Self {
            center: Vec2::ZERO,
            zoom: DEFAULT_ZOOM,
        }
    }
}

impl Camera2dState {
    /// Zoom as a percentage of [`DEFAULT_ZOOM`], shown in the toolbar.
    pub fn zoom_percent(&self) -> f32 {
        if self.zoom.is_finite() {
            self.zoom / DEFAULT_ZOOM * 100.0
        } else {
            100.0
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    Select,
    #[default]
    Move,
}

impl Tool {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Select => "Select",
            Self::Move => "Move",
        }
    }
}

/// Which part of the translate gizmo is hovered or being dragged.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GizmoHandle {
    #[default]
    None,
    /// Centre handle: free XY movement.
    Free,
    X,
    Y,
}

impl GizmoHandle {
    pub const fn axis_label(self) -> Option<&'static str> {
        match self {
            Self::X => Some("X"),
            Self::Y => Some("Y"),
            Self::Free => Some("XY"),
            Self::None => None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Interaction {
    #[default]
    Idle,
    Pan,
    Move,
    Gizmo,
    Marquee,
}

pub struct Viewport2dState {
    pub camera: Camera2dState,
    pub dragging: Option<EntityId>,
    pub drag_before: Option<SceneDoc>,
    pub marquee: Option<egui::Pos2>,
    pub show_help: bool,
    pub tool: Tool,
    pub interaction: Interaction,
    /// Gizmo handle held for the current (or last) gizmo drag.
    pub gizmo_handle: GizmoHandle,
    /// Handle under the cursor this frame.
    pub hover_gizmo: GizmoHandle,
    pub drag_start_pointer: Option<egui::Pos2>,
    pub drag_start_world: Option<Vec2>,
    /// Entities moved by the active drag (top level of the selection only).
    pub drag_ids: Vec<EntityId>,
    /// Zoom factor requested by the toolbar and applied once the canvas is known.
    pub pending_zoom: Option<f32>,
    /// Identity of the scene the camera was last fitted to.
    pub last_scene: Option<String>,
    /// Set until the camera has been framed on the current scene.
    pub auto_fit: bool,
}

impl Default for Viewport2dState {
    fn default() -> Self {
        Self {
            camera: Camera2dState::default(),
            dragging: None,
            drag_before: None,
            marquee: None,
            show_help: true,
            tool: Tool::default(),
            interaction: Interaction::default(),
            gizmo_handle: GizmoHandle::default(),
            hover_gizmo: GizmoHandle::default(),
            drag_start_pointer: None,
            drag_start_world: None,
            drag_ids: Vec::new(),
            pending_zoom: None,
            last_scene: None,
            auto_fit: true,
        }
    }
}

impl std::fmt::Debug for Viewport2dState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Viewport2dState")
            .field("camera", &self.camera)
            .field("dragging", &self.dragging)
            .field("tool", &self.tool)
            .field("interaction", &self.interaction)
            .finish_non_exhaustive()
    }
}

// ---------------------------------------------------------------------------
// Camera math
// ---------------------------------------------------------------------------

/// Convert a world-space point to canvas pixels. World +Y points up, screen +Y
/// points down, so the y axis is flipped around the viewport center.
pub fn world_to_screen(world: Vec2, rect: Rect, camera: &Camera2dState) -> Pos2 {
    let center = rect.center();
    let zoom = safe_zoom(camera.zoom);
    pos2(
        center.x + (world.x - camera.center.x) * zoom,
        center.y - (world.y - camera.center.y) * zoom,
    )
}

/// Convert canvas pixels back to world units (inverse of [`world_to_screen`]).
pub fn screen_to_world(screen: Pos2, rect: Rect, camera: &Camera2dState) -> Vec2 {
    let center = rect.center();
    let zoom = safe_zoom(camera.zoom);
    Vec2::new(
        camera.center.x + (screen.x - center.x) / zoom,
        camera.center.y - (screen.y - center.y) / zoom,
    )
}

/// A finite, non-zero zoom value for rendering math. The camera is clamped by
/// [`zoom_at`]/[`fit_camera`]; this is only a last-resort guard.
fn safe_zoom(zoom: f32) -> f32 {
    if zoom.is_finite() && zoom.abs() > 1e-6 {
        zoom
    } else {
        DEFAULT_ZOOM
    }
}

/// Clamp a zoom value into the supported `2..=1024` px/unit range.
pub fn clamp_zoom(zoom: f32) -> f32 {
    if !zoom.is_finite() {
        DEFAULT_ZOOM
    } else {
        zoom.clamp(ZOOM_MIN, ZOOM_MAX)
    }
}

/// Clamp an interactive zoom, allowing the continuous range below [`ZOOM_MIN`]
/// once Fit has put the camera into an overview below the normal limit. This
/// avoids a jarring jump when the first wheel event after Fit would otherwise
/// snap straight back to 2 px/unit.
fn clamp_interactive(zoom: f32, current: f32) -> f32 {
    if !zoom.is_finite() {
        return safe_zoom(current);
    }
    let min = if current < ZOOM_MIN {
        FIT_ZOOM_MIN
    } else {
        ZOOM_MIN
    };
    zoom.clamp(min, ZOOM_MAX)
}

/// Zoom by `factor`, keeping the world point under `anchor` on the same pixel.
pub fn zoom_at(camera: &mut Camera2dState, anchor: Pos2, rect: Rect, factor: f32) {
    if !factor.is_finite() || factor <= 0.0 {
        return;
    }
    let target = camera.zoom * factor;
    set_zoom_at(camera, anchor, rect, target);
}

/// Set an absolute zoom, keeping the world point under `anchor` fixed.
pub fn set_zoom_at(camera: &mut Camera2dState, anchor: Pos2, rect: Rect, target_zoom: f32) {
    let world = screen_to_world(anchor, rect, camera);
    let zoom = clamp_interactive(target_zoom, camera.zoom);
    let center = rect.center();
    camera.zoom = zoom;
    let center_x = world.x - (anchor.x - center.x) / zoom;
    let center_y = world.y + (anchor.y - center.y) / zoom;
    if center_x.is_finite() && center_y.is_finite() {
        camera.center = Vec2::new(center_x, center_y);
    }
}

/// Translate the camera by a screen-space pan delta (content follows the mouse).
fn pan_camera(camera: &mut Camera2dState, screen_delta: egui::Vec2) {
    let zoom = safe_zoom(camera.zoom);
    let x = camera.center.x - screen_delta.x / zoom;
    let y = camera.center.y + screen_delta.y / zoom;
    if x.is_finite() && y.is_finite() {
        camera.center = Vec2::new(x, y);
    }
}

// ---------------------------------------------------------------------------
// Snapping / transform helpers
// ---------------------------------------------------------------------------

/// Round a scalar to the nearest multiple of `grid`. Values that cannot be
/// snapped (non-finite value or a zero/negative grid) pass through unchanged.
pub fn snap_scalar(value: f32, grid: f32) -> f32 {
    if value.is_finite() && grid.is_finite() && grid > 1e-6 {
        (value / grid).round() * grid
    } else {
        value
    }
}

/// Round both components of a world-space vector to the grid.
pub fn snap_vec2(value: Vec2, grid: f32) -> Vec2 {
    Vec2::new(snap_scalar(value.x, grid), snap_scalar(value.y, grid))
}

fn divide_scale(value: f32, scale: f32) -> f32 {
    if scale.is_finite() && scale.abs() > 1e-6 {
        value / scale
    } else {
        value
    }
}

/// Convert a world-space translation into the parent's local translation space.
///
/// Used by drags so a child follows the pointer correctly even when its parent is
/// rotated or scaled. Zero scales fall back to the raw offset instead of
/// producing infinities.
fn local_translation(parent: &Transform, world: Vec3) -> Vec3 {
    let q = quat_normalize(quat_from_euler_deg(parent.rotation));
    let inverse = [-q[0], -q[1], -q[2], q[3]];
    let relative = world - parent.translation;
    let unrotated = quat_rotate_vec3(inverse, relative);
    Vec3::new(
        divide_scale(unrotated.x, parent.scale.x),
        divide_scale(unrotated.y, parent.scale.y),
        divide_scale(unrotated.z, parent.scale.z),
    )
}

/// Top-level movable members of a selection.
///
/// When a parent and one of its descendants are both selected the parent is
/// dragged and the child follows it; moving both by the same world delta would
/// otherwise double the child's displacement. Locked entities are skipped.
fn drag_targets(doc: &SceneDoc, selection: &Selection) -> Vec<EntityId> {
    let movable: Vec<EntityId> = selection
        .ids()
        .filter(|id| doc.entity(*id).is_some_and(|node| !node.locked))
        .collect();
    movable
        .iter()
        .copied()
        .filter(|id| {
            !movable
                .iter()
                .any(|other| other != id && doc.is_ancestor(*other, *id))
        })
        .collect()
}

fn unique_name(doc: &SceneDoc, base: &str) -> String {
    if doc.find_by_name(base).is_none() {
        return base.to_string();
    }
    for suffix in 2..10_000 {
        let candidate = format!("{base} {suffix}");
        if doc.find_by_name(&candidate).is_none() {
            return candidate;
        }
    }
    base.to_string()
}

/// Adjust a Fit zoom so it never introduces non-finite values.
fn fit_zoom(available: egui::Vec2, size: Vec2) -> f32 {
    let mut zoom = f32::INFINITY;
    if size.x > 1e-6 {
        zoom = zoom.min(available.x / size.x);
    }
    if size.y > 1e-6 {
        zoom = zoom.min(available.y / size.y);
    }
    if !zoom.is_finite() || zoom <= 0.0 {
        DEFAULT_ZOOM
    } else {
        zoom
    }
}

/// Frame `bounds` in the viewport, leaving [`FIT_PADDING`] pixels on each side.
pub fn fit_camera(camera: &mut Camera2dState, bounds: Bounds2, rect: Rect, padding: f32) {
    if rect.width() <= 1.0 || rect.height() <= 1.0 {
        return;
    }
    if bounds.is_empty() || !bounds.min.is_finite() || !bounds.max.is_finite() {
        camera.center = Vec2::ZERO;
        camera.zoom = DEFAULT_ZOOM;
        return;
    }
    let available = egui::vec2(
        (rect.width() - 2.0 * padding).max(16.0),
        (rect.height() - 2.0 * padding).max(16.0),
    );
    let zoom = fit_zoom(available, bounds.size());
    camera.zoom = if zoom.is_finite() {
        zoom.clamp(FIT_ZOOM_MIN, ZOOM_MAX)
    } else {
        DEFAULT_ZOOM
    };
    camera.center = bounds.center();
}

// ---------------------------------------------------------------------------
// Hit testing
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
enum HitShape {
    /// Sprite quad in canvas pixels, in `[tl, tr, br, bl]` order.
    Quad([Pos2; 4]),
    Rect(Rect),
    Circle {
        center: Pos2,
        radius: f32,
    },
}

#[derive(Clone, Copy, Debug)]
struct HitRegion {
    id: EntityId,
    shape: HitShape,
}

impl HitRegion {
    fn rect(id: EntityId, rect: Rect) -> Self {
        Self {
            id,
            shape: HitShape::Rect(rect),
        }
    }

    fn circle(id: EntityId, center: Pos2, radius: f32) -> Self {
        Self {
            id,
            shape: HitShape::Circle { center, radius },
        }
    }

    fn contains(&self, point: Pos2) -> bool {
        match self.shape {
            HitShape::Quad(corners) => point_in_polygon(&corners, point),
            HitShape::Rect(rect) => rect.contains(point),
            HitShape::Circle { center, radius } => center.distance(point) <= radius,
        }
    }
}

/// Topmost region under a point. Regions must be ordered bottom-to-top (the
/// render order), matching the viewport's "later entity wins" picking rule.
fn hit_test(regions: &[HitRegion], point: Pos2) -> Option<EntityId> {
    regions
        .iter()
        .rev()
        .find(|region| region.contains(point))
        .map(|region| region.id)
}

/// Standard even-odd point-in-polygon test, robust for either winding.
fn point_in_polygon(points: &[Pos2], point: Pos2) -> bool {
    if points.len() < 3 {
        return false;
    }
    let mut inside = false;
    let mut previous = points.len() - 1;
    for current in 0..points.len() {
        let a = points[current];
        let b = points[previous];
        if (a.y > point.y) != (b.y > point.y)
            && point.x < (b.x - a.x) * (point.y - a.y) / (b.y - a.y) + a.x
        {
            inside = !inside;
        }
        previous = current;
    }
    inside
}

fn distance_to_segment(point: Pos2, a: Pos2, b: Pos2) -> f32 {
    let ab = b - a;
    let length_sq = ab.length_sq();
    if length_sq <= 1e-6 {
        return point.distance(a);
    }
    let t = ((point - a).dot(ab) / length_sq).clamp(0.0, 1.0);
    point.distance(a + ab * t)
}

// ---------------------------------------------------------------------------
// Draw model
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
struct GizmoLayout {
    center: Pos2,
}

fn gizmo_layout(
    doc: &SceneDoc,
    selection: &Selection,
    rect: Rect,
    camera: &Camera2dState,
) -> Option<GizmoLayout> {
    let primary = selection.primary_or_single()?;
    let node = doc.entity(primary)?;
    if node.locked || is_effectively_hidden(doc, primary) {
        return None;
    }
    let world = doc.world_transform(primary)?;
    Some(GizmoLayout {
        center: world_to_screen(
            Vec2::new(world.translation.x, world.translation.y),
            rect,
            camera,
        ),
    })
}

fn gizmo_hit(layout: GizmoLayout, pointer: Pos2) -> Option<GizmoHandle> {
    if pointer.distance(layout.center) <= 9.0 {
        return Some(GizmoHandle::Free);
    }
    let x_end = layout.center + vec2(GIZMO_LEN + 4.0, 0.0);
    let x_start = layout.center + vec2(GIZMO_GAP, 0.0);
    if distance_to_segment(pointer, x_start, x_end) <= 7.0 && pointer.x >= layout.center.x {
        return Some(GizmoHandle::X);
    }
    let y_start = layout.center + vec2(0.0, -GIZMO_GAP);
    let y_end = layout.center + vec2(0.0, -(GIZMO_LEN + 4.0));
    if distance_to_segment(pointer, y_start, y_end) <= 7.0 && pointer.y <= layout.center.y {
        return Some(GizmoHandle::Y);
    }
    None
}

#[derive(Clone, Debug)]
enum MarkerKind {
    Camera2d,
    Camera3d,
    PointLight,
    DirectionalLight,
    Custom(String),
    Mesh3d,
}

#[derive(Clone, Debug)]
enum SpritePaint {
    Textured,
    Solid,
    Missing,
}

#[derive(Clone)]
struct SpriteDraw {
    /// Screen corners `[tl, tr, br, bl]`.
    corners: [Pos2; 4],
    bounds: Rect,
    paint: SpritePaint,
    texture: Option<TextureHandle>,
    color: Color32,
    flip_x: bool,
    flip_y: bool,
    /// Asset path for the missing-texture label.
    image: Option<String>,
}

#[derive(Clone, Debug)]
struct TextDraw {
    bounds: Rect,
    font_px: f32,
    lines: Vec<String>,
    color: Color32,
}

#[derive(Clone, Debug)]
struct MarkerDraw {
    center: Pos2,
    kind: MarkerKind,
    label: String,
}

#[derive(Clone)]
enum DrawContent {
    Sprite(SpriteDraw),
    Text(TextDraw),
    Marker(MarkerDraw),
    Empty { center: Pos2 },
}

#[derive(Clone)]
struct DrawEntity {
    id: EntityId,
    name: String,
    z: f32,
    order: usize,
    content: DrawContent,
    selected: bool,
    locked: bool,
}

impl DrawEntity {
    fn bounds(&self) -> Rect {
        match &self.content {
            DrawContent::Sprite(sprite) => sprite.bounds,
            DrawContent::Text(text) => text.bounds,
            DrawContent::Marker(marker) => Rect::from_center_size(marker.center, vec2(30.0, 30.0)),
            DrawContent::Empty { center } => Rect::from_center_size(*center, vec2(12.0, 12.0)),
        }
    }

    fn hit_region(&self) -> Option<HitRegion> {
        match &self.content {
            DrawContent::Sprite(sprite) => Some(HitRegion {
                id: self.id,
                shape: HitShape::Quad(sprite.corners),
            }),
            DrawContent::Text(text) => Some(HitRegion::rect(self.id, text.bounds)),
            DrawContent::Marker(marker) => {
                Some(HitRegion::circle(self.id, marker.center, MARKER_HIT_RADIUS))
            }
            DrawContent::Empty { center } => Some(HitRegion::circle(self.id, *center, 8.0)),
        }
    }
}

fn build_hit_regions(draw: &[DrawEntity]) -> Vec<HitRegion> {
    draw.iter().filter_map(DrawEntity::hit_region).collect()
}

fn is_effectively_hidden(doc: &SceneDoc, id: EntityId) -> bool {
    let mut current = Some(id);
    let mut guard = 0;
    while let Some(entity) = current {
        guard += 1;
        if guard > 256 {
            return false;
        }
        let Some(node) = doc.entity(entity) else {
            return false;
        };
        if node.is_hidden() {
            return true;
        }
        current = node.parent;
    }
    false
}

fn text_metrics(data: &Text2dData, world: &Transform, zoom: f32) -> (f32, egui::Vec2, Vec<String>) {
    let font_size = data.font_size * world.scale.y.abs() * zoom;
    let font_px = if font_size.is_finite() {
        font_size.clamp(8.0, 96.0)
    } else {
        8.0
    };
    let lines: Vec<String> = if data.text.is_empty() {
        Vec::new()
    } else {
        data.text.split('\n').map(ToOwned::to_owned).collect()
    };
    let max_chars = lines
        .iter()
        .map(|line| line.chars().count())
        .max()
        .unwrap_or(1)
        .max(1);
    let width = (max_chars as f32 * font_px * 0.55).max(font_px * 0.4);
    let height = (lines.len().max(1) as f32 * font_px * 1.25).max(font_px);
    (font_px, vec2(width, height), lines)
}

// ---------------------------------------------------------------------------
// Scene collection
// ---------------------------------------------------------------------------

fn collect_draw(
    ctx: &egui::Context,
    doc: &SceneDoc,
    selection: &Selection,
    rect: Rect,
    camera: &Camera2dState,
    project: Option<&Project>,
    textures: &mut TextureCache,
) -> Vec<DrawEntity> {
    let mut textures_cache: HashMap<String, Option<(TextureHandle, [usize; 2])>> = HashMap::new();
    let order: HashMap<EntityId, usize> = doc
        .depth_first_ids()
        .into_iter()
        .enumerate()
        .map(|(index, id)| (id, index))
        .collect();

    let mut draw = Vec::with_capacity(doc.entities.len());
    for (id, node) in &doc.entities {
        if is_effectively_hidden(doc, *id) {
            continue;
        }
        let Some(world) = doc.world_transform(*id) else {
            continue;
        };
        if !world.translation.is_finite() || !world.scale.is_finite() {
            continue;
        }
        let center = world_to_screen(
            Vec2::new(world.translation.x, world.translation.y),
            rect,
            camera,
        );
        let content = if let Some(ComponentData::Sprite(sprite)) = node.component("sprite") {
            let (texture, tex_size) = load_sprite_texture(
                ctx,
                project,
                textures,
                &mut textures_cache,
                sprite.image.as_deref(),
            );
            let base_size = sprite
                .custom_size
                .or_else(|| tex_size.map(|size| Vec2::new(size[0] as f32, size[1] as f32)))
                .unwrap_or(Vec2::new(1.0, 1.0));
            sprite_content(center, base_size, &world, camera, sprite, texture)
        } else if let Some(ComponentData::Text2d(text)) = node.component("text2d") {
            let (font_px, size, lines) = text_metrics(text, &world, safe_zoom(camera.zoom));
            let bounds = Rect::from_center_size(center, size);
            DrawContent::Text(TextDraw {
                bounds,
                font_px,
                lines,
                color: widgets::color32(text.color),
            })
        } else if let Some(kind) = marker_kind(node) {
            if !center.x.is_finite() || !center.y.is_finite() {
                continue;
            }
            DrawContent::Marker(MarkerDraw {
                center,
                label: marker_label(&node.name, &kind),
                kind,
            })
        } else {
            DrawContent::Empty { center }
        };
        draw.push(DrawEntity {
            id: *id,
            name: node.name.clone(),
            z: world.translation.z,
            order: order.get(id).copied().unwrap_or(usize::MAX),
            content,
            selected: selection.contains(*id),
            locked: node.locked,
        });
    }

    // Painter's algorithm: lowest z first, scene order breaks ties.
    draw.sort_by(|a, b| a.z.total_cmp(&b.z).then_with(|| a.order.cmp(&b.order)));
    draw
}

fn load_sprite_texture(
    ctx: &egui::Context,
    project: Option<&Project>,
    textures: &mut TextureCache,
    cache: &mut HashMap<String, Option<(TextureHandle, [usize; 2])>>,
    image: Option<&str>,
) -> (Option<TextureHandle>, Option<[usize; 2]>) {
    let Some(image) = image else {
        return (None, None);
    };
    let Some(project) = project else {
        return (None, None);
    };
    if let Some(cached) = cache.get(image) {
        return match cached {
            Some((texture, size)) => (Some(texture.clone()), Some(*size)),
            None => (None, None),
        };
    }
    let path = project.resolve_asset(image);
    let loaded = textures
        .get_or_load(ctx, &path)
        .map(|entry| (entry.texture.clone(), entry.size));
    let result = match &loaded {
        Some((texture, size)) => (Some(texture.clone()), Some(*size)),
        None => (None, None),
    };
    cache.insert(image.to_string(), loaded);
    result
}

fn sprite_content(
    center: Pos2,
    base_size: Vec2,
    world: &Transform,
    camera: &Camera2dState,
    sprite: &SpriteData,
    texture: Option<TextureHandle>,
) -> DrawContent {
    let half_w = (base_size.x * world.scale.x).abs() * 0.5;
    let half_h = (base_size.y * world.scale.y).abs() * 0.5;
    let min_extent = 0.5 / safe_zoom(camera.zoom);
    if !half_w.is_finite() || !half_h.is_finite() || (half_w < min_extent && half_h < min_extent) {
        return DrawContent::Empty { center };
    }
    let angle = world.rotation.z.to_radians();
    let (sin, cos) = angle.sin_cos();
    let zoom = safe_zoom(camera.zoom);
    // Rotate in world space, then convert the offset to screen pixels. The
    // screen y axis points down, hence the negative y in the corner mapping.
    let corner = |x: f32, y: f32| -> Pos2 {
        let rotated_x = x * cos - y * sin;
        let rotated_y = x * sin + y * cos;
        pos2(center.x + rotated_x * zoom, center.y - rotated_y * zoom)
    };
    let corners = [
        corner(-half_w, half_h),
        corner(half_w, half_h),
        corner(half_w, -half_h),
        corner(-half_w, -half_h),
    ];
    let bounds = Rect::from_points(&corners);
    let paint = match (&sprite.image, &texture) {
        (Some(_), Some(_)) => SpritePaint::Textured,
        (Some(_), None) => SpritePaint::Missing,
        (None, _) => SpritePaint::Solid,
    };
    DrawContent::Sprite(SpriteDraw {
        corners,
        bounds,
        paint,
        texture,
        color: widgets::color32(sprite.color),
        flip_x: sprite.flip_x ^ (world.scale.x < 0.0),
        flip_y: sprite.flip_y ^ (world.scale.y < 0.0),
        image: sprite.image.clone(),
    })
}

fn marker_kind(node: &bevy_forge_core::EntityNode) -> Option<MarkerKind> {
    for component in &node.components {
        match component {
            ComponentData::Camera2d => return Some(MarkerKind::Camera2d),
            ComponentData::Camera3d => return Some(MarkerKind::Camera3d),
            ComponentData::PointLight(_) => return Some(MarkerKind::PointLight),
            ComponentData::DirectionalLight(_) => return Some(MarkerKind::DirectionalLight),
            ComponentData::Mesh3d(_) => return Some(MarkerKind::Mesh3d),
            ComponentData::Custom(custom) => {
                return Some(MarkerKind::Custom(custom.short_name().to_string()))
            }
            _ => {}
        }
    }
    None
}

fn marker_label(name: &str, kind: &MarkerKind) -> String {
    let name = truncate(name, 26);
    match kind {
        MarkerKind::Custom(short) => format!("{name} · {}", truncate(short, 18)),
        _ => name,
    }
}

fn truncate(text: &str, max_chars: usize) -> String {
    let mut out: String = text.chars().take(max_chars).collect();
    if text.chars().count() > max_chars {
        out.push('…');
    }
    out
}

// ---------------------------------------------------------------------------
// Fit bounds
// ---------------------------------------------------------------------------

/// Content bounds of one entity in world units (sprites, text and markers).
fn node_content_bounds(doc: &SceneDoc, id: EntityId) -> Option<Bounds2> {
    let node = doc.entity(id)?;
    let world = doc.world_transform(id)?;
    if !world.translation.is_finite() || !world.scale.is_finite() {
        return None;
    }
    let base = if let Some(ComponentData::Sprite(sprite)) = node.component("sprite") {
        sprite.custom_size.unwrap_or(Vec2::new(1.0, 1.0))
    } else if let Some(ComponentData::Text2d(text)) = node.component("text2d") {
        let chars = text.text.chars().count().max(1) as f32;
        Vec2::new(
            (chars * text.font_size * 0.55).max(text.font_size),
            text.font_size * 1.35,
        )
    } else if marker_kind(node).is_some() {
        Vec2::new(0.8, 0.8)
    } else {
        return None;
    };
    let width = (base.x * world.scale.x).abs();
    let height = (base.y * world.scale.y).abs();
    let angle = world.rotation.z.to_radians();
    let (sin, cos) = angle.sin_cos();
    let extent = Vec2::new(
        width * cos.abs() + height * sin.abs(),
        width * sin.abs() + height * cos.abs(),
    );
    Some(Bounds2::from_center_size(
        Vec2::new(world.translation.x, world.translation.y),
        extent,
    ))
}

/// Bounds of every visible entity; falls back to `SceneDoc::bounds_2d`.
fn scene_fit_bounds(doc: &SceneDoc) -> Bounds2 {
    let mut bounds = Bounds2::empty();
    for id in doc.entities.keys().copied() {
        if is_effectively_hidden(doc, id) {
            continue;
        }
        if let Some(node_bounds) = node_content_bounds(doc, id) {
            bounds = bounds.union(node_bounds);
        }
    }
    if bounds.is_empty() {
        doc.bounds_2d()
    } else {
        bounds
    }
}

/// Bounds of the current selection, if it contains anything frameable.
fn selection_fit_bounds(doc: &SceneDoc, selection: &Selection) -> Option<Bounds2> {
    let mut bounds = Bounds2::empty();
    for id in selection.ids() {
        if let Some(node_bounds) = node_content_bounds(doc, id) {
            bounds = bounds.union(node_bounds);
        }
    }
    (!bounds.is_empty()).then_some(bounds)
}

fn scene_key(doc: &SceneDoc) -> String {
    format!("{}:{}", doc.name, doc.roots.first().copied().unwrap_or(0))
}

// ---------------------------------------------------------------------------
// Panel entry point
// ---------------------------------------------------------------------------

pub fn show(ui: &mut Ui, cx: &mut EditorContext<'_>, state: &mut Viewport2dState) -> Vec<Action> {
    let mut actions = Vec::new();
    toolbar(ui, cx, state, &mut actions);

    let available = ui.available_size();
    if available.x < 8.0 || available.y < 8.0 {
        return actions;
    }
    let (response, painter) = ui.allocate_painter(available, Sense::click_and_drag());
    let rect = response.rect;
    if rect.width() < 8.0 || rect.height() < 8.0 {
        return actions;
    }
    cx.ui.viewport_rect = rect;

    // Frame the scene when it changes, while the surrounding panels settle, and
    // whenever Fit is requested.
    let key = scene_key(cx.session.doc());
    if state.last_scene.as_deref() != Some(key.as_str()) {
        state.last_scene = Some(key);
        state.auto_fit = true;
    }
    if state.auto_fit {
        // Keep framing while the surrounding panels settle or the window is
        // resized. The first pointer press (or any explicit navigation) takes
        // over, after which the camera is entirely under user control.
        let bounds = scene_fit_bounds(cx.session.doc());
        fit_camera(&mut state.camera, bounds, rect, FIT_PADDING);
    }
    if cx.ui.fit_view_requested && state.interaction == Interaction::Idle {
        cx.ui.fit_view_requested = false;
        let bounds = selection_fit_bounds(cx.session.doc(), &cx.ui.selection)
            .unwrap_or_else(|| scene_fit_bounds(cx.session.doc()));
        fit_camera(&mut state.camera, bounds, rect, FIT_PADDING);
        state.auto_fit = false;
    }
    if let Some(factor) = state.pending_zoom.take() {
        zoom_at(&mut state.camera, rect.center(), rect, factor);
        state.auto_fit = false;
    }

    // Navigation happens before collection so this frame paints the new camera.
    let space_down = ui.input(|input| input.key_down(Key::Space));
    if state.interaction == Interaction::Idle
        && (response.drag_started_by(egui::PointerButton::Middle)
            || (space_down && response.drag_started_by(egui::PointerButton::Primary)))
    {
        state.interaction = Interaction::Pan;
        state.auto_fit = false;
    }
    if state.interaction == Interaction::Pan {
        if response.dragged_by(egui::PointerButton::Middle)
            || response.dragged_by(egui::PointerButton::Primary)
        {
            let delta = response.drag_delta();
            if delta != egui::Vec2::ZERO {
                pan_camera(&mut state.camera, delta);
            }
        }
        if response.drag_stopped_by(egui::PointerButton::Middle)
            || response.drag_stopped_by(egui::PointerButton::Primary)
        {
            state.interaction = Interaction::Idle;
        }
    } else if state.interaction == Interaction::Idle && response.contains_pointer() {
        let (scroll, pinch) = ui.input(|input| (input.smooth_scroll_delta.y, input.zoom_delta()));
        let factor = if (pinch - 1.0).abs() > 1e-4 {
            pinch
        } else if scroll.abs() > 0.01 {
            (scroll * 0.0025).exp()
        } else {
            1.0
        };
        if (factor - 1.0).abs() > 1e-4 {
            let anchor = response.hover_pos().unwrap_or_else(|| rect.center());
            zoom_at(&mut state.camera, anchor, rect, factor);
            state.auto_fit = false;
        }
    }

    let ctx = ui.ctx().clone();
    let mut draw = collect_draw(
        &ctx,
        cx.session.doc(),
        &cx.ui.selection,
        rect,
        &state.camera,
        cx.project,
        cx.textures,
    );
    let mut hit_regions = build_hit_regions(&draw);
    let mut refresh = false;

    let pointer = response.interact_pointer_pos();
    let latest_pointer = pointer.or_else(|| ui.input(|input| input.pointer.latest_pos()));
    let shift = ui.input(|input| input.modifiers.shift);

    let gizmo = if state.tool == Tool::Move {
        gizmo_layout(cx.session.doc(), &cx.ui.selection, rect, &state.camera)
    } else {
        None
    };
    if state.interaction == Interaction::Idle {
        state.hover_gizmo = match (latest_pointer, gizmo) {
            (Some(pointer), Some(layout)) if response.contains_pointer() => {
                gizmo_hit(layout, pointer).unwrap_or(GizmoHandle::None)
            }
            _ => GizmoHandle::None,
        };
    } else {
        state.hover_gizmo = GizmoHandle::None;
    }

    let pointer_pressed_on_canvas =
        response.contains_pointer() && ui.input(|input| input.pointer.any_pressed());
    if pointer_pressed_on_canvas || response.drag_started() {
        response.request_focus();
        state.auto_fit = false;
    }
    if response.has_focus()
        && state.interaction == Interaction::Idle
        && ui.input(|input| input.key_pressed(Key::Escape))
    {
        if !cx.ui.selection.is_empty() {
            cx.ui.selection.clear();
            cx.ui.status = "Selection cleared".into();
            refresh = true;
        }
    }
    if response.has_focus()
        && state.interaction == Interaction::Idle
        && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::F))
    {
        cx.ui.fit_view_requested = true;
    }
    if cx.ui.fit_view_requested && state.interaction == Interaction::Idle {
        cx.ui.fit_view_requested = false;
        let bounds = selection_fit_bounds(cx.session.doc(), &cx.ui.selection)
            .unwrap_or_else(|| scene_fit_bounds(cx.session.doc()));
        fit_camera(&mut state.camera, bounds, rect, FIT_PADDING);
        state.auto_fit = false;
        refresh = true;
    }

    // Left-drag starts a gizmo drag, an entity move, or a box selection.
    if state.interaction == Interaction::Idle
        && response.drag_started_by(egui::PointerButton::Primary)
    {
        let start_screen = pointer.unwrap_or_else(|| rect.center()) - response.drag_delta();
        let start_world = screen_to_world(start_screen, rect, &state.camera);
        let handle = gizmo.and_then(|layout| gizmo_hit(layout, start_screen));
        if let Some(handle) = handle {
            start_gizmo_drag(cx, state, handle, start_screen, start_world);
        } else if let Some(hit) = hit_test(&hit_regions, start_screen) {
            if shift {
                cx.ui.selection.toggle(hit);
            } else if !cx.ui.selection.contains(hit) {
                cx.ui.selection.select_only(hit);
            }
            refresh = true;
            let name = cx
                .session
                .doc()
                .entity(hit)
                .map(|node| node.name.clone())
                .unwrap_or_else(|| format!("entity {hit}"));
            let locked = cx.session.doc().entity(hit).is_some_and(|node| node.locked);
            if !cx.ui.selection.contains(hit) {
                cx.ui.status = format!("Deselected {name}");
            } else if locked {
                cx.ui.status = format!("{name} is locked");
            } else {
                start_entity_drag(cx, state, hit, start_screen, start_world);
            }
        } else if state.tool == Tool::Select {
            state.interaction = Interaction::Marquee;
            state.drag_start_pointer = Some(start_screen);
            state.marquee = Some(start_screen);
        }
    }

    // Continuous drags.
    match state.interaction {
        Interaction::Move | Interaction::Gizmo => {
            if let Some(current) = latest_pointer {
                if apply_drag(
                    cx,
                    state,
                    rect,
                    current,
                    cx.ui.snap_to_grid,
                    cx.ui.grid_size,
                ) {
                    refresh = true;
                }
            }
            if response.drag_stopped_by(egui::PointerButton::Primary)
                || ui.input(|input| input.pointer.any_released())
            {
                finish_drag(cx, state);
                refresh = true;
            }
        }
        Interaction::Marquee => {
            if response.drag_stopped_by(egui::PointerButton::Primary)
                || ui.input(|input| input.pointer.any_released())
            {
                if let (Some(start), Some(end)) = (state.drag_start_pointer, latest_pointer) {
                    let selection_rect = Rect::from_two_pos(start, end);
                    let mut hits: Vec<EntityId> = draw
                        .iter()
                        .filter(|entity| entity.bounds().intersects(selection_rect))
                        .map(|entity| entity.id)
                        .collect();
                    if shift {
                        hits.retain(|id| !cx.ui.selection.contains(*id));
                        let mut combined: Vec<EntityId> =
                            cx.ui.selection.as_set().iter().copied().collect();
                        let primary = combined.first().copied().or(hits.first().copied());
                        combined.extend(hits.iter().copied());
                        if combined.is_empty() {
                            cx.ui.selection.clear();
                        } else {
                            cx.ui.selection.select_many(combined, primary);
                        }
                    } else if hits.is_empty() {
                        cx.ui.selection.clear();
                    } else {
                        let primary = hits.first().copied();
                        cx.ui.selection.select_many(hits.drain(..), primary);
                    }
                    cx.ui.status = format!("{} selected", cx.ui.selection.len());
                }
                state.marquee = None;
                state.drag_start_pointer = None;
                state.interaction = Interaction::Idle;
                refresh = true;
            }
        }
        _ => {}
    }

    // Click selection (no drag).
    if response.clicked() && state.interaction == Interaction::Idle {
        let click_pos = pointer.or_else(|| response.hover_pos());
        if let Some(position) = click_pos {
            let on_gizmo = gizmo
                .and_then(|layout| gizmo_hit(layout, position))
                .is_some();
            if !on_gizmo {
                match hit_test(&hit_regions, position) {
                    Some(hit) => {
                        if shift {
                            cx.ui.selection.toggle(hit);
                        } else {
                            cx.ui.selection.select_only(hit);
                        }
                        let name = cx
                            .session
                            .doc()
                            .entity(hit)
                            .map(|node| node.name.clone())
                            .unwrap_or_else(|| format!("entity {hit}"));
                        cx.ui.status = format!("Selected {name}");
                        refresh = true;
                    }
                    None => {
                        if !shift && !cx.ui.selection.is_empty() {
                            cx.ui.selection.clear();
                            cx.ui.status = "Selection cleared".into();
                            refresh = true;
                        }
                    }
                }
            }
        }
    }

    if response.clicked() || response.drag_started() {
        state.auto_fit = false;
    }

    // Asset drop: create a Sprite at the cursor.
    let drop_payload = response.dnd_release_payload::<AssetDragPayload>();
    let hover_payload = if drop_payload.is_none() {
        response.dnd_hover_payload::<AssetDragPayload>()
    } else {
        None
    };
    let mut drop_preview = None;
    if let Some(payload) = &hover_payload {
        if let Some(position) = latest_pointer {
            drop_preview = Some(DropPreview {
                position,
                name: asset_file_name(&payload.path).to_string(),
            });
        }
    }
    if let Some(payload) = drop_payload {
        if let Some(position) = latest_pointer.or_else(|| response.hover_pos()) {
            let world = screen_to_world(position, rect, &state.camera);
            if add_sprite_from_asset(cx, &payload.path, world) {
                refresh = true;
                drop_preview = None;
            }
        }
    }

    // Cursor feedback and shared UI state.
    let pointer_over = response.contains_pointer();
    cx.ui.pointer_over_viewport = pointer_over;
    if let Some(position) =
        latest_pointer.filter(|_| pointer_over || state.interaction != Interaction::Idle)
    {
        let world = screen_to_world(position, rect, &state.camera);
        if world.is_finite() {
            cx.ui.cursor_world = Some(world);
        }
    } else if !pointer_over {
        cx.ui.cursor_world = None;
    }
    if pointer_over && state.interaction == Interaction::Idle {
        const HINT: &str = "Drag to move · MMB pan · wheel zoom";
        if cx.ui.status.is_empty() || cx.ui.status.starts_with("Drag to move") {
            cx.ui.status = HINT.into();
        }
        if state.hover_gizmo != GizmoHandle::None {
            ctx.set_cursor_icon(match state.hover_gizmo {
                GizmoHandle::X => CursorIcon::ResizeHorizontal,
                GizmoHandle::Y => CursorIcon::ResizeVertical,
                _ => CursorIcon::Move,
            });
        }
    }
    match state.interaction {
        Interaction::Pan | Interaction::Move | Interaction::Gizmo => {
            ctx.set_cursor_icon(CursorIcon::Grabbing);
        }
        Interaction::Marquee => {
            ctx.set_cursor_icon(CursorIcon::Crosshair);
        }
        Interaction::Idle => {
            if state.hover_gizmo == GizmoHandle::None
                && pointer_over
                && latest_pointer.is_some_and(|position| hit_test(&hit_regions, position).is_some())
            {
                ctx.set_cursor_icon(CursorIcon::PointingHand);
            }
        }
    }

    if refresh {
        draw = collect_draw(
            &ctx,
            cx.session.doc(),
            &cx.ui.selection,
            rect,
            &state.camera,
            cx.project,
            cx.textures,
        );
        hit_regions = build_hit_regions(&draw);
    }
    let hovered = latest_pointer.and_then(|position| {
        if pointer_over || state.interaction != Interaction::Idle {
            hit_test(&hit_regions, position)
        } else {
            None
        }
    });

    paint(
        &painter,
        rect,
        cx,
        state,
        &draw,
        hovered,
        latest_pointer,
        drop_preview.as_ref(),
    );

    actions
}

fn toolbar(
    ui: &mut Ui,
    cx: &mut EditorContext<'_>,
    state: &mut Viewport2dState,
    actions: &mut Vec<Action>,
) {
    egui::Frame::new()
        .fill(theme::PANEL)
        .corner_radius(5.0)
        .inner_margin(egui::Margin::symmetric(6, 3))
        .show(ui, |ui| {
            let compact = ui.available_width() < 620.0;
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new("2D")
                        .color(theme::ACCENT)
                        .strong()
                        .size(12.0),
                );
                ui.separator();
                if !compact
                    && widgets::toolbar_toggle(
                        ui,
                        state.tool == Tool::Select,
                        "Select",
                        "Click to select · drag empty space to box-select",
                    )
                    .clicked()
                {
                    state.tool = Tool::Select;
                }
                if widgets::toolbar_toggle(
                    ui,
                    state.tool == Tool::Move,
                    "Move",
                    "Drag entities or use the X/Y gizmo",
                )
                .clicked()
                {
                    state.tool = Tool::Move;
                }
                ui.separator();
                if widgets::toolbar_toggle(ui, cx.ui.show_grid, "Grid", "Toggle grid (G)").clicked()
                {
                    actions.push(Action::ToggleGrid);
                }
                if widgets::toolbar_toggle(ui, cx.ui.snap_to_grid, "Snap", "Snap to grid").clicked()
                {
                    actions.push(Action::ToggleSnap);
                }
                ui.separator();
                if ui.small_button("-").on_hover_text("Zoom out").clicked() {
                    state.pending_zoom = Some(1.0 / 1.25);
                }
                let zoom_label = if state.camera.zoom >= 1.0 {
                    format!("{:.0} px/u", state.camera.zoom)
                } else {
                    format!("{:.2} px/u", state.camera.zoom)
                };
                ui.label(
                    egui::RichText::new(zoom_label)
                        .monospace()
                        .size(11.0)
                        .color(theme::MUTED),
                )
                .on_hover_text(format!(
                    "{:.2} px per world unit · 100% = {:.0} px/unit",
                    state.camera.zoom, DEFAULT_ZOOM
                ));
                if ui.small_button("+").on_hover_text("Zoom in").clicked() {
                    state.pending_zoom = Some(1.25);
                }
                if ui
                    .button("Fit")
                    .on_hover_text("Frame the selection or the whole scene (F)")
                    .clicked()
                {
                    cx.ui.fit_view_requested = true;
                }
                if !compact {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if widgets::toolbar_toggle(ui, state.show_help, "?", "Show controls")
                            .clicked()
                        {
                            state.show_help = !state.show_help;
                        }
                        ui.label(
                            egui::RichText::new(if cx.ui.snap_to_grid {
                                format!("snap {:.2}", cx.ui.grid_size)
                            } else {
                                "free".to_string()
                            })
                            .size(10.5)
                            .color(theme::FAINT),
                        );
                    });
                }
            });
        });
    ui.add_space(2.0);
}

struct DropPreview {
    position: Pos2,
    name: String,
}

fn asset_file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn add_sprite_from_asset(cx: &mut EditorContext<'_>, path: &str, world: Vec2) -> bool {
    let kind = bevy_forge_core::AssetKind::from_path(Path::new(path));
    if kind != bevy_forge_core::AssetKind::Image {
        cx.toasts.warning(format!("{path} is not an image asset"));
        return false;
    }
    if !world.is_finite() {
        return false;
    }
    let name = unique_name(cx.session.doc(), "Sprite");
    let id = cx.session.edit("Add sprite", |doc| {
        let id = doc.add_entity(name.clone(), None);
        if let Some(node) = doc.entity_mut(id) {
            node.transform = Transform::from_xyz(world.x, world.y, 0.0);
            node.components.push(ComponentData::Sprite(SpriteData {
                image: Some(path.to_string()),
                ..Default::default()
            }));
        }
        id
    });
    cx.ui.selection.select_only(id);
    cx.ui.status = format!("Added sprite from {path}");
    cx.notify_success(format!(
        "Added {} at {:.1}, {:.1}",
        asset_file_name(path),
        world.x,
        world.y
    ));
    true
}

fn start_entity_drag(
    cx: &mut EditorContext<'_>,
    state: &mut Viewport2dState,
    hit: EntityId,
    start_screen: Pos2,
    start_world: Vec2,
) {
    let targets = drag_targets(cx.session.doc(), &cx.ui.selection);
    if targets.is_empty() {
        // Every selected entity is locked.
        return;
    }
    state.interaction = Interaction::Move;
    state.dragging = Some(hit);
    state.drag_ids = targets;
    state.drag_start_pointer = Some(start_screen);
    state.drag_start_world = Some(start_world);
    state.drag_before = Some(cx.session.doc().clone());
}

fn start_gizmo_drag(
    cx: &mut EditorContext<'_>,
    state: &mut Viewport2dState,
    handle: GizmoHandle,
    start_screen: Pos2,
    start_world: Vec2,
) {
    let targets = drag_targets(cx.session.doc(), &cx.ui.selection);
    let Some(primary) = cx.ui.selection.primary_or_single() else {
        return;
    };
    if targets.is_empty() {
        return;
    }
    state.interaction = Interaction::Gizmo;
    state.gizmo_handle = handle;
    state.dragging = Some(primary);
    state.drag_ids = targets;
    state.drag_start_pointer = Some(start_screen);
    state.drag_start_world = Some(start_world);
    state.drag_before = Some(cx.session.doc().clone());
    if let Some(axis) = handle.axis_label() {
        cx.ui.status = format!("Move {axis} · release to commit");
    }
}

/// Apply the active drag. Returns true when the document was changed.
fn apply_drag(
    cx: &mut EditorContext<'_>,
    state: &mut Viewport2dState,
    rect: Rect,
    current_pointer: Pos2,
    snap: bool,
    grid: f32,
) -> bool {
    let Some(before) = state.drag_before.as_ref() else {
        return false;
    };
    let Some(start_world) = state.drag_start_world else {
        return false;
    };
    let current_world = screen_to_world(current_pointer, rect, &state.camera);
    let mut delta = current_world - start_world;

    if state.interaction == Interaction::Gizmo {
        match state.gizmo_handle {
            GizmoHandle::X => delta.y = 0.0,
            GizmoHandle::Y => delta.x = 0.0,
            _ => {}
        }
    }
    if snap {
        if let Some(primary) = state.dragging {
            if let Some(primary_start) = before.world_transform(primary) {
                let start = Vec2::new(primary_start.translation.x, primary_start.translation.y);
                let snapped = snap_vec2(start + delta, grid);
                delta = snapped - start;
                if state.interaction == Interaction::Gizmo {
                    match state.gizmo_handle {
                        GizmoHandle::X => delta.y = 0.0,
                        GizmoHandle::Y => delta.x = 0.0,
                        _ => {}
                    }
                }
            }
        }
    }
    if !delta.is_finite() || delta.length_squared() < 1e-12 {
        return false;
    }

    let ids = state.drag_ids.clone();
    let doc = cx.session.doc_mut();
    let mut changed = false;
    for id in ids {
        let Some(before_world) = before.world_transform(id) else {
            continue;
        };
        let before_parent = before.parent_world_transform(id);
        let target_world = Vec3::new(
            before_world.translation.x + delta.x,
            before_world.translation.y + delta.y,
            before_world.translation.z,
        );
        let local = local_translation(&before_parent, target_world);
        if let Some(node) = doc.entity_mut(id) {
            if node.transform.translation != local {
                node.transform.translation = local;
                changed = true;
            }
        }
    }
    changed
}

fn finish_drag(cx: &mut EditorContext<'_>, state: &mut Viewport2dState) {
    if let Some(before) = state.drag_before.take() {
        let changed = cx.session.doc() != &before;
        let count = state.drag_ids.len();
        cx.session.commit(before, "Move entities");
        if changed {
            cx.ui.status = format!(
                "Moved {count} {}",
                if count == 1 { "entity" } else { "entities" }
            );
        }
    }
    state.dragging = None;
    state.drag_ids.clear();
    state.drag_start_pointer = None;
    state.drag_start_world = None;
    state.gizmo_handle = GizmoHandle::None;
    state.interaction = Interaction::Idle;
}

// ---------------------------------------------------------------------------
// Painting
// ---------------------------------------------------------------------------

fn paint(
    painter: &egui::Painter,
    rect: Rect,
    cx: &EditorContext<'_>,
    state: &Viewport2dState,
    draw: &[DrawEntity],
    hovered: Option<EntityId>,
    pointer: Option<Pos2>,
    drop: Option<&DropPreview>,
) {
    paint_background(painter, rect);
    if cx.ui.show_grid {
        paint_grid(
            painter,
            rect,
            &state.camera,
            cx.ui.grid_size,
            cx.ui.snap_to_grid,
        );
    }

    for entity in draw {
        paint_entity(painter, entity);
    }

    // Hover feedback under selection outlines.
    if let Some(hovered) = hovered {
        if let Some(entity) = draw.iter().find(|entity| entity.id == hovered) {
            if !entity.selected {
                paint_outline(
                    painter,
                    entity,
                    Stroke::new(1.5_f32, theme::ACCENT_DIM),
                    false,
                );
            }
        }
    }

    let primary = cx.ui.selection.primary_or_single();
    for entity in draw.iter().filter(|entity| entity.selected) {
        paint_outline(
            painter,
            entity,
            Stroke::new(2.0_f32, theme::SELECTION),
            Some(entity.id) == primary,
        );
        if entity.locked {
            let bounds = entity.bounds();
            paint_lock(
                painter,
                bounds.right_top() + vec2(-9.0, 9.0),
                theme::WARNING,
            );
        }
    }
    for entity in draw
        .iter()
        .filter(|entity| entity.locked && !entity.selected)
    {
        let bounds = entity.bounds();
        paint_lock(painter, bounds.right_top() + vec2(-7.0, 7.0), theme::FAINT);
    }

    if state.tool == Tool::Move {
        if let Some(layout) = gizmo_layout(cx.session.doc(), &cx.ui.selection, rect, &state.camera)
        {
            let active = (state.interaction == Interaction::Gizmo)
                .then_some(state.gizmo_handle)
                .filter(|handle| *handle != GizmoHandle::None);
            paint_gizmo(painter, layout, active, state.hover_gizmo);
        }
    }

    if state.interaction == Interaction::Marquee {
        if let (Some(start), Some(end)) = (state.marquee, pointer) {
            let marquee = Rect::from_two_pos(start, end);
            painter.rect_filled(
                marquee,
                1.0,
                Color32::from_rgba_unmultiplied(
                    theme::ACCENT.r(),
                    theme::ACCENT.g(),
                    theme::ACCENT.b(),
                    28,
                ),
            );
            painter.rect_stroke(
                marquee,
                1.0,
                Stroke::new(1.0_f32, theme::ACCENT),
                StrokeKind::Inside,
            );
        }
    }

    if let Some(drop) = drop {
        painter.rect_stroke(
            rect.shrink(2.0),
            6.0,
            Stroke::new(2.0_f32, theme::ACCENT),
            StrokeKind::Inside,
        );
        let ghost = Rect::from_center_size(drop.position, vec2(84.0, 64.0));
        painter.rect_filled(
            ghost,
            4.0,
            Color32::from_rgba_unmultiplied(
                theme::ACCENT.r(),
                theme::ACCENT.g(),
                theme::ACCENT.b(),
                36,
            ),
        );
        painter.rect_stroke(
            ghost,
            4.0,
            Stroke::new(1.0_f32, theme::ACCENT),
            StrokeKind::Inside,
        );
        paint_tag(
            painter,
            ghost.center_bottom() + vec2(0.0, 5.0),
            Align2::CENTER_TOP,
            &format!("Add {} as Sprite", drop.name),
            theme::ACCENT,
            true,
        );
    }

    if cx.session.doc().entities.is_empty() {
        paint_empty_hint(painter, rect);
    }

    if state.show_help {
        paint_help(painter, rect);
    }

    // Subtle border and inner vignette.
    for (index, alpha) in [7u8, 6, 5].iter().enumerate() {
        painter.rect_stroke(
            rect.shrink(index as f32 * 5.0 + 1.0),
            0.0,
            Stroke::new(5.0_f32, Color32::from_black_alpha(*alpha)),
            StrokeKind::Inside,
        );
    }
    painter.rect_stroke(
        rect,
        0.0,
        Stroke::new(1.0_f32, theme::BORDER),
        StrokeKind::Inside,
    );
}

fn paint_background(painter: &egui::Painter, rect: Rect) {
    let mut mesh = egui::Mesh::default();
    let top = Color32::from_rgb(0x0d, 0x0f, 0x15);
    let bottom = Color32::from_rgb(0x14, 0x17, 0x21);
    mesh.colored_vertex(rect.left_top(), top);
    mesh.colored_vertex(rect.right_top(), top);
    mesh.colored_vertex(rect.left_bottom(), bottom);
    mesh.colored_vertex(rect.right_bottom(), bottom);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(2, 1, 3);
    painter.add(egui::Shape::mesh(mesh));
}

fn paint_grid(
    painter: &egui::Painter,
    rect: Rect,
    camera: &Camera2dState,
    grid_size: f32,
    snap: bool,
) {
    let zoom = safe_zoom(camera.zoom);
    let mut step = if grid_size.is_finite() && grid_size > 1e-4 {
        grid_size
    } else {
        1.0
    };
    // Keep minor lines between 8 and 32 screen pixels apart.
    let mut guard = 0;
    while step * zoom < 8.0 && guard < 64 {
        step *= 2.0;
        guard += 1;
    }
    while step * zoom > 32.0 && guard < 128 {
        step /= 2.0;
        guard += 1;
    }
    if !step.is_finite() || step <= 0.0 {
        return;
    }
    let major = step * 5.0;
    let left = screen_to_world(rect.left_top(), rect, camera).x;
    let right = screen_to_world(rect.right_top(), rect, camera).x;
    let bottom = screen_to_world(rect.left_bottom(), rect, camera).y;
    let top = screen_to_world(rect.left_top(), rect, camera).y;

    let minor_stroke = Stroke::new(1.0_f32, theme::GRID_MINOR);
    let major_stroke = Stroke::new(1.0_f32, theme::GRID_MAJOR);
    draw_grid_lines(
        painter,
        rect,
        camera,
        left,
        right,
        bottom,
        top,
        step,
        minor_stroke,
    );
    draw_grid_lines(
        painter,
        rect,
        camera,
        left,
        right,
        bottom,
        top,
        major,
        major_stroke,
    );

    // Origin axes: X red, Y green. Stronger than grid lines so the user can
    // orient around (0, 0) at a glance.
    let origin = world_to_screen(Vec2::ZERO, rect, camera);
    if origin.x >= rect.left() && origin.x <= rect.right() {
        painter.line_segment(
            [
                pos2(origin.x.round(), rect.top()),
                pos2(origin.x.round(), rect.bottom()),
            ],
            Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(
                    theme::Y_AXIS.r(),
                    theme::Y_AXIS.g(),
                    theme::Y_AXIS.b(),
                    150,
                ),
            ),
        );
        painter.text(
            pos2(origin.x + 4.0, rect.bottom() - 4.0),
            Align2::LEFT_BOTTOM,
            "Y",
            FontId::proportional(10.0),
            theme::Y_AXIS,
        );
    }
    if origin.y >= rect.top() && origin.y <= rect.bottom() {
        painter.line_segment(
            [
                pos2(rect.left(), origin.y.round()),
                pos2(rect.right(), origin.y.round()),
            ],
            Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(
                    theme::X_AXIS.r(),
                    theme::X_AXIS.g(),
                    theme::X_AXIS.b(),
                    150,
                ),
            ),
        );
        painter.text(
            pos2(rect.right() - 4.0, origin.y - 4.0),
            Align2::RIGHT_BOTTOM,
            "X",
            FontId::proportional(10.0),
            theme::X_AXIS,
        );
    }

    // Major interval labels along the bottom and left edges (bounded count).
    let major_count = ((right - left) / major).abs().min(64.0) as usize;
    if major_count <= 24 {
        let start = (left / major).ceil() as i64;
        let end = (right / major).floor() as i64;
        for index in start..=end {
            let value = index as f32 * major;
            if value.abs() < major * 0.5 {
                continue;
            }
            let x = world_to_screen(Vec2::new(value, 0.0), rect, camera)
                .x
                .round();
            painter.text(
                pos2(x + 3.0, rect.bottom() - 3.0),
                Align2::LEFT_BOTTOM,
                format_axis(value),
                FontId::proportional(9.0),
                theme::FAINT,
            );
        }
        let start = (bottom / major).ceil() as i64;
        let end = (top / major).floor() as i64;
        for index in start..=end {
            let value = index as f32 * major;
            if value.abs() < major * 0.5 {
                continue;
            }
            let y = world_to_screen(Vec2::new(0.0, value), rect, camera)
                .y
                .round();
            painter.text(
                pos2(rect.left() + 3.0, y - 2.0),
                Align2::LEFT_BOTTOM,
                format_axis(value),
                FontId::proportional(9.0),
                theme::FAINT,
            );
        }
    }
    if snap {
        painter.circle_filled(
            pos2(rect.right() - 14.0, rect.top() + 14.0),
            3.0,
            theme::ACCENT,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_grid_lines(
    painter: &egui::Painter,
    rect: Rect,
    camera: &Camera2dState,
    left: f32,
    right: f32,
    bottom: f32,
    top: f32,
    step: f32,
    stroke: Stroke,
) {
    let first = (left / step).ceil() as i64;
    let last = (right / step).floor() as i64;
    let count = (last - first).max(0);
    if count > 4000 {
        return;
    }
    for index in first..=last {
        let value = index as f32 * step;
        let x = world_to_screen(Vec2::new(value, 0.0), rect, camera)
            .x
            .round();
        if x >= rect.left() - 1.0 && x <= rect.right() + 1.0 {
            painter.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], stroke);
        }
    }
    let first = (bottom / step).ceil() as i64;
    let last = (top / step).floor() as i64;
    let count = (last - first).max(0);
    if count > 4000 {
        return;
    }
    for index in first..=last {
        let value = index as f32 * step;
        let y = world_to_screen(Vec2::new(0.0, value), rect, camera)
            .y
            .round();
        if y >= rect.top() - 1.0 && y <= rect.bottom() + 1.0 {
            painter.line_segment([pos2(rect.left(), y), pos2(rect.right(), y)], stroke);
        }
    }
}

fn format_axis(value: f32) -> String {
    let magnitude = value.abs();
    if magnitude >= 1000.0 {
        format!("{value:.0}")
    } else if magnitude >= 10.0 {
        format!("{value:.0}")
    } else if magnitude >= 1.0 {
        format!("{value:.1}")
    } else {
        format!("{value:.2}")
    }
}

fn paint_entity(painter: &egui::Painter, entity: &DrawEntity) {
    match &entity.content {
        DrawContent::Sprite(sprite) => paint_sprite(painter, sprite),
        DrawContent::Text(text) => paint_text(painter, text),
        DrawContent::Marker(marker) => paint_marker(painter, marker),
        DrawContent::Empty { center } => {
            painter.circle_filled(*center, 2.5, theme::FAINT);
        }
    }
}

fn paint_sprite(painter: &egui::Painter, sprite: &SpriteDraw) {
    match sprite.paint {
        SpritePaint::Textured => {
            if let Some(texture) = &sprite.texture {
                paint_textured_quad(painter, sprite, texture);
            }
        }
        SpritePaint::Solid => {
            if sprite.color.a() == 0 {
                return;
            }
            painter.add(egui::Shape::convex_polygon(
                sprite.corners.to_vec(),
                sprite.color,
                Stroke::new(1.0_f32, Color32::from_black_alpha(70)),
            ));
        }
        SpritePaint::Missing => paint_missing_texture(painter, sprite),
    }
}

fn paint_textured_quad(painter: &egui::Painter, sprite: &SpriteDraw, texture: &TextureHandle) {
    let color = sprite.color;
    if color.a() == 0 {
        return;
    }
    let u0 = if sprite.flip_x { 1.0 } else { 0.0 };
    let u1 = 1.0 - u0;
    let v0 = if sprite.flip_y { 1.0 } else { 0.0 };
    let v1 = 1.0 - v0;
    let mut mesh = egui::Mesh::default();
    mesh.texture_id = texture.id();
    mesh.vertices.extend_from_slice(&[
        egui::epaint::Vertex {
            pos: sprite.corners[0],
            uv: pos2(u0, v0),
            color,
        },
        egui::epaint::Vertex {
            pos: sprite.corners[1],
            uv: pos2(u1, v0),
            color,
        },
        egui::epaint::Vertex {
            pos: sprite.corners[2],
            uv: pos2(u1, v1),
            color,
        },
        egui::epaint::Vertex {
            pos: sprite.corners[3],
            uv: pos2(u0, v1),
            color,
        },
    ]);
    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    painter.add(egui::Shape::mesh(mesh));
}

fn paint_missing_texture(painter: &egui::Painter, sprite: &SpriteDraw) {
    let bounds = sprite.bounds.intersect(painter.clip_rect());
    if bounds.width() <= 1.0 || bounds.height() <= 1.0 {
        return;
    }
    painter.rect_filled(bounds, 2.0, Color32::from_rgb(0x25, 0x29, 0x34));
    let cell = (bounds.width().max(bounds.height()) / CHECKER_CELLS as f32).max(6.0);
    let mut row = 0;
    let mut y = bounds.top();
    while y < bounds.bottom() && row < CHECKER_CELLS * 2 {
        let mut col = 0;
        let mut x = bounds.left();
        while x < bounds.right() && col < CHECKER_CELLS * 2 {
            if (row + col) % 2 == 0 {
                painter.rect_filled(
                    Rect::from_min_size(
                        pos2(x, y),
                        vec2(cell.min(bounds.right() - x), cell.min(bounds.bottom() - y)),
                    ),
                    0.0,
                    Color32::from_rgb(0x33, 0x38, 0x46),
                );
            }
            x += cell;
            col += 1;
        }
        y += cell;
        row += 1;
    }
    painter.line_segment(
        [bounds.left_top(), bounds.right_bottom()],
        Stroke::new(1.0_f32, Color32::from_black_alpha(90)),
    );
    painter.line_segment(
        [bounds.right_top(), bounds.left_bottom()],
        Stroke::new(1.0_f32, Color32::from_black_alpha(90)),
    );
    painter.rect_stroke(
        bounds,
        2.0,
        Stroke::new(1.0_f32, theme::WARNING),
        StrokeKind::Inside,
    );
    if bounds.width() > 88.0 && bounds.height() > 26.0 {
        let label = sprite
            .image
            .as_deref()
            .map(asset_file_name)
            .unwrap_or("missing texture");
        painter.text(
            bounds.center(),
            Align2::CENTER_CENTER,
            truncate(label, 28),
            FontId::proportional(10.5),
            theme::WARNING,
        );
    }
}

fn paint_text(painter: &egui::Painter, text: &TextDraw) {
    if text.lines.is_empty() {
        if text.bounds.width() > 12.0 {
            painter.rect_stroke(
                text.bounds,
                2.0,
                Stroke::new(1.0_f32, theme::FAINT),
                StrokeKind::Inside,
            );
            painter.text(
                text.bounds.center(),
                Align2::CENTER_CENTER,
                "empty text",
                FontId::proportional(9.0),
                theme::FAINT,
            );
        }
        return;
    }
    let line_height = text.font_px * 1.25;
    let top = text.bounds.center().y - (text.lines.len() as f32 * line_height) * 0.5;
    for (index, line) in text.lines.iter().enumerate() {
        let position = pos2(
            text.bounds.center().x,
            top + (index as f32 + 0.5) * line_height,
        );
        painter.text(
            position + vec2(1.0, 1.0),
            Align2::CENTER_CENTER,
            line,
            FontId::proportional(text.font_px),
            Color32::from_black_alpha(120),
        );
        painter.text(
            position,
            Align2::CENTER_CENTER,
            line,
            FontId::proportional(text.font_px),
            text.color,
        );
    }
}

fn paint_marker(painter: &egui::Painter, marker: &MarkerDraw) {
    let center = marker.center;
    match &marker.kind {
        MarkerKind::Camera2d | MarkerKind::Camera3d => {
            let color = if matches!(marker.kind, MarkerKind::Camera2d) {
                theme::ACCENT
            } else {
                theme::Z_AXIS
            };
            let body = Rect::from_center_size(center, vec2(22.0, 14.0));
            painter.rect_filled(body, 3.0, Color32::from_rgb(0x1c, 0x20, 0x2a));
            painter.rect_stroke(body, 3.0, Stroke::new(1.5_f32, color), StrokeKind::Inside);
            painter.circle_filled(center, 3.5, color);
            painter.line_segment(
                [center + vec2(8.0, 0.0), center + vec2(13.0, -4.0)],
                Stroke::new(1.0_f32, color),
            );
            painter.text(
                body.left_top() + vec2(2.0, 1.0),
                Align2::LEFT_TOP,
                if matches!(marker.kind, MarkerKind::Camera2d) {
                    "2D"
                } else {
                    "3D"
                },
                FontId::proportional(7.0),
                color,
            );
        }
        MarkerKind::PointLight | MarkerKind::DirectionalLight => {
            let color = theme::WARNING;
            painter.circle_filled(center, 5.0, color);
            painter.circle_stroke(center, 6.5, Stroke::new(1.0_f32, color));
            if matches!(marker.kind, MarkerKind::PointLight) {
                for index in 0..8 {
                    let angle = index as f32 * std::f32::consts::TAU / 8.0;
                    let direction = egui::vec2(angle.cos(), angle.sin());
                    painter.line_segment(
                        [center + direction * 8.0, center + direction * 11.0],
                        Stroke::new(1.0_f32, color),
                    );
                }
            } else {
                for offset in [-4.0f32, 0.0, 4.0] {
                    painter.line_segment(
                        [
                            center + vec2(8.0, offset - 3.0),
                            center + vec2(14.0, offset - 3.0),
                        ],
                        Stroke::new(1.0_f32, color),
                    );
                }
            }
        }
        MarkerKind::Custom(short) => {
            let points = vec![
                center + vec2(0.0, -8.0),
                center + vec2(8.0, 0.0),
                center + vec2(0.0, 8.0),
                center + vec2(-8.0, 0.0),
            ];
            painter.add(egui::Shape::convex_polygon(
                points,
                Color32::from_rgba_unmultiplied(
                    theme::ACCENT.r(),
                    theme::ACCENT.g(),
                    theme::ACCENT.b(),
                    70,
                ),
                Stroke::new(1.5_f32, theme::ACCENT),
            ));
            painter.text(
                center,
                Align2::CENTER_CENTER,
                truncate(short, 3),
                FontId::proportional(7.0),
                theme::TEXT,
            );
        }
        MarkerKind::Mesh3d => {
            let top = vec![
                center + vec2(0.0, -9.0),
                center + vec2(9.0, -4.0),
                center + vec2(0.0, 1.0),
                center + vec2(-9.0, -4.0),
            ];
            let left = vec![
                center + vec2(-9.0, -4.0),
                center + vec2(0.0, 1.0),
                center + vec2(0.0, 10.0),
                center + vec2(-9.0, 5.0),
            ];
            let right = vec![
                center + vec2(0.0, 1.0),
                center + vec2(9.0, -4.0),
                center + vec2(9.0, 5.0),
                center + vec2(0.0, 10.0),
            ];
            painter.add(egui::Shape::convex_polygon(
                top,
                Color32::from_rgba_unmultiplied(0x6c, 0xa8, 0xff, 120),
                Stroke::new(1.0_f32, theme::Z_AXIS),
            ));
            painter.add(egui::Shape::convex_polygon(
                left,
                Color32::from_rgba_unmultiplied(0x35, 0x5f, 0x99, 150),
                Stroke::new(1.0_f32, theme::Z_AXIS),
            ));
            painter.add(egui::Shape::convex_polygon(
                right,
                Color32::from_rgba_unmultiplied(0x46, 0x78, 0xbf, 130),
                Stroke::new(1.0_f32, theme::Z_AXIS),
            ));
        }
    }
    paint_tag(
        painter,
        center + vec2(0.0, 20.0),
        Align2::CENTER_TOP,
        &marker.label,
        theme::MUTED,
        true,
    );
}

fn paint_outline(painter: &egui::Painter, entity: &DrawEntity, stroke: Stroke, with_label: bool) {
    match &entity.content {
        DrawContent::Sprite(sprite) => {
            painter.add(egui::Shape::closed_line(sprite.corners.to_vec(), stroke));
            if with_label {
                paint_entity_label(painter, sprite.bounds, &entity.name, entity.locked);
            }
        }
        DrawContent::Text(text) => {
            painter.rect_stroke(text.bounds.expand(2.0), 2.0, stroke, StrokeKind::Inside);
            if with_label {
                paint_entity_label(painter, text.bounds, &entity.name, entity.locked);
            }
        }
        DrawContent::Marker(marker) => {
            painter.circle_stroke(marker.center, MARKER_HIT_RADIUS + 3.0, stroke);
            if with_label {
                paint_entity_label(
                    painter,
                    Rect::from_center_size(marker.center, vec2(28.0, 20.0)),
                    &entity.name,
                    entity.locked,
                );
            }
        }
        DrawContent::Empty { center } => {
            painter.circle_stroke(*center, 7.0, stroke);
            painter.circle_filled(
                *center,
                2.5,
                if entity.selected {
                    theme::SELECTION
                } else {
                    theme::FAINT
                },
            );
            if with_label {
                paint_tag(
                    painter,
                    *center + vec2(0.0, -10.0),
                    Align2::CENTER_BOTTOM,
                    &truncate(&entity.name, 32),
                    theme::SELECTION,
                    true,
                );
            }
        }
    }
}

fn paint_entity_label(painter: &egui::Painter, bounds: Rect, name: &str, locked: bool) {
    let text = if locked {
        format!("{name} · locked")
    } else {
        name.to_string()
    };
    paint_tag(
        painter,
        bounds.center_top() + vec2(0.0, -4.0),
        Align2::CENTER_BOTTOM,
        &truncate(&text, 40),
        theme::SELECTION,
        true,
    );
}

fn paint_tag(
    painter: &egui::Painter,
    position: Pos2,
    align: Align2,
    text: &str,
    color: Color32,
    filled: bool,
) {
    let galley = painter.layout_no_wrap(text.to_owned(), FontId::proportional(10.5), color);
    let size = galley.size() + vec2(8.0, 3.0);
    let rect = align.anchor_size(position, size);
    if filled {
        painter.rect_filled(rect, 3.0, Color32::from_black_alpha(175));
        painter.rect_stroke(
            rect,
            3.0,
            Stroke::new(
                1.0_f32,
                Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), 80),
            ),
            StrokeKind::Inside,
        );
    }
    painter.galley(rect.min + vec2(4.0, 1.5), galley, color);
}

fn paint_lock(painter: &egui::Painter, center: Pos2, color: Color32) {
    let body = Rect::from_center_size(center + vec2(0.0, 1.5), vec2(7.0, 6.0));
    painter.rect_filled(body, 1.0, color);
    let shackle: Vec<Pos2> = (0..=6)
        .map(|index| {
            let angle = std::f32::consts::PI * (index as f32 / 6.0);
            center + vec2(3.0 * angle.cos(), -1.5 - 3.0 * angle.sin())
        })
        .collect();
    painter.add(egui::Shape::line(shackle, Stroke::new(1.0_f32, color)));
}

fn paint_gizmo(
    painter: &egui::Painter,
    layout: GizmoLayout,
    active: Option<GizmoHandle>,
    hovered: GizmoHandle,
) {
    let highlighted = active.or((hovered != GizmoHandle::None).then_some(hovered));
    let center = layout.center;
    let axes = [
        (GizmoHandle::X, vec2(1.0, 0.0), theme::X_AXIS, "X"),
        (GizmoHandle::Y, vec2(0.0, -1.0), theme::Y_AXIS, "Y"),
    ];
    for (handle, direction, color, label) in axes {
        let hot = highlighted == Some(handle);
        let start = center + direction * GIZMO_GAP;
        let end = center + direction * GIZMO_LEN;
        let stroke = Stroke::new(
            if hot { 3.0_f32 } else { 2.0_f32 },
            if hot { Color32::WHITE } else { color },
        );
        painter.line_segment([start, end], stroke);
        let base = end - direction * 9.0;
        let perpendicular = vec2(-direction.y, direction.x) * 5.0;
        painter.add(egui::Shape::convex_polygon(
            vec![end, base + perpendicular, base - perpendicular],
            if hot { Color32::WHITE } else { color },
            Stroke::new(0.5_f32, Color32::from_black_alpha(80)),
        ));
        painter.text(
            end + direction * 10.0,
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(10.5),
            color,
        );
    }
    let free_hot = highlighted == Some(GizmoHandle::Free);
    painter.circle_filled(
        center,
        if free_hot { 7.0 } else { 5.5 },
        if free_hot {
            Color32::WHITE
        } else {
            theme::ACCENT
        },
    );
    painter.circle_stroke(
        center,
        if free_hot { 9.0 } else { 7.5 },
        Stroke::new(1.0_f32, Color32::from_white_alpha(190)),
    );
}

fn paint_empty_hint(painter: &egui::Painter, rect: Rect) {
    let center = rect.center();
    painter.circle_stroke(
        center + vec2(0.0, -42.0),
        18.0,
        Stroke::new(1.5_f32, theme::FAINT),
    );
    painter.line_segment(
        [center + vec2(-7.0, -42.0), center + vec2(7.0, -42.0)],
        Stroke::new(1.5_f32, theme::FAINT),
    );
    painter.line_segment(
        [center + vec2(0.0, -49.0), center + vec2(0.0, -35.0)],
        Stroke::new(1.5_f32, theme::FAINT),
    );
    painter.text(
        center + vec2(0.0, -8.0),
        Align2::CENTER_CENTER,
        "Empty 2D scene",
        FontId::proportional(16.0),
        theme::TEXT,
    );
    painter.text(
        center + vec2(0.0, 14.0),
        Align2::CENTER_CENTER,
        "Add a sprite from the Hierarchy panel, or drop an image here.",
        FontId::proportional(12.0),
        theme::MUTED,
    );
    painter.text(
        center + vec2(0.0, 34.0),
        Align2::CENTER_CENTER,
        "Tip: select an entity in the Hierarchy to see it framed here.",
        FontId::proportional(11.0),
        theme::FAINT,
    );
}

fn paint_help(painter: &egui::Painter, rect: Rect) {
    let lines = [
        "Drag to move · MMB pan · wheel zoom",
        "Space+drag pan · F fit · Esc deselect",
    ];
    let font = FontId::proportional(10.5);
    let mut width: f32 = 0.0;
    let mut galleys = Vec::new();
    for line in lines {
        let galley = painter.layout_no_wrap(line.to_owned(), font.clone(), theme::MUTED);
        width = width.max(galley.size().x);
        galleys.push(galley);
    }
    let size = vec2(width + 16.0, galleys.len() as f32 * 14.0 + 9.0);
    let help = Rect::from_min_size(
        pos2(rect.left() + 10.0, rect.bottom() - 10.0 - size.y),
        size,
    );
    painter.rect_filled(help, 4.0, Color32::from_black_alpha(150));
    painter.rect_stroke(
        help,
        4.0,
        Stroke::new(
            1.0_f32,
            Color32::from_rgba_unmultiplied(
                theme::BORDER.r(),
                theme::BORDER.g(),
                theme::BORDER.b(),
                180,
            ),
        ),
        StrokeKind::Inside,
    );
    for (index, galley) in galleys.into_iter().enumerate() {
        painter.galley(
            pos2(help.left() + 8.0, help.top() + 5.0 + index as f32 * 14.0),
            galley,
            theme::MUTED,
        );
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{ExportState, UiState};
    use crate::toast::Toasts;
    use bevy_forge_core::{samples, AssetIndex, Color, Session};
    use egui::{vec2, Rect};

    fn headless_input() -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900.0, 640.0))),
            ..Default::default()
        }
    }

    fn rectangle() -> Rect {
        Rect::from_min_size(pos2(10.0, 20.0), vec2(800.0, 600.0))
    }

    fn camera() -> Camera2dState {
        Camera2dState {
            center: Vec2::new(2.0, -3.0),
            zoom: 50.0,
        }
    }

    fn approx(a: f32, b: f32, epsilon: f32) -> bool {
        (a - b).abs() <= epsilon
    }

    #[test]
    fn world_to_screen_flips_y_and_centers_camera() {
        let rect = rectangle();
        let camera = camera();
        let origin = world_to_screen(camera.center, rect, &camera);
        assert!(approx(origin.x, rect.center().x, 1e-4));
        assert!(approx(origin.y, rect.center().y, 1e-4));

        let point = world_to_screen(Vec2::new(4.0, 1.0), rect, &camera);
        assert!(approx(point.x, rect.center().x + 2.0 * 50.0, 1e-4));
        // World +Y is screen up, so a point above the camera has a smaller y.
        assert!(approx(point.y, rect.center().y - 4.0 * 50.0, 1e-4));
        assert!(point.y < rect.center().y);
    }

    #[test]
    fn screen_to_world_is_the_inverse() {
        let rect = rectangle();
        let camera = camera();
        for (x, y) in [(0.0, 0.0), (-12.5, 7.25), (1e3, -1e3)] {
            let world = Vec2::new(x, y);
            let screen = world_to_screen(world, rect, &camera);
            let back = screen_to_world(screen, rect, &camera);
            assert!(approx(back.x, world.x, 1e-3), "{back:?} != {world:?}");
            assert!(approx(back.y, world.y, 1e-3), "{back:?} != {world:?}");
        }
    }

    #[test]
    fn zoom_at_cursor_keeps_the_world_point_still() {
        let rect = rectangle();
        let mut camera = camera();
        let anchor = pos2(180.0, 470.0);
        let before = screen_to_world(anchor, rect, &camera);
        zoom_at(&mut camera, anchor, rect, 3.0);
        let after = screen_to_world(anchor, rect, &camera);
        assert!(approx(before.x, after.x, 1e-3), "{before:?} != {after:?}");
        assert!(approx(before.y, after.y, 1e-3), "{before:?} != {after:?}");
        assert!(approx(camera.zoom, 150.0, 1e-3));
    }

    #[test]
    fn fit_can_frame_pixel_scale_scenes_below_the_interactive_limit() {
        let rect = rectangle();
        let mut camera = Camera2dState::default();
        let bounds = Bounds2::from_center_size(Vec2::ZERO, Vec2::new(960.0, 540.0));
        fit_camera(&mut camera, bounds, rect, 40.0);
        assert!(camera.zoom < ZOOM_MIN, "{:?}", camera.zoom);
        assert!(camera.zoom >= FIT_ZOOM_MIN);
        // The wheel keeps working smoothly from the overview instead of jumping
        // back to the interactive minimum.
        let anchor = rect.center();
        zoom_at(&mut camera, anchor, rect, 1.25);
        assert!(camera.zoom < ZOOM_MIN);
        zoom_at(&mut camera, anchor, rect, 100.0);
        assert!(camera.zoom > ZOOM_MIN);
    }

    #[test]
    fn zoom_is_clamped_to_the_supported_range() {
        let rect = rectangle();
        let mut camera = camera();
        zoom_at(&mut camera, rect.center(), rect, 1e9);
        assert_eq!(camera.zoom, ZOOM_MAX);
        zoom_at(&mut camera, rect.center(), rect, 1e-9);
        assert_eq!(camera.zoom, ZOOM_MIN);
        let mut broken = Camera2dState {
            center: Vec2::ZERO,
            zoom: 10.0,
        };
        zoom_at(&mut broken, rect.center(), rect, f32::NAN);
        assert_eq!(broken.zoom, 10.0);
        assert!(clamp_zoom(f32::INFINITY) <= ZOOM_MAX);
    }

    #[test]
    fn set_zoom_preserves_anchor_world_position() {
        let rect = rectangle();
        let mut camera = camera();
        let anchor = pos2(77.0, 123.0);
        let before = screen_to_world(anchor, rect, &camera);
        set_zoom_at(&mut camera, anchor, rect, 7.5);
        let after = screen_to_world(anchor, rect, &camera);
        assert!(approx(before.x, after.x, 1e-3));
        assert!(approx(before.y, after.y, 1e-3));
        assert!(approx(camera.zoom, 7.5, 1e-3));
    }

    #[test]
    fn fit_camera_frames_bounds_with_padding() {
        let rect = rectangle();
        let mut camera = Camera2dState {
            center: Vec2::new(99.0, 99.0),
            zoom: 1.0,
        };
        let bounds = Bounds2::from_center_size(Vec2::new(4.0, 2.0), Vec2::new(10.0, 5.0));
        fit_camera(&mut camera, bounds, rect, 40.0);
        assert_eq!(camera.center, Vec2::new(4.0, 2.0));
        assert!(approx(camera.zoom, (800.0 - 80.0) / 10.0, 1e-3));
        // Tall content uses the vertical constraint.
        let bounds = Bounds2::from_center_size(Vec2::ZERO, Vec2::new(2.0, 100.0));
        fit_camera(&mut camera, bounds, rect, 40.0);
        assert!(approx(camera.zoom, 5.2, 1e-3));
    }

    #[test]
    fn fit_camera_handles_empty_and_degenerate_bounds() {
        let rect = rectangle();
        let mut empty = camera();
        fit_camera(&mut empty, Bounds2::empty(), rect, 40.0);
        assert_eq!(empty.center, Vec2::ZERO);
        assert_eq!(empty.zoom, DEFAULT_ZOOM);

        let mut degenerate = camera();
        fit_camera(
            &mut degenerate,
            Bounds2::from_center_size(Vec2::ZERO, Vec2::ZERO),
            rect,
            40.0,
        );
        assert_eq!(degenerate.zoom, DEFAULT_ZOOM);
    }

    #[test]
    fn snapping_rounds_to_the_nearest_grid_multiple() {
        assert!(approx(snap_scalar(1.24, 0.5), 1.0, 1e-5));
        assert!(approx(snap_scalar(1.26, 0.5), 1.5, 1e-5));
        assert!(approx(snap_scalar(-0.3, 1.0), 0.0, 1e-5));
        assert_eq!(snap_scalar(3.2, 0.0), 3.2);
        assert_eq!(snap_scalar(3.2, -1.0), 3.2);
        let snapped = snap_vec2(Vec2::new(1.4, -2.6), 1.0);
        assert_eq!(snapped, Vec2::new(1.0, -3.0));
    }

    #[test]
    fn hit_test_picks_the_topmost_region() {
        let under = HitRegion::rect(1, Rect::from_min_max(pos2(0.0, 0.0), pos2(50.0, 50.0)));
        let over = HitRegion::rect(2, Rect::from_min_max(pos2(20.0, 20.0), pos2(80.0, 80.0)));
        let outside = HitRegion::rect(
            3,
            Rect::from_min_max(pos2(200.0, 200.0), pos2(250.0, 250.0)),
        );
        let regions = vec![under, over, outside];
        assert_eq!(hit_test(&regions, pos2(30.0, 30.0)), Some(2));
        assert_eq!(hit_test(&regions, pos2(10.0, 10.0)), Some(1));
        assert_eq!(hit_test(&regions, pos2(100.0, 100.0)), None);
    }

    #[test]
    fn hit_test_supports_quads_and_markers() {
        let quad = HitRegion {
            id: 7,
            shape: HitShape::Quad([
                pos2(0.0, 0.0),
                pos2(40.0, 10.0),
                pos2(30.0, 50.0),
                pos2(-10.0, 40.0),
            ]),
        };
        let marker = HitRegion::circle(8, pos2(100.0, 100.0), 12.0);
        let regions = vec![quad, marker];
        assert_eq!(hit_test(&regions, pos2(10.0, 20.0)), Some(7));
        assert_eq!(hit_test(&regions, pos2(108.0, 100.0)), Some(8));
        assert_eq!(hit_test(&regions, pos2(140.0, 100.0)), None);
    }

    #[test]
    fn point_in_polygon_handles_concave_ordering() {
        let triangle = [pos2(0.0, 0.0), pos2(10.0, 0.0), pos2(0.0, 10.0)];
        assert!(point_in_polygon(&triangle, pos2(2.0, 2.0)));
        assert!(!point_in_polygon(&triangle, pos2(8.0, 8.0)));
        assert!(!point_in_polygon(&[], pos2(0.0, 0.0)));
    }

    #[test]
    fn gizmo_hit_detects_center_and_axes() {
        let layout = GizmoLayout {
            center: pos2(100.0, 100.0),
        };
        assert_eq!(
            gizmo_hit(layout, pos2(102.0, 101.0)),
            Some(GizmoHandle::Free)
        );
        assert_eq!(gizmo_hit(layout, pos2(140.0, 102.0)), Some(GizmoHandle::X));
        assert_eq!(gizmo_hit(layout, pos2(101.0, 50.0)), Some(GizmoHandle::Y));
        assert_eq!(gizmo_hit(layout, pos2(200.0, 200.0)), None);
        assert_eq!(gizmo_hit(layout, pos2(40.0, 100.0)), None);
    }

    #[test]
    fn local_translation_inverts_parent_rotation_and_scale() {
        let parent = Transform::from_xyz(10.0, 0.0, 0.0)
            .with_rotation(Vec3::new(0.0, 0.0, 90.0))
            .with_scale(Vec3::splat(2.0));
        let desired_local = Vec3::new(1.0, 0.0, 0.0);
        let desired_world = parent.transform_point(desired_local);
        let local = local_translation(&parent, desired_world);
        assert!((local - desired_local).length() < 1e-4, "{local:?}");
    }

    #[test]
    fn local_translation_handles_zero_scale_without_infinity() {
        let parent = Transform::IDENTITY.with_scale(Vec3::new(0.0, 0.0, 0.0));
        let local = local_translation(&parent, Vec3::new(4.0, 5.0, 6.0));
        assert!(local.is_finite());
        assert_eq!(local, Vec3::new(4.0, 5.0, 6.0));
    }

    #[test]
    fn drag_targets_skips_descendants_and_locked_entities() {
        let mut doc = SceneDoc::new("Test");
        let parent = doc.add_entity("Parent", None);
        let child = doc.add_entity("Child", Some(parent));
        let locked = doc.add_entity("Locked", None);
        doc.entity_mut(locked).unwrap().locked = true;
        let mut selection = Selection::default();
        selection.select_many([parent, child, locked], Some(parent));
        assert_eq!(drag_targets(&doc, &selection), vec![parent]);

        selection.clear();
        selection.select_many([child, locked], Some(child));
        assert_eq!(drag_targets(&doc, &selection), vec![child]);
    }

    #[test]
    fn hidden_entities_inherit_their_parents_visibility() {
        let mut doc = SceneDoc::new("Test");
        let parent = doc.add_entity("Parent", None);
        let child = doc.add_entity("Child", Some(parent));
        assert!(!is_effectively_hidden(&doc, child));
        doc.toggle_hidden(parent);
        assert!(is_effectively_hidden(&doc, parent));
        assert!(is_effectively_hidden(&doc, child));
    }

    #[test]
    fn text_metrics_clamp_screen_font_size() {
        let text = Text2dData {
            text: "Hello".into(),
            font_size: 32.0,
            color: Color::WHITE,
        };
        let (font, size, lines) = text_metrics(&text, &Transform::IDENTITY, 64.0);
        assert_eq!(font, 96.0);
        assert_eq!(lines, vec!["Hello".to_string()]);
        assert!(size.x > 0.0 && size.y > 0.0);
        let (font, _, _) = text_metrics(&text, &Transform::IDENTITY, 0.01);
        assert_eq!(font, 8.0);
        let multi = Text2dData {
            text: "a\nbb".into(),
            ..text
        };
        let (_, _, lines) = text_metrics(&multi, &Transform::IDENTITY, 1.0);
        assert_eq!(lines, vec!["a".to_string(), "bb".to_string()]);
    }

    #[test]
    fn unique_names_are_suffixed() {
        let mut doc = SceneDoc::new("Test");
        doc.add_entity("Sprite", None);
        doc.add_entity("Sprite 2", None);
        assert_eq!(unique_name(&doc, "Sprite"), "Sprite 3");
        assert_eq!(unique_name(&doc, "Coin"), "Coin");
    }

    #[test]
    fn scene_fit_bounds_covers_all_content() {
        let mut doc = SceneDoc::new("Test");
        let id = doc.add_entity("Player", None);
        doc.entity_mut(id).unwrap().transform = Transform::from_xyz(10.0, -4.0, 0.0);
        doc.add_component(
            id,
            ComponentData::Sprite(SpriteData {
                custom_size: Some(Vec2::new(4.0, 2.0)),
                ..Default::default()
            }),
        );
        let bounds = scene_fit_bounds(&doc);
        assert!(approx(bounds.center().x, 10.0, 1e-5));
        assert!(approx(bounds.center().y, -4.0, 1e-5));
        assert!(approx(bounds.size().x, 4.0, 1e-5));
        assert!(approx(bounds.size().y, 2.0, 1e-5));
    }

    struct Harness {
        ctx: egui::Context,
        session: Session,
        assets: AssetIndex,
        textures: TextureCache,
        ui_state: UiState,
        toasts: Toasts,
        export: ExportState,
        state: Viewport2dState,
    }

    impl Harness {
        fn new(doc: SceneDoc) -> Self {
            Self {
                ctx: egui::Context::default(),
                session: Session::new(doc),
                assets: AssetIndex::default(),
                textures: TextureCache::default(),
                ui_state: UiState::default(),
                toasts: Toasts::new(),
                export: ExportState::default(),
                state: Viewport2dState::default(),
            }
        }

        fn frame(&mut self, events: Vec<egui::Event>) {
            let Self {
                ctx,
                session,
                assets,
                textures,
                ui_state,
                toasts,
                export,
                state,
            } = self;
            let raw = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(900.0, 640.0))),
                events,
                ..Default::default()
            };
            let mut cx = EditorContext {
                session,
                project: None,
                assets,
                textures,
                ui: ui_state,
                toasts,
                export,
            };
            let _ = ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = show(ui, &mut cx, state);
                });
            });
        }
    }

    fn pointer(pos: Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        }
    }

    fn wheel(delta: egui::Vec2) -> egui::Event {
        egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta,
            modifiers: Modifiers::NONE,
        }
    }

    #[test]
    fn headless_wheel_zooms_without_mutating_the_scene() {
        let mut harness = Harness::new(samples::starter_2d());
        harness.frame(vec![]);
        let before_zoom = harness.state.camera.zoom;
        let rect = harness.ui_state.viewport_rect;
        let anchor = pos2(450.0, 335.0);
        let before_world = screen_to_world(anchor, rect, &harness.state.camera);
        harness.frame(vec![egui::Event::PointerMoved(anchor)]);
        harness.frame(vec![wheel(vec2(0.0, 60.0))]);
        harness.frame(vec![]);
        harness.frame(vec![]);
        assert!(
            harness.state.camera.zoom > before_zoom,
            "wheel up should zoom in: {} -> {}",
            before_zoom,
            harness.state.camera.zoom
        );
        // Zoom is anchored at the cursor: the world point under it must not move.
        let after_world = screen_to_world(anchor, rect, &harness.state.camera);
        assert!(
            (before_world - after_world).length() < 1e-3,
            "{before_world:?} != {after_world:?}"
        );
        assert!(!harness.session.can_undo());
        assert!(!harness.session.is_dirty());
        assert!(harness.ui_state.selection.is_empty());
    }

    #[test]
    fn headless_space_drag_pans_without_mutating_the_scene() {
        let mut harness = Harness::new(samples::starter_2d());
        harness.frame(vec![]);
        let before_center = harness.state.camera.center;
        let before_zoom = harness.state.camera.zoom;
        let start = pos2(450.0, 335.0);
        harness.frame(vec![
            egui::Event::Key {
                key: egui::Key::Space,
                physical_key: Some(egui::Key::Space),
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            },
            egui::Event::PointerMoved(start),
        ]);
        harness.frame(vec![pointer(start, true)]);
        harness.frame(vec![egui::Event::PointerMoved(start + vec2(50.0, 25.0))]);
        harness.frame(vec![egui::Event::PointerMoved(start + vec2(90.0, 40.0))]);
        harness.frame(vec![
            egui::Event::PointerMoved(start + vec2(90.0, 40.0)),
            pointer(start + vec2(90.0, 40.0), false),
        ]);
        assert_ne!(
            harness.state.camera.center, before_center,
            "space+drag should pan the camera"
        );
        assert_eq!(harness.state.camera.zoom, before_zoom);
        assert!(harness.state.camera.center.is_finite());
        assert!(!harness.session.can_undo());
        assert!(!harness.session.is_dirty());
        assert!(harness.ui_state.selection.is_empty());
    }

    #[test]
    fn headless_gizmo_x_axis_drag_constrains_movement_and_undoes() {
        let mut harness = Harness::new(samples::starter_2d());
        harness.frame(vec![egui::Event::PointerMoved(pos2(450.0, 335.0))]);
        // Click the camera marker at the world origin (highest z at that point).
        harness.frame(vec![pointer(pos2(450.0, 335.0), true)]);
        harness.frame(vec![pointer(pos2(450.0, 335.0), false)]);
        assert_eq!(harness.ui_state.selection.primary(), Some(1));

        let original = harness
            .session
            .doc()
            .entity(1)
            .map(|node| node.transform)
            .unwrap_or_default();
        let handle = pos2(490.0, 335.0);
        harness.frame(vec![pointer(handle, true)]);
        harness.frame(vec![egui::Event::PointerMoved(handle + vec2(80.0, 50.0))]);
        harness.frame(vec![egui::Event::PointerMoved(handle + vec2(100.0, 60.0))]);
        harness.frame(vec![
            egui::Event::PointerMoved(handle + vec2(100.0, 60.0)),
            pointer(handle + vec2(100.0, 60.0), false),
        ]);

        assert_eq!(harness.session.undo_label(), Some("Move entities"));
        let moved = harness
            .session
            .doc()
            .entity(1)
            .map(|node| node.transform)
            .unwrap_or_default();
        assert!(moved.translation.x > original.translation.x, "{moved:?}");
        assert_eq!(moved.translation.y, original.translation.y);
        assert_eq!(moved.translation.z, original.translation.z);
        harness.session.undo();
        assert_eq!(
            harness
                .session
                .doc()
                .entity(1)
                .map(|node| node.transform)
                .unwrap_or_default(),
            original
        );
    }

    #[test]
    fn headless_click_selects_and_a_snapped_drag_commits_one_undo() {
        let mut harness = Harness::new(samples::starter_2d());
        // Let auto-fit settle and place the pointer on the backdrop, away from
        // the camera marker that sits at the world origin.
        harness.frame(vec![egui::Event::PointerMoved(pos2(650.0, 340.0))]);
        harness.frame(vec![pointer(pos2(650.0, 340.0), true)]);
        harness.frame(vec![pointer(pos2(650.0, 340.0), false)]);
        assert_eq!(
            harness.ui_state.selection.primary(),
            Some(2),
            "clicking the backdrop should select it"
        );

        harness.ui_state.snap_to_grid = true;
        harness.ui_state.grid_size = 10.0;
        let original = harness
            .session
            .doc()
            .entity(2)
            .map(|node| node.transform)
            .unwrap_or_default();
        let start = pos2(650.0, 340.0);
        harness.frame(vec![egui::Event::PointerMoved(start), pointer(start, true)]);
        harness.frame(vec![egui::Event::PointerMoved(start + vec2(60.0, 0.0))]);
        harness.frame(vec![egui::Event::PointerMoved(start + vec2(120.0, 0.0))]);
        harness.frame(vec![
            egui::Event::PointerMoved(start + vec2(120.0, 0.0)),
            pointer(start + vec2(120.0, 0.0), false),
        ]);

        assert!(
            harness.session.can_undo(),
            "drag should create one undo entry"
        );
        assert_eq!(harness.session.undo_label(), Some("Move entities"));
        let moved = harness
            .session
            .doc()
            .entity(2)
            .map(|node| node.transform.translation)
            .unwrap_or_default();
        assert!(moved.x != 0.0, "the backdrop should have moved: {moved:?}");
        assert!(
            (moved.x / 10.0).fract().abs() < 1e-3,
            "snapped translation should be a multiple of 10: {moved:?}"
        );
        assert_eq!(moved.y, original.translation.y);
        assert_eq!(harness.session.undo().as_deref(), Some("Move entities"));
        assert_eq!(
            harness
                .session
                .doc()
                .entity(2)
                .map(|node| node.transform)
                .unwrap_or_default(),
            original
        );
    }

    #[test]
    fn asset_drop_adds_a_sprite_with_one_undo_entry() {
        let mut session = Session::new(SceneDoc::new("Drop test"));
        let assets = AssetIndex::default();
        let mut textures = TextureCache::default();
        let mut ui_state = UiState::default();
        let mut toasts = Toasts::new();
        let mut export = ExportState::default();
        let mut cx = EditorContext {
            session: &mut session,
            project: None,
            assets: &assets,
            textures: &mut textures,
            ui: &mut ui_state,
            toasts: &mut toasts,
            export: &mut export,
        };
        assert!(add_sprite_from_asset(
            &mut cx,
            "textures/coin.png",
            Vec2::new(1.5, -2.0)
        ));
        let first = cx
            .ui
            .selection
            .primary()
            .expect("drop selects the new sprite");
        let node = cx.session.doc().entity(first).expect("sprite exists");
        assert_eq!(node.name, "Sprite");
        assert_eq!(node.transform.translation, Vec3::new(1.5, -2.0, 0.0));
        assert!(matches!(
            node.component("sprite"),
            Some(ComponentData::Sprite(sprite))
                if sprite.image.as_deref() == Some("textures/coin.png")
        ));
        assert_eq!(cx.session.undo_label(), Some("Add sprite"));

        assert!(add_sprite_from_asset(
            &mut cx,
            "textures/coin.png",
            Vec2::ZERO
        ));
        let second = cx.ui.selection.primary().expect("second drop selects");
        assert_ne!(first, second);
        assert_eq!(
            cx.session
                .doc()
                .entity(second)
                .map(|node| node.name.as_str()),
            Some("Sprite 2")
        );
        // Undo each drop independently.
        assert_eq!(cx.session.undo().as_deref(), Some("Add sprite"));
        assert!(cx.session.doc().entity(second).is_none());
        assert!(cx.session.doc().entity(first).is_some());
        assert_eq!(cx.session.undo().as_deref(), Some("Add sprite"));
        assert!(cx.session.doc().entities.is_empty());

        // Non-image payloads are rejected without mutating the scene.
        assert!(!add_sprite_from_asset(
            &mut cx,
            "audio/boom.ogg",
            Vec2::ZERO
        ));
        assert!(cx.session.doc().entities.is_empty());
        assert!(!cx.session.can_undo());
    }

    #[test]
    fn show_renders_headlessly_and_updates_shared_state() {
        let ctx = egui::Context::default();
        let mut session = Session::new(samples::starter_2d());
        let assets = AssetIndex::default();
        let mut textures = TextureCache::default();
        let mut ui_state = UiState::default();
        let mut toasts = Toasts::new();
        let mut export = ExportState::default();
        let mut state = Viewport2dState::default();
        let raw = headless_input();
        for _ in 0..2 {
            let mut cx = EditorContext {
                session: &mut session,
                project: None,
                assets: &assets,
                textures: &mut textures,
                ui: &mut ui_state,
                toasts: &mut toasts,
                export: &mut export,
            };
            let _ = ctx.run(raw.clone(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let actions = show(ui, &mut cx, &mut state);
                    assert!(actions.is_empty());
                });
            });
        }
        assert!(ui_state.viewport_rect.width() > 100.0);
        assert!(ui_state.viewport_rect.height() > 100.0);
        assert!(state.camera.zoom.is_finite());
        assert!(state.last_scene.is_some());
        // The 960x540 backdrop needs the overview range below ZOOM_MIN.
        assert!(state.camera.zoom < ZOOM_MIN);
    }

    #[test]
    fn draw_order_sorts_by_z_then_scene_order() {
        // The sort itself is a one-liner; this guards the comparator contract.
        let mut items = vec![
            (2.0f32, 1usize, 1u64),
            (1.0, 2, 2),
            (1.0, 1, 3),
            (-3.0, 0, 4),
        ];
        items.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
        assert_eq!(
            items.iter().map(|(_, _, id)| *id).collect::<Vec<_>>(),
            vec![4, 3, 2, 1]
        );
    }
}
