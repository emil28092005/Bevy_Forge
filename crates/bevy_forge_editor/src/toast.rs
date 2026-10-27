//! Transient toast notifications.
//!
//! Toasts stack in the bottom-right corner, above the status bar. They expire on
//! their own ([`LIFETIME_SECS`]), can be dismissed with a click and never capture
//! pointer input outside their own small area. At most [`MAX_TOASTS`] are kept so
//! a burst of errors cannot cover the editor.
//!
//! Ages are advanced from egui's frame delta rather than wall-clock time, which
//! keeps the expiry logic pure and unit-testable via [`Toasts::advance`].

use std::time::Duration;

use crate::theme;

/// How long a toast stays visible before it expires, in seconds.
pub const LIFETIME_SECS: f32 = 4.5;
/// Maximum number of toasts kept on screen; the oldest is dropped first.
pub const MAX_TOASTS: usize = 5;

/// Fade-in duration at the start of a toast's life.
const FADE_IN_SECS: f32 = 0.15;
/// Fade-out duration at the end of a toast's life.
const FADE_OUT_SECS: f32 = 0.45;
/// Text wrap width of a toast message.
const MAX_TOAST_WIDTH: f32 = 340.0;
/// One frame of animation never counts for more than this (avoids huge jumps
/// after the app was suspended).
const MAX_FRAME_DT: f32 = 0.25;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToastLevel {
    Info,
    Success,
    Warning,
    Error,
}

impl ToastLevel {
    /// Single-glyph marker drawn in a colored pill. Every glyph is covered by the
    /// bundled egui fonts (NotoEmoji for ✔, Ubuntu for the rest).
    pub const fn icon(self) -> &'static str {
        match self {
            Self::Info => "i",
            Self::Success => "✔",
            Self::Warning => "!",
            Self::Error => "×",
        }
    }

    /// Spoken name, used for tooltips and tests.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Info => "Info",
            Self::Success => "Success",
            Self::Warning => "Warning",
            Self::Error => "Error",
        }
    }

    pub const fn color(self) -> egui::Color32 {
        match self {
            Self::Info => theme::ACCENT,
            Self::Success => theme::SUCCESS,
            Self::Warning => theme::WARNING,
            Self::Error => theme::ERROR,
        }
    }
}

#[derive(Clone, Debug)]
struct Toast {
    /// Monotonic key for stable egui widget ids. Never reused, so removing one
    /// toast cannot move another toast's widget state.
    key: u64,
    level: ToastLevel,
    message: String,
    /// Seconds since the toast was pushed.
    age: f32,
}

impl Toast {
    /// Visibility multiplier in `0.0..=1.0`, fading in and out at the edges.
    fn opacity(&self) -> f32 {
        let fade_in = (self.age / FADE_IN_SECS).clamp(0.0, 1.0);
        let fade_out = ((LIFETIME_SECS - self.age) / FADE_OUT_SECS).clamp(0.0, 1.0);
        fade_in.min(fade_out)
    }
}

#[derive(Default)]
pub struct Toasts {
    entries: Vec<Toast>,
    next_key: u64,
}

impl Toasts {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, level: ToastLevel, message: impl Into<String>) {
        let message = message.into();
        if message.trim().is_empty() {
            return;
        }
        // A repeated message means the user did the same thing twice; refresh the
        // existing toast instead of stacking duplicates.
        if let Some(last) = self.entries.last_mut() {
            if last.level == level && last.message == message {
                last.age = 0.0;
                return;
            }
        }

        let key = self.next_key;
        self.next_key = self.next_key.wrapping_add(1);
        self.entries.push(Toast {
            key,
            level,
            message,
            age: 0.0,
        });
        while self.entries.len() > MAX_TOASTS {
            self.entries.remove(0);
        }
    }

    pub fn info(&mut self, message: impl Into<String>) {
        self.push(ToastLevel::Info, message);
    }

    pub fn success(&mut self, message: impl Into<String>) {
        self.push(ToastLevel::Success, message);
    }

    pub fn warning(&mut self, message: impl Into<String>) {
        self.push(ToastLevel::Warning, message);
    }

    pub fn error(&mut self, message: impl Into<String>) {
        self.push(ToastLevel::Error, message);
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
    }

    /// Age all toasts by `dt` seconds and drop the expired ones.
    ///
    /// Kept separate from [`Self::show`] so expiry is testable without an egui
    /// context.
    fn advance(&mut self, dt: f32) {
        let dt = dt.max(0.0);
        for entry in &mut self.entries {
            entry.age += dt;
        }
        self.entries.retain(|entry| entry.age < LIFETIME_SECS);
    }

    /// Dismiss one toast by its stable key.
    fn dismiss(&mut self, key: u64) {
        self.entries.retain(|entry| entry.key != key);
    }

    /// Draw the toast stack and expire old entries.
    pub fn show(&mut self, ctx: &egui::Context) {
        if self.entries.is_empty() {
            return;
        }

        let dt = ctx.input(|input| input.stable_dt).clamp(0.0, MAX_FRAME_DT);
        self.advance(dt);
        if self.entries.is_empty() {
            return;
        }

        let mut dismissed = None;
        egui::Area::new(egui::Id::new("bevy_forge_toasts"))
            // Sit above the 25 px status bar with a small margin.
            .anchor(egui::Align2::RIGHT_BOTTOM, egui::vec2(-16.0, -34.0))
            .order(egui::Order::Foreground)
            .interactable(true)
            .show(ctx, |ui| {
                ui.set_max_width(MAX_TOAST_WIDTH + 32.0);
                ui.vertical(|ui| {
                    // Oldest first: the newest toast is closest to the status bar.
                    for entry in &self.entries {
                        ui.push_id(entry.key, |ui| {
                            ui.set_opacity(entry.opacity());
                            if toast_ui(ui, entry).clicked() {
                                dismissed = Some(entry.key);
                            }
                        });
                    }
                });
            });

        if let Some(key) = dismissed {
            self.dismiss(key);
        }

        // Animate only while toasts are visible; an idle editor repaints on demand.
        ctx.request_repaint_after(Duration::from_millis(16));
    }
}

