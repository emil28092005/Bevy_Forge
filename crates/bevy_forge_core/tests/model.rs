//! Public-API integration tests for the scene model (`bevy_forge_core::scene`).
//!
//! Every structural mutation is followed by a [`SceneDoc::check_integrity`] check
//! either directly or through the `assert_sound` helper.

mod common;

use bevy_forge_core::{
    components::{ComponentData, PrimitiveShape, VisibilityMode},
    math::{Bounds2, Color, Transform, Vec2, Vec3},
    EntityId, EntityNode, SceneDoc, SceneError, FORMAT_VERSION,
};

fn assert_sound(doc: &SceneDoc) {
    let problems = doc.check_integrity();
    assert!(
        problems.is_empty(),
        "scene {:?} has structural problems: {problems:?}",
        doc.name
    );
}

fn subtree_ids(doc: &SceneDoc, root: EntityId) -> Vec<EntityId> {
    let mut ids = Vec::new();
    fn walk(doc: &SceneDoc, id: EntityId, ids: &mut Vec<EntityId>) {
        if let Some(node) = doc.entity(id) {
            ids.push(id);
            for child in &node.children {
                walk(doc, *child, ids);
            }
        }
    }
    walk(doc, root, &mut ids);
    ids
}

fn text_component(text: &str, font_size: f32) -> ComponentData {
    ComponentData::Text2d(bevy_forge_core::Text2dData {
        text: text.to_string(),
        font_size,
        color: Color::WHITE,
    })
}

#[test]
fn add_entity_preserves_stable_ids_and_display_order() {
    let mut doc = SceneDoc::new("Order");
    assert_eq!(doc.format_version, FORMAT_VERSION);
    assert_eq!(doc.next_id, 1);

    let a = doc.add_entity("A", None);
    let b = doc.add_entity("B", None);
    let c = doc.add_entity("C", Some(a));
    let d = doc.add_entity("D", Some(a));

    assert_eq!((a, b, c, d), (1, 2, 3, 4));
    assert_eq!(doc.next_id, 5);
    assert_eq!(doc.roots, vec![a, b]);
    assert_eq!(doc.entity(a).unwrap().children, vec![c, d]);
    assert_eq!(doc.parent(c), Some(a));
    assert_eq!(doc.siblings(Some(a)), &[c, d]);
    assert_eq!(doc.siblings(None), &[a, b]);
    assert_eq!(doc.depth_first_ids(), vec![a, c, d, b]);
    assert_eq!(doc.entity(b).unwrap().parent, None);

    let stats = doc.stats();
    assert_eq!(stats.entities, 4);
    assert_eq!(stats.roots, 2);
    assert_sound(&doc);
}

#[test]
fn insert_entity_honours_parent_and_index_and_advances_next_id() {
    let mut doc = SceneDoc::new("Insert");
    let a = doc.add_entity("A", None);
    let b = doc.add_entity("B", None);

    let prepared = EntityNode {
        id: 50,
        name: "Inserted Root".into(),
        parent: Some(b), // overwritten by the parent argument
        children: Vec::new(),
        transform: Transform::from_xyz(7.0, 8.0, 9.0),
        components: vec![common::sprite(None, Some(Vec2::new(2.0, 2.0)))],
        locked: true,
    };
    let inserted = doc.insert_entity(prepared, None, Some(0));
    assert_eq!(inserted, 50);
    assert_eq!(doc.roots, vec![inserted, a, b]);
    assert_eq!(doc.entity(inserted).unwrap().parent, None);
    assert_eq!(doc.entity(inserted).unwrap().name, "Inserted Root");
    assert!(doc.entity(inserted).unwrap().locked);
    assert_eq!(
        doc.entity(inserted).unwrap().transform,
        Transform::from_xyz(7.0, 8.0, 9.0)
    );
    assert_eq!(doc.next_id, 51);
    assert_sound(&doc);

    // Appending under a parent, with an out-of-range index clamped to the end.
    let child = EntityNode {
        id: 60,
        name: "Inserted Child".into(),
        parent: None,
        children: Vec::new(),
        transform: Transform::IDENTITY,
        components: Vec::new(),
        locked: false,
    };
    let child = doc.insert_entity(child, Some(a), Some(usize::MAX));
    assert_eq!(child, 60);
    assert_eq!(doc.entity(a).unwrap().children, vec![child]);
    assert_eq!(doc.next_id, 61);
    assert_eq!(doc.add_entity("Next", None), 61);
    assert_sound(&doc);
}

