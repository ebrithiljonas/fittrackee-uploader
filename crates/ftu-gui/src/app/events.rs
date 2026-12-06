//! What happens when the worker reports back.

use super::{App, Connection, Scan, Screen};
use crate::{
    model::Status,
    protocol::{Account, Event, Failure, Uploaded},
    widgets::toast::Kind,
};

impl App {
    /// Takes in whatever the worker has reported.
    pub fn receive(&mut self) {
        while let Some(event) = self.worker.poll() {
            self.handle(event);
        }
    }

    fn handle(&mut self, event: Event) {
        match event {
            Event::SignedOut => {
                self.connection = Connection::SignedOut;
                self.screen = Screen::Onboarding(self.onboarding_form());
            }
            Event::Online(account) => self.came_online(account),
            Event::Offline { message } => self.connection = Connection::Offline(message),
            Event::Expired { message } => {
                if matches!(
                    self.connection,
                    Connection::Online(_) | Connection::Restoring
                ) {
                    self.expired(message);
                }
            }
            Event::ConnectFailed { message, keyring } => self.connect_failed(message, keyring),
            Event::Disconnected { warning } => {
                self.connection = Connection::SignedOut;
                if !matches!(self.screen, Screen::Onboarding(_)) {
                    self.screen = Screen::Onboarding(self.onboarding_form());
                }
                match warning {
                    Some(warning) => self.toasts.push(Kind::Error, warning),
                    None => self.toasts.push(Kind::Info, "Disconnected"),
                }
            }
            Event::PasswordForgotten => {
                self.config.remember_password = false;
                if let Connection::Online(account) = &mut self.connection {
                    account.password_saved = false;
                }
                self.save_config();
                self.toasts
                    .push(Kind::Info, "The password is no longer stored");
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
        let same = self.config.instance_url.as_ref() == Some(&account.instance_url)
            && self.config.email.as_ref() == Some(&account.email);
        let newly = matches!(self.connection, Connection::Connecting);
        self.config.instance_url = Some(account.instance_url.clone());
        self.config.email = Some(account.email.clone());
        if !same || newly {
            self.save_config();
        }
        if matches!(self.screen, Screen::Onboarding(_)) {
            self.screen = Screen::Main;
        }
        self.password_prompt = None;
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
        // Never to another account than the one the uploads were meant for.
        let waiting = std::mem::take(&mut self.waiting_uploads);
        if same {
            for key in waiting {
                self.resume_upload(key);
            }
        }
    }

    fn connect_failed(&mut self, message: String, keyring: bool) {
        self.connection = Connection::SignedOut;
        if let Some(form) = &mut self.password_prompt {
            form.error = Some(message);
            form.offer_password_file |= keyring;
            return;
        }
        let mut form = match std::mem::replace(&mut self.screen, Screen::Main) {
            Screen::Onboarding(form) => form,
            _ => self.onboarding_form(),
        };
        form.error = Some(message);
        form.offer_password_file |= keyring;
        self.screen = Screen::Onboarding(form);
    }

    /// Asks for the password. A dialog already open is left alone, or it would wipe what the
    /// user is typing.
    fn expired(&mut self, message: Option<String>) {
        self.connection = Connection::SignedOut;
        if self.password_prompt.is_none() {
            let mut form = self.onboarding_form();
            form.error = message;
            self.password_prompt = Some(form);
        }
    }

    fn upload_finished(&mut self, key: u64, result: Result<Uploaded, Failure>) {
        let Some(item) = self.queue.item_mut(key) else {
            return;
        };
        item.progress = None;
        let name = item.entry.file_name();
        let uploaded = match result {
            Ok(uploaded) => uploaded,
            // Nothing arrived, so it is safe to send it again after signing in.
            Err(failure) if failure.expired => {
                item.status = Status::Pending;
                if matches!(self.connection, Connection::Online(_)) {
                    self.expired(Some(failure.message));
                }
                if self.password_prompt.is_some() {
                    self.waiting_uploads.push(key);
                }
                return;
            }
            Err(failure) => {
                item.status = Status::Failed(failure.message.clone());
                self.toasts
                    .push(Kind::Error, format!("{name}: {}", failure.message));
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
                if !self.config.notify_uploads {
                    // The list shows it; only problems need to interrupt.
                } else if uploaded.sent_before {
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
        if uploaded.expired && matches!(self.connection, Connection::Online(_)) {
            self.expired(uploaded.shortfall);
        }
    }
}
