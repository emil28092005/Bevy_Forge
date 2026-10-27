//! Reflection-driven inspector for the selected entity.
//!
//! M0 inspects three known components (`Name`, `Transform`, `Visibility`): they are
//! fetched with typed queries and then walked with `bevy_reflect`. Generic discovery
//! of arbitrary component types through `TypeRegistry` is explicitly **M1** work and
//! is not implemented here; this panel only shows the three M0 components the brief
//! promises.

use bevy::{
    prelude::*,
    reflect::{enums::VariantType, PartialReflect, ReflectMut, ReflectRef},
    text::FontSize,
    ui_widgets::{
        Slider, SliderDragState, SliderRange, SliderStep, SliderThumb, SliderValue, TrackClick,
        ValueChange,
    },
};

use crate::{
    history::{History, TransformEdit},
    plugin::{editor_active, Selection},
    ui::{InspectorPanel, UiTheme},
};

/// Minimum / maximum value of the translation sliders.
const SLIDER_MIN: f32 = -20.0;
const SLIDER_MAX: f32 = 20.0;
/// Step used by keyboard interaction and by the widget's step notifications.
const SLIDER_STEP: f32 = 0.1;
/// Above this delta the slider value is considered stale and is re-synced.
const SYNC_TOLERANCE: f32 = 0.001;
/// Maximum reflection nesting depth for the field summary.
const MAX_SUMMARY_DEPTH: usize = 4;

/// One flattened, displayable reflection field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReflectedField {
    /// Dotted display label, e.g. `translation.x`.
    pub label: String,
    /// Formatted value, e.g. `1.5`.
    pub value: String,
    /// Path of field names (or tuple indices) below the summarized root.
    pub path: Vec<String>,
    /// Whether this leaf is a scalar numeric value a generic editor could edit.
    pub editable: bool,
}

/// Flattens the reflected field tree below `value` into display rows.
///
/// Named structs, tuple structs, enums and scalar leaves are handled. The walk is
/// depth-limited so opaque wrappers (for example the hash wrapper inside [`Name`])
/// cannot recurse forever.
pub fn summarize_reflect(value: &dyn Reflect) -> Vec<ReflectedField> {
    // `Name` wraps a pre-hashed `Hashed<Cow<str>>`, whose reflection is opaque and
    // whose Display output is a debug dump. Present the readable name instead; the
    // value still comes from a reflected downcast, not from a hard-coded string.
    if let Some(name) = value.downcast_ref::<Name>() {
        return vec![ReflectedField {
            label: "Name".to_string(),
            value: name.as_str().to_string(),
            path: vec!["name".to_string()],
            editable: false,
        }];
    }

    let mut fields = Vec::new();
    collect_fields(value.as_partial_reflect(), &mut Vec::new(), 0, &mut fields);
    fields
}

/// Writes `value` into an `f32` field at `path`, e.g. `["translation", "x"]`.
///
/// Returns `false` (without panicking) when a path segment does not exist or when
/// the addressed field is not an `f32`.
pub fn apply_f32_path(root: &mut dyn Reflect, path: &[&str], value: f32) -> bool {
    apply_f32_in(root.as_partial_reflect_mut(), path, value)
}

/// Slider attached to one translation axis of the selected entity.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq)]
pub struct InspectorSlider {
    /// Entity whose `Transform` is edited by this slider.
    pub entity: Entity,
    /// Translation axis edited by this slider.
    pub axis: TransformAxis,
}

/// Translation axis edited by an [`InspectorSlider`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransformAxis {
    /// X axis.
    X,
    /// Y axis.
    Y,
    /// Z axis.
    Z,
}

impl TransformAxis {
    const ALL: [Self; 3] = [Self::X, Self::Y, Self::Z];

    fn index(self) -> usize {
        match self {
            Self::X => 0,
            Self::Y => 1,
            Self::Z => 2,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::X => "x",
            Self::Y => "y",
            Self::Z => "z",
        }
    }
}

