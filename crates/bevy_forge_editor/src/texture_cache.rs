//! Lazily loaded image textures for the viewport and asset browser.
//!
//! Images are decoded on first use and cached as egui GPU textures. Failure
//! results are cached too, so a broken asset is only read once and never blocks
//! the UI thread on repeated attempts. The cache is deliberately small and
//! unbounded for now: scene projects reference a handful of assets, and
//! [`TextureCache::clear`] drops every handle when the project changes.
//!
//! Two safety guards keep large files from stalling the editor:
//!
//! * Images wider or taller than [`MAX_DECODE_DIMENSION`] are rejected by the
//!   decoder instead of being fully decoded into memory.
//! * Decoded images larger than [`MAX_UPLOAD_DIMENSION`] are downscaled with
//!   [`image::DynamicImage::thumbnail`] before upload. The reported
//!   [`CachedTexture::size`] always stays the *source* pixel size so viewports
//!   can still lay out sprites at their native dimensions.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Source images wider or taller than this are rejected without decoding them
/// into a full pixel buffer.
const MAX_DECODE_DIMENSION: u32 = 4096;

/// GPU uploads are downscaled to at most this many pixels per side. The editor
/// only shows textures at a few hundred screen pixels, so full-resolution
/// uploads would waste VRAM.
const MAX_UPLOAD_DIMENSION: u32 = 512;

pub struct CachedTexture {
    pub texture: egui::TextureHandle,
    /// Pixel size of the source image, before any upload downscale.
    pub size: [usize; 2],
}

#[derive(Default)]
pub struct TextureCache {
    entries: HashMap<PathBuf, CachedTexture>,
    failed: HashMap<PathBuf, String>,
}

impl TextureCache {
    pub fn new() -> Self {
        Self::default()
    }

    /// Load an image once and cache the GPU texture.
    ///
    /// Returns `None` for missing, oversized or unsupported files. A failure is
    /// cached permanently (until [`Self::clear`]) so the file is not re-read
    /// every frame. The returned reference borrows from the cache and must not
    /// outlive the next mutable use of it.
    pub fn get_or_load(&mut self, ctx: &egui::Context, path: &Path) -> Option<&CachedTexture> {
        // Decode and insert first, then return a borrow of the stored entry. All
        // mutable borrows must finish before the final lookup so the returned
        // reference can live as long as the caller needs it.
        let already_cached = self.entries.contains_key(path);
        let previously_failed = self.failed.contains_key(path);
        if !already_cached && !previously_failed {
            match decode_image(path) {
                Ok((image, source_size)) => {
                    let texture =
                        ctx.load_texture(texture_name(path), image, egui::TextureOptions::LINEAR);
                    self.entries.insert(
                        path.to_path_buf(),
                        CachedTexture {
                            texture,
                            size: source_size,
                        },
                    );
                }
                Err(error) => {
                    self.failed.insert(path.to_path_buf(), error);
                }
            }
        }
        self.entries.get(path)
    }

    pub fn texture(&self, path: &Path) -> Option<&egui::TextureHandle> {
        self.entries.get(path).map(|entry| &entry.texture)
    }

    pub fn dimensions(&self, path: &Path) -> Option<[usize; 2]> {
        self.entries.get(path).map(|entry| entry.size)
    }

    pub fn clear(&mut self) {
        // Dropping the handles frees the GPU textures.
        self.entries.clear();
        self.failed.clear();
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The cached human-readable failure for `path`, if a load was attempted.
    pub fn error_for(&self, path: &Path) -> Option<&str> {
        self.failed.get(path).map(String::as_str)
    }
}

/// Stable, path-derived debug name for the egui texture.
fn texture_name(path: &Path) -> String {
    format!("bevy-forge-asset:{}", path.display())
}

/// Decode `path` into an RGBA color image no larger than
/// [`MAX_UPLOAD_DIMENSION`], returning the upload image and the source size.
fn decode_image(path: &Path) -> Result<(egui::ColorImage, [usize; 2]), String> {
    let mut reader = image::ImageReader::open(path)
        .map_err(|error| format!("could not open `{}`: {error}", path.display()))?
        .with_guessed_format()
        .map_err(|error| {
            format!(
                "could not detect the format of `{}`: {error}",
                path.display()
            )
        })?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_DECODE_DIMENSION);
    limits.max_image_height = Some(MAX_DECODE_DIMENSION);
    reader.limits(limits);

    let decoded = reader
        .decode()
        .map_err(|error| format!("could not decode `{}`: {error}", path.display()))?;
    let source_size = [decoded.width() as usize, decoded.height() as usize];

