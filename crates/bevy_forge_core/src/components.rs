//! Component data authored in the editor and emitted as Bevy 0.20 BSN components.

use crate::math::{Color, Vec2, Vec3};
use serde::{Deserialize, Serialize};

/// The built-in component types the inspector can add.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ComponentKind {
    Sprite,
    Text2d,
    Camera2d,
    Camera3d,
    PointLight,
    DirectionalLight,
    Mesh3d,
    Visibility,
}

impl ComponentKind {
    pub const ALL: [Self; 8] = [
        Self::Sprite,
        Self::Text2d,
        Self::Camera2d,
        Self::Camera3d,
        Self::PointLight,
        Self::DirectionalLight,
        Self::Mesh3d,
        Self::Visibility,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Sprite => "Sprite",
            Self::Text2d => "Text2d",
            Self::Camera2d => "Camera2d",
            Self::Camera3d => "Camera3d",
            Self::PointLight => "PointLight",
            Self::DirectionalLight => "DirectionalLight",
            Self::Mesh3d => "Mesh3d",
            Self::Visibility => "Visibility",
        }
    }

    pub const fn key(self) -> &'static str {
        match self {
            Self::Sprite => "sprite",
            Self::Text2d => "text2d",
            Self::Camera2d => "camera2d",
            Self::Camera3d => "camera3d",
            Self::PointLight => "point_light",
            Self::DirectionalLight => "directional_light",
            Self::Mesh3d => "mesh3d",
            Self::Visibility => "visibility",
        }
    }

    /// One-line description used in the "Add component" menu.
    pub const fn description(self) -> &'static str {
        match self {
            Self::Sprite => "2D sprite with an optional texture",
            Self::Text2d => "World-space text",
            Self::Camera2d => "2D camera",
            Self::Camera3d => "3D perspective camera",
            Self::PointLight => "Point light with range",
            Self::DirectionalLight => "Directional (sun) light",
            Self::Mesh3d => "3D primitive or mesh asset with a material",
            Self::Visibility => "Inherited, visible or hidden",
        }
    }
}

/// One component attached to an entity.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum ComponentData {
    Sprite(SpriteData),
    Text2d(Text2dData),
    Camera2d,
    Camera3d,
    PointLight(PointLightData),
    DirectionalLight(DirectionalLightData),
    Mesh3d(Mesh3dData),
    Visibility(VisibilityMode),
    Custom(CustomComponent),
}

impl ComponentData {
    /// Stable identity used to prevent duplicate components of the same type.
    ///
    /// Custom components are keyed by their full Rust type path, so a project can
    /// attach `my_game::Health` and `my_game::Mana` side by side.
    pub fn key(&self) -> String {
        match self {
            Self::Sprite(_) => "sprite".into(),
            Self::Text2d(_) => "text2d".into(),
            Self::Camera2d => "camera2d".into(),
            Self::Camera3d => "camera3d".into(),
            Self::PointLight(_) => "point_light".into(),
            Self::DirectionalLight(_) => "directional_light".into(),
            Self::Mesh3d(_) => "mesh3d".into(),
            Self::Visibility(_) => "visibility".into(),
            Self::Custom(custom) => format!("custom:{}", custom.type_path),
        }
    }

    pub fn kind(&self) -> Option<ComponentKind> {
        match self {
            Self::Sprite(_) => Some(ComponentKind::Sprite),
            Self::Text2d(_) => Some(ComponentKind::Text2d),
            Self::Camera2d => Some(ComponentKind::Camera2d),
            Self::Camera3d => Some(ComponentKind::Camera3d),
            Self::PointLight(_) => Some(ComponentKind::PointLight),
            Self::DirectionalLight(_) => Some(ComponentKind::DirectionalLight),
            Self::Mesh3d(_) => Some(ComponentKind::Mesh3d),
            Self::Visibility(_) => Some(ComponentKind::Visibility),
            Self::Custom(_) => None,
        }
    }

    pub fn label(&self) -> String {
        match self {
            Self::Custom(custom) => custom.short_name().to_string(),
            other => other
                .kind()
                .map(|k| k.label().to_string())
                .unwrap_or_else(|| "Component".into()),
        }
    }

    /// Default value for a built-in component.
    pub fn from_kind(kind: ComponentKind) -> Self {
        match kind {
            ComponentKind::Sprite => Self::Sprite(SpriteData::default()),
            ComponentKind::Text2d => Self::Text2d(Text2dData::default()),
            ComponentKind::Camera2d => Self::Camera2d,
            ComponentKind::Camera3d => Self::Camera3d,
            ComponentKind::PointLight => Self::PointLight(PointLightData::default()),
            ComponentKind::DirectionalLight => {
                Self::DirectionalLight(DirectionalLightData::default())
            }
            ComponentKind::Mesh3d => Self::Mesh3d(Mesh3dData::default()),
            ComponentKind::Visibility => Self::Visibility(VisibilityMode::Visible),
        }
    }