/// Adds the editor inspector panel behavior.
pub struct InspectorPlugin;

impl Plugin for InspectorPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<InspectorBuildState>().add_systems(
            Update,
            // Sync the current sliders before a selection change rebuilds/despawns
            // them. The reverse order queues a SliderValue insert for an entity that
            // the rebuild has already despawned, which panics in Bevy's command queue.
            (sync_inspector_from_transform, rebuild_inspector)
                .chain()
                .run_if(editor_active),
        );
    }
}

/// Value label next to one translation slider.
#[derive(Component)]
struct InspectorValueLabel {
    axis: TransformAxis,
}

/// Tracks what the panel currently displays so it only rebuilds on selection change.
#[derive(Resource, Default)]
struct InspectorBuildState {
    initialized: bool,
    selection: Option<Entity>,
}

/// Owned description of the selected entity, built once per selection change.
struct InspectorView {
    name: String,
    translation: [f32; 3],
    rotation: String,
    scale: String,
    visibility: String,
    has_transform: bool,
    has_visibility: bool,
}

/// Rebuilds the inspector body when the selection changes.
fn rebuild_inspector(
    mut commands: Commands,
    panels: Query<(Entity, Option<&Children>), With<InspectorPanel>>,
    selection: Res<Selection>,
    names: Query<&Name>,
    transforms: Query<&Transform>,
    visibilities: Query<&Visibility>,
    theme: Res<UiTheme>,
    mut built: ResMut<InspectorBuildState>,
) {
    if built.initialized && built.selection == selection.0 {
        return;
    }
    let Some((panel_entity, children)) = panels.iter().next() else {
        return;
    };

    built.initialized = true;
    built.selection = selection.0;

    if let Some(children) = children {
        for child in children.iter() {
            commands.entity(child).despawn();
        }
    }

    let selected = selection.0;
    let view = selected.map(|entity| build_view(entity, &names, &transforms, &visibilities));

    if let Some(entity) = selected {
        let name = view
            .as_ref()
            .map(|view| view.name.as_str())
            .unwrap_or("<unknown>");
        info!("inspector: selected {entity} ({name})");
    }

    commands.entity(panel_entity).with_children(|panel| {
        panel.spawn(label("Inspector", 14.0, theme.text));

        let Some(view) = &view else {
            panel.spawn(label(
                "Select an entity in the hierarchy",
                11.0,
                theme.text_muted,
            ));
            return;
        };

        spawn_read_only_row(panel, "Name", &view.name, &theme);
        panel.spawn(label("Transform", 11.0, theme.accent));

        if view.has_transform {
            if let Some(entity) = selected {
                for axis in TransformAxis::ALL {
                    spawn_slider_row(panel, entity, axis, view.translation[axis.index()], &theme);
                }
            }
            spawn_read_only_row(panel, "Rotation", &view.rotation, &theme);
            spawn_read_only_row(panel, "Scale", &view.scale, &theme);
        } else {
            panel.spawn(label("No Transform component", 11.0, theme.text_muted));
        }

        if view.has_visibility {
            spawn_read_only_row(panel, "Visibility", &view.visibility, &theme);
        } else {
            panel.spawn(label("No Visibility component", 11.0, theme.text_muted));
        }
    });
}

/// Pending pre-edit `Transform` for one inspector slider.
///
/// The first event of a drag has `is_final == false`; the last one has
/// `is_final == true`. A click/snap may deliver a single `is_final == true`
/// event, in which case the current transform is captured before applying it.
///
/// Bevy UI's `TrackClick::Snap` currently reports a plain track click only as a
/// non-final event, so [`on_slider_pointer_release`] finalizes that case when
/// the pointer is released without a drag. A real drag ends with a final
/// `ValueChange` from the widget's `PointerDragEnd` handler instead.
///
/// The pending state is a component on the slider entity, so selection changes
/// that rebuild the panel also discard any half-finished interaction.
#[derive(Component, Default)]
struct InspectorPendingEdit {
    before: Option<Transform>,
}

