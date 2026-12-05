//! First start: connecting to an instance.

use eframe::egui::{self, RichText, TextEdit, Ui};
use egui_phosphor::regular as icon;
use ftu_core::{auth, instance::InstanceUrl};

use crate::{
    action::Action,
    theme::{self, palette},
    widgets::common,
};

#[derive(Debug, Default)]
pub struct Form {
    pub instance: String,
    pub client_id: String,
    pub client_secret: String,
}

fn step(ui: &mut Ui, number: u8, title: &str, add: impl FnOnce(&mut Ui)) {
    let p = palette(ui);
    common::card(ui, |ui| {
        ui.horizontal(|ui| {
            common::pill(ui, number.to_string(), p.accent);
            ui.label(RichText::new(title).font(theme::semibold(14.0)));
        });
        add(ui);
    });
}

fn copy_row(ui: &mut Ui, caption: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.add_sized(
            [86.0, 20.0],
            egui::Label::new(RichText::new(caption).weak()),
        );
        if common::icon_button(ui, icon::COPY, &format!("Copy {caption}")).clicked() {
            ui.ctx().copy_text(value.to_owned());
        }
        ui.add(egui::Label::new(RichText::new(value).monospace()).wrap());
    });
}

pub fn show(ui: &mut Ui, form: &mut Form, redirect_port: u16, actions: &mut Vec<Action>) {
    let p = palette(ui);
    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.vertical_centered(|ui| {
            ui.set_max_width(560.0);
            ui.add_space(28.0);
            ui.label(RichText::new(icon::PATH).size(40.0).color(p.accent));
            ui.label(RichText::new("Connect to FitTrackee").font(theme::semibold(24.0)));
            ui.label(
                RichText::new("Needed once per instance. Your password stays in the browser.")
                    .color(p.muted),
            );
            ui.add_space(14.0);

            let instance = InstanceUrl::parse(&form.instance);
            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                step(ui, 1, "Your instance", |ui| {
                    ui.add(
                        TextEdit::singleline(&mut form.instance)
                            .hint_text("fit.example.org")
                            .desired_width(f32::INFINITY),
                    );
                    match &instance {
                        Ok(url) if url.is_insecure() => {
                            ui.colored_label(
                                p.warning,
                                format!(
                                    "{}  Without https your data can be read on the network.",
                                    icon::WARNING
                                ),
                            );
                        }
                        Err(error) if !form.instance.trim().is_empty() => {
                            ui.colored_label(p.danger, error.to_string());
                        }
                        _ => {}
                    }
                });

                step(ui, 2, "Register the uploader as an app there", |ui| {
                    ui.label(
                        RichText::new("Open the page, choose any name and enter these values:")
                            .color(p.muted),
                    );
                    copy_row(ui, "Redirect URL", &auth::redirect_uri(redirect_port));
                    copy_row(ui, "Scopes", &auth::SCOPES.join(" "));
                    let text = format!("{}  Open registration page", icon::ARROW_SQUARE_OUT);
                    if ui
                        .add_enabled(instance.is_ok(), egui::Button::new(text))
                        .clicked()
                        && let Ok(url) = &instance
                    {
                        ui.ctx()
                            .open_url(egui::OpenUrl::new_tab(auth::app_registration_url(url)));
                    }
                });

                step(ui, 3, "Enter what FitTrackee shows you", |ui| {
                    ui.add(
                        TextEdit::singleline(&mut form.client_id)
                            .hint_text("Client ID")
                            .desired_width(f32::INFINITY),
                    );
                    ui.add(
                        TextEdit::singleline(&mut form.client_secret)
                            .hint_text("Client secret")
                            .password(true)
                            .desired_width(f32::INFINITY),
                    );
                });

                ui.add_space(6.0);
                let complete = instance.is_ok()
                    && !form.client_id.trim().is_empty()
                    && !form.client_secret.trim().is_empty();
                let text = format!("{}  Connect in the browser", icon::PLUGS_CONNECTED);
                if common::primary_button(ui, complete, &text, ui.available_width()).clicked() {
                    actions.push(Action::Connect);
                }
            });
            ui.add_space(24.0);
        });
    });
}
