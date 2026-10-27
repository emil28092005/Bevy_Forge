//! Compile check for Bevy Forge's secondary export format: imperative
//! `Commands::spawn` code (`ExportFormat::Rust`, contract §3.2).
//!
//! This mirrors what a user gets when pasting the Rust export into a system.
//! It is hand-written from the contract shape (A04's generator output is
//! verified separately by its tests); the value here is that every Bevy API call
//! the exporter emits is checked against real Bevy 0.20.0.

use bevy::prelude::*;

use crate::Health;

/// Representative Rust export: a 2D sprite with a child and a custom component,
/// a primitive mesh with an inline material, text and a 3D camera + light.
///
/// The parameter set matches the contract: `commands` always, `asset_server`
/// only because a sprite image is loaded, `meshes`/`materials` only because a
/// primitive mesh is spawned.
pub fn scene(
    commands: &mut Commands,
    asset_server: &AssetServer,
    meshes: &mut Assets<Mesh>,
    materials: &mut Assets<StandardMaterial>,
) {
    commands
        .spawn((
            Name::new("Player"),
            Transform::from_xyz(0.0, 1.0, 0.0)
                .with_rotation(Quat::from_euler(EulerRot::XYZ, 0.0, 0.0, 0.0))
                .with_scale(Vec3::new(1.0, 1.0, 1.0)),
            Sprite {
                image: asset_server.load("textures/player.png"),
                color: Color::srgba(1.0, 1.0, 1.0, 1.0),
                custom_size: Some(Vec2::new(64.0, 64.0)),
                ..default()
            },
            Health {
                current: 10.0,
                max: 10.0,
            },
        ))
        .with_children(|parent| {
            parent.spawn((
                Name::new("Hat"),
                Transform::from_xyz(0.0, 40.0, 0.0),
                Sprite {
                    color: Color::srgba(1.0, 0.5, 0.2, 1.0),
                    ..default()
                },
            ));
        });

    commands.spawn((
        Name::new("Cube"),
        Mesh3d(meshes.add(Cuboid::new(1.0, 1.0, 1.0))),
        MeshMaterial3d(materials.add(StandardMaterial {
            base_color: Color::srgb(0.9, 0.35, 0.3),
            metallic: 0.0,
            perceptual_roughness: 0.5,
            unlit: false,
            ..default()
        })),
        Transform::from_xyz(0.0, 0.5, 0.0),
    ));

    commands.spawn((
        Name::new("Title"),
        Text2d::new("Bevy Forge"),
        TextFont {
            font_size: FontSize::Px(32.0),
            ..default()
        },
        TextColor(Color::WHITE),
        Transform::from_xyz(0.0, 2.0, 0.0),
    ));

    commands.spawn((
        Name::new("Main Camera"),
        Camera3d::default(),
        Transform::from_xyz(0.0, 4.0, 10.0),
    ));

    commands.spawn((
        Name::new("Sun"),
        DirectionalLight {
            illuminance: 10000.0,
            shadow_maps_enabled: true,
            ..default()
        },
        Transform::default(),
    ));

    commands.spawn((
        Name::new("Hidden Helper"),
        Transform::default(),
        Visibility::Hidden,
    ));
}
