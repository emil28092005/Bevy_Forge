//! Small, dependency-free math types used by the scene model.
//!
//! Bevy Forge stores rotations as XYZ Euler angles in degrees because that is what
//! humans edit in the inspector and what the viewport gizmos manipulate. Conversion
//! helpers to quaternions are used for hierarchy composition and 3D preview.

use serde::{Deserialize, Serialize};
use std::ops::{Add, Div, Mul, Neg, Sub};

/// A two-dimensional vector in world units or pixels, depending on context.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

impl Vec2 {
    pub const ZERO: Self = Self::new(0.0, 0.0);
    pub const ONE: Self = Self::new(1.0, 1.0);
    pub const X: Self = Self::new(1.0, 0.0);
    pub const Y: Self = Self::new(0.0, 1.0);

    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    pub fn splat(v: f32) -> Self {
        Self::new(v, v)
    }

    pub fn length(self) -> f32 {
        self.length_squared().sqrt()
    }

    pub fn length_squared(self) -> f32 {
        self.x * self.x + self.y * self.y
    }

    pub fn distance(self, other: Self) -> f32 {
        (self - other).length()
    }

    pub fn normalized_or_zero(self) -> Self {
        let len = self.length();
        if len > f32::EPSILON {
            self / len
        } else {
            Self::ZERO
        }
    }

    pub fn dot(self, other: Self) -> f32 {
        self.x * other.x + self.y * other.y
    }

    pub fn min(self, other: Self) -> Self {
        Self::new(self.x.min(other.x), self.y.min(other.y))
    }

    pub fn max(self, other: Self) -> Self {
        Self::new(self.x.max(other.x), self.y.max(other.y))
    }

    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite()
    }

    pub const fn to_array(self) -> [f32; 2] {
        [self.x, self.y]
    }
}

impl Add for Vec2 {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        Self::new(self.x + rhs.x, self.y + rhs.y)
    }
}

impl Sub for Vec2 {
    type Output = Self;
    fn sub(self, rhs: Self) -> Self {
        Self::new(self.x - rhs.x, self.y - rhs.y)
    }
}

impl Mul<f32> for Vec2 {
    type Output = Self;
    fn mul(self, rhs: f32) -> Self {
        Self::new(self.x * rhs, self.y * rhs)
    }
}

impl Div<f32> for Vec2 {
    type Output = Self;
    fn div(self, rhs: f32) -> Self {
        Self::new(self.x / rhs, self.y / rhs)
    }
}

impl Neg for Vec2 {
    type Output = Self;
    fn neg(self) -> Self {
        Self::new(-self.x, -self.y)
    }
}

/// A three-dimensional vector.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub const ZERO: Self = Self::new(0.0, 0.0, 0.0);
    pub const ONE: Self = Self::new(1.0, 1.0, 1.0);
    pub const X: Self = Self::new(1.0, 0.0, 0.0);
    pub const Y: Self = Self::new(0.0, 1.0, 0.0);
    pub const Z: Self = Self::new(0.0, 0.0, 1.0);

    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }

    pub fn splat(v: f32) -> Self {
        Self::new(v, v, v)
    }

    pub fn length(self) -> f32 {
        self.length_squared().sqrt()
    }

    pub fn length_squared(self) -> f32 {
        self.x * self.x + self.y * self.y + self.z * self.z
    }

    pub fn distance(self, other: Self) -> f32 {
        (self - other).length()
    }

    pub fn normalized_or_zero(self) -> Self {
        let len = self.length();
        if len > f32::EPSILON {
            self / len
        } else {
            Self::ZERO
        }
    }

    pub fn dot(self, other: Self) -> f32 {
        self.x * other.x + self.y * other.y + self.z * other.z
    }

    pub fn cross(self, other: Self) -> Self {
        Self::new(
            self.y * other.z - self.z * other.y,
            self.z * other.x - self.x * other.z,
            self.x * other.y - self.y * other.x,
        )
    }

    pub fn is_finite(self) -> bool {
        self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
    }

    pub const fn to_array(self) -> [f32; 3] {
        [self.x, self.y, self.z]
    }

    /// XY part as a 2D vector (useful for picking sprites in the 3D view).
    pub const fn xy(self) -> Vec2 {
        Vec2::new(self.x, self.y)
    }
}

impl Add for Vec3 {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        Self::new(self.x + rhs.x, self.y + rhs.y, self.z + rhs.z)
    }
}