impl InspectorPendingEdit {
    /// Returns the transform to record as `before`, remembering it for the rest
    /// of the interaction.
    fn capture_before(&mut self, current: Transform) -> Transform {
        *self.before.get_or_insert(current)
    }

    /// Finishes the interaction after the value was applied: returns one edit
    /// only on the final event and only when the transform actually changed.
    fn finish(
        &mut self,
        entity: Entity,
        before: Transform,
        after: Transform,
        is_final: bool,
    ) -> Option<TransformEdit> {
        if !is_final {
            return None;
        }
        self.before = None;
        (before != after).then_some(TransformEdit {
            entity,
            before,
            after,
        })
    }

    /// Finalizes a click that the widget reported without a final event.
    ///
    /// Returns one edit when a pending interaction exists and the target
    /// transform changed since it started.
    fn finish_click(&mut self, entity: Entity, current: Transform) -> Option<TransformEdit> {
        let before = self.before.take()?;
        (before != current).then_some(TransformEdit {
            entity,
            before,
            after: current,
        })
    }
}

/// Applies a slider edit to the selected entity's `Transform` through reflection
/// and records the completed interaction in the transform [`History`].
fn on_slider_value_change(
    change: On<ValueChange<f32>>,
    mut sliders: Query<(&InspectorSlider, &mut InspectorPendingEdit)>,
    mut transforms: Query<&mut Transform>,
    mut history: ResMut<History>,
    mut commands: Commands,
) {
    let Ok((slider, mut pending)) = sliders.get_mut(change.source) else {
        return;
    };
    let Ok(mut transform) = transforms.get_mut(slider.entity) else {
        return;
    };

    // Capture before applying the value: for a drag this happens on the first
    // non-final event, for a click/snap on the single final event.
    let before = pending.capture_before(*transform);
    let path = ["translation", slider.axis.name()];
    if apply_f32_path(transform.as_reflect_mut(), &path, change.value) {
        // Keep the widget's own state in step with the edit; the gizmo-facing
        // sync system below handles external Transform changes.
        commands
            .entity(change.source)
            .insert(SliderValue(change.value));
    }
    let after = *transform;

    if let Some(edit) = pending.finish(slider.entity, before, after, change.is_final) {
        history.push(edit);
    }
}

/// Finalizes a click that produced no final `ValueChange` event.
///
/// While a slider drag is running the widget emits its own final event from the
/// drag-end handler, so this observer must not record a second edit; it only
/// handles releases where no drag is in progress.
fn on_slider_pointer_release(
    release: On<PointerRelease>,
    mut sliders: Query<(
        &InspectorSlider,
        &mut InspectorPendingEdit,
        Option<&SliderDragState>,
    )>,
    transforms: Query<&Transform>,
    mut history: ResMut<History>,
) {
    if release.button != PointerButton::Primary {
        return;
    }
    let Ok((slider, mut pending, drag)) = sliders.get_mut(release.entity) else {
        return;
    };
    if drag.is_some_and(|drag| drag.dragging) {
        return;
    }
    let Ok(transform) = transforms.get(slider.entity) else {
        return;
    };
    if let Some(edit) = pending.finish_click(slider.entity, *transform) {
        history.push(edit);
    }
}

