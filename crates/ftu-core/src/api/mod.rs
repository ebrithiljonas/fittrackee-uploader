//! Client for the FitTrackee REST API, version 1.4 and newer.

mod client;
mod error;
pub mod models;

pub use client::{ApiClient, StaticToken, TokenFuture, TokenSource, http_client, server_config};
pub use error::ApiError;
