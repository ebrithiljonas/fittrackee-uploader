//! User settings, stored as TOML. Secrets never go in here.

use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

pub const DEFAULT_TILE_URL: &str = "https://tile.openstreetmap.org/{z}/{x}/{y}.png";

/// Overrides the configuration directory, mainly for tests and portable setups.
pub const CONFIG_DIR_VARIABLE: &str = "FTU_CONFIG_DIR";

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("no configuration directory is available for this user")]
    NoDirectory,
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("{path} is not a valid configuration file: {message}")]
    Invalid { path: PathBuf, message: String },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortOrder {
    #[default]
    NewestFirst,
    OldestFirst,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub instance_url: Option<String>,
    /// Set while signed in, or until the user disconnects.
    pub email: Option<String>,
    /// Keep the password, so signing in needs no further input.
    pub remember_password: bool,
    /// Keep the password in a file only readable by the user, for systems without a keyring.
    pub allow_password_file: bool,

    pub source_dir: Option<PathBuf>,
    pub recursive: bool,
    pub sort: SortOrder,
    pub auto_skip_unreadable: bool,

    pub move_after_upload: bool,
    pub uploaded_dir: Option<PathBuf>,
    pub rename_after_upload: bool,
    pub add_stats_to_notes: bool,
    /// Announce successful uploads. Problems are always announced.
    pub notify_uploads: bool,

    pub theme: Theme,
    pub tile_url: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            instance_url: None,
            email: None,
            remember_password: true,
            allow_password_file: false,
            source_dir: None,
            recursive: false,
            sort: SortOrder::default(),
            auto_skip_unreadable: false,
            move_after_upload: false,
            uploaded_dir: None,
            rename_after_upload: false,
            add_stats_to_notes: false,
            notify_uploads: true,
            theme: Theme::default(),
            tile_url: DEFAULT_TILE_URL.to_owned(),
        }
    }
}

impl Config {
    /// A missing file yields the defaults. A broken one is an error, so that it does not get
    /// overwritten and the user's settings lost.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        match fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).map_err(|e| ConfigError::Invalid {
                path: path.to_owned(),
                message: e.to_string(),
            }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(source) => Err(ConfigError::Io {
                path: path.to_owned(),
                source,
            }),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        let text = toml::to_string_pretty(self).map_err(|e| ConfigError::Invalid {
            path: path.to_owned(),
            message: e.to_string(),
        })?;
        write_atomically(path, text.as_bytes()).map_err(|source| ConfigError::Io {
            path: path.to_owned(),
            source,
        })
    }
}

/// Locations of the application's files.
#[derive(Debug, Clone)]
pub struct AppDirs {
    pub config: PathBuf,
    pub data: PathBuf,
    pub cache: PathBuf,
}

impl AppDirs {
    pub fn discover() -> Result<Self, ConfigError> {
        if let Some(root) = std::env::var_os(CONFIG_DIR_VARIABLE).filter(|v| !v.is_empty()) {
            return Ok(Self::under(Path::new(&root)));
        }
        let dirs = directories::ProjectDirs::from("", "", "fittrackee-uploader")
            .ok_or(ConfigError::NoDirectory)?;
        Ok(Self {
            config: dirs.config_dir().to_owned(),
            data: dirs.data_dir().to_owned(),
            cache: dirs.cache_dir().to_owned(),
        })
    }

    pub fn under(root: &Path) -> Self {
        Self {
            config: root.to_owned(),
            data: root.join("data"),
            cache: root.join("cache"),
        }
    }

    pub fn config_file(&self) -> PathBuf {
        self.config.join("config.toml")
    }

    pub fn state_file(&self) -> PathBuf {
        self.data.join("state.json")
    }

    pub fn secrets_file(&self) -> PathBuf {
        self.data.join("credentials.json")
    }

    pub fn tile_cache(&self) -> PathBuf {
        self.cache.join("tiles")
    }
}

/// Replaces `path` in one step, so a crash never leaves half a file behind. The new file is only
/// accessible by the current user on Unix.
pub(crate) fn write_atomically(path: &Path, content: &[u8]) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent)?;
    let mut name = path.file_name().unwrap_or_default().to_owned();
    name.push(format!(".{}.tmp", std::process::id()));
    let temporary = parent.join(name);

    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let result = options.open(&temporary).and_then(|mut file| {
        file.write_all(content)?;
        file.sync_all()?;
        fs::rename(&temporary, path)
    });
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_fills_in_missing_fields() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("nested/config.toml");
        assert_eq!(Config::load(&path).unwrap(), Config::default());

        let config = Config {
            instance_url: Some("https://fit.example.org/".into()),
            source_dir: Some("/media/watch/Activity".into()),
            theme: Theme::Dark,
            ..Config::default()
        };
        config.save(&path).unwrap();
        assert_eq!(Config::load(&path).unwrap(), config);

        fs::write(&path, "recursive = true\n").unwrap();
        let partial = Config::load(&path).unwrap();
        assert!(partial.recursive);
        assert!(partial.remember_password);
    }

    #[test]
    fn refuses_to_load_a_broken_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        fs::write(&path, "recursive = \"maybe").unwrap();
        assert!(matches!(
            Config::load(&path),
            Err(ConfigError::Invalid { .. })
        ));
    }

    #[cfg(unix)]
    #[test]
    fn files_are_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("secret");
        write_atomically(&path, b"x").unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