/// Copies the selected entity's `Transform.translation` into slider state and labels.
///
/// This runs every frame while the editor is active. The small tolerance prevents a
/// slider drag (which already applied the value to the `Transform`) from being
/// overwritten by a slightly stale widget value.
fn sync_inspector_from_transform(
    mut commands: Commands,
    selection: Res<Selection>,
    transforms: Query<&Transform>,
    sliders: Query<(Entity, &InspectorSlider, &SliderValue, &SliderRange)>,
    children: Query<&Children>,
    mut thumbs: Query<&mut Node, With<SliderThumb>>,
    mut labels: Query<(&InspectorValueLabel, &mut Text)>,
) {
    let Some(entity) = selection.0 else {
        return;
    };
    let Ok(transform) = transforms.get(entity) else {
        return;
    };
    let translation = transform.translation;
    let values = [translation.x, translation.y, translation.z];

    for (slider_entity, slider, current, range) in &sliders {
        let target = range.clamp(values[slider.axis.index()]);
        if (current.0 - target).abs() > SYNC_TOLERANCE {
            commands.entity(slider_entity).insert(SliderValue(target));
        }

        let thumb_percent = percent(range.thumb_position(target) * 100.0);
        for descendant in children.iter_descendants(slider_entity) {
            if let Ok(mut thumb) = thumbs.get_mut(descendant) {
                if thumb.left != thumb_percent {
                    thumb.left = thumb_percent;
                }
                break;
            }
        }
    }

    for (label, mut text) in &mut labels {
        let formatted = format!("{:.1}", values[label.axis.index()]);
        if text.0 != formatted {
            text.0 = formatted;
        }
    }
}

/// Builds the owned display model for one entity with reflection traversal.
fn build_view(
    entity: Entity,
    names: &Query<&Name>,
    transforms: &Query<&Transform>,
    visibilities: &Query<&Visibility>,
) -> InspectorView {
    let mut view = InspectorView {
        name: format!("Entity#{}", entity.index()),
        translation: [0.0; 3],
        rotation: "-".to_string(),
        scale: "-".to_string(),
        visibility: "-".to_string(),
        has_transform: false,
        has_visibility: false,
    };

    if let Ok(name) = names.get(entity) {
        let fields = summarize_reflect(name);
        view.name = fields
            .first()
            .map(|field| field.value.clone())
            .unwrap_or_else(|| name.as_str().to_string());
    }

    if let Ok(transform) = transforms.get(entity) {
        let fields = summarize_reflect(transform);
        for axis in TransformAxis::ALL {
            view.translation[axis.index()] = field_f32(&fields, &["translation", axis.name()])
                .unwrap_or_else(|| translation_component(transform.translation, axis));
        }
        view.rotation = joined_component_values(&fields, "rotation");
        view.scale = joined_component_values(&fields, "scale");
        view.has_transform = true;
    }

    if let Ok(visibility) = visibilities.get(entity) {
        let fields = summarize_reflect(visibility);
        view.visibility = fields
            .first()
            .map(|field| field.value.clone())
            .unwrap_or_else(|| format!("{visibility:?}"));
        view.has_visibility = true;
    }

    view
}

fn translation_component(translation: Vec3, axis: TransformAxis) -> f32 {
    match axis {
        TransformAxis::X => translation.x,
        TransformAxis::Y => translation.y,
        TransformAxis::Z => translation.z,
    }
}

