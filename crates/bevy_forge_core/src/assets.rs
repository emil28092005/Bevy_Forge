//! Asset discovery for the project's Bevy `assets/` folder.

use std::path::{Path, PathBuf};

/// Deepest directory nesting the scanner descends into, counting the assets
/// directory itself as level 0. Anything deeper is ignored so that pathological
/// or cyclic-looking trees cannot exhaust the stack.
const MAX_SCAN_DEPTH: usize = 32;

/// Directory names that are never part of a Bevy asset tree but can be huge
/// (or self-referential) when a project root is used as the assets directory.
const SKIPPED_DIR_NAMES: &[&str] = &["target", "build", "node_modules"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum AssetKind {
    Image,
    Mesh,
    Audio,
    Font,
    Scene,
    Shader,
    Material,
    Other,
}

impl AssetKind {
    pub fn from_path(path: &Path) -> Self {
        let ext = path
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        match ext.as_str() {
            "png" | "jpg" | "jpeg" | "webp" | "bmp" | "tga" | "ktx2" | "dds" => Self::Image,
            "gltf" | "glb" | "obj" | "fbx" => Self::Mesh,
            "ogg" | "wav" | "mp3" | "flac" => Self::Audio,
            "ttf" | "otf" => Self::Font,
            "scn" | "ron" => Self::Scene,
            "wgsl" | "wesl" => Self::Shader,
            "material" | "toml" | "material.ron" => Self::Material,
            _ => Self::Other,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Image => "Images",
            Self::Mesh => "Meshes",
            Self::Audio => "Audio",
            Self::Font => "Fonts",
            Self::Scene => "Scenes",
            Self::Shader => "Shaders",
            Self::Material => "Materials",
            Self::Other => "Other",
        }
    }

    pub const fn all() -> [Self; 8] {
        [
            Self::Image,
            Self::Mesh,
            Self::Audio,
            Self::Font,
            Self::Scene,
            Self::Shader,
            Self::Material,
            Self::Other,
        ]
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetEntry {
    /// Path relative to the Bevy `assets/` directory, using `/` separators.
    pub path: String,
    pub abs_path: PathBuf,
    pub kind: AssetKind,
    pub size_bytes: u64,
}

impl AssetEntry {
    pub fn file_name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or(&self.path)
    }
}

#[derive(Clone, Debug, Default)]
pub struct AssetIndex {
    pub entries: Vec<AssetEntry>,
    pub scanned_dir: PathBuf,
    /// Set when the assets directory could not be read.
    pub error: Option<String>,
}

impl AssetIndex {
    /// Recursively scan `assets_dir`, skipping hidden files, symlinks and
    /// editor/build directories. Results are sorted by path.
    pub fn scan(assets_dir: &Path) -> Self {
        let mut index = Self {
            entries: Vec::new(),
            scanned_dir: assets_dir.to_path_buf(),
            error: None,
        };
        match std::fs::read_dir(assets_dir) {
            Ok(read_dir) => {
                let mut components = Vec::new();
                collect_files(read_dir, &mut components, 0, &mut index.entries);
            }
            Err(error) => {
                index.error = Some(format!(
                    "cannot read assets directory `{}`: {error}",
                    assets_dir.display()
                ));
                return index;
            }
        }
        index.entries.sort_by(|a, b| a.path.cmp(&b.path));
        // A lossy conversion of exotic non-UTF-8 names can theoretically map two
        // distinct files onto the same asset path; never expose duplicates.
        index.entries.dedup_by(|a, b| a.path == b.path);
        index
    }

    /// Rescan the directory used by the last call to [`Self::scan`].
    pub fn refresh(&mut self) {
        let scanned_dir = self.scanned_dir.clone();
        *self = Self::scan(&scanned_dir);
    }

    pub fn find(&self, path: &str) -> Option<&AssetEntry> {
        self.entries.iter().find(|entry| entry.path == path)
    }

    pub fn by_kind(&self, kind: AssetKind) -> Vec<&AssetEntry> {
        self.entries
            .iter()
            .filter(|entry| entry.kind == kind)
            .collect()
    }

    pub fn images(&self) -> Vec<&AssetEntry> {
        self.by_kind(AssetKind::Image)
    }

    /// Case-insensitive substring search on the asset path.
    pub fn search(&self, query: &str) -> Vec<&AssetEntry> {
        let query = query.trim().to_ascii_lowercase();
        self.entries
            .iter()
            .filter(|entry| query.is_empty() || entry.path.to_ascii_lowercase().contains(&query))
            .collect()
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Walk one already-opened directory, appending regular files to `entries`.
///
/// `components` is the sequence of directory names between the scanned root and
/// the directory being walked. Unreadable entries and subdirectories are skipped
/// silently; only the root read error is surfaced by [`AssetIndex::scan`].
fn collect_files(
    read_dir: std::fs::ReadDir,
    components: &mut Vec<String>,
    depth: usize,
    entries: &mut Vec<AssetEntry>,
) {
    for item in read_dir {
        let entry = match item {
            Ok(entry) => entry,
            Err(_) => continue,
        };
        let file_name = entry.file_name();
        let name = file_name.to_string_lossy();
        if name.starts_with('.') {
            continue;
        }
        let file_type = match entry.file_type() {
            Ok(file_type) => file_type,
            Err(_) => continue,
        };
        // `DirEntry::file_type` does not follow links, so this skips symlinks
        // to both files and directories without touching their targets.
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            if depth >= MAX_SCAN_DEPTH || SKIPPED_DIR_NAMES.contains(&name.as_ref()) {
                continue;
            }
            components.push(name.into_owned());
            if let Ok(child_read_dir) = std::fs::read_dir(entry.path()) {
                collect_files(child_read_dir, components, depth + 1, entries);
            }
            components.pop();
        } else if file_type.is_file() {
            let path = join_relative(components, &name);
            let size_bytes = entry.metadata().map(|metadata| metadata.len()).unwrap_or(0);
            entries.push(AssetEntry {
                path,
                abs_path: entry.path(),
                kind: AssetKind::from_path(Path::new(name.as_ref())),
                size_bytes,
            });
        }
    }
}

/// Join directory components and a file name into a `/`-separated asset path.
fn join_relative(components: &[String], file_name: &str) -> String {
    let mut path = String::with_capacity(
        file_name.len() + components.iter().map(|c| c.len() + 1).sum::<usize>(),
    );
    for component in components {
        path.push_str(component);
        path.push('/');
    }
    path.push_str(file_name);
    path
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn touch(root: &Path, relative: &str, contents: &[u8]) -> PathBuf {
        let path = root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&path, contents).unwrap();
        path
    }

    fn asset_paths(index: &AssetIndex) -> Vec<&str> {
        index
            .entries
            .iter()
            .map(|entry| entry.path.as_str())
            .collect()
    }

    fn search_paths<'a>(index: &'a AssetIndex, query: &str) -> Vec<&'a str> {
        index
            .search(query)
            .into_iter()
            .map(|entry| entry.path.as_str())
            .collect()
    }

    #[test]
    fn classifies_common_extensions() {
        assert_eq!(AssetKind::from_path(Path::new("a.png")), AssetKind::Image);
        assert_eq!(AssetKind::from_path(Path::new("a.GLB")), AssetKind::Mesh);
        assert_eq!(AssetKind::from_path(Path::new("a.ogg")), AssetKind::Audio);
        assert_eq!(AssetKind::from_path(Path::new("a.ron")), AssetKind::Scene);
        assert_eq!(AssetKind::from_path(Path::new("a.xyz")), AssetKind::Other);
    }

    #[test]
    fn scans_nested_project_tree_with_slash_separated_paths() {
        let temp = tempfile::tempdir().unwrap();
        let assets = temp.path().join("assets");
        let hero = touch(&assets, "textures/hero.png", b"png-bytes");
        touch(&assets, "audio/loop.ogg", b"ogg-bytes!");
        touch(&assets, "models/robot.glb", b"glb");
        touch(&assets, ".git/config", b"[core]");
        touch(&assets, ".hidden.png", b"hidden");
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&hero, assets.join("textures/hero-link.png")).unwrap();
            std::os::unix::fs::symlink(assets.join("textures"), assets.join("linked")).unwrap();
        }

        let index = AssetIndex::scan(&assets);

        assert_eq!(index.error, None);
        assert_eq!(index.scanned_dir, assets);
        assert_eq!(
            asset_paths(&index),
            vec!["audio/loop.ogg", "models/robot.glb", "textures/hero.png"]
        );

        let entry = index.find("textures/hero.png").unwrap();
        assert_eq!(entry.kind, AssetKind::Image);
        assert_eq!(entry.size_bytes, 9);
        assert_eq!(entry.abs_path, hero);
        assert_eq!(entry.file_name(), "hero.png");
        assert!(entry.abs_path.is_file());
        assert_eq!(index.find("audio/loop.ogg").unwrap().kind, AssetKind::Audio);
        assert_eq!(
            index.find("models/robot.glb").unwrap().kind,
            AssetKind::Mesh
        );
    }

    #[test]
    fn skips_hidden_entries_and_build_directories() {
        let temp = tempfile::tempdir().unwrap();
        let assets = temp.path().join("assets");
        touch(&assets, "textures/visible.png", b"x");
        touch(&assets, ".hidden.png", b"x");
        touch(&assets, ".cache/secret.png", b"x");
        touch(&assets, "target/debug/cache.bin", b"x");
        touch(&assets, "build/out.bin", b"x");
        touch(&assets, "node_modules/pkg/icon.png", b"x");

        let index = AssetIndex::scan(&assets);

        assert_eq!(index.error, None);
        assert_eq!(asset_paths(&index), vec!["textures/visible.png"]);
    }

    #[test]
    fn missing_assets_directory_is_empty_with_error() {
        let temp = tempfile::tempdir().unwrap();
        let missing = temp.path().join("does-not-exist");

        let index = AssetIndex::scan(&missing);

        assert!(index.is_empty());
        assert_eq!(index.scanned_dir, missing);
        let error = index.error.expect("a missing directory must set an error");
        assert!(
            error.contains("cannot read assets directory"),
            "unexpected error: {error}"
        );
        assert!(
            error.contains("does-not-exist"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn entries_are_sorted_by_path_and_scans_are_deterministic() {
        let temp = tempfile::tempdir().unwrap();
        let assets = temp.path().join("assets");
        touch(&assets, "z.png", b"z");
        touch(&assets, "A.PNG", b"a");
        touch(&assets, "m/z.png", b"z");
        touch(&assets, "m/a.png", b"a");
        touch(&assets, "b.txt", b"b");

        let first = AssetIndex::scan(&assets);
        let second = AssetIndex::scan(&assets);

        let paths = asset_paths(&first);
        assert_eq!(paths, vec!["A.PNG", "b.txt", "m/a.png", "m/z.png", "z.png"]);
        let mut sorted = paths.clone();
        sorted.sort_unstable();
        assert_eq!(paths, sorted);
        assert_eq!(first.entries, second.entries);
    }

    #[test]
    fn search_filters_case_insensitively_and_kind_helpers_work() {
        let temp = tempfile::tempdir().unwrap();
        let assets = temp.path().join("assets");
        touch(&assets, "textures/Hero.PNG", b"x");
        touch(&assets, "audio/Loop.OGG", b"x");
        touch(&assets, "fonts/ui.ttf", b"x");
        touch(&assets, "models/Robot.GLB", b"x");
        touch(&assets, "notes.txt", b"x");

        let index = AssetIndex::scan(&assets);

        assert_eq!(index.search("").len(), 5);
        assert_eq!(search_paths(&index, "hero"), vec!["textures/Hero.PNG"]);
        assert_eq!(search_paths(&index, "HERO"), vec!["textures/Hero.PNG"]);
        assert_eq!(search_paths(&index, "png"), vec!["textures/Hero.PNG"]);
        assert!(index.search("does-not-exist").is_empty());
        assert_eq!(index.by_kind(AssetKind::Image).len(), 1);
        assert_eq!(index.images().len(), 1);
        assert_eq!(index.by_kind(AssetKind::Audio).len(), 1);
        assert_eq!(index.by_kind(AssetKind::Font).len(), 1);
        assert_eq!(index.by_kind(AssetKind::Mesh).len(), 1);
        assert_eq!(index.by_kind(AssetKind::Other).len(), 1);
        assert_eq!(
            search_paths(&index, ""),
            vec![
                "audio/Loop.OGG",
                "fonts/ui.ttf",
                "models/Robot.GLB",
                "notes.txt",
                "textures/Hero.PNG",
            ]
        );
    }

    #[test]
    fn refresh_picks_up_added_and_removed_files() {
        let temp = tempfile::tempdir().unwrap();
        let assets = temp.path().join("assets");
        let hero = touch(&assets, "textures/hero.png", b"x");
        let mut index = AssetIndex::scan(&assets);
        assert_eq!(asset_paths(&index), vec!["textures/hero.png"]);

        fs::remove_file(&hero).unwrap();
        touch(&assets, "sprites/new.png", b"x");
        index.refresh();

        assert_eq!(index.error, None);
        assert_eq!(index.scanned_dir, assets);
        assert_eq!(asset_paths(&index), vec!["sprites/new.png"]);
    }

    #[test]
    fn refresh_reports_error_when_directory_disappears() {
        let temp = tempfile::tempdir().unwrap();
        let assets = temp.path().join("assets");
        touch(&assets, "textures/hero.png", b"x");
        let mut index = AssetIndex::scan(&assets);
        assert!(index.error.is_none());

        fs::remove_dir_all(&assets).unwrap();
        index.refresh();

        assert!(index.is_empty());
        assert!(index.error.is_some());
    }

    #[test]
    fn caps_directory_recursion_depth() {
        let temp = tempfile::tempdir().unwrap();
        let assets = temp.path().join("assets");
        touch(&assets, "shallow.png", b"x");
        let mut deep = assets.clone();
        for _ in 0..40 {
            deep.push("d");
        }
        fs::create_dir_all(&deep).unwrap();
        fs::write(deep.join("deep.png"), b"x").unwrap();

        let index = AssetIndex::scan(&assets);

        assert_eq!(index.error, None);
        assert_eq!(asset_paths(&index), vec!["shallow.png"]);
    }

    #[cfg(unix)]
    #[test]
    fn unreadable_subdirectory_is_skipped_without_failing_the_scan() {
        use std::os::unix::fs::PermissionsExt;

        let temp = tempfile::tempdir().unwrap();
        let assets = temp.path().join("assets");
        touch(&assets, "visible.png", b"x");
        touch(&assets, "locked/secret.png", b"x");
        let locked = assets.join("locked");
        let mut permissions = fs::metadata(&locked).unwrap().permissions();
        permissions.set_mode(0o000);
        fs::set_permissions(&locked, permissions).unwrap();

        let index = AssetIndex::scan(&assets);

        let mut permissions = fs::metadata(&locked).unwrap().permissions();
        permissions.set_mode(0o755);
        fs::set_permissions(&locked, permissions).unwrap();

        assert_eq!(index.error, None);
        assert!(index.find("visible.png").is_some());
    }
}
