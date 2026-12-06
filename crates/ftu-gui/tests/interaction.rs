//! Drives the interface like a user, without a window, GPU, network or worker.

#![allow(clippy::unwrap_used)]

mod support;

use std::cell::RefCell;

use eframe::egui::{self, Key, accesskit::Role};
use egui_kittest::{Harness, kittest::Queryable};
use egui_phosphor::regular as icon;
use ftu_core::queue::Disposition;
use ftu_gui::{
    app::{App, Connection, Options, Screen},
    model::Status,
    protocol::{Command, Event, Failure, ScannedFile, Uploaded},
    worker::Remote,
};

struct Test {
    harness: Harness<'static, App>,
    remote: Remote,
}

fn start(options: Options) -> Test {
    let remote = std::rc::Rc::new(RefCell::new(None));
    let slot = remote.clone();
    let harness = Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_eframe(move |cc| {
            let (app, remote) = support::app(&cc.egui_ctx, options);
            *slot.borrow_mut() = Some(remote);
            app
        });
    let remote = remote.borrow_mut().take().unwrap();
    Test { harness, remote }
}

/// Connected, with the fixtures in the queue and nothing left in the command channel.
fn ready() -> Test {
    let mut test = start(Options {
        config: support::config(),
        ..Options::default()
    });
    support::populate(&test.remote);
    test.run();
    test.commands();
    test
}

impl Test {
    fn run(&mut self) {
        self.harness.run_steps(3);
    }

    fn app(&self) -> &App {
        self.harness.state()
    }

    fn status(&self, index: usize) -> Status {
        self.app().queue.items[index].status.clone()
    }

    fn commands(&mut self) -> Vec<Command> {
        support::commands(&mut self.remote)
    }

    fn report(&mut self, event: Event) {
        self.remote.events.send(event).unwrap();
        self.run();
    }

    fn press(&mut self, key: Key) {
        self.harness.key_press(key);
        self.run();
    }

    fn click(&mut self, label: &str) {
        self.harness.get_by_label(label).click();
        self.run();
    }

    /// The title field of the upload form.
    fn type_title(&mut self, text: &str) {
        let field = || Role::TextInput;
        self.harness.get_by_role(field()).focus();
        self.run();
        self.harness.get_by_role(field()).type_text(text);
        self.run();
    }
}

fn sign_in_label() -> String {
    format!("{}  Sign in", icon::SIGN_IN)
}

fn upload_label() -> String {
    format!("{}  Upload", icon::UPLOAD_SIMPLE)
}

#[test]
fn starting_up_resumes_the_connection_and_scans() {
    let mut test = start(Options {
        config: support::config(),
        ..Options::default()
    });
    test.run();
    let commands = test.commands();
    assert!(matches!(commands[0], Command::Restore(_)), "{commands:?}");
    assert!(matches!(commands[1], Command::Scan { generation: 1, .. }));
}

#[test]
fn a_first_start_shows_onboarding() {
    let mut test = start(Options::default());
    test.run();
    assert!(matches!(test.app().screen, Screen::Onboarding(_)));
    assert!(
        !test
            .commands()
            .iter()
            .any(|c| matches!(c, Command::Restore(_)))
    );
}

#[test]
fn upload_sends_the_choices_moves_on_and_reports_the_result() {
    let mut test = ready();
    test.type_title("Sunday spin");
    test.click(&upload_label());
    assert_eq!(test.status(0), Status::Uploading);
    assert_eq!(test.app().queue.selected, 1);
    let commands = test.commands();
    let [Command::Upload(request)] = commands.as_slice() else {
        panic!("{commands:?}")
    };
    assert_eq!(request.choices.sport_id, 5);
    assert_eq!(request.choices.title, "Sunday spin");
    assert_eq!(request.choices.equipment_ids, Some(vec!["s1".to_owned()]));

    let key = request.key;
    test.report(Event::UploadProgress { key, percent: 40 });
    test.report(Event::UploadFinished {
        key,
        result: Ok(Uploaded::default()),
    });
    assert_eq!(test.status(0), Status::Uploaded);
}

