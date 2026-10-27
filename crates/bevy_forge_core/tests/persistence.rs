//! Public-API integration tests for project persistence and asset discovery.

mod common;

use std::collections::BTreeSet;

use bevy_forge_core::{
    components::{ComponentData, Mesh3dData, MeshSource, PrimitiveShape, VisibilityMode},
    math::{Color, Transform, Vec2, Vec3},
    project::{find_project_root, SCENE_EXTENSION},
    samples, validate_scene, AssetIndex, AssetKind, Project, ProjectError, SceneDoc,
    FORMAT_VERSION,
};

fn sample_document() -> SceneDoc {
    let mut doc = SceneDoc::new("Round Trip");
    let root = doc.add_entity("Root", None);
    doc.entity_mut(root).unwrap().transform =
        Transform::from_xyz(1.5, -2.25, 3.75).with_rotation(Vec3::new(10.0, 20.0, 30.0));
    doc.entity_mut(root).unwrap().locked = true;

    let sprite = doc.add_entity("Sprite", Some(root));
    doc.entity_mut(sprite).unwrap().transform = Transform::from_xyz(0.0, 4.0, 1.0);
    doc.add_component(
        sprite,
        ComponentData::Sprite(bevy_forge_core::SpriteData {
            image: Some("textures/player.png".into()),
            color: Color::srgba(0.25, 0.5, 0.75, 1.0),
            custom_size: Some(Vec2::new(64.0, 96.0)),
            flip_x: true,
            flip_y: false,
        }),
    );
    doc.add_component(sprite, ComponentData::Visibility(VisibilityMode::Hidden));
    doc.add_component(
        sprite,
        common::custom("game::Health", &[("current", "10.0"), ("max", "Vec3::X")]),
    );

    let camera = doc.add_entity("Camera", None);
    doc.add_component(camera, ComponentData::Camera2d);

    let mesh = doc.add_entity("Mesh", None);
    doc.add_component(
        mesh,
        ComponentData::Mesh3d(Mesh3dData {
            mesh: MeshSource::Primitive(PrimitiveShape::Cylinder {
                radius: 0.5,
                height: 2.0,
            }),
            material: bevy_forge_core::MaterialData {
                base_color: Color::srgb(0.2, 0.3, 0.4),
                metallic: 0.6,
                perceptual_roughness: 0.35,
                unlit: true,
            },
        }),
    );

    let light = doc.add_entity("Light", None);
    doc.add_component(
        light,
        ComponentData::PointLight(bevy_forge_core::PointLightData {
            color: Color::srgb(1.0, 0.9, 0.8),
            intensity: 450.0,
            range: 12.0,
            shadows: false,
        }),
    );

    let text = doc.add_entity("Text", None);
    doc.add_component(
        text,
        ComponentData::Text2d(bevy_forge_core::Text2dData {
            text: "Line \"one\"\nLine two".into(),
            font_size: 18.0,
            color: Color::WHITE,
        }),
    );
    doc
}

#[test]
fn opens_minimal_bevy_project_and_reports_metadata() {
    let dir = tempfile::tempdir().unwrap();
    let project = common::create_project(dir.path(), "demo-project");
    let canonical = dir.path().canonicalize().unwrap();

    assert_eq!(project.root, canonical);
    assert_eq!(project.name, "demo-project");
    assert_eq!(project.bevy_version.as_deref(), Some("0.20"));
    // No assets directory: the project root doubles as the Bevy assets dir.
    assert_eq!(project.assets_dir, canonical);
    assert_eq!(project.scenes_dir(), canonical.join("scenes"));
    assert_eq!(project.forge_dir(), canonical.join(".forge"));

    std::fs::create_dir_all(canonical.join("assets")).unwrap();
    let with_assets = Project::open(dir.path()).unwrap();
    assert_eq!(with_assets.assets_dir, canonical.join("assets"));
}

