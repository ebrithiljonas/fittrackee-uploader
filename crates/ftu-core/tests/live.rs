//! Tests against the real FitTrackee instance in `testing/fittrackee`.
//!
//! ```sh
//! cargo xtask testenv up
//! cargo test -p ftu-core --test live -- --ignored --test-threads=1
//! ```

#![allow(clippy::unwrap_used)]

use std::{io::Write as _, path::PathBuf, sync::Arc, time::Duration};

use ftu_core::{
    api::{ApiClient, ApiError, http_client},
    auth::{App, Authorization, MemoryStore, SecretStore, Session},
    instance::InstanceUrl,
    queue::Entry,
    upload::{self, Choices, Plan},
};
use xtask::testenv;

struct Connection {
    session: Arc<Session>,
    store: Arc<MemoryStore>,
}

/// Runs the whole authorization code flow, with the test environment answering the consent
/// screen in place of a browser.
async fn connect() -> Connection {
    let credentials = testenv::credentials().expect("run `cargo xtask testenv up` first");
    let app = App {
        instance: InstanceUrl::parse(&credentials.base_url).unwrap(),
        client_id: credentials.client_id,
        client_secret: credentials.client_secret,
    };
    let store = Arc::new(MemoryStore::default());
    let authorization = Authorization::start(http_client().unwrap(), app, testenv::REDIRECT_PORT)
        .await
        .unwrap();
    let url = authorization.url().to_owned();
    let browser = tokio::task::spawn_blocking(move || {
        let redirect = testenv::Session::login().unwrap().approve(&url).unwrap();
        reqwest::blocking::get(redirect).unwrap();
    });
    let session = authorization
        .complete(store.clone(), Duration::from_secs(30))
        .await
        .unwrap();
    browser.await.unwrap();
    Connection { session, store }
}

#[tokio::test]
#[ignore = "needs the local test instance"]
async fn connects_reads_and_disconnects() {
    let connection = connect().await;
    let client = connection.session.client();

    assert!(client.server_config().await.unwrap().is_supported());
    let profile = client.profile().await.unwrap();
    assert_eq!(profile.username, testenv::USERNAME);
    assert_eq!(profile.timezone.as_deref(), Some(testenv::TIMEZONE));
    let sports = client.sports().await.unwrap();
    assert!(
        sports
            .iter()
            .any(|s| s.label == "Running" && s.is_selectable())
    );
    assert!(
        client
            .equipment()
            .await
            .unwrap()
            .iter()
            .any(|e| e.is_misc())
    );

    connection.session.disconnect().await.unwrap();
    assert!(matches!(
        client.profile().await,
        Err(ApiError::Unauthorized)
    ));
}

#[tokio::test]
#[ignore = "needs the local test instance"]
async fn renews_an_expired_token_repeatedly() {
    let connection = connect().await;
    let app = connection.session.app().clone();
    let account = app.account();

    // FitTrackee rotates the refresh token, so a second renewal proves the new one was kept.
    let mut previous = connection.store.load(&account).unwrap().unwrap();
    for _ in 0..2 {
        let mut expired = previous.clone();
        expired.tokens.expires_at = 0;
        connection.store.save(&account, &expired).unwrap();
        let session = Session::restore(
            http_client().unwrap(),
            app.instance.clone(),
            app.client_id.clone(),
            connection.store.clone(),
        )
        .await
        .unwrap()
        .unwrap();
        session.client().profile().await.unwrap();
        let current = connection.store.load(&account).unwrap().unwrap();
        assert_ne!(current.tokens.access_token, previous.tokens.access_token);
        assert_ne!(current.tokens.refresh_token, previous.tokens.refresh_token);
        previous = current;
    }
}

fn fixture(name: &str) -> Entry {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    Entry::load(path).unwrap()
}

async fn upload_entry(client: &ApiClient, entry: &Entry, choices: Choices) -> upload::Report {
    let profile = client.profile().await.unwrap();
    let server = client.server_config().await.unwrap();
    let plan = Plan::new(entry, &choices, &profile, &server).unwrap();
    upload::execute(plan, client, |_| {})
        .await
        .unwrap_or_else(|e| panic!("{}: {e}", entry.file_name()))
}

