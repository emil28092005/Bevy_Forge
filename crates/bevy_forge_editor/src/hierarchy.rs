//! Scene hierarchy tree: selection, rename, drag-to-reparent, visibility and the
//! Add-entity menu.
//!
//! The panel is the editor's primary navigation surface. It is deliberately
//! self-contained: all undoable scene mutations go through [`Session::edit`] and
//! the only deferred work is emitted as [`Action`]s for the app shell.
//!
//! Layout is painted manually (one interaction rect per row) because a full-width
//! row needs click, double-click, drag and context-menu handling while the small
//! arrow/eye/lock targets must win the hit test. Filtering, row construction and
//! drop resolution are pure functions so they are unit-tested without egui.

use std::collections::HashSet;

use bevy_forge_core::{
    Color, ComponentData, DirectionalLightData, EntityId, EntityNode, MaterialData, Mesh3dData,
    MeshSource, PointLightData, PrimitiveShape, SceneDoc, SceneError, Session, SpriteData,
    Text2dData, Transform, Vec2, Vec3,
};
use egui::{Align2, Color32, FontId, Id, Pos2, Rect, Sense, Stroke};

use crate::action::Action;
use crate::state::{EditorContext, Selection, ViewMode};
use crate::{theme, widgets};

// ---------------------------------------------------------------------------
// Panel state
// ---------------------------------------------------------------------------

#[derive(Default)]
pub struct HierarchyPanelState {
    pub renaming: Option<EntityId>,
    pub rename_buffer: String,
    pub add_menu_open: bool,
    pub dragging: Option<EntityId>,
    pub collapsed: HashSet<EntityId>,
    /// Anchor of a Shift-range selection (last plainly clicked row).
    pub anchor: Option<EntityId>,
    /// Focus the inline rename editor on the next frame.
    pub rename_focus: bool,
    /// Scroll this entity into view once (new entities, rename start).
    pub scroll_to: Option<EntityId>,
    /// Tracked to auto-expand ancestors when another panel selects an entity.
    pub last_primary: Option<EntityId>,
}

// ---------------------------------------------------------------------------
// Metrics
// ---------------------------------------------------------------------------

const ROW_HEIGHT: f32 = 24.0;
const INDENT_WIDTH: f32 = 14.0;
const ARROW_SLOT: f32 = 16.0;
const BADGE_SLOT: f32 = 15.0;
const BADGE_SLOTS: usize = 3;
const BUTTON_SLOT: f32 = 21.0;
const RIGHT_PAD: f32 = 6.0;
const FOOTER_HEIGHT: f32 = 84.0;

// ---------------------------------------------------------------------------
// Add menu
// ---------------------------------------------------------------------------

/// Every entry of the hierarchy "Add" menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AddKind {
    Empty,
    Sprite,
    Text2d,
    Camera2d,
    Camera3d,
    PointLight,
    DirectionalLight,
    Cube,
    Sphere,
    Plane,
}

impl AddKind {
    const ALL: [Self; 10] = [
        Self::Empty,
        Self::Sprite,
        Self::Text2d,
        Self::Camera2d,
        Self::Camera3d,
        Self::PointLight,
        Self::DirectionalLight,
        Self::Cube,
        Self::Sphere,
        Self::Plane,
    ];

    const fn label(self) -> &'static str {
        match self {
            Self::Empty => "Empty",
            Self::Sprite => "Sprite",
            Self::Text2d => "Text2d",
            Self::Camera2d => "Camera2d",
            Self::Camera3d => "Camera3d",
            Self::PointLight => "PointLight",
            Self::DirectionalLight => "DirectionalLight",
            Self::Cube => "Cube",
            Self::Sphere => "Sphere",
            Self::Plane => "Plane",
        }
    }

    /// Base display name for a newly created entity (before uniqueness suffixing).
    fn default_name(self) -> &'static str {
        match self {
            Self::Empty => "Entity",
            Self::PointLight => "Point Light",
            Self::DirectionalLight => "Directional Light",
            other => other.label(),
        }
    }

    fn undo_label(self) -> String {
        format!("Add {}", self.label())
    }
}

// ---------------------------------------------------------------------------
// Filtering and row construction (pure)
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
struct Row {
    id: EntityId,
    depth: usize,
}

#[derive(Debug, Default)]
struct FilteredTree {
    /// Entities that should be visible: the matches plus all their ancestors.
    visible: HashSet<EntityId>,
    /// Entities whose name matched the query, in scene insertion order.
    matches: Vec<EntityId>,
}

/// Case-insensitive name filter that keeps the ancestors of every match.
fn filter_tree(doc: &SceneDoc, query: &str) -> FilteredTree {
    let needle = query.trim().to_lowercase();
    if needle.is_empty() {
        return FilteredTree {
            visible: doc.entities.keys().copied().collect(),
            matches: Vec::new(),
        };
    }
    let mut visible = HashSet::new();
    let mut matches = Vec::new();
    for node in doc.entities.values() {
        if !node.name.to_lowercase().contains(&needle) {
            continue;
        }
        matches.push(node.id);
        visible.insert(node.id);
        let mut current = node.parent;
        let mut guard = 0usize;
        while let Some(parent) = current {
            // `false` means the ancestor was already added (and so were its own
            // ancestors), which terminates the walk.
            if !visible.insert(parent) {
                break;
            }
            guard += 1;
            if guard > 256 {
                break;
            }
            current = doc.parent(parent);
        }
    }
    FilteredTree { visible, matches }
}

/// Flatten the filtered forest into display rows honouring collapsed state.
///
/// While a search is active every match is forced expanded so its ancestors and
/// the matches themselves stay visible.
fn build_rows(
    doc: &SceneDoc,
    filtered: &FilteredTree,
    collapsed: &HashSet<EntityId>,
    force_expanded: bool,
) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut seen = HashSet::new();
    for root in &doc.roots {
        if filtered.visible.contains(root) {
            collect_rows(
                doc,
                *root,
                0,
                filtered,
                collapsed,
                force_expanded,
                &mut seen,
                &mut rows,
            );
        }
    }
    rows
}

