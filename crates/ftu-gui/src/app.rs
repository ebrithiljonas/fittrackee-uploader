//! The application window: state, and what happens on user actions and worker events.

use std::path::PathBuf;

use eframe::egui::{self, Align, Key, Layout, Modifiers, RichText, ThemePreference};
use egui_phosphor::regular as icon;
use ftu_core::{
    config::{Config, Theme},
    queue::Disposition,
};

use crate::{
    action::Action,
    format::Units,
    model::{Catalog, Defaults, Queue, Status},
    protocol::{Account, Command, Event, Failure, FolderTarget, Memory, UploadRequest, Uploaded},
    theme::{self, palette},
    views::{details, onboarding, queue, settings},
    widgets::{
        common,
        map::MapView,
        toast::{Kind, Toasts},
    },
    worker::Handle,
};

#[derive(Debug, Clone, Default)]
pub struct Options {
    pub config: Config,
    /// Why the configuration could not be loaded. Nothing is written over it then.
    pub config_problem: Option<String>,
    /// Fetch map tiles.
    pub online: bool,
    pub tile_cache: Option<PathBuf>,
}

#[derive(Debug)]
pub enum Screen {
    Onboarding(onboarding::Form),
    Main,
    /// Holds the configuration being edited.
    Settings(Config),
}

