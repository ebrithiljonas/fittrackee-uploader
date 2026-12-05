mod connect;
mod context;
mod files;
mod listing;

use anyhow::Result;
use clap::{Parser, Subcommand};

use crate::context::Context;

/// Upload workouts to FitTrackee 1.4 and newer.
#[derive(Debug, Parser)]
#[command(name = "ftu", version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Connect to an instance (OAuth 2.0).
    Login(connect::Login),
    /// Revoke the token and forget the connection.
    Logout,
    /// Show the current connection.
    Status,
    /// List the sports you can upload to.
    Sports,
    /// List your equipment.
    Equipment,
    /// Show what a workout file contains.
    Inspect { file: std::path::PathBuf },
    /// List the workout files in a folder and their upload state.
    Scan(files::Scan),
    /// Upload a workout file or a folder of them.
    Upload(files::Upload),
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_max_level(tracing_subscriber::filter::LevelFilter::WARN)
        .init();
    let command = Cli::parse().command;
    let context = Context::load()?;
    match command {
        Command::Login(args) => connect::login(context, args).await,
        Command::Logout => connect::logout(context).await,
        Command::Status => connect::status(context).await,
        Command::Sports => listing::sports(context).await,
        Command::Equipment => listing::equipment(context).await,
        Command::Inspect { file } => files::inspect(&file),
        Command::Scan(args) => files::scan(context, args),
        Command::Upload(args) => files::upload(context, args).await,
    }
}
