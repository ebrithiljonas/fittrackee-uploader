//! Reading the source folder, uploading and remembering.

use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
};

use ftu_core::{
    api::ApiError,
    config::Config,
    queue::{self, Disposition, Entry, History},
    upload::{self, Plan},
};

use super::Shared;
use crate::protocol::{Event, Failure, FolderTarget, Memory, ScannedFile, UploadRequest, Uploaded};

const MAX_PARSERS: usize = 4;

fn load_history(shared: &Shared) -> Option<History> {
    match History::load(&shared.dirs.state_file()) {
        Ok(history) => Some(history),
        Err(error) => {
            shared.outbox.send(Event::Problem(format!(
                "The upload history cannot be read: {error}"
            )));
            None
        }
    }
}

fn memory(history: &History) -> Event {
    Event::Memory(Memory {
        recent_titles: history.recent_titles().to_vec(),
        last_sport_id: history.last_sport_id,
    })
}

pub fn publish_memory(shared: &Shared) {
    let _guard = shared.lock_history();
    if let Some(history) = load_history(shared) {
        shared.outbox.send(memory(&history));
    }
}

/// Reads the history afresh each time, as the command line tool may use it too. A damaged file is
/// left alone.
pub fn update_history(shared: &Shared, change: impl FnOnce(&mut History)) {
    let _guard = shared.lock_history();
    let Some(mut history) = load_history(shared) else {
        return;
    };
    change(&mut history);
    match history.save(&shared.dirs.state_file()) {
        Ok(()) => shared.outbox.send(memory(&history)),
        Err(error) => shared.outbox.send(Event::Problem(format!(
            "The upload history could not be saved: {error}"
        ))),
    }
}

pub fn start_scan(shared: Arc<Shared>, config: Config, generation: u64) {
    shared.scan_generation.store(generation, Ordering::SeqCst);
    tokio::task::spawn_blocking(move || {
        if let Some(result) = scan(&shared, &config, generation) {
            shared.outbox.send(Event::Scanned { generation, result });
        }
    });
}

/// `None` if a newer scan made this one pointless.
fn scan(
    shared: &Shared,
    config: &Config,
    generation: u64,
) -> Option<Result<Vec<ScannedFile>, String>> {
    let Some(directory) = &config.source_dir else {
        return Some(Ok(Vec::new()));
    };
    let outdated = || shared.scan_generation.load(Ordering::SeqCst) != generation;
    let paths = match queue::scan(directory, config.recursive, config.uploaded_dir.as_deref()) {
        Ok(paths) => paths,
        Err(error) => return Some(Err(format!("{}: {error}", directory.display()))),
    };

    // Reading everything up front costs a moment once and makes switching between files instant.
    let total = paths.len();
    let next = AtomicUsize::new(0);
    let entries = Mutex::new(Vec::with_capacity(total));
    let parsers = thread::available_parallelism()
        .map_or(1, std::num::NonZero::get)
        .min(MAX_PARSERS);
    thread::scope(|scope| {
        for _ in 0..parsers {
            scope.spawn(|| {
                while !outdated() {
                    let Some(path) = paths.get(next.fetch_add(1, Ordering::SeqCst)) else {
                        break;
                    };
                    let entry = Entry::load(path.clone());
                    let mut entries = entries.lock().unwrap_or_else(PoisonError::into_inner);
                    entries.extend(entry);
                    shared.outbox.send(Event::ScanProgress {
                        generation,
                        done: entries.len(),
                        total,
                    });
                }
            });
        }
    });
    if outdated() {
        return None;
    }

    let mut entries: Vec<Entry> = entries.into_inner().unwrap_or_else(PoisonError::into_inner);
    queue::sort(&mut entries, config.sort);
    let history = {
        let _guard = shared.lock_history();
        load_history(shared).unwrap_or_default()
    };
    Some(Ok(entries
        .into_iter()
        .map(|entry| ScannedFile {
            earlier: history.get(&entry.hash).map(|r| r.disposition),
            entry,
        })
        .collect()))
}

pub async fn upload(shared: Arc<Shared>, request: UploadRequest) {
    let key = request.key;
    let result = {
        let _turn = shared.upload_gate.lock().await;
        send(&shared, request).await
    };
    shared.outbox.send(Event::UploadFinished { key, result });
}

fn failure(message: impl ToString) -> Failure {
    Failure {
        message: message.to_string(),
        expired: false,
    }
}

fn api_failure(error: &ApiError) -> Failure {
    let mut message = error.to_string();
    // Without an answer there is no telling whether the server acted on the request.
    if matches!(error, ApiError::Network(e) if !e.is_connect()) {
        message.push_str(
            ". The workout may have arrived anyway: check FitTrackee before trying again",
        );
    }
    Failure {
        message,
        expired: matches!(error, ApiError::Unauthorized),
    }
}

async fn send(shared: &Arc<Shared>, request: UploadRequest) -> Result<Uploaded, Failure> {
    let UploadRequest {
        key,
        entry,
        choices,
        sport_label,
        config,
    } = request;
    let online = shared
        .online
        .read()
        .await
        .clone()
        .ok_or_else(|| failure("Not connected to FitTrackee"))?;

    let title = choices.title.trim().to_owned();
    let sport_id = choices.sport_id;
    let planned = {
        let entry = entry.clone();
        let online = online.clone();
        tokio::task::spawn_blocking(move || {
            Plan::new(&entry, &choices, &online.profile, &online.server)
        })
        .await
        .map_err(failure)?
        .map_err(failure)?
    };

    let progress = shared.outbox.clone();
    let report = upload::execute(planned, &online.session.client(), move |task| {
        progress.send(Event::UploadProgress {
            key,
            percent: task.progress,
        });
    })
    .await
    .map_err(|e| api_failure(&e))?;

    let shared = shared.clone();
    tokio::task::spawn_blocking(move || {
        // Recorded before anything else can fail: the same file must not be uploaded twice.
        update_history(&shared, |history| {
            history.record(&entry.hash, &entry.file_name(), Disposition::Uploaded);
            history.remember_title(&title);
            history.last_sport_id = Some(sport_id);
        });
        let (moved_to, move_error) = if report.is_complete() {
            match upload::file_away(&entry.path, &sport_label, &title, &config) {
                Ok(target) => (target, None),
                Err(error) => (None, Some(error.to_string())),
            }
        } else {
            (None, None)
        };
        Uploaded {
            created: report.created,
            errors: report.errors,
            moved_to,
            move_error,
        }
    })
    .await
    .map_err(failure)
}

/// The dialog blocks until closed, so it gets a thread of its own.
pub fn pick_folder(shared: Arc<Shared>, target: FolderTarget, start: Option<PathBuf>) {
    let outbox = shared.outbox.clone();
    let spawned = thread::Builder::new()
        .name("folder dialog".into())
        .spawn(move || {
            let mut dialog = rfd::FileDialog::new().set_title(match target {
                FolderTarget::Source => "Folder with workout files",
                FolderTarget::Uploaded => "Folder for uploaded files",
            });
            if let Some(start) = start.filter(|p| p.is_dir()) {
                dialog = dialog.set_directory(start);
            }
            if let Some(path) = dialog.pick_folder() {
                outbox.send(Event::FolderPicked { target, path });
            }
        });
    if let Err(error) = spawned {
        shared.outbox.send(Event::Problem(format!(
            "The folder dialog could not be opened: {error}"
        )));
    }
}
