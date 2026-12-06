//! A signed in account: obtaining the session, keeping it valid and ending it.
//!
//! The session cookies live in memory only. What can be stored is the password, and only if the
//! user asked for that.

use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicBool, Ordering},
};

use super::{
    AuthError,
    store::{SecretStore, Secrets, StoreError},
    web,
};
use crate::{
    api::{ApiClient, ApiError, Cookies, SessionFuture, SessionSource},
    instance::InstanceUrl,
};

/// Key under which the password of an account is stored.
pub fn account(instance: &InstanceUrl, email: &str) -> String {
    format!("{email}@{instance}")
}

/// Removes a remembered password, if there is one.
pub async fn forget_password(
    store: Arc<dyn SecretStore>,
    instance: &InstanceUrl,
    email: &str,
) -> Result<(), StoreError> {
    let account = account(instance, email);
    blocking(move || store.delete(&account)).await
}

#[derive(Debug)]
pub struct Session {
    http: reqwest::Client,
    instance: InstanceUrl,
    email: String,
    /// Where the password is remembered. Without one, an ended session stays ended.
    store: Option<Arc<dyn SecretStore>>,
    remembers: AtomicBool,
    cookies: Mutex<Option<Cookies>>,
    /// Held while signing in, so concurrent requests do it only once. Contains a stored password
    /// the server refused, which is not tried again.
    signing_in: tokio::sync::Mutex<Option<String>>,
}

impl Session {
    fn new(
        http: reqwest::Client,
        instance: InstanceUrl,
        email: String,
        store: Option<Arc<dyn SecretStore>>,
        cookies: Option<Cookies>,
    ) -> Self {
        Self {
            http,
            instance,
            email,
            remembers: AtomicBool::new(store.is_some()),
            store,
            cookies: Mutex::new(cookies),
            signing_in: tokio::sync::Mutex::new(None),
        }
    }

    /// Signs in with a password the user typed. It is kept only if a store to `remember` it in
    /// is given.
    pub async fn sign_in(
        http: reqwest::Client,
        instance: InstanceUrl,
        email: String,
        password: String,
        remember: Option<Arc<dyn SecretStore>>,
    ) -> Result<Arc<Self>, AuthError> {
        let cookies = web::login(&http, &instance, &email, &password).await?;
        if let Some(store) = remember.clone() {
            let account = account(&instance, &email);
            blocking(move || store.save(&account, &Secrets { password })).await?;
        }
        Ok(Arc::new(Self::new(
            http,
            instance,
            email,
            remember,
            Some(cookies),
        )))
    }

    /// Resumes an account whose password is remembered. Does not contact the server; that
    /// happens with the first request.
    pub async fn restore(
        http: reqwest::Client,
        instance: InstanceUrl,
        email: String,
        store: Arc<dyn SecretStore>,
    ) -> Result<Option<Arc<Self>>, AuthError> {
        if load(store.clone(), account(&instance, &email))
            .await?
            .is_none()
        {
            return Ok(None);
        }
        Ok(Some(Arc::new(Self::new(
            http,
            instance,
            email,
            Some(store),
            None,
        ))))
    }

    pub fn instance(&self) -> &InstanceUrl {
        &self.instance
    }

    pub fn email(&self) -> &str {
        &self.email
    }

    pub fn remembers_password(&self) -> bool {
        self.remembers.load(Ordering::SeqCst)
    }

    pub fn client(self: &Arc<Self>) -> ApiClient {
        ApiClient::new(self.http.clone(), self.instance.clone(), self.clone())
    }

    /// Deletes the stored password. The current session goes on until it ends.
    pub async fn forget_password(&self) -> Result<(), AuthError> {
        if let Some(store) = self.store.clone() {
            forget_password(store, &self.instance, &self.email).await?;
        }
        self.remembers.store(false, Ordering::SeqCst);
        Ok(())
    }

    /// Forgets the password and ends the session. The password is removed even if the server
    /// cannot be told, in which case the error is returned.
    pub async fn sign_out(&self) -> Result<(), AuthError> {
        // Nobody may sign in again in between.
        let _signing_in = self.signing_in.lock().await;
        let forgotten = self.forget_password().await;
        let cookies = self.current().take();
        let ended = match cookies {
            Some(cookies) => web::logout(&self.http, &self.instance, &cookies).await,
            None => Ok(()),
        };
        forgotten.and(ended)
    }

    fn current(&self) -> std::sync::MutexGuard<'_, Option<Cookies>> {
        self.cookies.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Signs in with the stored password.
    async fn sign_in_again(&self, refused: &mut Option<String>) -> Result<Cookies, ApiError> {
        let Some(store) = self.store.clone().filter(|_| self.remembers_password()) else {
            return Err(ApiError::Unauthorized);
        };
        // Read every time: the user may have stored a new one from the command line meanwhile.
        let secrets = load(store, account(&self.instance, &self.email))
            .await
            .map_err(|e| ApiError::SignIn(e.to_string()))?
            .ok_or(ApiError::Unauthorized)?;
        if refused.as_ref() == Some(&secrets.password) {
            return Err(ApiError::Unauthorized);
        }
        match web::login(&self.http, &self.instance, &self.email, &secrets.password).await {
            Ok(cookies) => {
                *self.current() = Some(cookies.clone());
                Ok(cookies)
            }
            Err(AuthError::InvalidCredentials) => {
                // Trying again would only run into the rate limit.
                *refused = Some(secrets.password);
                Err(ApiError::Unauthorized)
            }
            Err(AuthError::RateLimited) => Err(ApiError::RateLimited),
            Err(error) => Err(ApiError::SignIn(error.to_string())),
        }
    }
}

impl SessionSource for Session {
    fn cookies(&self) -> SessionFuture<'_> {
        Box::pin(async move {
            if let Some(cookies) = self.current().clone() {
                return Ok(cookies);
            }
            let mut refused = self.signing_in.lock().await;
            if let Some(cookies) = self.current().clone() {
                return Ok(cookies);
            }
            self.sign_in_again(&mut refused).await
        })
    }

    fn renew<'a>(&'a self, rejected: &'a Cookies) -> SessionFuture<'a> {
        Box::pin(async move {
            let mut refused = self.signing_in.lock().await;
            {
                let mut current = self.current();
                match current.as_ref() {
                    // Someone else was quicker.
                    Some(cookies) if cookies != rejected => return Ok(cookies.clone()),
                    _ => *current = None,
                }
            }
            self.sign_in_again(&mut refused).await
        })
    }

    fn update(&self, used: &Cookies, new: Cookies) {
        let mut current = self.current();
        // A late answer must not replace a newer session.
        if current.as_ref() == Some(used) {
            *current = Some(new);
        }
    }
}

async fn load(store: Arc<dyn SecretStore>, account: String) -> Result<Option<Secrets>, StoreError> {
    blocking(move || store.load(&account)).await
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, StoreError> + Send + 'static,
) -> Result<T, StoreError> {
    tokio::task::spawn_blocking(work)
        .await
        .unwrap_or_else(|e| Err(StoreError::Keyring(e.to_string())))
}
