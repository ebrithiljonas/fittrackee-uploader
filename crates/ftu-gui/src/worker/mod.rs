//! Runs [`Command`]s on a background runtime.

mod account;
mod files;

use std::{
    io,
    sync::{Arc, Mutex, PoisonError, atomic::AtomicU64, mpsc},
    thread,
};

use eframe::egui;
use ftu_core::config::AppDirs;
use tokio::{
    sync::{RwLock, mpsc as commands},
    task::JoinHandle,
};

use crate::protocol::{Command, Event};

/// The interface's end of the connection to the worker.
#[derive(Debug)]
pub struct Handle {
    commands: commands::UnboundedSender<Command>,
    events: mpsc::Receiver<Event>,
}

/// The other end of a [`Handle`] without a worker, for tests.
#[derive(Debug)]
pub struct Remote {
    pub commands: commands::UnboundedReceiver<Command>,
    pub events: mpsc::Sender<Event>,
}

impl Handle {
    pub fn spawn(dirs: AppDirs, ctx: egui::Context) -> io::Result<Self> {
        let (handle, remote) = Self::detached();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()?;
        let shared = Arc::new(Shared {
            dirs,
            outbox: Outbox {
                events: remote.events,
                ctx,
            },
            online: RwLock::new(None),
            upload_gate: tokio::sync::Mutex::new(()),
            history_gate: Mutex::new(()),
            scan_generation: AtomicU64::new(0),
        });
        let mut inbox = remote.commands;
        thread::Builder::new()
            .name("worker".into())
            .spawn(move || runtime.block_on(dispatch(shared, &mut inbox)))?;
        Ok(handle)
    }

    pub fn detached() -> (Self, Remote) {
        let (command_sender, command_receiver) = commands::unbounded_channel();
        let (event_sender, event_receiver) = mpsc::channel();
        (
            Self {
                commands: command_sender,
                events: event_receiver,
            },
            Remote {
                commands: command_receiver,
                events: event_sender,
            },
        )
    }

    pub fn send(&self, command: Command) {
        if self.commands.send(command).is_err() {
            tracing::error!("the background worker has stopped");
        }
    }

    pub fn poll(&self) -> Option<Event> {
        self.events.try_recv().ok()
    }
}

#[derive(Debug, Clone)]
struct Outbox {
    events: mpsc::Sender<Event>,
    ctx: egui::Context,
}

impl Outbox {
    fn send(&self, event: Event) {
        // Fails only while the application is closing.
        if self.events.send(event).is_ok() {
            self.ctx.request_repaint();
        }
    }
}

#[derive(Debug)]
struct Shared {
    dirs: AppDirs,
    outbox: Outbox,
    online: RwLock<Option<account::Online>>,
    /// Uploads run one after the other, in the order requested.
    upload_gate: tokio::sync::Mutex<()>,
    /// The history file is read, changed and written as one step.
    history_gate: Mutex<()>,
    scan_generation: AtomicU64,
}

impl Shared {
    fn lock_history(&self) -> std::sync::MutexGuard<'_, ()> {
        self.history_gate
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

async fn dispatch(shared: Arc<Shared>, inbox: &mut commands::UnboundedReceiver<Command>) {
    files::publish_memory(&shared);
    // Only one change of the connection can be under way.
    let mut connecting: Option<JoinHandle<()>> = None;
    let mut cancel = |next: Option<JoinHandle<()>>| {
        if let Some(previous) = std::mem::replace(&mut connecting, next) {
            previous.abort();
        }
    };
    while let Some(command) = inbox.recv().await {
        let shared = shared.clone();
        match command {
            Command::Restore(config) => {
                cancel(Some(tokio::spawn(account::restore(shared, config))))
            }
            Command::Connect(request) => {
                cancel(Some(tokio::spawn(account::connect(shared, request))));
            }
            Command::CancelConnect => cancel(None),
            Command::Disconnect(config) => {
                cancel(Some(tokio::spawn(account::disconnect(shared, config))));
            }
            // Writes happen here, in order, so that a later one cannot be overtaken.
            Command::SaveConfig(config) => {
                if let Err(error) = config.save(&shared.dirs.config_file()) {
                    shared
                        .outbox
                        .send(Event::Problem(format!("Settings not saved: {error}")));
                }
            }
            Command::Remember {
                hash,
                file_name,
                disposition,
            } => files::update_history(&shared, |h| h.record(&hash, &file_name, disposition)),
            Command::Forget { hash } => files::update_history(&shared, |h| h.forget(&hash)),
            Command::Scan { config, generation } => files::start_scan(shared, config, generation),
            Command::Upload(request) => {
                tokio::spawn(files::upload(shared, *request));
            }
            Command::PickFolder { target, start } => files::pick_folder(shared, target, start),
        }
    }
}
