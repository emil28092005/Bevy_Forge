//! Dark slate color theme shared by the editor UI.

use bevy::prelude::*;

/// Colors used by the editor shell and by later hierarchy/inspector/gizmo work.
///
/// All colors are stored as [`Color`] so widgets can use them directly in
/// `TextColor`, `BackgroundColor` and `BorderColor` components.
#[derive(Resource, Debug, Clone)]
pub struct UiTheme {
    /// Background of the left and right panels.
    pub panel_bg: Color,
    /// Alternate background used for buttons and rows.
    pub panel_bg_alt: Color,
    /// Border and divider color.
    pub border: Color,
    /// Primary text color.
    pub text: Color,
    /// Secondary text color for hints and read-only values.
    pub text_muted: Color,
    /// Accent color for the title, selection and gizmo hints.
    pub accent: Color,
    /// Row background on hover.
    pub row_hover: Color,
    /// Row background while selected.
    pub row_selected: Color,
    /// Toolbar background.
    pub toolbar_bg: Color,
    /// Status bar background.
    pub status_bg: Color,
    /// Warning / destructive color.
    pub danger: Color,
}

impl Default for UiTheme {
    fn default() -> Self {
        Self {
            panel_bg: Color::srgba(0.074, 0.086, 0.102, 0.94),
            panel_bg_alt: Color::srgb(0.121, 0.141, 0.172),
            border: Color::srgba(0.258, 0.290, 0.337, 0.85),
            text: Color::srgb(0.878, 0.898, 0.925),
            text_muted: Color::srgb(0.576, 0.615, 0.674),
            accent: Color::srgb(0.309, 0.576, 0.949),
            row_hover: Color::srgb(0.168, 0.200, 0.247),
            row_selected: Color::srgb(0.196, 0.333, 0.510),
            toolbar_bg: Color::srgba(0.098, 0.113, 0.137, 0.96),
            status_bg: Color::srgba(0.086, 0.098, 0.118, 0.96),
            danger: Color::srgb(0.851, 0.298, 0.278),
        }
    }
}
