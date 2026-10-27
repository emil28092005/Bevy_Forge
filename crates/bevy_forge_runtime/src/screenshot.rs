//! Deterministic screenshot plugin.
//!
//! Opt-in environment contract:
//!
//! | Variable | Default | Meaning |
//! |---|---|---|
//! | `FORGE_SCREENSHOT` | unset | output PNG path; unset disables the mode |
//! | `FORGE_SCREENSHOT_SIZE` | `1440x900` | `WIDTHxHEIGHT`, each `320..=7680` |
//! | `FORGE_SCREENSHOT_FRAMES` | `300` | frames before capture, `1..=1200` |
//! | `FORGE_SCREENSHOT_WARMUP_SECS` | `10` | wall-clock seconds, `0..=120` |
//!
//! Unset means a complete no-op: no systems, no window resize, no exit. Invalid
//! values log an error and disable the mode. Capture waits for both thresholds
//! because the probe showed mesh/PBR pipelines need about ten seconds to warm up
//! (a 30-frame shot is blank). Success saves the PNG and writes
//! [`AppExit::Success`]; if no capture is confirmed within 300 frames, a fallback
//! exits with an error.

use std::path::{Path, PathBuf};

use bevy::{
    prelude::*,
    render::view::screenshot::{save_to_disk, Screenshot, ScreenshotCaptured},
    window::{PrimaryWindow, WindowResolution},
};

const PATH_ENV: &str = "FORGE_SCREENSHOT";
const SIZE_ENV: &str = "FORGE_SCREENSHOT_SIZE";
const FRAMES_ENV: &str = "FORGE_SCREENSHOT_FRAMES";
const WARMUP_ENV: &str = "FORGE_SCREENSHOT_WARMUP_SECS";

const DEFAULT_WIDTH: u32 = 1440;
const DEFAULT_HEIGHT: u32 = 900;
const DEFAULT_FRAMES: u32 = 300;
const DEFAULT_WARMUP_SECS: u32 = 10;

const MIN_DIMENSION: u32 = 320;
const MAX_DIMENSION: u32 = 7680;
const MIN_FRAMES: u32 = 1;
const MAX_FRAMES: u32 = 1200;
const MAX_WARMUP_SECS: u32 = 120;
const FALLBACK_FRAMES: u32 = 300;

/// Adds opt-in deterministic screenshot capture (`FORGE_SCREENSHOT`).
pub struct ScreenshotPlugin;

impl Plugin for ScreenshotPlugin {
    fn build(&self, app: &mut App) {
        match config_from_env() {
            Ok(config) => configure(app, config),
            Err(error) => error!("screenshot: {error}; screenshot mode disabled"),
        }
    }
}

#[derive(Resource, Debug, Clone, PartialEq, Eq)]
struct ScreenshotConfig {
    path: PathBuf,
    width: u32,
    height: u32,
    frames: u32,
    warmup_secs: u32,
}

#[derive(Resource, Debug, Default)]
struct ScreenshotState {
    frames_elapsed: u32,
    capture_requested: bool,
    frames_since_capture: u32,
    exit_requested: bool,
}

/// Installs the mode only when `config` is `Some`; `None` is a complete no-op.
fn configure(app: &mut App, config: Option<ScreenshotConfig>) {
    let Some(config) = config else {
        return;
    };
    app.insert_resource(config)
        .init_resource::<ScreenshotState>()
        .add_systems(Startup, apply_screenshot_window)
        .add_systems(Update, request_screenshot);
}

/// Forces the primary window to the requested physical size at scale factor 1.0.
fn apply_screenshot_window(
    config: Res<ScreenshotConfig>,
    mut windows: Query<&mut Window, With<PrimaryWindow>>,
) {
    let Ok(mut window) = windows.single_mut() else {
        error!(
            "screenshot: no primary window; cannot set {}x{}",
            config.width, config.height
        );
        return;
    };
    window.resolution =
        WindowResolution::new(config.width, config.height).with_scale_factor_override(1.0);
    info!(
        "screenshot: window set to {}x{} (scale factor 1.0)",
        config.width, config.height
    );
}