    let upload =
        if decoded.width() > MAX_UPLOAD_DIMENSION || decoded.height() > MAX_UPLOAD_DIMENSION {
            decoded.thumbnail(MAX_UPLOAD_DIMENSION, MAX_UPLOAD_DIMENSION)
        } else {
            decoded
        };
    let rgba = upload.to_rgba8();
    let upload_size = [rgba.width() as usize, rgba.height() as usize];
    // `ColorImage::from_rgba_unmultiplied` asserts the buffer length, which is
    // guaranteed here because `to_rgba8` allocates exactly width * height * 4.
    let image = egui::ColorImage::from_rgba_unmultiplied(upload_size, rgba.as_raw());
    Ok((image, source_size))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgba, RgbaImage};

    fn write_png(path: &Path, width: u32, height: u32, color: [u8; 4]) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create test asset directory");
        }
        RgbaImage::from_pixel(width, height, Rgba(color))
            .save(path)
            .expect("write test PNG");
    }

    #[test]
    fn missing_file_fails_once_and_stays_cached_until_clear() {
        let temp = tempfile::tempdir().expect("tempdir");
        let path = temp.path().join("textures/missing.png");
        let ctx = egui::Context::default();
        let mut cache = TextureCache::new();

        assert!(cache.get_or_load(&ctx, &path).is_none());
        let error = cache
            .error_for(&path)
            .expect("a failed read must store an error");
        assert!(
            error.contains("missing.png"),
            "error should name the file: {error}"
        );
        assert!(cache.is_empty());
        assert!(cache.texture(&path).is_none());
        assert!(cache.dimensions(&path).is_none());

        // Failures are permanent: creating the file must not trigger a re-read.
        write_png(&path, 2, 2, [0, 0, 0, 255]);
        assert!(
            cache.get_or_load(&ctx, &path).is_none(),
            "failures are not retried until clear()"
        );
        assert_eq!(cache.len(), 0);

        // ... and clear() drops the failure so a fixed asset can load.
        cache.clear();
        assert!(cache.error_for(&path).is_none());
        assert!(cache.get_or_load(&ctx, &path).is_some());
        assert_eq!(cache.dimensions(&path), Some([2, 2]));
    }

    #[test]
    fn invalid_bytes_are_reported_without_panicking() {
        let temp = tempfile::tempdir().expect("tempdir");
        let path = temp.path().join("not-an-image.png");
        std::fs::write(&path, b"this is definitely not a PNG").expect("write garbage");
        let ctx = egui::Context::default();
        let mut cache = TextureCache::new();

        assert!(cache.get_or_load(&ctx, &path).is_none());
        let error = cache.error_for(&path).expect("error is cached");
        assert!(
            error.contains("not-an-image.png"),
            "error should name the file: {error}"
        );
        assert!(cache.is_empty());
    }

    #[test]
    fn valid_png_loads_once_and_same_path_reuses_the_texture() {
        let temp = tempfile::tempdir().expect("tempdir");
        // Paths with spaces and unicode must work just like plain ones.
        let path = temp.path().join("textures with space/héro.png");
        write_png(&path, 6, 4, [10, 20, 30, 255]);
        let ctx = egui::Context::default();
        let mut cache = TextureCache::new();

        let (texture_id, size) = {
            let entry = cache
                .get_or_load(&ctx, &path)
                .expect("headless egui contexts support texture handles");
            (entry.texture.id(), entry.size)
        };
        assert_eq!(size, [6, 4], "reports source dimensions");
        assert_eq!(cache.len(), 1);
        assert!(cache.error_for(&path).is_none());

        // Overwrite with a different image: the cached entry must win.
        write_png(&path, 2, 2, [255, 0, 0, 255]);
        let entry = cache
            .get_or_load(&ctx, &path)
            .expect("second call returns the cached entry");
        assert_eq!(entry.size, [6, 4]);
        assert_eq!(entry.texture.id(), texture_id, "same GPU texture handle");
        assert_eq!(cache.len(), 1, "no duplicate entry for the same path");
        assert_eq!(cache.dimensions(&path), Some([6, 4]));
        assert_eq!(cache.texture(&path).map(|t| t.id()), Some(texture_id));
    }

    #[test]
    fn large_images_are_downscaled_for_upload_but_report_source_size() {
        let temp = tempfile::tempdir().expect("tempdir");
        let path = temp.path().join("big.png");
        write_png(&path, 640, 320, [1, 2, 3, 255]);
        let ctx = egui::Context::default();
        let mut cache = TextureCache::new();

        let entry = cache.get_or_load(&ctx, &path).expect("load big image");
        assert_eq!(entry.size, [640, 320], "source size is preserved");
        assert_eq!(
            entry.texture.size(),
            [512, 256],
            "upload is downscaled to the 512 px cap, preserving aspect ratio"
        );
    }

    #[test]
    fn oversized_images_fail_instead_of_being_decoded() {
        let temp = tempfile::tempdir().expect("tempdir");
        let path = temp.path().join("huge.png");
        // 4097 px wide (height stays tiny) is just past the decode cap.
        write_png(&path, MAX_DECODE_DIMENSION + 1, 1, [0, 0, 0, 255]);
        let ctx = egui::Context::default();
        let mut cache = TextureCache::new();

        assert!(cache.get_or_load(&ctx, &path).is_none());
        let error = cache.error_for(&path).expect("oversize error is cached");
        assert!(
            error.contains("huge.png"),
            "error should name the file: {error}"
        );
        assert!(cache.is_empty());
    }

    #[test]
    fn clear_drops_entries_and_failures() {
        let temp = tempfile::tempdir().expect("tempdir");
        let good = temp.path().join("good.png");
        let bad = temp.path().join("bad.png");
        write_png(&good, 3, 3, [0, 0, 0, 255]);
        std::fs::write(&bad, b"garbage").expect("write garbage");
        let ctx = egui::Context::default();
        let mut cache = TextureCache::new();

        assert!(cache.get_or_load(&ctx, &good).is_some());
        assert!(cache.get_or_load(&ctx, &bad).is_none());
        assert_eq!(cache.len(), 1);
        assert!(cache.error_for(&bad).is_some());

        cache.clear();
        assert!(cache.is_empty());
        assert!(cache.error_for(&bad).is_none());
        assert!(cache.texture(&good).is_none());
    }
}
