//! Right-hand inspector: entity name, transform, component cards, component
//! palette, custom components and per-entity validation issues.
//!
//! ## How edits are applied
//!
//! Every frame the panel takes a lightweight immutable snapshot of the selected
//! [`EntityNode`] and renders widgets from locally cloned values. Any change is
//! written back immediately through [`bevy_forge_core::Session::edit`] with a
//! descriptive undo label, so no borrow of the session is ever held across an
//! egui widget and every inspector edit is undoable.
//!
//! Locked entities stay fully editable here: [`EntityNode::locked`] is an
//! editor-only guard for viewport gizmos, not a property lock.

use std::ops::RangeInclusive;

use bevy_forge_core::components::{is_rust_ident, is_rust_path};
use bevy_forge_core::{
    validate_scene, AssetKind, Color, ComponentData, ComponentKind, CustomComponent, CustomField,
    DirectionalLightData, EntityId, EntityNode, Issue, MaterialData, Mesh3dData, MeshSource,
    PointLightData, PrimitiveShape, SceneStats, Severity, SpriteData, Text2dData, Transform,
    ValidationReport, Vec2, Vec3, VisibilityMode,
};

use crate::action::Action;
use crate::state::EditorContext;
use crate::{theme, widgets};

/// Panel-local state. `app.rs` constructs this with `Default`.
#[derive(Default)]
pub struct InspectorPanelState {
    pub add_component_open: bool,
    pub custom_dialog_open: bool,
    pub custom_type_path: String,
    pub custom_fields: Vec<CustomField>,
    pub component_filter: String,
    /// Entity whose name is currently held in `name_buffer`.
    name_entity: Option<EntityId>,
    name_buffer: String,
    /// Last document name we synchronised `name_buffer` from.
    name_last_doc: String,
    scene_name_buffer: String,
    scene_name_last_doc: String,
    /// Entity the open "New custom component" form belongs to.
    custom_dialog_entity: Option<EntityId>,
}

/// Snapshot of everything the entity view needs for one frame.
struct InspectorEntity<'a> {
    node: &'a EntityNode,
    parent_name: Option<&'a str>,
    report: &'a ValidationReport,
    selection_len: usize,
    image_assets: &'a [String],
    mesh_assets: &'a [String],
}

// ---------------------------------------------------------------------------
// Panel entry point
// ---------------------------------------------------------------------------

pub fn show(
    ctx: &egui::Context,
    cx: &mut EditorContext<'_>,
    state: &mut InspectorPanelState,
) -> Vec<Action> {
    let mut actions = Vec::new();

    // Snapshot the small amount of document data the panel displays. Cloning one
    // node per frame keeps the render code borrow-free and panic-free even when an
    // undo (or another panel) removes the entity mid-frame.
    let scene_name = cx.session.doc().name.clone();
    let stats = cx.session.doc().stats();
    let report = validate_scene(cx.session.doc(), Some(cx.assets));
    let selection_len = cx.ui.selection.len();
    let node = cx
        .ui
        .selection
        .primary_or_single()
        .and_then(|id| cx.session.doc().entity(id).cloned());
    let parent_name = node
        .as_ref()
        .and_then(|node| node.parent)
        .and_then(|parent| {
            cx.session
                .doc()
                .entity(parent)
                .map(|parent| parent.name.clone())
        });

    sync_scene_name(state, &scene_name);
    sync_entity_name(state, node.as_ref());
    if state.custom_dialog_open && state.custom_dialog_entity != node.as_ref().map(|node| node.id) {
        close_custom_dialog(state);
    }

    let image_assets = cx.assets_of_kind(AssetKind::Image);
    let mesh_assets = cx.assets_of_kind(AssetKind::Mesh);

    egui::SidePanel::right("inspector_panel")
        .resizable(true)
        .default_width(328.0)
        .width_range(260.0..=560.0)
        .show(ctx, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink([false; 2])
                .show(ui, |ui| {
                    ui.add_space(6.0);
                    ui.horizontal(|ui| {
                        ui.heading("Inspector");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let selection = match selection_len {
                                0 => "No selection".to_string(),
                                1 => "1 entity".to_string(),
                                count => format!("{count} entities"),
                            };
                            ui.label(theme::hint(selection));
                        });
                    });
                    ui.add_space(2.0);
                    ui.separator();

                    match &node {
                        Some(node) => {
                            let entity = InspectorEntity {
                                node,
                                parent_name: parent_name.as_deref(),
                                report: &report,
                                selection_len,
                                image_assets: &image_assets,
                                mesh_assets: &mesh_assets,
                            };
                            entity_inspector(ui, cx, state, &entity, &mut actions);
                        }
                        None => {
                            if selection_len > 0 {
                                ui.label(
                                    egui::RichText::new(
                                        "The selected entities no longer exist in this scene.",
                                    )
                                    .color(theme::WARNING)
                                    .size(12.0),
                                );
                            }
                            scene_inspector(ui, cx, state, &scene_name, &stats, &report);
                        }
                    }
                    ui.add_space(14.0);
                });
        });

    actions
}

// ---------------------------------------------------------------------------
// No selection: scene card + validation summary
// ---------------------------------------------------------------------------

fn scene_inspector(
    ui: &mut egui::Ui,
    cx: &mut EditorContext<'_>,
    state: &mut InspectorPanelState,
    scene_name: &str,
    stats: &SceneStats,
    report: &ValidationReport,
) {
    scene_card(ui, cx, state, scene_name, stats);
    ui.add_space(6.0);
    validation_card(ui, report);
    widgets::empty_state(
        ui,
        "No entity selected",
        "Select an entity in the Hierarchy to edit its transform, components and custom data.",
    );
}

fn scene_card(
    ui: &mut egui::Ui,
    cx: &mut EditorContext<'_>,
    state: &mut InspectorPanelState,
    scene_name: &str,
    stats: &SceneStats,
) {
    theme::card_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Scene").strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(theme::hint(format!("{} entities", stats.entities)));
            });
        });
        ui.add_space(2.0);
        ui.horizontal(|ui| {
            widgets::field_label(ui, "Name");
            let response = ui.add(
                egui::TextEdit::singleline(&mut state.scene_name_buffer)
                    .desired_width(f32::INFINITY)
                    .hint_text("Scene name"),
            );
            let enter = ui.input(|input| input.key_pressed(egui::Key::Enter));
            if response.lost_focus() || (response.has_focus() && enter) {
                commit_scene_name(cx, state, scene_name);
            }
        });
        ui.label(theme::hint(
            "Press Enter or click elsewhere to rename the scene.",
        ));
        ui.add_space(4.0);
        egui::Grid::new("inspector_scene_stats")
            .num_columns(2)
            .spacing(egui::vec2(14.0, 3.0))
            .show(ui, |ui| {
                stat_row(ui, "Entities", stats.entities);
                stat_row(ui, "Roots", stats.roots);
                stat_row(ui, "Sprites", stats.sprites);
                stat_row(ui, "Meshes", stats.meshes);
                stat_row(ui, "Lights", stats.lights);
                stat_row(ui, "Cameras", stats.cameras);
                stat_row(ui, "Custom components", stats.custom_components);
            });
    });
}

fn stat_row(ui: &mut egui::Ui, label: &str, value: usize) {
    ui.label(theme::hint(label));
    ui.label(egui::RichText::new(value.to_string()).strong());
    ui.end_row();
}

fn validation_card(ui: &mut egui::Ui, report: &ValidationReport) {
    theme::card_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Validation").strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(theme::hint(format!("{} issue(s)", report.issues.len())));
            });
        });
        let color = if report.errors() > 0 {
            theme::ERROR
        } else if report.warnings() > 0 {
            theme::WARNING
        } else {
            theme::SUCCESS
        };
        ui.label(
            egui::RichText::new(validation_summary(report))
                .color(color)
                .size(12.0),
        );
        if report.issues.is_empty() {
            ui.label(theme::hint("Scene is ready to export."));
        }
    });
}

// ---------------------------------------------------------------------------
// Single selection
// ---------------------------------------------------------------------------

