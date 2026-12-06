//! Signing in: on the first start, and in a dialog when the password is needed again.

use eframe::egui::{self, Key, RichText, TextEdit, Ui};
use egui_phosphor::regular as icon;
use ftu_core::instance::InstanceUrl;

use crate::{
    action::Action,
    protocol::ConnectRequest,
    theme::{self, palette},
    widgets::common,
};

#[derive(Default)]
pub struct Form {
    pub instance: String,
    pub email: String,
    pub password: String,
    /// Store the password.
    pub remember: bool,
    pub allow_password_file: bool,
    /// Why the last attempt failed.
    pub error: Option<String>,
    /// No keyring is available.
    pub offer_password_file: bool,
}

impl std::fmt::Debug for Form {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Form")
            .field("instance", &self.instance)
            .field("remember", &self.remember)
            .field("error", &self.error)
            .finish_non_exhaustive()
    }
}

impl Form {
    pub fn is_complete(&self) -> bool {
        InstanceUrl::parse(&self.instance).is_ok()
            && !self.email.trim().is_empty()
            && !self.password.is_empty()
    }

    pub fn request(&self) -> ConnectRequest {
        ConnectRequest {
            instance: self.instance.clone(),
            email: self.email.clone(),
            password: self.password.clone(),
            remember: self.remember,
            allow_password_file: self.allow_password_file,
        }
    }
}

fn field(ui: &mut Ui, caption: &str, edit: TextEdit<'_>) -> egui::Response {
    let label = common::section_label(ui, caption);
    ui.add(edit.desired_width(f32::INFINITY))
        .labelled_by(label.id)
}

/// Password, the choice to keep it, and what went wrong. Enter in the password field signs in.
fn password_fields(ui: &mut Ui, form: &mut Form, actions: &mut Vec<Action>) {
    let p = palette(ui);
    let password = field(
        ui,
        "Password",
        TextEdit::singleline(&mut form.password).password(true),
    );
    if password.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
        actions.push(Action::Connect);
    }
    ui.checkbox(&mut form.remember, "Remember password");
    if let Some(error) = &form.error {
        ui.horizontal(|ui| {
            ui.label(RichText::new(icon::WARNING).color(p.danger));
            ui.add(egui::Label::new(error).wrap());
        });
    }
    if form.offer_password_file {
        ui.checkbox(
            &mut form.allow_password_file,
            "Keep the password in an unencrypted private file instead",
        );
    }
}

/// The sign in button, or progress while it is under way.
fn submit(ui: &mut Ui, form: &Form, signing_in: bool, cancel: Action, actions: &mut Vec<Action>) {
    ui.add_space(6.0);
    if signing_in {
        ui.horizontal(|ui| {
            ui.add(egui::Spinner::new().size(18.0));
            ui.label("Signing in…");
            if ui.button("Cancel").clicked() {
                actions.push(cancel);
            }
        });
        return;
    }
    let text = format!("{}  Sign in", icon::SIGN_IN);
    let width = ui.available_width();
    if common::primary_button(ui, form.is_complete(), &text, width).clicked() {
        actions.push(Action::Connect);
    }
}

/// The first start. `signing_in` is set while an attempt is under way.
pub fn show(ui: &mut Ui, form: &mut Form, signing_in: bool, actions: &mut Vec<Action>) {
    let p = palette(ui);
    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.vertical_centered(|ui| {
            ui.set_max_width(420.0);
            ui.add_space(28.0);
            ui.label(RichText::new(icon::PATH).size(40.0).color(p.accent));
            ui.label(RichText::new("Connect to FitTrackee").font(theme::semibold(24.0)));
            ui.label(RichText::new("Sign in as you would on the website.").color(p.muted));
            ui.add_space(14.0);

            ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                common::card(ui, |ui| {
                    ui.add_enabled_ui(!signing_in, |ui| {
                        field(
                            ui,
                            "Instance",
                            TextEdit::singleline(&mut form.instance).hint_text("fit.example.org"),
                        );
                        if let Err(error) = InstanceUrl::parse(&form.instance)
                            && !form.instance.trim().is_empty()
                        {
                            ui.colored_label(p.danger, error.to_string());
                        }
                        field(ui, "Email", TextEdit::singleline(&mut form.email));
                        password_fields(ui, form, actions);
                    });
                    submit(ui, form, signing_in, Action::CancelConnect, actions);
                });
            });
            ui.add_space(24.0);
        });
    });
}

/// The dialog asking for the password of a known account.
pub fn prompt(
    ctx: &egui::Context,
    form: &mut Form,
    signing_in: bool,
    waiting_uploads: usize,
    actions: &mut Vec<Action>,
) {
    let response = egui::Modal::new(egui::Id::unique("password_prompt")).show(ctx, |ui| {
        let p = palette(ui);
        ui.set_width(360.0);
        ui.heading("Sign in again");
        let instance = InstanceUrl::parse(&form.instance)
            .map_or_else(|_| form.instance.clone(), |url| url.display_name());
        ui.add(
            egui::Label::new(RichText::new(format!("{} on {instance}", form.email)).color(p.muted))
                .wrap(),
        );
        if waiting_uploads > 0 {
            ui.label(format!(
                "{waiting_uploads} upload(s) continue once you are signed in."
            ));
        }
        ui.add_space(6.0);
        ui.add_enabled_ui(!signing_in, |ui| password_fields(ui, form, actions));
        submit(ui, form, signing_in, Action::CancelSignIn, actions);
        if !signing_in {
            ui.horizontal(|ui| {
                if ui.button("Not now").clicked() {
                    actions.push(Action::CancelSignIn);
                }
                if ui.button("Use another account").clicked() {
                    actions.push(Action::Disconnect);
                }
            });
        }
    });
    if response.should_close() {
        actions.push(Action::CancelSignIn);
    }
}
