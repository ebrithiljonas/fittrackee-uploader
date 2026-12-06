//! Settings. Edits a copy of the configuration, applied only on "Save".

use std::path::PathBuf;

use eframe::egui::{self, Align, Layout, RichText, TextEdit, Ui};
use egui_phosphor::regular as icon;
use ftu_core::config::{Config, SortOrder, Theme};

use crate::{
    action::Action,
    protocol::{Account, FolderTarget},
    theme::{self, palette},
    widgets::common,
};

fn section(ui: &mut Ui, symbol: &str, title: &str, add: impl FnOnce(&mut Ui)) {
    common::card(ui, |ui| {
        ui.label(RichText::new(format!("{symbol}  {title}")).font(theme::semibold(14.0)));
        add(ui);
    });
}

fn folder_row(
    ui: &mut Ui,
    caption: &str,
    path: &mut Option<PathBuf>,
    browse: Action,
    actions: &mut Vec<Action>,
) {
    common::section_label(ui, caption);
    ui.horizontal(|ui| {
        let mut text = path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let field = TextEdit::singleline(&mut text)
            .hint_text("Not set")
            .desired_width(ui.available_width() - 100.0);
        if ui.add(field).changed() {
            *path = (!text.is_empty()).then(|| PathBuf::from(text));
        }
        if ui
            .button(format!("{}  Browse", icon::FOLDER_OPEN))
            .clicked()
        {
            actions.push(browse);
        }
    });
}

/// What keeps these settings from being saved.
pub fn problem(config: &Config) -> Option<&'static str> {
    if config.move_after_upload {
        match &config.uploaded_dir {
            None => return Some("Choose a folder for uploaded files."),
            Some(uploaded) if Some(uploaded) == config.source_dir.as_ref() => {
                return Some("Uploaded files cannot be moved into the source folder itself.");
            }
            Some(uploaded) if !uploaded.is_dir() => {
                return Some("The folder for uploaded files does not exist.");
            }
            Some(_) => {}
        }
    }
    let tiles = &config.tile_url;
    let valid = (tiles.starts_with("https://") || tiles.starts_with("http://"))
        && ["{z}", "{x}", "{y}"]
            .iter()
            .all(|part| tiles.contains(part));
    (!valid).then_some("The map tile address needs http(s) and {z}, {x} and {y}.")
}

pub fn show(
    ui: &mut Ui,
    config: &mut Config,
    account: Option<&Account>,
    password_saved: bool,
    actions: &mut Vec<Action>,
) {
    let p = palette(ui);
    egui::Panel::bottom("settings_actions")
        .resizable(false)
        .frame(
            egui::Frame::new()
                .fill(p.surface)
                .inner_margin(egui::Margin::symmetric(24, 12)),
        )
        .show(ui, |ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if common::primary_button(ui, true, "Save", 120.0).clicked() {
                    actions.push(Action::SaveSettings);
                }
                if common::secondary_button(ui, true, "Cancel", 100.0).clicked() {
                    actions.push(Action::CloseSettings);
                }
            });
        });

    egui::CentralPanel::default()
        .frame(egui::Frame::new().fill(p.background))
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .auto_shrink(false)
                .show(ui, |ui| {
                    let width = 620.0_f32.min(ui.available_width() - 32.0);
                    let margin = (ui.available_width() - width) / 2.0;
                    ui.horizontal(|ui| {
                        ui.add_space(margin);
                        ui.vertical(|ui| {
                            ui.set_width(width);
                            ui.add_space(20.0);
                            ui.label(RichText::new("Settings").font(theme::semibold(22.0)));
                            body(ui, config, account, password_saved, actions);
                            ui.add_space(20.0);
                        });
                    });
                });
        });
}

fn body(
    ui: &mut Ui,
    config: &mut Config,
    account: Option<&Account>,
    password_saved: bool,
    actions: &mut Vec<Action>,
) {
    let p = palette(ui);
    section(ui, icon::USER_CIRCLE, "Account", |ui| {
        ui.horizontal(|ui| {
            ui.label(match (account, &config.instance_url) {
                (Some(account), _) => format!("{} on {}", account.username, account.instance),
                (None, Some(url)) => format!("Not connected to {url}"),
                (None, None) => "Not connected".to_owned(),
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .button(format!("{}  Disconnect", icon::SIGN_OUT))
                    .clicked()
                {
                    actions.push(Action::Disconnect);
                }
                if password_saved
                    && ui
                        .button(format!("{}  Forget saved password", icon::KEY))
                        .clicked()
                {
                    actions.push(Action::ForgetPassword);
                }
            });
        });
        ui.checkbox(
            &mut config.allow_password_file,
            "Without a system keyring, keep the password in an unencrypted private file",
        );
    });

    section(ui, icon::FOLDERS, "Files", |ui| {
        folder_row(
            ui,
            "Source folder",
            &mut config.source_dir,
            Action::Browse(FolderTarget::Source),
            actions,
        );
        ui.checkbox(&mut config.recursive, "Include sub-folders");
        ui.checkbox(
            &mut config.auto_skip_unreadable,
            "Skip unreadable files automatically",
        );
        ui.horizontal(|ui| {
            ui.label("Order");
            ui.selectable_value(&mut config.sort, SortOrder::NewestFirst, "Newest first");
            ui.selectable_value(&mut config.sort, SortOrder::OldestFirst, "Oldest first");
        });
    });

    section(ui, icon::UPLOAD_SIMPLE, "After uploading", |ui| {
        ui.checkbox(
            &mut config.move_after_upload,
            "Move the file to another folder",
        );
        ui.add_enabled_ui(config.move_after_upload, |ui| {
            folder_row(
                ui,
                "Folder for uploaded files",
                &mut config.uploaded_dir,
                Action::Browse(FolderTarget::Uploaded),
                actions,
            );
            ui.checkbox(
                &mut config.rename_after_upload,
                "Add sport and title to the file name",
            );
        });
        ui.checkbox(
            &mut config.add_stats_to_notes,
            "Append heart rate and calories to the notes by default",
        );
        ui.checkbox(
            &mut config.notify_uploads,
            "Show a notification for successful uploads",
        )
        .on_hover_text("Failed and incomplete uploads are always reported");
    });

    section(ui, icon::PAINT_BRUSH, "Appearance and map", |ui| {
        ui.horizontal(|ui| {
            ui.label("Theme");
            for (value, symbol, name) in [
                (Theme::System, icon::MONITOR, "System"),
                (Theme::Light, icon::SUN, "Light"),
                (Theme::Dark, icon::MOON, "Dark"),
            ] {
                ui.selectable_value(&mut config.theme, value, format!("{symbol}  {name}"));
            }
        });
        common::section_label(ui, "Map tile address");
        ui.add(TextEdit::singleline(&mut config.tile_url).desired_width(f32::INFINITY));
        ui.label(
            RichText::new("Use {z}, {x} and {y}. Check the usage policy of the provider.")
                .size(11.5)
                .color(p.muted),
        );
    });
}
