use anyhow::Result;
use clap::{Parser, Subcommand};
use xtask::{fixtures, icon, testenv};

#[derive(Debug, Parser)]
#[command(about = "Developer tasks for the FitTrackee uploader")]
struct Cli {
    #[command(subcommand)]
    task: Task,
}

#[derive(Debug, Subcommand)]
enum Task {
    /// Manage the local FitTrackee test instance (needs Docker).
    Testenv {
        #[command(subcommand)]
        action: TestenvAction,
    },
    /// Regenerate the synthetic workout files used by the tests.
    Fixtures,
    /// Redraw the application icon.
    Icon,
}

#[derive(Debug, Subcommand)]
enum TestenvAction {
    /// Start the instance and seed it.
    Up,
    /// Stop the instance.
    Down {
        /// Also delete the database and uploaded files.
        #[arg(long)]
        volumes: bool,
    },
    /// Delete all workouts of the test user.
    Reset,
    /// Answer the OAuth consent screen for an authorization URL, as the test user.
    Approve {
        url: String,
        /// Only print the redirect URL instead of calling it.
        #[arg(long)]
        print_only: bool,
    },
}

fn main() -> Result<()> {
    match Cli::parse().task {
        Task::Fixtures => {
            for path in fixtures::write_all()? {
                println!("wrote {}", path.display());
            }
        }
        Task::Icon => {
            for path in icon::write_all()? {
                println!("wrote {}", path.display());
            }
        }
        Task::Testenv { action } => match action {
            TestenvAction::Up => {
                let credentials = testenv::up()?;
                println!("\nFitTrackee test instance: {}", credentials.base_url);
                println!("  user          {} / {}", testenv::EMAIL, testenv::PASSWORD);
                println!("  client id     {}", credentials.client_id);
                println!("  client secret {}", credentials.client_secret);
                println!("  redirect URI  {}", testenv::redirect_uri());
            }
            TestenvAction::Down { volumes } => testenv::down(volumes)?,
            TestenvAction::Reset => {
                let removed = testenv::Session::login()?.delete_all_workouts()?;
                println!("deleted {removed} workouts");
            }
            TestenvAction::Approve { url, print_only } => {
                let redirect = testenv::Session::login()?.approve(&url)?;
                if print_only {
                    println!("{redirect}");
                } else {
                    reqwest::blocking::get(&redirect)?.error_for_status()?;
                    println!("authorization delivered");
                }
            }
        },
    }
    Ok(())
}
