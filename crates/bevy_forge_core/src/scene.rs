//! Scene document model and structural operations.
//!
//! A scene is a forest of entities. Every entity has a mandatory local transform
//! and an ordered list of optional components. `entities` preserves insertion order
//! for stable serialization; display order is defined by `roots` and each node's
//! `children` list.

use crate::components::{ComponentData, VisibilityMode};
use crate::error::SceneError;
use crate::math::{Bounds2, Transform, Vec2};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

/// Stable identifier of an entity inside a single scene file.
pub type EntityId = u64;

pub const FORMAT_VERSION: u32 = 1;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EntityNode {
    pub id: EntityId,
    pub name: String,
    pub parent: Option<EntityId>,
    pub children: Vec<EntityId>,
    pub transform: Transform,
    pub components: Vec<ComponentData>,
    /// Editor-only lock: the entity cannot be transformed by viewport gizmos.
    #[serde(default)]
    pub locked: bool,
}

impl EntityNode {
    pub fn has_component(&self, key: &str) -> bool {
        self.components
            .iter()
            .any(|component| component.key() == key)
    }

    pub fn component(&self, key: &str) -> Option<&ComponentData> {
        self.components
            .iter()
            .find(|component| component.key() == key)
    }

    pub fn component_mut(&mut self, key: &str) -> Option<&mut ComponentData> {
        self.components
            .iter_mut()
            .find(|component| component.key() == key)
    }

    pub fn visibility(&self) -> VisibilityMode {
        match self.component("visibility") {
            Some(ComponentData::Visibility(mode)) => *mode,
            _ => VisibilityMode::Inherited,
        }
    }

    pub fn is_hidden(&self) -> bool {
        self.visibility() == VisibilityMode::Hidden
    }