#[test]
fn detects_bevy_dependencies_in_tables_workspaces_and_dev_dependencies() {
    let cases: [(&str, &str, Option<&str>); 4] = [
        (
            "string",
            "[package]\nname = \"string-dep\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nbevy = \"0.20\"\n",
            Some("string-dep"),
        ),
        (
            "table",
            "[package]\nname = \"table-dep\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies.bevy]\nversion = \"0.20\"\nfeatures = [\"2d\"]\n",
            Some("table-dep"),
        ),
        (
            "workspace",
            "[workspace]\nmembers = []\n\n[workspace.dependencies]\nbevy = \"0.20\"\n",
            None,
        ),
        (
            "dev",
            "[package]\nname = \"dev-dep\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dev-dependencies]\nbevy = \"0.20\"\n",
            Some("dev-dep"),
        ),
    ];

    for (label, manifest, expected_name) in cases {
        let dir = tempfile::tempdir().unwrap();
        common::write_manifest(dir.path(), manifest);
        let project = Project::open(dir.path())
            .unwrap_or_else(|error| panic!("{label} manifest should open: {error}"));
        assert_eq!(
            project.bevy_version.as_deref(),
            Some("0.20"),
            "{label} dependency"
        );
        if let Some(name) = expected_name {
            assert_eq!(project.name, name, "{label} package name");
        } else {
            assert_eq!(
                project.name,
                project.root.file_name().unwrap().to_string_lossy(),
                "workspace-only manifest falls back to the directory name"
            );
        }
    }
}

#[test]
fn rejects_non_projects_malformed_manifests_and_missing_roots() {
    let empty = tempfile::tempdir().unwrap();
    assert!(matches!(
        Project::open(empty.path()),
        Err(ProjectError::NotAProject(_))
    ));

    let no_bevy = tempfile::tempdir().unwrap();
    common::write_manifest(no_bevy.path(), "[package]\nname = \"plain\"\n");
    assert!(matches!(
        Project::open(no_bevy.path()),
        Err(ProjectError::NotAProject(_))
    ));

    let malformed = tempfile::tempdir().unwrap();
    common::write_manifest(malformed.path(), "[dependencies\nbevy = \"0.20\"\n");
    assert!(matches!(
        Project::open(malformed.path()),
        Err(ProjectError::Manifest(_))
    ));

    let missing = tempfile::tempdir().unwrap().path().join("does-not-exist");
    assert!(matches!(
        Project::open(&missing),
        Err(ProjectError::Io { .. })
    ));
}

#[test]
fn find_project_root_walks_up_from_directories_and_files() {
    let (_dir, project) = common::temp_project("find-root");
    let nested = project.root.join("src/game/deep");
    std::fs::create_dir_all(&nested).unwrap();
    assert_eq!(find_project_root(&nested), Some(project.root.clone()));

    let scene = common::touch(
        &project.root,
        "scenes/level.forge.ron",
        b"(format_version: 1)",
    );
    assert_eq!(find_project_root(&scene), Some(project.root.clone()));
}

#[test]
fn save_and_load_round_trip_preserves_ids_order_components_and_custom_data() {
    let (_dir, project) = common::temp_project("round-trip");
    let doc = sample_document();
    let expected_path = project.scenes_dir().join("round-trip.forge.ron");

    let saved = project.save_scene(&doc, None).unwrap();
    assert_eq!(saved, expected_path);
    assert!(saved.is_file());

    let loaded = project.load_scene(&saved).unwrap();
    assert_eq!(loaded, doc);
    assert_eq!(loaded.name, "Round Trip");
    assert_eq!(
        loaded.entities.keys().copied().collect::<Vec<_>>(),
        doc.entities.keys().copied().collect::<Vec<_>>(),
        "entity insertion order must survive persistence"
    );
    assert_eq!(loaded.roots, doc.roots);
    assert_eq!(loaded.next_id, doc.next_id);
    assert!(loaded.entity(1).unwrap().locked);

    let custom = loaded
        .entities
        .values()
        .find_map(|node| match node.component("custom:game::Health") {
            Some(ComponentData::Custom(custom)) => Some(custom),
            _ => None,
        })
        .expect("custom component survives the round trip");
    assert_eq!(custom.type_path, "game::Health");
    assert_eq!(custom.fields.len(), 2);
    assert_eq!(custom.fields[1].name, "max");
    assert_eq!(custom.fields[1].expr, "Vec3::X");

    // An explicit in-project path also round-trips, and the file is real RON.
    let explicit = project.scenes_dir().join("explicit.forge.ron");
    project.save_scene(&doc, Some(&explicit)).unwrap();
    assert_eq!(project.load_scene(&explicit).unwrap(), doc);
    let text = std::fs::read_to_string(&explicit).unwrap();
    assert!(text.contains("format_version: 1"), "{text}");
    assert!(text.contains("Round Trip"));
}