#[derive(Debug)]
pub enum Connection {
    SignedOut,
    Restoring,
    /// Waiting for the browser; the address is known once the instance answered.
    Connecting {
        url: Option<String>,
    },
    Online(Box<Account>),
    Offline(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scan {
    Idle,
    Running { done: usize, total: usize },
    Failed(String),
}

#[derive(Debug)]
pub struct App {
    pub screen: Screen,
    pub connection: Connection,
    pub config: Config,
    pub queue: Queue,
    pub scan: Scan,
    pub memory: Memory,
    pub toasts: Toasts,
    /// The user tried to close the window while uploading.
    pub confirm_close: bool,
    close_confirmed: bool,
    worker: Handle,
    options: Options,
    map: MapView,
    scroll_to_selection: bool,
    scan_generation: u64,
    started: bool,
}

impl App {
    pub fn new(ctx: &egui::Context, options: Options, worker: Handle) -> Self {
        theme::install(ctx);
        let config = options.config.clone();
        apply_theme(ctx, config.theme);
        let map = MapView::new(
            ctx,
            &config.tile_url,
            options.tile_cache.clone(),
            options.online,
        );
        let configured = config.instance_url.is_some() && config.client_id.is_some();
        let mut app = Self {
            screen: Screen::Main,
            connection: Connection::Restoring,
            queue: Queue::default(),
            scan: Scan::Idle,
            memory: Memory::default(),
            toasts: Toasts::default(),
            confirm_close: false,
            close_confirmed: false,
            worker,
            options,
            map,
            scroll_to_selection: false,
            scan_generation: 0,
            started: false,
            config,
        };
        if configured {
            app.worker.send(Command::Restore(app.config.clone()));
        } else {
            app.connection = Connection::SignedOut;
            app.screen = Screen::Onboarding(app.onboarding_form(false));
        }
        if let Some(problem) = &app.options.config_problem {
            app.toasts.push(Kind::Error, problem.clone());
        }
        app.start_scan();
        app
    }

    pub fn account(&self) -> Option<&Account> {
        match &self.connection {
            Connection::Online(account) => Some(account),
            _ => None,
        }
    }

    fn defaults(&self) -> Defaults {
        Defaults {
            last_sport_id: self.memory.last_sport_id,
            add_stats: self.config.add_stats_to_notes,
        }
    }

    fn catalog(&self) -> Catalog {
        self.account()
            .map(|a| a.catalog.clone())
            .unwrap_or_default()
    }

    fn onboarding_form(&self, secret_saved: bool) -> onboarding::Form {
        onboarding::Form {
            instance: self.config.instance_url.clone().unwrap_or_default(),
            client_id: self.config.client_id.clone().unwrap_or_default(),
            client_secret: String::new(),
            secret_saved,
            allow_token_file: self.config.allow_token_file,
            error: None,
            offer_token_file: false,
        }
    }

    fn save_config(&mut self) {
        if self.options.config_problem.is_none() {
            self.worker.send(Command::SaveConfig(self.config.clone()));
        }
    }

    fn start_scan(&mut self) {
        self.scan_generation += 1;
        self.scan = if self.config.source_dir.is_some() {
            Scan::Running { done: 0, total: 0 }
        } else {
            Scan::Idle
        };
        self.worker.send(Command::Scan {
            config: self.config.clone(),
            generation: self.scan_generation,
        });
    }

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
            Event::ConnectFailed { message, keyring } => {
                self.connection = Connection::SignedOut;
                let mut form = match std::mem::replace(&mut self.screen, Screen::Main) {
                    Screen::Onboarding(form) => form,
                    _ => self.onboarding_form(true),
                };
                form.error = Some(message);
                form.offer_token_file |= keyring;
                self.screen = Screen::Onboarding(form);
            }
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
                    match target {
                        FolderTarget::Source => edited.source_dir = Some(path),
                        FolderTarget::Uploaded => edited.uploaded_dir = Some(path),
                    }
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
        match result {
            Ok(uploaded) => {
                if uploaded.errors.is_empty() {
                    item.status = Status::Uploaded;
                    self.toasts.push(Kind::Success, format!("{name} uploaded"));
                } else {
                    let rejected: Vec<String> = uploaded
                        .errors
                        .iter()
                        .map(|(file, reason)| format!("{file}: {reason}"))
                        .collect();
                    let message = format!(
                        "{} workouts imported, not imported: {}",
                        uploaded.created,
                        rejected.join("; ")
                    );
                    item.status = Status::Partial(message);
                    self.toasts
                        .push(Kind::Error, format!("{name} was only partly imported"));
                }
                if let Some(path) = uploaded.moved_to {
                    item.entry.path = path;
                }
                if let Some(error) = uploaded.move_error {
                    self.toasts.push(
                        Kind::Error,
                        format!("{name} is uploaded, but was not moved: {error}"),
                    );
                }
            }
            Err(failure) => {
                item.status = Status::Failed(failure.message.clone());
                self.toasts
                    .push(Kind::Error, format!("{name}: {}", failure.message));
                if failure.expired {
                    self.expired(failure.message);
                }
            }
        }
    }

    pub fn apply(&mut self, ctx: &egui::Context, action: Action) {
        match action {
            Action::Select(index) => self.queue.select(index),
            Action::SelectRelative(offset) => {
                self.queue.select_relative(offset);
                self.scroll_to_selection = true;
            }
            Action::Upload => self.upload(),
            Action::Skip => self.skip(),
            Action::Restore => self.restore(),
            Action::Reload => self.start_scan(),
            Action::ToggleDone => {
                self.queue.show_done = !self.queue.show_done;
                self.queue.settle();
            }
            Action::OpenSettings => self.screen = Screen::Settings(self.config.clone()),
            Action::SaveSettings => self.save_settings(ctx),
            Action::CloseSettings => self.screen = Screen::Main,
            Action::Browse(target) => {
                if let Screen::Settings(edited) = &self.screen {
                    let start = match target {
                        FolderTarget::Source => edited.source_dir.clone(),
                        FolderTarget::Uploaded => edited.uploaded_dir.clone(),
                    };
                    self.worker.send(Command::PickFolder { target, start });
                }
            }
            Action::Connect => self.connect(),
            Action::CancelConnect => {
                self.worker.send(Command::CancelConnect);
                self.connection = Connection::SignedOut;
            }
            Action::Retry => {
                self.connection = Connection::Restoring;
                self.screen = Screen::Main;
                self.worker.send(Command::Restore(self.config.clone()));
            }
            Action::Disconnect => {
                self.worker.send(Command::Disconnect(self.config.clone()));
                self.connection = Connection::SignedOut;
                self.screen = Screen::Onboarding(self.onboarding_form(false));
            }
            Action::ConfirmClose => {
                self.close_confirmed = true;
                self.confirm_close = false;
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            Action::KeepOpen => self.confirm_close = false,
        }
    }

    fn upload(&mut self) {
        let Some(account) = self.account() else {
            return;
        };
        let catalog = account.catalog.clone();
        let config = self.config.clone();
        let Some(item) = self.queue.selected_mut() else {
            return;
        };
        if item.blocker(true).is_some() {
            return;
        }
        let Some(sport) = item.draft.sport_id.and_then(|id| catalog.sport(id)) else {
            return;
        };
        item.status = Status::Uploading;
        item.from_history = false;
        let request = UploadRequest {
            key: item.key,
            entry: item.entry.clone(),
            choices: item.draft.choices(sport.id),
            sport_label: sport.label.clone(),
            config,
        };
        self.worker.send(Command::Upload(Box::new(request)));
        self.queue.advance();
        self.scroll_to_selection = true;
    }

    fn skip(&mut self) {
        let Some(item) = self.queue.selected_mut() else {
            return;
        };
        if !item.status.is_open() {
            return;
        }
        item.status = Status::Skipped;
        let command = Command::Remember {
            hash: item.entry.hash.clone(),
            file_name: item.entry.file_name(),
            disposition: Disposition::Skipped,
        };
        self.worker.send(command);
        self.queue.advance();
        self.scroll_to_selection = true;
    }

    fn restore(&mut self) {
        let Some(item) = self.queue.selected_mut() else {
            return;
        };
        if item.status == Status::Uploading {
            return;
        }
        item.status = Status::Pending;
        item.from_history = false;
        let hash = item.entry.hash.clone();
        self.worker.send(Command::Forget { hash });
    }

    fn connect(&mut self) {
        let Screen::Onboarding(form) = &mut self.screen else {
            return;
        };
        form.error = None;
        let request = form.request(self.config.redirect_port);
        self.config.allow_token_file = form.allow_token_file;
        self.connection = Connection::Connecting { url: None };
        self.worker.send(Command::Connect(request));
    }

    fn save_settings(&mut self, ctx: &egui::Context) {
        let Screen::Settings(edited) = &self.screen else {
            return;
        };
        if let Some(problem) = settings::problem(edited) {
            self.toasts.push(Kind::Error, problem);
            return;
        }
        let edited = edited.clone();
        self.screen = Screen::Main;
        let old = std::mem::replace(&mut self.config, edited);
        apply_theme(ctx, self.config.theme);
        if self.config.tile_url != self.map.template() {
            self.map = MapView::new(
                ctx,
                &self.config.tile_url,
                self.options.tile_cache.clone(),
                self.options.online,
            );
        }
        self.save_config();
        if let Some(problem) = &self.options.config_problem {
            self.toasts.push(
                Kind::Error,
                format!("Applied for now, but not saved: {problem}"),
            );
        }
        let rescan = old.source_dir != self.config.source_dir
            || old.recursive != self.config.recursive
            || old.sort != self.config.sort
            || old.uploaded_dir != self.config.uploaded_dir
            || old.auto_skip_unreadable != self.config.auto_skip_unreadable;
        if old.add_stats_to_notes != self.config.add_stats_to_notes {
            for item in &mut self.queue.items {
                item.draft.add_stats = self.config.add_stats_to_notes;
            }
        }
        if rescan {
            self.start_scan();
        }
    }

    fn shortcuts(&self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        if self.confirm_close {
            return;
        }
        let typing = ctx.egui_wants_keyboard_input();
        ctx.input_mut(|input| match &self.screen {
            Screen::Settings(_) => {
                if !typing && input.consume_key(Modifiers::NONE, Key::Escape) {
                    actions.push(Action::CloseSettings);
                }
            }
            Screen::Onboarding(_) => {}
            Screen::Main => {
                if input.consume_key(Modifiers::COMMAND, Key::Comma) {
                    actions.push(Action::OpenSettings);
                }
                if input.consume_key(Modifiers::COMMAND, Key::R) {
                    actions.push(Action::Reload);
                }
                if input.consume_key(Modifiers::COMMAND, Key::Enter) {
                    actions.push(Action::Upload);
                }
                // Plain keys belong to whatever has the focus.
                if typing {
                    return;
                }
                for (key, action) in [
                    (Key::Enter, Action::Upload),
                    (Key::S, Action::Skip),
                    (Key::ArrowDown, Action::SelectRelative(1)),
                    (Key::ArrowUp, Action::SelectRelative(-1)),
                ] {
                    if input.consume_key(Modifiers::NONE, key) {
                        actions.push(action);
                    }
                }
            }
        });
    }

    fn top_bar(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let p = palette(ui);
        egui::Panel::top("top_bar")
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(p.surface)
                    .inner_margin(egui::Margin::symmetric(14, 9)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(icon::PATH).size(22.0).color(p.accent));
                    ui.label(RichText::new("FitTrackee Uploader").font(theme::semibold(15.0)));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if !matches!(self.screen, Screen::Main) {
                            return;
                        }
                        if common::icon_button(ui, icon::GEAR_SIX, "Settings (Ctrl+,)").clicked() {
                            actions.push(Action::OpenSettings);
                        }
                        self.connection_status(ui, actions);
                    });
                });
            });
    }

    /// Right to left.
    fn connection_status(&self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let p = palette(ui);
        match &self.connection {
            Connection::Online(account) => {
                ui.label(
                    RichText::new(format!(
                        "{}  {} · {}",
                        icon::USER_CIRCLE,
                        account.username,
                        account.instance
                    ))
                    .color(p.muted),
                );
            }
            Connection::Restoring | Connection::Connecting { .. } => {
                ui.label(RichText::new("Connecting…").color(p.muted));
                ui.add(egui::Spinner::new().size(16.0));
            }
            Connection::Offline(message) => {
                if ui
                    .button(format!("{}  Retry", icon::ARROWS_CLOCKWISE))
                    .clicked()
                {
                    actions.push(Action::Retry);
                }
                common::pill(ui, "Offline", p.warning).on_hover_text(message);
            }
            Connection::SignedOut => {
                common::pill(ui, "Not connected", p.warning);
            }
        }
    }

    fn main_screen(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let p = palette(ui);
        let account = match &self.connection {
            Connection::Online(account) => Some(account),
            _ => None,
        };
        let units = account.map_or_else(Units::default, |a| {
            Units::new(a.imperial_units, a.timezone.as_deref())
        });
        let side = egui::Frame::new()
            .fill(p.surface)
            .inner_margin(egui::Margin::same(12));

        let scroll = std::mem::take(&mut self.scroll_to_selection);
        egui::Panel::left("queue")
            .default_size(290.0)
            .size_range(230.0..=420.0)
            .frame(side)
            .show(ui, |ui| {
                let view = queue::View {
                    queue: &self.queue,
                    scan: &self.scan,
                    folder: self.config.source_dir.as_deref(),
                    units,
                    scroll_to_selection: scroll,
                };
                queue::show(ui, &view, actions);
            });

        if self.queue.selected().is_some() {
            egui::Panel::right("details")
                .default_size(360.0)
                .size_range(320.0..=460.0)
                .frame(side)
                .show(ui, |ui| {
                    let empty = Catalog::default();
                    let context = details::Context {
                        catalog: account.map_or(&empty, |a| &a.catalog),
                        online: account.is_some(),
                        recent_titles: &self.memory.recent_titles,
                        units,
                    };
                    if let Some(item) = self.queue.selected_mut() {
                        // Widgets of different files must not share their state.
                        ui.push_id(item.key, |ui| {
                            details::show(ui, item, &context, actions);
                        });
                    }
                });
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(p.background))
            .show(ui, |ui| self.preview(ui));
    }

    fn preview(&mut self, ui: &mut egui::Ui) {
        let Some(item) = self.queue.selected() else {
            let (symbol, title, text) = match &self.scan {
                Scan::Running { .. } => (icon::HOURGLASS, "Reading files…", "This takes a moment."),
                Scan::Failed(message) => {
                    (icon::WARNING, "The folder cannot be read", message.as_str())
                }
                Scan::Idle if self.config.source_dir.is_none() => (
                    icon::FOLDER_OPEN,
                    "Where are your workouts?",
                    "Choose the folder with your workout files in the settings.",
                ),
                Scan::Idle => (
                    icon::CHECK_CIRCLE,
                    "Nothing to upload",
                    "New files appear here after reloading.",
                ),
            };
            common::empty_state(ui, symbol, title, text);
            return;
        };
        match (&item.entry.preview, item.entry.summary()) {
            (_, Some(summary)) if summary.has_positions() => {
                self.map.show(ui, &item.entry.hash, summary);
            }
            (Err(_), _) => common::empty_state(
                ui,
                icon::FILE_X,
                "This file cannot be read",
                "It may be incomplete. Copy it from the device again, or skip it.",
            ),
            (_, Some(_)) => common::empty_state(
                ui,
                icon::BARBELL,
                "No GPS data",
                "Typical for treadmill and trainer sessions. The numbers on the right are uploaded.",
            ),
            _ => common::empty_state(
                ui,
                icon::MAP_TRIFOLD,
                "No preview for this format",
                "The file can still be uploaded as it is.",
            ),
        }
    }

    fn guard_close(&mut self, ctx: &egui::Context, actions: &mut Vec<Action>) {
        let requested = ctx.input(|i| i.viewport().close_requested());
        if requested && !self.close_confirmed && self.queue.uploading_count() > 0 {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.confirm_close = true;
        }
        if !self.confirm_close {
            return;
        }
        let uploading = self.queue.uploading_count();
        if uploading == 0 {
            self.confirm_close = false;
            return;
        }
        let response = egui::Modal::new(egui::Id::unique("confirm_close")).show(ctx, |ui| {
            ui.set_max_width(380.0);
            ui.heading("Uploads are still running");
            ui.add(
                egui::Label::new(format!(
                    "{uploading} upload(s) have not finished. Closing now may leave them \
                     incomplete or send them twice next time."
                ))
                .wrap(),
            );
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if common::primary_button(ui, true, "Keep running", 160.0).clicked() {
                    actions.push(Action::KeepOpen);
                }
                if common::secondary_button(ui, true, "Close anyway", 140.0).clicked() {
                    actions.push(Action::ConfirmClose);
                }
            });
        });
        if response.should_close() {
            actions.push(Action::KeepOpen);
        }
    }
}

