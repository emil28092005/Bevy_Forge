//! Bottom asset drawer with thumbnails, filtering, drag-to-viewport and
//! one-click placement of images and meshes.
//!
//! Thumbnails are only decoded for the cards that are actually visible; the
//! panel asks [`TextureCache`] for a preview and falls back to a checkerboard
//! placeholder plus an explanatory tooltip when a file cannot be read.
//!
//! Double-click behaviour:
//!
//! * Images: set (or add) the `Sprite` image of the selected entity. With no
//!   selection a new sprite entity is created at the cursor / origin.
//! * Meshes (`.gltf`/`.glb`): set (or add) a `Mesh3d` pointing at the asset with
//!   the default material. With no selection a new entity is created at the
//!   origin, because the 3D cursor is only a screen-space hint.
//!
//! Everything else can be dragged onto a viewport but has no one-click
//! placement. All scene mutations go through [`Session::edit`](bevy_forge_core::Session::edit).

use std::path::{Path, PathBuf};

use bevy_forge_core::{
    AssetIndex, AssetKind, Color, ComponentData, EntityId, MaterialData, Mesh3dData, MeshSource,
    Project, SceneDoc, SpriteData, Vec2, Vec3,
};

use crate::action::Action;
use crate::state::{AssetDragPayload, EditorContext};
use crate::texture_cache::TextureCache;
use crate::{theme, widgets};

const DEFAULT_PANEL_HEIGHT: f32 = 240.0;
const MIN_PANEL_HEIGHT: f32 = 150.0;
const MAX_PANEL_HEIGHT: f32 = 420.0;
const MIN_THUMB_SIZE: f32 = 40.0;
const MAX_THUMB_SIZE: f32 = 128.0;
/// Height reserved at the bottom of the drawer for the footer hint.
const FOOTER_HEIGHT: f32 = 22.0;
/// Gap between the scrollable body and the footer hint.
const FOOTER_GAP: f32 = 6.0;

#[derive(Clone, Debug)]
pub struct AssetsPanelState {
    pub thumb_size: f32,
    pub selected: Option<String>,
    pub open: bool,
}

impl Default for AssetsPanelState {
    fn default() -> Self {
        Self {
            thumb_size: 64.0,
            selected: None,
            open: true,
        }
    }
}

pub fn show(
    ctx: &egui::Context,
    cx: &mut EditorContext<'_>,
    state: &mut AssetsPanelState,
) -> Vec<Action> {
    if !cx.ui.show_assets {
        return Vec::new();
    }
    // Drop a selection that refers to an asset which no longer exists.
    if state
        .selected
        .as_deref()
        .is_some_and(|path| cx.assets.find(path).is_none())
    {
        state.selected = None;
    }

    let mut actions = Vec::new();
    // Adapt the drawer to the window so it does not eat most of a 640 px-tall
    // window. Side panels are now outside this drawer, so its height only
    // affects the central viewport column.
    let screen_height = ctx.screen_rect().height();
    let default_height = (screen_height * 0.22).clamp(MIN_PANEL_HEIGHT, DEFAULT_PANEL_HEIGHT);
    let max_height = (screen_height * 0.34).clamp(MIN_PANEL_HEIGHT, MAX_PANEL_HEIGHT);
    egui::TopBottomPanel::bottom("assets_panel")
        .resizable(true)
        .default_height(default_height)
        .height_range(MIN_PANEL_HEIGHT..=max_height)
        .show(ctx, |ui| {
            show_header(ui, cx, state, &mut actions);
            ui.separator();

            // Pin the footer to the bottom of the drawer and let the body fill
            // the space in between. Sizing the body from `available_height`
            // would let the content grow the panel every frame instead.
            let remaining = ui.available_rect_before_wrap();
            let footer_rect = egui::Rect::from_min_max(
                egui::pos2(remaining.min.x, remaining.max.y - FOOTER_HEIGHT),
                remaining.max,
            );
            let body_bottom = (footer_rect.min.y - FOOTER_GAP).max(remaining.min.y + 48.0);
            let body_rect =
                egui::Rect::from_min_max(remaining.min, egui::pos2(remaining.max.x, body_bottom));
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(body_rect)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
                |ui| show_body(ui, cx, state, &mut actions),
            );
            if footer_rect.min.y > body_rect.max.y {
                ui.painter().hline(
                    remaining.x_range(),
                    footer_rect.min.y - FOOTER_GAP * 0.5,
                    ui.visuals().widgets.noninteractive.bg_stroke,
                );
            }
            ui.scope_builder(
                egui::UiBuilder::new()
                    .max_rect(footer_rect)
                    .layout(egui::Layout::top_down(egui::Align::Min)),
                |ui| show_footer(ui, cx, state),
            );
            // Consume the whole remaining area so the panel never claims extra
            // height from overflowing content.
            ui.advance_cursor_after_rect(remaining);
        });
    actions
}

// ---------------------------------------------------------------------------
// Header: title, counts, refresh, thumbnail size, search and kind filter
// ---------------------------------------------------------------------------

fn show_header(
    ui: &mut egui::Ui,
    cx: &mut EditorContext<'_>,
    state: &mut AssetsPanelState,
    actions: &mut Vec<Action>,
) {
    let total = cx.assets.len();
    let visible = matching_count(&cx.assets, &cx.ui.asset_search, cx.ui.asset_filter);
    ui.horizontal(|ui| {
        ui.add_space(2.0);
        ui.label(egui::RichText::new("Assets").strong().size(14.0));
        let count = if visible == total {
            format!("{total} {}", if total == 1 { "file" } else { "files" })
        } else {
            format!("{visible} of {total}")
        };
        ui.label(theme::hint(count));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let refresh = ui
                .button("Refresh")
                .on_hover_text("Rescan the project's assets folder");
            if refresh.clicked() {
                actions.push(Action::ReloadAssets);
            }
            ui.spacing_mut().slider_width = 96.0;
            ui.add(
                egui::Slider::new(&mut state.thumb_size, MIN_THUMB_SIZE..=MAX_THUMB_SIZE)
                    .show_value(false)
                    .fixed_decimals(0),
            )
            .on_hover_text("Thumbnail size");
            ui.label(theme::hint("Size"));
        });
    });

    ui.horizontal(|ui| {
        ui.add_space(2.0);
        ui.add(
            egui::TextEdit::singleline(&mut cx.ui.asset_search)
                .hint_text("Search assets…")
                .desired_width(230.0)
                .margin(egui::Margin::symmetric(6, 3)),
        );
        if !cx.ui.asset_search.is_empty()
            && widgets::icon_button(ui, "✕", "Clear the search filter").clicked()
        {
            cx.ui.asset_search.clear();
        }
        show_kind_filter(ui, cx);
        ui.label(theme::hint(
            "Double-click an image or mesh to place it in the scene",
        ));
    });
}