#[test]
fn an_incomplete_upload_stays_visible_until_accepted() {
    let mut test = ready();
    test.press(Key::Enter);
    test.commands();
    let key = test.app().queue.items[0].key;
    test.report(Event::UploadFinished {
        key,
        result: Ok(Uploaded {
            shortfall: Some("1 workout(s) imported, not imported: x".into()),
            ..Uploaded::default()
        }),
    });
    assert!(matches!(test.status(0), Status::Incomplete(_)));
    test.press(Key::ArrowUp);
    // The reason is shown with the file.
    test.harness
        .get_by_label("1 workout(s) imported, not imported: x");
    test.click(&format!("{}  Done", icon::CHECK));
    assert_eq!(test.status(0), Status::Uploaded);
    assert!(matches!(
        test.commands()[..],
        [Command::Remember {
            disposition: Disposition::Uploaded,
            ..
        }]
    ));
}

#[test]
fn a_failed_upload_can_be_retried() {
    let mut test = ready();
    test.press(Key::Enter);
    let key = test.app().queue.items[0].key;
    test.report(Event::UploadFinished {
        key,
        result: Err(Failure {
            message: "invalid file".into(),
            expired: false,
        }),
    });
    assert_eq!(test.status(0), Status::Failed("invalid file".into()));
    assert!(test.app().password_prompt.is_none());
}

fn expired(key: u64) -> Event {
    Event::UploadFinished {
        key,
        result: Err(Failure {
            message: "signed out".into(),
            expired: true,
        }),
    }
}

/// Two uploads under way when the session ends.
fn interrupted() -> (Test, [u64; 2]) {
    let mut test = ready();
    test.press(Key::Enter);
    test.press(Key::Enter);
    test.commands();
    let keys = [0, 1].map(|i| test.app().queue.items[i].key);
    test.report(expired(keys[0]));
    (test, keys)
}

fn type_password(test: &mut Test, password: &str) {
    let form = test.harness.state_mut().password_prompt.as_mut();
    form.expect("no password dialog").password = password.into();
    test.run();
}

#[test]
fn an_ended_session_asks_for_the_password_and_resumes_the_uploads() {
    let (mut test, keys) = interrupted();
    type_password(&mut test, "typed");
    // The second upload failing the same way leaves what the user is typing alone.
    test.report(expired(keys[1]));
    let form = test.app().password_prompt.as_ref().unwrap();
    assert_eq!(form.password, "typed");
    assert_eq!(test.status(0), Status::Pending);
    test.harness
        .get_by_label("2 upload(s) continue once you are signed in.");

    test.click(&sign_in_label());
    let commands = test.commands();
    let [Command::Connect(request)] = commands.as_slice() else {
        panic!("{commands:?}")
    };
    assert_eq!(request.email, "alex@example.test");
    assert_eq!(request.password, "typed");
    assert!(request.remember);

    test.report(Event::Online(Box::new(support::account())));
    assert!(test.app().password_prompt.is_none());
    assert_eq!(test.status(0), Status::Uploading);
    let sent: Vec<u64> = test
        .commands()
        .iter()
        .filter_map(|c| match c {
            Command::Upload(request) => Some(request.key),
            _ => None,
        })
        .collect();
    assert_eq!(sent, keys);
}

#[test]
fn uploads_are_not_resumed_for_another_account() {
    let (mut test, _) = interrupted();
    type_password(&mut test, "typed");
    test.click(&sign_in_label());
    test.commands();
    let mut other = support::account();
    other.email = "someone@example.test".into();
    test.report(Event::Online(Box::new(other)));
    assert_eq!(test.status(0), Status::Pending);
    assert!(
        !test
            .commands()
            .iter()
            .any(|c| matches!(c, Command::Upload(_)))
    );
}

#[test]
fn the_password_dialog_can_be_put_off() {
    let (mut test, _) = interrupted();
    test.click("Not now");
    assert!(test.app().password_prompt.is_none());
    assert!(matches!(test.app().connection, Connection::Offline(_)));
    assert_eq!(test.status(0), Status::Pending);
}

#[test]
fn a_wrong_password_is_reported_in_the_dialog() {
    let (mut test, _) = interrupted();
    test.report(Event::ConnectFailed {
        message: "email or password is wrong".into(),
        keyring: false,
    });
    test.harness.get_by_label("email or password is wrong");
    assert!(matches!(test.app().screen, Screen::Main));
}

#[test]
fn the_saved_password_can_be_forgotten() {
    let mut test = ready();
    test.click("Settings (Ctrl+,)");
    test.click(&format!("{}  Forget saved password", icon::KEY));
    assert!(matches!(test.commands()[..], [Command::ForgetPassword(_)]));
    test.report(Event::PasswordForgotten);
    assert!(!test.app().config.remember_password);
    // Saving the settings must not bring the old choice back.
    test.click("Save");
    assert!(!test.app().config.remember_password);
}