fn apply_theme(ctx: &egui::Context, theme: Theme) {
    ctx.set_theme(match theme {
        Theme::System => ThemePreference::System,
        Theme::Light => ThemePreference::Light,
        Theme::Dark => ThemePreference::Dark,
    });
}

impl eframe::App for App {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        // Here rather than in `ui`, so that results arrive while the window is hidden.
        if !self.started {
            self.started = true;
            ctx.request_repaint();
        }
        self.receive(ctx);
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let mut actions = Vec::new();
        self.shortcuts(ui.ctx(), &mut actions);
        self.top_bar(ui, &mut actions);

        let p = palette(ui);
        let account = match &self.connection {
            Connection::Online(account) => Some(account.as_ref()),
            _ => None,
        };
        match &mut self.screen {
            Screen::Main => self.main_screen(ui, &mut actions),
            Screen::Onboarding(form) => {
                let waiting = match &self.connection {
                    Connection::Connecting { url } => Some(url.as_deref()),
                    _ => None,
                };
                let port = self.config.redirect_port;
                egui::CentralPanel::default()
                    .frame(
                        egui::Frame::new()
                            .fill(p.background)
                            .inner_margin(egui::Margin::same(16)),
                    )
                    .show(ui, |ui| {
                        onboarding::show(ui, form, waiting, port, &mut actions);
                    });
            }
            Screen::Settings(edited) => settings::show(ui, edited, account, &mut actions),
        }
        let ctx = ui.ctx().clone();
        self.guard_close(&ctx, &mut actions);
        self.toasts.show(ui);

        let changed = !actions.is_empty();
        for action in actions {
            self.apply(&ctx, action);
        }
        if changed {
            ctx.request_repaint();
        }
    }
}
