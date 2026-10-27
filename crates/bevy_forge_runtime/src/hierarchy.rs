//! Live hierarchy panel.
//!
//! Collects the scene tree from `ChildOf` / `Children`, renders it as an
//! indented, scrollable [`ListBox`] inside the left [`HierarchyPanel`] and binds
//! row activation to [`Selection`].
//!
//! The panel is rebuilt only when the scene snapshot changes. Editor-owned UI
//! entities, observers and window entities are not part of the scene snapshot,
//! so rebuilding the panel can never feed back into itself.

use std::collections::HashSet;

use bevy::{
    picking::hover::Hovered,
    prelude::*,
    text::FontSize,
    ui::{ScrollPosition, Selected},
    ui_widgets::{ListBox, ListItem, ScrollArea, ValueChange},
};

use crate::{
    plugin::{editor_active, Selection},
    ui::{HierarchyPanel, UiTheme},
};

/// Largest depth a hierarchy row may have. Deeper descendants are not listed.
const MAX_DEPTH: usize = 64;

/// One row of the hierarchy tree, in render order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HierarchyRowData {
    /// Entity this row represents.
    pub entity: Entity,
    /// Display name: the entity's `Name`, or `Entity#{index}` when missing.
    pub name: String,
    /// Zero-based depth. Roots have depth `0`.
    pub depth: usize,
}

/// Marker component on a list row, mapping it to the scene entity it selects.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct HierarchyRow {
    /// Scene entity selected when this row is activated.
    pub target: Entity,
}

/// Marker for the single list entity inside the hierarchy panel.
#[derive(Component)]
struct HierarchyList;

/// One collected tree row including its parent, used for snapshot comparison.
#[derive(Debug, Clone, PartialEq, Eq)]
struct TreeRow {
    entity: Entity,
    name: String,
    parent: Option<Entity>,
    depth: usize,
}

/// Snapshot of the last rendered tree: `(entity, name, parent, depth)` in render order.
#[derive(Resource, Default)]
struct HierarchyTreeState {
    signature: Vec<(Entity, String, Option<Entity>, usize)>,
    rows: usize,
    roots: usize,
}

/// Adds the live hierarchy panel.
pub struct HierarchyPlugin;

impl Plugin for HierarchyPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<HierarchyTreeState>().add_systems(
            Update,
            (rebuild_hierarchy, sync_selected_rows, style_hierarchy_rows)
                .chain()
                .run_if(editor_active),
        );
    }
}

/// Collects the full world tree: roots first, children in `Children` order.
///
/// Roots are entities without `ChildOf`, sorted by [`Entity`]. Unnamed entities
/// fall back to `Entity#{index}`. A visited set prevents duplicate rows and a
/// depth cap of [`MAX_DEPTH`] prevents pathological trees from stalling the UI.
pub fn collect_rows(world: &mut World) -> Vec<HierarchyRowData> {
    collect_tree(world, false)
        .into_iter()
        .map(|row| HierarchyRowData {
            entity: row.entity,
            name: row.name,
            depth: row.depth,
        })
        .collect()
}

/// Collects the scene tree: only named, non-UI spatial entities may be roots.
///
/// Children of a scene root are listed regardless of whether they have a
/// `Name`, so unnamed scene children still show up with the index fallback.
fn collect_scene_rows(world: &World) -> Vec<TreeRow> {
    collect_tree(world, true)
}

/// Shared tree walk.
///
/// When `scene_only` is set, roots additionally require `Name` and reject
/// `Node`, which keeps the editor UI, global observers and window entities out
/// of the hierarchy (and out of the rebuild snapshot).
fn collect_tree(world: &World, scene_only: bool) -> Vec<TreeRow> {
    let mut roots: Vec<Entity> = world
        .iter_entities()
        .filter_map(|entity| {
            let id = entity.id();
            if entity.get::<ChildOf>().is_some() {
                return None;
            }
            if scene_only && !is_scene_root(world, id) {
                return None;
            }
            Some(id)
        })
        .collect();
    roots.sort();

    let mut rows = Vec::new();
    let mut visited = HashSet::new();
    for root in roots {
        push_subtree(world, root, None, 0, &mut visited, &mut rows);
    }
    rows
}

/// Whether an entity is a root of the editable scene rather than of the editor
/// or of an engine-internal helper (UI nodes, observers, window and gizmo
/// renderer entities, ...).
fn is_scene_root(world: &World, entity: Entity) -> bool {
    world.get::<Name>(entity).is_some()
        && world.get::<Transform>(entity).is_some()
        && world.get::<Node>(entity).is_none()
}

/// Depth-first, in-order push of one entity and its descendants.
fn push_subtree(
    world: &World,
    entity: Entity,
    parent: Option<Entity>,
    depth: usize,
    visited: &mut HashSet<Entity>,
    rows: &mut Vec<TreeRow>,
) {
    if depth > MAX_DEPTH || !visited.insert(entity) {
        return;
    }

    let name = world
        .get::<Name>(entity)
        .map(|name| name.as_str().to_owned())
        .unwrap_or_else(|| format!("Entity#{}", entity.index()));
    let children: Vec<Entity> = world
        .get::<Children>(entity)
        .map(|children| children.to_vec())
        .unwrap_or_default();

    rows.push(TreeRow {
        entity,
        name,
        parent,
        depth,
    });

    if depth >= MAX_DEPTH {
        return;
    }
    for child in children {
        push_subtree(world, child, Some(entity), depth + 1, visited, rows);
    }
}