fn entity_inspector(
    ui: &mut egui::Ui,
    cx: &mut EditorContext<'_>,
    state: &mut InspectorPanelState,
    entity: &InspectorEntity<'_>,
    actions: &mut Vec<Action>,
) {
    entity_header_card(ui, cx, state, entity, actions);

    let issues = entity.report.by_entity(entity.node.id);
    if !issues.is_empty() {
        ui.add_space(6.0);
        entity_problems_card(ui, &issues);
    }

    ui.add_space(4.0);
    transform_card(ui, cx, entity.node);

    components_section(ui, cx, state, entity);

    ui.add_space(8.0);
    ui.label(theme::hint(
        "Every inspector change is undoable with Ctrl+Z. Locked entities remain editable here.",
    ));
}

fn entity_header_card(
    ui: &mut egui::Ui,
    cx: &mut EditorContext<'_>,
    state: &mut InspectorPanelState,
    entity: &InspectorEntity<'_>,
    actions: &mut Vec<Action>,
) {
    let node = entity.node;
    theme::card_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new(entity_summary(node)).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(egui::Button::new("Focus").small())
                    .on_hover_text("Frame this entity in the active viewport")
                    .clicked()
                {
                    actions.push(Action::FocusSelection);
                }
            });
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(theme::hint(format!("#{}", node.id)));
            if let Some(parent) = entity.parent_name {
                ui.label(theme::hint(format!("child of {parent}")));
            }
            if node.locked {
                ui.label(
                    egui::RichText::new("locked")
                        .color(theme::WARNING)
                        .size(11.0),
                );
            }
            if node.is_hidden() {
                ui.label(egui::RichText::new("hidden").color(theme::MUTED).size(11.0));
            }
        });
        if entity.selection_len > 1 {
            ui.label(
                egui::RichText::new(format!(
                    "{} entities selected — editing the primary entity only",
                    entity.selection_len
                ))
                .color(theme::WARNING)
                .size(11.5),
            );
        }
        ui.add_space(4.0);

        ui.horizontal(|ui| {
            widgets::field_label(ui, "Name");
            let response = ui.add(
                egui::TextEdit::singleline(&mut state.name_buffer)
                    .desired_width(f32::INFINITY)
                    .hint_text("Entity name"),
            );
            let enter = ui.input(|input| input.key_pressed(egui::Key::Enter));
            if response.lost_focus() || (response.has_focus() && enter) {
                commit_entity_name(cx, state, node.id, &node.name);
            }
        });

        ui.horizontal(|ui| {
            let mut locked = node.locked;
            let lock_response = ui.checkbox(&mut locked, "Locked");
            if lock_response.changed() {
                let label = if locked {
                    "Lock entity"
                } else {
                    "Unlock entity"
                };
                cx.session.edit(label, |doc| {
                    if let Some(entity) = doc.entity_mut(node.id) {
                        entity.locked = locked;
                    }
                });
                cx.ui.status = if locked {
                    "Entity locked".into()
                } else {
                    "Entity unlocked".into()
                };
            }
            lock_response.on_hover_text(
                "Locked entities cannot be moved by viewport gizmos; the inspector remains editable.",
            );

            let mut hidden = node.is_hidden();
            let hidden_response = ui.checkbox(&mut hidden, "Hidden");
            if hidden_response.changed() {
                set_entity_hidden(cx, node.id, hidden);
            }
            hidden_response.on_hover_text(
                "Sets Visibility::Hidden. Unchecking removes the override so the entity inherits visibility from its parent.",
            );
        });
    });
}

fn entity_problems_card(ui: &mut egui::Ui, issues: &[&Issue]) {
    theme::card_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Problems").strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(theme::hint(format!("{} for this entity", issues.len())));
            });
        });
        for issue in issues {
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    egui::RichText::new(severity_glyph(issue.severity))
                        .color(severity_color(issue.severity))
                        .size(12.0),
                );
                ui.label(
                    egui::RichText::new(issue_text(issue))
                        .color(severity_color(issue.severity))
                        .size(11.5),
                );
            });
        }
    });
}

fn transform_card(ui: &mut egui::Ui, cx: &mut EditorContext<'_>, node: &EntityNode) {
    theme::card_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("Transform").strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let reset_response = ui.add_enabled(
                    !node.transform.is_identity(),
                    egui::Button::new("Reset").small(),
                );
                if reset_response
                    .on_hover_text("Reset translation, rotation and scale to identity")
                    .clicked()
                {
                    cx.session.edit("Reset transform", |doc| {
                        if let Some(node) = doc.entity_mut(node.id) {
                            node.transform = Transform::IDENTITY;
                        }
                    });
                    cx.ui.status = "Reset transform".into();
                }
            });
        });
        ui.add_space(2.0);

        transform_row(
            ui,
            cx,
            node.id,
            "Translation",
            "Local position in world units. X = right, Y = up, Z = depth.",
            "translation",
            0.05,
            node.transform.translation,
            |transform, value| transform.translation = value,
        );
        transform_row(
            ui,
            cx,
            node.id,
            "Rotation (°)",
            "Local rotation as XYZ Euler angles in degrees. Z rotates in the 2D plane.",
            "rotation",
            0.5,
            node.transform.rotation,
            |transform, value| transform.rotation = value,
        );
        transform_row(
            ui,
            cx,
            node.id,
            "Scale",
            "Local scale per axis. Non-zero values keep the entity visible; negatives mirror it.",
            "scale",
            0.01,
            node.transform.scale,
            |transform, value| transform.scale = value,
        );
    });
}

#[allow(clippy::too_many_arguments)]
fn transform_row(
    ui: &mut egui::Ui,
    cx: &mut EditorContext<'_>,
    id: EntityId,
    label: &str,
    tooltip: &str,
    salt: &'static str,
    speed: f32,
    current: Vec3,
    set: impl FnOnce(&mut Transform, Vec3),
) {
    widgets::field_label(ui, label).on_hover_text(tooltip);
    let mut value = current;
    if widgets::vec3_editor(ui, (salt, id), &mut value, speed) {
        if !value.is_finite() {
            cx.toasts.error(format!("{label} must be finite"));
            return;
        }
        if value != current {
            cx.session.edit("Transform", |doc| {
                if let Some(node) = doc.entity_mut(id) {
                    set(&mut node.transform, value);
                }
            });
            cx.ui.status = format!("Edited {label}");
        }
    }
}

// ---------------------------------------------------------------------------
// Components
// ---------------------------------------------------------------------------