impl Sub for Vec3 {
    type Output = Self;
    fn sub(self, rhs: Self) -> Self {
        Self::new(self.x - rhs.x, self.y - rhs.y, self.z - rhs.z)
    }
}

impl Mul<f32> for Vec3 {
    type Output = Self;
    fn mul(self, rhs: f32) -> Self {
        Self::new(self.x * rhs, self.y * rhs, self.z * rhs)
    }
}

impl Mul<Vec3> for Vec3 {
    type Output = Self;
    fn mul(self, rhs: Vec3) -> Self {
        Self::new(self.x * rhs.x, self.y * rhs.y, self.z * rhs.z)
    }
}

impl Div<f32> for Vec3 {
    type Output = Self;
    fn div(self, rhs: f32) -> Self {
        Self::new(self.x / rhs, self.y / rhs, self.z / rhs)
    }
}

impl Neg for Vec3 {
    type Output = Self;
    fn neg(self) -> Self {
        Self::new(-self.x, -self.y, -self.z)
    }
}

/// A linear RGBA color with components in `0.0..=1.0`.
///
/// The editor exposes these as sRGB values; conversion functions are provided for
/// hex display and for Bevy's `Color::srgba` in generated code.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Default for Color {
    fn default() -> Self {
        Self::WHITE
    }
}

impl Color {
    pub const WHITE: Self = Self::srgba(1.0, 1.0, 1.0, 1.0);
    pub const BLACK: Self = Self::srgba(0.0, 0.0, 0.0, 1.0);
    pub const TRANSPARENT: Self = Self::srgba(0.0, 0.0, 0.0, 0.0);
    pub const RED: Self = Self::srgba(0.9, 0.25, 0.25, 1.0);
    pub const GREEN: Self = Self::srgba(0.35, 0.8, 0.45, 1.0);
    pub const BLUE: Self = Self::srgba(0.35, 0.55, 0.95, 1.0);

    pub const fn srgba(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    pub const fn srgb(r: f32, g: f32, b: f32) -> Self {
        Self::srgba(r, g, b, 1.0)
    }

    pub fn from_rgba8(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self::srgba(
            r as f32 / 255.0,
            g as f32 / 255.0,
            b as f32 / 255.0,
            a as f32 / 255.0,
        )
    }

    pub fn to_rgba8(self) -> [u8; 4] {
        let channel = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        [
            channel(self.r),
            channel(self.g),
            channel(self.b),
            channel(self.a),
        ]
    }

    /// Parse `#RRGGBB` or `#RRGGBBAA` (the leading `#` is optional).
    ///
    /// Non-ASCII input returns `None`; never panics on arbitrary user text.
    pub fn from_hex(hex: &str) -> Option<Self> {
        let hex = hex.trim().trim_start_matches('#');
        if !hex.is_ascii() || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        let parse = |start: usize| u8::from_str_radix(&hex[start..start + 2], 16).ok();
        match hex.len() {
            6 => Some(Self::from_rgba8(parse(0)?, parse(2)?, parse(4)?, 255)),
            8 => Some(Self::from_rgba8(parse(0)?, parse(2)?, parse(4)?, parse(6)?)),
            _ => None,
        }
    }

    /// Format as `#RRGGBB` (alpha is dropped).
    pub fn to_hex(self) -> String {
        let [r, g, b, _] = self.to_rgba8();
        format!("#{r:02X}{g:02X}{b:02X}")
    }

    pub fn is_finite(self) -> bool {
        self.r.is_finite() && self.g.is_finite() && self.b.is_finite() && self.a.is_finite()
    }

    pub const fn to_array(self) -> [f32; 4] {
        [self.r, self.g, self.b, self.a]
    }
}

/// A local transform, mirroring the fields of Bevy's `Transform`.
///
/// `rotation` is stored as XYZ Euler angles in degrees. Bevy itself stores a
/// quaternion; the generated code converts back with
/// `Quat::from_euler(EulerRot::XYZ, x, y, z)`.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Transform {
    pub translation: Vec3,
    pub rotation: Vec3,
    pub scale: Vec3,
}

impl Default for Transform {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Transform {
    pub const IDENTITY: Self = Self {
        translation: Vec3::ZERO,
        rotation: Vec3::ZERO,
        scale: Vec3::ONE,
    };

    pub const fn from_translation(translation: Vec3) -> Self {
        Self {
            translation,
            rotation: Vec3::ZERO,
            scale: Vec3::ONE,
        }
    }

    pub const fn from_xyz(x: f32, y: f32, z: f32) -> Self {
        Self::from_translation(Vec3::new(x, y, z))
    }

