//! `login`, `logout` and `status`.

use anyhow::{Context as _, Result, bail};
use clap::Args;
use ftu_core::{
    api::{http_client, server_config},
    auth::{self, Session},
    instance::InstanceUrl,
};

use crate::{context::Context, password};

#[derive(Debug, Args)]
pub struct Login {
    /// Address of the FitTrackee instance.
    #[arg(long)]
    instance: Option<String>,
    /// Email address of the account.
    #[arg(long)]
    email: Option<String>,
    /// Store the password, so that other commands do not ask for it.
    #[arg(long)]
    remember_password: bool,
    /// Read the password from standard input. Otherwise it is taken from FTU_PASSWORD or asked
    /// for.
    #[arg(long)]
    password_stdin: bool,
    /// Keep the password in a private, unencrypted file if no system keyring is available.
    #[arg(long)]
    insecure_password_file: bool,
}

pub async fn login(mut context: Context, args: Login) -> Result<()> {
    let instance = args
        .instance
        .or_else(|| context.config.instance_url.clone())
        .context("--instance is required")?;
    let instance = InstanceUrl::parse(&instance)?;
    let email = args
        .email
        .or_else(|| context.config.email.clone())
        .context("--email is required")?;
    context.config.allow_password_file |= args.insecure_password_file;

    let http = http_client()?;
    let server = server_config(&http, &instance).await?;
    if let Some(reason) = server.unsupported_reason() {
        bail!(reason);
    }
    // Fail now rather than after the password has been typed.
    let store = if args.remember_password {
        Some(context.store()?)
    } else {
        // An earlier password must not stay behind. Without a keyring there is none.
        if let Ok(store) = context.store() {
            auth::forget_password(store, &instance, &email).await?;
        }
        None
    };
    let password = password::read(&email, args.password_stdin)?;
    let session = Session::sign_in(
        http,
        instance.clone(),
        email.clone(),
        password,
        store.clone(),
    )
    .await?;
    let profile = session.client().profile().await?;

    context.config.instance_url = Some(instance.to_string());
    context.config.email = Some(email);
    context.config.remember_password = args.remember_password;
    context.save()?;
    eprintln!(
        "Signed in to {} as {}.",
        instance.display_name(),
        profile.username
    );
    match store {
        Some(store) => eprintln!("The password is kept in the {}.", store.description()),
        None => {
            eprintln!("The password is not stored; other commands will ask for it.");
            // Nothing keeps this session, so end it.
            session.sign_out().await?;
        }
    }
    Ok(())
}

pub async fn logout(mut context: Context) -> Result<()> {
    let Some((instance, email)) = context.account()? else {
        eprintln!("Not connected.");
        return Ok(());
    };
    if context.config.remember_password {
        auth::forget_password(context.store()?, &instance, &email).await?;
    }
    context.config.email = None;
    context.save()?;
    eprintln!("Disconnected.");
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
