//! Drives the interface like a user, without a window or GPU.

#![allow(clippy::unwrap_used)]

use eframe::egui::{self, Key};
use egui_kittest::{Harness, kittest::Queryable};
use ftu_gui::{
    app::{App, Options, Screen},
    model::Status,
};

fn harness() -> Harness<'static, App> {
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_eframe(|cc| App::new(&cc.egui_ctx, Options::default()));
    harness.run_steps(3);
    harness
}

fn status(harness: &Harness<'_, App>, index: usize) -> Status {
    harness.state().workspace.queue.items[index].status.clone()
}

fn selected(harness: &Harness<'_, App>) -> usize {
    harness.state().workspace.queue.selected
}

#[test]
fn upload_button_moves_on_to_the_next_file() {
    let mut harness = harness();
    let upload = format!("{}  Upload", egui_phosphor::regular::UPLOAD_SIMPLE);
    harness.get_by_label(&upload).click();
    harness.run_steps(3);
    assert_eq!(status(&harness, 0), Status::Uploaded);
    assert_eq!(selected(&harness), 1);
}

#[test]
fn keyboard_skips_selects_and_uploads() {
    let mut harness = harness();
    harness.key_press(Key::S);
    harness.run_steps(3);
    assert_eq!(status(&harness, 0), Status::Skipped);
    harness.key_press(Key::ArrowDown);
    harness.run_steps(3);
    assert_eq!(selected(&harness), 2);
    harness.key_press(Key::Enter);
    harness.run_steps(3);
    assert_eq!(status(&harness, 2), Status::Uploaded);
}

#[test]
fn clicking_a_file_selects_it_and_unreadable_ones_cannot_be_uploaded() {
    let mut harness = harness();
    harness.get_by_label_contains("broken.gpx").click();
    harness.run_steps(3);
    assert_eq!(selected(&harness), 6);
    harness.key_press(Key::Enter);
    harness.run_steps(3);
    assert_eq!(status(&harness, 6), Status::Pending);
}

#[test]
fn typing_a_title_does_not_trigger_shortcuts_and_enter_submits() {
    let mut harness = harness();
    harness
        .get_by_role(egui::accesskit::Role::TextInput)
        .focus();
    harness.run_steps(2);
    harness.key_press(Key::S);
    harness
        .get_by_role(egui::accesskit::Role::TextInput)
        .type_text("Sunday spin");
    harness.run_steps(3);
    assert_eq!(status(&harness, 0), Status::Pending);
    harness.key_press(Key::Enter);
    harness.run_steps(3);
    assert_eq!(status(&harness, 0), Status::Uploaded);
    assert_eq!(harness.state().workspace.recent_titles[0], "Sunday spin");
}

#[test]
fn settings_are_only_applied_on_save() {
    let mut harness = harness();
    harness.get_by_label("Settings (Ctrl+,)").click();
    harness.run_steps(3);
    harness.get_by_label("Include sub-folders").click();
    harness.run_steps(3);
    harness.get_by_label("Cancel").click();
    harness.run_steps(3);
    assert!(matches!(harness.state().screen, Screen::Main));
    assert!(!harness.state().config.recursive);

    harness.get_by_label("Settings (Ctrl+,)").click();
    harness.run_steps(3);
    harness.get_by_label("Include sub-folders").click();
    harness.run_steps(3);
    harness.get_by_label("Save").click();
    harness.run_steps(3);
    assert!(harness.state().config.recursive);
}

#[test]
fn disconnecting_leads_to_onboarding() {
    let mut harness = harness();
    harness.get_by_label("Settings (Ctrl+,)").click();
    harness.run_steps(3);
    harness.get_by_label_contains("Disconnect").click();
    harness.run_steps(3);
    assert!(matches!(harness.state().screen, Screen::Onboarding(_)));
    harness.get_by_label_contains("Connect to FitTrackee");
}
