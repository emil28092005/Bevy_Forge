//! Public-API integration tests for scene validation (contracts §6).

mod common;

use bevy_forge_core::{
    components::{
        ComponentData, CustomComponent, CustomField, DirectionalLightData, MaterialData,
        Mesh3dData, MeshSource, PointLightData, PrimitiveShape, Text2dData, VisibilityMode,
    },
    math::{Color, Transform, Vec2, Vec3},
    validate_scene, AssetIndex, EntityId, Issue, SceneDoc, Severity, ValidationReport,
};

fn doc_with(name: &str, component: ComponentData) -> (SceneDoc, EntityId) {
    let mut doc = SceneDoc::new("Validation");
    let id = doc.add_entity(name, None);
    assert!(doc.add_component(id, component), "component was rejected");
    (doc, id)
}

fn mesh_asset(path: &str) -> ComponentData {
    ComponentData::Mesh3d(Mesh3dData {
        mesh: MeshSource::Asset(path.to_string()),
        material: MaterialData::default(),
    })
}

fn has_issue(report: &ValidationReport, entity: EntityId, field: &str, severity: Severity) -> bool {
    report.issues.iter().any(|issue| {
        issue.entity == Some(entity)
            && issue.field.as_deref() == Some(field)
            && issue.severity == severity
    })
}

fn assert_issue(report: &ValidationReport, entity: EntityId, field: &str, severity: Severity) {
    assert!(
        has_issue(report, entity, field, severity),
        "missing {severity:?} issue for entity {entity} field {field}; issues: {:#?}",
        report.issues
    );
}

fn has_message(report: &ValidationReport, fragment: &str) -> bool {
    report
        .issues
        .iter()
        .any(|issue| issue.message.contains(fragment))
}

#[test]
fn invalid_asset_references_are_errors_with_entity_and_field_context() {
    let cases = [
        ("/textures/hero.png", "absolute"),
        ("textures/../hero.png", "`..`"),
        ("textures\\hero.png", "backslash"),
        ("", "empty"),
    ];
    for (path, message_fragment) in cases {
        let (doc, id) = doc_with("Sprite", common::sprite(Some(path), Some(Vec2::splat(8.0))));
        let report = validate_scene(&doc, None);
        assert!(!report.is_ok(), "{path:?} should be invalid");
        assert_eq!(report.errors(), 1, "{path:?}: {:?}", report.issues);
        let issue = &report.issues[0];
        assert_eq!(issue.severity, Severity::Error);
        assert_eq!(issue.entity, Some(id));
        assert_eq!(issue.field.as_deref(), Some("sprite.image"));
        assert!(
            issue.message.contains(message_fragment),
            "{path:?}: {}",
            issue.message
        );
    }
}

#[test]
fn missing_asset_checks_require_a_readable_asset_index() {
    let path = "textures/ghost.png";
    let (doc, id) = doc_with("Sprite", common::sprite(Some(path), Some(Vec2::splat(8.0))));

    let without_index = validate_scene(&doc, None);
    assert!(without_index.is_ok());
    assert!(!has_issue(
        &without_index,
        id,
        "sprite.image",
        Severity::Error
    ));

    let empty_assets = tempfile::tempdir().unwrap();
    let empty_index = AssetIndex::scan(empty_assets.path());
    assert_eq!(empty_index.error, None);
    let with_empty_index = validate_scene(&doc, Some(&empty_index));
    assert_issue(&with_empty_index, id, "sprite.image", Severity::Error);
    assert!(has_message(
        &with_empty_index,
        "not found in the project assets"
    ));

    // An index whose scan failed cannot prove an asset is missing, so the
    // missing-file error is suppressed (kind checks still apply).
    let missing_assets = tempfile::tempdir().unwrap().path().join("not-there");
    let broken_index = AssetIndex::scan(&missing_assets);
    assert!(broken_index.error.is_some());
    let with_broken_index = validate_scene(&doc, Some(&broken_index));
    assert!(with_broken_index.is_ok(), "{:#?}", with_broken_index.issues);
    assert!(!has_issue(
        &with_broken_index,
        id,
        "sprite.image",
        Severity::Error
    ));
}

