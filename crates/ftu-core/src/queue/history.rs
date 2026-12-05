//! What happened to files in earlier runs, and the small conveniences remembered between them.

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::config::write_atomically;

pub const MAX_RECENT_TITLES: usize = 200;

#[derive(Debug, thiserror::Error)]
pub enum HistoryError {
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("{path} is damaged: {message}")]
    Invalid { path: PathBuf, message: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Disposition {
    Uploaded,
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub disposition: Disposition,
    pub file_name: String,
    pub at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct History {
    /// Keyed by content hash.
    files: BTreeMap<String, Record>,
    /// Most recently used first.
    recent_titles: Vec<String>,
    pub last_sport_id: Option<u32>,
}

impl History {
    pub fn load(path: &Path) -> Result<Self, HistoryError> {
        match fs::read(path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|e| HistoryError::Invalid {
                path: path.to_owned(),
                message: e.to_string(),
            }),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(source) => Err(HistoryError::Io {
                path: path.to_owned(),
                source,
            }),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), HistoryError> {
        let bytes = serde_json::to_vec(self).map_err(|e| HistoryError::Invalid {
            path: path.to_owned(),
            message: e.to_string(),
        })?;
        write_atomically(path, &bytes).map_err(|source| HistoryError::Io {
            path: path.to_owned(),
            source,
        })
    }

    pub fn get(&self, hash: &str) -> Option<&Record> {
        self.files.get(hash)
    }

    pub fn record(&mut self, hash: &str, file_name: &str, disposition: Disposition) {
        if hash.is_empty() {
            return;
        }
        self.files.insert(
            hash.to_owned(),
            Record {
                disposition,
                file_name: file_name.to_owned(),
                at: Utc::now(),
            },
        );
    }

    pub fn forget(&mut self, hash: &str) {
        self.files.remove(hash);
    }

    pub fn recent_titles(&self) -> &[String] {
        &self.recent_titles
    }

    pub fn remember_title(&mut self, title: &str) {
        let title = title.trim();
        if title.is_empty() {
            return;
        }
        self.recent_titles.retain(|t| t != title);
        self.recent_titles.insert(0, title.to_owned());
        self.recent_titles.truncate(MAX_RECENT_TITLES);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("state.json");
        let mut history = History::load(&path).unwrap();
        history.record("h1", "a.fit", Disposition::Uploaded);
        history.record("", "unreadable.fit", Disposition::Skipped);
        history.last_sport_id = Some(5);
        history.save(&path).unwrap();
        let loaded = History::load(&path).unwrap();
        assert_eq!(loaded, history);
        assert!(loaded.get("").is_none());
    }

    #[test]
    fn keeps_a_bounded_list_of_distinct_titles() {
        let mut history = History::default();
        for i in 0..MAX_RECENT_TITLES + 5 {
            history.remember_title(&format!("t{i}"));
        }
        history.remember_title(" t10 ");
        history.remember_title("");
        assert_eq!(history.recent_titles().len(), MAX_RECENT_TITLES);
        assert_eq!(history.recent_titles()[0], "t10");
        assert_eq!(
            history
                .recent_titles()
                .iter()
                .filter(|t| *t == "t10")
                .count(),
            1
        );
    }
}