    /// Asset paths referenced by this component, with a human-readable field name.
    pub fn asset_references(&self) -> Vec<(&'static str, &str)> {
        match self {
            Self::Sprite(sprite) => sprite
                .image
                .as_deref()
                .map(|path| vec![("image", path)])
                .unwrap_or_default(),
            Self::Mesh3d(mesh) => match &mesh.mesh {
                MeshSource::Asset(path) => vec![("mesh", path.as_str())],
                MeshSource::Primitive(_) => Vec::new(),
            },
            _ => Vec::new(),
        }
    }

    pub fn is_builtin(&self) -> bool {
        !matches!(self, Self::Custom(_))
    }
}

// ---------------------------------------------------------------------------
// Sprite
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpriteData {
    /// Path relative to the Bevy `assets/` folder, e.g. `textures/player.png`.
    pub image: Option<String>,
    pub color: Color,
    /// `None` uses the texture's native size.
    pub custom_size: Option<Vec2>,
    pub flip_x: bool,
    pub flip_y: bool,
}

impl Default for SpriteData {
    fn default() -> Self {
        Self {
            image: None,
            color: Color::WHITE,
            custom_size: None,
            flip_x: false,
            flip_y: false,
        }
    }
}

// ---------------------------------------------------------------------------
// Text
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Text2dData {
    pub text: String,
    pub font_size: f32,
    pub color: Color,
}

impl Default for Text2dData {
    fn default() -> Self {
        Self {
            text: "Text".into(),
            font_size: 32.0,
            color: Color::WHITE,
        }
    }
}

// ---------------------------------------------------------------------------
// Lights
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PointLightData {
    pub color: Color,
    pub intensity: f32,
    pub range: f32,
    pub shadows: bool,
}