#[test]
fn asset_kind_mismatches_are_errors_even_without_an_index() {
    let mut doc = SceneDoc::new("Kind Mismatch");
    let sprite = doc.add_entity("Sprite", None);
    doc.add_component(
        sprite,
        common::sprite(Some("audio/loop.ogg"), Some(Vec2::splat(8.0))),
    );
    let mesh = doc.add_entity("Mesh", None);
    doc.add_component(mesh, mesh_asset("textures/hero.png"));

    let report = validate_scene(&doc, None);
    assert_eq!(report.errors(), 2, "{:#?}", report.issues);
    assert_issue(&report, sprite, "sprite.image", Severity::Error);
    assert_issue(&report, mesh, "mesh3d.mesh", Severity::Error);
    assert!(has_message(&report, "is not an image"));
    assert!(has_message(&report, "is not a mesh"));
}

#[test]
fn numeric_component_and_transform_errors_carry_context() {
    let mut doc = SceneDoc::new("Numeric Errors");

    let sprite = doc.add_entity("Sprite", None);
    doc.add_component(sprite, common::sprite(None, Some(Vec2::new(0.0, 2.0))));

    let text = doc.add_entity("Text", None);
    doc.add_component(
        text,
        ComponentData::Text2d(Text2dData {
            text: "Hello".into(),
            font_size: 0.0,
            color: Color::WHITE,
        }),
    );

    let light = doc.add_entity("Light", None);
    doc.add_component(
        light,
        ComponentData::PointLight(PointLightData {
            color: Color::WHITE,
            intensity: -1.0,
            range: 0.0,
            shadows: false,
        }),
    );

    let sun = doc.add_entity("Sun", None);
    doc.add_component(
        sun,
        ComponentData::DirectionalLight(DirectionalLightData {
            color: Color::WHITE,
            illuminance: -5.0,
            shadows: false,
        }),
    );

    let mesh = doc.add_entity("Mesh", None);
    doc.add_component(
        mesh,
        ComponentData::Mesh3d(Mesh3dData {
            mesh: MeshSource::Primitive(PrimitiveShape::Cuboid { size: Vec3::ONE }),
            material: MaterialData {
                base_color: Color::WHITE,
                metallic: f32::NAN,
                perceptual_roughness: 0.5,
                unlit: false,
            },
        }),
    );

    let broken = doc.add_entity("Broken Transform", None);
    doc.entity_mut(broken).unwrap().transform = Transform {
        translation: Vec3::new(f32::NAN, 0.0, 0.0),
        rotation: Vec3::new(0.0, f32::INFINITY, 0.0),
        scale: Vec3::new(1.0, 1.0, f32::NAN),
    };

    let report = validate_scene(&doc, None);
    assert_eq!(report.errors(), 9, "{:#?}", report.issues);
    assert_issue(&report, sprite, "sprite.custom_size", Severity::Error);
    assert_issue(&report, text, "text2d.font_size", Severity::Error);
    assert_issue(&report, light, "point_light.intensity", Severity::Error);
    assert_issue(&report, light, "point_light.range", Severity::Error);
    assert_issue(
        &report,
        sun,
        "directional_light.illuminance",
        Severity::Error,
    );
    assert_issue(&report, mesh, "mesh3d.material.metallic", Severity::Error);
    assert_issue(&report, broken, "transform.translation", Severity::Error);
    assert_issue(&report, broken, "transform.rotation", Severity::Error);
    assert_issue(&report, broken, "transform.scale", Severity::Error);
}