#[test]
fn remove_entity_removes_the_subtree_and_never_reuses_ids() {
    let mut doc = SceneDoc::new("Remove");
    let a = doc.add_entity("A", None);
    let b = doc.add_entity("B", Some(a));
    let c = doc.add_entity("C", Some(a));
    let d = doc.add_entity("D", Some(b));
    doc.add_component(b, common::sprite(None, None));

    let removed = doc.remove_entity(a);
    assert_eq!(removed, vec![a, b, d, c]);
    assert!(removed.contains(&c));
    assert!(doc.entities.is_empty());
    assert!(doc.roots.is_empty());
    assert_eq!(doc.next_id, 5, "removal must not rewind id allocation");
    assert_sound(&doc);

    let next = doc.add_entity("New Root", None);
    assert_eq!(next, 5, "stable ids are never reused");
    assert!(doc.remove_entity(999).is_empty());
    assert_sound(&doc);

    // Removing a single child detaches it from its parent only.
    let child = doc.add_entity("Child", Some(next));
    assert_eq!(doc.remove_entity(child), vec![child]);
    assert!(doc.entity(next).unwrap().children.is_empty());
    assert!(doc.entity(next).is_some());
    assert_sound(&doc);
}

#[test]
fn duplicate_entity_deep_copies_the_subtree_with_new_ids_and_copy_name() {
    let mut doc = SceneDoc::new("Duplicate");
    let a = doc.add_entity("A", None);
    let b = doc.add_entity("B", Some(a));
    let c = doc.add_entity("C", Some(a));
    let d = doc.add_entity("D", Some(b));
    assert_eq!(doc.entity(c).unwrap().parent, Some(a));
    doc.entity_mut(a).unwrap().transform = Transform::from_xyz(1.0, 2.0, 3.0);
    doc.entity_mut(a).unwrap().locked = true;
    doc.add_component(
        b,
        common::sprite(Some("textures/hero.png"), Some(Vec2::new(8.0, 4.0))),
    );
    doc.add_component(d, common::custom("game::Health", &[("current", "10.0")]));

    let copy = doc.duplicate_entity(a).expect("existing entity duplicates");
    assert_eq!(
        doc.roots,
        vec![a, copy],
        "copy goes right after the original"
    );

    let copy_node = doc.entity(copy).unwrap();
    assert_eq!(copy_node.name, "A Copy");
    assert_eq!(copy_node.parent, None);
    assert!(copy_node.locked, "editor flags are copied");
    assert_eq!(copy_node.transform, Transform::from_xyz(1.0, 2.0, 3.0));
    assert_eq!(copy_node.components, doc.entity(a).unwrap().components);

    let original_ids = subtree_ids(&doc, a);
    let copied_ids = subtree_ids(&doc, copy);
    assert_eq!(original_ids.len(), 4);
    assert_eq!(copied_ids.len(), 4);
    for left in &original_ids {
        assert!(
            !copied_ids.contains(left),
            "copied subtree reused id {left}"
        );
    }
    assert_ne!(copy, a);
    assert!(copied_ids.iter().all(|id| *id > d), "copy ids are fresh");

    // Hierarchy is preserved; only the copied root gets the " Copy" suffix.
    let copied_children = doc.entity(copy).unwrap().children.clone();
    assert_eq!(
        copied_children
            .iter()
            .map(|id| doc.entity(*id).unwrap().name.as_str())
            .collect::<Vec<_>>(),
        vec!["B", "C"]
    );
    let copied_b = copied_children[0];
    assert_eq!(doc.entity(copied_b).unwrap().parent, Some(copy));
    assert_eq!(
        doc.entity(copied_b).unwrap().components,
        doc.entity(b).unwrap().components
    );
    let copied_d = doc.entity(copied_b).unwrap().children[0];
    assert_eq!(doc.entity(copied_d).unwrap().name, "D");
    assert_eq!(
        doc.entity(copied_d).unwrap().components,
        doc.entity(d).unwrap().components
    );

    assert!(doc.duplicate_entity(999).is_none());
    assert_sound(&doc);
}