    pub const fn with_rotation(mut self, rotation: Vec3) -> Self {
        self.rotation = rotation;
        self
    }

    pub const fn with_scale(mut self, scale: Vec3) -> Self {
        self.scale = scale;
        self
    }

    pub fn is_finite(self) -> bool {
        self.translation.is_finite() && self.rotation.is_finite() && self.scale.is_finite()
    }

    pub fn is_identity(self) -> bool {
        self.translation == Vec3::ZERO && self.rotation == Vec3::ZERO && self.scale == Vec3::ONE
    }

    /// Compose a parent transform with a child local transform.
    pub fn compose(parent: Self, child: Self) -> Self {
        let parent_q = quat_from_euler_deg(parent.rotation);
        let child_q = quat_from_euler_deg(child.rotation);
        let q = quat_mul(parent_q, child_q);
        Self {
            translation: parent.translation
                + quat_rotate_vec3(parent_q, parent.scale * child.translation),
            rotation: quat_to_euler_deg(quat_normalize(q)),
            scale: parent.scale * child.scale,
        }
    }

    /// Transform a point by this transform.
    pub fn transform_point(self, point: Vec3) -> Vec3 {
        self.translation + quat_rotate_vec3(quat_from_euler_deg(self.rotation), self.scale * point)
    }

    /// Transform a direction (ignores translation, applies scale and rotation).
    pub fn transform_direction(self, direction: Vec3) -> Vec3 {
        quat_rotate_vec3(quat_from_euler_deg(self.rotation), self.scale * direction)
    }
}

/// An axis-aligned 2D rectangle used for viewport fitting and picking.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bounds2 {
    pub min: Vec2,
    pub max: Vec2,
}

impl Bounds2 {
    pub fn new(min: Vec2, max: Vec2) -> Self {
        Self {
            min: min.min(max),
            max: min.max(max),
        }
    }

    pub fn from_center_size(center: Vec2, size: Vec2) -> Self {
        let half = size * 0.5;
        Self::new(center - half, center + half)
    }

    pub fn empty() -> Self {
        Self {
            min: Vec2::splat(f32::INFINITY),
            max: Vec2::splat(f32::NEG_INFINITY),
        }
    }

    pub fn is_empty(self) -> bool {
        self.min.x > self.max.x || self.min.y > self.max.y
    }

    pub fn center(self) -> Vec2 {
        (self.min + self.max) * 0.5
    }

    pub fn size(self) -> Vec2 {
        self.max - self.min
    }

    pub fn contains(self, point: Vec2) -> bool {
        point.x >= self.min.x
            && point.x <= self.max.x
            && point.y >= self.min.y
            && point.y <= self.max.y
    }

    pub fn union(self, other: Self) -> Self {
        if self.is_empty() {
            return other;
        }
        if other.is_empty() {
            return self;
        }
        Self::new(self.min.min(other.min), self.max.max(other.max))
    }

    pub fn expand(self, amount: f32) -> Self {
        Self::new(
            self.min - Vec2::splat(amount),
            self.max + Vec2::splat(amount),
        )
    }

    pub fn corners(self) -> [Vec2; 4] {
        [
            self.min,
            Vec2::new(self.max.x, self.min.y),
            self.max,
            Vec2::new(self.min.x, self.max.y),
        ]
    }
}

/// Quaternion as `[x, y, z, w]`.
pub type Quat = [f32; 4];

pub const QUAT_IDENTITY: Quat = [0.0, 0.0, 0.0, 1.0];

pub fn quat_from_euler_deg(euler: Vec3) -> Quat {
    let (x, y, z) = (
        euler.x.to_radians() * 0.5,
        euler.y.to_radians() * 0.5,
        euler.z.to_radians() * 0.5,
    );
    let (sx, cx) = x.sin_cos();
    let (sy, cy) = y.sin_cos();
    let (sz, cz) = z.sin_cos();
    // XYZ order, matching Bevy's `Quat::from_euler(EulerRot::XYZ, ..)`.
    [
        sx * cy * cz + cx * sy * sz,
        cx * sy * cz - sx * cy * sz,
        cx * cy * sz + sx * sy * cz,
        cx * cy * cz - sx * sy * sz,
    ]
}

pub fn quat_mul(a: Quat, b: Quat) -> Quat {
    let [ax, ay, az, aw] = a;
    let [bx, by, bz, bw] = b;
    [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]
}