fn components_section(
    ui: &mut egui::Ui,
    cx: &mut EditorContext<'_>,
    state: &mut InspectorPanelState,
    entity: &InspectorEntity<'_>,
) {
    let node = entity.node;
    let id = node.id;

    ui.add_space(8.0);
    ui.horizontal(|ui| {
        let has_filter = !cx.ui.inspector_search.is_empty();
        let width = if has_filter {
            (ui.available_width() - 30.0).max(90.0)
        } else {
            ui.available_width()
        };
        ui.add(
            egui::TextEdit::singleline(&mut cx.ui.inspector_search)
                .hint_text("Filter components…")
                .desired_width(width),
        );
        if has_filter {
            let clear = ui
                .add(egui::Button::new("✕").small())
                .on_hover_text("Clear the component filter");
            if clear.clicked() {
                cx.ui.inspector_search.clear();
            }
        }
    });
    let query = cx.ui.inspector_search.trim().to_ascii_lowercase();

    widgets::section_label(ui, "Components");

    let mut visible = 0usize;
    for component in &node.components {
        let key = component.key();
        let label = component.label();
        if !component_matches(&query, &key, &label) {
            continue;
        }
        visible += 1;
        let card_id = ui.make_persistent_id(("inspector_component", &key));

        let mut removed = false;
        let mut draft: Option<ComponentData> = None;

        match component {
            ComponentData::Sprite(sprite) => {
                let mut value = sprite.clone();
                let (changed, remove) = component_card(ui, card_id, &label, &key, |ui| {
                    sprite_body(ui, &mut value, entity.image_assets)
                });
                if remove {
                    removed = true;
                } else if changed {
                    draft = Some(ComponentData::Sprite(value));
                }
            }
            ComponentData::Text2d(text) => {
                let mut value = text.clone();
                let (changed, remove) =
                    component_card(ui, card_id, &label, &key, |ui| text2d_body(ui, &mut value));
                if remove {
                    removed = true;
                } else if changed {
                    draft = Some(ComponentData::Text2d(value));
                }
            }
            ComponentData::Camera2d => {
                let (_, remove) = component_card(ui, card_id, &label, &key, |ui| {
                    camera_note(ui, "Camera2d");
                    false
                });
                removed = remove;
            }
            ComponentData::Camera3d => {
                let (_, remove) = component_card(ui, card_id, &label, &key, |ui| {
                    camera_note(ui, "Camera3d");
                    false
                });
                removed = remove;
            }
            ComponentData::PointLight(light) => {
                let mut value = light.clone();
                let (changed, remove) = component_card(ui, card_id, &label, &key, |ui| {
                    point_light_body(ui, &mut value)
                });
                if remove {
                    removed = true;
                } else if changed {
                    draft = Some(ComponentData::PointLight(value));
                }
            }
            ComponentData::DirectionalLight(light) => {
                let mut value = light.clone();
                let (changed, remove) = component_card(ui, card_id, &label, &key, |ui| {
                    directional_light_body(ui, &mut value)
                });
                if remove {
                    removed = true;
                } else if changed {
                    draft = Some(ComponentData::DirectionalLight(value));
                }
            }
            ComponentData::Mesh3d(mesh) => {
                let mut value = mesh.clone();
                let (changed, remove) = component_card(ui, card_id, &label, &key, |ui| {
                    mesh3d_body(ui, &mut value, entity.mesh_assets)
                });
                if remove {
                    removed = true;
                } else if changed {
                    draft = Some(ComponentData::Mesh3d(value));
                }
            }
            ComponentData::Visibility(mode) => {
                let mut value = *mode;
                let (changed, remove) = component_card(ui, card_id, &label, &key, |ui| {
                    visibility_body(ui, &mut value)
                });
                if remove {
                    removed = true;
                } else if changed {
                    draft = Some(ComponentData::Visibility(value));
                }
            }
            ComponentData::Custom(custom) => {
                let mut value = custom.clone();
                let title = format!("Custom · {}", custom.short_name());
                let (changed, remove) =
                    component_card(ui, card_id, &title, &key, |ui| custom_body(ui, &mut value));
                if remove {
                    removed = true;
                } else if changed {
                    apply_custom_component(cx, id, &key, value);
                }
            }
        }

        if removed {
            remove_component_by_key(cx, id, &key, &label);
        } else if let Some(component) = draft {
            apply_component(cx, id, &format!("Edit {label}"), component);
        }
    }

    if node.components.is_empty() {
        ui.label(theme::hint(
            "No components yet. Add one below to start building this entity.",
        ));
    } else if visible == 0 {
        ui.label(theme::hint(format!(
            "No components match “{}”.",
            cx.ui.inspector_search.trim()
        )));
    }

    ui.add_space(6.0);
    add_component_controls(ui, cx, state, node);
}

fn component_card(
    ui: &mut egui::Ui,
    id: egui::Id,
    title: &str,
    key: &str,
    body: impl FnOnce(&mut egui::Ui) -> bool,
) -> (bool, bool) {
    let mut changed = false;
    let mut remove = false;
    theme::card_frame().show(ui, |ui| {
        let header =
            egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, true)
                .show_header(ui, |ui| {
                    ui.label(egui::RichText::new(title).monospace().strong());
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(key)
                            .monospace()
                            .size(10.0)
                            .color(theme::FAINT),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let response = ui
                            .add(egui::Button::new("×").small().frame(false))
                            .on_hover_text("Remove this component (undoable)");
                        if response.clicked() {
                            remove = true;
                        }
                    });
                });
        header.body(|ui| {
            changed = body(ui);
        });
    });
    (changed, remove)
}

fn sprite_body(ui: &mut egui::Ui, sprite: &mut SpriteData, images: &[String]) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        widgets::field_label(ui, "Image");
        changed |=
            widgets::asset_picker(ui, "sprite_image", &mut sprite.image, images, "No texture");
    });
    ui.horizontal(|ui| {
        widgets::field_label(ui, "Color");
        changed |= widgets::color_editor(ui, "sprite_color", &mut sprite.color);
    });
    ui.horizontal(|ui| {
        let mut has_size = sprite.custom_size.is_some();
        if ui.checkbox(&mut has_size, "Custom size").changed() {
            if has_size {
                sprite.custom_size = Some(Vec2::ONE);
            } else {
                sprite.custom_size = None;
            }
            changed = true;
        }
        if let Some(size) = &mut sprite.custom_size {
            if widgets::vec2_editor(ui, "sprite_size", size, 0.1) {
                if size.is_finite() {
                    size.x = size.x.max(0.001);
                    size.y = size.y.max(0.001);
                } else {
                    *size = Vec2::ONE;
                }
                changed = true;
            }
        }
    });
    ui.horizontal(|ui| {
        changed |= ui.checkbox(&mut sprite.flip_x, "Flip X").changed();
        changed |= ui.checkbox(&mut sprite.flip_y, "Flip Y").changed();
    });
    if sprite.image.is_none() && sprite.custom_size.is_none() {
        ui.label(theme::hint(
            "Without an image or custom size a sprite renders nothing (validation warning).",
        ));
    }
    changed
}

fn text2d_body(ui: &mut egui::Ui, text: &mut Text2dData) -> bool {
    let mut changed = false;
    widgets::field_label(ui, "Text");
    changed |= ui
        .add(
            egui::TextEdit::multiline(&mut text.text)
                .desired_rows(2)
                .desired_width(f32::INFINITY),
        )
        .changed();
    ui.horizontal(|ui| {
        widgets::field_label(ui, "Font size");
        changed |= drag_value(ui, &mut text.font_size, 1.0, 1, 1.0..=512.0);
        ui.label(theme::hint("px"));
    });
    ui.horizontal(|ui| {
        widgets::field_label(ui, "Color");
        changed |= widgets::color_editor(ui, "text_color", &mut text.color);
    });
    if sanitize_finite(&mut text.font_size, 32.0) {
        changed = true;
    }
    if text.text.trim().is_empty() {
        ui.label(theme::hint(
            "Empty text renders nothing (validation warning).",
        ));
    }
    changed
}

fn camera_note(ui: &mut egui::Ui, label: &str) {
    ui.label(theme::hint(format!(
        "{label} uses this entity's Transform (edit it above). Projection, clear color and render target keep Bevy defaults in generated code."
    )));
}

fn point_light_body(ui: &mut egui::Ui, light: &mut PointLightData) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        widgets::field_label(ui, "Color");
        changed |= widgets::color_editor(ui, "point_light_color", &mut light.color);
    });
    ui.horizontal(|ui| {
        widgets::field_label(ui, "Intensity");
        changed |= drag_value(ui, &mut light.intensity, 10.0, 1, 0.0..=1.0e7);
    });
    ui.horizontal(|ui| {
        widgets::field_label(ui, "Range");
        changed |= drag_value(ui, &mut light.range, 0.05, 2, 0.01..=1.0e5);
    });
    ui.horizontal(|ui| {
        widgets::field_label(ui, "Shadows");
        changed |= ui
            .checkbox(&mut light.shadows, "Cast shadows")
            .on_hover_text("shadow_maps_enabled in generated BSN")
            .changed();
    });
    changed |= sanitize_finite(&mut light.intensity, 800.0);
    changed |= sanitize_finite(&mut light.range, 20.0);
    changed
}

fn directional_light_body(ui: &mut egui::Ui, light: &mut DirectionalLightData) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        widgets::field_label(ui, "Color");
        changed |= widgets::color_editor(ui, "directional_light_color", &mut light.color);
    });
    ui.horizontal(|ui| {
        widgets::field_label(ui, "Illuminance");
        changed |= drag_value(ui, &mut light.illuminance, 100.0, 1, 0.0..=2.0e5);
    });
    ui.horizontal(|ui| {
        widgets::field_label(ui, "Shadows");
        changed |= ui
            .checkbox(&mut light.shadows, "Cast shadows")
            .on_hover_text("shadow_maps_enabled in generated BSN")
            .changed();
    });
    changed |= sanitize_finite(&mut light.illuminance, 10_000.0);
    changed
}

