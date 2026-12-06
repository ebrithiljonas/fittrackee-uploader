//! Client for the FitTrackee REST API, version 1.4.0b2 and newer.

mod client;
mod cookies;
mod error;
pub mod models;

pub use client::{
    ApiClient, SessionFuture, SessionSource, StaticSession, http_client, server_config,
};
pub use cookies::Cookies;
pub use error::ApiError;
