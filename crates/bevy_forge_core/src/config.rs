//! Persistent editor preferences (recent projects, grid, autosave interval).

use crate::error::ConfigError;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const CONFIG_FILE: &str = "config.ron";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct EditorConfig {
    pub recent_projects: Vec<PathBuf>,
    pub last_project: Option<PathBuf>,
    pub show_grid: bool,
    pub snap_to_grid: bool,
    pub grid_size: f32,
    pub show_assets: bool,
    pub autosave_secs: u64,
    pub welcome_dismissed: bool,
}

impl Default for EditorConfig {
    fn default() -> Self {
        Self {
            recent_projects: Vec::new(),
            last_project: None,
            show_grid: true,
            snap_to_grid: false,
            grid_size: 1.0,
            show_assets: true,
            autosave_secs: 60,
            welcome_dismissed: false,
        }
    }
}

impl EditorConfig {
    /// Platform config directory, honouring `XDG_CONFIG_HOME` on Unix.
    pub fn config_dir() -> Option<PathBuf> {
        if let Some(dir) = std::env::var_os("XDG_CONFIG_HOME") {
            if !dir.is_empty() {
                return Some(PathBuf::from(dir).join("bevy-forge"));
            }
        }
        std::env::var_os("HOME")
            .filter(|home| !home.is_empty())
            .map(|home| PathBuf::from(home).join(".config/bevy-forge"))
    }

    pub fn config_path() -> Option<PathBuf> {
        Self::config_dir().map(|dir| dir.join(CONFIG_FILE))
    }

    /// Load the config, returning defaults when the file is missing or unreadable.
    pub fn load_lossy() -> Self {
        Self::config_path()
            .and_then(|path| Self::load_from(&path).ok())
            .unwrap_or_default()
    }

    pub fn load_from(path: &Path) -> Result<Self, ConfigError> {
        let text = std::fs::read_to_string(path).map_err(|source| ConfigError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        ron::from_str(&text).map_err(|source| ConfigError::Parse {
            path: path.to_path_buf(),
            source,
        })
    }

    pub fn save(&self) -> Result<(), ConfigError> {
        let Some(path) = Self::config_path() else {
            return Ok(());
        };
        self.save_to(&path)
    }

    pub fn save_to(&self, path: &Path) -> Result<(), ConfigError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|source| ConfigError::Io {
                path: parent.to_path_buf(),
                source,
            })?;
        }
        let pretty = ron::ser::PrettyConfig::default()
            .new_line("\n".to_string())
            .indentor("  ".to_string());
        let text = ron::ser::to_string_pretty(self, pretty)?;
        std::fs::write(path, text).map_err(|source| ConfigError::Io {
            path: path.to_path_buf(),
            source,
        })
    }

    /// Record a project as most-recent, deduplicating and capping the list.
    pub fn push_recent(&mut self, project: &Path) {
        let project = project.to_path_buf();
        self.recent_projects.retain(|entry| entry != &project);
        self.recent_projects.insert(0, project.clone());
        self.recent_projects.truncate(10);
        self.last_project = Some(project);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_config() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("config.ron");
        let mut config = EditorConfig::default();
        config.push_recent(Path::new("/tmp/game-one"));
        config.push_recent(Path::new("/tmp/game-two"));
        config.push_recent(Path::new("/tmp/game-one"));
        assert_eq!(config.recent_projects.len(), 2);
        assert_eq!(config.recent_projects[0], PathBuf::from("/tmp/game-one"));
        config.save_to(&path).unwrap();
        let loaded = EditorConfig::load_from(&path).unwrap();
        assert_eq!(loaded, config);
    }

    #[test]
    fn missing_config_is_default() {
        assert!(EditorConfig::load_from(Path::new("/definitely/not/here.ron")).is_err());
    }
}
