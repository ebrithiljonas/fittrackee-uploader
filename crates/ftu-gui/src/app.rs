//! The application window.
//!
//! This is the interface preview: it runs on sample data and nothing leaves the computer. Wiring
//! the actions to [`ftu_core`] replaces [`App::apply`].

use std::path::PathBuf;

use eframe::egui::{self, Align, Key, Layout, Modifiers, RichText, ThemePreference};
use egui_phosphor::regular as icon;
use ftu_core::config::{Config, Theme};

use crate::{
    action::Action,
    demo::{self, Workspace},
    format::Units,
    model::Status,
    theme::{self, palette},
    views::{details, onboarding, queue, settings},
    widgets::{
        common,
        map::MapView,
        toast::{self, Toasts},
    },
};

#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Fetch map tiles.
    pub online: bool,
    pub tile_cache: Option<PathBuf>,
    pub theme: Theme,
}

#[derive(Debug)]
pub enum Screen {
    Onboarding(onboarding::Form),
    Main,
    /// Holds the configuration being edited.
    Settings(Config),
}

#[derive(Debug)]
pub struct App {
    pub screen: Screen,
    pub workspace: Workspace,
    pub config: Config,
    pub toasts: Toasts,
    options: Options,
    map: MapView,
    scroll_to_selection: bool,
}

impl App {
    pub fn new(ctx: &egui::Context, options: Options) -> Self {
        theme::install(ctx);
        let config = Config {
            theme: options.theme,
            source_dir: Some("/media/watch/Activity".into()),
            ..Config::default()
        };
        apply_theme(ctx, config.theme);
        let map = MapView::new(
            ctx,
            &config.tile_url,
            options.tile_cache.clone(),
            options.online,
        );
        Self {
            screen: Screen::Main,
            workspace: demo::workspace(),
            config,
            toasts: Toasts::default(),
            options,
            map,
            scroll_to_selection: false,
        }
    }

    /// What an action does with sample data.
    pub fn apply(&mut self, ctx: &egui::Context, action: Action) {
        let queue = &mut self.workspace.queue;
        match action {
            Action::Select(index) => queue.select(index),
            Action::SelectRelative(offset) => {
                queue.select_relative(offset);
                self.scroll_to_selection = true;
            }
            Action::Upload => self.pretend_upload(),
            Action::Skip => {
                if let Some(item) = queue.selected_mut()
                    && item.status.is_open()
                {
                    item.status = Status::Skipped;
                    queue.advance();
                    self.scroll_to_selection = true;
                }
            }
            Action::Restore => {
                if let Some(item) = queue.selected_mut() {
                    item.status = Status::Pending;
                }
            }
            Action::Reload => {
                self.workspace = demo::workspace();
                self.toasts.push(toast::Kind::Info, "Sample files reloaded");
            }
            Action::OpenSettings => self.screen = Screen::Settings(self.config.clone()),
            Action::SaveSettings => {
                if let Screen::Settings(edited) = std::mem::replace(&mut self.screen, Screen::Main)
                {
                    let tiles_changed = edited.tile_url != self.map.template();
                    self.config = edited;
                    apply_theme(ctx, self.config.theme);
                    if tiles_changed {
                        self.map = MapView::new(
                            ctx,
                            &self.config.tile_url,
                            self.options.tile_cache.clone(),
                            self.options.online,
                        );
                    }
                    self.toasts
                        .push(toast::Kind::Info, "Applied until the preview is closed");
                }
            }
            Action::CloseSettings => self.screen = Screen::Main,
            Action::BrowseSourceFolder | Action::BrowseUploadedFolder => self.toasts.push(
                toast::Kind::Info,
                "Choosing folders is not part of the preview yet",
            ),
            Action::Connect => {
                self.screen = Screen::Main;
                self.toasts
                    .push(toast::Kind::Info, "Preview only: no connection was made");
            }
            Action::Disconnect => self.screen = Screen::Onboarding(onboarding::Form::default()),
        }
    }