fn show_kind_filter(ui: &mut egui::Ui, cx: &mut EditorContext<'_>) {
    let counts: Vec<(AssetKind, usize)> = AssetKind::all()
        .into_iter()
        .map(|kind| (kind, cx.assets.by_kind(kind).len()))
        .collect();
    let selected_text = cx
        .ui
        .asset_filter
        .map(AssetKind::label)
        .unwrap_or("All kinds");
    egui::ComboBox::from_id_salt("assets_kind_filter")
        .selected_text(selected_text)
        .width(130.0)
        .show_ui(ui, |ui| {
            if ui
                .selectable_label(
                    cx.ui.asset_filter.is_none(),
                    format!("All kinds ({})", cx.assets.len()),
                )
                .clicked()
            {
                cx.ui.asset_filter = None;
            }
            for (kind, count) in counts {
                let selected = cx.ui.asset_filter == Some(kind);
                if ui
                    .selectable_label(selected, format!("{} ({count})", kind.label()))
                    .clicked()
                {
                    cx.ui.asset_filter = Some(kind);
                }
            }
        });
}

// ---------------------------------------------------------------------------
// Body: cards, empty states, index errors
// ---------------------------------------------------------------------------

fn show_body(
    ui: &mut egui::Ui,
    cx: &mut EditorContext<'_>,
    state: &mut AssetsPanelState,
    actions: &mut Vec<Action>,
) {
    if let Some(error) = cx.assets.error.clone() {
        ui.horizontal_wrapped(|ui| {
            ui.label(egui::RichText::new("⚠").color(theme::WARNING).size(12.0));
            ui.label(egui::RichText::new(error).color(theme::WARNING).size(12.0));
        });
    }

    match cx.project {
        None => show_no_project(ui, actions),
        Some(project) if cx.assets.is_empty() => show_empty_project(ui, project, actions),
        Some(_) => {
            let cards = collect_cards(&cx.assets, &cx.ui.asset_search, cx.ui.asset_filter);
            if cards.is_empty() {
                show_no_matches(ui, cx);
                return;
            }
            show_card_grid(ui, cx, state, &cards);
        }
    }
}

fn show_no_project(ui: &mut egui::Ui, actions: &mut Vec<Action>) {
    ui.vertical_centered(|ui| {
        ui.add_space(10.0);
        ui.label(
            egui::RichText::new("Open a Bevy project to browse assets")
                .color(theme::MUTED)
                .size(13.5),
        );
        ui.label(theme::hint(
            "Textures, meshes, audio and fonts will appear here.",
        ));
        ui.add_space(4.0);
        if ui.add(widgets::primary_button("Open project…")).clicked() {
            actions.push(Action::OpenProjectDialog);
        }
    });
}

fn show_empty_project(ui: &mut egui::Ui, project: &Project, actions: &mut Vec<Action>) {
    ui.vertical_centered(|ui| {
        ui.add_space(8.0);
        ui.label(
            egui::RichText::new("No assets found")
                .color(theme::MUTED)
                .size(13.0),
        );
        ui.label(
            egui::RichText::new(project.assets_dir.display().to_string())
                .monospace()
                .color(theme::FAINT)
                .size(11.0),
        );
        ui.label(theme::hint("Add files to the assets folder, then rescan."));
        if ui
            .button("Refresh")
            .on_hover_text("Rescan the assets folder")
            .clicked()
        {
            actions.push(Action::ReloadAssets);
        }
    });
}

fn show_no_matches(ui: &mut egui::Ui, cx: &mut EditorContext<'_>) {
    ui.vertical_centered(|ui| {
        ui.add_space(8.0);
        ui.label(
            egui::RichText::new("No assets match the current filters")
                .color(theme::MUTED)
                .size(13.0),
        );
        let mut hints: Vec<String> = Vec::new();
        let search = cx.ui.asset_search.trim();
        if !search.is_empty() {
            hints.push(format!("search “{search}”"));
        }
        if let Some(kind) = cx.ui.asset_filter {
            hints.push(format!("kind {}", kind.label()));
        }
        ui.label(theme::hint(if hints.is_empty() {
            "Try another search or kind filter.".to_string()
        } else {
            format!("No match for {}.", hints.join(" + "))
        }));
        if ui.button("Clear filters").clicked() {
            cx.ui.asset_search.clear();
            cx.ui.asset_filter = None;
        }
    });
}

fn show_card_grid(
    ui: &mut egui::Ui,
    cx: &mut EditorContext<'_>,
    state: &mut AssetsPanelState,
    cards: &[AssetCard],
) {
    egui::ScrollArea::vertical()
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let spacing = 8.0;
            let card_width = state.thumb_size + 16.0;
            let columns = (((ui.available_width() + spacing) / (card_width + spacing)).floor()
                as usize)
                .max(1);
            egui::Grid::new("assets_grid")
                .num_columns(columns)
                .spacing(egui::vec2(spacing, spacing))
                .show(ui, |ui| {
                    for (index, card) in cards.iter().enumerate() {
                        let selected = state.selected.as_deref() == Some(card.path.as_str());
                        let interaction = draw_card(
                            ui,
                            card,
                            selected,
                            state.thumb_size,
                            cx.textures,
                            cx.project,
                        );
                        if interaction.clicked || interaction.double_clicked {
                            state.selected = Some(card.path.clone());
                        }
                        if interaction.double_clicked {
                            activate_asset(cx, state, card);
                        }
                        if (index + 1) % columns == 0 {
                            ui.end_row();
                        }
                    }
                });
        });
}

// ---------------------------------------------------------------------------
// Card drawing
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct CardInteraction {
    clicked: bool,
    double_clicked: bool,
}

fn draw_card(
    ui: &mut egui::Ui,
    card: &AssetCard,
    selected: bool,
    thumb_size: f32,
    textures: &mut TextureCache,
    project: Option<&Project>,
) -> CardInteraction {
    ui.push_id(("forge_asset_card", card.path.as_str()), |ui| {
        draw_card_inner(ui, card, selected, thumb_size, textures, project)
    })
    .inner
}