#[test]
fn custom_component_errors_have_documented_field_paths() {
    let (mut doc, id) = doc_with("Custom", common::custom("not a path", &[]));
    let report = validate_scene(&doc, None);
    assert_eq!(report.errors(), 1, "{:#?}", report.issues);
    assert_issue(&report, id, "custom.type_path", Severity::Error);
    assert!(has_message(&report, "not a valid Rust type path"));

    doc.set_component(id, common::custom("game::Health", &[("2bad", "1.0")]));
    let report = validate_scene(&doc, None);
    assert_issue(&report, id, "custom.Health.2bad", Severity::Error);
    assert!(has_message(&report, "not a valid Rust identifier"));

    doc.set_component(id, common::custom("game::Health", &[("current", "   ")]));
    let report = validate_scene(&doc, None);
    assert_issue(&report, id, "custom.Health.current", Severity::Error);
    assert!(has_message(&report, "empty expression"));
}

#[test]
fn warnings_cover_names_scale_materials_sprites_and_text() {
    let mut doc = SceneDoc::new("Warnings");

    let empty_name = doc.add_entity("", None);
    doc.add_component(empty_name, ComponentData::Camera2d);

    let duplicate_one = doc.add_entity("Same", None);
    doc.add_component(duplicate_one, ComponentData::Camera2d);
    let duplicate_two = doc.add_entity("Same", None);
    doc.add_component(duplicate_two, ComponentData::Camera2d);

    let blank_name = doc.add_entity("   ", None);
    doc.add_component(blank_name, ComponentData::Camera2d);

    let zero_scale = doc.add_entity("Zero Scale", None);
    doc.add_component(zero_scale, ComponentData::Camera2d);
    doc.entity_mut(zero_scale).unwrap().transform.scale = Vec3::new(1.0, 0.0, 1.0);

    let mesh = doc.add_entity("Mesh", None);
    doc.add_component(
        mesh,
        ComponentData::Mesh3d(Mesh3dData {
            mesh: MeshSource::Primitive(PrimitiveShape::Sphere { radius: 1.0 }),
            material: MaterialData {
                base_color: Color::WHITE,
                metallic: 1.5,
                perceptual_roughness: -0.1,
                unlit: false,
            },
        }),
    );

    let sprite = doc.add_entity("Sprite", None);
    doc.add_component(sprite, common::sprite(None, None));

    let text = doc.add_entity("Text", None);
    doc.add_component(
        text,
        ComponentData::Text2d(Text2dData {
            text: "   ".into(),
            font_size: 12.0,
            color: Color::WHITE,
        }),
    );

    let report = validate_scene(&doc, None);
    assert!(report.is_ok(), "{:#?}", report.issues);
    assert_eq!(report.errors(), 0);
    assert_eq!(report.warnings(), 9, "{:#?}", report.issues);

    assert_issue(&report, empty_name, "name", Severity::Warning);
    assert_issue(&report, blank_name, "name", Severity::Warning);
    assert_issue(&report, duplicate_one, "name", Severity::Warning);
    assert_issue(&report, duplicate_two, "name", Severity::Warning);
    assert_issue(&report, zero_scale, "transform.scale", Severity::Warning);
    assert_issue(&report, mesh, "mesh3d.material.metallic", Severity::Warning);
    assert_issue(
        &report,
        mesh,
        "mesh3d.material.perceptual_roughness",
        Severity::Warning,
    );
    assert_issue(&report, sprite, "sprite", Severity::Warning);
    assert_issue(&report, text, "text2d.text", Severity::Warning);

    assert!(report.by_entity(duplicate_one).len() == 1);
    assert!(has_message(&report, "not unique"));
    assert!(has_message(&report, "no image and no custom_size"));
}

