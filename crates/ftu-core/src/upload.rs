//! Turning a queued file and the user's choices into the right API call.

use std::{
    fs, io,
    path::{Path, PathBuf},
    time::Duration,
};

use chrono::{DateTime, Utc};
use chrono_tz::Tz;

use crate::{
    api::{
        ApiClient, ApiError,
        models::{
            Equipment, FileErrors, MISC_EQUIPMENT_LIMIT, ManualWorkout, NOTES_MAX_CHARS,
            NewWorkout, Profile, ServerConfig, Sport, TITLE_MAX_CHARS, TaskStatus, UploadOutcome,
            UploadTask, Visibility,
        },
    },
    config::Config,
    parse::{FileKind, SportHint, Summary},
    queue::{
        Disposition, Entry, History, HistoryError, Record, annotated_name, content_hash, move_into,
    },
};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PlanError {
    #[error("the file cannot be uploaded: {0}")]
    Unreadable(String),
    #[error("the file changed since it was read, please reload")]
    Changed,
    #[error("the file has {size} bytes, the server accepts at most {limit}")]
    TooLarge { size: u64, limit: u64 },
    #[error("a workout without GPS data needs a {0}, which this file does not provide")]
    Missing(&'static str),
    #[error("the time zone “{0}” of your profile is unknown")]
    TimeZone(String),
    #[error("only one piece of equipment of type “{0}” can be chosen")]
    DuplicateEquipmentType(String),
    #[error("at most {MISC_EQUIPMENT_LIMIT} pieces of equipment of type “Misc” can be chosen")]
    TooMuchMisc,
}

/// What the user chose for a workout.
#[derive(Debug, Clone, Default)]
pub struct Choices {
    pub sport_id: u32,
    pub title: String,
    pub notes: String,
    /// `None` leaves it to the server, which applies the sport's default equipment.
    pub equipment_ids: Option<Vec<String>>,
    pub visibility: Option<Visibility>,
    /// Append heart rate and calories from the file to the notes.
    pub add_stats: bool,
}

#[derive(Debug, Clone)]
pub enum Plan {
    /// Upload the original file.
    File {
        name: String,
        content: Vec<u8>,
        metadata: NewWorkout,
    },
    /// Enter the workout by its numbers, as the file has no positions.
    Manual(ManualWorkout),
}

/// Whether the file has to be entered as a manual workout.
pub fn needs_manual_entry(kind: FileKind, summary: Option<&Summary>) -> bool {
    kind.may_lack_positions() && summary.is_some_and(|s| !s.has_positions())
}

impl Plan {
    pub fn new(
        entry: &Entry,
        choices: &Choices,
        profile: &Profile,
        server: &ServerConfig,
    ) -> Result<Self, PlanError> {
        let summary = entry
            .preview
            .as_ref()
            .map_err(|e| PlanError::Unreadable(e.to_string()))?
            .as_ref();
        let title = limited(choices.title.trim(), TITLE_MAX_CHARS);
        let notes = notes(choices, summary);

        if let Some(summary) = summary
            && needs_manual_entry(entry.kind, Some(summary))
        {
            return manual(summary, choices, profile, title, notes).map(Self::Manual);
        }

        let limit = if entry.kind == FileKind::Zip {
            server.max_zip_file_size
        } else {
            server.max_single_file_size
        };
        if entry.size > limit {
            return Err(PlanError::TooLarge {
                size: entry.size,
                limit,
            });
        }
        let content = read_unchanged(&entry.path, &entry.hash)?;
        Ok(Self::File {
            name: upload_name(&entry.path, entry.kind),
            content,
            metadata: NewWorkout {
                sport_id: choices.sport_id,
                title,
                notes,
                equipment_ids: choices.equipment_ids.clone(),
                workout_visibility: choices.visibility,
                analysis_visibility: choices.visibility,
                map_visibility: choices.visibility,
            },
        })
    }

    pub async fn send(self, client: &ApiClient) -> Result<UploadOutcome, ApiError> {
        match self {
            Self::File {
                name,
                content,
                metadata,
            } => client.upload_file(&name, content, &metadata).await,
            Self::Manual(workout) => client.create_manual_workout(&workout).await,
        }
    }
}

/// Reads the file again, making sure it is still what the user was shown.
fn read_unchanged(path: &Path, hash: &str) -> Result<Vec<u8>, PlanError> {
    let content = fs::read(path).map_err(|e| PlanError::Unreadable(e.to_string()))?;
    if content_hash(&content) != hash {
        return Err(PlanError::Changed);
    }
    Ok(content)
}

/// The server picks the parser by extension and matches `.zip` case sensitively.
fn upload_name(path: &Path, kind: FileKind) -> String {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    format!("{stem}.{}", kind.extension())
}

fn manual(
    summary: &Summary,
    choices: &Choices,
    profile: &Profile,
    title: Option<String>,
    notes: Option<String>,
) -> Result<ManualWorkout, PlanError> {
    let start = summary.start.ok_or(PlanError::Missing("start time"))?;
    let duration = summary
        .duration
        .filter(|&d| d > 0)
        .ok_or(PlanError::Missing("duration"))?;
    let distance = summary
        .distance
        .filter(|&d| d >= 1.0)
        .ok_or(PlanError::Missing("distance"))?;
    // The server only takes both or neither.
    let climb = summary.ascent.zip(summary.descent);
    Ok(ManualWorkout {
        sport_id: choices.sport_id,
        workout_date: local_date(start, profile.timezone.as_deref())?,
        duration,
        distance: distance.round() / 1000.0,
        ascent: climb.map(|c| c.0),
        descent: climb.map(|c| c.1),
        calories: summary.calories,
        title,
        notes,
        equipment_ids: choices.equipment_ids.clone(),
        workout_visibility: choices.visibility,
    })
}

/// FitTrackee reads the date of manual workouts in the time zone of the profile.
fn local_date(time: DateTime<Utc>, timezone: Option<&str>) -> Result<String, PlanError> {
    const FORMAT: &str = "%Y-%m-%d %H:%M";
    match timezone.filter(|t| !t.is_empty()) {
        None => Ok(time.format(FORMAT).to_string()),
        Some(name) => {
            let zone: Tz = name
                .parse()
                .map_err(|_| PlanError::TimeZone(name.to_owned()))?;
            Ok(time.with_timezone(&zone).format(FORMAT).to_string())
        }
    }
}

fn limited(text: &str, max_chars: usize) -> Option<String> {
    (!text.is_empty()).then(|| text.chars().take(max_chars).collect())
}

fn notes(choices: &Choices, summary: Option<&Summary>) -> Option<String> {
    let stats = summary
        .filter(|_| choices.add_stats)
        .map(stats_text)
        .unwrap_or_default();
    let text = [choices.notes.trim(), &stats]
        .iter()
        .filter(|part| !part.is_empty())
        .copied()
        .collect::<Vec<_>>()
        .join("\n\n");
    limited(&text, NOTES_MAX_CHARS)
}

/// Only what the file actually states.
pub fn stats_text(summary: &Summary) -> String {
    [
        summary
            .avg_heart_rate
            .map(|v| format!("Average heart rate: {v} bpm")),
        summary
            .max_heart_rate
            .map(|v| format!("Maximum heart rate: {v} bpm")),
        summary.calories.map(|v| format!("Calories: {v} kcal")),
        summary.name.as_ref().map(|v| format!("Profile: {v}")),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join("\n")
}

/// The sport to preselect: the one the file suggests, if the user has it enabled.
pub fn suggest_sport(sports: &[Sport], hint: Option<SportHint>) -> Option<&Sport> {
    let label = hint?.label();
    sports
        .iter()
        .find(|s| s.is_selectable() && s.label == label)
}

/// Active equipment that FitTrackee associates with a sport by default.
pub fn default_equipment(equipment: &[Equipment], sport_id: u32) -> Vec<&Equipment> {
    equipment
        .iter()
        .filter(|e| e.is_active && e.default_for_sport_ids.contains(&sport_id))
        .collect()
}

pub fn check_equipment(selected: &[&Equipment]) -> Result<(), PlanError> {
    let misc = selected.iter().filter(|e| e.is_misc()).count();
    if misc > MISC_EQUIPMENT_LIMIT {
        return Err(PlanError::TooMuchMisc);
    }
    let mut types = Vec::new();
    for item in selected.iter().filter(|e| !e.is_misc()) {
        if types.contains(&item.equipment_type.id) {
            return Err(PlanError::DuplicateEquipmentType(
                item.equipment_type.label.clone(),
            ));
        }
        types.push(item.equipment_type.id);
    }
    Ok(())
}

/// What an upload led to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    /// Workouts known to be on the server.
    pub created: u32,
    /// Files within an archive that were not imported.
    pub errors: FileErrors,
    /// Why it is not known what arrived.
    pub unconfirmed: Option<String>,
    /// The connection stopped being accepted while waiting.
    pub expired: bool,
}

impl Report {
    /// Everything arrived, so the local file is no longer needed.
    pub fn is_complete(&self) -> bool {
        self.created > 0 && self.errors.is_empty() && self.unconfirmed.is_none()
    }

    /// What is missing, if anything.
    pub fn shortfall(&self) -> Option<String> {
        if let Some(reason) = &self.unconfirmed {
            return Some(format!(
                "{reason}. Check FitTrackee before uploading again."
            ));
        }
        if self.errors.is_empty() {
            return None;
        }
        let rejected: Vec<String> = self
            .errors
            .iter()
            .map(|(file, reason)| format!("{file}: {reason}"))
            .collect();
        Some(format!(
            "{} workout(s) imported, not imported: {}",
            self.created,
            rejected.join("; ")
        ))
    }

    fn unconfirmed(error: &ApiError) -> Self {
        Self {
            unconfirmed: Some(error.to_string()),
            expired: matches!(error, ApiError::Unauthorized),
            ..Self::default()
        }
    }
}

/// News from an upload that takes a while.
#[derive(Debug, Clone, Copy)]
pub enum Progress<'a> {
    /// The server took the archive and processes it in the background.
    Accepted,
    Processing(&'a UploadTask),
}

const TASK_POLL_INTERVAL: Duration = Duration::from_secs(2);
const TASK_TIMEOUT: Duration = Duration::from_secs(30 * 60);

/// Sends the plan and, for archives processed in the background, waits for the result. An error
/// means nothing arrived; anything uncertain is reported as unconfirmed.
pub async fn execute(
    plan: Plan,
    client: &ApiClient,
    mut progress: impl FnMut(Progress<'_>) + Send,
) -> Result<Report, ApiError> {
    match plan.send(client).await {
        Ok(UploadOutcome::Created(workouts)) => Ok(Report {
            created: u32::try_from(workouts.len()).unwrap_or(u32::MAX),
            ..Report::default()
        }),
        Ok(UploadOutcome::Partial { created, errors }) => Ok(Report {
            created,
            errors,
            ..Report::default()
        }),
        Ok(UploadOutcome::Queued { task_id }) => {
            progress(Progress::Accepted);
            let task = wait_for_task(client, &task_id, TASK_POLL_INTERVAL, TASK_TIMEOUT, |task| {
                progress(Progress::Processing(task));
            })
            .await;
            match task {
                Ok(task) => task_report(task),
                Err(error) => Ok(Report::unconfirmed(&error)),
            }
        }
        Err(error) if error.outcome_unknown() => Ok(Report::unconfirmed(&error)),
        Err(error) => Err(error),
    }
}

/// One file to upload, and what to do around it.
#[derive(Debug)]
pub struct Job<'a> {
    pub entry: &'a Entry,
    pub plan: Plan,
    pub sport_id: u32,
    pub sport_label: &'a str,
    pub title: &'a str,
    pub config: &'a Config,
    pub history: &'a Path,
    /// Send the file even if the history says it was sent before.
    pub again: bool,
}

#[derive(Debug, thiserror::Error)]
pub enum RunError {
    #[error(transparent)]
    Api(#[from] ApiError),
    /// Without the history a file could be sent twice, so nothing is sent.
    #[error("the upload history cannot be used: {0}")]
    History(#[from] HistoryError),
}

#[derive(Debug)]
pub enum Outcome {
    /// Nothing was sent, because this content was sent before.
    SentBefore(Record),
    Sent(Sent),
}

#[derive(Debug)]
pub struct Sent {
    pub report: Report,
    pub moved_to: Option<PathBuf>,
    /// The upload worked but filing the file away did not.
    pub move_error: Option<String>,
    /// The upload worked but could not be written down.
    pub history_error: Option<String>,
}

const NOT_YET_CONFIRMED: &str = "The server accepted the archive, but the result was not seen";

/// The whole life of an upload: check the history, send, write down, file away.
pub async fn run(
    job: Job<'_>,
    client: &ApiClient,
    mut progress: impl FnMut(&UploadTask) + Send,
) -> Result<Outcome, RunError> {
    let hash = job.entry.hash.as_str();
    let name = job.entry.file_name();
    let history = History::load(job.history)?;
    if !job.again
        && let Some(record) = history.get(hash)
        && record.disposition != Disposition::Skipped
    {
        return Ok(Outcome::SentBefore(record.clone()));
    }

    let mut history_error = None;
    let mut write = |change: &dyn Fn(&mut History)| {
        if let Err(error) = History::update(job.history, |h| change(h)) {
            history_error = Some(error.to_string());
        }
    };
    let mut accepted = false;
    let result = execute(job.plan, client, |news| match news {
        // Written down at once: the application may be closed while the server works.
        Progress::Accepted => {
            accepted = true;
            write(&|h| h.record_incomplete(hash, &name, NOT_YET_CONFIRMED));
        }
        Progress::Processing(task) => progress(task),
    })
    .await;
    let report = match result {
        Ok(report) => report,
        Err(error) => {
            if accepted {
                // The server has told us that nothing was imported.
                write(&|h| h.forget(hash));
            }
            return Err(error.into());
        }
    };

    // Written down before the file is moved: it must not be sent twice.
    let shortfall = report.shortfall();
    write(&|h| {
        match &shortfall {
            Some(note) => h.record_incomplete(hash, &name, note),
            None => h.record(hash, &name, Disposition::Uploaded),
        }
        h.remember_title(job.title);
        h.last_sport_id = Some(job.sport_id);
    });

    let (moved_to, move_error) = if report.is_complete() {
        match file_away(&job.entry.path, job.sport_label, job.title, job.config) {
            Ok(target) => (target, None),
            Err(error) => (None, Some(error.to_string())),
        }
    } else {
        (None, None)
    };
    Ok(Outcome::Sent(Sent {
        report,
        moved_to,
        move_error,
        history_error,
    }))
}

fn task_report(task: UploadTask) -> Result<Report, ApiError> {
    let failed = |message: String| ApiError::Rejected {
        status: reqwest::StatusCode::BAD_REQUEST,
        message,
    };
    if let Some(reason) = task.errored_files.archive {
        return Err(failed(reason));
    }
    if task.status == TaskStatus::Aborted {
        return Ok(Report {
            unconfirmed: Some("The import was aborted on the server".into()),
            ..Report::default()
        });
    }
    let errors = task.errored_files.files;
    let created = task
        .files_count
        .saturating_sub(u32::try_from(errors.len()).unwrap_or(u32::MAX));
    if created == 0 {
        return Err(failed("no workout of the archive could be imported".into()));
    }
    Ok(Report {
        created,
        errors,
        ..Report::default()
    })
}

/// Moves an uploaded file out of the source folder, if configured. Returns its new location.
pub fn file_away(
    path: &Path,
    sport_label: &str,
    title: &str,
    config: &Config,
) -> io::Result<Option<PathBuf>> {
    if !config.move_after_upload {
        return Ok(None);
    }
    let Some(directory) = &config.uploaded_dir else {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "no folder for uploaded files is set",
        ));
    };
    let name = if config.rename_after_upload {
        annotated_name(path, sport_label, title)
    } else {
        path.file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned()
    };
    move_into(path, directory, &name).map(Some)
}

/// Polls a queued upload until the server is done with it.
pub async fn wait_for_task(
    client: &ApiClient,
    task_id: &str,
    interval: Duration,
    timeout: Duration,
    mut progress: impl FnMut(&UploadTask) + Send,
) -> Result<UploadTask, ApiError> {
    let deadline = tokio::time::Instant::now() + timeout;
    loop {
        match client.upload_task(task_id).await {
            Ok(task) => {
                progress(&task);
                if task.status.is_finished() {
                    return Ok(task);
                }
            }
            Err(error) if error.is_transient() => {
                tracing::warn!(%error, "could not query the upload task, retrying");
            }
            Err(error) => return Err(error),
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(ApiError::UnexpectedResponse(
                "the server is still processing the archive; check FitTrackee later".into(),
            ));
        }
        tokio::time::sleep(interval).await;
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::api::models::EquipmentType;

    fn fixture(name: &str) -> Entry {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name);
        Entry::load(path).unwrap()
    }

    fn profile() -> Profile {
        Profile {
            username: "u".into(),
            timezone: Some("America/New_York".into()),
            imperial_units: false,
        }
    }

    fn server() -> ServerConfig {
        ServerConfig {
            version: "1.4.0".into(),
            max_single_file_size: 1 << 20,
            max_zip_file_size: 10 << 20,
            file_limit_import: 10,
        }
    }

    fn choices() -> Choices {
        Choices {
            sport_id: 1,
            ..Choices::default()
        }
    }

    #[test]
    fn uploads_the_original_file() {
        let entry = fixture("run.fit");
        let plan = Plan::new(&entry, &choices(), &profile(), &server()).unwrap();
        let Plan::File { name, content, .. } = plan else {
            panic!("expected a file upload")
        };
        assert_eq!(name, "run.fit");
        assert_eq!(content, fs::read(&entry.path).unwrap());
    }

    #[test]
    fn enters_workouts_without_positions_by_hand_in_local_time() {
        let choices = Choices {
            add_stats: true,
            notes: "Rollers".into(),
            ..choices()
        };
        let plan = Plan::new(&fixture("indoor_ride.fit"), &choices, &profile(), &server()).unwrap();
        let Plan::Manual(workout) = plan else {
            panic!("expected a manual workout")
        };
        // 18:00 UTC in November is 13:00 in New York.
        assert_eq!(workout.workout_date, "2026-11-10 13:00");
        assert_eq!(workout.duration, 3600);
        assert!((workout.distance - 28.4).abs() < 1e-9);
        assert_eq!(workout.calories, Some(540));
        assert!(
            workout
                .notes
                .unwrap()
                .starts_with("Rollers\n\nAverage heart rate: 132 bpm")
        );
    }

    #[test]
    fn refuses_what_the_server_would_reject() {
        let small = ServerConfig {
            max_single_file_size: 10,
            ..server()
        };
        assert!(matches!(
            Plan::new(&fixture("run.gpx"), &choices(), &profile(), &small),
            Err(PlanError::TooLarge { .. })
        ));
        assert!(matches!(
            Plan::new(&fixture("broken.gpx"), &choices(), &profile(), &server()),
            Err(PlanError::Unreadable(_))
        ));
        let mut stale = fixture("run.gpx");
        stale.hash = "0".into();
        assert!(matches!(
            Plan::new(&stale, &choices(), &profile(), &server()),
            Err(PlanError::Changed)
        ));
    }

    #[test]
    fn limits_long_text_by_characters() {
        assert_eq!(limited(&"é".repeat(300), 255).unwrap().chars().count(), 255);
        assert_eq!(limited("", 5), None);
    }

    fn item(id: &str, type_id: u32, label: &str) -> Equipment {
        Equipment {
            id: id.into(),
            label: id.into(),
            equipment_type: EquipmentType {
                id: type_id,
                label: label.into(),
            },
            is_active: true,
            default_for_sport_ids: vec![],
        }
    }

    #[test]
    fn summarises_background_imports() {
        let task = |status, files_count, files: &[&str]| UploadTask {
            id: "t".into(),
            status,
            progress: 100,
            files_count,
            errored_files: crate::api::models::TaskErrors {
                archive: None,
                files: files
                    .iter()
                    .map(|f| ((*f).to_owned(), "invalid".to_owned()))
                    .collect(),
            },
        };
        let all = task_report(task(TaskStatus::Successful, 3, &[])).unwrap();
        assert!(all.is_complete() && all.created == 3);
        let some = task_report(task(TaskStatus::Errored, 3, &["x"])).unwrap();
        assert!(!some.is_complete() && some.created == 2);
        assert!(task_report(task(TaskStatus::Errored, 1, &["x"])).is_err());
        let aborted = task_report(task(TaskStatus::Aborted, 3, &[])).unwrap();
        assert!(!aborted.is_complete() && aborted.shortfall().is_some());
    }

    #[test]
    fn files_away_only_when_asked() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("a.fit");
        fs::write(&source, "x").unwrap();
        let mut config = Config {
            uploaded_dir: Some(dir.path().to_owned()),
            rename_after_upload: true,
            ..Config::default()
        };
        assert_eq!(file_away(&source, "Running", "t", &config).unwrap(), None);
        config.move_after_upload = true;
        let moved = file_away(&source, "Running", "t", &config).unwrap();
        assert_eq!(moved, Some(dir.path().join("a_running_t.fit")));
    }

    #[test]
    fn applies_the_equipment_rules() {
        let shoes = item("a", 1, "Shoes");
        let others = item("b", 1, "Shoes");
        let misc: Vec<_> = (0..6).map(|i| item(&i.to_string(), 10, "Misc")).collect();
        assert!(check_equipment(&[&shoes, &misc[0], &misc[1]]).is_ok());
        assert!(matches!(
            check_equipment(&[&shoes, &others]),
            Err(PlanError::DuplicateEquipmentType(_))
        ));
        assert_eq!(
            check_equipment(&misc.iter().collect::<Vec<_>>()),
            Err(PlanError::TooMuchMisc)
        );
    }
}