async fn choices_for(client: &ApiClient, entry: &Entry) -> Choices {
    let sports = client.sports().await.unwrap();
    let hint = entry.summary().and_then(|s| s.sport);
    let sport = upload::suggest_sport(&sports, hint)
        .unwrap_or_else(|| panic!("no sport suggested for {}", entry.file_name()));
    Choices {
        sport_id: sport.id,
        ..Choices::default()
    }
}

fn reset() {
    testenv::Session::login()
        .unwrap()
        .delete_all_workouts()
        .unwrap();
}

/// All workouts, newest first, with the details the web interface shows (lists omit notes).
fn workouts() -> Vec<serde_json::Value> {
    let session = testenv::Session::login().unwrap();
    let page = session.get("workouts?per_page=100").unwrap();
    page["data"]["workouts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| {
            let id = w["id"].as_str().unwrap();
            let mut detail = session.get(&format!("workouts/{id}")).unwrap();
            detail["data"]["workouts"][0].take()
        })
        .collect()
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> T {
    tokio::task::spawn_blocking(work).await.unwrap()
}

#[tokio::test]
#[ignore = "needs the local test instance"]
async fn the_server_accepts_every_supported_file() {
    blocking(reset).await;
    let client = connect().await.session.client();
    for name in [
        "run.fit",
        "run.gpx",
        "run.tcx",
        "triathlon.fit",
        "sparse.fit",
    ] {
        let entry = fixture(name);
        let choices = choices_for(&client, &entry).await;
        let report = upload_entry(&client, &entry, choices).await;
        assert!(report.is_complete(), "{name}: {report:?}");
    }
    assert_eq!(blocking(workouts).await.len(), 5);
}

#[tokio::test]
#[ignore = "needs the local test instance"]
async fn keeps_text_equipment_and_the_time_of_manual_workouts() {
    blocking(reset).await;
    let client = connect().await.session.client();

    let entry = fixture("indoor_ride.fit");
    let title = r#"Sam's "indoor" ride \ ✓"#;
    let choices = Choices {
        title: title.into(),
        notes: "line one\nline two".into(),
        add_stats: true,
        ..choices_for(&client, &entry).await
    };
    upload_entry(&client, &entry, choices).await;

    let created = blocking(workouts).await.remove(0);
    assert_eq!(created["title"], title);
    assert!(
        created["notes"]
            .as_str()
            .unwrap()
            .contains("Calories: 540 kcal")
    );
    assert_eq!(created["calories"], 540);
    assert_eq!(created["duration"], "1:00:00");
    // The profile is set to New York; the instant must survive the conversion.
    assert_eq!(created["workout_date"], "Tue, 10 Nov 2026 18:00:00 GMT");

    // An explicit empty list overrides the default equipment of the sport, omitting it does not.
    for (equipment_ids, expected) in [(Some(Vec::new()), 0), (None, 1)] {
        blocking(reset).await;
        let entry = fixture("run.gpx");
        let choices = Choices {
            equipment_ids,
            ..choices_for(&client, &entry).await
        };
        upload_entry(&client, &entry, choices).await;
        let created = blocking(workouts).await.remove(0);
        assert_eq!(created["equipments"].as_array().unwrap().len(), expected);
    }
}

#[tokio::test]
#[ignore = "needs the local test instance"]
async fn follows_a_background_archive_import() {
    blocking(reset).await;
    let client = connect().await.session.client();
    let run = std::fs::read_to_string(&fixture("run.gpx").path).unwrap();

    // More files than the server handles synchronously, one of them broken.
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("Season.ZIP");
    let mut archive = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    for day in 1..=12 {
        archive
            .start_file(format!("run{day}.gpx"), options)
            .unwrap();
        let moved = run.replace("2026-11-12", &format!("2026-09-{day:02}"));
        archive.write_all(moved.as_bytes()).unwrap();
    }
    archive.start_file("broken.gpx", options).unwrap();
    archive.write_all(b"<gpx").unwrap();
    archive.finish().unwrap();

    let entry = Entry::load(path).unwrap();
    let choices = Choices {
        sport_id: 5,
        ..Choices::default()
    };
    let report = upload_entry(&client, &entry, choices).await;
    assert_eq!(report.created, 12, "{report:?}");
    assert!(report.errors.contains_key("broken.gpx"), "{report:?}");
    assert_eq!(blocking(workouts).await.len(), 12);
}