/// Spawns one `X`/`Y`/`Z` slider row with its value label.
fn spawn_slider_row(
    parent: &mut ChildSpawnerCommands,
    entity: Entity,
    axis: TransformAxis,
    value: f32,
    theme: &UiTheme,
) {
    parent
        .spawn(Node {
            width: percent(100),
            height: px(24),
            flex_direction: FlexDirection::Row,
            align_items: AlignItems::Center,
            column_gap: px(6),
            ..default()
        })
        .with_children(|row| {
            row.spawn(label(axis.name(), 12.0, theme.text_muted));

            row.spawn((
                Node {
                    flex_grow: 1.0,
                    height: px(12),
                    display: Display::Flex,
                    flex_direction: FlexDirection::Column,
                    justify_content: JustifyContent::Center,
                    align_items: AlignItems::Stretch,
                    ..default()
                },
                Slider {
                    track_click: TrackClick::Snap,
                    ..default()
                },
                SliderValue(value),
                SliderRange::new(SLIDER_MIN, SLIDER_MAX),
                SliderStep(SLIDER_STEP),
                InspectorSlider { entity, axis },
                InspectorPendingEdit::default(),
            ))
            .observe(on_slider_value_change)
            .observe(on_slider_pointer_release)
            .with_children(|slider| {
                // Background rail.
                slider.spawn((
                    Node {
                        height: px(6),
                        border_radius: BorderRadius::all(px(3)),
                        ..default()
                    },
                    BackgroundColor(theme.panel_bg_alt),
                ));

                // Invisible track, inset by the thumb width so percent placement works.
                slider
                    .spawn(Node {
                        display: Display::Flex,
                        position_type: PositionType::Absolute,
                        left: px(0),
                        right: px(12),
                        top: px(0),
                        bottom: px(0),
                        ..default()
                    })
                    .with_children(|track| {
                        track.spawn((
                            SliderThumb,
                            Node {
                                display: Display::Flex,
                                width: px(12),
                                height: px(12),
                                position_type: PositionType::Absolute,
                                left: percent(slider_thumb_percent(value, SLIDER_MIN, SLIDER_MAX)),
                                border_radius: BorderRadius::MAX,
                                ..default()
                            },
                            BackgroundColor(theme.accent),
                        ));
                    });
            });

            row.spawn((
                InspectorValueLabel { axis },
                Text::new(format!("{value:.1}")),
                TextFont {
                    font: FontSource::default(),
                    font_size: FontSize::Px(11.0),
                    ..default()
                },
                TextColor(theme.text_muted),
                Node {
                    width: px(44),
                    ..default()
                },
            ));
        });
}

/// Spawns a label/value row for read-only data.
fn spawn_read_only_row(
    parent: &mut ChildSpawnerCommands,
    name: &str,
    value: &str,
    theme: &UiTheme,
) {
    parent
        .spawn(Node {
            width: percent(100),
            min_height: px(18),
            flex_direction: FlexDirection::Row,
            justify_content: JustifyContent::SpaceBetween,
            align_items: AlignItems::Center,
            column_gap: px(8),
            ..default()
        })
        .with_children(|row| {
            row.spawn(label(name, 12.0, theme.text_muted));
            row.spawn(label(value, 12.0, theme.text));
        });
}

/// Builds a UI label bundle with the split `Text` / `TextFont` / `TextColor` API.
fn label(value: impl Into<String>, size: f32, color: Color) -> impl Bundle {
    (
        Text::new(value.into()),
        TextFont {
            font: FontSource::default(),
            font_size: FontSize::Px(size),
            ..default()
        },
        TextColor(color),
    )
}

fn slider_thumb_percent(value: f32, min: f32, max: f32) -> f32 {
    if max <= min {
        return 0.0;
    }
    ((value - min) / (max - min) * 100.0).clamp(0.0, 100.0)
}

// ---------------------------------------------------------------------------
// Reflection helpers
// ---------------------------------------------------------------------------

fn collect_fields(
    value: &dyn PartialReflect,
    path: &mut Vec<String>,
    depth: usize,
    out: &mut Vec<ReflectedField>,
) {
    if depth > MAX_SUMMARY_DEPTH {
        push_leaf(value, path, out);
        return;
    }

    match value.reflect_ref() {
        ReflectRef::Struct(struct_value) => {
            let field_count = struct_value.field_len();
            if field_count == 0 {
                push_leaf(value, path, out);
                return;
            }
            for index in 0..field_count {
                let Some(field) = struct_value.field_at(index) else {
                    continue;
                };
                let field_name = struct_value.name_at(index).unwrap_or("?");
                path.push(field_name.to_string());
                collect_fields(field, path, depth + 1, out);
                path.pop();
            }
        }
        ReflectRef::TupleStruct(tuple_struct) => {
            let field_count = tuple_struct.field_len();
            if field_count == 0 {
                push_leaf(value, path, out);
                return;
            }
            for index in 0..field_count {
                let Some(field) = tuple_struct.field(index) else {
                    continue;
                };
                path.push(index.to_string());
                collect_fields(field, path, depth + 1, out);
                path.pop();
            }
        }
        ReflectRef::Enum(enum_value) => match enum_value.variant_type() {
            VariantType::Unit => {
                let label = if path.is_empty() {
                    short_type_label(value)
                } else {
                    path.join(".")
                };
                out.push(ReflectedField {
                    label,
                    value: enum_value.variant_name().to_string(),
                    path: path.clone(),
                    editable: false,
                });
            }
            VariantType::Tuple | VariantType::Struct => {
                for index in 0..enum_value.field_len() {
                    let Some(field) = enum_value.field_at(index) else {
                        continue;
                    };
                    let field_name = enum_value
                        .name_at(index)
                        .map(str::to_string)
                        .unwrap_or_else(|| index.to_string());
                    path.push(field_name);
                    collect_fields(field, path, depth + 1, out);
                    path.pop();
                }
            }
        },
        _ => push_leaf(value, path, out),
    }
}