/// Rebuilds the panel contents when the scene tree snapshot changes.
///
/// This is an exclusive system so the old list is despawned and the new one is
/// spawned in the same tick: `sync_selected_rows` never observes stale rows and
/// a rebuild can never run twice for one snapshot.
fn rebuild_hierarchy(world: &mut World) {
    let rows = collect_scene_rows(world);
    let root_count = rows.iter().filter(|row| row.depth == 0).count();
    let signature: Vec<(Entity, String, Option<Entity>, usize)> = rows
        .iter()
        .map(|row| (row.entity, row.name.clone(), row.parent, row.depth))
        .collect();

    let previous = {
        let state = world.resource::<HierarchyTreeState>();
        (state.signature.clone(), state.rows, state.roots)
    };
    if previous.0 == signature {
        return;
    }

    let panel = world
        .query_filtered::<Entity, With<HierarchyPanel>>()
        .iter(world)
        .next();
    let Some(panel) = panel else {
        return;
    };

    let theme = world.resource::<UiTheme>().clone();
    let selection = *world.resource::<Selection>();

    // Drop the previous list (and its rows) before re-populating the panel.
    let mut list_query = world.query_filtered::<Entity, With<HierarchyList>>();
    let old_lists: Vec<Entity> = list_query.iter(world).collect();
    drop(list_query);
    for list in old_lists {
        world.despawn(list);
    }
    // The shell's placeholder ("Waiting for scene...") is replaced by the list.
    world.entity_mut(panel).despawn_children();

    let header = world
        .spawn(hierarchy_label("Hierarchy", 14.0, theme.text))
        .id();
    world.entity_mut(panel).add_child(header);

    let list = world
        .spawn((
            HierarchyList,
            ListBox,
            ScrollArea,
            ScrollPosition::default(),
            Node {
                width: percent(100),
                flex_grow: 1.0,
                flex_direction: FlexDirection::Column,
                overflow: Overflow::scroll_y(),
                ..default()
            },
            BackgroundColor(Color::NONE),
        ))
        .id();
    world.entity_mut(list).observe(hierarchy_row_activated);
    world.entity_mut(panel).add_child(list);

    for row in &rows {
        let is_selected = selection.0 == Some(row.entity);
        let row_entity = world
            .spawn((
                ListItem,
                HierarchyRow { target: row.entity },
                Node {
                    width: percent(100),
                    height: px(22.0),
                    flex_shrink: 0.0,
                    padding: UiRect::left(px(6.0 + row.depth as f32 * 14.0)),
                    align_items: AlignItems::Center,
                    ..default()
                },
                BackgroundColor(if is_selected {
                    theme.row_selected
                } else {
                    Color::NONE
                }),
                Hovered::default(),
            ))
            .id();
        if is_selected {
            world.entity_mut(row_entity).insert(Selected);
        }

        let text = world
            .spawn(hierarchy_label(
                row.name.clone(),
                13.0,
                if is_selected {
                    theme.text
                } else {
                    theme.text_muted
                },
            ))
            .id();
        world.entity_mut(row_entity).add_child(text);
        world.entity_mut(list).add_child(row_entity);
    }

    let count_changed = previous.1 != rows.len() || previous.2 != root_count;
    *world.resource_mut::<HierarchyTreeState>() = HierarchyTreeState {
        signature,
        rows: rows.len(),
        roots: root_count,
    };
    if count_changed || previous.1 == 0 {
        info!("hierarchy: {} rows, {} roots", rows.len(), root_count);
        debug!(
            "hierarchy rows: {:?}",
            rows.iter().map(|row| row.name.as_str()).collect::<Vec<_>>()
        );
    }
}

