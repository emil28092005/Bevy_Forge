//! Ready-made scenes used by the editor (welcome screen, New Scene menu), the CLI
//! (`forge new`) and the test suite.
//!
//! The starter scenes are deliberately asset-free: a freshly scaffolded project must
//! open and export without needing any files on disk. The two demo scenes instead
//! reference the committed textures in `examples/demo-project/assets/textures`.

use crate::components::{
    ComponentData, CustomComponent, CustomField, DirectionalLightData, MaterialData, Mesh3dData,
    MeshSource, PointLightData, PrimitiveShape, SpriteData, Text2dData,
};
use crate::math::{Color, Transform, Vec2, Vec3};
use crate::project::ProjectTemplate;
use crate::scene::{EntityId, SceneDoc};

// ---------------------------------------------------------------------------
// Palette
// ---------------------------------------------------------------------------

const NIGHT: Color = Color::srgb(0.10, 0.11, 0.22);
const GRASS: Color = Color::srgb(0.28, 0.55, 0.30);
const AMBER: Color = Color::srgb(0.95, 0.67, 0.25);
const CORAL: Color = Color::srgb(0.89, 0.35, 0.30);
const SKY: Color = Color::srgb(0.36, 0.62, 0.90);
const CREAM: Color = Color::srgb(0.96, 0.94, 0.88);
const SUNLIGHT: Color = Color::srgb(1.0, 0.95, 0.85);
const TERRACOTTA: Color = Color::srgb(0.80, 0.42, 0.28);
const LANTERN: Color = Color::srgb(1.0, 0.82, 0.55);
const MEADOW: Color = Color::srgb(0.31, 0.48, 0.23);
const SHRUB_GREEN: Color = Color::srgb(0.24, 0.45, 0.22);
const STEM_GREEN: Color = Color::srgb(0.35, 0.55, 0.27);
const BLOSSOM: Color = Color::srgb(0.91, 0.42, 0.65);
const CRYSTAL: Color = Color::srgb(0.27, 0.76, 0.69);
const IRON: Color = Color::srgb(0.18, 0.20, 0.25);

// ---------------------------------------------------------------------------
// Demo assets (relative to the project's `assets/` directory)
// ---------------------------------------------------------------------------

const PLAYER_TEXTURE: &str = "textures/player.png";
const HAT_TEXTURE: &str = "textures/hat.png";
const TILE_TEXTURE: &str = "textures/tile.png";
const COIN_TEXTURE: &str = "textures/coin.png";
const CRATE_TEXTURE: &str = "textures/crate.png";
const BACKGROUND_TEXTURE: &str = "textures/background.png";

// ---------------------------------------------------------------------------
// Builders
// ---------------------------------------------------------------------------

/// An empty scene named `Untitled`.
pub fn empty_scene() -> SceneDoc {
    SceneDoc::new("Untitled")
}

/// A small 2D scene with a camera, a player sprite, a child and some text.
///
/// Uses flat colors only, so it works in a freshly created project without assets.
pub fn starter_2d() -> SceneDoc {
    let mut doc = SceneDoc::new("Starter 2D");

    let camera = add_entity(
        &mut doc,
        "Camera",
        None,
        Transform::from_xyz(0.0, 0.0, 10.0),
    );
    doc.add_component(camera, ComponentData::Camera2d);

    let backdrop = add_entity(
        &mut doc,
        "Backdrop",
        None,
        Transform::from_xyz(0.0, 0.0, -30.0),
    );
    doc.add_component(backdrop, sprite(None, NIGHT, Vec2::new(960.0, 540.0)));

    let ground = add_entity(
        &mut doc,
        "Ground",
        None,
        Transform::from_xyz(0.0, -160.0, -5.0),
    );
    doc.add_component(ground, sprite(None, GRASS, Vec2::new(960.0, 96.0)));

    let player = add_entity(
        &mut doc,
        "Player",
        None,
        Transform::from_xyz(0.0, -64.0, 0.0),
    );
    doc.add_component(player, sprite(None, AMBER, Vec2::new(64.0, 96.0)));

    let hat = add_entity(
        &mut doc,
        "Hat",
        Some(player),
        Transform::from_xyz(0.0, 44.0, 1.0),
    );
    doc.add_component(hat, sprite(None, CORAL, Vec2::new(48.0, 16.0)));

    let title = add_entity(
        &mut doc,
        "Title",
        None,
        Transform::from_xyz(0.0, 170.0, 5.0),
    );
    doc.add_component(title, text2d("Bevy Forge", 48.0, CREAM));

    doc
}