#[test]
fn camera_and_light_rules_produce_infos_and_a_mix_warning() {
    let mut doc = SceneDoc::new("Cameras");
    let mesh = doc.add_entity("Mesh", None);
    doc.add_component(
        mesh,
        common::primitive_mesh(PrimitiveShape::Cuboid { size: Vec3::ONE }),
    );

    let report = validate_scene(&doc, None);
    assert!(report.is_ok());
    assert!(has_message(&report, "scene has no camera"));
    assert!(has_message(&report, "meshes but no light"));
    assert_eq!(report.count(Severity::Info), 2, "{:#?}", report.issues);

    let camera = doc.add_entity("Camera 3D", None);
    doc.add_component(camera, ComponentData::Camera3d);
    let light = doc.add_entity("Light", None);
    doc.add_component(light, ComponentData::PointLight(PointLightData::default()));
    let report = validate_scene(&doc, None);
    assert!(report.is_ok());
    assert!(!has_message(&report, "scene has no camera"));
    assert!(!has_message(&report, "meshes but no light"));
    assert_eq!(report.warnings(), 0);
    assert_eq!(report.count(Severity::Info), 0, "{:#?}", report.issues);

    let second_camera = doc.add_entity("Camera 2D", None);
    doc.add_component(second_camera, ComponentData::Camera2d);
    let report = validate_scene(&doc, None);
    assert!(report.is_ok());
    assert_eq!(report.warnings(), 1);
    assert!(has_message(&report, "mixes 2D and 3D cameras"));
    assert_eq!(report.count(Severity::Info), 1);
    assert!(has_message(&report, "scene has 2 cameras"));

    let empty = SceneDoc::new("Empty");
    let empty_report = validate_scene(&empty, None);
    assert!(empty_report.is_ok());
    assert_eq!(empty_report.errors(), 0);
    assert_eq!(empty_report.warnings(), 0);
    assert_eq!(empty_report.count(Severity::Info), 1);
}

#[test]
fn entity_with_only_a_transform_is_reported_as_info() {
    let mut doc = SceneDoc::new("Bare");
    let id = doc.add_entity("Bare Entity", None);
    let report = validate_scene(&doc, None);
    assert!(report.is_ok());
    let issue = report
        .issues
        .iter()
        .find(|issue| issue.entity == Some(id))
        .expect("entity-specific issue");
    assert_eq!(issue.severity, Severity::Info);
    assert!(issue.message.contains("no components"));
    assert_eq!(issue.field, None);
    assert_eq!(doc.entity(id).unwrap().components.len(), 0);
}

#[test]
fn corrupt_forests_do_not_panic_and_report_errors() {
    let mut doc = SceneDoc::new("Corrupt");
    let a = doc.add_entity("A", None);
    let b = doc.add_entity("B", Some(a));
    let c = doc.add_entity("C", Some(b));

    // Self-parent, a parent cycle, a missing child, a missing root, a duplicate
    // root reference, and a node id that disagrees with its map key.
    doc.entity_mut(a).unwrap().parent = Some(a);
    doc.entity_mut(b).unwrap().parent = Some(c);
    doc.entity_mut(c).unwrap().parent = Some(b);
    doc.entity_mut(a).unwrap().children.push(999);
    doc.roots.push(999);
    doc.roots.push(a);
    doc.entity_mut(c).unwrap().id = 77;

    let report = validate_scene(&doc, None);
    assert!(!report.is_ok());
    assert!(report.errors() > 0);
    assert!(
        report
            .issues
            .iter()
            .any(|issue| issue.field.as_deref() == Some("parent")),
        "{:#?}",
        report.issues
    );
    assert!(
        has_message(&report, "cycle") || has_message(&report, "referenced"),
        "{:#?}",
        report.issues
    );

    let again = validate_scene(&doc, None);
    assert_eq!(report, again, "validation must be deterministic");
}

#[test]
fn deep_parent_chains_are_capped_without_looping_or_panicking() {
    let mut doc = SceneDoc::new("Deep");
    let mut parent = None;
    for index in 0..300 {
        parent = Some(doc.add_entity(format!("Node {index}"), parent));
    }
    assert!(doc.check_integrity().is_empty());

    let report = validate_scene(&doc, None);
    assert_eq!(report.errors(), 0, "{:#?}", report.issues);
    assert_eq!(report.warnings(), 0);
    assert!(report.count(Severity::Info) >= 300);
    assert!(
        !report
            .issues
            .iter()
            .any(|issue| issue.message.contains("cycle")),
        "the depth cap must not fabricate cycles"
    );
}

