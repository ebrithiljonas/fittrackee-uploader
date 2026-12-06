//! `inspect`, `scan` and `upload`.

use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, bail};
use clap::{Args, ValueEnum};
use ftu_core::{
    api::models::{Equipment, Sport, Visibility},
    parse::Summary,
    queue::{self, Disposition, Entry, History, Record},
    upload::{self, Choices, Job, Outcome, Plan},
};

use crate::context::Context;

#[derive(Debug, Args)]
pub struct Scan {
    /// Folder to look in; defaults to the configured source folder.
    directory: Option<PathBuf>,
    #[arg(long, short)]
    recursive: bool,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
pub enum VisibilityArg {
    Private,
    Followers,
    Public,
}

impl From<VisibilityArg> for Visibility {
    fn from(value: VisibilityArg) -> Self {
        match value {
            VisibilityArg::Private => Self::Private,
            VisibilityArg::Followers => Self::FollowersOnly,
            VisibilityArg::Public => Self::Public,
        }
    }
}

#[derive(Debug, Args)]
pub struct Upload {
    /// A workout file or a folder of them.
    path: PathBuf,
    /// Sport id or name. Without it the sport suggested by each file is used.
    #[arg(long, short)]
    sport: Option<String>,
    #[arg(long, short)]
    title: Option<String>,
    #[arg(long)]
    notes: Option<String>,
    /// Equipment by name; repeatable. Without it the sport's default equipment applies.
    #[arg(long, short)]
    equipment: Vec<String>,
    /// Upload without any equipment.
    #[arg(long, conflicts_with = "equipment")]
    no_equipment: bool,
    #[arg(long)]
    visibility: Option<VisibilityArg>,
    /// Append heart rate and calories to the notes.
    #[arg(long)]
    add_stats: bool,
    #[arg(long, short)]
    recursive: bool,
    /// Move uploaded files into this folder.
    #[arg(long)]
    move_to: Option<PathBuf>,
    /// Add sport and title to the names of moved files.
    #[arg(long)]
    rename: bool,
    /// Also upload files that were uploaded before.
    #[arg(long)]
    again: bool,
    /// Show what would happen without uploading anything.
    #[arg(long)]
    dry_run: bool,
}

fn describe(entry: &Entry) -> String {
    let details = match &entry.preview {
        Err(error) => error.to_string(),
        Ok(None) => "no preview for this format".into(),
        Ok(Some(summary)) => numbers(summary),
    };
    format!("{}  {details}", entry.file_name())
}

fn numbers(summary: &Summary) -> String {
    let mut parts = Vec::new();
    if let Some(start) = summary.start {
        parts.push(start.format("%Y-%m-%d %H:%M UTC").to_string());
    }
    if let Some(sport) = summary.sport {
        parts.push(sport.label().into());
    }
    if let Some(distance) = summary.distance {
        parts.push(format!("{:.2} km", distance / 1000.0));
    }
    if let Some(seconds) = summary.duration {
        parts.push(format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            seconds % 3600 / 60,
            seconds % 60
        ));
    }
    if !summary.has_positions() {
        parts.push("no GPS".into());
    }
    parts.join(", ")
}

pub fn inspect(path: &Path) -> Result<()> {
    let entry = Entry::load(path.to_owned()).context("unsupported file type")?;
    println!("{}", describe(&entry));
    if let Some(summary) = entry.summary() {
        let stats = upload::stats_text(summary);
        if !stats.is_empty() {
            println!("{stats}");
        }
    }
    Ok(())
}

fn load(context: &Context, directory: &Path, recursive: bool) -> Result<Vec<Entry>> {
    let paths = queue::scan(directory, recursive, context.config.uploaded_dir.as_deref())
        .with_context(|| format!("cannot read {}", directory.display()))?;
    let mut entries: Vec<_> = paths.into_iter().filter_map(Entry::load).collect();
    queue::sort(&mut entries, context.config.sort);
    Ok(entries)
}

pub fn scan(context: Context, args: Scan) -> Result<()> {
    let directory = args
        .directory
        .or_else(|| context.config.source_dir.clone())
        .context("no folder given and no source folder configured")?;
    let history = History::load(&context.dirs.state_file())?;
    for entry in load(
        &context,
        &directory,
        args.recursive || context.config.recursive,
    )? {
        let state = match history.get(&entry.hash).map(|r| r.disposition) {
            Some(Disposition::Uploaded) => "uploaded",
            Some(Disposition::Incomplete) => "check",
            Some(Disposition::Skipped) => "skipped",
            None => "pending",
        };
        println!("{state:<9}{}", describe(&entry));
    }
    Ok(())
}

fn find_sport<'a>(sports: &'a [Sport], wanted: &str) -> Result<&'a Sport> {
    sports
        .iter()
        .filter(|s| s.is_selectable())
        .find(|s| s.label.eq_ignore_ascii_case(wanted) || wanted.parse() == Ok(s.id))
        .with_context(|| format!("unknown or inactive sport “{wanted}” (see `ftu sports`)"))
}