    pub fn has_component_kind(&self, kind: crate::components::ComponentKind) -> bool {
        self.components
            .iter()
            .any(|component| component.kind() == Some(kind))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SceneStats {
    pub entities: usize,
    pub roots: usize,
    pub sprites: usize,
    pub meshes: usize,
    pub lights: usize,
    pub cameras: usize,
    pub custom_components: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SceneDoc {
    pub format_version: u32,
    pub name: String,
    pub entities: IndexMap<EntityId, EntityNode>,
    pub roots: Vec<EntityId>,
    pub next_id: EntityId,
}

impl Default for SceneDoc {
    fn default() -> Self {
        Self::new("Untitled")
    }
}

impl SceneDoc {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            format_version: FORMAT_VERSION,
            name: name.into(),
            entities: IndexMap::new(),
            roots: Vec::new(),
            next_id: 1,
        }
    }

    /// Add an empty entity (identity transform, no components) as a root or child.
    pub fn add_entity(&mut self, name: impl Into<String>, parent: Option<EntityId>) -> EntityId {
        let id = self.allocate_entity_id();
        let node = EntityNode {
            id,
            name: name.into(),
            parent,
            children: Vec::new(),
            transform: Transform::IDENTITY,
            components: Vec::new(),
            locked: false,
        };
        self.insert_entity(node, parent, None)
    }

    /// Insert a prepared node under `parent` at `index` (append when `None`).
    ///
    /// The node's `id` must be unique and its `children` are preserved as-is; the
    /// caller is responsible for inserting descendants. `next_id` is advanced past
    /// the inserted id.
    pub fn insert_entity(
        &mut self,
        mut node: EntityNode,
        parent: Option<EntityId>,
        index: Option<usize>,
    ) -> EntityId {
        let id = if self.entities.contains_key(&node.id) {
            // Hand-edited files and third-party callers may provide a duplicate
            // id; never overwrite an existing entity.
            self.allocate_entity_id()
        } else {
            node.id
        };
        node.id = id;
        // A missing parent is treated as a root insert instead of panicking; the
        // editor normally supplies valid parents, but public callers should not
        // be able to crash the process.
        let parent = parent.filter(|parent_id| self.entities.contains_key(parent_id));
        node.parent = parent;
        self.next_id = match id.checked_add(1) {
            Some(next) => self.next_id.max(next),
            None => self.next_id,
        };
        let siblings = match parent {
            Some(parent_id) => self
                .entity_mut(parent_id)
                .map(|parent_node| &mut parent_node.children)
                .expect("insert_entity: parent must exist"),
            None => &mut self.roots,
        };
        let index = index.unwrap_or(siblings.len()).min(siblings.len());
        siblings.insert(index, id);
        self.entities.insert(id, node);
        id
    }

    /// Remove an entity and all descendants. Returns removed ids depth-first.
    pub fn remove_entity(&mut self, id: EntityId) -> Vec<EntityId> {
        let mut removed = Vec::new();
        self.collect_subtree_ids(id, &mut removed);
        if removed.is_empty() {
            return removed;
        }
        let parent = self.entity(id).and_then(|node| node.parent);
        match parent {
            Some(parent_id) => {
                if let Some(parent_node) = self.entity_mut(parent_id) {
                    parent_node.children.retain(|child| *child != id);
                }
            }
            None => self.roots.retain(|root| *root != id),
        }
        for removed_id in &removed {
            self.entities.shift_remove(removed_id);
        }
        removed
    }

    /// Deep-copy an entity (and its subtree), inserting the copy right after the
    /// original among its siblings. The copy's name is suffixed with `" Copy"`.
    pub fn duplicate_entity(&mut self, id: EntityId) -> Option<EntityId> {
        let original = self.entity(id)?.clone();
        let parent = original.parent;
        let sibling_index = self
            .siblings(parent)
            .iter()
            .position(|sibling| *sibling == id)
            .unwrap_or(0);
        let mut visited = HashSet::new();
        let new_id = self.clone_subtree(id, parent, sibling_index + 1, true, &mut visited)?;
        Some(new_id)
    }

    /// Move `id` under `new_parent` (or to the roots) at `index`.
    ///
    /// Fails when the entity would become its own ancestor, when either entity is
    /// missing, or when `new_parent` is the entity itself.
    pub fn reparent(
        &mut self,
        id: EntityId,
        new_parent: Option<EntityId>,
        index: Option<usize>,
    ) -> Result<(), SceneError> {
        if self.entity(id).is_none() {
            return Err(SceneError::EntityNotFound(id));
        }
        if new_parent == Some(id) {
            return Err(SceneError::SelfParent(id));
        }
        if let Some(parent_id) = new_parent {
            if self.entity(parent_id).is_none() {
                return Err(SceneError::ParentNotFound(parent_id));
            }
            if self.is_ancestor(id, parent_id) {
                return Err(SceneError::Cycle {
                    entity: id,
                    parent: parent_id,
                });
            }
        }
        let old_parent = self.entity(id).and_then(|node| node.parent);
        // Detach first so index calculations are relative to the destination list.
        match old_parent {
            Some(parent_id) => {
                if let Some(parent_node) = self.entity_mut(parent_id) {
                    parent_node.children.retain(|child| *child != id);
                }
            }
            None => self.roots.retain(|root| *root != id),
        }
        if let Some(node) = self.entity_mut(id) {
            node.parent = new_parent;
        }
        let siblings = match new_parent {
            Some(parent_id) => self
                .entity_mut(parent_id)
                .map(|parent_node| &mut parent_node.children)
                .ok_or(SceneError::ParentNotFound(parent_id))?,
            None => &mut self.roots,
        };
        let index = index.unwrap_or(siblings.len()).min(siblings.len());
        siblings.insert(index, id);
        Ok(())
    }

    pub fn entity(&self, id: EntityId) -> Option<&EntityNode> {
        self.entities.get(&id)
    }

    pub fn entity_mut(&mut self, id: EntityId) -> Option<&mut EntityNode> {
        self.entities.get_mut(&id)
    }

    pub fn parent(&self, id: EntityId) -> Option<EntityId> {
        self.entity(id).and_then(|node| node.parent)
    }

    /// Children of an entity, or the scene roots when `parent` is `None`.
    pub fn siblings(&self, parent: Option<EntityId>) -> &[EntityId] {
        match parent {
            Some(parent_id) => self
                .entity(parent_id)
                .map(|node| node.children.as_slice())
                .unwrap_or(&[]),
            None => &self.roots,
        }
    }

    /// World transform of the entity's parent (identity for roots).
    pub fn parent_world_transform(&self, id: EntityId) -> Transform {
        let mut chain = Vec::new();
        let mut seen = HashSet::new();
        let mut current = self.entity(id).and_then(|node| node.parent);
        while let Some(parent_id) = current {
            if !seen.insert(parent_id) {
                break;
            }
            let Some(node) = self.entity(parent_id) else {
                break;
            };
            chain.push(node.transform);
            current = node.parent;
        }
        let mut world = Transform::IDENTITY;
        for transform in chain.into_iter().rev() {
            world = Transform::compose(world, transform);
        }
        world
    }

    /// World transform of an entity, or `None` when the id is unknown.
    pub fn world_transform(&self, id: EntityId) -> Option<Transform> {
        let local = self.entity(id)?.transform;
        Some(Transform::compose(self.parent_world_transform(id), local))
    }

    /// True when `ancestor` is an ancestor of (or equal to) `descendant`.
    ///
    /// Uses a visited set instead of a fixed depth cap, so arbitrarily deep valid
    /// hierarchies are handled and `reparent` cannot create a cycle at depth 257.
    pub fn is_ancestor(&self, ancestor: EntityId, descendant: EntityId) -> bool {
        if ancestor == descendant {
            return true;
        }
        let mut seen = HashSet::new();
        let mut current = self.parent(descendant);
        while let Some(id) = current {
            if !seen.insert(id) {
                // Pre-existing cycle that does not contain `ancestor`.
                return false;
            }
            if id == ancestor {
                return true;
            }
            current = self.parent(id);
        }
        false
    }

    /// Entity ids in depth-first display order.
    pub fn depth_first_ids(&self) -> Vec<EntityId> {
        let mut out = Vec::with_capacity(self.entities.len());
        for root in &self.roots {
            self.collect_subtree_ids(*root, &mut out);
        }
        out
    }

    pub fn find_by_name(&self, name: &str) -> Option<EntityId> {
        self.entities
            .values()
            .find(|node| node.name == name)
            .map(|node| node.id)
    }

    /// World-space bounds of the scene's 2D content, used by "fit view".
    ///
    /// Sprites use their custom size or a 1x1 fallback; text uses an estimate based
    /// on glyph count. Entities without 2D content are ignored.
    pub fn bounds_2d(&self) -> Bounds2 {
        let mut bounds = Bounds2::empty();
        for node in self.entities.values() {
            let world = self.world_transform(node.id).unwrap_or(node.transform);
            let size = match node.component("sprite") {
                Some(ComponentData::Sprite(sprite)) => {
                    Some(sprite.custom_size.unwrap_or_else(|| Vec2::new(1.0, 1.0)))
                }
                _ => match node.component("text2d") {
                    Some(ComponentData::Text2d(text)) => {
                        let width = (text.text.chars().count() as f32 * text.font_size * 0.55)
                            .max(text.font_size);
                        Some(Vec2::new(width, text.font_size * 1.4))
                    }
                    _ => None,
                },
            };
            if let Some(size) = size {
                let center = Vec2::new(world.translation.x, world.translation.y);
                let scaled = Vec2::new(size.x * world.scale.x, size.y * world.scale.y);
                bounds = bounds.union(Bounds2::from_center_size(center, scaled));
            }
        }
        if bounds.is_empty() {
            Bounds2::from_center_size(Vec2::ZERO, Vec2::splat(10.0))
        } else {
            bounds
        }
    }

    /// Add a component, refusing duplicates of the same component key.
    pub fn add_component(&mut self, id: EntityId, component: ComponentData) -> bool {
        let Some(node) = self.entity_mut(id) else {
            return false;
        };
        let key = component.key();
        if node.has_component(&key) {
            return false;
        }
        node.components.push(component);
        true
    }

    /// Remove the component at `index`; returns it when it existed.
    pub fn remove_component(&mut self, id: EntityId, index: usize) -> Option<ComponentData> {
        let node = self.entity_mut(id)?;
        if index < node.components.len() {
            Some(node.components.remove(index))
        } else {
            None
        }
    }

    /// Replace the component with the same key, or append it when absent.
    pub fn set_component(&mut self, id: EntityId, component: ComponentData) -> bool {
        let Some(node) = self.entity_mut(id) else {
            return false;
        };
        let key = component.key();
        if let Some(existing) = node
            .components
            .iter_mut()
            .find(|existing| existing.key() == key)
        {
            *existing = component;
        } else {
            node.components.push(component);
        }
        true
    }

    pub fn rename(&mut self, id: EntityId, name: impl Into<String>) -> bool {
        match self.entity_mut(id) {
            Some(node) => {
                node.name = name.into();
                true
            }
            None => false,
        }
    }

    /// Toggle between hidden and visible (used by the hierarchy eye button).
    pub fn toggle_hidden(&mut self, id: EntityId) -> bool {
        let Some(node) = self.entity_mut(id) else {
            return false;
        };
        let hidden = matches!(
            node.component("visibility"),
            Some(ComponentData::Visibility(VisibilityMode::Hidden))
        );
        if hidden {
            node.components
                .retain(|component| component.key() != "visibility");
        } else {
            node.components
                .retain(|component| component.key() != "visibility");
            node.components
                .push(ComponentData::Visibility(VisibilityMode::Hidden));
        }
        true
    }

    pub fn stats(&self) -> SceneStats {
        let mut stats = SceneStats {
            entities: self.entities.len(),
            roots: self.roots.len(),
            ..Default::default()
        };
        for node in self.entities.values() {
            for component in &node.components {
                match component {
                    ComponentData::Sprite(_) => stats.sprites += 1,
                    ComponentData::Mesh3d(_) => stats.meshes += 1,
                    ComponentData::PointLight(_) | ComponentData::DirectionalLight(_) => {
                        stats.lights += 1
                    }
                    ComponentData::Camera2d | ComponentData::Camera3d => stats.cameras += 1,
                    ComponentData::Custom(_) => stats.custom_components += 1,
                    _ => {}
                }
            }
        }
        stats
    }

    /// Structural invariant check used by tests and by `forge validate`.
    pub fn check_integrity(&self) -> Vec<String> {
        let mut problems = Vec::new();
        for (id, node) in &self.entities {
            if node.id != *id {
                problems.push(format!("entity {id}: node id mismatch ({})", node.id));
            }
            if node.parent.is_some() && !self.entities.contains_key(&node.parent.unwrap()) {
                problems.push(format!("entity {id}: parent does not exist"));
            }
            for child in &node.children {
                let Some(child_node) = self.entities.get(child) else {
                    problems.push(format!("entity {id}: child {child} does not exist"));
                    continue;
                };
                if child_node.parent != Some(*id) {
                    problems.push(format!("entity {id}: child {child} has wrong parent"));
                }
            }
        }
        for root in &self.roots {
            match self.entities.get(root) {
                None => problems.push(format!("root {root} does not exist")),
                Some(node) if node.parent.is_some() => {
                    problems.push(format!("root {root} has a parent"))
                }
                _ => {}
            }
        }
        let referenced: usize = self.entities.values().map(|n| n.children.len()).sum();
        if referenced + self.roots.len() != self.entities.len() {
            problems.push("entity reference count does not match entity count".into());
        }
        problems
    }

    /// Allocate an unused id, repairing a corrupt `next_id` instead of reusing
    /// or overwriting an existing entity.
    fn allocate_entity_id(&mut self) -> EntityId {
        let start = self.next_id.max(1);
        let mut candidate = start;
        loop {
            if !self.entities.contains_key(&candidate) {
                self.next_id = candidate.checked_add(1).unwrap_or(candidate);
                return candidate;
            }
            candidate = match candidate.checked_add(1) {
                Some(next) => next,
                None => 1,
            };
            if candidate == start {
                panic!("scene has no free entity ids");
            }
        }
    }

    fn collect_subtree_ids(&self, id: EntityId, out: &mut Vec<EntityId>) {
        let mut stack = vec![id];
        let mut visited = HashSet::new();
        while let Some(current) = stack.pop() {
            if !visited.insert(current) {
                continue;
            }
            if let Some(node) = self.entity(current) {
                out.push(current);
                for child in node.children.iter().rev() {
                    stack.push(*child);
                }
            }
        }
    }

    fn clone_subtree(
        &mut self,
        source_id: EntityId,
        new_parent: Option<EntityId>,
        index: usize,
        rename: bool,
        visited: &mut HashSet<EntityId>,
    ) -> Option<EntityId> {
        if !visited.insert(source_id) {
            return None;
        }
        let source = self.entity(source_id)?.clone();
        let new_id = self.allocate_entity_id();
        let mut copy = source.clone();
        copy.id = new_id;
        copy.parent = new_parent;
        copy.children.clear();
        if rename {
            copy.name = format!("{} Copy", source.name);
        }
        self.insert_entity(copy, new_parent, Some(index));
        for child in &source.children {
            // `insert_entity` links each copy into its parent's `children` list.
            self.clone_subtree(*child, Some(new_id), usize::MAX, false, visited)?;
        }
        Some(new_id)
    }
}
