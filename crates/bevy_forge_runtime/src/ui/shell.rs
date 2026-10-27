//! Fixed editor UI shell: toolbar, hierarchy panel, inspector panel and status bar.
//!
//! The center of the window is deliberately not a UI node: the 3D camera renders
//! full-window behind the panels and [`EditorLayout::viewport_rect`] is the
//! authoritative rectangle for viewport-only input (used by the gizmo).

use bevy::{
    prelude::*,
    text::FontSize,
    ui_widgets::{Activate, Button as UiButton},
};

use crate::{
    plugin::{EditorState, Selection},
    ui::theme::UiTheme,
};

/// Full-window root of the editor overlay. Hidden as a whole when the editor is disabled.
#[derive(Component)]
pub struct EditorRoot;

/// Left-hand scene hierarchy panel.
#[derive(Component)]
pub struct HierarchyPanel;

/// Right-hand inspector panel.
#[derive(Component)]
pub struct InspectorPanel;

/// Top toolbar.
#[derive(Component)]
pub struct Toolbar;

/// Bottom status bar.
#[derive(Component)]
pub struct StatusBar;

/// The status bar's primary text node.
#[derive(Component)]
pub struct StatusText;

/// Toolbar text that reports how many scene entities exist.
#[derive(Component)]
pub struct EntityCountText;

/// Screen-space metrics of the overlay panels.
///
/// The viewport is the area left uncovered by the panels:
/// `x = left`, `y = top`, `width = window - left - right`,
/// `height = window - top - bottom`.
#[derive(Resource, Debug, Clone, Copy)]
pub struct EditorLayout {
    /// Width of the left hierarchy panel in logical pixels.
    pub left: f32,
    /// Width of the right inspector panel in logical pixels.
    pub right: f32,
    /// Height of the top toolbar in logical pixels.
    pub top: f32,
    /// Height of the bottom status bar in logical pixels.
    pub bottom: f32,
}

impl Default for EditorLayout {
    fn default() -> Self {
        Self {
            left: 260.0,
            right: 300.0,
            top: 38.0,
            bottom: 26.0,
        }
    }
}

impl EditorLayout {
    /// Rectangle of the 3D viewport in logical window coordinates.
    ///
    /// Width and height are clamped to be non-negative for tiny windows.
    pub fn viewport_rect(&self, window: &Window) -> Rect {
        let width = (window.width() - self.left - self.right).max(0.0);
        let height = (window.height() - self.top - self.bottom).max(0.0);
        Rect::new(self.left, self.top, self.left + width, self.top + height)
    }
}

/// Installs the fixed editor shell and its state-sync systems.
pub(crate) struct EditorUiPlugin;

impl Plugin for EditorUiPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<UiTheme>()
            .init_resource::<EditorLayout>()
            .add_systems(Startup, build_shell)
            .add_systems(
                Update,
                (
                    toggle_editor_f1,
                    sync_editor_visibility,
                    update_status_text,
                    update_entity_count,
                )
                    .chain(),
            );
    }
}