/// Requests one capture after both thresholds, then exits on capture or fallback.
fn request_screenshot(
    mut commands: Commands,
    config: Res<ScreenshotConfig>,
    mut state: ResMut<ScreenshotState>,
    real_time: Res<Time<Real>>,
    mut exit: MessageWriter<AppExit>,
) {
    if state.exit_requested {
        return;
    }
    if state.capture_requested {
        state.frames_since_capture = state.frames_since_capture.saturating_add(1);
        if state.frames_since_capture >= FALLBACK_FRAMES {
            warn!("screenshot: capture was not confirmed within {FALLBACK_FRAMES} frames; exiting");
            state.exit_requested = true;
            exit.write(AppExit::error());
        }
        return;
    }

    state.frames_elapsed = state.frames_elapsed.saturating_add(1);
    let warmup_elapsed = real_time.elapsed_secs_f64() >= f64::from(config.warmup_secs);
    if state.frames_elapsed < config.frames || !warmup_elapsed {
        return;
    }
    if let Err(error) = create_parent_dirs(&config.path) {
        error!("screenshot: {error}; exiting");
        state.exit_requested = true;
        exit.write(AppExit::error());
        return;
    }
    info!(
        "screenshot: saving {} ({}x{})",
        config.path.display(),
        config.width,
        config.height
    );
    commands
        .spawn(Screenshot::primary_window())
        .observe(save_to_disk(config.path.clone()))
        .observe(exit_after_screenshot);
    state.capture_requested = true;
}

fn exit_after_screenshot(_captured: On<ScreenshotCaptured>, mut exit: MessageWriter<AppExit>) {
    exit.write(AppExit::Success);
}

fn create_parent_dirs(path: &Path) -> Result<(), String> {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => {
            std::fs::create_dir_all(parent).map_err(|error| {
                format!(
                    "cannot create output directory {}: {error}",
                    parent.display()
                )
            })
        }
        _ => Ok(()),
    }
}

/// Reads the environment once; the path is checked first so unset stays a no-op
/// even when one of the other variables is malformed.
fn config_from_env() -> Result<Option<ScreenshotConfig>, String> {
    let Some(path) = std::env::var_os(PATH_ENV) else {
        return Ok(None);
    };
    let path = PathBuf::from(path);
    let size = env_string(SIZE_ENV)?;
    let frames = env_string(FRAMES_ENV)?;
    let warmup_secs = env_string(WARMUP_ENV)?;
    parse_config(
        Some(&path),
        size.as_deref(),
        frames.as_deref(),
        warmup_secs.as_deref(),
    )
}

fn env_string(name: &str) -> Result<Option<String>, String> {
    match std::env::var(name) {
        Ok(value) => Ok(Some(value)),
        Err(std::env::VarError::NotPresent) => Ok(None),
        Err(std::env::VarError::NotUnicode(_)) => Err(format!("{name} must be valid UTF-8")),
    }
}

/// Returns `Ok(None)` when the path is absent; `Err` when it is malformed.
fn parse_config(
    path: Option<&Path>,
    size: Option<&str>,
    frames: Option<&str>,
    warmup_secs: Option<&str>,
) -> Result<Option<ScreenshotConfig>, String> {
    let Some(path) = path else {
        return Ok(None);
    };
    if path.as_os_str().is_empty() {
        return Err(format!("{PATH_ENV} must not be empty"));
    }
    let (width, height) = match size {
        Some(raw) => parse_size(raw)?,
        None => (DEFAULT_WIDTH, DEFAULT_HEIGHT),
    };
    let frames = match frames {
        Some(raw) => parse_decimal(FRAMES_ENV, raw, MIN_FRAMES, MAX_FRAMES)?,
        None => DEFAULT_FRAMES,
    };
    let warmup_secs = match warmup_secs {
        Some(raw) => parse_decimal(WARMUP_ENV, raw, 0, MAX_WARMUP_SECS)?,
        None => DEFAULT_WARMUP_SECS,
    };
    Ok(Some(ScreenshotConfig {
        path: path.to_path_buf(),
        width,
        height,
        frames,
        warmup_secs,
    }))
}

fn parse_size(raw: &str) -> Result<(u32, u32), String> {
    let Some((width, height)) = raw.split_once('x') else {
        return Err(format!("{SIZE_ENV} must be WIDTHxHEIGHT, got {raw:?}"));
    };
    Ok((
        parse_decimal("width", width, MIN_DIMENSION, MAX_DIMENSION)
            .map_err(|error| format!("{SIZE_ENV}: {error}"))?,
        parse_decimal("height", height, MIN_DIMENSION, MAX_DIMENSION)
            .map_err(|error| format!("{SIZE_ENV}: {error}"))?,
    ))
}