/// Creates a plain editor label bundle.
fn hierarchy_label(value: impl Into<String>, size: f32, color: Color) -> impl Bundle {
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

/// Observer on the list entity: a committed row activation selects its target.
fn hierarchy_row_activated(
    change: On<ValueChange<Entity>>,
    rows: Query<&HierarchyRow>,
    mut selection: ResMut<Selection>,
) {
    let value = change.event().value;
    let Ok(row) = rows.get(value) else {
        return;
    };
    if selection.0 != Some(row.target) {
        selection.0 = Some(row.target);
    }
}

/// Keeps the widget's `Selected` marker in sync with [`Selection`].
fn sync_selected_rows(
    mut commands: Commands,
    selection: Res<Selection>,
    rows: Query<(Entity, &HierarchyRow, Has<Selected>)>,
) {
    for (entity, row, selected) in &rows {
        let should_select = selection.0 == Some(row.target);
        if should_select && !selected {
            commands.entity(entity).insert(Selected);
        } else if !should_select && selected {
            commands.entity(entity).remove::<Selected>();
        }
    }
}

/// Styles rows from [`UiTheme`] using the `Selected` marker and pointer hover.
fn style_hierarchy_rows(
    theme: Res<UiTheme>,
    selection: Res<Selection>,
    mut rows: Query<(
        &HierarchyRow,
        &mut BackgroundColor,
        Has<Selected>,
        &Hovered,
        &Children,
    )>,
    mut texts: Query<&mut TextColor>,
) {
    for (row, mut background, selected, hovered, children) in &mut rows {
        let is_selected = selected || selection.0 == Some(row.target);
        let is_hovered = hovered.get() && !is_selected;
        let background_color = if is_selected {
            theme.row_selected
        } else if is_hovered {
            theme.row_hover
        } else {
            Color::NONE
        };
        if background.0 != background_color {
            background.0 = background_color;
        }

        let text_color = if is_selected || is_hovered {
            theme.text
        } else {
            theme.text_muted
        };
        for child in children.iter() {
            if let Ok(mut color) = texts.get_mut(child) {
                if color.0 != text_color {
                    color.0 = text_color;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Keeps only the rows for entities spawned by a test.
    ///
    /// A bare [`World`] can contain internal entities (for example the reserved
    /// index-zero entity); they are valid hierarchy roots but not part of these
    /// focused ordering tests.
    fn rows_for(world: &mut World, entities: &[Entity]) -> Vec<HierarchyRowData> {
        collect_rows(world)
            .into_iter()
            .filter(|row| entities.contains(&row.entity))
            .collect()
    }

    #[test]
    fn collect_rows_walks_three_levels_in_children_order() {
        let mut world = World::new();
        let root = world.spawn(Name::new("Root")).id();
        let child = world.spawn((Name::new("Child"), ChildOf(root))).id();
        let grandchild = world.spawn((Name::new("Grandchild"), ChildOf(child))).id();
        let sibling = world.spawn((Name::new("Sibling"), ChildOf(root))).id();

        let rows = rows_for(&mut world, &[root, child, grandchild, sibling]);
        let order: Vec<(&str, usize)> = rows
            .iter()
            .map(|row| (row.name.as_str(), row.depth))
            .collect();
        assert_eq!(
            order,
            vec![("Root", 0), ("Child", 1), ("Grandchild", 2), ("Sibling", 1),]
        );
        assert_eq!(rows[0].entity, root);
        assert_eq!(rows[1].entity, child);
        assert_eq!(rows[2].entity, grandchild);
        assert_eq!(rows[3].entity, sibling);
    }

    #[test]
    fn collect_rows_falls_back_to_entity_index() {
        let mut world = World::new();
        let root = world.spawn(Name::new("Root")).id();
        let unnamed_child = world.spawn(ChildOf(root)).id();
        let unnamed_root = world.spawn_empty().id();

        let rows = rows_for(&mut world, &[root, unnamed_child, unnamed_root]);
        assert_eq!(rows.len(), 3);
        let row = |entity: Entity| {
            rows.iter()
                .find(|row| row.entity == entity)
                .expect("row for entity")
        };
        assert_eq!(row(root).name, "Root");
        assert_eq!(row(root).depth, 0);
        assert_eq!(
            row(unnamed_child).name,
            format!("Entity#{}", unnamed_child.index())
        );
        assert_eq!(row(unnamed_child).depth, 1);
        assert_eq!(
            row(unnamed_root).name,
            format!("Entity#{}", unnamed_root.index())
        );
        assert_eq!(row(unnamed_root).depth, 0);
    }

    #[test]
    fn collect_rows_caps_depth_at_64() {
        let mut world = World::new();
        let mut parent = world.spawn(Name::new("0")).id();
        let mut chain = vec![parent];
        for depth in 1..70 {
            parent = world
                .spawn((Name::new(format!("{depth}")), ChildOf(parent)))
                .id();
            chain.push(parent);
        }

        let rows = rows_for(&mut world, &chain);
        assert_eq!(rows.len(), MAX_DEPTH + 1);
        assert_eq!(rows.last().expect("rows").depth, MAX_DEPTH);
        assert!(rows.iter().all(|row| row.depth <= MAX_DEPTH));
    }

    #[test]
    fn value_change_selects_the_row_target() {
        let mut world = World::new();
        world.init_resource::<Selection>();

        let list = world.spawn(HierarchyList).id();
        let target = world.spawn(Name::new("Target")).id();
        let row = world.spawn((ListItem, HierarchyRow { target })).id();
        world.entity_mut(list).observe(hierarchy_row_activated);

        world.trigger(ValueChange::<Entity> {
            source: list,
            value: row,
            is_final: true,
        });

        assert_eq!(world.resource::<Selection>().0, Some(target));
    }

    #[test]
    fn value_change_ignores_entities_without_a_row() {
        let mut world = World::new();
        world.init_resource::<Selection>();

        let list = world.spawn(HierarchyList).id();
        let stranger = world.spawn(Name::new("Stranger")).id();
        world.entity_mut(list).observe(hierarchy_row_activated);

        world.trigger(ValueChange::<Entity> {
            source: list,
            value: stranger,
            is_final: true,
        });

        assert_eq!(world.resource::<Selection>().0, None);
    }
}