#[test]
fn save_scene_rejects_paths_outside_the_project() {
    let (_dir, project) = common::temp_project("containment");
    let mut doc = SceneDoc::new("Contained");
    doc.add_entity("Root", None);

    let outside_dir = tempfile::tempdir().unwrap();
    let outside = outside_dir.path().join("escape.forge.ron");
    match project.save_scene(&doc, Some(&outside)) {
        Err(ProjectError::SceneOutsideProject(path)) => assert_eq!(path, outside),
        other => panic!("expected SceneOutsideProject, got {other:?}"),
    }
    assert!(!outside.exists(), "a rejected save must write nothing");

    // The core contract only requires containment: a path inside the project is
    // accepted even when it is not under scenes/ (the editor uses this for autosave).
    let inside_root = project.root.join("root-level.forge.ron");
    project.save_scene(&doc, Some(&inside_root)).unwrap();
    assert_eq!(project.load_scene(&inside_root).unwrap(), doc);
}

#[test]
fn scene_paths_use_slugs_and_the_forge_ron_extension() {
    let (_dir, project) = common::temp_project("scene-paths");
    assert_eq!(SCENE_EXTENSION, "forge.ron");

    let scene = project.scene_path("My Level 01");
    assert_eq!(scene, project.scenes_dir().join("my-level-01.forge.ron"));
    assert!(scene
        .file_name()
        .unwrap()
        .to_string_lossy()
        .ends_with(".forge.ron"));

    assert_eq!(
        project.scene_path("***"),
        project.scenes_dir().join("scene.forge.ron")
    );

    let mut doc = SceneDoc::new("Boss Room!");
    doc.add_entity("Root", None);
    let saved = project.save_scene(&doc, None).unwrap();
    assert_eq!(saved, project.scenes_dir().join("boss-room.forge.ron"));
}

#[test]
fn save_is_atomic_and_leaves_no_temporary_files() {
    let (_dir, project) = common::temp_project("atomic");
    let mut doc = SceneDoc::new("Atomic");
    doc.add_entity("Root", None);
    let path = project.scenes_dir().join("atomic.forge.ron");
    project.save_scene(&doc, Some(&path)).unwrap();

    common::touch(&project.scenes_dir(), "keep.txt", b"unrelated");
    doc.rename(1, "Root Renamed");
    project.save_scene(&doc, Some(&path)).unwrap();

    let loaded = project.load_scene(&path).unwrap();
    assert_eq!(loaded, doc, "second save atomically replaces the first");
    assert_eq!(
        std::fs::read_to_string(project.scenes_dir().join("keep.txt")).unwrap(),
        "unrelated",
        "saving must not disturb unrelated files"
    );

    let names: Vec<String> = std::fs::read_dir(project.scenes_dir())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().to_string())
        .collect();
    assert!(names.iter().any(|name| name == "atomic.forge.ron"));
    assert!(
        names.iter().all(|name| !name.contains(".tmp-")),
        "temporary files leaked: {names:?}"
    );
    assert!(
        names
            .iter()
            .all(|name| name != "." && name != ".." && !name.starts_with('.')),
        "hidden temporary files leaked: {names:?}"
    );
}

#[test]
fn list_scenes_is_sorted_and_lists_only_direct_forge_scenes() {
    let (_dir, project) = common::temp_project("list-scenes");
    let beta = SceneDoc::new("Beta");
    let mut alpha = SceneDoc::new("Alpha");
    alpha.add_entity("Root", None);
    project
        .save_scene(&beta, Some(&project.scenes_dir().join("beta.forge.ron")))
        .unwrap();
    project
        .save_scene(&alpha, Some(&project.scenes_dir().join("alpha.forge.ron")))
        .unwrap();
    common::touch(&project.scenes_dir(), "notes.txt", b"not a scene");
    common::touch(&project.scenes_dir(), "other.ron", b"not a forge scene");
    common::touch(&project.scenes_dir(), "sub/nested.forge.ron", b"nested");

    assert_eq!(
        project.list_scenes(),
        vec![
            project.scenes_dir().join("alpha.forge.ron"),
            project.scenes_dir().join("beta.forge.ron")
        ]
    );

    let (_empty_dir, empty_project) = common::temp_project("no-scenes");
    assert!(empty_project.list_scenes().is_empty());
}