fn draw_card_inner(
    ui: &mut egui::Ui,
    card: &AssetCard,
    selected: bool,
    thumb_size: f32,
    textures: &mut TextureCache,
    project: Option<&Project>,
) -> CardInteraction {
    let card_width = thumb_size + 16.0;
    let card_height = thumb_size + 34.0;
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(card_width, card_height),
        egui::Sense::click_and_drag(),
    );
    let response = response.on_hover_cursor(egui::CursorIcon::Grab);
    let hovered = response.hovered();
    let painter = ui.painter().clone();

    let fill = if selected {
        theme::ELEVATED
    } else if hovered {
        theme::PANEL_ALT
    } else {
        theme::PANEL
    };
    painter.rect_filled(rect, 6.0, fill);
    let stroke = if selected {
        egui::Stroke::new(2.0_f32, theme::SELECTION)
    } else if hovered {
        egui::Stroke::new(1.0_f32, theme::ACCENT_DIM)
    } else {
        egui::Stroke::new(1.0_f32, theme::BORDER)
    };
    painter.rect_stroke(rect, 6.0, stroke, egui::StrokeKind::Inside);

    let thumb_rect = egui::Rect::from_min_size(
        rect.min + egui::vec2(8.0, 8.0),
        egui::vec2(thumb_size, thumb_size),
    );
    let thumb_inner = thumb_rect.shrink(1.0);
    let thumb_painter = painter.with_clip_rect(thumb_inner);
    let mut preview_error: Option<String> = None;

    if card.kind == AssetKind::Image {
        let abs_path = project
            .map(|project| project.resolve_asset(&card.path))
            .unwrap_or_else(|| card.abs_path.clone());
        let preview = match textures.get_or_load(ui.ctx(), &abs_path) {
            Some(cached) => Some((cached.texture.id(), cached.size)),
            None => {
                preview_error = textures.error_for(&abs_path).map(str::to_owned);
                None
            }
        };
        paint_checkerboard(&thumb_painter, thumb_inner, 10.0);
        match preview {
            Some((texture_id, source_size)) => {
                thumb_painter.image(
                    texture_id,
                    fit_rect(thumb_inner, source_size),
                    egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                    egui::Color32::WHITE,
                );
            }
            None => {
                thumb_painter.text(
                    thumb_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "Preview\nunavailable",
                    egui::FontId::proportional(9.5),
                    theme::ERROR,
                );
            }
        }
    } else {
        painter.rect_filled(thumb_rect, 4.0, theme::BG);
        painter.text(
            thumb_rect.center() - egui::vec2(0.0, 6.0),
            egui::Align2::CENTER_CENTER,
            kind_badge(&card.path),
            egui::FontId::monospace((thumb_size * 0.22).max(11.0)),
            theme::ACCENT,
        );
        painter.text(
            thumb_rect.center() + egui::vec2(0.0, thumb_size * 0.22),
            egui::Align2::CENTER_CENTER,
            card.kind.label(),
            egui::FontId::proportional(9.5),
            theme::FAINT,
        );
    }

    let max_chars = (((card_width - 12.0) / 6.2).floor() as usize).max(4);
    painter.text(
        egui::pos2(rect.center().x, thumb_rect.max.y + 15.0),
        egui::Align2::CENTER_CENTER,
        truncate_chars(&card.file_name, max_chars),
        egui::FontId::proportional(11.0),
        if selected { theme::TEXT } else { theme::MUTED },
    );

    let mut tooltip = format!(
        "{}\n{} · {}",
        card.path,
        card.kind.label(),
        human_size(card.size_bytes)
    );
    if let Some(error) = &preview_error {
        tooltip.push_str(&format!("\n\nPreview error: {error}"));
    }
    match card.kind {
        AssetKind::Image => {
            tooltip.push_str("\nDouble-click to assign or create a sprite · drag onto a viewport")
        }
        AssetKind::Mesh => {
            tooltip.push_str("\nDouble-click to place a mesh · drag onto a viewport")
        }
        _ => tooltip.push_str("\nDrag onto a viewport to use this asset"),
    }
    response.clone().on_hover_text(tooltip);

    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Button, true, selected, card.path.as_str())
    });

    // Dragging starts a payload consumed by the 2D/3D viewports.
    response.dnd_set_drag_payload(AssetDragPayload {
        path: card.path.clone(),
    });
    if response.dragged() {
        paint_drag_preview(ui.ctx(), card);
    }

    CardInteraction {
        clicked: response.clicked(),
        double_clicked: response.double_clicked(),
    }
}

fn paint_drag_preview(ctx: &egui::Context, card: &AssetCard) {
    let Some(pointer) = ctx.pointer_interact_pos() else {
        return;
    };
    let layer = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        egui::Id::new(("forge_asset_drag_preview", card.path.as_str())),
    ));
    let text = format!(
        "{}  {}",
        kind_badge(&card.path),
        truncate_chars(&card.file_name, 32)
    );
    let galley = layer.layout_no_wrap(text, egui::FontId::proportional(12.0), theme::TEXT);
    let padding = egui::vec2(8.0, 5.0);
    let origin = pointer + egui::vec2(16.0, 12.0);
    let background = egui::Rect::from_min_size(origin - padding, galley.size() + padding * 2.0);
    layer.rect_filled(background, 5.0, theme::ELEVATED);
    layer.rect_stroke(
        background,
        5.0,
        egui::Stroke::new(1.0_f32, theme::ACCENT),
        egui::StrokeKind::Inside,
    );
    layer.galley(origin, galley, theme::TEXT);
}

fn paint_checkerboard(painter: &egui::Painter, rect: egui::Rect, cell: f32) {
    let cell = cell.max(4.0);
    let mut y = rect.min.y;
    let mut row = 0;
    while y < rect.max.y {
        let mut x = rect.min.x;
        let mut column = 0;
        while x < rect.max.x {
            let cell_rect = egui::Rect::from_min_max(
                egui::pos2(x, y),
                egui::pos2((x + cell).min(rect.max.x), (y + cell).min(rect.max.y)),
            );
            let color = if (row + column) % 2 == 0 {
                theme::PANEL_ALT
            } else {
                theme::BG
            };
            painter.rect_filled(cell_rect, 0.0, color);
            x += cell;
            column += 1;
        }
        y += cell;
        row += 1;
    }
}

// ---------------------------------------------------------------------------
// Double-click placement
// ---------------------------------------------------------------------------