/// A small 3D scene with a camera, sun, ground plane and a few primitives.
pub fn starter_3d() -> SceneDoc {
    let mut doc = SceneDoc::new("Starter 3D");

    let camera = add_entity(
        &mut doc,
        "Camera",
        None,
        Transform::from_xyz(0.0, 4.0, 10.0).with_rotation(Vec3::new(-15.0, 0.0, 0.0)),
    );
    doc.add_component(camera, ComponentData::Camera3d);

    let sun = add_entity(
        &mut doc,
        "Sun",
        None,
        Transform::IDENTITY.with_rotation(Vec3::new(-50.0, -30.0, 0.0)),
    );
    doc.add_component(
        sun,
        ComponentData::DirectionalLight(DirectionalLightData {
            color: SUNLIGHT,
            illuminance: 10_000.0,
            shadows: true,
        }),
    );

    let ground = add_entity(&mut doc, "Ground", None, Transform::from_xyz(0.0, 0.0, 0.0));
    doc.add_component(
        ground,
        mesh(
            PrimitiveShape::Plane {
                size: Vec2::new(24.0, 24.0),
            },
            material(GRASS, 0.0, 0.95),
        ),
    );

    let cube = add_entity(&mut doc, "Cube", None, Transform::from_xyz(-2.0, 0.8, 0.0));
    doc.add_component(
        cube,
        mesh(
            PrimitiveShape::Cuboid {
                size: Vec3::new(1.6, 1.6, 1.6),
            },
            material(TERRACOTTA, 0.05, 0.45),
        ),
    );

    let sphere = add_entity(&mut doc, "Sphere", None, Transform::from_xyz(2.0, 0.9, 0.0));
    doc.add_component(
        sphere,
        mesh(
            PrimitiveShape::Sphere { radius: 0.9 },
            material(SKY, 0.2, 0.3),
        ),
    );

    let point_light = add_entity(
        &mut doc,
        "Point Light",
        None,
        Transform::from_xyz(3.0, 3.0, 3.0),
    );
    doc.add_component(
        point_light,
        ComponentData::PointLight(PointLightData {
            color: SUNLIGHT,
            intensity: 600.0,
            range: 15.0,
            shadows: true,
        }),
    );

    doc
}