#[test]
fn duplicate_child_is_inserted_after_the_original_among_siblings() {
    let mut doc = SceneDoc::new("Duplicate Sibling");
    let parent = doc.add_entity("Parent", None);
    let a = doc.add_entity("A", Some(parent));
    let b = doc.add_entity("B", Some(parent));
    let c = doc.add_entity("C", Some(parent));

    let copy = doc.duplicate_entity(b).unwrap();
    assert_eq!(doc.entity(parent).unwrap().children, vec![a, b, copy, c]);
    assert_eq!(doc.entity(copy).unwrap().parent, Some(parent));
    assert_eq!(doc.entity(copy).unwrap().name, "B Copy");
    assert_sound(&doc);
}

#[test]
fn reparent_moves_between_roots_and_children() {
    let mut doc = SceneDoc::new("Reparent");
    let a = doc.add_entity("A", None);
    let b = doc.add_entity("B", None);
    let c = doc.add_entity("C", Some(a));

    // Child -> root.
    doc.reparent(c, None, None).unwrap();
    assert_eq!(doc.roots, vec![a, b, c]);
    assert_eq!(doc.parent(c), None);
    assert!(doc.entity(a).unwrap().children.is_empty());
    assert_sound(&doc);

    // Root -> child, at the front.
    doc.reparent(b, Some(a), Some(0)).unwrap();
    assert_eq!(doc.roots, vec![a, c]);
    assert_eq!(doc.entity(a).unwrap().children, vec![b]);
    assert_eq!(doc.parent(b), Some(a));
    assert_sound(&doc);

    // Move the child back to the roots at a specific position.
    doc.reparent(b, None, Some(1)).unwrap();
    assert_eq!(doc.roots, vec![a, b, c]);
    assert!(doc.entity(a).unwrap().children.is_empty());
    assert_sound(&doc);
}

#[test]
fn reparent_reorders_siblings_and_clamps_the_index() {
    let mut doc = SceneDoc::new("Reorder");
    let parent = doc.add_entity("Parent", None);
    let a = doc.add_entity("A", Some(parent));
    let b = doc.add_entity("B", Some(parent));
    let c = doc.add_entity("C", Some(parent));

    doc.reparent(c, Some(parent), Some(0)).unwrap();
    assert_eq!(doc.entity(parent).unwrap().children, vec![c, a, b]);

    doc.reparent(c, Some(parent), None).unwrap();
    assert_eq!(doc.entity(parent).unwrap().children, vec![a, b, c]);

    doc.reparent(a, Some(parent), Some(99)).unwrap();
    assert_eq!(doc.entity(parent).unwrap().children, vec![b, c, a]);
    assert_sound(&doc);
}

#[test]
fn reparent_rejects_self_cycles_and_missing_entities() {
    let mut doc = SceneDoc::new("Reject");
    let a = doc.add_entity("A", None);
    let b = doc.add_entity("B", Some(a));
    let c = doc.add_entity("C", Some(b));

    let before = doc.clone();
    assert!(matches!(
        doc.reparent(a, Some(a), None),
        Err(SceneError::SelfParent(id)) if id == a
    ));
    assert!(matches!(
        doc.reparent(a, Some(c), None),
        Err(SceneError::Cycle { entity, parent }) if entity == a && parent == c
    ));
    assert!(matches!(
        doc.reparent(a, Some(999), None),
        Err(SceneError::ParentNotFound(999))
    ));
    assert!(matches!(
        doc.reparent(999, None, None),
        Err(SceneError::EntityNotFound(999))
    ));
    assert_eq!(
        doc, before,
        "rejected reparents must not mutate the document"
    );
    assert_sound(&doc);
}