#[allow(clippy::too_many_arguments)]
fn collect_rows(
    doc: &SceneDoc,
    id: EntityId,
    depth: usize,
    filtered: &FilteredTree,
    collapsed: &HashSet<EntityId>,
    force_expanded: bool,
    seen: &mut HashSet<EntityId>,
    rows: &mut Vec<Row>,
) {
    if depth > 256 || !seen.insert(id) {
        return;
    }
    let Some(node) = doc.entity(id) else {
        return;
    };
    rows.push(Row { id, depth });
    if !force_expanded && collapsed.contains(&id) {
        return;
    }
    for child in &node.children {
        if filtered.visible.contains(child) {
            collect_rows(
                doc,
                *child,
                depth + 1,
                filtered,
                collapsed,
                force_expanded,
                seen,
                rows,
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Row presentation data
// ---------------------------------------------------------------------------

#[derive(Clone, Copy)]
struct Badge {
    letter: &'static str,
    color: Color32,
}

#[derive(Clone)]
struct RowView {
    id: EntityId,
    depth: usize,
    name: String,
    has_children: bool,
    child_count: usize,
    hidden: bool,
    locked: bool,
    badges: Vec<Badge>,
    /// Component labels for the row tooltip.
    components: String,
}

#[derive(Clone, Copy, Debug)]
struct RowGeom {
    id: EntityId,
    depth: usize,
    rect: Rect,
}

fn collect_views(doc: &SceneDoc, rows: &[Row]) -> Vec<RowView> {
    let mut views = Vec::with_capacity(rows.len());
    for row in rows {
        let Some(node) = doc.entity(row.id) else {
            continue;
        };
        views.push(RowView {
            id: node.id,
            depth: row.depth,
            name: node.name.clone(),
            has_children: !node.children.is_empty(),
            child_count: node.children.len(),
            hidden: node.is_hidden(),
            locked: node.locked,
            badges: badges_for(node),
            components: node
                .components
                .iter()
                .map(|component| component.label())
                .collect::<Vec<_>>()
                .join(", "),
        });
    }
    views
}

/// Composition badges: one compact letter per component family, in the order the
/// components appear on the entity.
fn badges_for(node: &EntityNode) -> Vec<Badge> {
    let mut badges = Vec::new();
    for component in &node.components {
        let badge = match component {
            ComponentData::Sprite(_) => Some(Badge {
                letter: "S",
                color: theme::SUCCESS,
            }),
            ComponentData::Text2d(_) => Some(Badge {
                letter: "T",
                color: theme::WARNING,
            }),
            ComponentData::Camera2d | ComponentData::Camera3d => Some(Badge {
                letter: "C",
                color: theme::ACCENT,
            }),
            ComponentData::PointLight(_) | ComponentData::DirectionalLight(_) => Some(Badge {
                letter: "L",
                color: theme::SELECTION,
            }),
            ComponentData::Mesh3d(_) => Some(Badge {
                letter: "M",
                color: theme::Z_AXIS,
            }),
            ComponentData::Custom(_) => Some(Badge {
                letter: "X",
                color: theme::MUTED,
            }),
            ComponentData::Visibility(_) => None,
        };
        if let Some(badge) = badge {
            if badges.len() < BADGE_SLOTS {
                badges.push(badge);
            }
        }
    }
    badges
}

// ---------------------------------------------------------------------------
// Entity creation
// ---------------------------------------------------------------------------

/// A display name that does not collide with any entity in the scene.
fn unique_name(doc: &SceneDoc, base: &str) -> String {
    if doc.find_by_name(base).is_none() {
        return base.to_string();
    }
    let mut index = 2u32;
    loop {
        let candidate = format!("{base} {index}");
        if doc.find_by_name(&candidate).is_none() {
            return candidate;
        }
        index += 1;
        if index > 10_000 {
            return candidate;
        }
    }
}

/// Default transform for a new root entity. Parented entities start at the
/// parent's origin (identity) so they follow the parent's placement.
fn default_transform(
    doc: &SceneDoc,
    kind: AddKind,
    parent: Option<EntityId>,
    view_mode: ViewMode,
) -> Transform {
    if parent.is_some() {
        return Transform::IDENTITY;
    }
    match kind {
        AddKind::Empty => Transform::IDENTITY,
        AddKind::Sprite | AddKind::Text2d => {
            if view_mode == ViewMode::TwoD {
                // Place new 2D content at the 2D camera's center, which is where
                // the user is looking.
                let center = doc
                    .entities
                    .values()
                    .find(|node| {
                        matches!(node.component("camera2d"), Some(ComponentData::Camera2d))
                    })
                    .map(|node| node.transform.translation)
                    .unwrap_or(Vec3::ZERO);
                let z = if kind == AddKind::Text2d { 1.0 } else { 0.0 };
                Transform::from_xyz(center.x, center.y, z)
            } else {
                Transform::IDENTITY
            }
        }
        AddKind::Camera2d => Transform::from_xyz(0.0, 0.0, 10.0),
        AddKind::Camera3d => {
            Transform::from_xyz(0.0, 4.0, 10.0).with_rotation(Vec3::new(-15.0, 0.0, 0.0))
        }
        AddKind::PointLight => Transform::from_xyz(2.0, 3.0, 2.0),
        AddKind::DirectionalLight => {
            Transform::IDENTITY.with_rotation(Vec3::new(-50.0, -30.0, 0.0))
        }
        AddKind::Cube | AddKind::Sphere => Transform::from_xyz(0.0, 0.5, 0.0),
        AddKind::Plane => Transform::IDENTITY,
    }
}

/// Sensible default components for every add-menu entry.
fn default_components(kind: AddKind, view_mode: ViewMode, color: Color) -> Vec<ComponentData> {
    match kind {
        AddKind::Empty => Vec::new(),
        AddKind::Sprite => {
            let size = if view_mode == ViewMode::TwoD {
                Vec2::new(64.0, 64.0)
            } else {
                Vec2::ONE
            };
            vec![ComponentData::Sprite(SpriteData {
                image: None,
                color,
                custom_size: Some(size),
                flip_x: false,
                flip_y: false,
            })]
        }
        AddKind::Text2d => vec![ComponentData::Text2d(Text2dData {
            text: "Text".into(),
            font_size: 32.0,
            color: Color::WHITE,
        })],
        AddKind::Camera2d => vec![ComponentData::Camera2d],
        AddKind::Camera3d => vec![ComponentData::Camera3d],
        AddKind::PointLight => vec![ComponentData::PointLight(PointLightData::default())],
        AddKind::DirectionalLight => vec![ComponentData::DirectionalLight(
            DirectionalLightData::default(),
        )],
        AddKind::Cube => vec![mesh_component(
            PrimitiveShape::Cuboid { size: Vec3::ONE },
            color,
        )],
        AddKind::Sphere => vec![mesh_component(
            PrimitiveShape::Sphere { radius: 0.5 },
            color,
        )],
        AddKind::Plane => vec![mesh_component(
            PrimitiveShape::Plane {
                size: Vec2::new(4.0, 4.0),
            },
            color,
        )],
    }
}

fn mesh_component(shape: PrimitiveShape, color: Color) -> ComponentData {
    ComponentData::Mesh3d(Mesh3dData {
        mesh: MeshSource::Primitive(shape),
        material: MaterialData {
            base_color: color,
            metallic: 0.05,
            perceptual_roughness: 0.6,
            unlit: false,
        },
    })
}

/// Create one entity and record exactly one undo entry ("Add <Type>").
fn create_entity(
    session: &mut Session,
    kind: AddKind,
    parent: Option<EntityId>,
    view_mode: ViewMode,
    color: Color,
) -> EntityId {
    let doc = session.doc();
    let parent = parent.filter(|id| doc.entity(*id).is_some());
    let name = unique_name(doc, kind.default_name());
    let transform = default_transform(doc, kind, parent, view_mode);
    let components = default_components(kind, view_mode, color);
    let label = kind.undo_label();
    session.edit(label, |doc| {
        let id = doc.add_entity(name, parent);
        if let Some(node) = doc.entity_mut(id) {
            node.transform = transform;
        }
        for component in components {
            doc.add_component(id, component);
        }
        id
    })
}

/// Spawn from the panel: create, reveal, select and report the new entity.
fn spawn_entity(
    cx: &mut EditorContext<'_>,
    state: &mut HierarchyPanelState,
    kind: AddKind,
    parent: Option<EntityId>,
) -> EntityId {
    let color = cx.default_color();
    let view_mode = cx.ui.view_mode;
    let id = create_entity(cx.session, kind, parent, view_mode, color);
    expand_ancestors(cx.session.doc(), id, &mut state.collapsed);
    state.collapsed.remove(&id);
    state.scroll_to = Some(id);
    cx.ui.selection.select_only(id);
    cx.ui.status = format!("Added {}", kind.label());
    id
}

/// Parent for menu-created entities: exactly one selected entity, else root.
fn add_parent(selection: &Selection) -> Option<EntityId> {
    if selection.len() == 1 {
        selection.primary_or_single()
    } else {
        None
    }
}

fn expand_ancestors(doc: &SceneDoc, id: EntityId, collapsed: &mut HashSet<EntityId>) {
    let mut current = doc.parent(id);
    let mut guard = 0usize;
    while let Some(parent) = current {
        collapsed.remove(&parent);
        guard += 1;
        if guard > 256 {
            break;
        }
        current = doc.parent(parent);
    }
}

fn collapse_all(doc: &SceneDoc, collapsed: &mut HashSet<EntityId>) {
    for node in doc.entities.values() {
        if !node.children.is_empty() {
            collapsed.insert(node.id);
        }
    }
}

// ---------------------------------------------------------------------------
// Selection
// ---------------------------------------------------------------------------

/// Apply a click with Ctrl/Cmd toggle and best-effort Shift range semantics.
fn apply_click(
    selection: &mut Selection,
    flat: &[EntityId],
    id: EntityId,
    command: bool,
    shift: bool,
    anchor: &mut Option<EntityId>,
) {
    if shift && !command {
        if let Some(anchor_id) = *anchor {
            if anchor_id != id {
                let from = flat.iter().position(|candidate| *candidate == anchor_id);
                let to = flat.iter().position(|candidate| *candidate == id);
                if let (Some(from), Some(to)) = (from, to) {
                    let (low, high) = if from <= to { (from, to) } else { (to, from) };
                    selection.select_many(flat[low..=high].iter().copied(), Some(id));
                    return;
                }
            }
        }
        selection.select_only(id);
        *anchor = Some(id);
    } else if command {
        selection.toggle(id);
        *anchor = Some(id);
    } else {
        selection.select_only(id);
        *anchor = Some(id);
    }
}

// ---------------------------------------------------------------------------
// Rename
// ---------------------------------------------------------------------------

fn begin_rename(cx: &mut EditorContext<'_>, state: &mut HierarchyPanelState, id: EntityId) {
    if state.renaming == Some(id) {
        return;
    }
    if state.renaming.is_some() {
        commit_rename(cx, state);
    }
    let name = match cx.session.doc().entity(id) {
        Some(node) => node.name.clone(),
        None => return,
    };
    state.rename_buffer = name;
    state.renaming = Some(id);
    state.rename_focus = true;
    state.scroll_to = Some(id);
    expand_ancestors(cx.session.doc(), id, &mut state.collapsed);
}

fn commit_rename(cx: &mut EditorContext<'_>, state: &mut HierarchyPanelState) {
    let Some(id) = state.renaming.take() else {
        return;
    };
    let mut name = state.rename_buffer.trim().to_string();
    state.rename_buffer.clear();
    if name.is_empty() {
        name = "Entity".to_string();
        cx.toasts
            .warning("Entity names cannot be empty — renamed to \"Entity\"");
    }
    if cx.session.doc().entity(id).is_none() {
        return;
    }
    cx.session.edit("Rename", |doc| {
        doc.rename(id, &name);
    });
    cx.ui.status = format!("Renamed to {name}");
}

// ---------------------------------------------------------------------------
// Drag & drop reparenting
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DropTarget {
    /// Insert as a sibling before this row.
    Before(EntityId),
    /// Insert as a sibling after this row.
    After(EntityId),
    /// Make this row the new parent (append as last child).
    Inside(EntityId),
    /// Append as the last scene root.
    RootsEnd,
}

/// Resolve the pointer position over the rendered rows into a drop target.
///
/// The top and bottom 28% of a row act as sibling insertion points; the middle
/// makes the row a parent. The area below the tree appends to the scene roots.
fn drop_target_at(pointer: Pos2, geoms: &[RowGeom], viewport: Rect) -> Option<DropTarget> {
    if geoms.is_empty()
        || pointer.x < viewport.left()
        || pointer.x > viewport.right()
        || pointer.y < viewport.top()
    {
        return None;
    }
    let last = geoms.last()?;
    if pointer.y > last.rect.bottom() {
        return (pointer.y <= viewport.bottom()).then_some(DropTarget::RootsEnd);
    }
    for (index, geom) in geoms.iter().enumerate() {
        if pointer.y < geom.rect.top() {
            if index == 0 {
                return Some(DropTarget::Before(geom.id));
            }
            return Some(DropTarget::After(geoms[index - 1].id));
        }
        if pointer.y <= geom.rect.bottom() {
            let relative = (pointer.y - geom.rect.top()) / geom.rect.height().max(1.0);
            return Some(if relative < 0.28 {
                DropTarget::Before(geom.id)
            } else if relative > 0.72 {
                DropTarget::After(geom.id)
            } else {
                DropTarget::Inside(geom.id)
            });
        }
    }
    Some(DropTarget::RootsEnd)
}

/// Turn a drop target into the `(parent, index)` arguments of
/// [`SceneDoc::reparent`]. The index is relative to the destination list with the
/// source removed, which is exactly what `reparent` expects after detaching.
fn resolve_drop(
    doc: &SceneDoc,
    source: EntityId,
    target: DropTarget,
) -> Option<(Option<EntityId>, Option<usize>)> {
    doc.entity(source)?;
    match target {
        DropTarget::Inside(parent) => {
            doc.entity(parent)?;
            Some((Some(parent), None))
        }
        DropTarget::Before(sibling) | DropTarget::After(sibling) => {
            if sibling == source {
                // Dropping a row on its own insertion line is a no-op.
                return None;
            }
            doc.entity(sibling)?;
            let parent = doc.parent(sibling);
            let mut siblings = doc.siblings(parent).to_vec();
            siblings.retain(|id| *id != source);
            let position = siblings
                .iter()
                .position(|candidate| *candidate == sibling)?;
            let index = if matches!(target, DropTarget::After(_)) {
                position + 1
            } else {
                position
            };
            Some((parent, Some(index)))
        }
        DropTarget::RootsEnd => Some((None, None)),
    }
}

/// Apply a resolved drop as exactly one undo entry.
fn reparent_for_drop(
    session: &mut Session,
    source: EntityId,
    target: DropTarget,
) -> Result<(), SceneError> {
    let Some((parent, index)) = resolve_drop(session.doc(), source, target) else {
        return Ok(());
    };
    let name = session
        .doc()
        .entity(source)
        .map(|node| node.name.clone())
        .unwrap_or_default();
    session.edit(format!("Reparent {name}"), |doc| {
        doc.reparent(source, parent, index)
    })
}

fn perform_drop(
    cx: &mut EditorContext<'_>,
    state: &mut HierarchyPanelState,
    source: EntityId,
    target: DropTarget,
) {
    let Some((parent, _)) = resolve_drop(cx.session.doc(), source, target) else {
        return;
    };
    let name = cx
        .session
        .doc()
        .entity(source)
        .map(|node| node.name.clone())
        .unwrap_or_default();
    match reparent_for_drop(cx.session, source, target) {
        Ok(()) => {
            if let Some(parent) = parent {
                state.collapsed.remove(&parent);
                expand_ancestors(cx.session.doc(), parent, &mut state.collapsed);
            }
            state.scroll_to = Some(source);
            cx.ui.status = format!("Moved {name}");
        }
        Err(error) => {
            let message = match error {
                SceneError::Cycle { .. } => {
                    format!("Cannot move \"{name}\" into its own descendant")
                }
                SceneError::SelfParent(_) => format!("Cannot move \"{name}\" into itself"),
                other => format!("Could not move \"{name}\": {other}"),
            };
            cx.toasts.error(message);
        }
    }
}

fn paint_drop_indicator(painter: &egui::Painter, target: DropTarget, geoms: &[RowGeom]) {
    let accent = theme::ACCENT;
    let fill = Color32::from_rgba_unmultiplied(accent.r(), accent.g(), accent.b(), 46);
    let right = painter.clip_rect().right() - 4.0;
    let line = |y: f32, left: f32| {
        painter.line_segment(
            [egui::pos2(left, y), egui::pos2(right, y)],
            Stroke::new(2.0_f32, accent),
        );
        painter.circle_filled(egui::pos2(left, y), 3.0, accent);
    };
    let geom_of = |id: EntityId| geoms.iter().find(|geom| geom.id == id).copied();
    match target {
        DropTarget::Inside(id) => {
            if let Some(geom) = geom_of(id) {
                let rect = geom.rect.shrink2(egui::vec2(2.0, 1.0));
                painter.rect_filled(rect, 4.0, fill);
                painter.rect_stroke(
                    rect,
                    4.0,
                    Stroke::new(1.5_f32, accent),
                    egui::StrokeKind::Inside,
                );
            }
        }
        DropTarget::Before(id) => {
            if let Some(geom) = geom_of(id) {
                let indent = 6.0 + geom.depth as f32 * INDENT_WIDTH;
                line(geom.rect.top(), geom.rect.left() + indent);
            }
        }
        DropTarget::After(id) => {
            if let Some(geom) = geom_of(id) {
                let indent = 6.0 + geom.depth as f32 * INDENT_WIDTH;
                line(geom.rect.bottom() - 1.0, geom.rect.left() + indent);
            }
        }
        DropTarget::RootsEnd => {
            if let Some(geom) = geoms.last() {
                line(geom.rect.bottom() - 1.0, geom.rect.left() + 6.0);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Add menu contents
// ---------------------------------------------------------------------------

fn add_menu_items(
    ui: &mut egui::Ui,
    cx: &mut EditorContext<'_>,
    state: &mut HierarchyPanelState,
    parent: Option<EntityId>,
) {
    let parent = parent.filter(|id| cx.session.doc().entity(*id).is_some());
    ui.label(
        egui::RichText::new(match parent.and_then(|id| cx.session.doc().entity(id)) {
            Some(node) => format!("Add as child of {}", short_label(&node.name, 22)),
            None => "Add at scene root".to_string(),
        })
        .color(theme::MUTED)
        .size(11.0),
    );
    ui.separator();
    for kind in AddKind::ALL {
        if ui.button(kind.label()).clicked() {
            spawn_entity(cx, state, kind, parent);
            ui.close();
        }
    }
    ui.separator();
    ui.label(
        egui::RichText::new("Select an entity first to add a child")
            .color(theme::FAINT)
            .size(10.5),
    );
}

fn short_label(name: &str, max_chars: usize) -> String {
    if name.chars().count() <= max_chars {
        return name.to_string();
    }
    let mut label: String = name.chars().take(max_chars.saturating_sub(1)).collect();
    label.push('…');
    label
}

// ---------------------------------------------------------------------------
// Panel
// ---------------------------------------------------------------------------

/// Render the left hierarchy panel. Returns deferred actions.
pub fn show(
    ctx: &egui::Context,
    cx: &mut EditorContext<'_>,
    state: &mut HierarchyPanelState,
) -> Vec<Action> {
    let mut actions = Vec::new();
    egui::SidePanel::left("hierarchy_panel")
        .resizable(true)
        .default_width(264.0)
        .width_range(230.0..=460.0)
        .show(ctx, |ui| {
            ui.add_space(6.0);
            let (scene_name, entity_count, root_count) = {
                let doc = cx.session.doc();
                (doc.name.clone(), doc.entities.len(), doc.roots.len())
            };
            ui.add(egui::Label::new(
                egui::RichText::new(&scene_name).strong().size(14.5),
            ));
            ui.label(theme::hint(format!(
                "{entity_count} entities · {root_count} {}",
                if root_count == 1 { "root" } else { "roots" }
            )));

            ui.add_space(4.0);
            widgets::search_field(ui, "Search entities…", &mut cx.ui.hierarchy_search);

            let query = cx.ui.hierarchy_search.clone();
            let searching = !query.trim().is_empty();
            let filtered = filter_tree(cx.session.doc(), &query);
            let force_expanded = searching;

            // Reveal entities selected by another panel (viewport click, undo...).
            let primary = cx.ui.selection.primary();
            if primary != state.last_primary {
                state.last_primary = primary;
                if let Some(id) = primary {
                    if cx.session.doc().entity(id).is_some() {
                        expand_ancestors(cx.session.doc(), id, &mut state.collapsed);
                    }
                }
            }

            let rows = build_rows(
                cx.session.doc(),
                &filtered,
                &state.collapsed,
                force_expanded,
            );
            let views = collect_views(cx.session.doc(), &rows);

            // A rename whose row disappeared (deleted, filtered, collapsed) is
            // cancelled rather than silently committed.
            if let Some(id) = state.renaming {
                if !views.iter().any(|view| view.id == id) {
                    state.renaming = None;
                    state.rename_buffer.clear();
                }
            }
            if let Some(dragging) = state.dragging {
                if cx.session.doc().entity(dragging).is_none() {
                    state.dragging = None;
                }
            }

            if entity_count == 0 {
                ui.add_space(6.0);
                widgets::empty_state(
                    ui,
                    "Your scene is empty",
                    "Add your first entity to start building the scene.",
                );
                ui.vertical_centered(|ui| {
                    ui.menu_button("Add your first entity", |ui| {
                        add_menu_items(ui, cx, state, None);
                    });
                });
                return;
            }

            // Toolbar: add menu, expand/collapse, and where new entities go.
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                let add = ui.add(
                    egui::Button::new(egui::RichText::new("+ Add").strong())
                        .fill(theme::ACCENT_DIM)
                        .stroke(Stroke::new(1.0_f32, theme::ACCENT)),
                );
                if add.clicked() {
                    state.add_menu_open = true;
                }
                let mut open = state.add_menu_open;
                let parent = add_parent(&cx.ui.selection);
                egui::Popup::menu(&add)
                    .open_bool(&mut open)
                    .show(|ui| add_menu_items(ui, cx, state, parent));
                state.add_menu_open = open;

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add(egui::Button::new("Collapse").frame(false).small())
                        .on_hover_text("Collapse every entity with children")
                        .clicked()
                    {
                        collapse_all(cx.session.doc(), &mut state.collapsed);
                    }
                    if ui
                        .add(egui::Button::new("Expand").frame(false).small())
                        .on_hover_text("Expand every collapsed entity")
                        .clicked()
                    {
                        state.collapsed.clear();
                    }
                });
            });

            if searching {
                ui.horizontal(|ui| {
                    if ui
                        .add(egui::Button::new("Clear").frame(false).small())
                        .on_hover_text("Clear the search filter")
                        .clicked()
                    {
                        cx.ui.hierarchy_search.clear();
                    }
                    if filtered.matches.is_empty() {
                        ui.label(
                            egui::RichText::new("No entities match your search")
                                .color(theme::WARNING)
                                .size(11.5),
                        );
                    } else {
                        ui.label(theme::hint(format!(
                            "{} match{} · {} shown",
                            filtered.matches.len(),
                            if filtered.matches.len() == 1 {
                                ""
                            } else {
                                "es"
                            },
                            views.len()
                        )));
                    }
                });
            } else {
                let hint =
                    match add_parent(&cx.ui.selection).and_then(|id| cx.session.doc().entity(id)) {
                        Some(node) => format!(
                            "New entities become children of {}",
                            short_label(&node.name, 24)
                        ),
                        None => "New entities are added at the scene root".to_string(),
                    };
                ui.label(theme::hint(hint));
            }

            ui.separator();

            let tree_height = (ui.available_height() - FOOTER_HEIGHT).max(96.0);
            let flat_ids: Vec<EntityId> = rows.iter().map(|row| row.id).collect();
            let mut geoms: Vec<RowGeom> = Vec::new();
            let scroll_output = egui::ScrollArea::vertical()
                .id_salt("hierarchy_tree")
                .auto_shrink([false, false])
                .max_height(tree_height)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    ui.set_min_width(ui.available_width());
                    if views.is_empty() {
                        widgets::empty_state(
                            ui,
                            "No matching entities",
                            "Try a different name or clear the search.",
                        );
                    } else {
                        for view in &views {
                            geoms.push(row_ui(
                                ui,
                                cx,
                                state,
                                &mut actions,
                                view,
                                &flat_ids,
                                force_expanded,
                            ));
                        }
                        let (_, blank) = ui.allocate_exact_size(
                            egui::vec2(ui.available_width(), 6.0),
                            Sense::click(),
                        );
                        if blank.clicked() && !ui.input(|input| input.modifiers.any()) {
                            cx.ui.selection.clear();
                            state.anchor = None;
                        }
                    }
                });
            // Drag & drop: compute the target from the row geometry of this
            // frame, paint the insertion indicator, and apply on release.
            if let Some(source) = state.dragging {
                if ui.ctx().input(|input| input.key_pressed(egui::Key::Escape)) {
                    state.dragging = None;
                } else {
                    let mut target = None;
                    if let Some(pointer) = ui.ctx().pointer_latest_pos() {
                        target = drop_target_at(pointer, &geoms, scroll_output.inner_rect);
                    }
                    if let Some(target) = target {
                        let painter = ui.painter().with_clip_rect(scroll_output.inner_rect);
                        paint_drop_indicator(&painter, target, &geoms);
                    }
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                    if ui.ctx().input(|input| input.pointer.any_released()) {
                        state.dragging = None;
                        if let Some(target) = target {
                            perform_drop(cx, state, source, target);
                        }
                    }
                }
            }

            // Footer: selection summary and bulk actions.
            ui.add_space(2.0);
            ui.separator();
            let selected = cx.ui.selection.len();
            ui.horizontal(|ui| {
                if selected == 0 {
                    ui.label(theme::hint("No selection · click an entity"));
                } else {
                    let primary_name = cx
                        .ui
                        .selection
                        .primary()
                        .and_then(|id| cx.session.doc().entity(id))
                        .map(|node| short_label(&node.name, 22));
                    match primary_name {
                        Some(name) if selected > 1 => {
                            ui.label(theme::hint(format!("{selected} selected · {name}")));
                        }
                        Some(name) => {
                            ui.label(theme::hint(format!("{name} selected")));
                        }
                        None => {
                            ui.label(theme::hint(format!("{selected} selected")));
                        }
                    }
                }
            });
            ui.horizontal(|ui| {
                let enabled = selected > 0;
                if ui
                    .add_enabled(enabled, egui::Button::new("Duplicate"))
                    .on_hover_text("Duplicate the selected entities (Ctrl+D)")
                    .clicked()
                {
                    actions.push(Action::DuplicateSelection);
                }
                if ui
                    .add_enabled(enabled, widgets::danger_button("Delete"))
                    .on_hover_text("Delete the selected entities (Delete)")
                    .clicked()
                {
                    actions.push(Action::DeleteSelection);
                }
                if ui
                    .add_enabled(enabled, egui::Button::new("Focus"))
                    .on_hover_text("Frame the selection in the viewport (F)")
                    .clicked()
                {
                    actions.push(Action::FocusSelection);
                }
            });
        });
    actions
}

// ---------------------------------------------------------------------------
// One row
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn row_ui(
    ui: &mut egui::Ui,
    cx: &mut EditorContext<'_>,
    state: &mut HierarchyPanelState,
    actions: &mut Vec<Action>,
    view: &RowView,
    flat_ids: &[EntityId],
    force_expanded: bool,
) -> RowGeom {
    let width = ui.available_width().max(80.0);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, ROW_HEIGHT), Sense::hover());
    let response = ui.interact(
        rect,
        Id::new(("hierarchy_row", view.id)),
        Sense::click_and_drag(),
    );
    let painter = ui.painter().clone();
    let selected = cx.ui.selection.contains(view.id);
    let row_rect = rect.shrink2(egui::vec2(2.0, 1.0));

    if selected {
        painter.rect_filled(row_rect, 4.0, theme::ACCENT_DIM);
    } else if response.hovered() {
        painter.rect_filled(row_rect, 4.0, theme::ELEVATED.gamma_multiply(0.7));
    }
    if state.dragging == Some(view.id) {
        painter.rect_stroke(
            row_rect,
            4.0,
            Stroke::new(1.0_f32, theme::ACCENT),
            egui::StrokeKind::Inside,
        );
    }

    let center_y = rect.center().y;
    let text_font = egui::TextStyle::Body.resolve(ui.style());
    let expanded = force_expanded || !state.collapsed.contains(&view.id);
    let mut x = rect.left() + 6.0 + view.depth as f32 * INDENT_WIDTH;
    let mut button_clicked = false;

    // Expand/collapse arrow (painted triangle: no font dependency).
    if view.has_children {
        let arrow_rect = Rect::from_center_size(
            egui::pos2(x + ARROW_SLOT * 0.5, center_y),
            egui::vec2(ARROW_SLOT, ARROW_SLOT),
        );
        let arrow = ui
            .interact(
                arrow_rect,
                Id::new(("hierarchy_arrow", view.id)),
                Sense::click(),
            )
            .on_hover_text(if expanded { "Collapse" } else { "Expand" });
        if arrow.clicked() && !force_expanded {
            if expanded {
                state.collapsed.insert(view.id);
            } else {
                state.collapsed.remove(&view.id);
            }
            button_clicked = true;
        }
        let color = if arrow.hovered() {
            theme::TEXT
        } else {
            theme::MUTED
        };
        let center = arrow_rect.center();
        let points = if expanded {
            vec![
                egui::pos2(center.x - 4.0, center.y - 2.0),
                egui::pos2(center.x + 4.0, center.y - 2.0),
                egui::pos2(center.x, center.y + 3.0),
            ]
        } else {
            vec![
                egui::pos2(center.x - 2.0, center.y - 4.0),
                egui::pos2(center.x + 3.0, center.y),
                egui::pos2(center.x - 2.0, center.y + 4.0),
            ]
        };
        painter.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
    }
    x += ARROW_SLOT;

    // Component-composition badges in fixed slots so names stay aligned.
    for slot in 0..BADGE_SLOTS {
        if let Some(badge) = view.badges.get(slot) {
            let badge_rect =
                Rect::from_center_size(egui::pos2(x + 6.0, center_y), egui::vec2(12.0, 13.0));
            let color = if view.hidden {
                badge.color.gamma_multiply(0.55)
            } else {
                badge.color
            };
            painter.rect_filled(badge_rect, 3.0, color.gamma_multiply(0.22));
            painter.text(
                badge_rect.center(),
                Align2::CENTER_CENTER,
                badge.letter,
                FontId::monospace(9.0),
                color,
            );
        }
        x += BADGE_SLOT;
    }
    if view.badges.is_empty() {
        painter.text(
            egui::pos2(x - BADGE_SLOTS as f32 * BADGE_SLOT + 6.0, center_y),
            Align2::CENTER_CENTER,
            "·",
            FontId::proportional(11.0),
            theme::FAINT,
        );
    }

    let right = rect.right() - RIGHT_PAD;
    let lock_rect = Rect::from_center_size(
        egui::pos2(right - BUTTON_SLOT * 0.5, center_y),
        egui::vec2(BUTTON_SLOT, BUTTON_SLOT),
    );
    let eye_rect = Rect::from_center_size(
        egui::pos2(right - BUTTON_SLOT * 1.5, center_y),
        egui::vec2(BUTTON_SLOT, BUTTON_SLOT),
    );
    let name_right = (eye_rect.left() - 4.0).max(x + 6.0);
    let name_rect = Rect::from_min_max(
        egui::pos2(x, rect.top() + 1.0),
        egui::pos2(name_right, rect.bottom() - 1.0),
    );
    let renaming_this = state.renaming == Some(view.id);

    if renaming_this {
        let response = ui.put(
            name_rect,
            egui::TextEdit::singleline(&mut state.rename_buffer)
                .id_salt(("hierarchy_rename", view.id))
                .font(egui::TextStyle::Body)
                .margin(egui::Margin::symmetric(4, 2))
                .desired_width(name_rect.width()),
        );
        if state.rename_focus {
            response.request_focus();
            state.rename_focus = false;
        }
        button_clicked = true;
        let escape = ui.input(|input| input.key_pressed(egui::Key::Escape));
        let enter = ui.input(|input| input.key_pressed(egui::Key::Enter));
        if escape {
            state.renaming = None;
            state.rename_buffer.clear();
        } else if enter || response.lost_focus() {
            commit_rename(cx, state);
        }
    } else {
        let name_color = if view.hidden {
            theme::FAINT
        } else {
            theme::TEXT
        };
        if name_rect.width() > 4.0 {
            let clipped = painter.with_clip_rect(name_rect.intersect(rect));
            let name = if view.name.trim().is_empty() {
                "(unnamed)"
            } else {
                view.name.as_str()
            };
            clipped.text(
                egui::pos2(name_rect.left(), center_y),
                Align2::LEFT_CENTER,
                name,
                text_font,
                name_color,
            );
        }

        // Eye: visibility toggle.
        let eye = ui
            .interact(
                eye_rect,
                Id::new(("hierarchy_eye", view.id)),
                Sense::click(),
            )
            .on_hover_text(if view.hidden {
                "Hidden — click to show this entity"
            } else {
                "Visible — click to hide this entity"
            });
        let eye_color = if eye.hovered() {
            theme::TEXT
        } else if view.hidden {
            theme::FAINT
        } else {
            theme::MUTED
        };
        painter.text(
            eye_rect.center(),
            Align2::CENTER_CENTER,
            if view.hidden { "🚫" } else { "👁" },
            FontId::proportional(12.0),
            eye_color,
        );
        if eye.clicked() {
            button_clicked = true;
            let label = if view.hidden {
                "Show entity"
            } else {
                "Hide entity"
            };
            cx.session.edit(label, |doc| {
                doc.toggle_hidden(view.id);
            });
            cx.ui.status = format!(
                "{} {}",
                if view.hidden { "Shown" } else { "Hidden" },
                view.name
            );
        }

        // Lock: blocks viewport transforms, not hierarchy edits.
        let lock = ui
            .interact(
                lock_rect,
                Id::new(("hierarchy_lock", view.id)),
                Sense::click(),
            )
            .on_hover_text(if view.locked {
                "Locked — click to unlock viewport transforms"
            } else {
                "Click to lock viewport transforms"
            });
        if view.locked {
            painter.text(
                lock_rect.center(),
                Align2::CENTER_CENTER,
                "🔒",
                FontId::proportional(11.5),
                theme::WARNING,
            );
        } else if response.hovered() || lock.hovered() {
            painter.text(
                lock_rect.center(),
                Align2::CENTER_CENTER,
                "🔓",
                FontId::proportional(11.5),
                theme::FAINT,
            );
        }
        if lock.clicked() {
            button_clicked = true;
            let label = if view.locked {
                "Unlock entity"
            } else {
                "Lock entity"
            };
            cx.session.edit(label, |doc| {
                if let Some(node) = doc.entity_mut(view.id) {
                    node.locked = !node.locked;
                }
            });
            cx.ui.status = format!(
                "{} {}",
                if view.locked { "Unlocked" } else { "Locked" },
                view.name
            );
        }
    }

    if !renaming_this {
        let details = format!(
            "{}\nID {} · {} {} · {}\nComponents: {}\nDouble-click to rename · drag to reparent · right-click for more",
            if view.name.trim().is_empty() {
                "(unnamed)"
            } else {
                view.name.as_str()
            },
            view.id,
            view.child_count,
            if view.child_count == 1 { "child" } else { "children" },
            if view.hidden {
                "Hidden"
            } else if view.locked {
                "Locked"
            } else {
                "Visible"
            },
            if view.components.is_empty() {
                "Transform only".to_string()
            } else {
                format!("Transform, {}", view.components)
            }
        );
        response.clone().on_hover_text(details);
    }

    // Selection, inline rename and drag start.
    if !renaming_this && !button_clicked {
        let modifiers = ui.input(|input| input.modifiers);
        if response.double_clicked() {
            cx.ui.selection.select_only(view.id);
            state.anchor = Some(view.id);
            begin_rename(cx, state, view.id);
        } else if response.clicked() {
            apply_click(
                &mut cx.ui.selection,
                flat_ids,
                view.id,
                modifiers.command,
                modifiers.shift,
                &mut state.anchor,
            );
            cx.ui.status = format!(
                "Selected {}",
                if view.name.trim().is_empty() {
                    "(unnamed)"
                } else {
                    view.name.as_str()
                }
            );
        }
    }
    if !renaming_this && response.secondary_clicked() && !cx.ui.selection.contains(view.id) {
        cx.ui.selection.select_only(view.id);
        state.anchor = Some(view.id);
    }
    if !renaming_this && response.drag_started() {
        state.dragging = Some(view.id);
        if !cx.ui.selection.contains(view.id) {
            cx.ui.selection.select_only(view.id);
            state.anchor = Some(view.id);
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }

    if !renaming_this {
        let locked = view.locked;
        let name = view.name.clone();
        let id = view.id;
        response.context_menu(|ui| {
            ui.label(egui::RichText::new(&name).strong());
            ui.separator();
            if ui.button("Rename").clicked() {
                begin_rename(cx, state, id);
                ui.close();
            }
            if ui.button("Duplicate").clicked() {
                if !cx.ui.selection.contains(id) {
                    cx.ui.selection.select_only(id);
                }
                actions.push(Action::DuplicateSelection);
                ui.close();
            }
            if ui.button("Delete").clicked() {
                if !cx.ui.selection.contains(id) {
                    cx.ui.selection.select_only(id);
                }
                actions.push(Action::DeleteSelection);
                ui.close();
            }
            if ui.button("Focus").clicked() {
                if !cx.ui.selection.contains(id) {
                    cx.ui.selection.select_only(id);
                }
                actions.push(Action::FocusSelection);
                ui.close();
            }
            ui.separator();
            if ui.button(if locked { "Unlock" } else { "Lock" }).clicked() {
                cx.session.edit(
                    if locked {
                        "Unlock entity"
                    } else {
                        "Lock entity"
                    },
                    |doc| {
                        if let Some(node) = doc.entity_mut(id) {
                            node.locked = !node.locked;
                        }
                    },
                );
                ui.close();
            }
            ui.menu_button("Add child", |ui| {
                add_menu_items(ui, cx, state, Some(id));
            });
        });
    }

    if state.scroll_to == Some(view.id) {
        response.scroll_to_me(Some(egui::Align::Center));
        state.scroll_to = None;
    }

    RowGeom {
        id: view.id,
        depth: view.depth,
        rect,
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    fn tree_doc() -> SceneDoc {
        let mut doc = SceneDoc::new("Tree");
        let root = doc.add_entity("Root", None);
        let child = doc.add_entity("Child", Some(root));
        doc.add_entity("Leaf", Some(child));
        doc.add_entity("Other", None);
        doc
    }

    fn id(doc: &SceneDoc, name: &str) -> EntityId {
        doc.find_by_name(name).expect("test entity exists")
    }

    #[test]
    fn unique_names_append_suffixes_and_skip_taken_ones() {
        let mut doc = SceneDoc::new("Names");
        doc.add_entity("Sprite", None);
        doc.add_entity("Sprite 2", None);
        assert_eq!(unique_name(&doc, "Sprite"), "Sprite 3");
        assert_eq!(unique_name(&doc, "Cube"), "Cube");

        let mut sparse = SceneDoc::new("Names");
        sparse.add_entity("Sprite 2", None);
        assert_eq!(unique_name(&sparse, "Sprite"), "Sprite");
    }

    #[test]
    fn search_keeps_ancestors_and_is_case_insensitive() {
        let doc = tree_doc();
        let filtered = filter_tree(&doc, "LEAF");
        assert_eq!(filtered.matches.len(), 1);
        assert!(filtered.visible.contains(&id(&doc, "Leaf")));
        assert!(filtered.visible.contains(&id(&doc, "Child")));
        assert!(filtered.visible.contains(&id(&doc, "Root")));
        assert!(!filtered.visible.contains(&id(&doc, "Other")));

        let all = filter_tree(&doc, "   ");
        assert_eq!(all.visible.len(), doc.entities.len());
        assert!(all.matches.is_empty());
    }

    #[test]
    fn rows_honour_order_depth_and_collapse() {
        let doc = tree_doc();
        let all = filter_tree(&doc, "");
        let rows = build_rows(&doc, &all, &HashSet::new(), false);
        assert_eq!(
            rows,
            vec![
                Row {
                    id: id(&doc, "Root"),
                    depth: 0
                },
                Row {
                    id: id(&doc, "Child"),
                    depth: 1
                },
                Row {
                    id: id(&doc, "Leaf"),
                    depth: 2
                },
                Row {
                    id: id(&doc, "Other"),
                    depth: 0
                },
            ]
        );

        let mut collapsed = HashSet::new();
        collapsed.insert(id(&doc, "Child"));
        let rows = build_rows(&doc, &all, &collapsed, false);
        assert_eq!(
            rows.iter().map(|row| row.id).collect::<Vec<_>>(),
            vec![id(&doc, "Root"), id(&doc, "Child"), id(&doc, "Other")]
        );

        // A search forces the matching branch open even if it was collapsed.
        let filtered = filter_tree(&doc, "leaf");
        let rows = build_rows(&doc, &filtered, &collapsed, true);
        assert_eq!(
            rows.iter().map(|row| row.id).collect::<Vec<_>>(),
            vec![id(&doc, "Root"), id(&doc, "Child"), id(&doc, "Leaf")]
        );
    }

    #[test]
    fn create_entity_gets_unique_name_components_and_one_undo_entry() {
        let mut session = Session::new(SceneDoc::new("Add"));
        let first = create_entity(
            &mut session,
            AddKind::Sprite,
            None,
            ViewMode::TwoD,
            Color::WHITE,
        );
        let node = session.doc().entity(first).expect("created entity");
        assert_eq!(node.name, "Sprite");
        assert!(node
            .components
            .iter()
            .any(|component| matches!(component, ComponentData::Sprite(_))));
        assert_eq!(session.undo_label(), Some("Add Sprite"));

        let second = create_entity(
            &mut session,
            AddKind::Sprite,
            None,
            ViewMode::TwoD,
            Color::WHITE,
        );
        assert_eq!(
            session.doc().entity(second).map(|node| node.name.as_str()),
            Some("Sprite 2")
        );
        session.undo();
        assert!(session.doc().entity(second).is_none());
        assert!(session.doc().entity(first).is_some());
    }

    #[test]
    fn sprites_spawn_at_the_2d_camera_center() {
        let mut doc = SceneDoc::new("2D");
        let camera = doc.add_entity("Camera", None);
        doc.add_component(camera, ComponentData::Camera2d);
        if let Some(node) = doc.entity_mut(camera) {
            node.transform = Transform::from_xyz(10.0, 20.0, 10.0);
        }
        let mut session = Session::new(doc);
        let sprite = create_entity(
            &mut session,
            AddKind::Sprite,
            None,
            ViewMode::TwoD,
            Color::WHITE,
        );
        assert_eq!(
            session.doc().entity(sprite).map(|node| node.transform),
            Some(Transform::from_xyz(10.0, 20.0, 0.0))
        );
    }

    #[test]
    fn children_are_parented_at_local_identity_and_keep_integrity() {
        let mut doc = SceneDoc::new("Parent");
        let root = doc.add_entity("Root", None);
        let mut session = Session::new(doc);
        let child = create_entity(
            &mut session,
            AddKind::Empty,
            Some(root),
            ViewMode::TwoD,
            Color::WHITE,
        );
        assert_eq!(session.doc().parent(child), Some(root));
        assert!(session
            .doc()
            .entity(root)
            .map(|node| node.children.contains(&child))
            .unwrap_or(false));
        assert_eq!(
            session.doc().entity(child).map(|node| node.transform),
            Some(Transform::IDENTITY)
        );
        assert!(session.doc().check_integrity().is_empty());
    }

    #[test]
    fn every_add_kind_has_valid_unique_default_components() {
        for kind in AddKind::ALL {
            let components = default_components(kind, ViewMode::TwoD, Color::WHITE);
            let mut keys = HashSet::new();
            for component in &components {
                assert!(
                    keys.insert(component.key()),
                    "duplicate component key for {kind:?}"
                );
            }
            assert_eq!(
                components.len(),
                keys.len(),
                "component keys must be unique for {kind:?}"
            );
        }
        let cube = default_components(AddKind::Cube, ViewMode::ThreeD, Color::WHITE);
        assert!(matches!(
            cube.as_slice(),
            [ComponentData::Mesh3d(Mesh3dData {
                mesh: MeshSource::Primitive(PrimitiveShape::Cuboid { .. }),
                ..
            })]
        ));
        assert!(matches!(
            default_components(AddKind::Camera2d, ViewMode::TwoD, Color::WHITE).as_slice(),
            [ComponentData::Camera2d]
        ));
        assert!(matches!(
            default_components(AddKind::PointLight, ViewMode::ThreeD, Color::WHITE).as_slice(),
            [ComponentData::PointLight(_)]
        ));
    }

    fn geom(id: EntityId, depth: usize, top: f32, bottom: f32) -> RowGeom {
        RowGeom {
            id,
            depth,
            rect: Rect::from_min_max(Pos2::new(0.0, top), Pos2::new(260.0, bottom)),
        }
    }

    #[test]
    fn drop_targets_cover_child_and_sibling_zones() {
        let viewport = Rect::from_min_max(Pos2::new(0.0, 90.0), Pos2::new(260.0, 300.0));
        let rows = vec![geom(1, 0, 100.0, 126.0), geom(2, 1, 126.0, 152.0)];
        assert_eq!(
            drop_target_at(Pos2::new(100.0, 102.0), &rows, viewport),
            Some(DropTarget::Before(1))
        );
        assert_eq!(
            drop_target_at(Pos2::new(100.0, 113.0), &rows, viewport),
            Some(DropTarget::Inside(1))
        );
        assert_eq!(
            drop_target_at(Pos2::new(100.0, 124.0), &rows, viewport),
            Some(DropTarget::After(1))
        );
        assert_eq!(
            drop_target_at(Pos2::new(100.0, 151.0), &rows, viewport),
            Some(DropTarget::After(2))
        );
        assert_eq!(
            drop_target_at(Pos2::new(100.0, 200.0), &rows, viewport),
            Some(DropTarget::RootsEnd)
        );
        assert_eq!(
            drop_target_at(Pos2::new(100.0, 80.0), &rows, viewport),
            None
        );
        assert_eq!(
            drop_target_at(Pos2::new(400.0, 113.0), &rows, viewport),
            None
        );

        // A gap between two rows reorders next to the upper row.
        let gapped = vec![geom(1, 0, 100.0, 120.0), geom(2, 0, 130.0, 150.0)];
        assert_eq!(
            drop_target_at(Pos2::new(100.0, 125.0), &gapped, viewport),
            Some(DropTarget::After(1))
        );
    }

    #[test]
    fn dropping_reorders_and_undoes_as_one_entry() {
        let mut doc = SceneDoc::new("Drop");
        let a = doc.add_entity("A", None);
        let b = doc.add_entity("B", None);
        let c = doc.add_entity("C", None);
        let mut session = Session::new(doc);

        reparent_for_drop(&mut session, c, DropTarget::Before(a)).expect("reorder");
        assert_eq!(session.doc().roots, vec![c, a, b]);
        assert_eq!(session.undo_label(), Some("Reparent C"));
        session.undo();
        assert_eq!(session.doc().roots, vec![a, b, c]);

        reparent_for_drop(&mut session, c, DropTarget::After(a)).expect("reorder after");
        assert_eq!(session.doc().roots, vec![a, c, b]);

        reparent_for_drop(&mut session, c, DropTarget::Before(a)).expect("to root start");
        assert_eq!(session.doc().roots, vec![c, a, b]);
    }

    #[test]
    fn reparenting_into_a_child_rejects_cycles_without_undo() {
        let mut doc = SceneDoc::new("Cycle");
        let root = doc.add_entity("Root", None);
        let child = doc.add_entity("Child", Some(root));
        let mut session = Session::new(doc);

        let error = reparent_for_drop(&mut session, root, DropTarget::Inside(child))
            .expect_err("cycle must be rejected");
        assert!(matches!(error, SceneError::Cycle { .. }));
        assert!(!session.can_undo());
        assert_eq!(session.doc().roots, vec![root]);

        let error = reparent_for_drop(&mut session, root, DropTarget::Inside(root))
            .expect_err("self parent must be rejected");
        assert!(matches!(error, SceneError::SelfParent(_)));
    }

    #[test]
    fn roots_end_moves_a_child_out_of_its_parent() {
        let mut doc = SceneDoc::new("Move");
        let a = doc.add_entity("A", None);
        let b = doc.add_entity("B", Some(a));
        let mut session = Session::new(doc);
        reparent_for_drop(&mut session, b, DropTarget::RootsEnd).expect("move to roots");
        assert_eq!(session.doc().roots, vec![a, b]);
        assert_eq!(session.doc().parent(b), None);
        assert!(session.doc().check_integrity().is_empty());
    }

    #[test]
    fn short_labels_truncate_on_char_boundaries() {
        assert_eq!(short_label("Camera", 10), "Camera");
        assert_eq!(short_label("A very long entity name", 8), "A very …");
    }

    #[test]
    fn clicks_select_toggle_and_shift_extend() {
        let mut selection = Selection::default();
        let flat = vec![1, 2, 3, 4];
        let mut anchor = None;
        apply_click(&mut selection, &flat, 2, false, false, &mut anchor);
        assert_eq!(anchor, Some(2));
        assert!(selection.contains(2));

        apply_click(&mut selection, &flat, 4, false, true, &mut anchor);
        assert_eq!(selection.len(), 3);
        assert!(selection.contains(2) && selection.contains(3) && selection.contains(4));
        assert_eq!(selection.primary(), Some(4));

        apply_click(&mut selection, &flat, 1, true, false, &mut anchor);
        assert!(selection.contains(1));
        apply_click(&mut selection, &flat, 1, true, false, &mut anchor);
        assert!(!selection.contains(1));
    }

    #[test]
    fn rename_commits_trimmed_and_empty_names_with_warning() {
        use crate::state::{ExportState, UiState};
        use crate::texture_cache::TextureCache;
        use crate::toast::Toasts;
        use bevy_forge_core::AssetIndex;

        let mut doc = SceneDoc::new("Rename");
        let entity = doc.add_entity("Old", None);
        let mut session = Session::new(doc);
        let assets = AssetIndex::default();
        let mut textures = TextureCache::new();
        let mut ui_state = UiState::default();
        let mut toasts = Toasts::new();
        let mut export = ExportState::default();
        let mut state = HierarchyPanelState::default();
        {
            let mut cx = EditorContext {
                session: &mut session,
                project: None,
                assets: &assets,
                textures: &mut textures,
                ui: &mut ui_state,
                toasts: &mut toasts,
                export: &mut export,
            };
            begin_rename(&mut cx, &mut state, entity);
            assert_eq!(state.renaming, Some(entity));
            assert!(state.rename_focus);
            state.rename_buffer = "  New Name  ".into();
            commit_rename(&mut cx, &mut state);
        }
        assert_eq!(state.renaming, None);
        assert_eq!(
            session.doc().entity(entity).map(|node| node.name.as_str()),
            Some("New Name")
        );
        assert_eq!(session.undo_label(), Some("Rename"));
        assert!(toasts.is_empty());

        {
            let mut cx = EditorContext {
                session: &mut session,
                project: None,
                assets: &assets,
                textures: &mut textures,
                ui: &mut ui_state,
                toasts: &mut toasts,
                export: &mut export,
            };
            begin_rename(&mut cx, &mut state, entity);
            state.rename_buffer = "   ".into();
            commit_rename(&mut cx, &mut state);
        }
        assert_eq!(
            session.doc().entity(entity).map(|node| node.name.as_str()),
            Some("Entity")
        );
        assert_eq!(toasts.len(), 1);
    }
}