/// A more complete 2D demo used by the demo project and screenshots.
pub fn platformer_demo() -> SceneDoc {
    let mut doc = SceneDoc::new("Platformer Demo");

    let backdrop = add_entity(
        &mut doc,
        "Backdrop",
        None,
        Transform::from_xyz(0.0, 0.0, -30.0),
    );
    doc.add_component(
        backdrop,
        sprite(
            Some(BACKGROUND_TEXTURE),
            Color::WHITE,
            Vec2::new(960.0, 540.0),
        ),
    );

    let camera = add_entity(
        &mut doc,
        "Camera",
        None,
        Transform::from_xyz(0.0, 0.0, 10.0),
    );
    doc.add_component(camera, ComponentData::Camera2d);

    let title = add_entity(
        &mut doc,
        "Title",
        None,
        Transform::from_xyz(0.0, 214.0, 5.0),
    );
    doc.add_component(title, text2d("Bevy Forge Platformer", 44.0, CREAM));

    let hint = add_entity(&mut doc, "Hint", None, Transform::from_xyz(0.0, 176.0, 5.0));
    doc.add_component(hint, text2d("Collect the coins!", 20.0, AMBER));

    // Dusk ground row: eight 96x96 tiles, from x = -336 to x = 336.
    for index in 0..8 {
        let x = -336.0 + index as f32 * 96.0;
        let tile = add_entity(
            &mut doc,
            format!("Ground {}", index + 1),
            None,
            Transform::from_xyz(x, -224.0, -2.0),
        );
        doc.add_component(
            tile,
            sprite(Some(TILE_TEXTURE), Color::WHITE, Vec2::splat(96.0)),
        );
    }

    // A floating ledge to make the scene feel like a platformer.
    for index in 0..3 {
        let x = -48.0 + index as f32 * 96.0;
        let tile = add_entity(
            &mut doc,
            format!("Ledge {}", index + 1),
            None,
            Transform::from_xyz(x, -64.0, -2.0),
        );
        doc.add_component(
            tile,
            sprite(Some(TILE_TEXTURE), Color::WHITE, Vec2::splat(96.0)),
        );
    }

    let player = add_entity(
        &mut doc,
        "Player",
        None,
        Transform::from_xyz(-192.0, -128.0, 0.0),
    );
    doc.add_component(
        player,
        sprite(Some(PLAYER_TEXTURE), Color::WHITE, Vec2::new(64.0, 96.0)),
    );

    let hat = add_entity(
        &mut doc,
        "Hat",
        Some(player),
        Transform::from_xyz(0.0, 42.0, 1.0),
    );
    doc.add_component(
        hat,
        sprite(Some(HAT_TEXTURE), Color::WHITE, Vec2::new(56.0, 28.0)),
    );

    for (index, (x, y)) in [(-288.0, -104.0), (48.0, 28.0), (240.0, -96.0)]
        .into_iter()
        .enumerate()
    {
        let coin = add_entity(
            &mut doc,
            format!("Coin {}", index + 1),
            None,
            Transform::from_xyz(x, y, 1.0),
        );
        doc.add_component(
            coin,
            sprite(Some(COIN_TEXTURE), Color::WHITE, Vec2::splat(48.0)),
        );
    }

    let crate_one = add_entity(
        &mut doc,
        "Crate",
        None,
        Transform::from_xyz(352.0, -144.0, -1.0),
    );
    doc.add_component(
        crate_one,
        sprite(Some(CRATE_TEXTURE), Color::WHITE, Vec2::splat(64.0)),
    );

    let crate_two = add_entity(
        &mut doc,
        "Crate 2",
        None,
        Transform::from_xyz(352.0, -80.0, -1.0),
    );
    doc.add_component(
        crate_two,
        sprite(Some(CRATE_TEXTURE), Color::WHITE, Vec2::splat(64.0)),
    );

    doc
}