#[test]
fn depth_first_ids_follow_roots_and_children_order() {
    let mut doc = SceneDoc::new("Depth First");
    let r1 = doc.add_entity("R1", None);
    let r2 = doc.add_entity("R2", None);
    let a = doc.add_entity("A", Some(r1));
    let b = doc.add_entity("B", Some(r1));
    let a1 = doc.add_entity("A1", Some(a));

    assert_eq!(doc.depth_first_ids(), vec![r1, a, a1, b, r2]);

    doc.reparent(b, None, Some(0)).unwrap();
    assert_eq!(doc.depth_first_ids(), vec![b, r1, a, a1, r2]);

    doc.reparent(a1, Some(b), None).unwrap();
    assert_eq!(doc.depth_first_ids(), vec![b, a1, r1, a, r2]);
    assert_sound(&doc);
}

#[test]
fn world_transform_composes_multi_level_translation_rotation_and_scale() {
    let mut doc = SceneDoc::new("World");
    let root = doc.add_entity("Root", None);
    let child = doc.add_entity("Child", Some(root));
    let grandchild = doc.add_entity("Grandchild", Some(child));

    doc.entity_mut(root).unwrap().transform = Transform {
        translation: Vec3::new(10.0, 0.0, 0.0),
        rotation: Vec3::new(0.0, 0.0, 90.0),
        scale: Vec3::splat(2.0),
    };
    doc.entity_mut(child).unwrap().transform = Transform::from_xyz(0.0, 2.0, 0.0);
    doc.entity_mut(grandchild).unwrap().transform = Transform::from_xyz(0.0, 1.0, 0.0);

    let world_child = doc.world_transform(child).unwrap();
    assert!(
        common::approx_vec3(world_child.translation, Vec3::new(6.0, 0.0, 0.0)),
        "unexpected child translation {:?}",
        world_child.translation
    );
    assert!(common::approx_vec3(world_child.scale, Vec3::splat(2.0)));
    assert!(
        common::approx_f32(world_child.rotation.z, 90.0),
        "unexpected child rotation {:?}",
        world_child.rotation
    );

    let parent_world = doc.parent_world_transform(child);
    assert!(common::approx_vec3(
        parent_world.translation,
        Vec3::new(10.0, 0.0, 0.0)
    ));
    assert!(common::approx_vec3(parent_world.scale, Vec3::splat(2.0)));
    assert!(common::approx_f32(parent_world.rotation.z, 90.0));

    let world_grandchild = doc.world_transform(grandchild).unwrap();
    assert!(
        common::approx_vec3(world_grandchild.translation, Vec3::new(4.0, 0.0, 0.0)),
        "unexpected grandchild translation {:?}",
        world_grandchild.translation
    );
    assert!(common::approx_vec3(
        world_grandchild.scale,
        Vec3::splat(2.0)
    ));

    assert_eq!(doc.parent_world_transform(root), Transform::IDENTITY);
    assert!(doc.world_transform(999).is_none());
    assert_sound(&doc);
}

