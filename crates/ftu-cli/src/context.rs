//! Settings and the stored connection, shared by all commands.

use std::sync::Arc;

use anyhow::{Context as _, Result, bail};
use ftu_core::{
    api::{ApiClient, http_client},
    auth::{SecretStore, Session, open_store},
    config::{AppDirs, Config},
    instance::InstanceUrl,
};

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
        open_store(&self.dirs.token_file(), self.config.allow_token_file)
            .context("cannot open the credential store (see `ftu login --insecure-token-file`)")
    }

    pub async fn session(&self) -> Result<Option<Arc<Session>>> {
        let (Some(url), Some(client_id)) = (&self.config.instance_url, &self.config.client_id)
        else {
            return Ok(None);
        };
        let instance = InstanceUrl::parse(url)?;
        Ok(Session::restore(http_client()?, instance, client_id.clone(), self.store()?).await?)
    }

    pub async fn client(&self) -> Result<ApiClient> {
        match self.session().await? {
            Some(session) => Ok(session.client()),
            None => bail!("not connected, run `ftu login` first"),
        }
    }
}