#[test]
fn autosave_path_is_nested_under_forge_and_round_trips() {
    let (_dir, project) = common::temp_project("autosave");
    let autosave = project.autosave_path();
    assert_eq!(autosave, project.forge_dir().join("autosave.forge.ron"));
    assert_eq!(autosave, project.root.join(".forge/autosave.forge.ron"));
    assert!(!autosave.exists());

    let mut doc = SceneDoc::new("Autosaved");
    doc.add_entity("Root", None);
    project.save_scene(&doc, Some(&autosave)).unwrap();
    assert!(project.forge_dir().is_dir());
    assert_eq!(project.load_scene(&autosave).unwrap(), doc);
}

#[test]
fn load_scene_reports_errors_and_normalises_legacy_files() {
    let (_dir, project) = common::temp_project("load-errors");
    let missing = project.scenes_dir().join("missing.forge.ron");
    assert!(matches!(
        project.load_scene(&missing),
        Err(ProjectError::Io { .. })
    ));

    let broken = common::touch(
        &project.scenes_dir(),
        "broken.forge.ron",
        b"this is not ron",
    );
    match project.load_scene(&broken) {
        Err(ProjectError::SceneParse { path, .. }) => assert_eq!(path, broken),
        other => panic!("expected SceneParse, got {other:?}"),
    }

    let mut doc = SceneDoc::new("Legacy");
    doc.add_entity("Root", None);
    let path = project.save_scene(&doc, None).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    let legacy = text
        .replacen("format_version: 1", "format_version: 0", 1)
        .lines()
        .filter(|line| !line.contains("locked:"))
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    assert_ne!(legacy, text, "fixture must actually change");
    std::fs::write(&path, legacy).unwrap();

    let loaded = project.load_scene(&path).unwrap();
    assert_eq!(loaded.format_version, FORMAT_VERSION);
    assert_eq!(loaded.name, "Legacy");
    assert_eq!(loaded.entities.len(), 1);
    assert!(!loaded.entity(1).unwrap().locked);
}

#[test]
fn demo_project_loads_validates_cleanly_and_all_assets_resolve() {
    let demo_dir = common::demo_project_dir();
    let project = Project::open(&demo_dir).expect("demo project opens");
    assert_eq!(project.name, "forge-demo");
    assert_eq!(project.bevy_version.as_deref(), Some("0.20"));
    assert_eq!(project.assets_dir, demo_dir.join("assets"));

    let scenes = project.list_scenes();
    assert_eq!(
        scenes,
        vec![
            demo_dir.join("scenes/garden.forge.ron"),
            demo_dir.join("scenes/platformer.forge.ron")
        ]
    );

    let index = AssetIndex::scan(&project.assets_dir);
    assert_eq!(index.error, None);
    assert_eq!(index.images().len(), 6);

    for (path, expected_doc, expected_asset_count) in [
        (
            demo_dir.join("scenes/garden.forge.ron"),
            samples::garden_demo(),
            0usize,
        ),
        (
            demo_dir.join("scenes/platformer.forge.ron"),
            samples::platformer_demo(),
            6usize,
        ),
    ] {
        let doc = project.load_scene(&path).expect("demo scene loads");
        assert_eq!(doc, expected_doc, "committed scene must match its builder");
        assert!(
            doc.check_integrity().is_empty(),
            "{} integrity: {:?}",
            doc.name,
            doc.check_integrity()
        );

        let report = validate_scene(&doc, Some(&index));
        assert_eq!(report.errors(), 0, "{}: {:?}", doc.name, report.issues);
        assert_eq!(report.warnings(), 0, "{}: {:?}", doc.name, report.issues);
        assert!(report.is_ok());

        let mut referenced = BTreeSet::new();
        for entity in doc.entities.values() {
            for component in entity.components.iter() {
                for (field, asset_path) in component.asset_references() {
                    assert!(!field.is_empty());
                    assert!(!asset_path.contains('\\'));
                    referenced.insert(asset_path.to_string());
                    let indexed = index
                        .find(asset_path)
                        .unwrap_or_else(|| panic!("{} not indexed", asset_path));
                    assert!(indexed.abs_path.is_file(), "{asset_path} missing on disk");
                    assert_eq!(indexed.kind, AssetKind::Image);
                    let resolved = project.resolve_asset(asset_path);
                    assert!(resolved.is_file(), "{} does not resolve", asset_path);
                    assert_eq!(resolved, project.assets_dir.join(asset_path));
                }
            }
        }
        assert_eq!(
            referenced.len(),
            expected_asset_count,
            "{} asset references: {referenced:?}",
            doc.name
        );
    }
}

