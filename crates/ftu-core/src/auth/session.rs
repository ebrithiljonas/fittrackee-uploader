//! A connection to an instance: obtaining it, keeping its token valid and ending it.

use std::{sync::Arc, time::Duration};

use tokio::sync::Mutex;

use super::{
    AuthError,
    loopback::CallbackListener,
    oauth::{self, App, Pending},
    store::{SecretStore, Secrets, StoreError, TokenSet},
};
use crate::{
    api::{ApiClient, ApiError, TokenFuture, TokenSource},
    config::Config,
    instance::InstanceUrl,
};

/// Tokens are renewed this long before they actually expire.
const EXPIRY_MARGIN_SECONDS: i64 = 120;

/// An authorization in progress: show [`Authorization::url`] to the user, then await
/// [`Authorization::complete`]. Dropping either cancels it.
#[derive(Debug)]
pub struct Authorization {
    http: reqwest::Client,
    app: App,
    listener: CallbackListener,
    pending: Pending,
}

impl Authorization {
    pub async fn start(
        http: reqwest::Client,
        app: App,
        redirect_port: u16,
    ) -> Result<Self, AuthError> {
        let listener = CallbackListener::bind(redirect_port).await?;
        let pending = oauth::begin(&app, listener.port())?;
        Ok(Self {
            http,
            app,
            listener,
            pending,
        })
    }

    pub fn url(&self) -> &str {
        &self.pending.url
    }

    pub async fn complete(
        self,
        store: Arc<dyn SecretStore>,
        timeout: Duration,
    ) -> Result<Arc<Session>, AuthError> {
        let code = self.listener.wait(&self.pending.state, timeout).await?;
        let tokens = oauth::exchange(&self.http, &self.app, self.pending, code).await?;
        let session = Session::new(self.http, self.app, store, tokens);
        session.persist(&*session.tokens.lock().await).await?;
        Ok(Arc::new(session))
    }
}

#[derive(Debug)]
pub struct Session {
    http: reqwest::Client,
    app: App,
    store: Arc<dyn SecretStore>,
    /// Held across a refresh, so concurrent requests renew the token only once.
    tokens: Mutex<TokenSet>,
}

impl Session {
    fn new(http: reqwest::Client, app: App, store: Arc<dyn SecretStore>, tokens: TokenSet) -> Self {
        Self {
            http,
            app,
            store,
            tokens: Mutex::new(tokens),
        }
    }

    /// Resumes a stored connection, if there is one. Does not contact the server.
    pub async fn restore(
        http: reqwest::Client,
        instance: InstanceUrl,
        client_id: String,
        store: Arc<dyn SecretStore>,
    ) -> Result<Option<Arc<Self>>, AuthError> {
        let account = oauth::account(&instance, &client_id);
        let Some(secrets) = load(&store, account).await? else {
            return Ok(None);
        };
        let app = App {
            instance,
            client_id,
            client_secret: secrets.client_secret,
        };
        Ok(Some(Arc::new(Self::new(http, app, store, secrets.tokens))))
    }

    /// Resumes the connection named in the configuration, if it names one.
    pub async fn restore_configured(
        http: reqwest::Client,
        config: &Config,
        store: Arc<dyn SecretStore>,
    ) -> Result<Option<Arc<Self>>, AuthError> {
        let (Some(url), Some(client_id)) = (&config.instance_url, &config.client_id) else {
            return Ok(None);
        };
        let instance = InstanceUrl::parse(url).map_err(|e| AuthError::Protocol(e.to_string()))?;
        Self::restore(http, instance, client_id.clone(), store).await
    }

    pub fn app(&self) -> &App {
        &self.app
    }

    pub fn client(self: &Arc<Self>) -> ApiClient {
        ApiClient::new(self.http.clone(), self.app.instance.clone(), self.clone())
    }

    /// Forgets the connection. The local secrets are removed even if the server cannot be told,
    /// in which case the error is returned.
    pub async fn disconnect(&self) -> Result<(), AuthError> {
        let tokens = self.tokens.lock().await;
        let revoked = oauth::revoke(&self.http, &self.app, &tokens.access_token).await;
        let store = self.store.clone();
        let account = self.app.account();
        blocking(move || store.delete(&account)).await?;
        revoked
    }

    async fn persist(&self, tokens: &TokenSet) -> Result<(), AuthError> {
        let store = self.store.clone();
        let account = self.app.account();
        let secrets = Secrets {
            client_secret: self.app.client_secret.clone(),
            tokens: tokens.clone(),
        };
        blocking(move || store.save(&account, &secrets)).await?;
        Ok(())
    }

    async fn refresh_locked(&self, tokens: &mut TokenSet) -> Result<(), ApiError> {
        // Another process (the CLI next to the GUI) may have renewed the token already, which
        // revoked ours.
        let stored = load(&self.store, self.app.account())
            .await
            .map_err(|e| ApiError::Refresh(e.to_string()))?;
        match stored {
            Some(secrets) if secrets.tokens.access_token != tokens.access_token => {
                *tokens = secrets.tokens;
                if !expiring(tokens) {
                    return Ok(());
                }
            }
            _ => {}
        }
        let refresh_token = tokens.refresh_token.clone().ok_or(ApiError::Unauthorized)?;
        match oauth::refresh(&self.http, &self.app, &refresh_token).await {
            Ok(new) => {
                *tokens = new;
                // The old refresh token is gone, so keep going with the new one even if it
                // cannot be saved.
                if let Err(error) = self.persist(tokens).await {
                    tracing::error!(%error, "could not save the renewed token");
                }
                Ok(())
            }
            Err(AuthError::InvalidGrant | AuthError::InvalidClient) => Err(ApiError::Unauthorized),
            Err(error) => Err(ApiError::Refresh(error.to_string())),
        }
    }
}

fn expiring(tokens: &TokenSet) -> bool {
    tokens.expires_at - oauth::unix_now() < EXPIRY_MARGIN_SECONDS
}

impl TokenSource for Session {
    fn access_token(&self) -> TokenFuture<'_> {
        Box::pin(async move {
            let mut tokens = self.tokens.lock().await;
            if expiring(&tokens) {
                self.refresh_locked(&mut tokens).await?;
            }
            Ok(tokens.access_token.clone())
        })
    }

    fn renew<'a>(&'a self, rejected: &'a str) -> TokenFuture<'a> {
        Box::pin(async move {
            let mut tokens = self.tokens.lock().await;
            if tokens.access_token == rejected {
                self.refresh_locked(&mut tokens).await?;
            }
            if tokens.access_token == rejected {
                return Err(ApiError::Unauthorized);
            }
            Ok(tokens.access_token.clone())
        })
    }
}

async fn load(
    store: &Arc<dyn SecretStore>,
    account: String,
) -> Result<Option<Secrets>, StoreError> {
    let store = store.clone();
    blocking(move || store.load(&account)).await
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, StoreError> + Send + 'static,
) -> Result<T, StoreError> {
    tokio::task::spawn_blocking(work)
        .await
        .unwrap_or_else(|e| Err(StoreError::Keyring(e.to_string())))
}
