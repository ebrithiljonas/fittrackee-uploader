//! Messages between the interface and the background worker. The interface only changes state and
//! sends [`Command`]s; everything that may block happens on the other side and comes back as an
//! [`Event`].

use std::{fmt, path::PathBuf};

use ftu_core::{
    config::Config,
    queue::{Disposition, Entry, Record},
    upload::Choices,
};

use crate::model::Catalog;

/// What the user entered to sign in.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct ConnectRequest {
    pub instance: String,
    pub email: String,
    pub password: String,
    pub remember: bool,
    pub allow_password_file: bool,
}

impl fmt::Debug for ConnectRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ConnectRequest")
            .field("instance", &self.instance)
            .field("remember", &self.remember)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone)]
pub struct UploadRequest {
    pub key: u64,
    pub entry: Entry,
    pub choices: Choices,
    pub sport_label: String,
    /// Decides what happens to the file afterwards.
    pub config: Config,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderTarget {
    Source,
    Uploaded,
}

impl FolderTarget {
    /// The setting this folder is stored in.
    pub fn setting(self, config: &mut Config) -> &mut Option<PathBuf> {
        match self {
            Self::Source => &mut config.source_dir,
            Self::Uploaded => &mut config.uploaded_dir,
        }
    }
}

#[derive(Debug)]
pub enum Command {
    /// Resume the connection named in the configuration.
    Restore(Config),
    Connect(ConnectRequest),
    CancelConnect,
    Disconnect(Config),
    /// Delete the stored password but stay signed in.
    ForgetPassword(Config),
    SaveConfig(Config),
    /// Read the source folder. Results carry the generation, so outdated ones can be ignored.
    Scan {
        config: Config,
        generation: u64,
    },
    Upload(Box<UploadRequest>),
    /// Remember a decision about a file across restarts.
    Remember {
        hash: String,
        file_name: String,
        disposition: Disposition,
    },
    Forget {
        hash: String,
    },
    PickFolder {
        target: FolderTarget,
        start: Option<PathBuf>,
    },
}

/// The connected account and what it offers.
#[derive(Debug, Clone)]
pub struct Account {
    /// Address as stored in the configuration.
    pub instance_url: String,
    /// Short form for display.
    pub instance: String,
    pub email: String,
    /// The password is stored, so signing in needs no further input.
    pub password_saved: bool,
    pub username: String,
    pub timezone: Option<String>,
    pub imperial_units: bool,
    pub catalog: Catalog,
}

/// What survived from earlier uploads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Memory {
    pub recent_titles: Vec<String>,
    pub last_sport_id: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct ScannedFile {
    pub entry: Entry,
    pub earlier: Option<Record>,
}

#[derive(Debug, Clone, Default)]
pub struct Uploaded {
    /// Nothing was sent, as this content had been sent before.
    pub sent_before: bool,
    /// What is missing or unconfirmed.
    pub shortfall: Option<String>,
    pub moved_to: Option<PathBuf>,
    /// The upload worked but filing the file away did not.
    pub move_error: Option<String>,
    /// The upload could not be followed to its end because the connection expired.
    pub expired: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub message: String,
    /// The user has to sign in again.
    pub expired: bool,
}

#[derive(Debug)]
pub enum Event {
    /// There is no stored connection.
    SignedOut,
    Online(Box<Account>),
    /// A stored connection exists but cannot be used right now.
    Offline {
        message: String,
    },
    /// The password is needed to go on.
    Expired {
        /// Why, if it is not simply because it was not stored.
        message: Option<String>,
    },
    ConnectFailed {
        message: String,
        /// No keyring is available, so the user may allow the password file.
        keyring: bool,
    },
    Disconnected {
        warning: Option<String>,
    },
    PasswordForgotten,
    ScanProgress {
        generation: u64,
        done: usize,
        total: usize,
    },
    Scanned {
        generation: u64,
        result: Result<Vec<ScannedFile>, String>,
    },
    Memory(Memory),
    UploadProgress {
        key: u64,
        percent: u8,
    },
    UploadFinished {
        key: u64,
        result: Result<Uploaded, Failure>,
    },
    FolderPicked {
        target: FolderTarget,
        path: PathBuf,
    },
    /// Something went wrong that is not tied to any of the above.
    Problem(String),
}