/// A more complete 3D demo used by the demo project and screenshots.
///
/// The orbit crystal carries the custom `forge_demo::Orbit` component from the demo
/// project; every other entity only uses built-in components.
pub fn garden_demo() -> SceneDoc {
    let mut doc = SceneDoc::new("Garden Demo");

    let camera = add_entity(
        &mut doc,
        "Camera",
        None,
        Transform::from_xyz(7.5, 5.0, 12.0).with_rotation(Vec3::new(-16.0, 30.0, 0.0)),
    );
    doc.add_component(camera, ComponentData::Camera3d);

    let sun = add_entity(
        &mut doc,
        "Sun",
        None,
        Transform::IDENTITY.with_rotation(Vec3::new(-55.0, -25.0, 0.0)),
    );
    doc.add_component(
        sun,
        ComponentData::DirectionalLight(DirectionalLightData {
            color: SUNLIGHT,
            illuminance: 11_000.0,
            shadows: true,
        }),
    );

    let ground = add_entity(&mut doc, "Ground", None, Transform::from_xyz(0.0, 0.0, 0.0));
    doc.add_component(
        ground,
        mesh(
            PrimitiveShape::Plane {
                size: Vec2::new(26.0, 26.0),
            },
            material(MEADOW, 0.0, 0.92),
        ),
    );

    let shrub = add_entity(
        &mut doc,
        "Shrub",
        None,
        Transform::from_xyz(-3.4, 1.0, 1.8).with_scale(Vec3::new(1.25, 0.9, 1.25)),
    );
    doc.add_component(
        shrub,
        mesh(
            PrimitiveShape::Sphere { radius: 1.0 },
            material(SHRUB_GREEN, 0.0, 0.85),
        ),
    );

    let stem = add_entity(
        &mut doc,
        "Flower Stem",
        None,
        Transform::from_xyz(2.6, 0.75, 1.4),
    );
    doc.add_component(
        stem,
        mesh(
            PrimitiveShape::Cylinder {
                radius: 0.09,
                height: 1.5,
            },
            material(STEM_GREEN, 0.0, 0.8),
        ),
    );

    let bloom = add_entity(
        &mut doc,
        "Flower Bloom",
        Some(stem),
        Transform::from_xyz(0.0, 1.0, 0.0).with_scale(Vec3::new(1.0, 0.75, 1.0)),
    );
    doc.add_component(
        bloom,
        mesh(
            PrimitiveShape::Sphere { radius: 0.42 },
            material(BLOSSOM, 0.0, 0.4),
        ),
    );

    let crystal = add_entity(
        &mut doc,
        "Orbit Crystal",
        None,
        Transform::from_xyz(0.0, 2.0, 0.0),
    );
    doc.add_component(
        crystal,
        mesh(
            PrimitiveShape::Sphere { radius: 0.8 },
            material(CRYSTAL, 0.15, 0.2),
        ),
    );
    doc.add_component(
        crystal,
        ComponentData::Custom(CustomComponent {
            type_path: "forge_demo::Orbit".into(),
            fields: vec![
                CustomField {
                    name: "radius".into(),
                    expr: "2.4".into(),
                },
                CustomField {
                    name: "speed".into(),
                    expr: "0.45".into(),
                },
            ],
        }),
    );

    let post = add_entity(
        &mut doc,
        "Lantern Post",
        None,
        Transform::from_xyz(3.8, 1.2, -1.2),
    );
    doc.add_component(
        post,
        mesh(
            PrimitiveShape::Cylinder {
                radius: 0.12,
                height: 2.4,
            },
            material(IRON, 0.6, 0.35),
        ),
    );

    let glow = add_entity(
        &mut doc,
        "Lantern Glow",
        Some(post),
        Transform::from_xyz(0.0, 1.25, 0.0),
    );
    doc.add_component(
        glow,
        ComponentData::PointLight(PointLightData {
            color: LANTERN,
            intensity: 600.0,
            range: 12.0,
            shadows: true,
        }),
    );

    doc
}

/// Scene for a freshly scaffolded project.
pub fn for_template(template: ProjectTemplate) -> SceneDoc {
    match template {
        ProjectTemplate::Empty => empty_scene(),
        ProjectTemplate::TwoD => starter_2d(),
        ProjectTemplate::ThreeD => starter_3d(),
    }
}

// ---------------------------------------------------------------------------
// Small construction helpers
// ---------------------------------------------------------------------------

fn add_entity(
    doc: &mut SceneDoc,
    name: impl Into<String>,
    parent: Option<EntityId>,
    transform: Transform,
) -> EntityId {
    let id = doc.add_entity(name, parent);
    if let Some(node) = doc.entity_mut(id) {
        node.transform = transform;
    }
    id
}

fn sprite(image: Option<&str>, color: Color, size: Vec2) -> ComponentData {
    ComponentData::Sprite(SpriteData {
        image: image.map(ToOwned::to_owned),
        color,
        custom_size: Some(size),
        flip_x: false,
        flip_y: false,
    })
}

fn text2d(text: &str, font_size: f32, color: Color) -> ComponentData {
    ComponentData::Text2d(Text2dData {
        text: text.to_string(),
        font_size,
        color,
    })
}

fn material(base_color: Color, metallic: f32, perceptual_roughness: f32) -> MaterialData {
    MaterialData {
        base_color,
        metallic,
        perceptual_roughness,
        unlit: false,
    }
}