fn activate_asset(cx: &mut EditorContext<'_>, state: &mut AssetsPanelState, card: &AssetCard) {
    match card.kind {
        AssetKind::Image => activate_image(cx, state, card),
        AssetKind::Mesh => activate_mesh(cx, state, card),
        _ => {
            cx.ui.status = format!(
                "`{}` is a {} asset; only images and meshes can be placed from the browser",
                card.path,
                card.kind.label()
            );
            cx.toasts.info(format!(
                "{} assets cannot be placed directly",
                card.kind.label()
            ));
        }
    }
}

fn activate_image(cx: &mut EditorContext<'_>, state: &mut AssetsPanelState, card: &AssetCard) {
    let selected = current_selection(cx);
    if let Some(id) = selected {
        let outcome = cx.session.edit("Set sprite image", |doc| {
            assign_sprite_image(doc, id, &card.path)
        });
        if outcome != AssignOutcome::Missing {
            let name = entity_name(cx, id);
            let verb = if outcome == AssignOutcome::Updated {
                "Updated"
            } else {
                "Added a Sprite to"
            };
            cx.ui.status = format!("{verb} “{name}” · {}", card.path);
            cx.toasts
                .success(format!("{verb} “{name}” → {}", card.path));
            state.selected = Some(card.path.clone());
            return;
        }
    }

    let stem = asset_stem(&card.path);
    let position = cx.ui.cursor_world.unwrap_or(Vec2::ZERO);
    let (id, name) = cx.session.edit("Add sprite", |doc| {
        spawn_sprite_for_asset(doc, &card.path, &stem, position)
    });
    cx.ui.selection.select_only(id);
    cx.ui.status = format!("Added sprite “{name}” · {}", card.path);
    cx.toasts.success(format!("Added sprite “{name}”"));
    state.selected = Some(card.path.clone());
}

fn activate_mesh(cx: &mut EditorContext<'_>, state: &mut AssetsPanelState, card: &AssetCard) {
    let selected = current_selection(cx);
    if let Some(id) = selected {
        let outcome = cx.session.edit("Set mesh asset", |doc| {
            assign_mesh_asset(doc, id, &card.path)
        });
        if outcome != AssignOutcome::Missing {
            let name = entity_name(cx, id);
            let verb = if outcome == AssignOutcome::Updated {
                "Updated"
            } else {
                "Added a Mesh3d to"
            };
            cx.ui.status = format!("{verb} “{name}” · {}", card.path);
            cx.toasts
                .success(format!("{verb} “{name}” → {}", card.path));
            state.selected = Some(card.path.clone());
            return;
        }
    }

    let stem = asset_stem(&card.path);
    let (id, name) = cx.session.edit("Add mesh", |doc| {
        spawn_mesh_for_asset(doc, &card.path, &stem)
    });
    cx.ui.selection.select_only(id);
    cx.ui.status = format!("Added Mesh3d “{name}” · {}", card.path);
    cx.toasts.success(format!("Added Mesh3d “{name}”"));
    state.selected = Some(card.path.clone());
}

/// The primary selection, if that entity still exists. A stale selection is
/// cleared so the next double-click creates a fresh entity.
fn current_selection(cx: &mut EditorContext<'_>) -> Option<EntityId> {
    let stale = cx
        .ui
        .selection
        .primary()
        .is_some_and(|id| cx.session.doc().entity(id).is_none());
    if stale {
        cx.ui.selection.clear();
    }
    cx.ui.selection.primary()
}

fn entity_name(cx: &EditorContext<'_>, id: EntityId) -> String {
    cx.session
        .doc()
        .entity(id)
        .map(|node| node.name.clone())
        .unwrap_or_else(|| format!("#{id}"))
}

// ---------------------------------------------------------------------------
// Pure scene helpers (unit tested without an egui context)
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AssignOutcome {
    /// An existing component was updated.
    Updated,
    /// A new component was added to an existing entity.
    Added,
    /// The entity disappeared between selection and edit.
    Missing,
}

fn assign_sprite_image(doc: &mut SceneDoc, id: EntityId, asset_path: &str) -> AssignOutcome {
    if doc.entity(id).is_none() {
        return AssignOutcome::Missing;
    }
    if doc
        .entity(id)
        .is_some_and(|node| node.has_component("sprite"))
    {
        if let Some(ComponentData::Sprite(sprite)) = doc
            .entity_mut(id)
            .and_then(|node| node.component_mut("sprite"))
        {
            sprite.image = Some(asset_path.to_string());
            return AssignOutcome::Updated;
        }
        return AssignOutcome::Missing;
    }
    let sprite = ComponentData::Sprite(SpriteData {
        image: Some(asset_path.to_string()),
        color: Color::WHITE,
        ..Default::default()
    });
    if doc.add_component(id, sprite) {
        AssignOutcome::Added
    } else {
        AssignOutcome::Missing
    }
}

fn spawn_sprite_for_asset(
    doc: &mut SceneDoc,
    asset_path: &str,
    name_hint: &str,
    position: Vec2,
) -> (EntityId, String) {
    let name = unique_entity_name(doc, name_hint, "Sprite");
    let id = doc.add_entity(name.clone(), None);
    if let Some(node) = doc.entity_mut(id) {
        node.transform.translation = Vec3::new(position.x, position.y, 0.0);
    }
    doc.add_component(
        id,
        ComponentData::Sprite(SpriteData {
            image: Some(asset_path.to_string()),
            color: Color::WHITE,
            ..Default::default()
        }),
    );
    (id, name)
}

fn assign_mesh_asset(doc: &mut SceneDoc, id: EntityId, asset_path: &str) -> AssignOutcome {
    if doc.entity(id).is_none() {
        return AssignOutcome::Missing;
    }
    if doc
        .entity(id)
        .is_some_and(|node| node.has_component("mesh3d"))
    {
        if let Some(ComponentData::Mesh3d(mesh)) = doc
            .entity_mut(id)
            .and_then(|node| node.component_mut("mesh3d"))
        {
            // Keep the authored material; only swap the mesh source.
            mesh.mesh = MeshSource::Asset(asset_path.to_string());
            return AssignOutcome::Updated;
        }
        return AssignOutcome::Missing;
    }
    let mesh = ComponentData::Mesh3d(Mesh3dData {
        mesh: MeshSource::Asset(asset_path.to_string()),
        material: MaterialData::default(),
    });
    if doc.add_component(id, mesh) {
        AssignOutcome::Added
    } else {
        AssignOutcome::Missing
    }
}