fn parse_decimal(label: &str, raw: &str, min: u32, max: u32) -> Result<u32, String> {
    if raw.is_empty() || !raw.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(format!("{label} must be a decimal integer, got {raw:?}"));
    }
    let value: u32 = raw
        .parse()
        .map_err(|_| format!("{label} is out of range, got {raw:?}"))?;
    if !(min..=max).contains(&value) {
        return Err(format!("{label} must be in {min}..={max}, got {value}"));
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path() -> &'static Path {
        Path::new("/tmp/forge-screenshot.png")
    }

    #[test]
    fn screenshot_defaults_are_1440x900_300_frames_10_seconds() {
        let config = parse_config(Some(path()), None, None, None)
            .expect("defaults must parse")
            .expect("a path enables the mode");
        assert_eq!(
            (config.width, config.height),
            (DEFAULT_WIDTH, DEFAULT_HEIGHT)
        );
        assert_eq!((config.width, config.height), (1440, 900));
        assert_eq!(config.frames, 300);
        assert_eq!(config.warmup_secs, 10);
        assert_eq!(config.path, PathBuf::from(path()));
    }

    #[test]
    fn screenshot_parses_valid_size_and_limits() {
        let config = parse_config(Some(path()), Some("1000x640"), Some("12"), Some("0"))
            .expect("valid values must parse")
            .expect("a path enables the mode");
        assert_eq!((config.width, config.height), (1000, 640));
        assert_eq!(config.frames, 12);
        assert_eq!(config.warmup_secs, 0);

        let min = parse_config(Some(path()), Some("320x320"), Some("1"), Some("120"))
            .unwrap()
            .unwrap();
        assert_eq!((min.width, min.height), (320, 320));
        assert_eq!((min.frames, min.warmup_secs), (1, 120));

        let max = parse_config(Some(path()), Some("7680x7680"), Some("1200"), None)
            .unwrap()
            .unwrap();
        assert_eq!((max.width, max.height), (7680, 7680));
        assert_eq!(max.frames, 1200);
    }

    #[test]
    fn screenshot_rejects_invalid_sizes() {
        for raw in [
            "",
            "abc",
            "1440",
            "1440x",
            "x900",
            "1440X900",
            "1440 x 900",
            "0x900",
            "1440x0",
            "319x900",
            "1440x319",
            "7681x900",
            "1440x7681",
            "1440x900x2",
            "-1440x900",
        ] {
            assert!(
                parse_config(Some(path()), Some(raw), None, None).is_err(),
                "{raw:?} must be rejected"
            );
        }
    }

    #[test]
    fn screenshot_rejects_invalid_frames_and_warmup() {
        for raw in ["", "abc", "0", "1201", "-1", "300.0"] {
            assert!(
                parse_config(Some(path()), None, Some(raw), None).is_err(),
                "frames {raw:?} must be rejected"
            );
        }
        for raw in ["", "abc", "121", "-1", "10.0"] {
            assert!(
                parse_config(Some(path()), None, None, Some(raw)).is_err(),
                "warmup {raw:?} must be rejected"
            );
        }
    }

    #[test]
    fn screenshot_unset_path_is_disabled_even_with_invalid_values() {
        let config = parse_config(None, Some("not-a-size"), Some("0"), Some("999"))
            .expect("an absent path must short-circuit validation");
        assert!(config.is_none());
    }

    #[test]
    fn screenshot_unset_mode_touches_no_window_and_installs_no_systems() {
        let config = parse_config(None, None, None, None).expect("unset is not an error");
        assert!(config.is_none());

        let mut app = App::new();
        configure(&mut app, config);
        app.update();

        assert!(!app.world().contains_resource::<ScreenshotConfig>());
        assert!(!app.world().contains_resource::<ScreenshotState>());
        let mut windows = app.world_mut().query::<&Window>();
        assert_eq!(windows.iter(app.world()).count(), 0);
        let mut screenshots = app.world_mut().query::<&Screenshot>();
        assert_eq!(screenshots.iter(app.world()).count(), 0);
    }

    #[test]
    fn screenshot_enabled_config_installs_mode_state() {
        let config = parse_config(Some(path()), Some("1000x640"), None, None)
            .unwrap()
            .unwrap();
        let mut app = App::new();
        configure(&mut app, Some(config));
        assert!(app.world().contains_resource::<ScreenshotConfig>());
        assert!(app.world().contains_resource::<ScreenshotState>());
        assert_eq!(app.world().resource::<ScreenshotConfig>().width, 1000);
    }
}