pub fn quat_normalize(q: Quat) -> Quat {
    let len = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if len > f32::EPSILON {
        [q[0] / len, q[1] / len, q[2] / len, q[3] / len]
    } else {
        QUAT_IDENTITY
    }
}

pub fn quat_rotate_vec3(q: Quat, v: Vec3) -> Vec3 {
    let [x, y, z, w] = quat_normalize(q);
    // q * v * q^-1, expanded.
    let uv = Vec3::new(y * v.z - z * v.y, z * v.x - x * v.z, x * v.y - y * v.x);
    let uuv = Vec3::new(
        y * uv.z - z * uv.y,
        z * uv.x - x * uv.z,
        x * uv.y - y * uv.x,
    );
    v + (uv * w + uuv) * 2.0
}

pub fn quat_to_euler_deg(q: Quat) -> Vec3 {
    // Inverse of `quat_from_euler_deg` for intrinsic XYZ, matching glam's
    // `Quat::to_euler(EulerRot::XYZ)`. The rotation matrix is stored row-major;
    // glam indexes columns first, hence the transposed reads in the formulas.
    let [x, y, z, w] = quat_normalize(q);
    let m00 = 1.0 - 2.0 * (y * y + z * z);
    let m01 = 2.0 * (x * y - w * z);
    let m02 = 2.0 * (x * z + w * y);
    let m11 = 1.0 - 2.0 * (x * x + z * z);
    let m12 = 2.0 * (y * z - w * x);
    let m21 = 2.0 * (y * z + w * x);
    let m22 = 1.0 - 2.0 * (x * x + y * y);

    let cy = (m00 * m00 + m01 * m01).sqrt();
    let (ex, ey, ez) = if cy > 16.0 * f32::EPSILON {
        (m12.atan2(m22), (-m02).atan2(cy), m01.atan2(m00))
    } else {
        // Gimbal lock: only x and z are coupled; keep z at zero.
        ((-m21).atan2(m11), (-m02).atan2(cy), 0.0)
    };

    Vec3::new((-ex).to_degrees(), (-ey).to_degrees(), (-ez).to_degrees())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_hex_round_trip() {
        let color = Color::from_hex("#ff8000").unwrap();
        assert_eq!(color.to_rgba8(), [255, 128, 0, 255]);
        assert_eq!(color.to_hex(), "#FF8000");
        assert_eq!(Color::from_hex("#FF800080").unwrap().a, 128.0 / 255.0);
        assert!(Color::from_hex("nope").is_none());
        assert!(Color::from_hex("aéabc").is_none());
        assert!(Color::from_hex("#１２３４５６").is_none());
    }

    #[test]
    fn identity_composition_is_neutral() {
        let t = Transform::from_xyz(1.0, 2.0, 3.0).with_rotation(Vec3::new(10.0, 20.0, 30.0));
        let composed = Transform::compose(Transform::IDENTITY, t);
        assert!((composed.translation - t.translation).length() < 1e-5);
        assert!((composed.rotation - t.rotation).length() < 1e-3);
        assert!((composed.scale - t.scale).length() < 1e-5);
    }

    #[test]
    fn nested_translation_rotates_child_offset() {
        let parent = Transform::from_xyz(10.0, 0.0, 0.0).with_rotation(Vec3::new(0.0, 0.0, 90.0));
        let child = Transform::from_xyz(0.0, 2.0, 0.0);
        let world = Transform::compose(parent, child);
        assert!(
            (world.translation.x - 8.0).abs() < 1e-4,
            "{:?}",
            world.translation
        );
        assert!(
            (world.translation.y - 0.0).abs() < 1e-4,
            "{:?}",
            world.translation
        );
    }

    #[test]
    fn quat_rotates_z_by_ninety_degrees() {
        let q = quat_from_euler_deg(Vec3::new(0.0, 0.0, 90.0));
        let v = quat_rotate_vec3(q, Vec3::new(1.0, 0.0, 0.0));
        assert!((v.x - 0.0).abs() < 1e-5);
        assert!((v.y - 1.0).abs() < 1e-5);
    }

    #[test]
    fn bounds_union_and_empty() {
        let a = Bounds2::from_center_size(Vec2::new(0.0, 0.0), Vec2::splat(2.0));
        let b = Bounds2::from_center_size(Vec2::new(5.0, 5.0), Vec2::splat(2.0));
        let u = a.union(b);
        assert_eq!(u.min, Vec2::new(-1.0, -1.0));
        assert_eq!(u.max, Vec2::new(6.0, 6.0));
        assert!(Bounds2::empty().union(a) == a);
    }
}
