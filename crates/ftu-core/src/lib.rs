//! Core logic of the FitTrackee uploader. Contains no GUI code.

pub mod api;
pub mod auth;
pub mod config;
pub mod instance;
pub mod parse;
pub mod queue;
pub mod upload;

/// Identifies the application to FitTrackee and map tile servers.
pub const USER_AGENT: &str = concat!(
    "fittrackee-uploader/",
    env!("CARGO_PKG_VERSION"),
    " (+",
    env!("CARGO_PKG_REPOSITORY"),
    ")"
);