#[test]
fn components_are_unique_per_key_and_set_replaces_in_place() {
    let mut doc = SceneDoc::new("Components");
    let id = doc.add_entity("Entity", None);

    assert!(doc.add_component(id, common::sprite(None, None)));
    assert!(
        !doc.add_component(id, common::sprite(Some("a.png"), None)),
        "duplicate sprite key must be rejected"
    );
    assert!(doc.add_component(id, text_component("Hi", 12.0)));
    assert!(doc.add_component(id, common::custom("game::Health", &[("current", "1.0")])));
    assert!(
        !doc.add_component(id, common::custom("game::Health", &[("current", "2.0")])),
        "custom components are keyed by type path"
    );
    assert!(doc.add_component(id, common::custom("game::Mana", &[])));

    let node = doc.entity(id).unwrap();
    assert_eq!(
        node.components.iter().map(|c| c.key()).collect::<Vec<_>>(),
        vec![
            "sprite",
            "text2d",
            "custom:game::Health",
            "custom:game::Mana"
        ]
    );

    let replacement = common::sprite(Some("textures/hero.png"), Some(Vec2::new(3.0, 4.0)));
    assert!(doc.set_component(id, replacement.clone()));
    assert_eq!(doc.entity(id).unwrap().components.len(), 4);
    assert_eq!(
        doc.entity(id).unwrap().component("sprite"),
        Some(&replacement)
    );
    assert_eq!(
        doc.entity(id).unwrap().component("text2d"),
        Some(&text_component("Hi", 12.0)),
        "setting a component must not reorder or drop others"
    );

    let removed = doc.remove_component(id, 1);
    assert!(matches!(removed, Some(ComponentData::Text2d(_))));
    assert!(!doc.entity(id).unwrap().has_component("text2d"));
    assert!(doc.remove_component(id, 99).is_none());
    assert!(doc.remove_component(999, 0).is_none());
    assert!(!doc.set_component(999, ComponentData::Camera2d));
    assert!(!doc.add_component(999, ComponentData::Camera2d));
    assert!(doc.entity(id).unwrap().component("missing").is_none());
    assert_sound(&doc);
}

#[test]
fn toggle_hidden_cycles_visibility_and_preserves_other_components() {
    let mut doc = SceneDoc::new("Visibility");
    let id = doc.add_entity("Entity", None);
    doc.add_component(id, common::sprite(None, None));
    assert_eq!(
        doc.entity(id).unwrap().visibility(),
        VisibilityMode::Inherited
    );
    assert!(!doc.entity(id).unwrap().is_hidden());

    assert!(doc.toggle_hidden(id));
    assert!(doc.entity(id).unwrap().is_hidden());
    assert_eq!(
        doc.entity(id).unwrap().component("sprite"),
        Some(&common::sprite(None, None))
    );
    assert_eq!(
        doc.entity(id)
            .unwrap()
            .components
            .iter()
            .filter(|c| c.key() == "visibility")
            .count(),
        1
    );

    assert!(doc.toggle_hidden(id));
    assert!(!doc.entity(id).unwrap().is_hidden());
    assert_eq!(
        doc.entity(id).unwrap().visibility(),
        VisibilityMode::Inherited
    );
    assert!(!doc.entity(id).unwrap().has_component("visibility"));
    assert!(doc.entity(id).unwrap().has_component("sprite"));

    // A visible marker is replaced by a hidden one, never duplicated.
    doc.set_component(id, ComponentData::Visibility(VisibilityMode::Visible));
    assert!(doc.toggle_hidden(id));
    assert!(doc.entity(id).unwrap().is_hidden());
    assert_eq!(
        doc.entity(id)
            .unwrap()
            .components
            .iter()
            .filter(|c| c.key() == "visibility")
            .count(),
        1
    );
    assert!(!doc.toggle_hidden(999));
    assert_sound(&doc);
}

