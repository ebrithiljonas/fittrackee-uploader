//! Settings and the stored connection, shared by all commands.

use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use ftu_core::{
    api::{ApiClient, http_client},
    auth::{SecretStore, Session, open_store},
    config::{AppDirs, Config},
    instance::InstanceUrl,
};

use crate::password;

pub struct Context {
    pub dirs: AppDirs,
    pub config: Config,
}

impl Context {
    pub fn load() -> Result<Self> {
        let dirs = AppDirs::discover()?;
        let config = Config::load(&dirs.config_file())?;
        Ok(Self { dirs, config })
    }

    pub fn save(&self) -> Result<()> {
        Ok(self.config.save(&self.dirs.config_file())?)
    }

    pub fn store(&self) -> Result<Arc<dyn SecretStore>> {
        open_store(&self.dirs.secrets_file(), self.config.allow_password_file)
            .context("cannot open the credential store (see `ftu login --insecure-password-file`)")
    }

    /// The account named in the configuration.
    pub fn account(&self) -> Result<Option<(InstanceUrl, String)>> {
        let (Some(url), Some(email)) = (&self.config.instance_url, &self.config.email) else {
            return Ok(None);
        };
        Ok(Some((InstanceUrl::parse(url)?, email.clone())))
    }

    /// Uses the remembered password, or asks for it.
    pub async fn session(&self) -> Result<Arc<Session>> {
        let Some((instance, email)) = self.account()? else {
            bail!("not connected, run `ftu login` first");
        };
        let http = http_client()?;
        if self.config.remember_password
            && let Some(session) =
                Session::restore(http.clone(), instance.clone(), email.clone(), self.store()?)
                    .await?
        {
            return Ok(session);
        }
        let password = password::read(&email, false)?;
        Ok(Session::sign_in(http, instance, email, password, None).await?)
    }

    pub async fn client(&self) -> Result<ApiClient> {
        Ok(self.session().await?.client())
    }
}