#[test]
fn nothing_can_be_uploaded_while_offline() {
    let mut test = ready();
    test.report(Event::Offline {
        message: "no network".into(),
    });
    test.press(Key::Enter);
    assert_eq!(test.status(0), Status::Pending);
    test.click(&format!("{}  Retry", icon::ARROWS_CLOCKWISE));
    assert!(matches!(test.app().connection, Connection::Restoring));
    assert!(matches!(test.commands()[..], [Command::Restore(_)]));
}

#[test]
fn skipping_is_remembered_and_can_be_undone() {
    let mut test = ready();
    test.press(Key::S);
    assert_eq!(test.status(0), Status::Skipped);
    assert!(matches!(
        test.commands()[..],
        [Command::Remember {
            disposition: Disposition::Skipped,
            ..
        }]
    ));
    test.press(Key::ArrowUp);
    test.click(&format!("{}  Restore", icon::ARROW_COUNTER_CLOCKWISE));
    assert_eq!(test.status(0), Status::Pending);
    assert!(matches!(test.commands()[..], [Command::Forget { .. }]));
}

#[test]
fn earlier_files_are_hidden_until_asked_for() {
    let mut test = ready();
    assert_eq!(test.app().queue.hidden_count(), 2);
    assert!(test.harness.query_by_label_contains("run.tcx").is_none());
    test.click(&format!("{}  Show 2 earlier file(s)", icon::EYE));
    test.harness.get_by_label_contains("run.tcx");
}

#[test]
fn clicking_a_file_selects_it_and_unreadable_ones_cannot_be_uploaded() {
    let mut test = ready();
    test.harness.get_by_label_contains("broken.gpx").click();
    test.run();
    assert_eq!(test.app().queue.selected, 6);
    test.press(Key::Enter);
    assert_eq!(test.status(6), Status::Pending);
}

#[test]
fn typing_a_title_does_not_trigger_shortcuts_and_enter_submits() {
    let mut test = ready();
    test.harness.get_by_role(Role::TextInput).focus();
    test.run();
    test.press(Key::S);
    assert_eq!(test.status(0), Status::Pending);
    test.type_title("Sunday spin");
    test.press(Key::Enter);
    assert_eq!(test.status(0), Status::Uploading);
}

#[test]
fn settings_are_only_applied_on_save() {
    let mut test = ready();
    test.click("Settings (Ctrl+,)");
    test.click("Include sub-folders");
    test.click("Cancel");
    assert!(matches!(test.app().screen, Screen::Main));
    assert!(!test.app().config.recursive);
    assert!(test.commands().is_empty());

    test.click("Settings (Ctrl+,)");
    test.click("Include sub-folders");
    test.click("Save");
    assert!(test.app().config.recursive);
    let commands = test.commands();
    assert!(matches!(
        commands[..],
        [Command::SaveConfig(_), Command::Scan { generation: 2, .. }]
    ));
}

#[test]
fn moving_files_needs_a_folder() {
    let mut test = ready();
    test.click("Settings (Ctrl+,)");
    test.click("Move the file to another folder");
    test.click("Save");
    assert!(matches!(test.app().screen, Screen::Settings(_)));
    assert!(test.commands().is_empty());
}

#[test]
fn a_broken_configuration_is_never_overwritten() {
    let mut test = start(Options {
        config: support::config(),
        config_problem: Some("config.toml is not valid".into()),
        ..Options::default()
    });
    support::populate(&test.remote);
    test.run();
    test.commands();
    test.click("Settings (Ctrl+,)");
    test.click("Include sub-folders");
    test.click("Save");
    assert!(
        !test
            .commands()
            .iter()
            .any(|c| matches!(c, Command::SaveConfig(_)))
    );
}

#[test]
fn disconnecting_leads_to_onboarding_and_back() {
    let mut test = ready();
    test.click("Settings (Ctrl+,)");
    test.click(&format!("{}  Disconnect", icon::SIGN_OUT));
    let commands = test.commands();
    let [Command::Disconnect(old), Command::SaveConfig(new)] = commands.as_slice() else {
        panic!("{commands:?}")
    };
    assert!(old.email.is_some() && new.email.is_none());
    test.report(Event::Disconnected { warning: None });
    test.harness.get_by_label_contains("Connect to FitTrackee");

    // The password is gone, so it has to be entered again.
    let Screen::Onboarding(form) = &mut test.harness.state_mut().screen else {
        panic!("expected onboarding")
    };
    assert!(!form.is_complete() && form.remember);
    form.password = "secret".into();
    test.run();
    test.click("Remember password");
    test.click(&sign_in_label());
    let commands = test.commands();
    let [Command::Connect(request)] = commands.as_slice() else {
        panic!("{commands:?}")
    };
    assert!(!request.remember);
    test.click("Cancel");
    assert!(matches!(test.commands()[..], [Command::CancelConnect]));
}