fn push_leaf(value: &dyn PartialReflect, path: &[String], out: &mut Vec<ReflectedField>) {
    let label = if path.is_empty() {
        short_type_label(value)
    } else {
        path.join(".")
    };
    out.push(ReflectedField {
        label,
        value: display_value(value),
        path: path.to_vec(),
        editable: is_numeric(value),
    });
}

fn apply_f32_in(value: &mut dyn PartialReflect, path: &[&str], new_value: f32) -> bool {
    let Some((head, tail)) = path.split_first() else {
        return false;
    };
    let Some(field) = reflected_field_mut(value, head) else {
        return false;
    };
    if tail.is_empty() {
        match field.try_downcast_mut::<f32>() {
            Some(slot) => {
                *slot = new_value;
                true
            }
            None => false,
        }
    } else {
        apply_f32_in(field, tail, new_value)
    }
}

fn reflected_field_mut<'a>(
    value: &'a mut dyn PartialReflect,
    name: &str,
) -> Option<&'a mut dyn PartialReflect> {
    match value.reflect_mut() {
        ReflectMut::Struct(struct_value) => struct_value.field_mut(name),
        ReflectMut::TupleStruct(tuple_struct) => name
            .parse::<usize>()
            .ok()
            .and_then(|index| tuple_struct.field_mut(index)),
        ReflectMut::Enum(enum_value) => enum_value.field_mut(name),
        _ => None,
    }
}

fn field_f32(fields: &[ReflectedField], path: &[&str]) -> Option<f32> {
    field_by_path(fields, path).and_then(|field| field.value.parse::<f32>().ok())
}

fn field_by_path<'a>(fields: &'a [ReflectedField], path: &[&str]) -> Option<&'a ReflectedField> {
    fields.iter().find(|field| {
        field
            .path
            .iter()
            .map(String::as_str)
            .eq(path.iter().copied())
    })
}

fn joined_component_values(fields: &[ReflectedField], group: &str) -> String {
    let values: Vec<&str> = fields
        .iter()
        .filter(|field| field.path.first().map(String::as_str) == Some(group))
        .map(|field| field.value.as_str())
        .collect();
    if values.is_empty() {
        "-".to_string()
    } else {
        values.join(", ")
    }
}

fn short_type_label(value: &dyn PartialReflect) -> String {
    value
        .reflect_type_path()
        .rsplit("::")
        .next()
        .unwrap_or("value")
        .to_string()
}

fn is_numeric(value: &dyn PartialReflect) -> bool {
    value.try_downcast_ref::<f32>().is_some() || value.try_downcast_ref::<f64>().is_some()
}

fn display_value(value: &dyn PartialReflect) -> String {
    if let Some(value) = value.try_downcast_ref::<f32>() {
        return format_f32(*value);
    }
    if let Some(value) = value.try_downcast_ref::<f64>() {
        return format_f64(*value);
    }
    if let Some(value) = value.try_downcast_ref::<bool>() {
        return value.to_string();
    }
    if let Some(value) = value.try_downcast_ref::<String>() {
        return value.clone();
    }
    value.to_string()
}

fn format_f32(value: f32) -> String {
    format_number(value as f64)
}