#[test]
fn issues_are_sorted_by_severity_entity_and_message() {
    let mut doc = SceneDoc::new("Sorting");
    let empty_name = doc.add_entity("", None);
    doc.add_component(empty_name, ComponentData::Camera2d);
    let point = doc.add_entity("Point", None);
    doc.add_component(
        point,
        ComponentData::PointLight(PointLightData {
            color: Color::WHITE,
            intensity: -1.0,
            range: 20.0,
            shadows: false,
        }),
    );
    let bad_custom = doc.add_entity("Custom", None);
    doc.add_component(bad_custom, common::custom("not a path", &[]));
    let bad_transform = doc.add_entity("Transform", None);
    doc.add_component(bad_transform, ComponentData::Camera2d);
    doc.entity_mut(bad_transform)
        .unwrap()
        .transform
        .translation
        .x = f32::NAN;
    let sprite = doc.add_entity("Sprite", None);
    doc.add_component(sprite, common::sprite(None, None));

    let report = validate_scene(&doc, None);
    assert!(report.errors() >= 3);
    assert!(report.warnings() >= 2);

    for pair in report.issues.windows(2) {
        let (left, right) = (&pair[0], &pair[1]);
        assert!(
            left.severity >= right.severity,
            "severity order: {left:?} before {right:?}"
        );
        if left.severity == right.severity {
            assert!(
                left.entity <= right.entity,
                "entity order: {left:?} before {right:?}"
            );
            if left.entity == right.entity {
                assert!(
                    left.message <= right.message,
                    "message order: {left:?} before {right:?}"
                );
            }
        }
    }

    let again = validate_scene(&doc, None);
    assert_eq!(report, again);
}

#[test]
fn report_helpers_and_severity_ordering_are_public_contract() {
    assert!(Severity::Info < Severity::Warning);
    assert!(Severity::Warning < Severity::Error);
    assert_eq!(Severity::Info.label(), "info");
    assert_eq!(Severity::Warning.label(), "warning");
    assert_eq!(Severity::Error.label(), "error");

    let report = ValidationReport {
        issues: vec![
            Issue::info("info without entity"),
            Issue::warning("warning for two").with_entity(2),
            Issue::error("error for one")
                .with_entity(1)
                .with_field("name"),
            Issue::error("scene-wide error"),
        ],
    };
    assert!(!report.is_ok());
    assert_eq!(report.errors(), 2);
    assert_eq!(report.warnings(), 1);
    assert_eq!(report.count(Severity::Info), 1);
    assert_eq!(report.by_entity(1).len(), 1);
    assert_eq!(report.by_entity(1)[0].field.as_deref(), Some("name"));
    assert_eq!(report.by_entity(2).len(), 1);
    assert!(report.by_entity(3).is_empty());

    let sorted = report.sorted();
    assert_eq!(sorted.len(), report.issues.len());
    assert_eq!(sorted[0].severity, Severity::Error);
    assert_eq!(sorted[1].severity, Severity::Error);
    assert_eq!(sorted[2].severity, Severity::Warning);
    assert_eq!(sorted[3].severity, Severity::Info);

    let clean = ValidationReport::default();
    assert!(clean.is_ok());
    assert_eq!(clean.errors(), 0);
    assert_eq!(clean.warnings(), 0);
    assert!(clean.sorted().is_empty());
}

// Keep these public constructors referenced so the test module also documents
// that custom data is authored through the public component types.
#[test]
fn custom_component_public_constructors_are_inspectable() {
    let custom = CustomComponent {
        type_path: "game::Health".into(),
        fields: vec![CustomField {
            name: "current".into(),
            expr: "10.0".into(),
        }],
    };
    assert!(custom.is_valid());
    assert_eq!(custom.short_name(), "Health");
    let component = ComponentData::Custom(custom);
    assert_eq!(component.key(), "custom:game::Health");
    assert!(component.is_builtin() == false);
    assert_eq!(component.asset_references().len(), 0);
    assert_eq!(
        ComponentData::Visibility(VisibilityMode::Hidden).key(),
        "visibility"
    );
}