fn mesh3d_body(ui: &mut egui::Ui, mesh: &mut Mesh3dData, mesh_assets: &[String]) -> bool {
    let mut changed = mesh_source_ui(ui, &mut mesh.mesh, mesh_assets);
    ui.add_space(4.0);
    changed |= material_ui(ui, &mut mesh.material);
    changed
}

fn mesh_source_ui(ui: &mut egui::Ui, source: &mut MeshSource, mesh_assets: &[String]) -> bool {
    let mut changed = false;
    let mut use_primitive = matches!(source, MeshSource::Primitive(_));
    let mut switched = false;
    ui.horizontal(|ui| {
        if ui
            .radio_value(&mut use_primitive, true, "Primitive")
            .changed()
        {
            switched = true;
        }
        if ui.radio_value(&mut use_primitive, false, "Asset").changed() {
            switched = true;
        }
    });
    if switched {
        if use_primitive {
            if !matches!(source, MeshSource::Primitive(_)) {
                *source = MeshSource::Primitive(default_primitive(ShapeChoice::Cube));
                changed = true;
            }
        } else if !matches!(source, MeshSource::Asset(_)) {
            match mesh_assets.first() {
                Some(path) => {
                    *source = MeshSource::Asset(path.clone());
                    changed = true;
                }
                None => {
                    ui.label(
                        egui::RichText::new(
                            "No mesh assets indexed — add a .gltf/.glb/.obj under the project's assets folder.",
                        )
                        .color(theme::WARNING)
                        .size(11.0),
                    );
                }
            }
        }
    }

    let mut clear_asset = false;
    match source {
        MeshSource::Primitive(shape) => {
            let mut choice = ShapeChoice::from_primitive(shape);
            let previous = choice;
            egui::ComboBox::from_id_salt(ui.make_persistent_id("inspector_primitive_shape"))
                .selected_text(choice.label())
                .width(160.0)
                .show_ui(ui, |ui| {
                    for option in ShapeChoice::ALL {
                        ui.selectable_value(&mut choice, option, option.label());
                    }
                });
            if choice != previous {
                *shape = default_primitive(choice);
                changed = true;
            }
            changed |= primitive_parameters(ui, shape);
        }
        MeshSource::Asset(path) => {
            let mut current = Some(path.clone());
            let picked = ui
                .horizontal(|ui| {
                    widgets::field_label(ui, "Mesh asset");
                    widgets::asset_picker(
                        ui,
                        "mesh_asset",
                        &mut current,
                        mesh_assets,
                        "No mesh asset",
                    )
                })
                .inner;
            if picked {
                match current {
                    Some(selected) => {
                        if *path != selected {
                            *path = selected;
                            changed = true;
                        }
                    }
                    None => clear_asset = true,
                }
            }
        }
    }
    if clear_asset {
        *source = MeshSource::Primitive(default_primitive(ShapeChoice::Cube));
        changed = true;
    }
    if mesh_assets.is_empty() {
        ui.label(theme::hint(
            "No mesh assets indexed. Primitive meshes are generated procedurally.",
        ));
    }
    changed
}

fn primitive_parameters(ui: &mut egui::Ui, shape: &mut PrimitiveShape) -> bool {
    let mut changed = false;
    match shape {
        PrimitiveShape::Cuboid { size } => {
            widgets::field_label(ui, "Size").on_hover_text("Full width, height and depth");
            let mut value = *size;
            if widgets::vec3_editor(ui, "cuboid_size", &mut value, 0.05) {
                *size = Vec3::new(
                    sanitize_dimension(value.x, size.x),
                    sanitize_dimension(value.y, size.y),
                    sanitize_dimension(value.z, size.z),
                );
                changed = true;
            }
        }
        PrimitiveShape::Sphere { radius } => {
            changed |= dimension_row(ui, "Radius", radius, 0.01);
        }
        PrimitiveShape::Plane { size } => {
            widgets::field_label(ui, "Size (XZ)");
            let mut value = *size;
            if widgets::vec2_editor(ui, "plane_size", &mut value, 0.05) {
                *size = Vec2::new(
                    sanitize_dimension(value.x, size.x),
                    sanitize_dimension(value.y, size.y),
                );
                changed = true;
            }
        }
        PrimitiveShape::Cylinder { radius, height } => {
            changed |= dimension_row(ui, "Radius", radius, 0.01);
            changed |= dimension_row(ui, "Height", height, 0.01);
        }
        PrimitiveShape::Capsule { radius, length } => {
            changed |= dimension_row(ui, "Radius", radius, 0.01);
            changed |= dimension_row(ui, "Length", length, 0.01);
        }
    }
    changed
}

fn material_ui(ui: &mut egui::Ui, material: &mut MaterialData) -> bool {
    let mut changed = false;
    egui::CollapsingHeader::new("Material")
        .id_salt("inspector_material")
        .default_open(true)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                widgets::field_label(ui, "Base color");
                changed |= widgets::color_editor(ui, "material_color", &mut material.base_color);
            });
            ui.horizontal(|ui| {
                widgets::field_label(ui, "Metallic");
                changed |= drag_value(ui, &mut material.metallic, 0.005, 2, 0.0..=1.0);
            });
            ui.horizontal(|ui| {
                widgets::field_label(ui, "Perceptual roughness");
                changed |= drag_value(ui, &mut material.perceptual_roughness, 0.005, 2, 0.0..=1.0);
            });
            ui.horizontal(|ui| {
                widgets::field_label(ui, "Unlit");
                changed |= ui
                    .checkbox(&mut material.unlit, "Unlit")
                    .on_hover_text("Emit the base color without lighting")
                    .changed();
            });
            changed |= sanitize_finite(&mut material.metallic, 0.0);
            changed |= sanitize_finite(&mut material.perceptual_roughness, 0.5);
            if !material.base_color.is_finite() {
                material.base_color = Color::WHITE;
                changed = true;
            }
        });
    changed
}

fn visibility_body(ui: &mut egui::Ui, mode: &mut VisibilityMode) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        widgets::field_label(ui, "Visibility");
        egui::ComboBox::from_id_salt("inspector_visibility_mode")
            .selected_text(mode.label())
            .width(150.0)
            .show_ui(ui, |ui| {
                for option in [
                    VisibilityMode::Inherited,
                    VisibilityMode::Visible,
                    VisibilityMode::Hidden,
                ] {
                    changed |= ui.selectable_value(mode, option, option.label()).changed();
                }
            });
    });
    ui.label(theme::hint(
        "Inherited follows the parent; Hidden excludes this entity and its children from rendering.",
    ));
    changed
}

fn custom_body(ui: &mut egui::Ui, custom: &mut CustomComponent) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        widgets::field_label(ui, "Type path");
        changed |= ui
            .add(
                egui::TextEdit::singleline(&mut custom.type_path)
                    .hint_text("game::Health")
                    .desired_width(f32::INFINITY)
                    .font(egui::TextStyle::Monospace),
            )
            .changed();
    });
    if !is_rust_path(custom.type_path.trim()) {
        ui.label(
            egui::RichText::new("Invalid Rust type path — expected e.g. `game::Health`.")
                .color(theme::ERROR)
                .size(11.0),
        );
    }
    ui.add_space(2.0);
    widgets::field_label(ui, "Fields (raw Rust/BSN expressions)");
    changed |= custom_fields_editor(ui, &mut custom.fields);
    changed
}

