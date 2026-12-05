//! The whole application, with its real worker, against the instance in `testing/fittrackee`.
//! Uses the system keyring if there is one.
//!
//! ```sh
//! cargo xtask testenv up
//! cargo test -p ftu-gui --test live -- --ignored
//! ```

#![allow(clippy::unwrap_used)]

use std::{
    path::Path,
    time::{Duration, Instant},
};

use eframe::egui::{self, Key};
use egui_kittest::{Harness, kittest::Queryable};
use egui_phosphor::regular as icon;
use ftu_core::config::{AppDirs, Config};
use ftu_gui::{
    app::{App, Connection, Options, Scan, Screen},
    model::Status,
    worker::Handle,
};
use xtask::testenv;

fn start(dirs: AppDirs) -> Harness<'static, App> {
    let options = Options {
        config: Config::load(&dirs.config_file()).unwrap(),
        ..Options::default()
    };
    Harness::builder()
        .with_size(egui::vec2(1280.0, 800.0))
        .build_eframe(move |cc| {
            let worker = Handle::spawn(dirs, cc.egui_ctx.clone()).unwrap();
            App::new(&cc.egui_ctx, options, worker)
        })
}

fn wait(harness: &mut Harness<'_, App>, what: &str, done: impl Fn(&App) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        harness.run_steps(2);
        if done(harness.state()) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {what}: {:?}, {:?}",
            harness.state().connection,
            harness.state().toasts
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn index_of(app: &App, name: &str) -> usize {
    app.queue
        .items
        .iter()
        .position(|i| i.entry.file_name() == name)
        .unwrap_or_else(|| panic!("{name} is not in the queue"))
}

fn upload(harness: &mut Harness<'_, App>, name: &str) {
    let index = index_of(harness.state(), name);
    // The file is renamed when it is moved, so follow the item by its key.
    let key = harness.state().queue.items[index].key;
    harness.state_mut().queue.select(index);
    harness.run_steps(2);
    harness.key_press(Key::Enter);
    wait(harness, name, |app| {
        let item = app.queue.items.iter().find(|i| i.key == key).unwrap();
        assert!(
            !matches!(item.status, Status::Failed(_)),
            "{name}: {:?}",
            item.status
        );
        item.status == Status::Uploaded
    });
}

fn workout_titles() -> Vec<String> {
    let page = testenv::Session::login()
        .unwrap()
        .get("workouts?per_page=100")
        .unwrap();
    page["data"]["workouts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| w["title"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
#[ignore = "needs the local test instance"]
fn from_first_start_to_disconnect() {
    let credentials = testenv::credentials().expect("run `cargo xtask testenv up` first");
    testenv::Session::login()
        .unwrap()
        .delete_all_workouts()
        .unwrap();

    let root = tempfile::tempdir().unwrap();
    let dirs = AppDirs::under(&root.path().join("config"));
    let source = root.path().join("watch");
    let done = root.path().join("done");
    std::fs::create_dir_all(&source).unwrap();
    std::fs::create_dir_all(&done).unwrap();
    for name in ["run.fit", "run.gpx", "indoor_ride.fit", "broken.gpx"] {
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../ftu-core/tests/fixtures")
            .join(name);
        std::fs::copy(fixture, source.join(name)).unwrap();
    }
    Config {
        source_dir: Some(source.clone()),
        uploaded_dir: Some(done.clone()),
        move_after_upload: true,
        rename_after_upload: true,
        allow_token_file: true,
        redirect_port: testenv::REDIRECT_PORT,
        ..Config::default()
    }
    .save(&dirs.config_file())
    .unwrap();

    // First start: connect.
    let mut harness = start(dirs.clone());
    harness.run_steps(3);
    let Screen::Onboarding(form) = &mut harness.state_mut().screen else {
        panic!("expected onboarding")
    };
    form.instance = credentials.base_url.clone();
    form.client_id = credentials.client_id.clone();
    form.client_secret = credentials.client_secret.clone();
    harness.run_steps(2);
    harness
        .get_by_label(&format!(
            "{}  Connect in the browser",
            icon::PLUGS_CONNECTED
        ))
        .click();
    wait(&mut harness, "the authorization address", |app| {
        matches!(app.connection, Connection::Connecting { url: Some(_) })
    });
    let Connection::Connecting { url: Some(url) } = &harness.state().connection else {
        unreachable!()
    };
    let redirect = testenv::Session::login().unwrap().approve(url).unwrap();
    reqwest::blocking::get(redirect).unwrap();
    wait(&mut harness, "the account and the files", |app| {
        app.account().is_some() && app.scan == Scan::Idle && app.queue.items.len() == 4
    });
    assert_eq!(
        harness.state().account().unwrap().username,
        testenv::USERNAME
    );

    // Upload a file with a title, and a recording without GPS.
    let index = index_of(harness.state(), "run.fit");
    harness.state_mut().queue.items[index].draft.title = "From the window".into();
    upload(&mut harness, "run.fit");
    upload(&mut harness, "indoor_ride.fit");
    let titles = workout_titles();
    assert_eq!(titles.len(), 2, "{titles:?}");
    assert!(titles.contains(&"From the window".to_owned()), "{titles:?}");
    assert!(done.join("run_running_From the window.fit").is_file());
    assert!(!source.join("run.fit").exists());

    // Skip another one and look again.
    let index = index_of(harness.state(), "run.gpx");
    harness.state_mut().queue.select(index);
    harness.run_steps(2);
    harness.key_press(Key::S);
    harness.run_steps(3);
    harness.key_press_modifiers(egui::Modifiers::COMMAND, Key::R);
    wait(&mut harness, "the rescan", |app| {
        app.scan == Scan::Idle && app.queue.items.len() == 2
    });
    drop(harness);

    // Second start: still connected, decisions remembered.
    let config = Config::load(&dirs.config_file()).unwrap();
    assert_eq!(config.client_id.as_ref(), Some(&credentials.client_id));
    let mut harness = start(dirs.clone());
    wait(&mut harness, "the restored connection", |app| {
        app.account().is_some() && app.scan == Scan::Idle && !app.queue.items.is_empty()
    });
    assert!(matches!(harness.state().screen, Screen::Main));
    let app = harness.state();
    assert_eq!(
        app.queue.items[index_of(app, "run.gpx")].status,
        Status::Skipped
    );
    assert_eq!(app.queue.hidden_count(), 1);
    assert_eq!(app.memory.recent_titles, ["From the window"]);

    // Disconnect.
    harness.get_by_label("Settings (Ctrl+,)").click();
    harness.run_steps(2);
    harness
        .get_by_label(&format!("{}  Disconnect", icon::SIGN_OUT))
        .click();
    wait(&mut harness, "the disconnect", |app| {
        matches!(app.connection, Connection::SignedOut)
            && app.toasts.messages().any(|(_, m)| m == "Disconnected")
    });
    drop(harness);
    let mut harness = start(dirs);
    wait(&mut harness, "onboarding", |app| {
        matches!(app.screen, Screen::Onboarding(_))
    });
}
