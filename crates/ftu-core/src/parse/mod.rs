//! Local reading of workout files, for previews and for workouts without positions.

mod fit;
mod summary;
mod xml;

use std::{panic, path::Path};

pub use summary::{Bounds, GeoPoint, SportHint, Summary};

/// Larger files are not read; the server's own limit is far lower.
pub const MAX_PARSE_SIZE: u64 = 64 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Fit,
    Gpx,
    Tcx,
    Kml,
    Kmz,
    Zip,
}

impl FileKind {
    pub fn from_path(path: &Path) -> Option<Self> {
        let extension = path.extension()?.to_str()?.to_ascii_lowercase();
        Some(match extension.as_str() {
            "fit" => Self::Fit,
            "gpx" => Self::Gpx,
            "tcx" => Self::Tcx,
            "kml" => Self::Kml,
            "kmz" => Self::Kmz,
            "zip" => Self::Zip,
            _ => return None,
        })
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Fit => "fit",
            Self::Gpx => "gpx",
            Self::Tcx => "tcx",
            Self::Kml => "kml",
            Self::Kmz => "kmz",
            Self::Zip => "zip",
        }
    }

    /// Whether the server can only take a recording of this kind that has positions, so one
    /// without has to be entered as a manual workout.
    pub fn may_lack_positions(self) -> bool {
        matches!(self, Self::Fit | Self::Tcx)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ParseError {
    #[error("the file could not be read: {0}")]
    Invalid(String),
    #[error("the file contains no activity")]
    NoActivity,
    #[error("the file is too large to read")]
    TooLarge,
}

/// Reads a workout file. `Ok(None)` means the format has no local preview (KML, KMZ, ZIP) but
/// can still be uploaded.
pub fn parse(kind: FileKind, content: &[u8]) -> Result<Option<Summary>, ParseError> {
    if content.len() as u64 > MAX_PARSE_SIZE {
        return Err(ParseError::TooLarge);
    }
    let parser = match kind {
        FileKind::Fit => fit::parse,
        FileKind::Gpx => xml::parse_gpx,
        FileKind::Tcx => xml::parse_tcx,
        FileKind::Kml | FileKind::Kmz | FileKind::Zip => return Ok(None),
    };
    // Files come from outside; a bug in a parser must not take the application down.
    panic::catch_unwind(|| parser(content))
        .unwrap_or_else(|_| Err(ParseError::Invalid("the parser failed".into())))
        .map(Some)
}