/// Editor for a list of raw custom-component fields. Returns true when the list
/// or any field text changed. Add/remove buttons mutate `fields` immediately.
fn custom_fields_editor(ui: &mut egui::Ui, fields: &mut Vec<CustomField>) -> bool {
    let mut changed = false;
    let mut removed: Option<usize> = None;
    for (index, field) in fields.iter_mut().enumerate() {
        ui.push_id(("custom_field", index), |ui| {
            ui.horizontal(|ui| {
                let name = ui.add(
                    egui::TextEdit::singleline(&mut field.name)
                        .hint_text("name")
                        .desired_width(78.0)
                        .font(egui::TextStyle::Monospace),
                );
                changed |= name.changed();
                let expression_width = (ui.available_width() - 28.0).max(60.0);
                let expression = ui.add(
                    egui::TextEdit::singleline(&mut field.expr)
                        .hint_text("expression")
                        .desired_width(expression_width)
                        .font(egui::TextStyle::Monospace),
                );
                changed |= expression.changed();
                let remove = ui
                    .add(egui::Button::new("−").small().frame(false))
                    .on_hover_text("Remove field");
                if remove.clicked() {
                    removed = Some(index);
                }
            });
            if let Some(error) = custom_field_error(field) {
                ui.label(egui::RichText::new(error).color(theme::ERROR).size(11.0));
            }
        });
    }
    if let Some(index) = removed {
        if index < fields.len() {
            fields.remove(index);
            changed = true;
        }
    }
    ui.horizontal(|ui| {
        if ui.small_button("+ Add field").clicked() {
            fields.push(CustomField {
                name: next_field_name(fields),
                expr: "0.0".into(),
            });
            changed = true;
        }
        if fields.is_empty() {
            ui.label(theme::hint(
                "No fields: the generated code is just the component type path.",
            ));
        }
    });
    changed
}

fn add_component_controls(
    ui: &mut egui::Ui,
    cx: &mut EditorContext<'_>,
    state: &mut InspectorPanelState,
    node: &EntityNode,
) {
    let addable = addable_kinds(node);
    let id = node.id;

    ui.menu_button(egui::RichText::new("+ Add component").strong(), |ui| {
        ui.set_min_width(280.0);
        if addable.is_empty() {
            ui.label(theme::hint("All built-in components are already attached."));
        }
        for kind in &addable {
            let label = format!("{} — {}", kind.label(), kind.description());
            if ui.button(label).clicked() {
                let kind = *kind;
                let component = ComponentData::from_kind(kind);
                cx.session.edit(format!("Add {}", kind.label()), |doc| {
                    doc.add_component(id, component);
                });
                cx.ui.status = format!("Added {}", kind.label());
                cx.toasts.success(format!("Added {}", kind.label()));
                ui.close();
            }
        }
        ui.separator();
        if ui.button("Custom component…").clicked() {
            state.custom_dialog_open = true;
            state.custom_dialog_entity = Some(id);
            state.custom_type_path.clear();
            state.custom_fields.clear();
            ui.close();
        }
    });

    if state.custom_dialog_open {
        ui.add_space(6.0);
        custom_add_dialog(ui, cx, state, node);
    }
}

fn custom_add_dialog(
    ui: &mut egui::Ui,
    cx: &mut EditorContext<'_>,
    state: &mut InspectorPanelState,
    node: &EntityNode,
) {
    theme::inset_frame().show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label(egui::RichText::new("New custom component").strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("Cancel").clicked() {
                    close_custom_dialog(state);
                }
            });
        });
        ui.horizontal(|ui| {
            widgets::field_label(ui, "Type path");
            ui.add(
                egui::TextEdit::singleline(&mut state.custom_type_path)
                    .hint_text("game::Health")
                    .desired_width(f32::INFINITY)
                    .font(egui::TextStyle::Monospace),
            );
        });
        widgets::field_label(ui, "Fields (raw Rust/BSN expressions)");
        custom_fields_editor(ui, &mut state.custom_fields);

        let type_path = state.custom_type_path.trim().to_string();
        let key = format!("custom:{type_path}");
        let duplicate = !type_path.is_empty() && node.has_component(&key);
        let errors = validate_custom_draft(&type_path, &state.custom_fields);
        for error in &errors {
            ui.label(
                egui::RichText::new(format!("⚠ {error}"))
                    .color(theme::ERROR)
                    .size(11.0),
            );
        }
        if duplicate {
            ui.label(
                egui::RichText::new("A component with this type path is already attached.")
                    .color(theme::WARNING)
                    .size(11.0),
            );
        }

        ui.horizontal(|ui| {
            let can_add = errors.is_empty() && !duplicate;
            if ui
                .add_enabled(can_add, widgets::primary_button("Add component"))
                .clicked()
            {
                let custom = CustomComponent {
                    type_path: type_path.clone(),
                    fields: state.custom_fields.clone(),
                };
                let short = custom.short_name().to_string();
                cx.session
                    .edit(format!("Add custom component {short}"), |doc| {
                        doc.add_component(node.id, ComponentData::Custom(custom));
                    });
                cx.ui.status = format!("Added custom component {short}");
                cx.toasts.success(format!("Added custom component {short}"));
                close_custom_dialog(state);
            }
            if ui.button("Cancel").clicked() {
                close_custom_dialog(state);
            }
        });
    });
}

fn close_custom_dialog(state: &mut InspectorPanelState) {
    state.custom_dialog_open = false;
    state.custom_dialog_entity = None;
    state.custom_type_path.clear();
    state.custom_fields.clear();
}

// ---------------------------------------------------------------------------
// Edit helpers
// ---------------------------------------------------------------------------

fn commit_scene_name(
    cx: &mut EditorContext<'_>,
    state: &mut InspectorPanelState,
    current_name: &str,
) {
    let new_name = state.scene_name_buffer.trim().to_string();
    if new_name == current_name {
        state.scene_name_buffer = current_name.to_string();
        return;
    }
    if new_name.is_empty() {
        cx.toasts
            .warning("Scene name cannot be empty — keeping the previous name");
        state.scene_name_buffer = current_name.to_string();
        return;
    }
    cx.session.edit("Rename scene", |doc| {
        doc.name = new_name.clone();
    });
    cx.ui.status = format!("Renamed scene to {new_name}");
}

fn commit_entity_name(
    cx: &mut EditorContext<'_>,
    state: &mut InspectorPanelState,
    id: EntityId,
    current_name: &str,
) {
    let new_name = state.name_buffer.trim().to_string();
    if new_name == current_name {
        state.name_buffer = current_name.to_string();
        return;
    }
    if new_name.is_empty() {
        cx.toasts
            .warning("Entity name cannot be empty — keeping the previous name");
        state.name_buffer = current_name.to_string();
        return;
    }
    cx.session.edit("Rename entity", |doc| {
        doc.rename(id, new_name.clone());
    });
    cx.ui.status = format!("Renamed entity to {new_name}");
}

fn apply_component(
    cx: &mut EditorContext<'_>,
    id: EntityId,
    undo_label: &str,
    component: ComponentData,
) {
    cx.session.edit(undo_label, |doc| {
        doc.set_component(id, component);
    });
    cx.ui.status = format!("{undo_label} (undoable)");
}

fn remove_component_by_key(cx: &mut EditorContext<'_>, id: EntityId, key: &str, label: &str) {
    cx.session.edit(format!("Remove {label}"), |doc| {
        if let Some(node) = doc.entity_mut(id) {
            if let Some(index) = node
                .components
                .iter()
                .position(|component| component.key() == key)
            {
                node.components.remove(index);
            }
        }
    });
    cx.ui.status = format!("Removed {label}");
    cx.toasts.info(format!("Removed {label} — Ctrl+Z to undo"));
}

/// Apply an edited custom component. Changing the type path changes the
/// component's uniqueness key, so the old entry is replaced in one undo step and
/// collisions with an existing component are rejected instead of corrupting the
/// document.
fn apply_custom_component(
    cx: &mut EditorContext<'_>,
    id: EntityId,
    old_key: &str,
    custom: CustomComponent,
) {
    let new_key = format!("custom:{}", custom.type_path);
    if new_key != old_key {
        let duplicate = cx
            .session
            .doc()
            .entity(id)
            .map(|node| node.has_component(&new_key))
            .unwrap_or(false);
        if duplicate {
            cx.toasts
                .warning("Another component already uses that type path");
            return;
        }
        cx.session.edit("Edit custom component", |doc| {
            if let Some(node) = doc.entity_mut(id) {
                if node.has_component(&new_key) {
                    return;
                }
                if let Some(index) = node
                    .components
                    .iter()
                    .position(|component| component.key() == old_key)
                {
                    node.components[index] = ComponentData::Custom(custom);
                }
            }
        });
    } else {
        cx.session.edit("Edit custom component", |doc| {
            doc.set_component(id, ComponentData::Custom(custom));
        });
    }
    cx.ui.status = "Edited custom component".into();
}