/// Builds the editor overlay. Runs at `Startup`, before host-app scene spawning.
fn build_shell(mut commands: Commands, theme: Res<UiTheme>, layout: Res<EditorLayout>) {
    commands
        .spawn((
            EditorRoot,
            Node {
                position_type: PositionType::Absolute,
                width: percent(100),
                height: percent(100),
                ..default()
            },
            BackgroundColor(Color::NONE),
        ))
        .with_children(|root| {
            // --- Toolbar ---------------------------------------------------
            root.spawn((
                Toolbar,
                Node {
                    position_type: PositionType::Absolute,
                    top: px(0),
                    left: px(0),
                    right: px(0),
                    height: px(layout.top),
                    flex_direction: FlexDirection::Row,
                    align_items: AlignItems::Center,
                    column_gap: px(10),
                    padding: UiRect::horizontal(px(10)),
                    border: UiRect::bottom(px(1)),
                    ..default()
                },
                BackgroundColor(theme.toolbar_bg),
                BorderColor::all(theme.border),
            ))
            .with_children(|bar| {
                bar.spawn(label("Bevy Forge", 15.0, theme.accent));

                bar.spawn((
                    UiButton,
                    Node {
                        height: px(24),
                        padding: UiRect::horizontal(px(10)),
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        border: UiRect::all(px(1)),
                        ..default()
                    },
                    BackgroundColor(theme.panel_bg_alt),
                    BorderColor::all(theme.border),
                ))
                .observe(toggle_editor_on_activate)
                .with_children(|button| {
                    button.spawn(label("Editor (F1)", 13.0, theme.text));
                });

                bar.spawn(Node {
                    flex_grow: 1.0,
                    ..default()
                });
                bar.spawn((
                    EntityCountText,
                    label("Entities: 0", 12.0, theme.text_muted),
                ));
            });

            // --- Left hierarchy panel --------------------------------------
            root.spawn((
                HierarchyPanel,
                Node {
                    position_type: PositionType::Absolute,
                    left: px(0),
                    top: px(layout.top),
                    bottom: px(layout.bottom),
                    width: px(layout.left),
                    flex_direction: FlexDirection::Column,
                    padding: UiRect::all(px(8)),
                    row_gap: px(4),
                    border: UiRect::right(px(1)),
                    ..default()
                },
                BackgroundColor(theme.panel_bg),
                BorderColor::all(theme.border),
            ))
            .with_children(|panel| {
                panel.spawn(label("Hierarchy", 14.0, theme.text));
                panel.spawn(label("Waiting for scene...", 11.0, theme.text_muted));
            });

            // --- Right inspector panel -------------------------------------
            root.spawn((
                InspectorPanel,
                Node {
                    position_type: PositionType::Absolute,
                    right: px(0),
                    top: px(layout.top),
                    bottom: px(layout.bottom),
                    width: px(layout.right),
                    flex_direction: FlexDirection::Column,
                    padding: UiRect::all(px(8)),
                    row_gap: px(4),
                    border: UiRect::left(px(1)),
                    ..default()
                },
                BackgroundColor(theme.panel_bg),
                BorderColor::all(theme.border),
            ))
            .with_children(|panel| {
                panel.spawn(label("Inspector", 14.0, theme.text));
                panel.spawn(label("Waiting for selection...", 11.0, theme.text_muted));
            });

            // --- Bottom status bar -----------------------------------------
            root.spawn((
                StatusBar,
                Node {
                    position_type: PositionType::Absolute,
                    left: px(0),
                    right: px(0),
                    bottom: px(0),
                    height: px(layout.bottom),
                    flex_direction: FlexDirection::Row,
                    align_items: AlignItems::Center,
                    padding: UiRect::horizontal(px(10)),
                    border: UiRect::top(px(1)),
                    ..default()
                },
                BackgroundColor(theme.status_bg),
                BorderColor::all(theme.border),
            ))
            .with_children(|bar| {
                bar.spawn((
                    StatusText,
                    label(
                        "No selection  |  Editor: on  |  F1 editor",
                        12.0,
                        theme.text_muted,
                    ),
                ));
            });
        });

    info!("editor shell ready (toolbar, hierarchy, inspector, status)");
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

/// Flips [`EditorState`] when the toolbar button is activated.
fn toggle_editor_on_activate(_activate: On<Activate>, mut state: ResMut<EditorState>) {
    state.toggle();
}

/// F1 toggles the editor; the toolbar button uses the same state.
fn toggle_editor_f1(keys: Res<ButtonInput<KeyCode>>, mut state: ResMut<EditorState>) {
    if keys.just_pressed(KeyCode::F1) {
        state.toggle();
    }
}

/// Matches the [`EditorRoot`] display mode to [`EditorState`].
///
/// The root is hidden as a whole; child panels keep their own display mode.
fn sync_editor_visibility(state: Res<EditorState>, mut roots: Query<&mut Node, With<EditorRoot>>) {
    if !state.is_changed() {
        return;
    }
    let display = if state.enabled {
        Display::Flex
    } else {
        Display::None
    };
    for mut node in &mut roots {
        if node.display != display {
            node.display = display;
        }
    }
}

/// Updates the status line from the current selection, the selected entity's
/// `Name` and the editor state.
fn update_status_text(
    mut status: Query<&mut Text, With<StatusText>>,
    selection: Res<Selection>,
    names: Query<&Name>,
    state: Res<EditorState>,
) {
    let mut value = match selection.0 {
        Some(entity) => match names.get(entity) {
            Ok(name) => format!("Selected: {}", name.as_str()),
            Err(_) => format!("Selected: {entity}"),
        },
        None => "No selection".to_string(),
    };
    value.push_str(if state.enabled {
        "  |  Editor: on  |  F1 editor"
    } else {
        "  |  Editor: off  |  F1 editor"
    });

    for mut text in &mut status {
        if text.0 != value {
            text.0 = value.clone();
        }
    }
}

/// Updates the toolbar entity count for named, non-UI scene entities.
fn update_entity_count(
    mut counters: Query<&mut Text, With<EntityCountText>>,
    scene_entities: Query<(), (With<Name>, With<Transform>, Without<Node>)>,
) {
    let value = format!("Entities: {}", scene_entities.iter().count());
    for mut text in &mut counters {
        if text.0 != value {
            text.0 = value.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::window::WindowResolution;

    fn window(width: u32, height: u32) -> Window {
        Window {
            resolution: WindowResolution::new(width, height).with_scale_factor_override(1.0),
            ..default()
        }
    }

    #[test]
    fn default_layout_matches_contract() {
        let layout = EditorLayout::default();
        assert_eq!(layout.left, 260.0);
        assert_eq!(layout.right, 300.0);
        assert_eq!(layout.top, 38.0);
        assert_eq!(layout.bottom, 26.0);
    }

    #[test]
    fn viewport_rect_1440x900() {
        let rect = EditorLayout::default().viewport_rect(&window(1440, 900));
        assert_eq!(rect.min, Vec2::new(260.0, 38.0));
        assert_eq!(rect.max, Vec2::new(1140.0, 874.0));
        assert_eq!(rect.size(), Vec2::new(880.0, 836.0));
    }

    #[test]
    fn viewport_rect_1000x640() {
        let rect = EditorLayout::default().viewport_rect(&window(1000, 640));
        assert_eq!(rect.min, Vec2::new(260.0, 38.0));
        assert_eq!(rect.max, Vec2::new(700.0, 614.0));
        assert_eq!(rect.size(), Vec2::new(440.0, 576.0));
    }

    #[test]
    fn viewport_rect_clamps_tiny_windows() {
        let rect = EditorLayout::default().viewport_rect(&window(400, 100));
        assert_eq!(rect.size(), Vec2::new(0.0, 36.0));
        assert!(rect.size().cmple(Vec2::new(400.0, 100.0)).all());
    }
}