#[test]
fn bounds_2d_covers_world_space_sprites_and_text() {
    let mut doc = SceneDoc::new("Bounds");
    let root = doc.add_entity("Root", None);
    doc.entity_mut(root).unwrap().transform = Transform::from_xyz(10.0, 20.0, 0.0);
    doc.add_component(root, common::sprite(None, Some(Vec2::new(4.0, 2.0))));

    let child = doc.add_entity("Child", Some(root));
    doc.entity_mut(child).unwrap().transform =
        Transform::from_xyz(0.0, 10.0, 0.0).with_scale(Vec3::splat(2.0));
    doc.add_component(child, common::sprite(None, Some(Vec2::new(2.0, 2.0))));

    let bounds = doc.bounds_2d();
    assert!(
        common::approx_vec2(bounds.min, Vec2::new(8.0, 19.0)),
        "{bounds:?}"
    );
    assert!(
        common::approx_vec2(bounds.max, Vec2::new(12.0, 32.0)),
        "{bounds:?}"
    );

    let mut text_doc = SceneDoc::new("Text Bounds");
    let text = text_doc.add_entity("Text", None);
    text_doc.add_component(text, text_component("abc", 10.0));
    let text_bounds = text_doc.bounds_2d();
    // 3 chars * 10px * 0.55 = 16.5 wide (text uses estimated glyph extents).
    assert!(common::approx_vec2(text_bounds.min, Vec2::new(-8.25, -7.0)));
    assert!(common::approx_vec2(text_bounds.max, Vec2::new(8.25, 7.0)));

    let empty = SceneDoc::new("Empty").bounds_2d();
    assert_eq!(
        empty,
        Bounds2::from_center_size(Vec2::ZERO, Vec2::splat(10.0))
    );
    let mut camera_only = SceneDoc::new("Camera Only");
    let camera = camera_only.add_entity("Camera", None);
    camera_only.add_component(camera, ComponentData::Camera2d);
    assert_eq!(
        camera_only.bounds_2d(),
        Bounds2::from_center_size(Vec2::ZERO, Vec2::splat(10.0))
    );
    assert_sound(&doc);
}

#[test]
fn stats_find_by_name_and_rename_follow_the_document() {
    let mut doc = SceneDoc::new("Stats");
    let camera = doc.add_entity("Camera", None);
    doc.add_component(camera, ComponentData::Camera2d);
    let sprite = doc.add_entity("Sprite", None);
    doc.add_component(sprite, common::sprite(Some("a.png"), None));
    let mesh = doc.add_entity("Mesh", None);
    doc.add_component(
        mesh,
        common::primitive_mesh(PrimitiveShape::Cuboid { size: Vec3::ONE }),
    );
    let light = doc.add_entity("Sun", None);
    doc.add_component(
        light,
        ComponentData::DirectionalLight(bevy_forge_core::DirectionalLightData::default()),
    );
    let custom = doc.add_entity("Marker", None);
    doc.add_component(custom, common::custom("game::Marker", &[]));

    let stats = doc.stats();
    assert_eq!(stats.entities, 5);
    assert_eq!(stats.roots, 5);
    assert_eq!(stats.cameras, 1);
    assert_eq!(stats.sprites, 1);
    assert_eq!(stats.meshes, 1);
    assert_eq!(stats.lights, 1);
    assert_eq!(stats.custom_components, 1);

    assert_eq!(doc.find_by_name("Mesh"), Some(mesh));
    assert_eq!(doc.find_by_name("missing"), None);
    assert!(doc.rename(mesh, "Mesh Renamed"));
    assert_eq!(doc.find_by_name("Mesh"), None);
    assert_eq!(doc.find_by_name("Mesh Renamed"), Some(mesh));
    assert!(!doc.rename(999, "Nope"));
    assert_sound(&doc);
}

#[test]
fn check_integrity_detects_inconsistent_forests() {
    let mut doc = SceneDoc::new("Corrupt");
    let a = doc.add_entity("A", None);
    let b = doc.add_entity("B", Some(a));
    let c = doc.add_entity("C", Some(b));

    assert!(doc.check_integrity().is_empty());
    doc.roots.push(999);
    doc.entity_mut(a).unwrap().children.push(998);
    doc.entity_mut(b).unwrap().parent = Some(404);
    doc.entity_mut(c).unwrap().id = 77;

    let problems = doc.check_integrity();
    assert!(!problems.is_empty());
    assert!(
        problems
            .iter()
            .any(|problem| problem.contains("node id mismatch")),
        "{problems:?}"
    );
    assert!(
        problems
            .iter()
            .any(|problem| problem.contains("does not exist")),
        "{problems:?}"
    );
    assert!(
        problems
            .iter()
            .any(|problem| problem.contains("wrong parent")),
        "{problems:?}"
    );
}