fn set_entity_hidden(cx: &mut EditorContext<'_>, id: EntityId, hidden: bool) {
    cx.session
        .edit(if hidden { "Hide entity" } else { "Show entity" }, |doc| {
            if let Some(node) = doc.entity_mut(id) {
                node.components
                    .retain(|component| component.key() != "visibility");
                if hidden {
                    node.components
                        .push(ComponentData::Visibility(VisibilityMode::Hidden));
                }
            }
        });
    cx.ui.status = if hidden {
        "Entity hidden".into()
    } else {
        "Entity visibility reset to inherited".into()
    };
}

// ---------------------------------------------------------------------------
// Name buffer synchronisation
// ---------------------------------------------------------------------------

fn sync_scene_name(state: &mut InspectorPanelState, scene_name: &str) {
    sync_buffer(
        &mut state.scene_name_buffer,
        &mut state.scene_name_last_doc,
        scene_name,
    );
}

fn sync_entity_name(state: &mut InspectorPanelState, node: Option<&EntityNode>) {
    match node {
        Some(node) => {
            if state.name_entity != Some(node.id) {
                state.name_entity = Some(node.id);
                state.name_buffer = node.name.clone();
                state.name_last_doc = node.name.clone();
            } else {
                sync_buffer(&mut state.name_buffer, &mut state.name_last_doc, &node.name);
            }
        }
        None => state.name_entity = None,
    }
}

/// Keep a text buffer in sync with the document without discarding uncommitted
/// user input: only overwrite the buffer when it still matches the last value we
/// synchronised from the document (i.e. the user has not typed since).
fn sync_buffer(buffer: &mut String, last_doc: &mut String, doc_value: &str) {
    if *last_doc != doc_value {
        if *buffer == *last_doc {
            buffer.clear();
            buffer.push_str(doc_value);
        }
        last_doc.clear();
        last_doc.push_str(doc_value);
    }
}

// ---------------------------------------------------------------------------
// Pure helpers (unit-tested)
// ---------------------------------------------------------------------------

fn entity_summary(node: &EntityNode) -> String {
    if node.components.is_empty() {
        return "Transform only".to_string();
    }
    node.components
        .iter()
        .map(|component| component.label())
        .collect::<Vec<_>>()
        .join(" · ")
}

fn addable_kinds(node: &EntityNode) -> Vec<ComponentKind> {
    ComponentKind::ALL
        .into_iter()
        .filter(|kind| !node.has_component(kind.key()))
        .collect()
}

fn component_matches(query: &str, key: &str, label: &str) -> bool {
    let query = query.trim();
    if query.is_empty() {
        return true;
    }
    let query = query.to_ascii_lowercase();
    key.to_ascii_lowercase().contains(&query) || label.to_ascii_lowercase().contains(&query)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ShapeChoice {
    Cube,
    Sphere,
    Plane,
    Cylinder,
    Capsule,
}

impl ShapeChoice {
    const ALL: [Self; 5] = [
        Self::Cube,
        Self::Sphere,
        Self::Plane,
        Self::Cylinder,
        Self::Capsule,
    ];

    const fn label(self) -> &'static str {
        match self {
            Self::Cube => "Cube",
            Self::Sphere => "Sphere",
            Self::Plane => "Plane",
            Self::Cylinder => "Cylinder",
            Self::Capsule => "Capsule",
        }
    }

    fn from_primitive(shape: &PrimitiveShape) -> Self {
        match shape {
            PrimitiveShape::Cuboid { .. } => Self::Cube,
            PrimitiveShape::Sphere { .. } => Self::Sphere,
            PrimitiveShape::Plane { .. } => Self::Plane,
            PrimitiveShape::Cylinder { .. } => Self::Cylinder,
            PrimitiveShape::Capsule { .. } => Self::Capsule,
        }
    }
}

fn default_primitive(choice: ShapeChoice) -> PrimitiveShape {
    match choice {
        ShapeChoice::Cube => PrimitiveShape::Cuboid { size: Vec3::ONE },
        ShapeChoice::Sphere => PrimitiveShape::Sphere { radius: 0.5 },
        ShapeChoice::Plane => PrimitiveShape::Plane {
            size: Vec2::new(2.0, 2.0),
        },
        ShapeChoice::Cylinder => PrimitiveShape::Cylinder {
            radius: 0.5,
            height: 1.0,
        },
        ShapeChoice::Capsule => PrimitiveShape::Capsule {
            radius: 0.5,
            length: 1.0,
        },
    }
}

fn next_field_name(fields: &[CustomField]) -> String {
    let taken = |candidate: &str| fields.iter().any(|field| field.name == candidate);
    if !taken("field") {
        return "field".to_string();
    }
    let mut index = 2usize;
    loop {
        let candidate = format!("field_{index}");
        if !taken(&candidate) {
            return candidate;
        }
        index += 1;
        if index > 10_000 {
            return format!("field_{index}");
        }
    }
}

fn custom_field_error(field: &CustomField) -> Option<&'static str> {
    if !is_rust_ident(field.name.trim()) {
        return Some("Field name must be a valid Rust identifier");
    }
    if field.expr.trim().is_empty() {
        return Some("Field value expression is required");
    }
    None
}

fn validate_custom_draft(type_path: &str, fields: &[CustomField]) -> Vec<String> {
    let mut errors = Vec::new();
    let type_path = type_path.trim();
    if type_path.is_empty() {
        errors.push("Type path is required (e.g. `game::Health`)".to_string());
    } else if !is_rust_path(type_path) {
        errors.push("Type path is not a valid Rust path".to_string());
    }
    for field in fields {
        if let Some(error) = custom_field_error(field) {
            let name = if field.name.trim().is_empty() {
                "<unnamed>"
            } else {
                field.name.trim()
            };
            errors.push(format!("{name}: {error}"));
        }
    }
    errors
}

fn severity_glyph(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "✖",
        Severity::Warning => "⚠",
        Severity::Info => "ℹ",
    }
}

fn severity_color(severity: Severity) -> egui::Color32 {
    match severity {
        Severity::Error => theme::ERROR,
        Severity::Warning => theme::WARNING,
        Severity::Info => theme::ACCENT,
    }
}

fn issue_text(issue: &Issue) -> String {
    match &issue.field {
        Some(field) => format!("{field}: {}", issue.message),
        None => issue.message.clone(),
    }
}

fn validation_summary(report: &ValidationReport) -> String {
    format!(
        "{} {} errors · {} {} warnings · {} {} info",
        severity_glyph(Severity::Error),
        report.errors(),
        severity_glyph(Severity::Warning),
        report.warnings(),
        severity_glyph(Severity::Info),
        report.count(Severity::Info),
    )
}

fn sanitize_finite(value: &mut f32, fallback: f32) -> bool {
    if value.is_finite() {
        false
    } else {
        *value = fallback;
        true
    }
}

/// Clamp a mesh dimension to a sane positive range, replacing non-finite input.
fn sanitize_dimension(value: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.clamp(0.001, 1.0e4)
    } else if fallback.is_finite() {
        fallback.clamp(0.001, 1.0e4)
    } else {
        1.0
    }
}

fn drag_value(
    ui: &mut egui::Ui,
    value: &mut f32,
    speed: f32,
    decimals: usize,
    range: RangeInclusive<f32>,
) -> bool {
    ui.add(
        egui::DragValue::new(value)
            .speed(speed)
            .range(range)
            .fixed_decimals(decimals),
    )
    .changed()
}

