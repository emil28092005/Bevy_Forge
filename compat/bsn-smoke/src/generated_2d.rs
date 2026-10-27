// compat/bsn-smoke shim: expose crate-root support types (demo custom components).
// The generated code below this line is unchanged.
#![allow(unused_imports)] // the crate::* glob also provides the Bevy prelude names
use crate::*;
use bevy::prelude::*;
use bevy::scene::bsn_list;

pub fn scene() -> impl SceneList {
    bsn_list! {
        Name("Backdrop")
        Transform {
            translation: Vec3::new(0.0, 0.0, -30.0),
            rotation: Quat::from_euler(EulerRot::XYZ, 0.0f32.to_radians(), 0.0f32.to_radians(), 0.0f32.to_radians()),
            scale: Vec3::new(1.0, 1.0, 1.0),
        }
        Sprite { image: "textures/background.png", color: Color::srgba(1.0, 1.0, 1.0, 1.0), custom_size: { Some(Vec2::new(960.0, 540.0)) }, flip_x: false, flip_y: false }
        --
        Name("Camera")
        Transform {
            translation: Vec3::new(0.0, 0.0, 10.0),
            rotation: Quat::from_euler(EulerRot::XYZ, 0.0f32.to_radians(), 0.0f32.to_radians(), 0.0f32.to_radians()),
            scale: Vec3::new(1.0, 1.0, 1.0),
        }
        Camera2d
        --
        Name("Title")
        Transform {
            translation: Vec3::new(0.0, 214.0, 5.0),
            rotation: Quat::from_euler(EulerRot::XYZ, 0.0f32.to_radians(), 0.0f32.to_radians(), 0.0f32.to_radians()),
            scale: Vec3::new(1.0, 1.0, 1.0),
        }
        Text2d("Bevy Forge Platformer")
        TextFont { font_size: FontSize::Px(44.0) }
        TextColor(Color::srgba(0.96, 0.94, 0.88, 1.0))
        --
        Name("Hint")
        Transform {
            translation: Vec3::new(0.0, 176.0, 5.0),
            rotation: Quat::from_euler(EulerRot::XYZ, 0.0f32.to_radians(), 0.0f32.to_radians(), 0.0f32.to_radians()),
            scale: Vec3::new(1.0, 1.0, 1.0),
        }
        Text2d("Collect the coins!")
        TextFont { font_size: FontSize::Px(20.0) }
        TextColor(Color::srgba(0.95, 0.67, 0.25, 1.0))
        --
        Name("Ground 1")
        Transform {
            translation: Vec3::new(-336.0, -224.0, -2.0),
            rotation: Quat::from_euler(EulerRot::XYZ, 0.0f32.to_radians(), 0.0f32.to_radians(), 0.0f32.to_radians()),
            scale: Vec3::new(1.0, 1.0, 1.0),
        }
        Sprite { image: "textures/tile.png", color: Color::srgba(1.0, 1.0, 1.0, 1.0), custom_size: { Some(Vec2::new(96.0, 96.0)) }, flip_x: false, flip_y: false }
        --
        Name("Ground 2")
        Transform {
            translation: Vec3::new(-240.0, -224.0, -2.0),
            rotation: Quat::from_euler(EulerRot::XYZ, 0.0f32.to_radians(), 0.0f32.to_radians(), 0.0f32.to_radians()),
            scale: Vec3::new(1.0, 1.0, 1.0),
        }
        Sprite { image: "textures/tile.png", color: Color::srgba(1.0, 1.0, 1.0, 1.0), custom_size: { Some(Vec2::new(96.0, 96.0)) }, flip_x: false, flip_y: false }
        --
        Name("Ground 3")
        Transform {
            translation: Vec3::new(-144.0, -224.0, -2.0),
            rotation: Quat::from_euler(EulerRot::XYZ, 0.0f32.to_radians(), 0.0f32.to_radians(), 0.0f32.to_radians()),
            scale: Vec3::new(1.0, 1.0, 1.0),
        }
        Sprite { image: "textures/tile.png", color: Color::srgba(1.0, 1.0, 1.0, 1.0), custom_size: { Some(Vec2::new(96.0, 96.0)) }, flip_x: false, flip_y: false }
        --
        Name("Ground 4")
        Transform {
            translation: Vec3::new(-48.0, -224.0, -2.0),
            rotation: Quat::from_euler(EulerRot::XYZ, 0.0f32.to_radians(), 0.0f32.to_radians(), 0.0f32.to_radians()),
            scale: Vec3::new(1.0, 1.0, 1.0),
        }
        Sprite { image: "textures/tile.png", color: Color::srgba(1.0, 1.0, 1.0, 1.0), custom_size: { Some(Vec2::new(96.0, 96.0)) }, flip_x: false, flip_y: false }
        --
        Name("Ground 5")
        Transform {
            translation: Vec3::new(48.0, -224.0, -2.0),
            rotation: Quat::from_euler(EulerRot::XYZ, 0.0f32.to_radians(), 0.0f32.to_radians(), 0.0f32.to_radians()),
            scale: Vec3::new(1.0, 1.0, 1.0),
        }
        Sprite { image: "textures/tile.png", color: Color::srgba(1.0, 1.0, 1.0, 1.0), custom_size: { Some(Vec2::new(96.0, 96.0)) }, flip_x: false, flip_y: false }
        --
        Name("Ground 6")
        Transform {
            translation: Vec3::new(144.0, -224.0, -2.0),
            rotation: Quat::from_euler(EulerRot::XYZ, 0.0f32.to_radians(), 0.0f32.to_radians(), 0.0f32.to_radians()),
            scale: Vec3::new(1.0, 1.0, 1.0),
        }
        Sprite { image: "textures/tile.png", color: Color::srgba(1.0, 1.0, 1.0, 1.0), custom_size: { Some(Vec2::new(96.0, 96.0)) }, flip_x: false, flip_y: false }
        --
        Name("Ground 7")
        Transform {
            translation: Vec3::new(240.0, -224.0, -2.0),
            rotation: Quat::from_euler(EulerRot::XYZ, 0.0f32.to_radians(), 0.0f32.to_radians(), 0.0f32.to_radians()),
            scale: Vec3::new(1.0, 1.0, 1.0),
        }
        Sprite { image: "textures/tile.png", color: Color::srgba(1.0, 1.0, 1.0, 1.0), custom_size: { Some(Vec2::new(96.0, 96.0)) }, flip_x: false, flip_y: false }
        --
        Name("Ground 8")
        Transform {
            translation: Vec3::new(336.0, -224.0, -2.0),
            rotation: Quat::from_euler(EulerRot::XYZ, 0.0f32.to_radians(), 0.0f32.to_radians(), 0.0f32.to_radians()),
            scale: Vec3::new(1.0, 1.0, 1.0),
        }
        Sprite { image: "textures/tile.png", color: Color::srgba(1.0, 1.0, 1.0, 1.0), custom_size: { Some(Vec2::new(96.0, 96.0)) }, flip_x: false, flip_y: false }
        --
        Name("Ledge 1")
        Transform {
            translation: Vec3::new(-48.0, -64.0, -2.0),
            rotation: Quat::from_euler(EulerRot::XYZ, 0.0f32.to_radians(), 0.0f32.to_radians(), 0.0f32.to_radians()),
            scale: Vec3::new(1.0, 1.0, 1.0),
        }
        Sprite { image: "textures/tile.png", color: Color::srgba(1.0, 1.0, 1.0, 1.0), custom_size: { Some(Vec2::new(96.0, 96.0)) }, flip_x: false, flip_y: false }
        --
        Name("Ledge 2")
        Transform {
            translation: Vec3::new(48.0, -64.0, -2.0),
            rotation: Quat::from_euler(EulerRot::XYZ, 0.0f32.to_radians(), 0.0f32.to_radians(), 0.0f32.to_radians()),
            scale: Vec3::new(1.0, 1.0, 1.0),
        }
        Sprite { image: "textures/tile.png", color: Color::srgba(1.0, 1.0, 1.0, 1.0), custom_size: { Some(Vec2::new(96.0, 96.0)) }, flip_x: false, flip_y: false }
        --
        Name("Ledge 3")
        Transform {
            translation: Vec3::new(144.0, -64.0, -2.0),
            rotation: Quat::from_euler(EulerRot::XYZ, 0.0f32.to_radians(), 0.0f32.to_radians(), 0.0f32.to_radians()),
            scale: Vec3::new(1.0, 1.0, 1.0),
        }
        Sprite { image: "textures/tile.png", color: Color::srgba(1.0, 1.0, 1.0, 1.0), custom_size: { Some(Vec2::new(96.0, 96.0)) }, flip_x: false, flip_y: false }
        --
        Name("Player")
        Transform {
            translation: Vec3::new(-192.0, -128.0, 0.0),
            rotation: Quat::from_euler(EulerRot::XYZ, 0.0f32.to_radians(), 0.0f32.to_radians(), 0.0f32.to_radians()),
            scale: Vec3::new(1.0, 1.0, 1.0),
        }
        Sprite { image: "textures/player.png", color: Color::srgba(1.0, 1.0, 1.0, 1.0), custom_size: { Some(Vec2::new(64.0, 96.0)) }, flip_x: false, flip_y: false }
        Children [
            Name("Hat")
            Transform {
                translation: Vec3::new(0.0, 42.0, 1.0),
                rotation: Quat::from_euler(EulerRot::XYZ, 0.0f32.to_radians(), 0.0f32.to_radians(), 0.0f32.to_radians()),
                scale: Vec3::new(1.0, 1.0, 1.0),
            }
            Sprite { image: "textures/hat.png", color: Color::srgba(1.0, 1.0, 1.0, 1.0), custom_size: { Some(Vec2::new(56.0, 28.0)) }, flip_x: false, flip_y: false }
        ]
        --
        Name("Coin 1")
        Transform {
            translation: Vec3::new(-288.0, -104.0, 1.0),
            rotation: Quat::from_euler(EulerRot::XYZ, 0.0f32.to_radians(), 0.0f32.to_radians(), 0.0f32.to_radians()),
            scale: Vec3::new(1.0, 1.0, 1.0),
        }
        Sprite { image: "textures/coin.png", color: Color::srgba(1.0, 1.0, 1.0, 1.0), custom_size: { Some(Vec2::new(48.0, 48.0)) }, flip_x: false, flip_y: false }
        --
        Name("Coin 2")
        Transform {
            translation: Vec3::new(48.0, 28.0, 1.0),
            rotation: Quat::from_euler(EulerRot::XYZ, 0.0f32.to_radians(), 0.0f32.to_radians(), 0.0f32.to_radians()),
            scale: Vec3::new(1.0, 1.0, 1.0),
        }
        Sprite { image: "textures/coin.png", color: Color::srgba(1.0, 1.0, 1.0, 1.0), custom_size: { Some(Vec2::new(48.0, 48.0)) }, flip_x: false, flip_y: false }
        --
        Name("Coin 3")
        Transform {
            translation: Vec3::new(240.0, -96.0, 1.0),
            rotation: Quat::from_euler(EulerRot::XYZ, 0.0f32.to_radians(), 0.0f32.to_radians(), 0.0f32.to_radians()),
            scale: Vec3::new(1.0, 1.0, 1.0),
        }
        Sprite { image: "textures/coin.png", color: Color::srgba(1.0, 1.0, 1.0, 1.0), custom_size: { Some(Vec2::new(48.0, 48.0)) }, flip_x: false, flip_y: false }
        --
        Name("Crate")
        Transform {
            translation: Vec3::new(352.0, -144.0, -1.0),
            rotation: Quat::from_euler(EulerRot::XYZ, 0.0f32.to_radians(), 0.0f32.to_radians(), 0.0f32.to_radians()),
            scale: Vec3::new(1.0, 1.0, 1.0),
        }
        Sprite { image: "textures/crate.png", color: Color::srgba(1.0, 1.0, 1.0, 1.0), custom_size: { Some(Vec2::new(64.0, 64.0)) }, flip_x: false, flip_y: false }
        --
        Name("Crate 2")
        Transform {
            translation: Vec3::new(352.0, -80.0, -1.0),
            rotation: Quat::from_euler(EulerRot::XYZ, 0.0f32.to_radians(), 0.0f32.to_radians(), 0.0f32.to_radians()),
            scale: Vec3::new(1.0, 1.0, 1.0),
        }
        Sprite { image: "textures/crate.png", color: Color::srgba(1.0, 1.0, 1.0, 1.0), custom_size: { Some(Vec2::new(64.0, 64.0)) }, flip_x: false, flip_y: false }
    }
}
