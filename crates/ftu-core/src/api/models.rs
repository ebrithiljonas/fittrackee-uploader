//! Types exchanged with the FitTrackee API, 1.3.8 and newer. Responses carry many more fields than
//! we use; unknown ones are ignored so that server updates do not break the client.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

pub const TITLE_MAX_CHARS: usize = 255;
pub const NOTES_MAX_CHARS: usize = 500;
/// Pieces of equipment of type [`MISC_EQUIPMENT_TYPE`] allowed on one workout.
pub const MISC_EQUIPMENT_LIMIT: usize = 5;
pub const MISC_EQUIPMENT_TYPE: &str = "Misc";

/// Oldest supported server version.
pub const MINIMUM_VERSION: (u32, u32, u32) = (1, 3, 8);

/// Public instance configuration (`GET /api/config`).
#[derive(Debug, Clone, Deserialize)]
pub struct ServerConfig {
    pub version: String,
    /// Largest accepted workout file, in bytes.
    pub max_single_file_size: u64,
    /// Largest accepted archive, in bytes.
    pub max_zip_file_size: u64,
    /// Largest number of files in an archive.
    pub file_limit_import: u32,
}

impl ServerConfig {
    pub fn is_supported(&self) -> bool {
        parse_version(&self.version).is_some_and(|v| v >= MINIMUM_VERSION)
    }

    /// What to tell the user if the server is too old.
    pub fn unsupported_reason(&self) -> Option<String> {
        (!self.is_supported()).then(|| {
            let (major, minor, patch) = MINIMUM_VERSION;
            format!(
                "FitTrackee {} is too old, version {major}.{minor}.{patch} or newer is needed",
                self.version
            )
        })
    }
}

/// Major, minor and patch number of versions such as `1.4.0b2` or `1.10.1`.
fn parse_version(version: &str) -> Option<(u32, u32, u32)> {
    let mut parts = version.trim_start_matches('v').split('.').map(|part| {
        let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().ok()
    });
    let major = parts.next()??;
    let minor = parts.next()??;
    let patch = parts.next().unwrap_or(Some(0))?;
    Some((major, minor, patch))
}

#[derive(Debug, Clone, Deserialize)]
pub struct Profile {
    pub username: String,
    /// IANA time zone name. Dates of manually created workouts are interpreted in it.
    #[serde(default)]
    pub timezone: Option<String>,
    #[serde(default)]
    pub imperial_units: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Sport {
    pub id: u32,
    pub label: String,
    pub is_active: bool,
    #[serde(default)]
    pub is_active_for_user: bool,
    /// User chosen color as `#rrggbb`.
    #[serde(default)]
    pub color: Option<String>,
    #[serde(default)]
    pub default_equipments: Vec<Equipment>,
}

impl Sport {
    pub fn is_selectable(&self) -> bool {
        self.is_active && self.is_active_for_user
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct EquipmentType {
    pub id: u32,
    pub label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Equipment {
    pub id: String,
    pub label: String,
    pub equipment_type: EquipmentType,
    pub is_active: bool,
    #[serde(default)]
    pub default_for_sport_ids: Vec<u32>,
}

impl Equipment {
    pub fn is_misc(&self) -> bool {
        self.equipment_type.label == MISC_EQUIPMENT_TYPE
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    Private,
    FollowersOnly,
    Public,
}

/// Metadata sent along with an uploaded file.
#[derive(Debug, Clone, Default, Serialize)]
pub struct NewWorkout {
    pub sport_id: u32,
    /// Left out so that the server derives a title.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    /// `None` lets the server apply the default equipment of the sport; an empty list means no
    /// equipment at all.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub equipment_ids: Option<Vec<String>>,
    /// Visibility is left to the server (user and per-sport preferences) unless overridden.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workout_visibility: Option<Visibility>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub analysis_visibility: Option<Visibility>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub map_visibility: Option<Visibility>,
}

/// A workout without a file (`POST /api/workouts/no_gpx`). The server rejects unknown keys.
#[derive(Debug, Clone, Serialize)]
pub struct ManualWorkout {
    pub sport_id: u32,
    /// `%Y-%m-%d %H:%M` in the time zone of the user profile.
    pub workout_date: String,
    /// Seconds, greater than zero.
    pub duration: u64,
    /// Kilometres, greater than zero.
    pub distance: f64,
    /// Metres. Only accepted together with `descent`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ascent: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub descent: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub calories: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub equipment_ids: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workout_visibility: Option<Visibility>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Workout {
    pub id: String,
    #[serde(default)]
    pub title: Option<String>,
    pub sport_id: u32,
    /// Kilometres.
    #[serde(default)]
    pub distance: Option<f64>,
    #[serde(default)]
    pub workout_date: Option<String>,
}

/// File names mapped to the reason the server rejected them.
pub type FileErrors = BTreeMap<String, String>;

#[derive(Debug, Clone)]
pub enum UploadOutcome {
    Created(Vec<Workout>),
    /// Larger archives are processed in the background.
    Queued {
        task_id: String,
    },
    /// Part of an archive was imported. The imported workouts exist on the server.
    Partial {
        created: u32,
        errors: FileErrors,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Queued,
    InProgress,
    Successful,
    Errored,
    Aborted,
}

impl TaskStatus {
    pub fn is_finished(self) -> bool {
        matches!(self, Self::Successful | Self::Errored | Self::Aborted)
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct UploadTask {
    pub id: String,
    pub status: TaskStatus,
    /// Percent.
    #[serde(default)]
    pub progress: u8,
    #[serde(default)]
    pub files_count: u32,
    #[serde(default)]
    pub errored_files: TaskErrors,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct TaskErrors {
    /// Set when the archive as a whole could not be processed.
    #[serde(default)]
    pub archive: Option<String>,
    #[serde(default)]
    pub files: FileErrors,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config(version: &str) -> ServerConfig {
        ServerConfig {
            version: version.into(),
            max_single_file_size: 1,
            max_zip_file_size: 1,
            file_limit_import: 1,
        }
    }

    #[test]
    fn supports_1_3_8_and_newer() {
        for version in [
            "1.3.8", "1.3.10", "1.4.0b2", "1.4", "1.10.0", "2.0.0", "v1.4.1",
        ] {
            assert!(config(version).is_supported(), "{version}");
        }
        for version in ["1.3.7", "1.3", "1.2.9", "0.12.0", "garbage", "1.3.x", ""] {
            assert!(!config(version).is_supported(), "{version}");
        }
    }

    #[test]
    fn unset_metadata_is_not_sent() {
        let json = serde_json::to_string(&NewWorkout {
            sport_id: 5,
            title: Some("A \"quoted\" title's".into()),
            ..NewWorkout::default()
        })
        .unwrap();
        assert_eq!(json, r#"{"sport_id":5,"title":"A \"quoted\" title's"}"#);
    }
}
