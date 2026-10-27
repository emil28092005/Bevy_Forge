//! Scene validation used by the inspector, `forge validate`, and the editor's
//! problems panel.
//!
//! Validation is intentionally tolerant: a corrupt document must produce issues
//! instead of panicking, and the report is sorted so that output is deterministic
//! across runs (important for `forge validate` and snapshot-style tests).

use crate::assets::{AssetIndex, AssetKind};
use crate::components::{
    is_rust_ident, is_rust_path, ComponentData, CustomComponent, DirectionalLightData,
    MaterialData, Mesh3dData, MeshSource, PointLightData, SpriteData, Text2dData,
};
use crate::math::{Color, Transform, Vec3};
use crate::scene::{EntityId, SceneDoc};
use std::collections::{HashMap, HashSet};
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Info,
    Warning,
    Error,
}

impl Severity {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Info => "info",
            Self::Warning => "warning",
            Self::Error => "error",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Issue {
    pub severity: Severity,
    pub entity: Option<EntityId>,
    /// Field or component path, e.g. `sprite.image`.
    pub field: Option<String>,
    pub message: String,
}

impl Issue {
    pub fn error(message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Error,
            entity: None,
            field: None,
            message: message.into(),
        }
    }

    pub fn warning(message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Warning,
            entity: None,
            field: None,
            message: message.into(),
        }
    }

    pub fn info(message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Info,
            entity: None,
            field: None,
            message: message.into(),
        }
    }

    pub fn with_entity(mut self, entity: EntityId) -> Self {
        self.entity = Some(entity);
        self
    }

    pub fn with_field(mut self, field: impl Into<String>) -> Self {
        self.field = Some(field.into());
        self
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ValidationReport {
    pub issues: Vec<Issue>,
}

impl ValidationReport {
    pub fn is_ok(&self) -> bool {
        !self
            .issues
            .iter()
            .any(|issue| issue.severity == Severity::Error)
    }

    pub fn errors(&self) -> usize {
        self.count(Severity::Error)
    }

    pub fn warnings(&self) -> usize {
        self.count(Severity::Warning)
    }

    pub fn count(&self, severity: Severity) -> usize {
        self.issues
            .iter()
            .filter(|issue| issue.severity == severity)
            .count()
    }

    pub fn by_entity(&self, entity: EntityId) -> Vec<&Issue> {
        self.issues
            .iter()
            .filter(|issue| issue.entity == Some(entity))
            .collect()
    }

    pub fn sorted(&self) -> Vec<&Issue> {
        let mut issues: Vec<&Issue> = self.issues.iter().collect();
        issues.sort_by_key(|issue| std::cmp::Reverse(issue.severity));
        issues
    }
}

/// Validate a scene.
///
/// Without an asset index only structural/data checks run. With one, missing image
/// and mesh files are reported too.
pub fn validate_scene(doc: &SceneDoc, assets: Option<&AssetIndex>) -> ValidationReport {
    let mut issues = Vec::new();

    check_structure(doc, &mut issues);
    check_duplicate_names(doc, &mut issues);

    let mut counts = SceneCounts::default();
    for (&id, node) in &doc.entities {
        check_name(id, &node.name, &mut issues);
        check_transform(id, &node.transform, &mut issues);

        if node.components.is_empty() {
            issues.push(
                Issue::info("entity has no components besides its Transform").with_entity(id),
            );
        }

        let mut component_keys = HashSet::new();
        for component in &node.components {
            if !component_keys.insert(component.key()) {
                issues.push(
                    Issue::error(format!(
                        "entity {id} has more than one {} component",
                        component.label()
                    ))
                    .with_entity(id)
                    .with_field("components"),
                );
            }
            match component {
                ComponentData::Sprite(sprite) => check_sprite(id, sprite, assets, &mut issues),
                ComponentData::Text2d(text) => check_text(id, text, &mut issues),
                ComponentData::Camera2d => counts.cameras_2d += 1,
                ComponentData::Camera3d => counts.cameras_3d += 1,
                ComponentData::PointLight(light) => {
                    counts.lights += 1;
                    check_point_light(id, light, &mut issues);
                }
                ComponentData::DirectionalLight(light) => {
                    counts.lights += 1;
                    check_directional_light(id, light, &mut issues);
                }
                ComponentData::Mesh3d(mesh) => {
                    counts.meshes += 1;
                    check_mesh(id, mesh, assets, &mut issues);
                }
                ComponentData::Visibility(_) => {}
                ComponentData::Custom(custom) => check_custom_component(id, custom, &mut issues),
            }
        }
    }

    let cameras = counts.cameras_2d + counts.cameras_3d;
    match cameras {
        0 => issues.push(Issue::info("scene has no camera")),
        1 => {}
        count => issues.push(Issue::info(format!(
            "scene has {count} cameras; Bevy typically renders one per window"
        ))),
    }
    if counts.cameras_2d > 0 && counts.cameras_3d > 0 {
        issues.push(Issue::warning(
            "scene mixes 2D and 3D cameras; a single camera mode is typical",
        ));
    }
    if counts.meshes > 0 && counts.lights == 0 {
        issues.push(Issue::info(
            "scene contains 3D meshes but no light; they will render unlit or black",
        ));
    }

    sort_issues(&mut issues);
    ValidationReport { issues }
}

#[derive(Clone, Copy, Debug, Default)]
struct SceneCounts {
    cameras_2d: usize,
    cameras_3d: usize,
    lights: usize,
    meshes: usize,
}

/// Sort issues by severity (most severe first), then entity id (scene-wide
/// issues with `entity: None` first, then ascending ids), then message, then
/// field. The last two keys make the order total even when messages collide.
fn sort_issues(issues: &mut [Issue]) {
    issues.sort_by(|a, b| {
        b.severity
            .cmp(&a.severity)
            .then_with(|| a.entity.cmp(&b.entity))
            .then_with(|| a.message.cmp(&b.message))
            .then_with(|| a.field.cmp(&b.field))
    });
}

// ---------------------------------------------------------------------------
// Structural invariants
// ---------------------------------------------------------------------------

fn check_structure(doc: &SceneDoc, issues: &mut Vec<Issue>) {
    for problem in doc.check_integrity() {
        issues.push(Issue::error(problem));
    }

    let max_id = doc.entities.keys().max().copied().unwrap_or(0);
    if doc.next_id <= max_id || doc.next_id == u64::MAX {
        issues.push(
            Issue::error(format!(
                "next_id {} is not greater than every entity id (max {max_id}) or cannot be incremented",
                doc.next_id
            ))
            .with_field("next_id"),
        );
    }

    // `check_integrity` checks every edge individually but cannot see duplicate
    // edges or unreachable nodes, so count how often each node is referenced.
    let mut references: HashMap<EntityId, usize> = HashMap::new();
    for root in &doc.roots {
        *references.entry(*root).or_insert(0) += 1;
    }
    for node in doc.entities.values() {
        for child in &node.children {
            *references.entry(*child).or_insert(0) += 1;
        }
    }

    let mut ids: Vec<EntityId> = doc.entities.keys().copied().collect();
    ids.sort_unstable();
    for id in ids {
        match references.get(&id).copied().unwrap_or(0) {
            1 => {}
            0 => issues.push(
                Issue::error(format!("entity {id} is not reachable from the scene roots"))
                    .with_entity(id)
                    .with_field("parent"),
            ),
            count => issues.push(
                Issue::error(format!(
                    "entity {id} is referenced {count} times in the hierarchy"
                ))
                .with_entity(id)
                .with_field("parent"),
            ),
        }
    }

    for &id in doc.entities.keys() {
        let self_parent = doc.entity(id).and_then(|node| node.parent) == Some(id);
        if self_parent {
            issues.push(
                Issue::error(format!("entity {id} is its own parent"))
                    .with_entity(id)
                    .with_field("parent"),
            );
        } else if parent_chain_has_cycle(doc, id) {
            issues.push(
                Issue::error(format!(
                    "entity {id} is part of a hierarchy cycle (its parent chain never reaches a root)"
                ))
                .with_entity(id)
                .with_field("parent"),
            );
        }
    }
}

/// Walk the parent chain with a visited set. Returns `true` when an id is
/// reached twice. There is no fixed depth cap: a long valid chain is legal, and
/// a long cycle must still be reported.
fn parent_chain_has_cycle(doc: &SceneDoc, start: EntityId) -> bool {
    let mut seen = HashSet::new();
    let mut current = Some(start);
    while let Some(id) = current {
        if !seen.insert(id) {
            return true;
        }
        current = doc.entity(id).and_then(|node| node.parent);
    }
    false
}

fn check_duplicate_names(doc: &SceneDoc, issues: &mut Vec<Issue>) {
    let mut groups: HashMap<&str, Vec<EntityId>> = HashMap::new();
    for (&id, node) in &doc.entities {
        groups.entry(node.name.as_str()).or_default().push(id);
    }
    for (name, ids) in groups {
        if ids.len() < 2 {
            continue;
        }
        let count = ids.len();
        for id in ids {
            issues.push(
                Issue::warning(format!(
                    "entity name {name:?} is not unique ({count} entities share it)"
                ))
                .with_entity(id)
                .with_field("name"),
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Entity fields
// ---------------------------------------------------------------------------

fn check_name(entity: EntityId, name: &str, issues: &mut Vec<Issue>) {
    if name.trim().is_empty() {
        let message = if name.is_empty() {
            "entity name is empty"
        } else {
            "entity name is only whitespace"
        };
        issues.push(
            Issue::warning(message)
                .with_entity(entity)
                .with_field("name"),
        );
    }
}

fn check_transform(entity: EntityId, transform: &Transform, issues: &mut Vec<Issue>) {
    for (field, value) in [
        ("transform.translation", transform.translation),
        ("transform.rotation", transform.rotation),
        ("transform.scale", transform.scale),
    ] {
        if !value.is_finite() {
            issues.push(
                Issue::error(format!("{field} contains a non-finite value"))
                    .with_entity(entity)
                    .with_field(field),
            );
        }
    }

    if transform.scale.is_finite() && has_zero_axis(transform.scale) {
        issues.push(
            Issue::warning("transform scale has a zero axis; the entity renders flat")
                .with_entity(entity)
                .with_field("transform.scale"),
        );
    }
}

fn has_zero_axis(value: Vec3) -> bool {
    value.x == 0.0 || value.y == 0.0 || value.z == 0.0
}

// ---------------------------------------------------------------------------
// Built-in components
// ---------------------------------------------------------------------------

fn check_sprite(
    entity: EntityId,
    sprite: &SpriteData,
    assets: Option<&AssetIndex>,
    issues: &mut Vec<Issue>,
) {
    if let Some(size) = sprite.custom_size {
        if !(size.x.is_finite() && size.x > 0.0 && size.y.is_finite() && size.y > 0.0) {
            issues.push(
                Issue::error("sprite custom_size must be positive and finite")
                    .with_entity(entity)
                    .with_field("sprite.custom_size"),
            );
        }
    }

    match &sprite.image {
        Some(path) => check_asset_reference(
            entity,
            path,
            AssetKind::Image,
            "sprite.image",
            "sprite image",
            assets,
            issues,
        ),
        None if sprite.custom_size.is_none() => issues.push(
            Issue::warning("sprite has no image and no custom_size; it renders nothing")
                .with_entity(entity)
                .with_field("sprite"),
        ),
        None => {}
    }
}

fn check_text(entity: EntityId, text: &Text2dData, issues: &mut Vec<Issue>) {
    if !(text.font_size.is_finite() && text.font_size > 0.0) {
        issues.push(
            Issue::error("text2d font_size must be positive and finite")
                .with_entity(entity)
                .with_field("text2d.font_size"),
        );
    }
    if text.text.trim().is_empty() {
        issues.push(
            Issue::warning("text2d text is empty")
                .with_entity(entity)
                .with_field("text2d.text"),
        );
    }
}

fn check_point_light(entity: EntityId, light: &PointLightData, issues: &mut Vec<Issue>) {
    check_color(entity, "point_light.color", &light.color, issues);
    check_float(
        entity,
        "point_light.intensity",
        light.intensity,
        FloatRule::NonNegative,
        issues,
    );
    check_float(
        entity,
        "point_light.range",
        light.range,
        FloatRule::Positive,
        issues,
    );
}

fn check_directional_light(
    entity: EntityId,
    light: &DirectionalLightData,
    issues: &mut Vec<Issue>,
) {
    check_color(entity, "directional_light.color", &light.color, issues);
    check_float(
        entity,
        "directional_light.illuminance",
        light.illuminance,
        FloatRule::NonNegative,
        issues,
    );
}

fn check_mesh(
    entity: EntityId,
    mesh: &Mesh3dData,
    assets: Option<&AssetIndex>,
    issues: &mut Vec<Issue>,
) {
    if let MeshSource::Asset(path) = &mesh.mesh {
        check_asset_reference(
            entity,
            path,
            AssetKind::Mesh,
            "mesh3d.mesh",
            "mesh",
            assets,
            issues,
        );
    }
    check_material(entity, &mesh.material, issues);
}

fn check_material(entity: EntityId, material: &MaterialData, issues: &mut Vec<Issue>) {
    check_color(
        entity,
        "mesh3d.material.base_color",
        &material.base_color,
        issues,
    );
    check_unit_interval(
        entity,
        "mesh3d.material.metallic",
        material.metallic,
        issues,
    );
    check_unit_interval(
        entity,
        "mesh3d.material.perceptual_roughness",
        material.perceptual_roughness,
        issues,
    );
}

fn check_custom_component(entity: EntityId, custom: &CustomComponent, issues: &mut Vec<Issue>) {
    let type_ok = is_rust_path(&custom.type_path);
    if !type_ok {
        issues.push(
            Issue::error(format!(
                "custom component type path {:?} is not a valid Rust type path",
                custom.type_path
            ))
            .with_entity(entity)
            .with_field("custom.type_path"),
        );
    }
    // `custom.Health.current` is the documented field shape; fall back to a stable
    // pseudo-field when the type path itself is invalid or a field has no name.
    let type_label = if type_ok {
        custom.short_name()
    } else {
        "component"
    };

    for (index, field) in custom.fields.iter().enumerate() {
        let name_label = if field.name.trim().is_empty() {
            format!("fields[{index}]")
        } else {
            field.name.clone()
        };
        let field_path = format!("custom.{type_label}.{name_label}");

        if !is_rust_ident(&field.name) {
            issues.push(
                Issue::error(format!(
                    "custom component field {:?} is not a valid Rust identifier",
                    field.name
                ))
                .with_entity(entity)
                .with_field(field_path.as_str()),
            );
        }
        if field.expr.trim().is_empty() {
            issues.push(
                Issue::error(format!(
                    "custom component field {:?} has an empty expression",
                    field.name
                ))
                .with_entity(entity)
                .with_field(field_path.as_str()),
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Numeric rules
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
enum FloatRule {
    NonNegative,
    Positive,
}

fn check_float(
    entity: EntityId,
    field: &'static str,
    value: f32,
    rule: FloatRule,
    issues: &mut Vec<Issue>,
) {
    if !value.is_finite() {
        issues.push(
            Issue::error(format!("{field} is not a finite number"))
                .with_entity(entity)
                .with_field(field),
        );
        return;
    }
    let valid = match rule {
        FloatRule::NonNegative => value >= 0.0,
        FloatRule::Positive => value > 0.0,
    };
    if !valid {
        let message = match rule {
            FloatRule::NonNegative => format!("{field} must not be negative"),
            FloatRule::Positive => format!("{field} must be greater than zero"),
        };
        issues.push(Issue::error(message).with_entity(entity).with_field(field));
    }
}

fn check_color(entity: EntityId, field: &'static str, color: &Color, issues: &mut Vec<Issue>) {
    if !color.is_finite() {
        issues.push(
            Issue::error(format!("{field} contains a non-finite color channel"))
                .with_entity(entity)
                .with_field(field),
        );
    }
}

fn check_unit_interval(entity: EntityId, field: &'static str, value: f32, issues: &mut Vec<Issue>) {
    if !value.is_finite() {
        issues.push(
            Issue::error(format!("{field} is not a finite number"))
                .with_entity(entity)
                .with_field(field),
        );
    } else if !(0.0..=1.0).contains(&value) {
        issues.push(
            Issue::warning(format!("{field} should be within 0.0..=1.0 (got {value})"))
                .with_entity(entity)
                .with_field(field),
        );
    }
}

// ---------------------------------------------------------------------------
// Asset references
// ---------------------------------------------------------------------------

fn check_asset_reference(
    entity: EntityId,
    path: &str,
    expected: AssetKind,
    field: &'static str,
    label: &'static str,
    assets: Option<&AssetIndex>,
    issues: &mut Vec<Issue>,
) {
    if let Some(problem) = asset_path_problem(path) {
        issues.push(
            Issue::error(format!("{label} reference {path:?} is invalid: {problem}"))
                .with_entity(entity)
                .with_field(field),
        );
        return;
    }

    // glTF subasset references look like `models/robot.gltf#Mesh0/Primitive0`;
    // validate the base file and its extension, not the fragment.
    let lookup_path = path.split('#').next().unwrap_or(path);

    if let Some(index) = assets {
        // An index that failed to scan cannot prove a file is missing, so only
        // fall back to extension-based kind checks in that case.
        if index.error.is_none() {
            match index.find(path).or_else(|| index.find(lookup_path)) {
                None => {
                    issues.push(
                        Issue::error(format!("{label} not found in the project assets: {path:?}"))
                            .with_entity(entity)
                            .with_field(field),
                    );
                    return;
                }
                Some(entry) => {
                    report_kind_mismatch(
                        entity,
                        path,
                        expected,
                        AssetKind::from_path(Path::new(&entry.path)),
                        field,
                        label,
                        issues,
                    );
                    return;
                }
            }
        }
    }

    report_kind_mismatch(
        entity,
        path,
        expected,
        AssetKind::from_path(Path::new(lookup_path)),
        field,
        label,
        issues,
    );
}

fn report_kind_mismatch(
    entity: EntityId,
    path: &str,
    expected: AssetKind,
    actual: AssetKind,
    field: &'static str,
    label: &'static str,
    issues: &mut Vec<Issue>,
) {
    if actual == expected {
        return;
    }
    issues.push(
        Issue::error(format!(
            "{label} {path:?} is not {} (detected {})",
            expected_asset_name(expected),
            describe_asset_kind(actual)
        ))
        .with_entity(entity)
        .with_field(field),
    );
}

/// First structural problem of an asset path, in report priority order.
fn asset_path_problem(path: &str) -> Option<&'static str> {
    if path.trim().is_empty() {
        return Some("the path is empty");
    }
    if is_absolute_asset_path(path) {
        return Some("absolute paths are not allowed");
    }
    if path.split(['/', '\\']).any(|component| component == "..") {
        return Some("`..` path components are not allowed");
    }
    if path.contains('\\') {
        return Some("backslashes are not allowed (use `/`)");
    }
    None
}

fn is_absolute_asset_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    path.starts_with('/')
        || path.starts_with('\\')
        || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
}

fn expected_asset_name(kind: AssetKind) -> &'static str {
    match kind {
        AssetKind::Image => "an image asset",
        AssetKind::Mesh => "a mesh asset",
        AssetKind::Audio => "an audio asset",
        AssetKind::Font => "a font asset",
        AssetKind::Scene => "a scene asset",
        AssetKind::Shader => "a shader asset",
        AssetKind::Material => "a material asset",
        AssetKind::Other => "a known asset",
    }
}

fn describe_asset_kind(kind: AssetKind) -> &'static str {
    match kind {
        AssetKind::Image => "an image",
        AssetKind::Mesh => "a mesh",
        AssetKind::Audio => "audio",
        AssetKind::Font => "a font",
        AssetKind::Scene => "a scene",
        AssetKind::Shader => "a shader",
        AssetKind::Material => "a material",
        AssetKind::Other => "an unknown file type",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assets::AssetEntry;
    use crate::components::{
        CustomComponent, CustomField, DirectionalLightData, MaterialData, Mesh3dData, MeshSource,
        PointLightData, PrimitiveShape, SpriteData, Text2dData, VisibilityMode,
    };
    use crate::math::{Vec2, Vec3};
    use crate::scene::EntityNode;
    use std::path::{Path, PathBuf};

    // -- fixtures ----------------------------------------------------------

    fn index(paths: &[&str]) -> AssetIndex {
        AssetIndex {
            entries: paths
                .iter()
                .map(|path| AssetEntry {
                    path: (*path).to_string(),
                    abs_path: PathBuf::from("/tmp/assets").join(path),
                    kind: AssetKind::from_path(Path::new(path)),
                    size_bytes: 4,
                })
                .collect(),
            scanned_dir: PathBuf::from("/tmp/assets"),
            error: None,
        }
    }

    fn doc_with(name: &str, components: Vec<ComponentData>) -> (SceneDoc, EntityId) {
        let mut doc = SceneDoc::new("Validation Test");
        let id = doc.add_entity(name, None);
        for component in components {
            assert!(doc.add_component(id, component), "duplicate test component");
        }
        (doc, id)
    }

    fn sprite_component(image: Option<&str>, custom_size: Option<Vec2>) -> ComponentData {
        ComponentData::Sprite(SpriteData {
            image: image.map(str::to_string),
            custom_size,
            ..SpriteData::default()
        })
    }

    fn text_component(text: &str, font_size: f32) -> ComponentData {
        ComponentData::Text2d(Text2dData {
            text: text.to_string(),
            font_size,
            ..Text2dData::default()
        })
    }

    fn point_light_component(intensity: f32, range: f32) -> ComponentData {
        ComponentData::PointLight(PointLightData {
            intensity,
            range,
            ..PointLightData::default()
        })
    }

    fn directional_light_component(illuminance: f32) -> ComponentData {
        ComponentData::DirectionalLight(DirectionalLightData {
            illuminance,
            ..DirectionalLightData::default()
        })
    }

    fn mesh_component(mesh: MeshSource, metallic: f32, roughness: f32) -> ComponentData {
        ComponentData::Mesh3d(Mesh3dData {
            mesh,
            material: MaterialData {
                metallic,
                perceptual_roughness: roughness,
                ..MaterialData::default()
            },
        })
    }

    fn primitive() -> MeshSource {
        MeshSource::Primitive(PrimitiveShape::Cuboid { size: Vec3::ONE })
    }

    fn custom_component(type_path: &str, fields: &[(&str, &str)]) -> ComponentData {
        ComponentData::Custom(CustomComponent {
            type_path: type_path.to_string(),
            fields: fields
                .iter()
                .map(|(name, expr)| CustomField {
                    name: (*name).to_string(),
                    expr: (*expr).to_string(),
                })
                .collect(),
        })
    }

    fn node(
        id: EntityId,
        name: &str,
        parent: Option<EntityId>,
        children: Vec<EntityId>,
    ) -> EntityNode {
        EntityNode {
            id,
            name: name.to_string(),
            parent,
            children,
            transform: crate::math::Transform::IDENTITY,
            components: Vec::new(),
            locked: false,
        }
    }

    // -- assertion helpers -------------------------------------------------

    fn find_issue<'a>(
        report: &'a ValidationReport,
        severity: Severity,
        entity: Option<EntityId>,
        field: &str,
    ) -> Option<&'a Issue> {
        report.issues.iter().find(|issue| {
            issue.severity == severity
                && issue.entity == entity
                && issue.field.as_deref() == Some(field)
        })
    }

    fn assert_error(report: &ValidationReport, entity: Option<EntityId>, field: &str) {
        assert!(
            find_issue(report, Severity::Error, entity, field).is_some(),
            "expected error for entity {entity:?} field {field:?}, got {:#?}",
            report.issues
        );
    }

    fn assert_warning(report: &ValidationReport, entity: Option<EntityId>, field: &str) {
        assert!(
            find_issue(report, Severity::Warning, entity, field).is_some(),
            "expected warning for entity {entity:?} field {field:?}, got {:#?}",
            report.issues
        );
    }

    // -- tests -------------------------------------------------------------

    #[test]
    fn empty_scene_has_no_errors_and_reports_missing_camera() {
        let doc = SceneDoc::new("Empty");
        let report = validate_scene(&doc, None);
        assert!(report.is_ok());
        assert_eq!(report.errors(), 0);
        assert_eq!(report.warnings(), 0);
        assert_eq!(report.count(Severity::Info), 1);
        let issue = &report.issues[0];
        assert_eq!(issue.entity, None);
        assert!(issue.message.contains("no camera"), "{issue:?}");
        assert!(ValidationReport::default().is_ok());
    }

    #[test]
    fn valid_scene_with_camera_and_known_assets_has_no_issues() {
        let assets = index(&["textures/hero.png"]);
        let (mut doc, _sprite) = doc_with(
            "Hero",
            vec![sprite_component(
                Some("textures/hero.png"),
                Some(Vec2::new(32.0, 32.0)),
            )],
        );
        let camera = doc.add_entity("Camera", None);
        assert!(doc.add_component(camera, ComponentData::Camera2d));
        let light = doc.add_entity("Light", None);
        assert!(doc.add_component(light, ComponentData::PointLight(PointLightData::default())));

        let report = validate_scene(&doc, Some(&assets));
        assert!(report.is_ok(), "{:#?}", report.issues);
        assert!(report.issues.is_empty(), "{:#?}", report.issues);
    }

    #[test]
    fn missing_sprite_and_mesh_assets_are_errors_with_entity_and_field() {
        let empty_assets = index(&[]);
        let (mut doc, sprite_id) = doc_with(
            "Hero",
            vec![sprite_component(
                Some("textures/missing.png"),
                Some(Vec2::ONE),
            )],
        );
        let mesh_id = doc.add_entity("Rock", None);
        assert!(doc.add_component(
            mesh_id,
            mesh_component(MeshSource::Asset("models/rock.gltf".into()), 0.0, 0.5)
        ));

        let report = validate_scene(&doc, Some(&empty_assets));
        assert_eq!(report.errors(), 2, "{:#?}", report.issues);
        assert_error(&report, Some(sprite_id), "sprite.image");
        assert_error(&report, Some(mesh_id), "mesh3d.mesh");
        assert!(report
            .issues
            .iter()
            .any(|issue| issue.message.contains("not found")));

        // Without an index, missing files are never reported.
        let without_index = validate_scene(&doc, None);
        assert!(without_index.is_ok(), "{:#?}", without_index.issues);
        assert_eq!(without_index.errors(), 0);
    }

    #[test]
    fn asset_kind_mismatch_is_an_error() {
        let assets = index(&["sounds/boom.ogg", "textures/tile.png"]);
        let (mut doc, sprite_id) = doc_with(
            "Boom",
            vec![sprite_component(Some("sounds/boom.ogg"), Some(Vec2::ONE))],
        );
        let mesh_id = doc.add_entity("TileMesh", None);
        assert!(doc.add_component(
            mesh_id,
            mesh_component(MeshSource::Asset("textures/tile.png".into()), 0.0, 0.5)
        ));

        let report = validate_scene(&doc, Some(&assets));
        assert_error(&report, Some(sprite_id), "sprite.image");
        assert_error(&report, Some(mesh_id), "mesh3d.mesh");
        assert!(report
            .issues
            .iter()
            .any(|issue| issue.message.contains("not an image asset")));
        assert!(report
            .issues
            .iter()
            .any(|issue| issue.message.contains("not a mesh asset")));

        // Extension classification also catches the mismatch without an index.
        let without_index = validate_scene(&doc, None);
        assert_error(&without_index, Some(sprite_id), "sprite.image");
        assert_error(&without_index, Some(mesh_id), "mesh3d.mesh");
    }

    #[test]
    fn invalid_asset_paths_are_errors() {
        let paths = [
            "",
            "   ",
            "../secret.png",
            "a/../../b.png",
            "/etc/passwd",
            "C:\\textures\\hero.png",
            "textures\\hero.png",
        ];
        for path in paths {
            let (doc, id) = doc_with("Hero", vec![sprite_component(Some(path), Some(Vec2::ONE))]);
            let report = validate_scene(&doc, None);
            assert_error(&report, Some(id), "sprite.image");
            assert!(
                report
                    .issues
                    .iter()
                    .any(|issue| issue.message.contains("invalid")),
                "path {path:?} was not reported: {:#?}",
                report.issues
            );
        }

        let (doc, id) = doc_with(
            "Rock",
            vec![mesh_component(
                MeshSource::Asset("/absolute/rock.gltf".into()),
                0.0,
                0.5,
            )],
        );
        assert_error(&validate_scene(&doc, None), Some(id), "mesh3d.mesh");
    }

    #[test]
    fn parent_directory_substrings_are_not_path_traversal() {
        let assets = index(&["textures/..hidden.png", "textures/a..b.png"]);
        for path in ["textures/..hidden.png", "textures/a..b.png"] {
            let (doc, _id) = doc_with("Hero", vec![sprite_component(Some(path), Some(Vec2::ONE))]);
            let report = validate_scene(&doc, Some(&assets));
            assert!(
                report.is_ok(),
                "unexpected issues for {path:?}: {:#?}",
                report.issues
            );
        }
    }

    #[test]
    fn non_finite_transform_light_and_material_values_are_errors() {
        let (mut doc, id) = doc_with("Bad", vec![]);
        {
            let transform = &mut doc.entity_mut(id).expect("fixture entity").transform;
            transform.translation.x = f32::NAN;
            transform.rotation.y = f32::INFINITY;
            transform.scale.z = f32::NEG_INFINITY;
        }
        assert!(doc.add_component(id, point_light_component(f32::NAN, f32::INFINITY)));

        let mesh_id = doc.add_entity("Mesh", None);
        let mut mesh = mesh_component(primitive(), f32::INFINITY, f32::NAN);
        if let ComponentData::Mesh3d(data) = &mut mesh {
            data.material.base_color.r = f32::NAN;
        }
        assert!(doc.add_component(mesh_id, mesh));

        let report = validate_scene(&doc, None);
        for field in [
            "transform.translation",
            "transform.rotation",
            "transform.scale",
            "point_light.intensity",
            "point_light.range",
        ] {
            assert_error(&report, Some(id), field);
        }
        for field in [
            "mesh3d.material.base_color",
            "mesh3d.material.metallic",
            "mesh3d.material.perceptual_roughness",
        ] {
            assert_error(&report, Some(mesh_id), field);
        }
    }

    #[test]
    fn range_rules_are_errors() {
        let (mut doc, sprite_id) = doc_with(
            "Hero",
            vec![sprite_component(None, Some(Vec2::new(0.0, 4.0)))],
        );
        let text_id = doc.add_entity("Label", None);
        assert!(doc.add_component(text_id, text_component("Hi", 0.0)));
        let light_id = doc.add_entity("Light", None);
        assert!(doc.add_component(light_id, point_light_component(-5.0, 0.0)));
        let sun_id = doc.add_entity("Sun", None);
        assert!(doc.add_component(sun_id, directional_light_component(-1.0)));

        let report = validate_scene(&doc, None);
        assert_error(&report, Some(sprite_id), "sprite.custom_size");
        assert_error(&report, Some(text_id), "text2d.font_size");
        assert_error(&report, Some(light_id), "point_light.intensity");
        assert_error(&report, Some(light_id), "point_light.range");
        assert_error(&report, Some(sun_id), "directional_light.illuminance");

        // Zero intensity/illuminance and a one-pixel range are legal.
        let (mut doc, id) = doc_with("Light", vec![point_light_component(0.0, 1.0)]);
        assert!(doc.add_component(id, directional_light_component(0.0)));
        let report = validate_scene(&doc, None);
        assert_eq!(report.errors(), 0, "{:#?}", report.issues);
    }

    #[test]
    fn zero_scale_warns_but_negative_scale_does_not() {
        let (mut doc, id) = doc_with("Hero", vec![sprite_component(None, Some(Vec2::ONE))]);
        doc.entity_mut(id).expect("fixture entity").transform.scale = Vec3::new(1.0, 0.0, 1.0);
        let report = validate_scene(&doc, None);
        assert_warning(&report, Some(id), "transform.scale");
        assert_eq!(report.count(Severity::Warning), 1);
        assert!(report.is_ok());

        doc.entity_mut(id).expect("fixture entity").transform.scale = Vec3::new(-1.0, -1.0, -1.0);
        let report = validate_scene(&doc, None);
        assert_eq!(report.count(Severity::Warning), 0);
    }

    #[test]
    fn material_outside_unit_range_warns() {
        let (doc, id) = doc_with("Material", vec![mesh_component(primitive(), 1.5, -0.2)]);
        let report = validate_scene(&doc, None);
        assert_warning(&report, Some(id), "mesh3d.material.metallic");
        assert_warning(&report, Some(id), "mesh3d.material.perceptual_roughness");
        assert_eq!(report.count(Severity::Warning), 2);
        assert!(report.is_ok());

        let (doc, _id) = doc_with("Material", vec![mesh_component(primitive(), 1.0, 0.0)]);
        let report = validate_scene(&doc, None);
        assert_eq!(report.count(Severity::Warning), 0);
    }

    #[test]
    fn sprite_without_image_or_size_warns() {
        let (doc, id) = doc_with("Bare", vec![sprite_component(None, None)]);
        let report = validate_scene(&doc, None);
        assert_warning(&report, Some(id), "sprite");

        let (doc, _id) = doc_with("Sized", vec![sprite_component(None, Some(Vec2::ONE))]);
        let report = validate_scene(&doc, None);
        assert_eq!(report.count(Severity::Warning), 0);

        let assets = index(&["textures/hero.png"]);
        let (doc, _id) = doc_with(
            "Textured",
            vec![sprite_component(Some("textures/hero.png"), None)],
        );
        let report = validate_scene(&doc, Some(&assets));
        assert_eq!(report.count(Severity::Warning), 0);
    }

    #[test]
    fn empty_text_warns_and_font_size_must_be_positive() {
        let (doc, id) = doc_with("Label", vec![text_component("", 32.0)]);
        assert_warning(&validate_scene(&doc, None), Some(id), "text2d.text");

        let (doc, id) = doc_with("Label", vec![text_component("   ", 32.0)]);
        assert_warning(&validate_scene(&doc, None), Some(id), "text2d.text");

        let (doc, id) = doc_with("Label", vec![text_component("Hello", 0.0)]);
        let report = validate_scene(&doc, None);
        assert_error(&report, Some(id), "text2d.font_size");
        assert!(!report
            .issues
            .iter()
            .any(|issue| issue.field.as_deref() == Some("text2d.text")));
    }

    #[test]
    fn duplicate_entity_names_warn_on_every_participant() {
        let mut doc = SceneDoc::new("Duplicates");
        let a = doc.add_entity("Hero", None);
        let b = doc.add_entity("Hero", None);
        let c = doc.add_entity("Crate", None);
        let report = validate_scene(&doc, None);

        let hero_warnings: Vec<&Issue> = report
            .issues
            .iter()
            .filter(|issue| {
                issue.severity == Severity::Warning
                    && issue.field.as_deref() == Some("name")
                    && issue.message.contains("Hero")
            })
            .collect();
        assert_eq!(hero_warnings.len(), 2, "{:#?}", report.issues);
        assert!(hero_warnings
            .iter()
            .all(|issue| issue.message.contains("not unique")));
        assert!(report
            .by_entity(a)
            .iter()
            .any(|issue| issue.severity == Severity::Warning));
        assert!(report
            .by_entity(b)
            .iter()
            .any(|issue| issue.severity == Severity::Warning));
        assert!(!report
            .by_entity(c)
            .iter()
            .any(|issue| issue.field.as_deref() == Some("name")));
    }

    #[test]
    fn empty_or_whitespace_names_warn() {
        for name in ["", "   "] {
            let (doc, id) = doc_with(name, vec![sprite_component(None, Some(Vec2::ONE))]);
            let report = validate_scene(&doc, None);
            assert_warning(&report, Some(id), "name");
        }

        let (doc, _id) = doc_with("Hero", vec![sprite_component(None, Some(Vec2::ONE))]);
        assert_eq!(validate_scene(&doc, None).count(Severity::Warning), 0);
    }

    #[test]
    fn camera_rules_produce_infos_and_camera_mix_warning() {
        let mut doc = SceneDoc::new("Cameras");
        let a = doc.add_entity("A", None);
        assert!(doc.add_component(a, ComponentData::Camera2d));
        let report = validate_scene(&doc, None);
        assert_eq!(report.count(Severity::Info), 0);
        assert!(report.is_ok());

        let b = doc.add_entity("B", None);
        assert!(doc.add_component(b, ComponentData::Camera3d));
        let report = validate_scene(&doc, None);
        assert!(report.issues.iter().any(|issue| {
            issue.severity == Severity::Warning
                && issue.entity.is_none()
                && issue.message.contains("2D and 3D")
        }));
        assert!(report.issues.iter().any(|issue| {
            issue.severity == Severity::Info
                && issue.entity.is_none()
                && issue.message.contains("2 cameras")
        }));

        let (doc, _id) = doc_with("Crate", vec![sprite_component(None, Some(Vec2::ONE))]);
        let report = validate_scene(&doc, None);
        assert!(report.issues.iter().any(|issue| {
            issue.severity == Severity::Info
                && issue.entity.is_none()
                && issue.message.contains("no camera")
        }));
    }

    #[test]
    fn more_than_one_camera_info_without_mixing_types() {
        let (mut doc, a) = doc_with("A", vec![ComponentData::Camera2d]);
        let b = doc.add_entity("B", None);
        assert!(doc.add_component(b, ComponentData::Camera2d));
        let report = validate_scene(&doc, None);
        assert!(report.issues.iter().any(|issue| {
            issue.severity == Severity::Info && issue.message.contains("2 cameras")
        }));
        assert!(!report
            .issues
            .iter()
            .any(|issue| issue.message.contains("2D and 3D")));
        assert_eq!(doc.entity(a).map(|node| node.components.len()), Some(1));
    }

    #[test]
    fn mesh_without_light_is_info_and_disappears_with_a_light() {
        let (mut doc, mesh_id) = doc_with("Rock", vec![mesh_component(primitive(), 0.0, 0.5)]);
        let report = validate_scene(&doc, None);
        assert!(report.issues.iter().any(|issue| {
            issue.severity == Severity::Info && issue.message.contains("no light")
        }));
        assert!(doc.entity(mesh_id).is_some());

        let light_id = doc.add_entity("Sun", None);
        assert!(doc.add_component(light_id, directional_light_component(10_000.0)));
        let report = validate_scene(&doc, None);
        assert!(!report
            .issues
            .iter()
            .any(|issue| issue.message.contains("no light")));

        let (doc, _id) = doc_with("Hero", vec![sprite_component(None, Some(Vec2::ONE))]);
        let report = validate_scene(&doc, None);
        assert!(!report
            .issues
            .iter()
            .any(|issue| issue.message.contains("no light")));
    }

    #[test]
    fn entity_with_only_a_transform_is_info() {
        let mut doc = SceneDoc::new("Only Transform");
        let id = doc.add_entity("Empty", None);
        let report = validate_scene(&doc, None);
        assert!(report.issues.iter().any(|issue| {
            issue.severity == Severity::Info
                && issue.entity == Some(id)
                && issue.message.contains("no components")
        }));

        assert!(doc.add_component(id, ComponentData::Visibility(VisibilityMode::Visible)));
        let report = validate_scene(&doc, None);
        assert!(!report.issues.iter().any(|issue| {
            issue.severity == Severity::Info
                && issue.entity == Some(id)
                && issue.message.contains("no components")
        }));
    }

    #[test]
    fn custom_component_rules() {
        let (doc, _id) = doc_with(
            "Health",
            vec![custom_component("game::Health", &[("current", "10.0")])],
        );
        let report = validate_scene(&doc, None);
        assert!(report.is_ok(), "{:#?}", report.issues);
        assert!(!report.issues.iter().any(|issue| issue
            .field
            .as_deref()
            .is_some_and(|field| field.starts_with("custom."))));

        let (doc, id) = doc_with("Broken", vec![custom_component("game::", &[])]);
        assert_error(&validate_scene(&doc, None), Some(id), "custom.type_path");

        let (doc, id) = doc_with(
            "BadField",
            vec![custom_component("Health", &[("my health", "1.0")])],
        );
        assert_error(
            &validate_scene(&doc, None),
            Some(id),
            "custom.Health.my health",
        );

        let (doc, id) = doc_with(
            "EmptyExpr",
            vec![custom_component("Health", &[("current", "   ")])],
        );
        let report = validate_scene(&doc, None);
        assert_error(&report, Some(id), "custom.Health.current");
        assert!(report
            .issues
            .iter()
            .any(|issue| issue.message.contains("empty expression")));
    }

    #[test]
    fn structural_corruption_is_reported_instead_of_panicking() {
        // Missing parent.
        let (mut doc, id) = doc_with("Hero", vec![sprite_component(None, Some(Vec2::ONE))]);
        doc.entity_mut(id).expect("fixture entity").parent = Some(999);
        let report = validate_scene(&doc, None);
        assert!(report.issues.iter().any(|issue| {
            issue.severity == Severity::Error && issue.message.contains("parent")
        }));
        assert!(!report.is_ok());

        // Missing child.
        let (mut doc, id) = doc_with("Hero", vec![sprite_component(None, Some(Vec2::ONE))]);
        doc.entity_mut(id)
            .expect("fixture entity")
            .children
            .push(999);
        let report = validate_scene(&doc, None);
        assert!(report
            .issues
            .iter()
            .any(|issue| issue.severity == Severity::Error && issue.message.contains("child 999")));

        // Missing root.
        let (mut doc, _id) = doc_with("Hero", vec![sprite_component(None, Some(Vec2::ONE))]);
        doc.roots.push(999);
        let report = validate_scene(&doc, None);
        assert!(report
            .issues
            .iter()
            .any(|issue| issue.severity == Severity::Error && issue.message.contains("root 999")));

        // Mismatched node id.
        let (mut doc, id) = doc_with("Hero", vec![sprite_component(None, Some(Vec2::ONE))]);
        doc.entity_mut(id).expect("fixture entity").id = 42;
        let report = validate_scene(&doc, None);
        assert!(report.issues.iter().any(|issue| {
            issue.severity == Severity::Error && issue.message.contains("mismatch")
        }));
    }

    #[test]
    fn hierarchy_cycles_are_errors_and_never_loop_forever() {
        let mut doc = SceneDoc::new("Cycle");
        doc.entities.insert(1, node(1, "A", Some(2), vec![2]));
        doc.entities.insert(2, node(2, "B", Some(1), vec![1]));
        doc.next_id = 3;
        assert_eq!(
            doc.check_integrity(),
            Vec::<String>::new(),
            "fixture is a consistent two-cycle"
        );
        let report = validate_scene(&doc, None);
        assert_eq!(report.errors(), 2, "{:#?}", report.issues);
        assert!(report
            .issues
            .iter()
            .filter(|issue| issue.severity == Severity::Error)
            .all(|issue| issue.message.contains("cycle")));

        let mut doc = SceneDoc::new("Cycle3");
        doc.entities.insert(1, node(1, "A", Some(2), vec![3]));
        doc.entities.insert(2, node(2, "B", Some(3), vec![1]));
        doc.entities.insert(3, node(3, "C", Some(1), vec![2]));
        doc.next_id = 4;
        let report = validate_scene(&doc, None);
        assert_eq!(report.errors(), 3, "{:#?}", report.issues);

        // A node that is its own parent is reported explicitly.
        let mut doc = SceneDoc::new("Self");
        doc.entities.insert(1, node(1, "Loop", Some(1), vec![1]));
        doc.next_id = 2;
        let report = validate_scene(&doc, None);
        assert!(report.issues.iter().any(|issue| {
            issue.severity == Severity::Error && issue.message.contains("its own parent")
        }));
    }

    #[test]
    fn duplicate_references_and_orphans_are_structural_errors() {
        let mut doc = SceneDoc::new("Orphan");
        let _a = doc.add_entity("A", None);
        let b = doc.add_entity("B", None);
        doc.roots.retain(|root| *root != b);
        let report = validate_scene(&doc, None);
        assert!(report.issues.iter().any(|issue| {
            issue.severity == Severity::Error && issue.message.contains("not reachable")
        }));

        let mut doc = SceneDoc::new("Duplicate");
        let a = doc.add_entity("A", None);
        let b = doc.add_entity("B", Some(a));
        doc.entity_mut(a).expect("fixture entity").children.push(b);
        let report = validate_scene(&doc, None);
        assert!(report.issues.iter().any(|issue| {
            issue.severity == Severity::Error && issue.message.contains("referenced 2 times")
        }));
    }

    #[test]
    fn deep_parent_chains_are_capped_and_not_errors() {
        let mut doc = SceneDoc::new("Deep");
        let mut parent = doc.add_entity("N0", None);
        for index in 1..300 {
            parent = doc.add_entity(format!("N{index}"), Some(parent));
        }
        let report = validate_scene(&doc, None);
        assert_eq!(report.errors(), 0, "{:#?}", report.issues);
        assert!(report.count(Severity::Info) >= 300);
    }

    #[test]
    fn issues_are_deterministic_and_sorted() {
        let assets = index(&[]);
        let mut doc = SceneDoc::new("Sorting");
        let a = doc.add_entity("Hero", None);
        assert!(doc.add_component(
            a,
            sprite_component(Some("textures/missing.png"), Some(Vec2::ONE))
        ));
        doc.entity_mut(a).expect("fixture entity").transform.scale = Vec3::new(0.0, 1.0, 1.0);
        let b = doc.add_entity("Hero", None);
        assert!(doc.add_component(b, text_component("", 0.0)));
        let c = doc.add_entity("Mesh", None);
        assert!(doc.add_component(c, mesh_component(primitive(), 2.0, 0.5)));

        let report = validate_scene(&doc, Some(&assets));
        let again = validate_scene(&doc, Some(&assets));
        assert_eq!(report, again);

        fn compare(a: &Issue, b: &Issue) -> std::cmp::Ordering {
            b.severity
                .cmp(&a.severity)
                .then_with(|| a.entity.cmp(&b.entity))
                .then_with(|| a.message.cmp(&b.message))
                .then_with(|| a.field.cmp(&b.field))
        }

        let mut sorted = report.issues.clone();
        sorted.sort_by(compare);
        assert_eq!(
            report.issues, sorted,
            "issues are not sorted deterministically"
        );
        assert_eq!(report.issues[0].severity, Severity::Error);
        assert_eq!(
            report.issues.last().map(|issue| issue.severity),
            Some(Severity::Info)
        );
        // Scene-wide issues sort before entity issues of the same severity.
        let first_info = report
            .issues
            .iter()
            .find(|issue| issue.severity == Severity::Info)
            .expect("info issue");
        assert_eq!(first_info.entity, None);
    }

    #[test]
    fn report_is_ok_only_without_errors() {
        let (doc, _id) = doc_with("Hero", vec![sprite_component(None, Some(Vec2::ONE))]);
        assert!(validate_scene(&doc, None).is_ok());

        let (doc, _id) = doc_with("Hero", vec![sprite_component(None, None)]);
        let report = validate_scene(&doc, None);
        assert_eq!(report.warnings(), 1);
        assert!(report.is_ok());

        let (doc, _id) = doc_with("Hero", vec![text_component("Hi", 0.0)]);
        assert!(!validate_scene(&doc, None).is_ok());
    }

    #[test]
    fn unreadable_asset_index_suppresses_missing_file_errors() {
        let (doc, _id) = doc_with(
            "Hero",
            vec![sprite_component(Some("textures/hero.png"), Some(Vec2::ONE))],
        );
        let mut assets = index(&[]);
        assets.error = Some("permission denied".into());
        let report = validate_scene(&doc, Some(&assets));
        assert!(report.is_ok(), "{:#?}", report.issues);
        assert_eq!(report.errors(), 0);
    }
}