#[test]
fn a_missing_keyring_offers_the_private_file() {
    let mut test = start(Options::default());
    test.run();
    test.report(Event::ConnectFailed {
        message: "no system keyring".into(),
        keyring: true,
    });
    test.click("Keep the password in an unencrypted private file instead");
    let Screen::Onboarding(form) = &test.app().screen else {
        panic!("expected onboarding")
    };
    assert!(form.allow_password_file);
}

#[test]
fn results_of_an_outdated_scan_are_ignored() {
    let mut test = ready();
    test.press(Key::ArrowDown);
    test.report(Event::Scanned {
        generation: 99,
        result: Ok(Vec::new()),
    });
    assert_eq!(test.app().queue.items.len(), 8);
}

#[test]
fn the_list_follows_the_selection_through_a_long_queue() {
    let mut test = ready();
    let template = support::fixture("run.gpx");
    let files = (0..500)
        .map(|i| {
            let mut entry = template.clone();
            entry.path = entry.path.with_file_name(format!("file{i:03}.gpx"));
            entry.hash = format!("hash{i}");
            ScannedFile {
                entry,
                earlier: None,
            }
        })
        .collect();
    test.report(Event::Scanned {
        generation: 1,
        result: Ok(files),
    });
    // Only rows in view are built.
    assert!(test.harness.query_by_label_contains("file400").is_none());
    for _ in 0..40 {
        test.harness.key_press(Key::ArrowDown);
        test.harness.run_steps(1);
    }
    test.run();
    assert_eq!(test.app().queue.selected, 40);
    test.harness.get_by_label("file040.gpx, Waiting");
    assert!(
        test.harness
            .query_by_label("file000.gpx, Waiting")
            .is_none()
    );
    for _ in 0..40 {
        test.harness.key_press(Key::ArrowUp);
        test.harness.run_steps(1);
    }
    test.run();
    test.harness.get_by_label("file000.gpx, Waiting");
}

/// The stack hangs from the bottom of the window. No frame may place it according to the number
/// of notifications of the frame before, as nothing else redraws it until the next one expires.
#[test]
fn notifications_stay_at_the_bottom_when_their_number_changes() {
    let mut test = ready();
    let height = |test: &Test, text: &str| test.harness.get_by_label(text).rect().center().y;
    let push = |test: &mut Test, text: &str| {
        test.harness
            .state_mut()
            .toasts
            .push(ftu_gui::widgets::toast::Kind::Info, text);
    };

    push(&mut test, "first");
    test.run();
    let bottom = height(&test, "first");

    test.harness.run_steps(4);
    push(&mut test, "second");
    test.harness.step();
    assert_eq!(height(&test, "second"), bottom, "when one is added");
    assert!(height(&test, "first") < bottom);

    while test.app().toasts.messages().count() == 2 {
        test.harness.step();
    }
    assert_eq!(height(&test, "second"), bottom, "when one expires");
}

#[test]
fn successful_uploads_can_be_silenced_but_failures_cannot() {
    let mut test = ready();
    test.click("Settings (Ctrl+,)");
    test.click("Show a notification for successful uploads");
    test.click("Save");
    assert!(!test.app().config.notify_uploads);

    let finish = |test: &mut Test, result| {
        test.press(Key::Enter);
        let uploading = |i: &&ftu_gui::model::Item| i.status == Status::Uploading;
        let key = test.app().queue.items.iter().find(uploading).unwrap().key;
        test.report(Event::UploadFinished { key, result });
    };
    finish(&mut test, Ok(Uploaded::default()));
    finish(
        &mut test,
        Ok(Uploaded {
            sent_before: true,
            ..Uploaded::default()
        }),
    );
    assert_eq!(test.app().toasts.messages().count(), 0);

    finish(
        &mut test,
        Err(Failure {
            message: "invalid file".into(),
            expired: false,
        }),
    );
    finish(
        &mut test,
        Ok(Uploaded {
            shortfall: Some("not seen".into()),
            ..Uploaded::default()
        }),
    );
    assert_eq!(test.app().toasts.messages().count(), 2);
}