    fn pretend_upload(&mut self) {
        let queue = &mut self.workspace.queue;
        let Some(item) = queue.selected_mut() else {
            return;
        };
        if item.blocker().is_some() {
            return;
        }
        item.status = Status::Uploaded;
        let title = item.draft.title.trim().to_owned();
        let name = item.entry.file_name();
        if !title.is_empty() {
            self.workspace.recent_titles.retain(|t| *t != title);
            self.workspace.recent_titles.insert(0, title);
        }
        queue.advance();
        self.scroll_to_selection = true;
        self.toasts.push(
            toast::Kind::Success,
            format!("{name} uploaded (preview, nothing was sent)"),
        );
    }

    fn shortcuts(&self, ctx: &egui::Context, actions: &mut Vec<Action>) {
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
                    common::pill(ui, "Preview · sample data", p.warning)
                        .on_hover_text("Nothing is read from your disk or sent anywhere.");
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if !matches!(self.screen, Screen::Main) {
                            return;
                        }
                        if common::icon_button(ui, icon::GEAR_SIX, "Settings (Ctrl+,)").clicked() {
                            actions.push(Action::OpenSettings);
                        }
                        let account = &self.workspace.account;
                        ui.label(
                            RichText::new(format!(
                                "{}  {} · {}",
                                icon::USER_CIRCLE,
                                account.username,
                                account.instance
                            ))
                            .color(p.muted),
                        );
                    });
                });
            });
    }

    fn main_screen(&mut self, ui: &mut egui::Ui, actions: &mut Vec<Action>) {
        let p = palette(ui);
        let account = &self.workspace.account;
        let units = Units::new(account.imperial_units, &account.timezone);
        let side = egui::Frame::new()
            .fill(p.surface)
            .inner_margin(egui::Margin::same(12));

        let scroll = std::mem::take(&mut self.scroll_to_selection);
        egui::Panel::left("queue")
            .default_size(290.0)
            .size_range(230.0..=420.0)
            .frame(side)
            .show(ui, |ui| {
                queue::show(ui, &self.workspace.queue, units, scroll, actions);
            });

        egui::Panel::right("details")
            .default_size(360.0)
            .size_range(320.0..=460.0)
            .frame(side)
            .show(ui, |ui| {
                let Workspace {
                    queue,
                    catalog,
                    recent_titles,
                    ..
                } = &mut self.workspace;
                let index = queue.selected;
                if let Some(item) = queue.selected_mut() {
                    // Widgets of different files must not share their state.
                    ui.push_id(index, |ui| {
                        details::show(ui, item, catalog, recent_titles, units, actions);
                    });
                }
            });

        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(p.background))
            .show(ui, |ui| {
                let Some(item) = self.workspace.queue.selected() else {
                    common::empty_state(ui, icon::TRAY, "Nothing to upload", "New files appear here.");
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
            });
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
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let mut actions = Vec::new();
        self.shortcuts(ui.ctx(), &mut actions);
        self.top_bar(ui, &mut actions);

        let p = palette(ui);
        match &mut self.screen {
            Screen::Main => self.main_screen(ui, &mut actions),
            Screen::Onboarding(form) => {
                let port = self.config.redirect_port;
                egui::CentralPanel::default()
                    .frame(
                        egui::Frame::new()
                            .fill(p.background)
                            .inner_margin(egui::Margin::same(16)),
                    )
                    .show(ui, |ui| onboarding::show(ui, form, port, &mut actions));
            }
            Screen::Settings(edited) => {
                settings::show(ui, edited, &self.workspace.account, &mut actions);
            }
        }
        self.toasts.show(ui);

        let ctx = ui.ctx().clone();
        let changed = !actions.is_empty();
        for action in actions {
            self.apply(&ctx, action);
        }
        if changed {
            ctx.request_repaint();
        }
    }
}