#[test]
fn scan_demo_assets_indexes_sorted_forward_slash_image_paths() {
    let index = AssetIndex::scan(&common::demo_assets_dir());
    assert_eq!(index.error, None);
    assert_eq!(index.len(), 6);

    let paths: Vec<&str> = index.entries.iter().map(|e| e.path.as_str()).collect();
    assert_eq!(
        paths,
        vec![
            "textures/background.png",
            "textures/coin.png",
            "textures/crate.png",
            "textures/hat.png",
            "textures/player.png",
            "textures/tile.png",
        ]
    );
    let mut sorted = paths.clone();
    sorted.sort_unstable();
    assert_eq!(paths, sorted);

    for entry in &index.entries {
        assert_eq!(entry.kind, AssetKind::Image);
        assert!(entry.size_bytes > 0, "{} has no contents", entry.path);
        assert!(!entry.path.starts_with('/'));
        assert!(
            !entry.path.contains('\\'),
            "{} uses backslashes",
            entry.path
        );
        assert!(entry.abs_path.is_file());
        assert_eq!(entry.abs_path, common::demo_assets_dir().join(&entry.path));
        assert!(entry.file_name().ends_with(".png"));
    }
}

#[test]
fn asset_search_kind_filters_and_metadata_behave_as_documented() {
    let index = AssetIndex::scan(&common::demo_assets_dir());

    assert_eq!(index.search("").len(), 6);
    assert_eq!(index.search("textures").len(), 6);
    let player = index.search("player");
    assert_eq!(player.len(), 1);
    assert_eq!(player[0].path, "textures/player.png");
    assert_eq!(
        index.search("  PLAYER  ").len(),
        1,
        "search trims and folds case"
    );
    assert!(index.search("missing-texture").is_empty());

    assert_eq!(index.by_kind(AssetKind::Image).len(), 6);
    assert!(index.by_kind(AssetKind::Mesh).is_empty());
    assert_eq!(index.images().len(), 6);
    assert!(index.find("textures/hero.png").is_none());
    assert_eq!(
        index.find("textures/player.png").unwrap().file_name(),
        "player.png"
    );
    assert!(!index.is_empty());
}

#[test]
fn missing_assets_directory_is_an_empty_index_with_an_error() {
    let temp = tempfile::tempdir().unwrap();
    let missing = temp.path().join("assets-does-not-exist");

    let index = AssetIndex::scan(&missing);
    assert!(index.is_empty());
    assert_eq!(index.len(), 0);
    assert_eq!(index.scanned_dir, missing);
    let error = index.error.as_deref().expect("missing dir must set error");
    assert!(error.contains("cannot read assets directory"), "{error}");
    assert!(error.contains("assets-does-not-exist"), "{error}");
}

#[test]
fn asset_paths_are_project_relative_and_skip_hidden_and_build_dirs() {
    let dir = tempfile::tempdir().unwrap();
    let assets = dir.path().join("assets");
    common::touch(&assets, "textures/hero.png", b"png");
    common::touch(&assets, "audio/loop.ogg", b"ogg");
    common::touch(&assets, ".hidden.png", b"hidden");
    common::touch(&assets, "target/debug/cache.bin", b"cache");
    let project = common::create_project(dir.path(), "asset-paths");
    assert_eq!(project.assets_dir, project.root.join("assets"));

    let index = AssetIndex::scan(&project.assets_dir);
    assert_eq!(index.error, None);
    let paths: Vec<&str> = index.entries.iter().map(|e| e.path.as_str()).collect();
    assert_eq!(paths, vec!["audio/loop.ogg", "textures/hero.png"]);
    assert_eq!(index.find("audio/loop.ogg").unwrap().kind, AssetKind::Audio);

    let resolved = project.resolve_asset("textures/hero.png");
    assert_eq!(resolved, project.assets_dir.join("textures/hero.png"));
    assert!(resolved.is_file());
    assert_eq!(
        project.asset_path_for(&resolved).as_deref(),
        Some("textures/hero.png")
    );
    assert_eq!(
        project.asset_path_for(&project.root.join("Cargo.toml")),
        None
    );
}
