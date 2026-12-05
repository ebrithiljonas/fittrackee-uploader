//! What happens when the worker reports back.

use eframe::egui;

use super::{App, Connection, Scan, Screen};
use crate::{
    model::Status,
    protocol::{Account, Event, Failure, Uploaded},
    widgets::toast::Kind,
};

impl App {
    /// Takes in whatever the worker has reported.
    pub fn receive(&mut self, ctx: &egui::Context) {
        while let Some(event) = self.worker.poll() {
            self.handle(ctx, event);
        }
    }

    fn handle(&mut self, ctx: &egui::Context, event: Event) {
        match event {
            Event::SignedOut => {
                self.connection = Connection::SignedOut;
                self.screen = Screen::Onboarding(self.onboarding_form(false));
            }
            Event::Authorize { url } => {
                if matches!(self.connection, Connection::Connecting { .. }) {
                    ctx.open_url(egui::OpenUrl::new_tab(&url));
                    self.connection = Connection::Connecting { url: Some(url) };
                }
            }
            Event::Online(account) => self.came_online(account),
            Event::Offline { message } => self.connection = Connection::Offline(message),
            Event::Expired { message } => self.expired(message),
            Event::ConnectFailed { message, keyring } => self.connect_failed(message, keyring),
            Event::Disconnected { warning } => {
                self.connection = Connection::SignedOut;
                self.screen = Screen::Onboarding(self.onboarding_form(false));
                match warning {
                    Some(warning) => self.toasts.push(Kind::Error, warning),
                    None => self.toasts.push(Kind::Info, "Disconnected"),
                }
            }
            Event::ScanProgress {
                generation,
                done,
                total,
            } => {
                if generation == self.scan_generation {
                    self.scan = Scan::Running { done, total };
                }
            }
            Event::Scanned { generation, result } => {
                if generation != self.scan_generation {
                    return;
                }
                let (files, scan) = match result {
                    Ok(files) => (files, Scan::Idle),
                    Err(message) => (Vec::new(), Scan::Failed(message)),
                };
                let (catalog, defaults) = (self.catalog(), self.defaults());
                self.queue
                    .merge(files, &catalog, defaults, self.config.auto_skip_unreadable);
                self.scan = scan;
                self.scroll_to_selection = true;
            }
            Event::Memory(memory) => {
                self.memory = memory;
                let (catalog, defaults) = (self.catalog(), self.defaults());
                // Only fills in forms that have no sport yet.
                for item in &mut self.queue.items {
                    if item.status.is_open() && item.draft.sport_id.is_none() {
                        item.draft.adapt(&item.entry, &catalog, defaults);
                    }
                }
            }
            Event::UploadProgress { key, percent } => {
                if let Some(item) = self.queue.item_mut(key) {
                    item.progress = Some(percent);
                }
            }
            Event::UploadFinished { key, result } => self.upload_finished(key, result),
            Event::FolderPicked { target, path } => {
                if let Screen::Settings(edited) = &mut self.screen {
                    *target.setting(edited) = Some(path);
                }
            }
            Event::Problem(message) => self.toasts.push(Kind::Error, message),
        }
    }

    fn came_online(&mut self, account: Box<Account>) {
        let changed = self.config.instance_url.as_ref() != Some(&account.instance_url)
            || self.config.client_id.as_ref() != Some(&account.client_id);
        let newly = matches!(self.connection, Connection::Connecting { .. });
        self.config.instance_url = Some(account.instance_url.clone());
        self.config.client_id = Some(account.client_id.clone());
        if changed || newly {
            self.save_config();
        }
        if matches!(self.screen, Screen::Onboarding(_)) {
            self.screen = Screen::Main;
        }
        if newly {
            self.toasts.push(
                Kind::Success,
                format!("Connected as {} on {}", account.username, account.instance),
            );
        }
        self.queue.adapt(&account.catalog, self.defaults());
        self.connection = Connection::Online(account);
        // Without a folder there is nothing to do yet.
        if newly && self.config.source_dir.is_none() {
            self.screen = Screen::Settings(self.config.clone());
        }
    }

    fn connect_failed(&mut self, message: String, keyring: bool) {
        self.connection = Connection::SignedOut;
        let mut form = match std::mem::replace(&mut self.screen, Screen::Main) {
            Screen::Onboarding(form) => form,
            _ => self.onboarding_form(true),
        };
        form.error = Some(message);
        form.offer_token_file |= keyring;
        self.screen = Screen::Onboarding(form);
    }

    /// Uploads queued behind the first one report the same; only the first may reset the form, or
    /// they would wipe what the user is typing.
    fn upload_expired(&mut self, message: String) {
        if matches!(self.connection, Connection::Online(_)) {
            self.expired(message);
        }
    }

    fn expired(&mut self, message: String) {
        self.connection = Connection::SignedOut;
        let mut form = self.onboarding_form(true);
        form.error = Some(message);
        self.screen = Screen::Onboarding(form);
    }

    fn upload_finished(&mut self, key: u64, result: Result<Uploaded, Failure>) {
        let Some(item) = self.queue.item_mut(key) else {
            return;
        };
        item.progress = None;
        let name = item.entry.file_name();
        let uploaded = match result {
            Ok(uploaded) => uploaded,
            Err(failure) => {
                item.status = Status::Failed(failure.message.clone());
                self.toasts
                    .push(Kind::Error, format!("{name}: {}", failure.message));
                if failure.expired {
                    self.upload_expired(failure.message);
                }
                return;
            }
        };
        if let Some(path) = uploaded.moved_to {
            item.entry.path = path;
        }
        match uploaded.shortfall.clone() {
            Some(shortfall) => {
                item.status = Status::Incomplete(shortfall);
                self.toasts
                    .push(Kind::Error, format!("{name} needs checking"));
            }
            None => {
                item.status = Status::Uploaded;
                if uploaded.sent_before {
                    self.toasts.push(
                        Kind::Info,
                        format!("{name} had been uploaded before, nothing was sent"),
                    );
                } else {
                    self.toasts.push(Kind::Success, format!("{name} uploaded"));
                }
            }
        }
        if let Some(error) = uploaded.move_error {
            self.toasts.push(
                Kind::Error,
                format!("{name} is uploaded, but was not moved: {error}"),
            );
        }
        if uploaded.expired {
            self.upload_expired(uploaded.shortfall.unwrap_or_default());
        }
    }
}
