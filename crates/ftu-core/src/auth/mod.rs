//! Connecting to an instance with OAuth 2.0.

mod loopback;
mod oauth;
mod session;
mod store;

pub use loopback::CallbackListener;
pub use oauth::{App, SCOPES, account, app_registration_url, redirect_uri};
pub use session::{Authorization, Session};
pub use store::{
    FileStore, KeyringStore, MemoryStore, SecretStore, Secrets, StoreError, TokenSet, open_store,
};

#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    #[error(
        "port {port} is not available ({source}). Close the program using it or choose another \
         port in the settings and in the app registered on your instance"
    )]
    Bind { port: u16, source: std::io::Error },
    #[error("access was not granted")]
    Denied,
    #[error("no answer from the browser in time")]
    TimedOut,
    #[error("the authorization is no longer valid, please connect again")]
    InvalidGrant,
    #[error("the instance does not accept the client id and secret")]
    InvalidClient,
    #[error("could not reach the server: {0}")]
    Network(String),
    #[error("authorization failed: {0}")]
    Protocol(String),
    #[error(transparent)]
    Store(#[from] StoreError),
}