impl Default for PointLightData {
    fn default() -> Self {
        Self {
            color: Color::srgba(1.0, 0.95, 0.9, 1.0),
            intensity: 800.0,
            range: 20.0,
            shadows: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DirectionalLightData {
    pub color: Color,
    pub illuminance: f32,
    pub shadows: bool,
}

impl Default for DirectionalLightData {
    fn default() -> Self {
        Self {
            color: Color::WHITE,
            illuminance: 10_000.0,
            shadows: true,
        }
    }
}

// ---------------------------------------------------------------------------
// 3D meshes
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mesh3dData {
    pub mesh: MeshSource,
    pub material: MaterialData,
}

impl Default for Mesh3dData {
    fn default() -> Self {
        Self {
            mesh: MeshSource::Primitive(PrimitiveShape::Cuboid { size: Vec3::ONE }),
            material: MaterialData::default(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "source", content = "value", rename_all = "snake_case")]
pub enum MeshSource {
    /// A procedural Bevy primitive, emitted as `meshes.add(Cuboid::new(..))`.
    Primitive(PrimitiveShape),
    /// A mesh asset path such as `models/robot.gltf#Mesh0/Primitive0`.
    Asset(String),
}

impl MeshSource {
    pub fn label(&self) -> String {
        match self {
            Self::Primitive(shape) => shape.label().to_string(),
            Self::Asset(path) => path.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrimitiveShape {
    Cuboid { size: Vec3 },
    Sphere { radius: f32 },
    Plane { size: Vec2 },
    Cylinder { radius: f32, height: f32 },
    Capsule { radius: f32, length: f32 },
}

impl PrimitiveShape {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Cuboid { .. } => "Cube",
            Self::Sphere { .. } => "Sphere",
            Self::Plane { .. } => "Plane",
            Self::Cylinder { .. } => "Cylinder",
            Self::Capsule { .. } => "Capsule",
        }
    }

    /// Approximate local-space bounds, used by the 3D preview and picking.
    pub fn half_extents(&self) -> Vec3 {
        match self {
            Self::Cuboid { size } => *size * 0.5,
            Self::Sphere { radius } => Vec3::splat(*radius),
            Self::Plane { size } => Vec3::new(size.x * 0.5, 0.01, size.y * 0.5),
            Self::Cylinder { radius, height } => Vec3::new(*radius, *height * 0.5, *radius),
            Self::Capsule { radius, length } => {
                Vec3::new(*radius, *length * 0.5 + *radius, *radius)
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MaterialData {
    pub base_color: Color,
    pub metallic: f32,
    pub perceptual_roughness: f32,
    pub unlit: bool,
}

impl Default for MaterialData {
    fn default() -> Self {
        Self {
            base_color: Color::srgba(0.45, 0.62, 0.95, 1.0),
            metallic: 0.0,
            perceptual_roughness: 0.5,
            unlit: false,
        }
    }
}

// ---------------------------------------------------------------------------
// Visibility & custom components
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VisibilityMode {
    Inherited,
    Visible,
    Hidden,
}

impl VisibilityMode {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Inherited => "Inherited",
            Self::Visible => "Visible",
            Self::Hidden => "Hidden",
        }
    }
}

/// Escape hatch for project-specific Bevy components.
///
/// Field values are raw Rust/BSN expressions (`10.0`, `Vec3::new(0.0, 1.0, 0.0)`,
/// `Color::WHITE`, ...). The editor stores them verbatim and emits them into the
/// generated struct literal, so the project's component type must be in scope.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CustomComponent {
    pub type_path: String,
    pub fields: Vec<CustomField>,
}

impl Default for CustomComponent {
    fn default() -> Self {
        Self {
            type_path: "MyComponent".into(),
            fields: Vec::new(),
        }
    }
}

impl CustomComponent {
    pub fn short_name(&self) -> &str {
        self.type_path
            .rsplit("::")
            .next()
            .unwrap_or(self.type_path.as_str())
    }

    pub fn is_valid(&self) -> bool {
        is_rust_path(&self.type_path) && self.fields.iter().all(|field| is_rust_ident(&field.name))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CustomField {
    pub name: String,
    pub expr: String,
}

/// Whether a string is a valid (possibly qualified) Rust type path.
pub fn is_rust_path(value: &str) -> bool {
    !value.is_empty()
        && value
            .split("::")
            .all(|segment| is_rust_ident(segment.trim()))
}

/// Whether a string is a reserved Rust keyword (including `_`), which cannot be
/// used as an identifier even though it is lexically valid.
pub fn is_rust_keyword(value: &str) -> bool {
    matches!(
        value,
        "abstract"
            | "as"
            | "async"
            | "await"
            | "become"
            | "box"
            | "break"
            | "const"
            | "continue"
            | "crate"
            | "do"
            | "dyn"
            | "else"
            | "enum"
            | "extern"
            | "false"
            | "final"
            | "fn"
            | "for"
            | "gen"
            | "if"
            | "impl"
            | "in"
            | "let"
            | "loop"
            | "macro"
            | "match"
            | "mod"
            | "move"
            | "mut"
            | "override"
            | "priv"
            | "pub"
            | "ref"
            | "return"
            | "self"
            | "Self"
            | "static"
            | "struct"
            | "super"
            | "trait"
            | "true"
            | "try"
            | "type"
            | "typeof"
            | "unsafe"
            | "unsized"
            | "use"
            | "virtual"
            | "where"
            | "while"
            | "yield"
            | "_"
    )
}

/// Whether a string is a valid Rust identifier (ASCII subset + keyword check;
/// good enough for component/field names and generated identifiers).
pub fn is_rust_ident(value: &str) -> bool {
    if value.is_empty() || is_rust_keyword(value) {
        return false;
    }
    let mut chars = value.chars();
    match chars.next() {
        Some(first) if first == '_' || first.is_ascii_alphabetic() => {}
        _ => return false,
    }
    chars.all(|c| c == '_' || c.is_ascii_alphanumeric())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn component_keys_are_stable_and_unique_per_custom_type() {
        assert_eq!(
            ComponentData::from_kind(ComponentKind::Sprite).key(),
            "sprite"
        );
        let a = ComponentData::Custom(CustomComponent {
            type_path: "game::Health".into(),
            fields: vec![],
        });
        let b = ComponentData::Custom(CustomComponent {
            type_path: "game::Mana".into(),
            fields: vec![],
        });
        assert_ne!(a.key(), b.key());
        assert_eq!(a.label(), "Health");
    }

    #[test]
    fn rust_ident_validation() {
        assert!(is_rust_ident("Health"));
        assert!(is_rust_ident("_health2"));
        assert!(!is_rust_ident("2health"));
        assert!(!is_rust_ident("my health"));
        assert!(is_rust_path("game::components::Health"));
        assert!(!is_rust_path("game::"));
    }

    #[test]
    fn asset_references_finds_sprite_image() {
        let component = ComponentData::Sprite(SpriteData {
            image: Some("textures/hero.png".into()),
            ..Default::default()
        });
        assert_eq!(
            component.asset_references(),
            vec![("image", "textures/hero.png")]
        );
    }

    #[test]
    fn ron_round_trip_of_all_builtin_kinds() {
        for kind in ComponentKind::ALL {
            let original = ComponentData::from_kind(kind);
            let text = ron::ser::to_string(&original).unwrap();
            let parsed: ComponentData = ron::from_str(&text).unwrap();
            assert_eq!(original, parsed, "round-trip failed for {kind:?}: {text}");
        }
        let custom = ComponentData::Custom(CustomComponent {
            type_path: "game::Health".into(),
            fields: vec![CustomField {
                name: "current".into(),
                expr: "10.0".into(),
            }],
        });
        let text = ron::ser::to_string(&custom).unwrap();
        assert_eq!(custom, ron::from_str(&text).unwrap());
    }
}