fn find_equipment<'a>(equipment: &'a [Equipment], names: &[String]) -> Result<Vec<&'a Equipment>> {
    names
        .iter()
        .map(|name| {
            equipment
                .iter()
                .find(|e| e.is_active && e.label.eq_ignore_ascii_case(name))
                .with_context(|| format!("unknown or inactive equipment “{name}”"))
        })
        .collect()
}

fn report_sent_before(name: &str, record: &Record) {
    if record.disposition == Disposition::Incomplete {
        println!("{name}: sent before, skipped: {}", record.note);
    } else {
        println!("{name}: already uploaded, skipped");
    }
}

pub async fn upload(mut context: Context, args: Upload) -> Result<()> {
    // Command line options only apply to this run.
    if let Some(directory) = &args.move_to {
        context.config.move_after_upload = true;
        context.config.uploaded_dir = Some(directory.clone());
    }
    context.config.rename_after_upload |= args.rename;

    let entries = if args.path.is_dir() {
        load(&context, &args.path, args.recursive)?
    } else {
        vec![Entry::load(args.path.clone()).context("not a supported workout file")?]
    };
    if entries.is_empty() {
        eprintln!("No workout files found.");
        return Ok(());
    }
    if entries.len() > 1 && args.title.is_some() {
        bail!("--title only makes sense for a single file");
    }

    let client = context.client().await?;
    let server = client.server_config().await?;
    let profile = client.profile().await?;
    let sports = client.sports().await?;
    let equipment = client.equipment().await?;
    let equipment_ids = if args.no_equipment {
        Some(Vec::new())
    } else if args.equipment.is_empty() {
        None
    } else {
        let selected = find_equipment(&equipment, &args.equipment)?;
        upload::check_equipment(&selected)?;
        Some(selected.iter().map(|e| e.id.clone()).collect())
    };
    let fixed_sport = args
        .sport
        .as_deref()
        .map(|s| find_sport(&sports, s))
        .transpose()?;

    let state_file = context.dirs.state_file();
    let mut failures = 0;
    for entry in &entries {
        let name = entry.file_name();
        if let Err(error) = &entry.preview {
            eprintln!("{name}: {error}");
            failures += 1;
            continue;
        }
        if !args.again
            && let Some(record) = History::load(&state_file)?.get(&entry.hash)
            && record.disposition != Disposition::Skipped
        {
            report_sent_before(&name, record);
            continue;
        }
        let hint = entry.summary().and_then(|s| s.sport);
        let Some(sport) = fixed_sport.or_else(|| upload::suggest_sport(&sports, hint)) else {
            eprintln!("{name}: the file does not suggest a sport, use --sport");
            failures += 1;
            continue;
        };
        let title = args.title.clone().unwrap_or_default();
        let choices = Choices {
            sport_id: sport.id,
            title: title.clone(),
            notes: args.notes.clone().unwrap_or_default(),
            equipment_ids: equipment_ids.clone(),
            visibility: args.visibility.map(Into::into),
            add_stats: args.add_stats || context.config.add_stats_to_notes,
        };
        let plan = match Plan::new(entry, &choices, &profile, &server) {
            Ok(plan) => plan,
            Err(error) => {
                eprintln!("{name}: {error}");
                failures += 1;
                continue;
            }
        };
        let how = match &plan {
            Plan::File { .. } => "file",
            Plan::Manual(_) => "manual workout, no GPS",
        };
        if args.dry_run {
            println!("{name}: would upload as {} ({how})", sport.label);
            continue;
        }
        let job = Job {
            entry,
            plan,
            sport_id: sport.id,
            sport_label: &sport.label,
            title: &title,
            config: &context.config,
            history: &state_file,
            again: args.again,
        };
        let outcome = upload::run(job, &client, |task| {
            eprintln!("{name}: server is processing, {}%", task.progress);
        })
        .await;
        match outcome {
            Ok(Outcome::SentBefore(record)) => report_sent_before(&name, &record),
            Ok(Outcome::Sent(sent)) => {
                if let Some(shortfall) = sent.report.shortfall() {
                    eprintln!("{name}: {shortfall}");
                    failures += 1;
                } else {
                    println!(
                        "{name}: uploaded {} workout(s) as {} ({how})",
                        sent.report.created, sport.label
                    );
                }
                if let Some(target) = sent.moved_to {
                    println!("{name}: moved to {}", target.display());
                }
                if let Some(error) = sent.move_error {
                    eprintln!("{name}: uploaded, but not moved: {error}");
                }
                if let Some(error) = sent.history_error {
                    bail!("{name}: uploaded, but the history could not be written: {error}");
                }
                if sent.report.expired {
                    bail!("the connection has expired, run `ftu login` again");
                }
            }
            Err(error) => {
                eprintln!("{name}: {error}");
                failures += 1;
            }
        }
    }
    if failures > 0 {
        bail!("{failures} file(s) need attention");
    }
    Ok(())
}
