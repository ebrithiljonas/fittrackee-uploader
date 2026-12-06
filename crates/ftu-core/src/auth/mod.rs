//! Signing in to an instance with email and password, the way its web interface does.

mod session;
mod store;
mod web;

pub use session::{Session, account, forget_password};
pub use store::{
    FileStore, KeyringStore, MemoryStore, SecretStore, Secrets, StoreError, open_store,
};

#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    #[error("email or password is wrong, or the account is not active")]
    InvalidCredentials,
    #[error("this FitTrackee version signs in differently, version 1.4.0b2 or newer is needed")]
    Unsupported,
    #[error("too many requests, please wait a moment and try again")]
    RateLimited,
    #[error("the server redirects to {0}, please use that address instead")]
    Redirected(String),
    #[error("could not reach the server: {0}")]
    Network(String),
    #[error("signing in failed: {0}")]
    Server(String),
    #[error(transparent)]
    Store(#[from] StoreError),
}