fn spawn_mesh_for_asset(
    doc: &mut SceneDoc,
    asset_path: &str,
    name_hint: &str,
) -> (EntityId, String) {
    let name = unique_entity_name(doc, name_hint, "Mesh");
    let id = doc.add_entity(name.clone(), None);
    doc.add_component(
        id,
        ComponentData::Mesh3d(Mesh3dData {
            mesh: MeshSource::Asset(asset_path.to_string()),
            material: MaterialData::default(),
        }),
    );
    (id, name)
}

/// `base`, `base 2`, `base 3`, ... skipping names that are already in the scene.
fn unique_entity_name(doc: &SceneDoc, base: &str, fallback: &str) -> String {
    let trimmed = base.trim();
    let base = if trimmed.is_empty() {
        fallback
    } else {
        trimmed
    };
    if doc.find_by_name(base).is_none() {
        return base.to_string();
    }
    for suffix in 2..=9999 {
        let candidate = format!("{base} {suffix}");
        if doc.find_by_name(&candidate).is_none() {
            return candidate;
        }
    }
    format!("{base} {}", doc.entities.len() + 1)
}

/// File stem of an asset path (which always uses `/` separators).
fn asset_stem(path: &str) -> String {
    let file = path.rsplit('/').next().unwrap_or(path);
    let stem = Path::new(file)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or(file);
    let trimmed = stem.trim();
    if trimmed.is_empty() {
        file.trim().to_string()
    } else {
        trimmed.to_string()
    }
}

/// Short uppercase extension badge for non-image cards and drag previews.
fn kind_badge(path: &str) -> String {
    let file = path.rsplit('/').next().unwrap_or(path);
    Path::new(file)
        .extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| {
            let badge: String = extension.chars().take(5).collect();
            let badge = badge.to_ascii_uppercase();
            if badge.is_empty() {
                "FILE".to_string()
            } else {
                badge
            }
        })
        .unwrap_or_else(|| "FILE".to_string())
}

fn human_size(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let value = bytes as f64;
    if value < KB {
        format!("{bytes} B")
    } else if value < KB * KB {
        format!("{:.1} KB", value / KB)
    } else {
        format!("{:.1} MB", value / (KB * KB))
    }
}

/// Fit `source`'s aspect ratio inside `container`, centered.
fn fit_rect(container: egui::Rect, source: [usize; 2]) -> egui::Rect {
    if container.width() <= 0.0 || container.height() <= 0.0 {
        return container;
    }
    let source_width = source[0].max(1) as f32;
    let source_height = source[1].max(1) as f32;
    let scale = (container.width() / source_width).min(container.height() / source_height);
    egui::Rect::from_center_size(
        container.center(),
        egui::vec2(source_width * scale, source_height * scale),
    )
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let max_chars = max_chars.max(1);
    if text.chars().count() <= max_chars {
        text.to_string()
    } else {
        let mut truncated: String = text.chars().take(max_chars.saturating_sub(1)).collect();
        truncated.push('…');
        truncated
    }
}

// ---------------------------------------------------------------------------
// Filtering helpers
// ---------------------------------------------------------------------------

/// Index entry plus the values the card needs, owned so drawing never holds a
/// borrow of [`AssetIndex`] while mutating the session or texture cache.
#[derive(Clone, Debug, PartialEq, Eq)]
struct AssetCard {
    path: String,
    abs_path: PathBuf,
    kind: AssetKind,
    file_name: String,
    size_bytes: u64,
}

fn matches_kind(entry: &bevy_forge_core::AssetEntry, kind: Option<AssetKind>) -> bool {
    kind.map_or(true, |kind| entry.kind == kind)
}

fn matching_count(assets: &AssetIndex, query: &str, kind: Option<AssetKind>) -> usize {
    assets
        .search(query)
        .into_iter()
        .filter(|entry| matches_kind(entry, kind))
        .count()
}