fn format_f64(value: f64) -> String {
    format_number(value)
}

fn format_number(value: f64) -> String {
    let rounded = (value * 1000.0).round() / 1000.0;
    if rounded == 0.0 {
        "0.0".to_string()
    } else if rounded.fract() == 0.0 {
        format!("{rounded:.1}")
    } else {
        format!("{rounded}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Reflect)]
    struct Pair(f32, bool);

    #[derive(Reflect)]
    struct Point {
        x: f32,
        y: f32,
    }

    fn field<'a>(fields: &'a [ReflectedField], path: &[&str]) -> &'a ReflectedField {
        field_by_path(fields, path)
            .unwrap_or_else(|| panic!("missing field {path:?} in {fields:?}"))
    }

    #[test]
    fn transform_summary_contains_translation_axes() {
        let transform = Transform::from_xyz(1.5, -2.0, 3.25);
        let fields = summarize_reflect(&transform);

        assert_eq!(field(&fields, &["translation", "x"]).label, "translation.x");
        assert_eq!(field(&fields, &["translation", "x"]).value, "1.5");
        assert_eq!(field(&fields, &["translation", "y"]).value, "-2.0");
        assert_eq!(field(&fields, &["translation", "z"]).value, "3.25");
        assert!(field(&fields, &["translation", "x"]).editable);
        assert!(field_by_path(&fields, &["rotation", "w"]).is_some());
        assert!(field_by_path(&fields, &["scale", "y"]).is_some());
    }

    #[test]
    fn name_summary_contains_the_name() {
        let fields = summarize_reflect(&Name::new("Cube"));
        assert_eq!(fields.len(), 1);
        assert_eq!(fields[0].value, "Cube");
        assert!(!fields[0].editable);
    }

    #[test]
    fn visibility_summary_is_non_empty_and_contains_variant() {
        let fields = summarize_reflect(&Visibility::Visible);
        assert!(!fields.is_empty());
        assert!(fields.iter().any(|field| field.value.contains("Visible")));
    }

    #[test]
    fn tuple_struct_summary_uses_index_paths() {
        let fields = summarize_reflect(&Pair(1.25, true));
        assert_eq!(field(&fields, &["0"]).value, "1.25");
        assert_eq!(field(&fields, &["1"]).value, "true");
    }

    #[test]
    fn named_struct_summary_flattens_fields() {
        let fields = summarize_reflect(&Point { x: 2.0, y: -0.5 });
        assert_eq!(field(&fields, &["x"]).value, "2.0");
        assert_eq!(field(&fields, &["y"]).value, "-0.5");
    }

    #[test]
    fn apply_f32_path_changes_translation_x() {
        let mut transform = Transform::from_xyz(0.0, 0.0, 0.0);
        assert!(apply_f32_path(&mut transform, &["translation", "x"], 2.5));
        assert_eq!(transform.translation, Vec3::new(2.5, 0.0, 0.0));
    }

    #[test]
    fn apply_f32_path_rejects_wrong_path_without_panicking() {
        let mut transform = Transform::default();
        assert!(!apply_f32_path(&mut transform, &[], 1.0));
        assert!(!apply_f32_path(&mut transform, &["translation"], 1.0));
        assert!(!apply_f32_path(&mut transform, &["translation", "w"], 1.0));
        assert!(!apply_f32_path(
            &mut transform,
            &["translation", "x", "extra"],
            1.0
        ));
        assert!(!apply_f32_path(&mut transform, &["nonexistent"], 1.0));
        assert_eq!(transform, Transform::default());
    }

    #[test]
    fn slider_tracker_records_one_edit_for_a_whole_drag() {
        let entity = Entity::PLACEHOLDER;
        let mut tracker = InspectorPendingEdit::default();
        let start = Transform::from_xyz(0.0, 0.0, 0.0);
        let middle = Transform::from_xyz(1.0, 0.0, 0.0);
        let end = Transform::from_xyz(2.0, 0.0, 0.0);

        // First non-final event captures the pre-drag transform.
        let before = tracker.capture_before(start);
        assert!(tracker.finish(entity, before, middle, false).is_none());

        // Later non-final events reuse the original `before`.
        let before = tracker.capture_before(middle);
        assert_eq!(before, start);
        assert!(tracker.finish(entity, before, end, false).is_none());

        // The final event records exactly one edit and resets the tracker.
        let before = tracker.capture_before(end);
        assert_eq!(before, start);
        let recorded = tracker
            .finish(entity, before, end, true)
            .expect("a changed drag should record one edit");
        assert_eq!(recorded.entity, entity);
        assert_eq!(recorded.before, start);
        assert_eq!(recorded.after, end);
        assert!(tracker.before.is_none());
    }

    #[test]
    fn slider_tracker_records_a_single_final_click_edit() {
        let entity = Entity::PLACEHOLDER;
        let mut tracker = InspectorPendingEdit::default();
        let before = Transform::from_xyz(0.0, 0.0, 0.0);
        let after = Transform::from_xyz(3.5, 0.0, 0.0);

        let captured = tracker.capture_before(before);
        let recorded = tracker
            .finish(entity, captured, after, true)
            .expect("a snap/click with is_final=true should record one edit");

        assert_eq!(recorded.before, before);
        assert_eq!(recorded.after, after);
        assert!(tracker.before.is_none());
    }

    #[test]
    fn slider_tracker_does_not_record_no_op_edits() {
        let entity = Entity::PLACEHOLDER;
        let mut tracker = InspectorPendingEdit::default();
        let unchanged = Transform::from_xyz(1.0, 2.0, 3.0);

        let captured = tracker.capture_before(unchanged);
        assert!(tracker.finish(entity, captured, unchanged, true).is_none());
        assert!(tracker.before.is_none());
    }

    #[test]
    fn slider_tracker_pushes_only_one_entry_into_history() {
        let entity = Entity::PLACEHOLDER;
        let mut tracker = InspectorPendingEdit::default();
        let mut history = History::default();
        let start = Transform::from_xyz(0.0, 0.0, 0.0);
        let middle = Transform::from_xyz(1.0, 0.0, 0.0);
        let end = Transform::from_xyz(2.0, 0.0, 0.0);

        for (current, after, is_final) in [
            (start, middle, false),
            (middle, end, false),
            (end, end, true),
        ] {
            let before = tracker.capture_before(current);
            if let Some(edit) = tracker.finish(entity, before, after, is_final) {
                history.push(edit);
            }
        }

        assert_eq!(history.undo().expect("one recorded edit").after, end);
        assert!(history.undo().is_none());
    }

    #[test]
    fn pending_click_is_finalized_on_pointer_release() {
        let entity = Entity::PLACEHOLDER;
        let mut pending = InspectorPendingEdit::default();
        let before = Transform::from_xyz(0.0, 0.0, 0.0);
        let after = Transform::from_xyz(1.25, 0.0, 0.0);

        // A `TrackClick::Snap` click arrives as a non-final event and updates
        // the transform; no final event follows, so the release finalizes it.
        let captured = pending.capture_before(before);
        assert!(pending.finish(entity, captured, after, false).is_none());

        let recorded = pending
            .finish_click(entity, after)
            .expect("click release should record the pending edit");
        assert_eq!(recorded.before, before);
        assert_eq!(recorded.after, after);
        assert!(pending.finish_click(entity, after).is_none());

        // A no-op click records nothing.
        let captured = pending.capture_before(after);
        assert!(pending.finish(entity, captured, after, false).is_none());
        assert!(pending.finish_click(entity, after).is_none());
    }

    #[test]
    fn click_release_without_a_pending_edit_is_a_no_op() {
        let entity = Entity::PLACEHOLDER;
        let mut pending = InspectorPendingEdit::default();

        assert!(pending
            .finish_click(entity, Transform::from_xyz(1.0, 0.0, 0.0))
            .is_none());
    }
}
