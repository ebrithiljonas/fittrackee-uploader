use std::{
    fs, io,
    path::{Path, PathBuf},
    time::SystemTime,
};

use chrono::{DateTime, Utc};
use sha2::{Digest, Sha256};

use crate::{
    config::SortOrder,
    parse::{self, FileKind, MAX_PARSE_SIZE, ParseError, Summary},
};

const MAX_DEPTH: usize = 8;

/// Lists the workout files in `directory`, skipping hidden entries and anything below `exclude`
/// (the folder uploaded files are moved to). Linked directories are not followed.
pub fn scan(directory: &Path, recursive: bool, exclude: Option<&Path>) -> io::Result<Vec<PathBuf>> {
    let exclude = exclude.and_then(|p| p.canonicalize().ok());
    let mut found = Vec::new();
    let mut pending = vec![(directory.to_owned(), 0)];
    while let Some((current, depth)) = pending.pop() {
        let entries = match fs::read_dir(&current) {
            Ok(entries) => entries,
            // Only the chosen folder itself has to be readable.
            Err(error) if depth > 0 => {
                tracing::warn!(path = %current.display(), %error, "skipping folder");
                continue;
            }
            Err(error) => return Err(error),
        };
        for entry in entries.filter_map(Result::ok) {
            if entry.file_name().to_string_lossy().starts_with('.') {
                continue;
            }
            let path = entry.path();
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_dir() {
                let excluded = exclude
                    .as_ref()
                    .is_some_and(|e| path.canonicalize().is_ok_and(|p| &p == e));
                if recursive && !excluded && depth < MAX_DEPTH {
                    pending.push((path, depth + 1));
                }
            } else if path.is_file() && FileKind::from_path(&path).is_some() {
                found.push(path);
            }
        }
    }
    found.sort();
    Ok(found)
}

/// Identifies a file by content, so it is recognised after being renamed or copied.
pub fn content_hash(content: &[u8]) -> String {
    Sha256::digest(content)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub path: PathBuf,
    pub kind: FileKind,
    pub size: u64,
    pub modified: Option<DateTime<Utc>>,
    /// Empty if the file could not be read.
    pub hash: String,
    /// `Ok(None)` for formats without a preview.
    pub preview: Result<Option<Summary>, ParseError>,
}

impl Entry {
    /// Reads and parses a file. Problems are recorded in the entry rather than returned, so a bad
    /// file still shows up in the queue.
    pub fn load(path: PathBuf) -> Option<Self> {
        let kind = FileKind::from_path(&path)?;
        let metadata = fs::metadata(&path).ok();
        let size = metadata.as_ref().map_or(0, fs::Metadata::len);
        let modified = metadata
            .and_then(|m| m.modified().ok())
            .map(|time: SystemTime| DateTime::<Utc>::from(time));
        let (hash, preview) = if size > MAX_PARSE_SIZE {
            (String::new(), Err(ParseError::TooLarge))
        } else {
            match fs::read(&path) {
                Ok(content) => (content_hash(&content), parse::parse(kind, &content)),
                Err(e) => (String::new(), Err(ParseError::Invalid(e.to_string()))),
            }
        };
        Some(Self {
            path,
            kind,
            size,
            modified,
            hash,
            preview,
        })
    }

    pub fn summary(&self) -> Option<&Summary> {
        self.preview.as_ref().ok()?.as_ref()
    }

    pub fn file_name(&self) -> String {
        self.path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    }

    /// When the workout took place, or failing that when the file was written.
    pub fn date(&self) -> Option<DateTime<Utc>> {
        self.summary().and_then(|s| s.start).or(self.modified)
    }
}

pub fn sort(entries: &mut [Entry], order: SortOrder) {
    entries.sort_by(|a, b| {
        let by_date = a.date().cmp(&b.date());
        let by_date = match order {
            SortOrder::NewestFirst => by_date.reverse(),
            SortOrder::OldestFirst => by_date,
        };
        by_date.then_with(|| a.path.cmp(&b.path))
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_supported_files_only() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for file in [
            "b.FIT",
            "a.gpx",
            "notes.txt",
            ".hidden.fit",
            "sub/c.tcx",
            "done/d.fit",
        ] {
            let path = root.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, b"x").unwrap();
        }
        let names = |recursive, exclude: Option<&Path>| {
            scan(root, recursive, exclude)
                .unwrap()
                .iter()
                .map(|p| {
                    p.strip_prefix(root)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/")
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(names(false, None), ["a.gpx", "b.FIT"]);
        assert_eq!(
            names(true, Some(&root.join("done"))),
            ["a.gpx", "b.FIT", "sub/c.tcx"]
        );
        assert!(scan(&root.join("missing"), false, None).is_err());
    }

    #[test]
    fn hashes_content() {
        assert_eq!(
            content_hash(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