fn collect_cards(assets: &AssetIndex, query: &str, kind: Option<AssetKind>) -> Vec<AssetCard> {
    assets
        .search(query)
        .into_iter()
        .filter(|entry| matches_kind(entry, kind))
        .map(|entry| AssetCard {
            path: entry.path.clone(),
            abs_path: entry.abs_path.clone(),
            kind: entry.kind,
            file_name: entry.file_name().to_string(),
            size_bytes: entry.size_bytes,
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Footer
// ---------------------------------------------------------------------------

fn show_footer(ui: &mut egui::Ui, cx: &EditorContext<'_>, state: &AssetsPanelState) {
    ui.horizontal(|ui| {
        ui.add_space(2.0);
        ui.label(theme::hint(
            "Drag onto the viewport to place · double-click to assign",
        ));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if let Some(selected) = &state.selected {
                ui.label(theme::hint(format!("Selected · {selected}")));
            }
            if let Some(project) = cx.project {
                let label = match project.assets_dir.strip_prefix(&project.root) {
                    Ok(relative) if relative == Path::new("assets") => "assets/".to_string(),
                    Ok(relative) if relative.as_os_str().is_empty() => "project root".to_string(),
                    Ok(relative) => format!("{}/", relative.display()),
                    Err(_) => project.assets_dir.display().to_string(),
                };
                ui.label(theme::hint(label));
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{ExportState, UiState};
    use crate::toast::Toasts;
    use bevy_forge_core::Session;
    use image::{Rgba, RgbaImage};
    use std::fs;

    fn touch(root: &Path, relative: &str) -> PathBuf {
        let path = root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create asset directory");
        }
        fs::write(&path, b"x").expect("write placeholder asset");
        path
    }

    fn write_png(path: &Path, width: u32, height: u32) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create texture directory");
        }
        RgbaImage::from_pixel(width, height, Rgba([12, 34, 56, 255]))
            .save(path)
            .expect("write test PNG");
    }

    fn test_project(root: &Path) -> Project {
        fs::write(
            root.join("Cargo.toml"),
            "[package]\nname = \"demo\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nbevy = \"0.20\"\n",
        )
        .expect("write manifest");
        fs::create_dir_all(root.join("assets/textures")).expect("create assets dir");
        Project::open(root).expect("project opens")
    }

    fn paths(cards: &[AssetCard]) -> Vec<&str> {
        cards.iter().map(|card| card.path.as_str()).collect()
    }

    #[test]
    fn cards_filter_by_search_and_kind() {
        let temp = tempfile::tempdir().expect("tempdir");
        let assets = temp.path().join("assets");
        touch(&assets, "textures/Hero.PNG");
        touch(&assets, "textures/coin.png");
        touch(&assets, "audio/loop.ogg");
        touch(&assets, "models/robot.glb");
        let index = AssetIndex::scan(&assets);

        assert_eq!(
            paths(&collect_cards(&index, "", None)),
            vec![
                "audio/loop.ogg",
                "models/robot.glb",
                "textures/Hero.PNG",
                "textures/coin.png",
            ]
        );
        assert_eq!(
            paths(&collect_cards(&index, "", Some(AssetKind::Image))),
            vec!["textures/Hero.PNG", "textures/coin.png"]
        );
        assert_eq!(
            paths(&collect_cards(&index, "HERO", None)),
            vec!["textures/Hero.PNG"]
        );
        assert_eq!(
            paths(&collect_cards(&index, "png", Some(AssetKind::Image))),
            vec!["textures/Hero.PNG", "textures/coin.png"]
        );
        assert!(collect_cards(&index, "missing", None).is_empty());
        assert!(collect_cards(&index, "", Some(AssetKind::Audio)).len() == 1);
        assert_eq!(
            matching_count(&index, "png", Some(AssetKind::Image)),
            collect_cards(&index, "png", Some(AssetKind::Image)).len()
        );
        assert_eq!(matching_count(&index, "", None), index.len());
    }

    #[test]
    fn card_names_come_from_the_file_stem() {
        let temp = tempfile::tempdir().expect("tempdir");
        let assets = temp.path().join("assets");
        touch(&assets, "textures/player one.png");
        touch(&assets, "models/robot.glb");
        let index = AssetIndex::scan(&assets);
        let cards = collect_cards(&index, "", None);
        // The asset index is sorted by path: models/... before textures/...
        assert_eq!(cards[0].file_name, "robot.glb");
        assert_eq!(cards[1].file_name, "player one.png");
        assert_eq!(asset_stem("textures/player one.png"), "player one");
        assert_eq!(asset_stem("models/robot.glb"), "robot");
        assert_eq!(asset_stem("no-extension"), "no-extension");
    }

    #[test]
    fn entity_names_are_unique_and_non_empty() {
        let mut doc = SceneDoc::new("test");
        doc.add_entity("player", None);
        doc.add_entity("player 2", None);
        assert_eq!(unique_entity_name(&doc, "player", "Sprite"), "player 3");
        assert_eq!(unique_entity_name(&doc, "  ", "Sprite"), "Sprite");
        assert_eq!(unique_entity_name(&doc, "", "Mesh"), "Mesh");
        doc.add_entity("Sprite", None);
        assert_eq!(unique_entity_name(&doc, "   ", "Sprite"), "Sprite 2");
    }

    #[test]
    fn spawning_a_sprite_sets_image_color_position_and_name() {
        let mut doc = SceneDoc::new("test");
        let (id, name) =
            spawn_sprite_for_asset(&mut doc, "textures/hero.png", "hero", Vec2::new(3.0, -2.0));
        assert_eq!(name, "hero");
        assert_eq!(doc.roots, vec![id]);
        let node = doc.entity(id).expect("sprite entity exists");
        assert_eq!(node.transform.translation, Vec3::new(3.0, -2.0, 0.0));
        match node.component("sprite") {
            Some(ComponentData::Sprite(sprite)) => {
                assert_eq!(sprite.image.as_deref(), Some("textures/hero.png"));
                assert_eq!(sprite.color, Color::WHITE);
                assert_eq!(sprite.custom_size, None);
            }
            other => panic!("expected a Sprite component, got {other:?}"),
        }
        assert!(doc.check_integrity().is_empty());

        let (_, second_name) =
            spawn_sprite_for_asset(&mut doc, "textures/hero.png", "hero", Vec2::ZERO);
        assert_eq!(second_name, "hero 2");
    }

    #[test]
    fn assigning_a_sprite_adds_then_updates() {
        let mut doc = SceneDoc::new("test");
        let id = doc.add_entity("target", None);

        assert_eq!(
            assign_sprite_image(&mut doc, id, "textures/a.png"),
            AssignOutcome::Added
        );
        match doc
            .entity(id)
            .and_then(|node| node.component("sprite"))
            .expect("sprite was added")
        {
            ComponentData::Sprite(sprite) => {
                assert_eq!(sprite.image.as_deref(), Some("textures/a.png"));
            }
            other => panic!("expected Sprite, got {other:?}"),
        }

        assert_eq!(
            assign_sprite_image(&mut doc, id, "textures/b.png"),
            AssignOutcome::Updated
        );
        match doc
            .entity(id)
            .and_then(|node| node.component("sprite"))
            .expect("sprite still exists")
        {
            ComponentData::Sprite(sprite) => {
                assert_eq!(sprite.image.as_deref(), Some("textures/b.png"));
            }
            other => panic!("expected Sprite, got {other:?}"),
        }
        assert_eq!(
            assign_sprite_image(&mut doc, 9999, "textures/c.png"),
            AssignOutcome::Missing
        );
        assert!(doc.check_integrity().is_empty());
    }

    #[test]
    fn mesh_assignment_keeps_the_authored_material() {
        let mut doc = SceneDoc::new("test");
        let (id, name) = spawn_mesh_for_asset(&mut doc, "models/robot.glb", "robot");
        assert_eq!(name, "robot");
        match doc
            .entity(id)
            .and_then(|node| node.component("mesh3d"))
            .expect("Mesh3d added")
        {
            ComponentData::Mesh3d(mesh) => {
                assert_eq!(mesh.mesh, MeshSource::Asset("models/robot.glb".into()));
                assert_eq!(mesh.material, MaterialData::default());
            }
            other => panic!("expected Mesh3d, got {other:?}"),
        }

        if let Some(ComponentData::Mesh3d(mesh)) = doc
            .entity_mut(id)
            .and_then(|node| node.component_mut("mesh3d"))
        {
            mesh.material.base_color = Color::srgba(1.0, 0.0, 0.0, 1.0);
        }
        assert_eq!(
            assign_mesh_asset(&mut doc, id, "models/table.glb"),
            AssignOutcome::Updated
        );
        match doc
            .entity(id)
            .and_then(|node| node.component("mesh3d"))
            .expect("Mesh3d still exists")
        {
            ComponentData::Mesh3d(mesh) => {
                assert_eq!(mesh.mesh, MeshSource::Asset("models/table.glb".into()));
                assert_eq!(mesh.material.base_color, Color::srgba(1.0, 0.0, 0.0, 1.0));
            }
            other => panic!("expected Mesh3d, got {other:?}"),
        }

        let other_id = doc.add_entity("other", None);
        assert_eq!(
            assign_mesh_asset(&mut doc, other_id, "models/rock.glb"),
            AssignOutcome::Added
        );
    }

    // -- double-click activation (the handler called from `draw_card`) --------

    fn card(path: &str, kind: AssetKind) -> AssetCard {
        AssetCard {
            path: path.to_string(),
            abs_path: PathBuf::from(path),
            kind,
            file_name: path.rsplit('/').next().unwrap_or(path).to_string(),
            size_bytes: 12,
        }
    }

    fn with_activation_context<R>(
        session: &mut Session,
        ui_state: &mut UiState,
        f: impl FnOnce(&mut EditorContext<'_>) -> R,
    ) -> R {
        let assets = AssetIndex::default();
        let mut textures = TextureCache::new();
        let mut toasts = Toasts::default();
        let mut export = ExportState::default();
        let mut cx = EditorContext {
            session,
            project: None,
            assets: &assets,
            textures: &mut textures,
            ui: ui_state,
            toasts: &mut toasts,
            export: &mut export,
        };
        f(&mut cx)
    }

    #[test]
    fn double_click_image_without_selection_creates_and_selects_a_sprite() {
        let mut session = Session::new(SceneDoc::new("test"));
        let mut ui_state = UiState {
            cursor_world: Some(Vec2::new(2.5, -1.5)),
            ..UiState::default()
        };
        let mut state = AssetsPanelState::default();
        let hero = card("textures/hero.png", AssetKind::Image);

        with_activation_context(&mut session, &mut ui_state, |cx| {
            activate_asset(cx, &mut state, &hero);
        });

        assert_eq!(state.selected.as_deref(), Some("textures/hero.png"));
        let id = ui_state
            .selection
            .primary()
            .expect("the new sprite is selected");
        let node = session.doc().entity(id).expect("sprite entity exists");
        assert_eq!(node.name, "hero");
        assert_eq!(node.transform.translation, Vec3::new(2.5, -1.5, 0.0));
        match node.component("sprite") {
            Some(ComponentData::Sprite(sprite)) => {
                assert_eq!(sprite.image.as_deref(), Some("textures/hero.png"));
            }
            other => panic!("expected Sprite, got {other:?}"),
        }
        assert_eq!(session.undo_label(), Some("Add sprite"));
        assert!(session.doc().check_integrity().is_empty());
    }

    #[test]
    fn double_click_image_with_selection_updates_the_sprite_and_keeps_selection() {
        let mut session = Session::new(SceneDoc::new("test"));
        let id = session.edit("setup", |doc| {
            let id = doc.add_entity("Player", None);
            doc.add_component(
                id,
                ComponentData::Sprite(SpriteData {
                    image: Some("textures/old.png".into()),
                    ..Default::default()
                }),
            );
            id
        });
        let mut ui_state = UiState::default();
        ui_state.selection.select_only(id);
        let mut state = AssetsPanelState::default();
        let hero = card("textures/hero.png", AssetKind::Image);

        with_activation_context(&mut session, &mut ui_state, |cx| {
            activate_asset(cx, &mut state, &hero);
        });

        assert_eq!(ui_state.selection.primary(), Some(id));
        match session
            .doc()
            .entity(id)
            .and_then(|node| node.component("sprite"))
        {
            Some(ComponentData::Sprite(sprite)) => {
                assert_eq!(sprite.image.as_deref(), Some("textures/hero.png"));
            }
            other => panic!("expected Sprite, got {other:?}"),
        }
        assert_eq!(session.undo_label(), Some("Set sprite image"));
        assert_eq!(session.doc().entities.len(), 1, "no entity was created");
    }

    #[test]
    fn double_click_mesh_without_selection_creates_a_mesh_entity() {
        let mut session = Session::new(SceneDoc::new("test"));
        let mut ui_state = UiState::default();
        let mut state = AssetsPanelState::default();
        let robot = card("models/robot.glb", AssetKind::Mesh);

        with_activation_context(&mut session, &mut ui_state, |cx| {
            activate_asset(cx, &mut state, &robot);
        });

        let id = ui_state.selection.primary().expect("mesh entity selected");
        let node = session.doc().entity(id).expect("mesh entity exists");
        assert_eq!(node.name, "robot");
        match node.component("mesh3d") {
            Some(ComponentData::Mesh3d(mesh)) => {
                assert_eq!(mesh.mesh, MeshSource::Asset("models/robot.glb".into()));
                assert_eq!(mesh.material, MaterialData::default());
            }
            other => panic!("expected Mesh3d, got {other:?}"),
        }
        assert_eq!(session.undo_label(), Some("Add mesh"));
        assert!(session.doc().check_integrity().is_empty());
    }

    #[test]
    fn double_click_non_placeable_kind_reports_but_does_not_edit() {
        let mut session = Session::new(SceneDoc::new("test"));
        session.edit("setup", |doc| {
            doc.add_entity("Existing", None);
        });
        let mut ui_state = UiState::default();
        let mut state = AssetsPanelState::default();
        let loop_asset = card("audio/loop.ogg", AssetKind::Audio);

        with_activation_context(&mut session, &mut ui_state, |cx| {
            activate_asset(cx, &mut state, &loop_asset);
        });

        assert_eq!(session.doc().entities.len(), 1, "no entity was created");
        assert_eq!(session.undo_label(), Some("setup"), "no new undo entry");
        assert!(ui_state.selection.is_empty());
        assert!(
            ui_state.status.contains("only images and meshes"),
            "unexpected status: {}",
            ui_state.status
        );
    }

    #[test]
    fn double_click_never_edits_a_stale_selection() {
        let mut session = Session::new(SceneDoc::new("test"));
        let stale = session.edit("setup", |doc| doc.add_entity("Gone", None));
        session.edit("remove", |doc| {
            doc.remove_entity(stale);
        });
        let mut ui_state = UiState::default();
        ui_state.selection.select_only(stale);
        let mut state = AssetsPanelState::default();
        let hero = card("textures/hero.png", AssetKind::Image);

        with_activation_context(&mut session, &mut ui_state, |cx| {
            activate_asset(cx, &mut state, &hero);
        });

        let id = ui_state
            .selection
            .primary()
            .expect("new entity is selected");
        assert_ne!(id, stale);
        assert_eq!(
            session.doc().entity(id).map(|node| node.name.as_str()),
            Some("hero")
        );
        assert_eq!(session.undo_label(), Some("Add sprite"));
    }

    #[test]
    fn fit_rect_preserves_aspect_ratio_and_centers() {
        let container = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(100.0, 50.0));
        let wide = fit_rect(container, [200, 100]);
        assert!((wide.width() - 100.0).abs() < 0.01);
        assert!((wide.height() - 50.0).abs() < 0.01);
        assert!((wide.center().x - container.center().x).abs() < 0.01);

        let tall = fit_rect(container, [100, 200]);
        assert!((tall.width() - 25.0).abs() < 0.01);
        assert!((tall.height() - 50.0).abs() < 0.01);

        let tiny = fit_rect(container, [1, 1]);
        assert!((tiny.width() - 50.0).abs() < 0.01);
        assert!((tiny.height() - 50.0).abs() < 0.01);
    }

    #[test]
    fn truncation_and_size_labels_are_stable() {
        assert_eq!(truncate_chars("abc", 5), "abc");
        assert_eq!(truncate_chars("abcdef", 4), "abc…");
        assert_eq!(truncate_chars("abcdef", 1), "…");
        assert_eq!(human_size(512), "512 B");
        assert_eq!(human_size(1536), "1.5 KB");
        assert_eq!(human_size(3 * 1024 * 1024), "3.0 MB");
        assert_eq!(kind_badge("models/robot.glb"), "GLB");
        assert_eq!(kind_badge("noext"), "FILE");
    }

    fn run_show(
        session: &mut Session,
        project: Option<&Project>,
        assets: &AssetIndex,
        ui_state: &mut UiState,
        textures: &mut TextureCache,
        state: &mut AssetsPanelState,
    ) -> Vec<Action> {
        let ctx = egui::Context::default();
        let mut raw_input = egui::RawInput::default();
        raw_input.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(1280.0, 800.0),
        ));
        let mut actions = Vec::new();
        let _ = ctx.run(raw_input, |ctx| {
            let mut toasts = Toasts::default();
            let mut export = ExportState::default();
            let mut cx = EditorContext {
                session: &mut *session,
                project,
                assets,
                textures: &mut *textures,
                ui: &mut *ui_state,
                toasts: &mut toasts,
                export: &mut export,
            };
            actions = show(ctx, &mut cx, &mut *state);
        });
        actions
    }

    #[test]
    fn panel_height_stays_put_across_frames() {
        let temp = tempfile::tempdir().expect("tempdir");
        let project = test_project(temp.path());
        write_png(&project.assets_dir.join("textures/hero.png"), 4, 3);
        let assets = AssetIndex::scan(&project.assets_dir);
        let mut session = Session::new(SceneDoc::new("test"));
        let mut ui_state = UiState::default();
        let mut textures = TextureCache::new();
        let mut state = AssetsPanelState::default();
        let ctx = egui::Context::default();
        let screen = egui::vec2(1280.0, 800.0);
        let mut raw = egui::RawInput::default();
        raw.screen_rect = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, screen));

        let mut heights = Vec::new();
        for _ in 0..8 {
            let input = raw.clone();
            let _ = ctx.run(input, |ctx| {
                let mut toasts = Toasts::default();
                let mut export = ExportState::default();
                let mut cx = EditorContext {
                    session: &mut session,
                    project: Some(&project),
                    assets: &assets,
                    textures: &mut textures,
                    ui: &mut ui_state,
                    toasts: &mut toasts,
                    export: &mut export,
                };
                let _ = show(ctx, &mut cx, &mut state);
            });
            let available = ctx.available_rect();
            heights.push(screen.y - available.max.y);
        }
        assert!(
            heights.iter().all(|h| (*h - heights[0]).abs() < 1.0),
            "panel height must not creep between frames: {heights:?}"
        );
    }

    #[test]
    fn headless_panel_renders_empty_state_without_project() {
        let mut session = Session::new(SceneDoc::new("test"));
        let assets = AssetIndex::default();
        let mut ui_state = UiState::default();
        let mut textures = TextureCache::new();
        let mut state = AssetsPanelState::default();

        let actions = run_show(
            &mut session,
            None,
            &assets,
            &mut ui_state,
            &mut textures,
            &mut state,
        );

        assert!(actions.is_empty());
        assert!(textures.is_empty());
    }

    #[test]
    fn headless_panel_skips_work_when_hidden() {
        let temp = tempfile::tempdir().expect("tempdir");
        let project = test_project(temp.path());
        write_png(&project.assets_dir.join("textures/hero.png"), 4, 3);
        let assets = AssetIndex::scan(&project.assets_dir);
        let mut session = Session::new(SceneDoc::new("test"));
        let mut ui_state = UiState {
            show_assets: false,
            ..UiState::default()
        };
        let mut textures = TextureCache::new();
        let mut state = AssetsPanelState::default();

        let actions = run_show(
            &mut session,
            Some(&project),
            &assets,
            &mut ui_state,
            &mut textures,
            &mut state,
        );

        assert!(actions.is_empty());
        assert!(textures.is_empty());
    }

    #[test]
    fn headless_panel_loads_thumbnails_for_visible_image_cards() {
        let temp = tempfile::tempdir().expect("tempdir");
        let project = test_project(temp.path());
        write_png(&project.assets_dir.join("textures/hero.png"), 4, 3);
        let assets = AssetIndex::scan(&project.assets_dir);
        let mut session = Session::new(SceneDoc::new("test"));
        let mut ui_state = UiState::default();
        let mut textures = TextureCache::new();
        let mut state = AssetsPanelState::default();

        let actions = run_show(
            &mut session,
            Some(&project),
            &assets,
            &mut ui_state,
            &mut textures,
            &mut state,
        );

        assert!(actions.is_empty());
        assert_eq!(textures.len(), 1, "one image card was drawn");
        assert_eq!(
            textures.dimensions(&project.resolve_asset("textures/hero.png")),
            Some([4, 3])
        );

        // A search that filters everything out must not decode any new image.
        let mut filtered = UiState {
            asset_search: "no-such-asset".into(),
            ..UiState::default()
        };
        let mut filtered_textures = TextureCache::new();
        let _ = run_show(
            &mut session,
            Some(&project),
            &assets,
            &mut filtered,
            &mut filtered_textures,
            &mut state,
        );
        assert!(filtered_textures.is_empty());
    }
}