fn dimension_row(ui: &mut egui::Ui, label: &str, value: &mut f32, speed: f32) -> bool {
    let mut changed = ui
        .horizontal(|ui| {
            widgets::field_label(ui, label);
            drag_value(ui, value, speed, 3, 0.001..=1.0e4)
        })
        .inner;
    let sanitized = sanitize_dimension(*value, 1.0);
    if sanitized != *value {
        *value = sanitized;
        changed = true;
    }
    changed
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_forge_core::{samples, AssetIndex, SceneDoc, Session};

    use crate::state::{EditorContext, ExportState, UiState};
    use crate::texture_cache::TextureCache;
    use crate::toast::Toasts;

    fn node_with(components: Vec<ComponentData>) -> EntityNode {
        let mut doc = SceneDoc::new("Test");
        let id = doc.add_entity("Entity", None);
        for component in components {
            assert!(doc.add_component(id, component));
        }
        doc.entity(id).expect("entity exists").clone()
    }

    fn all_components_doc() -> (SceneDoc, EntityId) {
        let mut doc = SceneDoc::new("All components");
        let id = doc.add_entity("Hero", None);
        let components = vec![
            ComponentData::Sprite(SpriteData::default()),
            ComponentData::Text2d(Text2dData::default()),
            ComponentData::Camera2d,
            ComponentData::Camera3d,
            ComponentData::PointLight(PointLightData::default()),
            ComponentData::DirectionalLight(DirectionalLightData::default()),
            ComponentData::Mesh3d(Mesh3dData::default()),
            ComponentData::Visibility(VisibilityMode::Visible),
            ComponentData::Custom(CustomComponent {
                type_path: "game::Health".into(),
                fields: vec![CustomField {
                    name: "current".into(),
                    expr: "10.0".into(),
                }],
            }),
        ];
        for component in components {
            assert!(doc.add_component(id, component));
        }
        (doc, id)
    }

    fn render_inspector(doc: SceneDoc, selection: Option<EntityId>) -> usize {
        let ctx = egui::Context::default();
        let mut session = Session::new(doc);
        let assets = AssetIndex::default();
        let mut textures = TextureCache::new();
        let mut ui_state = UiState::default();
        if let Some(id) = selection {
            ui_state.selection.select_only(id);
        }
        let mut toasts = Toasts::new();
        let mut export = ExportState::default();
        let mut state = InspectorPanelState::default();
        let mut cx = EditorContext {
            session: &mut session,
            project: None,
            assets: &assets,
            textures: &mut textures,
            ui: &mut ui_state,
            toasts: &mut toasts,
            export: &mut export,
        };
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 900.0),
            )),
            ..Default::default()
        };
        let output = ctx.run(raw, |ctx| {
            let actions = show(ctx, &mut cx, &mut state);
            assert!(
                actions.is_empty(),
                "inspector must not emit actions without clicks"
            );
        });
        output.shapes.len()
    }

    fn editor_context<'a>(
        session: &'a mut Session,
        assets: &'a AssetIndex,
        textures: &'a mut TextureCache,
        ui: &'a mut UiState,
        toasts: &'a mut Toasts,
        export: &'a mut ExportState,
    ) -> EditorContext<'a> {
        EditorContext {
            session,
            project: None,
            assets,
            textures,
            ui,
            toasts,
            export,
        }
    }

    #[test]
    fn entity_summary_lists_component_labels() {
        let empty = EntityNode {
            id: 7,
            name: "Empty".into(),
            parent: None,
            children: Vec::new(),
            transform: Transform::IDENTITY,
            components: Vec::new(),
            locked: false,
        };
        assert_eq!(entity_summary(&empty), "Transform only");

        let node = node_with(vec![
            ComponentData::Sprite(SpriteData::default()),
            ComponentData::Camera3d,
            ComponentData::Custom(CustomComponent {
                type_path: "game::Health".into(),
                fields: Vec::new(),
            }),
        ]);
        let summary = entity_summary(&node);
        assert_eq!(summary, "Sprite · Camera3d · Health");
    }

    #[test]
    fn addable_kinds_hides_attached_components() {
        let node = node_with(vec![
            ComponentData::Sprite(SpriteData::default()),
            ComponentData::Visibility(VisibilityMode::Hidden),
        ]);
        let addable = addable_kinds(&node);
        assert_eq!(addable.len(), ComponentKind::ALL.len() - 2);
        assert!(!addable.contains(&ComponentKind::Sprite));
        assert!(!addable.contains(&ComponentKind::Visibility));
        assert!(addable.contains(&ComponentKind::Mesh3d));
    }

    #[test]
    fn component_filter_matches_key_and_label() {
        assert!(component_matches("", "sprite", "Sprite"));
        assert!(component_matches("spr", "sprite", "Sprite"));
        assert!(component_matches("LIGHT", "point_light", "PointLight"));
        assert!(component_matches("health", "custom:game::Health", "Health"));
        assert!(!component_matches("mesh", "sprite", "Sprite"));
    }

    #[test]
    fn shape_choices_rebuild_default_primitives() {
        for choice in ShapeChoice::ALL {
            let primitive = default_primitive(choice);
            assert_eq!(ShapeChoice::from_primitive(&primitive), choice);
            for extent in primitive.half_extents().to_array() {
                assert!(extent.is_finite() && extent > 0.0, "{primitive:?}");
            }
        }
    }

    #[test]
    fn custom_field_names_are_unique() {
        let mut fields = Vec::new();
        assert_eq!(next_field_name(&fields), "field");
        fields.push(CustomField {
            name: "field".into(),
            expr: "0.0".into(),
        });
        assert_eq!(next_field_name(&fields), "field_2");
        fields.push(CustomField {
            name: "field_2".into(),
            expr: "1.0".into(),
        });
        assert_eq!(next_field_name(&fields), "field_3");
    }

    #[test]
    fn custom_draft_validation_rejects_bad_input() {
        assert!(validate_custom_draft("game::Health", &[]).is_empty());
        assert!(!validate_custom_draft("", &[]).is_empty());
        assert!(!validate_custom_draft("game::", &[]).is_empty());
        let bad_name = [CustomField {
            name: "2hp".into(),
            expr: "10.0".into(),
        }];
        assert!(!validate_custom_draft("Health", &bad_name).is_empty());
        let empty_expr = [CustomField {
            name: "hp".into(),
            expr: "  ".into(),
        }];
        assert!(!validate_custom_draft("Health", &empty_expr).is_empty());
        assert!(custom_field_error(&CustomField {
            name: "hp".into(),
            expr: "10.0".into(),
        })
        .is_none());
    }

    #[test]
    fn validation_summary_shows_counts_and_icons() {
        let mut report = ValidationReport::default();
        report.issues.push(Issue::error("broken"));
        report
            .issues
            .push(Issue::warning("missing texture").with_field("sprite.image"));
        report.issues.push(Issue::info("no camera"));
        let summary = validation_summary(&report);
        assert!(
            summary.contains('1') && summary.contains("errors"),
            "{summary}"
        );
        assert!(summary.contains("warnings"), "{summary}");
        assert!(summary.contains(severity_glyph(Severity::Error)));
        assert!(summary.contains(severity_glyph(Severity::Warning)));

        assert_eq!(
            issue_text(&Issue::warning("missing").with_field("sprite.image")),
            "sprite.image: missing"
        );
        assert_ne!(
            severity_color(Severity::Error),
            severity_color(Severity::Warning)
        );
        assert_ne!(
            severity_glyph(Severity::Error),
            severity_glyph(Severity::Warning)
        );
    }

    #[test]
    fn empty_names_are_rejected_and_keep_previous_value() {
        let mut session = Session::new(samples::starter_2d());
        let id = session.edit("add", |doc| doc.add_entity("Player", None));
        let assets = AssetIndex::default();
        let mut textures = TextureCache::new();
        let mut ui_state = UiState::default();
        let mut toasts = Toasts::new();
        let mut export = ExportState::default();
        let mut cx = editor_context(
            &mut session,
            &assets,
            &mut textures,
            &mut ui_state,
            &mut toasts,
            &mut export,
        );
        let mut state = InspectorPanelState::default();

        state.scene_name_buffer = "   ".into();
        let scene_before = cx.session.doc().name.clone();
        commit_scene_name(&mut cx, &mut state, &scene_before);
        assert_eq!(cx.session.doc().name, scene_before);
        assert_eq!(state.scene_name_buffer, scene_before);
        assert_eq!(cx.toasts.len(), 1);

        state.name_buffer = "".into();
        commit_entity_name(&mut cx, &mut state, id, "Player");
        assert_eq!(cx.session.doc().entity(id).expect("entity").name, "Player");
        assert_eq!(cx.toasts.len(), 2);

        state.name_buffer = "Renamed".into();
        commit_entity_name(&mut cx, &mut state, id, "Player");
        assert_eq!(cx.session.doc().entity(id).expect("entity").name, "Renamed");
        assert_eq!(cx.session.undo_label(), Some("Rename entity"));
        cx.session.undo();
        assert_eq!(cx.session.doc().entity(id).expect("entity").name, "Player");
    }

    #[test]
    fn inspector_component_edits_are_undoable() {
        let mut session = Session::new(SceneDoc::new("Test"));
        let id = session.edit("add", |doc| doc.add_entity("Player", None));
        let assets = AssetIndex::default();
        let mut textures = TextureCache::new();
        let mut ui_state = UiState::default();
        let mut toasts = Toasts::new();
        let mut export = ExportState::default();
        let mut cx = editor_context(
            &mut session,
            &assets,
            &mut textures,
            &mut ui_state,
            &mut toasts,
            &mut export,
        );

        apply_component(
            &mut cx,
            id,
            "Add Sprite",
            ComponentData::Sprite(SpriteData::default()),
        );
        assert!(cx
            .session
            .doc()
            .entity(id)
            .expect("entity")
            .has_component("sprite"));
        assert_eq!(cx.session.undo_label(), Some("Add Sprite"));
        cx.session.undo();
        assert!(!cx
            .session
            .doc()
            .entity(id)
            .expect("entity")
            .has_component("sprite"));
        cx.session.redo();
        assert!(cx
            .session
            .doc()
            .entity(id)
            .expect("entity")
            .has_component("sprite"));

        remove_component_by_key(&mut cx, id, "sprite", "Sprite");
        assert!(!cx
            .session
            .doc()
            .entity(id)
            .expect("entity")
            .has_component("sprite"));
        cx.session.undo();
        assert!(cx
            .session
            .doc()
            .entity(id)
            .expect("entity")
            .has_component("sprite"));
    }

    #[test]
    fn every_component_type_edit_is_undoable() {
        let mut session = Session::new(SceneDoc::new("Test"));
        let id = session.edit("add", |doc| doc.add_entity("Player", None));
        let assets = AssetIndex::default();
        let mut textures = TextureCache::new();
        let mut ui_state = UiState::default();
        let mut toasts = Toasts::new();
        let mut export = ExportState::default();
        let mut cx = editor_context(
            &mut session,
            &assets,
            &mut textures,
            &mut ui_state,
            &mut toasts,
            &mut export,
        );

        let components = vec![
            ComponentData::Sprite(SpriteData {
                image: Some("textures/player.png".into()),
                ..Default::default()
            }),
            ComponentData::Text2d(Text2dData {
                text: "Hi".into(),
                font_size: 48.0,
                color: Color::WHITE,
            }),
            ComponentData::Camera2d,
            ComponentData::Camera3d,
            ComponentData::PointLight(PointLightData::default()),
            ComponentData::DirectionalLight(DirectionalLightData::default()),
            ComponentData::Mesh3d(Mesh3dData::default()),
            ComponentData::Visibility(VisibilityMode::Hidden),
            ComponentData::Custom(CustomComponent {
                type_path: "game::Health".into(),
                fields: Vec::new(),
            }),
        ];
        let expected = components.len();
        for component in components {
            let label = format!("Edit {}", component.label());
            apply_component(&mut cx, id, &label, component);
        }
        assert_eq!(
            cx.session
                .doc()
                .entity(id)
                .expect("entity")
                .components
                .len(),
            expected
        );
        for _ in 0..expected {
            assert!(cx.session.undo().is_some());
        }
        assert!(cx
            .session
            .doc()
            .entity(id)
            .expect("entity")
            .components
            .is_empty());
    }

    #[test]
    fn custom_component_path_change_is_one_undo_step() {
        let mut session = Session::new(SceneDoc::new("Test"));
        let id = session.edit("add", |doc| {
            let id = doc.add_entity("Player", None);
            doc.add_component(
                id,
                ComponentData::Custom(CustomComponent {
                    type_path: "game::Health".into(),
                    fields: Vec::new(),
                }),
            );
            id
        });
        let assets = AssetIndex::default();
        let mut textures = TextureCache::new();
        let mut ui_state = UiState::default();
        let mut toasts = Toasts::new();
        let mut export = ExportState::default();
        let mut cx = editor_context(
            &mut session,
            &assets,
            &mut textures,
            &mut ui_state,
            &mut toasts,
            &mut export,
        );

        apply_custom_component(
            &mut cx,
            id,
            "custom:game::Health",
            CustomComponent {
                type_path: "game::Mana".into(),
                fields: Vec::new(),
            },
        );
        let node = cx.session.doc().entity(id).expect("entity");
        assert!(node.has_component("custom:game::Mana"));
        assert!(!node.has_component("custom:game::Health"));
        assert_eq!(node.components.len(), 1);
        assert_eq!(cx.session.undo_label(), Some("Edit custom component"));
        cx.session.undo();
        let node = cx.session.doc().entity(id).expect("entity");
        assert!(node.has_component("custom:game::Health"));
        assert_eq!(node.components.len(), 1);
    }

    #[test]
    fn demo_project_images_feed_the_sprite_picker() {
        // The demo project is committed (A05); the inspector passes exactly the
        // index's image paths to `widgets::asset_picker`.
        let assets_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/demo-project/assets");
        let assets = AssetIndex::scan(&assets_dir);
        assert!(assets.error.is_none(), "{:?}", assets.error);
        let mut session = Session::new(samples::platformer_demo());
        let mut textures = TextureCache::new();
        let mut ui_state = UiState::default();
        let mut toasts = Toasts::new();
        let mut export = ExportState::default();
        let cx = editor_context(
            &mut session,
            &assets,
            &mut textures,
            &mut ui_state,
            &mut toasts,
            &mut export,
        );
        let images = cx.image_assets();
        for expected in [
            "textures/background.png",
            "textures/player.png",
            "textures/hat.png",
        ] {
            assert!(
                images.iter().any(|path| path == expected),
                "missing {expected} in {images:?}"
            );
        }
    }

    #[test]
    fn renders_scene_card_headlessly() {
        let shapes = render_inspector(samples::starter_2d(), None);
        assert!(shapes > 0, "the scene inspector rendered no shapes");
    }

    #[test]
    fn renders_every_component_card_headlessly() {
        let (doc, id) = all_components_doc();
        let shapes = render_inspector(doc, Some(id));
        assert!(shapes > 0, "the entity inspector rendered no shapes");
    }

    #[test]
    fn renders_multi_selection_headlessly() {
        let doc = samples::platformer_demo();
        let ids: Vec<EntityId> = doc.depth_first_ids();
        assert!(ids.len() >= 2);
        let ctx = egui::Context::default();
        let mut session = Session::new(doc);
        let assets = AssetIndex::default();
        let mut textures = TextureCache::new();
        let mut ui_state = UiState::default();
        ui_state
            .selection
            .select_many(ids.iter().copied(), Some(ids[0]));
        let mut toasts = Toasts::new();
        let mut export = ExportState::default();
        let mut state = InspectorPanelState::default();
        let mut cx = editor_context(
            &mut session,
            &assets,
            &mut textures,
            &mut ui_state,
            &mut toasts,
            &mut export,
        );
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1440.0, 900.0),
            )),
            ..Default::default()
        };
        let output = ctx.run(raw, |ctx| {
            let actions = show(ctx, &mut cx, &mut state);
            assert!(actions.is_empty());
        });
        assert!(output.shapes.len() > 0);
    }
}