fn mesh(shape: PrimitiveShape, material: MaterialData) -> ComponentData {
    ComponentData::Mesh3d(Mesh3dData {
        mesh: MeshSource::Primitive(shape),
        material,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::EntityNode;
    use std::collections::{BTreeSet, HashSet};
    use std::path::{Path, PathBuf};

    fn demo_project_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/demo-project")
    }

    fn pretty_config() -> ron::ser::PrettyConfig {
        ron::ser::PrettyConfig::default()
            .new_line("\n".to_string())
            .indentor("  ".to_string())
            .struct_names(false)
    }

    fn node<'a>(doc: &'a SceneDoc, name: &str) -> &'a EntityNode {
        let id = doc
            .find_by_name(name)
            .unwrap_or_else(|| panic!("scene {} has no entity named {name}", doc.name));
        doc.entity(id)
            .unwrap_or_else(|| panic!("entity {name} disappeared from {}", doc.name))
    }

    fn sprite_data<'a>(doc: &'a SceneDoc, name: &str) -> &'a SpriteData {
        match node(doc, name).component("sprite") {
            Some(ComponentData::Sprite(sprite)) => sprite,
            _ => panic!("entity {name} has no Sprite component"),
        }
    }

    fn mesh_shape<'a>(doc: &'a SceneDoc, name: &str) -> &'a PrimitiveShape {
        match node(doc, name).component("mesh3d") {
            Some(ComponentData::Mesh3d(mesh)) => match &mesh.mesh {
                MeshSource::Primitive(shape) => shape,
                MeshSource::Asset(path) => panic!("entity {name} uses mesh asset {path}"),
            },
            _ => panic!("entity {name} has no Mesh3d component"),
        }
    }

    fn assert_finite(value: f32, context: &str) {
        assert!(value.is_finite(), "{context} is not finite");
    }

    fn assert_component_is_finite(component: &ComponentData, entity: &str) {
        match component {
            ComponentData::Sprite(sprite) => {
                assert!(sprite.color.is_finite(), "sprite color on {entity}");
                if let Some(size) = sprite.custom_size {
                    assert!(size.is_finite(), "sprite custom_size on {entity}");
                    assert!(
                        size.x > 0.0 && size.y > 0.0,
                        "sprite custom_size on {entity} must be positive"
                    );
                }
            }
            ComponentData::Text2d(text) => {
                assert!(
                    text.font_size.is_finite() && text.font_size > 0.0,
                    "text font_size on {entity}"
                );
                assert!(text.color.is_finite(), "text color on {entity}");
            }
            ComponentData::PointLight(light) => {
                assert!(light.color.is_finite(), "point light color on {entity}");
                assert_finite(light.intensity, "point light intensity");
                assert_finite(light.range, "point light range");
            }
            ComponentData::DirectionalLight(light) => {
                assert!(
                    light.color.is_finite(),
                    "directional light color on {entity}"
                );
                assert_finite(light.illuminance, "directional light illuminance");
            }
            ComponentData::Mesh3d(mesh) => {
                let material = &mesh.material;
                assert!(
                    material.base_color.is_finite(),
                    "material base_color on {entity}"
                );
                assert_finite(material.metallic, "material metallic");
                assert_finite(material.perceptual_roughness, "material roughness");
                match &mesh.mesh {
                    MeshSource::Primitive(shape) => match shape {
                        PrimitiveShape::Cuboid { size } => {
                            assert!(size.is_finite(), "cuboid size on {entity}")
                        }
                        PrimitiveShape::Sphere { radius } => {
                            assert_finite(*radius, "sphere radius")
                        }
                        PrimitiveShape::Plane { size } => {
                            assert!(size.is_finite(), "plane size on {entity}")
                        }
                        PrimitiveShape::Cylinder { radius, height } => {
                            assert_finite(*radius, "cylinder radius");
                            assert_finite(*height, "cylinder height");
                        }
                        PrimitiveShape::Capsule { radius, length } => {
                            assert_finite(*radius, "capsule radius");
                            assert_finite(*length, "capsule length");
                        }
                    },
                    MeshSource::Asset(path) => assert!(!path.trim().is_empty()),
                }
            }
            ComponentData::Custom(custom) => {
                assert!(custom.is_valid(), "invalid custom component on {entity}");
                for field in &custom.fields {
                    assert!(
                        !field.expr.trim().is_empty(),
                        "empty custom field on {entity}"
                    );
                }
            }
            ComponentData::Camera2d | ComponentData::Camera3d | ComponentData::Visibility(_) => {}
        }
    }

    fn assert_scene_is_sound(doc: &SceneDoc) {
        let problems = doc.check_integrity();
        assert!(
            problems.is_empty(),
            "scene {} has structural problems: {problems:?}",
            doc.name
        );
        let mut names = HashSet::new();
        for entity in doc.entities.values() {
            assert!(
                !entity.name.trim().is_empty(),
                "scene {} has an unnamed entity",
                doc.name
            );
            assert!(
                names.insert(entity.name.as_str()),
                "scene {} has duplicate entity name {:?}",
                doc.name,
                entity.name
            );
            assert!(
                entity.transform.is_finite(),
                "entity {:?} has a non-finite transform",
                entity.name
            );
            let mut keys = HashSet::new();
            for component in &entity.components {
                assert!(
                    keys.insert(component.key()),
                    "entity {:?} has duplicate component {}",
                    entity.name,
                    component.key()
                );
                assert_component_is_finite(component, &entity.name);
            }
        }
    }

    fn referenced_assets(doc: &SceneDoc) -> BTreeSet<String> {
        let mut paths = BTreeSet::new();
        for entity in doc.entities.values() {
            for component in &entity.components {
                for (_, path) in component.asset_references() {
                    paths.insert(path.to_string());
                }
            }
        }
        paths
    }

    #[test]
    fn empty_scene_is_untitled_and_empty() {
        let doc = empty_scene();
        assert_eq!(doc.name, "Untitled");
        assert!(doc.entities.is_empty());
        assert!(doc.roots.is_empty());
        assert!(doc.check_integrity().is_empty());
    }

    #[test]
    fn every_builder_is_structurally_valid_and_non_empty() {
        for doc in [starter_2d(), starter_3d(), platformer_demo(), garden_demo()] {
            assert!(!doc.entities.is_empty(), "{} is empty", doc.name);
            assert!(!doc.roots.is_empty(), "{} has no roots", doc.name);
            assert_scene_is_sound(&doc);
        }
        assert_scene_is_sound(&empty_scene());
    }

    #[test]
    fn starter_2d_has_camera_player_child_text_and_no_assets() {
        let doc = starter_2d();
        assert_eq!(doc.name, "Starter 2D");
        assert_scene_is_sound(&doc);
        assert_eq!(doc.stats().cameras, 1);
        assert_eq!(doc.stats().meshes, 0);

        let player = node(&doc, "Player");
        let player_sprite = sprite_data(&doc, "Player");
        assert_eq!(player_sprite.image, None, "starter_2d must be asset-free");
        assert_eq!(player_sprite.custom_size, Some(Vec2::new(64.0, 96.0)));
        assert_eq!(player_sprite.color, AMBER);

        let hat = node(&doc, "Hat");
        assert_eq!(hat.parent, Some(player.id));
        assert_eq!(sprite_data(&doc, "Hat").image, None);
        assert!(matches!(
            node(&doc, "Title").component("text2d"),
            Some(ComponentData::Text2d(text)) if text.text == "Bevy Forge"
        ));

        for entity in doc.entities.values() {
            if let Some(ComponentData::Sprite(sprite)) = entity.component("sprite") {
                assert!(
                    sprite.image.is_none(),
                    "starter_2d entity {:?} references an asset",
                    entity.name
                );
            }
        }
    }

    #[test]
    fn starter_3d_has_camera_sun_ground_cube_sphere_and_point_light() {
        let doc = starter_3d();
        assert_eq!(doc.name, "Starter 3D");
        assert_scene_is_sound(&doc);
        let stats = doc.stats();
        assert_eq!(stats.cameras, 1);
        assert_eq!(stats.lights, 2);
        assert_eq!(stats.meshes, 3);

        let camera = node(&doc, "Camera");
        assert_eq!(camera.transform.translation, Vec3::new(0.0, 4.0, 10.0));
        assert!(camera.transform.rotation.x < 0.0, "camera looks down");
        assert!(matches!(
            camera.component("camera3d"),
            Some(ComponentData::Camera3d)
        ));

        assert!(matches!(
            mesh_shape(&doc, "Ground"),
            PrimitiveShape::Plane { .. }
        ));
        assert!(matches!(
            mesh_shape(&doc, "Cube"),
            PrimitiveShape::Cuboid { .. }
        ));
        assert!(matches!(
            mesh_shape(&doc, "Sphere"),
            PrimitiveShape::Sphere { .. }
        ));

        assert!(matches!(
            node(&doc, "Sun").component("directional_light"),
            Some(ComponentData::DirectionalLight(_))
        ));
        assert!(matches!(
            node(&doc, "Point Light").component("point_light"),
            Some(ComponentData::PointLight(_))
        ));
    }

    #[test]
    fn platformer_demo_uses_textures_hierarchy_and_text() {
        let doc = platformer_demo();
        assert_eq!(doc.name, "Platformer Demo");
        assert_scene_is_sound(&doc);
        let stats = doc.stats();
        assert_eq!(stats.cameras, 1);
        assert_eq!(stats.meshes, 0);
        assert_eq!(stats.lights, 0);
        assert!(stats.sprites >= 15, "expected a populated 2D scene");

        let expected: BTreeSet<String> = [
            PLAYER_TEXTURE,
            HAT_TEXTURE,
            TILE_TEXTURE,
            COIN_TEXTURE,
            CRATE_TEXTURE,
            BACKGROUND_TEXTURE,
        ]
        .iter()
        .map(|path| path.to_string())
        .collect();
        assert_eq!(referenced_assets(&doc), expected);

        let player = node(&doc, "Player");
        assert_eq!(player.transform.translation, Vec3::new(-192.0, -128.0, 0.0));
        let hat = node(&doc, "Hat");
        assert_eq!(hat.parent, Some(player.id));
        assert_eq!(sprite_data(&doc, "Hat").image.as_deref(), Some(HAT_TEXTURE));

        let text_count = doc
            .entities
            .values()
            .filter(|entity| entity.has_component("text2d"))
            .count();
        assert_eq!(text_count, 2, "title and hint");
        assert_eq!(
            sprite_data(&doc, "Backdrop").image.as_deref(),
            Some(BACKGROUND_TEXTURE)
        );
    }

    #[test]
    fn garden_demo_has_primitives_lights_and_custom_orbit() {
        let doc = garden_demo();
        assert_eq!(doc.name, "Garden Demo");
        assert_scene_is_sound(&doc);
        let stats = doc.stats();
        assert_eq!(stats.cameras, 1);
        assert_eq!(stats.lights, 2);
        assert_eq!(stats.custom_components, 1);
        assert!(stats.meshes >= 5, "garden needs ground plus primitives");

        assert!(matches!(
            node(&doc, "Camera").component("camera3d"),
            Some(ComponentData::Camera3d)
        ));
        assert!(matches!(
            mesh_shape(&doc, "Ground"),
            PrimitiveShape::Plane { .. }
        ));
        assert!(matches!(
            node(&doc, "Sun").component("directional_light"),
            Some(ComponentData::DirectionalLight(_))
        ));
        assert!(matches!(
            node(&doc, "Lantern Glow").component("point_light"),
            Some(ComponentData::PointLight(light)) if light.range > 0.0 && light.intensity > 0.0
        ));

        let mut orbits = Vec::new();
        for entity in doc.entities.values() {
            for component in &entity.components {
                if let ComponentData::Custom(custom) = component {
                    if custom.type_path == "forge_demo::Orbit" {
                        orbits.push((entity, custom));
                    }
                }
            }
        }
        assert_eq!(orbits.len(), 1, "exactly one Orbit custom component");
        let (orbit_entity, orbit) = orbits[0];
        assert_eq!(orbit_entity.name, "Orbit Crystal");
        assert!(orbit_entity.has_component("mesh3d"));
        let field_names: Vec<&str> = orbit
            .fields
            .iter()
            .map(|field| field.name.as_str())
            .collect();
        assert_eq!(field_names, vec!["radius", "speed"]);
        assert_eq!(orbit.fields[0].expr, "2.4");
        assert_eq!(orbit.fields[1].expr, "0.45");

        let mut materials = BTreeSet::new();
        for entity in doc.entities.values() {
            if let Some(ComponentData::Mesh3d(mesh)) = entity.component("mesh3d") {
                materials.insert(mesh.material.base_color.to_hex());
            }
        }
        assert!(
            materials.len() >= 5,
            "expected varied material colors, got {materials:?}"
        );
    }

    #[test]
    fn for_template_returns_the_expected_samples() {
        assert_eq!(for_template(ProjectTemplate::Empty), empty_scene());
        assert_eq!(for_template(ProjectTemplate::TwoD), starter_2d());
        assert_eq!(for_template(ProjectTemplate::ThreeD), starter_3d());
    }

    #[test]
    fn sample_scenes_round_trip_through_ron() {
        for doc in [
            empty_scene(),
            starter_2d(),
            starter_3d(),
            platformer_demo(),
            garden_demo(),
        ] {
            let text = ron::ser::to_string_pretty(&doc, pretty_config()).unwrap();
            let parsed: SceneDoc = ron::from_str(&text).unwrap();
            assert_eq!(parsed, doc, "RON round-trip changed {}", doc.name);
        }
    }

    #[test]
    fn demo_scene_files_parse_and_match_builders() {
        let scenes = demo_project_dir().join("scenes");
        let cases = [
            ("platformer.forge.ron", platformer_demo()),
            ("garden.forge.ron", garden_demo()),
        ];
        for (file, expected) in cases {
            let path = scenes.join(file);
            let text = std::fs::read_to_string(&path)
                .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()));
            let doc: SceneDoc = ron::from_str(&text)
                .unwrap_or_else(|error| panic!("failed to parse {}: {error}", path.display()));
            assert_scene_is_sound(&doc);
            assert_eq!(
                doc, expected,
                "{file} is stale; re-run the ignored write_demo_scenes test"
            );
        }
    }

    #[test]
    fn demo_scene_assets_exist_and_are_png() {
        let assets_dir = demo_project_dir().join("assets");
        let mut referenced = BTreeSet::new();
        for doc in [platformer_demo(), garden_demo()] {
            referenced.extend(referenced_assets(&doc));
        }
        assert!(
            !referenced.is_empty(),
            "demo scenes should reference assets"
        );
        for asset_path in referenced {
            assert!(
                !asset_path.contains('\\'),
                "asset paths must use forward slashes: {asset_path}"
            );
            let path = assets_dir.join(&asset_path);
            assert!(path.is_file(), "missing demo asset {}", path.display());
            let bytes = std::fs::read(&path)
                .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()));
            assert!(
                bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]),
                "{} is not a PNG file",
                path.display()
            );
            assert!(
                path.extension().and_then(|ext| ext.to_str()) == Some("png"),
                "{} must use the .png extension",
                path.display()
            );
        }
    }

    /// Writes the committed demo scenes. Run once with:
    ///
    /// ```text
    /// FORGE_DEMO_DIR=examples/demo-project/scenes \
    ///     cargo test -p bevy_forge_core write_demo_scenes -- --ignored
    /// ```
    #[test]
    #[ignore = "writes demo files"]
    fn write_demo_scenes() {
        let Ok(dir) = std::env::var("FORGE_DEMO_DIR") else {
            eprintln!("FORGE_DEMO_DIR is not set; no demo scenes were written");
            return;
        };
        let dir = PathBuf::from(dir);
        let dir = if dir.is_absolute() {
            dir
        } else {
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../..")
                .join(dir)
        };
        std::fs::create_dir_all(&dir)
            .unwrap_or_else(|error| panic!("failed to create {}: {error}", dir.display()));
        for (file, doc) in [
            ("platformer.forge.ron", platformer_demo()),
            ("garden.forge.ron", garden_demo()),
        ] {
            let text = ron::ser::to_string_pretty(&doc, pretty_config())
                .unwrap_or_else(|error| panic!("failed to serialize {file}: {error}"));
            let path = dir.join(file);
            std::fs::write(&path, text)
                .unwrap_or_else(|error| panic!("failed to write {}: {error}", path.display()));
            println!("wrote {}", path.display());
        }
    }
}
