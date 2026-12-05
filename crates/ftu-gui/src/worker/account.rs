//! Obtaining, resuming and ending the connection to an instance.

use std::{sync::Arc, time::Duration};

use ftu_core::{
    api::{
        ApiError, http_client,
        models::{Profile, ServerConfig},
        server_config,
    },
    auth::{self, App, AuthError, Authorization, SecretStore, Session, StoreError, open_store},
    config::Config,
    instance::InstanceUrl,
};

use super::Shared;
use crate::{
    model::Catalog,
    protocol::{Account, ConnectRequest, Event},
};

const CONSENT_TIMEOUT: Duration = Duration::from_secs(300);

/// What uploads need.
#[derive(Debug, Clone)]
pub struct Online {
    pub session: Arc<Session>,
    pub profile: Profile,
    pub server: ServerConfig,
}

enum Failure {
    Keyring(String),
    Expired(String),
    Other(String),
}

impl From<AuthError> for Failure {
    fn from(error: AuthError) -> Self {
        match error {
            AuthError::Store(StoreError::NoKeyring(_)) => Self::Keyring(error.to_string()),
            _ => Self::Other(error.to_string()),
        }
    }
}

impl From<StoreError> for Failure {
    fn from(error: StoreError) -> Self {
        AuthError::from(error).into()
    }
}

impl From<ApiError> for Failure {
    fn from(error: ApiError) -> Self {
        match error {
            ApiError::Unauthorized => Self::Expired(error.to_string()),
            _ => Self::Other(error.to_string()),
        }
    }
}

async fn store(shared: &Shared, allow_file: bool) -> Result<Arc<dyn SecretStore>, Failure> {
    let token_file = shared.dirs.token_file();
    tokio::task::spawn_blocking(move || open_store(&token_file, allow_file))
        .await
        .map_err(|e| Failure::Other(e.to_string()))?
        .map_err(Failure::from)
}

async fn restore_session(
    shared: &Shared,
    config: &Config,
) -> Result<Option<Arc<Session>>, Failure> {
    let (Some(url), Some(client_id)) = (&config.instance_url, &config.client_id) else {
        return Ok(None);
    };
    let instance = InstanceUrl::parse(url).map_err(|e| Failure::Other(e.to_string()))?;
    let store = store(shared, config.allow_token_file).await?;
    let http = http_client()?;
    Ok(Session::restore(http, instance, client_id.clone(), store).await?)
}

/// Fetches everything the interface shows and makes the session available to uploads.
async fn go_online(shared: &Shared, session: Arc<Session>) -> Result<(), Failure> {
    let client = session.client();
    let server = client.server_config().await?;
    if !server.is_supported() {
        return Err(Failure::Other(unsupported(&server)));
    }
    let profile = client.profile().await?;
    let sports = client.sports().await?;
    let equipment = client.equipment().await?;
    let app = session.app();
    let account = Account {
        instance_url: app.instance.to_string(),
        instance: app.instance.display_name(),
        client_id: app.client_id.clone(),
        username: profile.username.clone(),
        timezone: profile.timezone.clone(),
        imperial_units: profile.imperial_units,
        catalog: Catalog { sports, equipment },
    };
    *shared.online.write().await = Some(Online {
        session,
        profile,
        server,
    });
    shared.outbox.send(Event::Online(Box::new(account)));
    Ok(())
}

fn unsupported(server: &ServerConfig) -> String {
    format!(
        "FitTrackee {} is too old, version 1.4.0 or newer is needed",
        server.version
    )
}

pub async fn restore(shared: Arc<Shared>, config: Config) {
    let result = async {
        match restore_session(&shared, &config).await? {
            Some(session) => go_online(&shared, session).await,
            None => {
                shared.outbox.send(Event::SignedOut);
                Ok(())
            }
        }
    }
    .await;
    if let Err(failure) = result {
        shared.outbox.send(match failure {
            Failure::Keyring(message) => Event::ConnectFailed {
                message,
                keyring: true,
            },
            Failure::Expired(message) => Event::Expired { message },
            Failure::Other(message) => Event::Offline { message },
        });
    }
}

pub async fn connect(shared: Arc<Shared>, request: ConnectRequest) {
    if let Err(failure) = try_connect(&shared, request).await {
        let (message, keyring) = match failure {
            Failure::Keyring(message) => (message, true),
            Failure::Expired(message) | Failure::Other(message) => (message, false),
        };
        shared
            .outbox
            .send(Event::ConnectFailed { message, keyring });
    }
}

async fn try_connect(shared: &Shared, request: ConnectRequest) -> Result<(), Failure> {
    let instance =
        InstanceUrl::parse(&request.instance).map_err(|e| Failure::Other(e.to_string()))?;
    let client_id = request.client_id.trim().to_owned();
    let http = http_client()?;
    // Check the address and the keyring before sending the user to the browser.
    let server = server_config(&http, &instance).await?;
    if !server.is_supported() {
        return Err(Failure::Other(unsupported(&server)));
    }
    let store = store(shared, request.allow_token_file).await?;
    let mut client_secret = request.client_secret.trim().to_owned();
    if client_secret.is_empty() {
        let account = auth::account(&instance, &client_id);
        let lookup = store.clone();
        let stored = tokio::task::spawn_blocking(move || lookup.load(&account))
            .await
            .map_err(|e| Failure::Other(e.to_string()))??;
        client_secret = stored
            .map(|s| s.client_secret)
            .ok_or_else(|| Failure::Other("Enter the client secret of the app.".into()))?;
    }
    let app = App {
        instance,
        client_id,
        client_secret,
    };
    let authorization = Authorization::start(http, app, request.redirect_port).await?;
    shared.outbox.send(Event::Authorize {
        url: authorization.url().to_owned(),
    });
    let session = authorization.complete(store, CONSENT_TIMEOUT).await?;
    go_online(shared, session).await
}

pub async fn disconnect(shared: Arc<Shared>, config: Config) {
    let online = shared.online.write().await.take();
    let session = match online {
        Some(online) => Ok(Some(online.session)),
        // Offline or expired: the stored secrets still have to go.
        None => restore_session(&shared, &config).await,
    };
    let warning = match session {
        Ok(Some(session)) => session.disconnect().await.err().map(|error| {
            format!("Signed out here, but the server could not revoke the token: {error}")
        }),
        Ok(None) => None,
        Err(Failure::Keyring(message) | Failure::Expired(message) | Failure::Other(message)) => {
            Some(format!(
                "The stored credentials could not be removed: {message}"
            ))
        }
    };
    shared.outbox.send(Event::Disconnected { warning });
}
