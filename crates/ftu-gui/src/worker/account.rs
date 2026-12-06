//! Signing in to an instance, staying signed in and signing out.

use std::{
    sync::{Arc, Weak},
    time::Duration,
};

use ftu_core::{
    api::{
        ApiError, http_client,
        models::{Profile, ServerConfig},
        server_config,
    },
    auth::{self, AuthError, SecretStore, Session, StoreError, open_store},
    config::Config,
    instance::InstanceUrl,
};

use super::Shared;
use crate::{
    model::Catalog,
    protocol::{Account, ConnectRequest, Event},
};

/// FitTrackee ends a session after 15 minutes without a request.
const KEEP_ALIVE: Duration = Duration::from_secs(5 * 60);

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
    let secrets_file = shared.dirs.secrets_file();
    tokio::task::spawn_blocking(move || open_store(&secrets_file, allow_file))
        .await
        .map_err(|e| Failure::Other(e.to_string()))?
        .map_err(Failure::from)
}

/// The account named in the configuration.
fn configured(config: &Config) -> Result<Option<(InstanceUrl, String)>, Failure> {
    let (Some(url), Some(email)) = (&config.instance_url, &config.email) else {
        return Ok(None);
    };
    let instance = InstanceUrl::parse(url).map_err(|e| Failure::Other(e.to_string()))?;
    Ok(Some((instance, email.clone())))
}

/// Fetches everything the interface shows and makes the session available to uploads.
async fn go_online(shared: &Shared, session: Arc<Session>) -> Result<(), Failure> {
    let client = session.client();
    let server = client.server_config().await?;
    if let Some(reason) = server.unsupported_reason() {
        return Err(Failure::Other(reason));
    }
    let profile = client.profile().await?;
    let sports = client.sports().await?;
    let equipment = client.equipment().await?;
    let instance = session.instance();
    let account = Account {
        instance_url: instance.to_string(),
        instance: instance.display_name(),
        email: session.email().to_owned(),
        password_saved: session.remembers_password(),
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

pub async fn restore(shared: Arc<Shared>, config: Config) {
    let result = async {
        let Some((instance, email)) = configured(&config)? else {
            shared.outbox.send(Event::SignedOut);
            return Ok(());
        };
        let session = if config.remember_password {
            let store = store(&shared, config.allow_password_file).await?;
            Session::restore(http_client()?, instance, email, store).await?
        } else {
            None
        };
        match session {
            Some(session) => go_online(&shared, session).await,
            None => {
                shared.outbox.send(Event::Expired { message: None });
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
            Failure::Expired(message) => Event::Expired {
                message: Some(message),
            },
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
    let email = request.email.trim().to_owned();
    let http = http_client()?;
    // Check the address and the keyring before sending the password anywhere.
    let server = server_config(&http, &instance).await?;
    if let Some(reason) = server.unsupported_reason() {
        return Err(Failure::Other(reason));
    }
    let remember = if request.remember {
        Some(store(shared, request.allow_password_file).await?)
    } else {
        // An earlier password must not stay behind. Without a keyring there is none.
        if let Ok(store) = store(shared, request.allow_password_file).await {
            auth::forget_password(store, &instance, &email).await?;
        }
        None
    };
    let session = Session::sign_in(http, instance, email, request.password, remember).await?;
    go_online(shared, session).await
}

/// Keeps the session from ending while the application is open.
pub async fn keep_alive(shared: Arc<Shared>) {
    // The session already reported as ended.
    let mut ended: Weak<Session> = Weak::new();
    loop {
        tokio::time::sleep(KEEP_ALIVE).await;
        let current = || async {
            let online = shared.online.read().await;
            online.as_ref().map(|o| o.session.clone())
        };
        let Some(session) = current().await else {
            continue;
        };
        if std::ptr::eq(ended.as_ptr(), Arc::as_ptr(&session)) {
            continue;
        }
        // Other errors, such as no network, may pass by themselves.
        if let Err(error @ ApiError::Unauthorized) = session.client().profile().await
            && current().await.is_some_and(|s| Arc::ptr_eq(&s, &session))
        {
            ended = Arc::downgrade(&session);
            shared.outbox.send(Event::Expired {
                message: Some(error.to_string()),
            });
        }
    }
}

async fn delete_stored_password(shared: &Shared, config: &Config) -> Result<(), Failure> {
    if let Some((instance, email)) = configured(config)?
        && config.remember_password
    {
        let store = store(shared, config.allow_password_file).await?;
        auth::forget_password(store, &instance, &email).await?;
    }
    Ok(())
}

fn message(failure: Failure) -> String {
    match failure {
        Failure::Keyring(message) | Failure::Expired(message) | Failure::Other(message) => message,
    }
}

pub async fn forget_password(shared: Arc<Shared>, config: Config) {
    let session = shared
        .online
        .read()
        .await
        .as_ref()
        .map(|o| o.session.clone());
    let result = match session {
        Some(session) => session.forget_password().await.map_err(Failure::from),
        None => delete_stored_password(&shared, &config).await,
    };
    shared.outbox.send(match result {
        Ok(()) => Event::PasswordForgotten,
        Err(failure) => Event::Problem(format!(
            "The stored password could not be removed: {}",
            message(failure)
        )),
    });
}

pub async fn disconnect(shared: Arc<Shared>, config: Config) {
    let online = shared.online.write().await.take();
    let warning = match online {
        Some(online) => online
            .session
            .sign_out()
            .await
            .err()
            .map(|error| format!("Disconnected, but not cleanly: {error}")),
        // Offline or signed out: a stored password still has to go.
        None => delete_stored_password(&shared, &config)
            .await
            .err()
            .map(|failure| {
                format!(
                    "The stored password could not be removed: {}",
                    message(failure)
                )
            }),
    };
    shared.outbox.send(Event::Disconnected { warning });
}
