//! `login`, `logout` and `status`.

use std::{io::BufRead, time::Duration};

use anyhow::{Context as _, Result, bail};
use clap::Args;
use ftu_core::{
    api::{http_client, server_config},
    auth::{self, App, Authorization},
    instance::InstanceUrl,
};

use crate::context::Context;

const CONSENT_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Debug, Args)]
pub struct Login {
    /// Address of the FitTrackee instance.
    #[arg(long)]
    instance: Option<String>,
    /// Client id of the app registered on the instance.
    #[arg(long)]
    client_id: Option<String>,
    /// Read the client secret from standard input. Otherwise it is taken from FTU_CLIENT_SECRET
    /// or asked for.
    #[arg(long)]
    client_secret_stdin: bool,
    /// Local port of the redirect URI registered on the instance.
    #[arg(long)]
    port: Option<u16>,
    /// Only print the authorization address.
    #[arg(long)]
    no_browser: bool,
    /// Keep tokens in a private, unencrypted file if no system keyring is available.
    #[arg(long)]
    insecure_token_file: bool,
}

pub async fn login(mut context: Context, args: Login) -> Result<()> {
    let instance = args
        .instance
        .or_else(|| context.config.instance_url.clone())
        .context("--instance is required")?;
    let instance = InstanceUrl::parse(&instance)?;
    let client_id = args
        .client_id
        .or_else(|| context.config.client_id.clone())
        .context("--client-id is required")?;
    if let Some(port) = args.port {
        context.config.redirect_port = port;
    }
    context.config.allow_token_file |= args.insecure_token_file;
    let port = context.config.redirect_port;

    if instance.is_insecure() {
        eprintln!("warning: {instance} is not encrypted; your tokens can be read on the network");
    }
    let http = http_client()?;
    let server = server_config(&http, &instance).await?;
    if !server.is_supported() {
        bail!(
            "FitTrackee {} is too old, 1.4.0 or newer is needed",
            server.version
        );
    }
    // Fail now rather than after the user has gone through the browser.
    let store = context.store()?;

    eprintln!(
        "Register an app at {} with redirect URI {} and these scopes: {}",
        auth::app_registration_url(&instance),
        auth::redirect_uri(port),
        auth::SCOPES.join(" ")
    );
    let client_secret = if args.client_secret_stdin {
        let mut line = String::new();
        std::io::stdin().lock().read_line(&mut line)?;
        line
    } else if let Ok(secret) = std::env::var("FTU_CLIENT_SECRET") {
        secret
    } else {
        rpassword::prompt_password("Client secret: ")?
    };
    let client_secret = client_secret.trim().to_owned();
    if client_secret.is_empty() {
        bail!("the client secret is empty");
    }

    let app = App {
        instance: instance.clone(),
        client_id: client_id.clone(),
        client_secret,
    };
    let authorization = Authorization::start(http, app, port).await?;
    println!("{}", authorization.url());
    if !args.no_browser
        && let Err(error) = webbrowser::open(authorization.url())
    {
        eprintln!("could not open a browser ({error}), open the address above yourself");
    }
    eprintln!("Waiting for the authorization…");
    let session = authorization
        .complete(store.clone(), CONSENT_TIMEOUT)
        .await?;
    let profile = session.client().profile().await?;

    context.config.instance_url = Some(instance.to_string());
    context.config.client_id = Some(client_id);
    context.save()?;
    eprintln!(
        "Connected to {} as {}. Tokens are kept in the {}.",
        instance.display_name(),
        profile.username,
        store.description()
    );
    Ok(())
}

pub async fn logout(context: Context) -> Result<()> {
    let Some(session) = context.session().await? else {
        eprintln!("Not connected.");
        return Ok(());
    };
    match session.disconnect().await {
        Ok(()) => eprintln!("Disconnected."),
        Err(error) => eprintln!(
            "Local credentials removed, but the server could not revoke the token: {error}"
        ),
    }
    Ok(())
}

pub async fn status(context: Context) -> Result<()> {
    let client = context.client().await?;
    let server = client.server_config().await?;
    let profile = client.profile().await?;
    println!("instance   {}", client.instance());
    println!("version    {}", server.version);
    println!("user       {}", profile.username);
    println!(
        "time zone  {}",
        profile.timezone.as_deref().unwrap_or("not set")
    );
    Ok(())
}