/// Draw a single toast. The returned response covers the whole card and is
/// clickable, so a click anywhere on the toast dismisses it.
fn toast_ui(ui: &mut egui::Ui, entry: &Toast) -> egui::Response {
    let color = entry.level.color();
    let frame = egui::Frame::popup(ui.style())
        .fill(theme::ELEVATED)
        .stroke(egui::Stroke::new(1.0_f32, color.gamma_multiply(0.65)))
        .corner_radius(egui::CornerRadius::same(7))
        .inner_margin(egui::Margin::symmetric(10, 7))
        .outer_margin(egui::Margin::symmetric(0, 2));

    let inner = frame.show(ui, |ui| {
        ui.set_max_width(MAX_TOAST_WIDTH);
        ui.horizontal(|ui| {
            egui::Frame::new()
                .fill(color.gamma_multiply(0.16))
                .corner_radius(egui::CornerRadius::same(9))
                .inner_margin(egui::Margin::symmetric(5, 1))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(entry.level.icon())
                            .color(color)
                            .strong()
                            .size(11.0),
                    )
                    .on_hover_text(entry.level.label());
                });
            ui.add(
                egui::Label::new(
                    egui::RichText::new(&entry.message)
                        .color(theme::TEXT)
                        .size(12.0),
                )
                .wrap(),
            );
        });
    });

    inner
        .response
        .interact(egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!("{} — click to dismiss", entry.level.label()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toasts_expire_after_their_lifetime() {
        let mut toasts = Toasts::new();
        toasts.info("Saved garden.forge.ron");
        toasts.success("Exported scene.rs");
        assert_eq!(toasts.len(), 2);

        toasts.advance(LIFETIME_SECS - 0.1);
        assert_eq!(toasts.len(), 2, "still visible just before the deadline");

        toasts.advance(0.2);
        assert!(toasts.is_empty(), "expired toasts are removed");
    }

    #[test]
    fn at_most_five_toasts_are_kept() {
        let mut toasts = Toasts::new();
        for index in 0..MAX_TOASTS + 3 {
            toasts.warning(format!("warning {index}"));
        }
        assert_eq!(toasts.len(), MAX_TOASTS);
        assert!(toasts.entries.iter().all(|entry| entry.age == 0.0));
        // The oldest three were dropped.
        assert_eq!(toasts.entries[0].message, "warning 3");
    }

    #[test]
    fn repeated_messages_refresh_instead_of_stacking() {
        let mut toasts = Toasts::new();
        toasts.error("Export failed");
        toasts.advance(2.0);
        assert!(toasts.entries[0].age > 0.0);

        toasts.error("Export failed");
        assert_eq!(toasts.len(), 1);
        assert_eq!(toasts.entries[0].age, 0.0, "the toast timer restarts");
    }

    #[test]
    fn empty_messages_are_ignored() {
        let mut toasts = Toasts::new();
        toasts.info("   ");
        assert!(toasts.is_empty());
    }

    #[test]
    fn dismissal_and_clear_work() {
        let mut toasts = Toasts::new();
        toasts.info("one");
        toasts.info("two");
        let key = toasts.entries[0].key;
        toasts.dismiss(key);
        assert_eq!(toasts.len(), 1);
        assert_eq!(toasts.entries[0].message, "two");

        toasts.clear();
        assert!(toasts.is_empty());
    }

    #[test]
    fn opacity_fades_in_and_out() {
        let mut entry = Toast {
            key: 0,
            level: ToastLevel::Info,
            message: "fade".into(),
            age: 0.0,
        };
        assert_eq!(entry.opacity(), 0.0, "starts transparent");
        entry.age = FADE_IN_SECS;
        assert_eq!(entry.opacity(), 1.0, "fully visible while live");
        entry.age = LIFETIME_SECS - FADE_OUT_SECS / 2.0;
        assert!(entry.opacity() < 1.0 && entry.opacity() > 0.0, "fades out");
        entry.age = LIFETIME_SECS;
        assert_eq!(entry.opacity(), 0.0);
    }

    #[test]
    fn level_markers_are_distinct() {
        let levels = [
            ToastLevel::Info,
            ToastLevel::Success,
            ToastLevel::Warning,
            ToastLevel::Error,
        ];
        for (index, level) in levels.iter().enumerate() {
            assert!(!level.icon().is_empty());
            assert!(!level.label().is_empty());
            assert_ne!(level.color(), levels[(index + 1) % levels.len()].color());
        }
    }

    #[test]
    fn drawing_is_headless_safe() {
        let ctx = egui::Context::default();
        let mut toasts = Toasts::new();
        toasts.success("Rendered headlessly");
        let raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(960.0, 640.0),
            )),
            ..Default::default()
        };
        let _ = ctx.run(raw_input, |ctx| toasts.show(ctx));
        assert_eq!(toasts.len(), 1);
    }
}
