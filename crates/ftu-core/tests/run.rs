//! The history around uploads, against a mock server: nothing may be sent twice by accident.

#![allow(clippy::unwrap_used)]

use std::{path::PathBuf, sync::Arc};

use ftu_core::{
    api::{
        ApiClient, Cookies, StaticSession, http_client,
        models::{Profile, ServerConfig},
    },
    config::Config,
    instance::InstanceUrl,
    queue::{Disposition, Entry, History},
    upload::{self, Choices, Job, Outcome, Plan, RunError},
};
use serde_json::json;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{method, path},
};

struct Setup {
    server: MockServer,
    directory: tempfile::TempDir,
    entry: Entry,
}

async fn setup() -> Setup {
    let directory = tempfile::tempdir().unwrap();
    let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/run.gpx");
    let file = directory.path().join("run.gpx");
    std::fs::copy(fixture, &file).unwrap();
    Setup {
        server: MockServer::start().await,
        entry: Entry::load(file).unwrap(),
        directory,
    }
}

impl Setup {
    async fn mount(&self, verb: &str, route: &str, response: ResponseTemplate, calls: u64) {
        Mock::given(method(verb))
            .and(path(route))
            .respond_with(response)
            .expect(calls)
            .mount(&self.server)
            .await;
    }

    fn state(&self) -> PathBuf {
        self.directory.path().join("state.json")
    }

    async fn run(&self, again: bool) -> Result<Outcome, RunError> {
        let client = ApiClient::new(
            http_client().unwrap(),
            InstanceUrl::parse(&self.server.uri()).unwrap(),
            Arc::new(StaticSession(Cookies::new("a", "c"))),
        );
        let profile = Profile {
            username: "u".into(),
            timezone: None,
            imperial_units: false,
        };
        let limits = ServerConfig {
            version: "1.4.0".into(),
            max_single_file_size: 1 << 20,
            max_zip_file_size: 1 << 20,
            file_limit_import: 10,
        };
        let choices = Choices {
            sport_id: 5,
            ..Choices::default()
        };
        let config = Config::default();
        let history = self.state();
        let job = Job {
            entry: &self.entry,
            plan: Plan::new(&self.entry, &choices, &profile, &limits).unwrap(),
            sport_id: 5,
            sport_label: "Running",
            title: "",
            config: &config,
            history: &history,
            again,
        };
        upload::run(job, &client, |_| {}).await
    }

    fn recorded(&self) -> Option<Disposition> {
        History::load(&self.state())
            .unwrap()
            .get(&self.entry.hash)
            .map(|r| r.disposition)
    }
}

fn created() -> ResponseTemplate {
    ResponseTemplate::new(201).set_body_json(json!({"status": "created", "data": {"workouts": [
        {"id": "a", "sport_id": 5}
    ]}}))
}

fn queued() -> ResponseTemplate {
    ResponseTemplate::new(200)
        .set_body_json(json!({"status": "in_progress", "data": {"task_id": "T"}}))
}

#[tokio::test]
async fn the_same_content_is_only_sent_again_on_request() {
    let setup = setup().await;
    setup.mount("POST", "/api/workouts", created(), 2).await;
    assert!(matches!(setup.run(false).await, Ok(Outcome::Sent(_))));
    assert!(matches!(setup.run(false).await, Ok(Outcome::SentBefore(_))));
    assert!(matches!(setup.run(true).await, Ok(Outcome::Sent(_))));
}

#[tokio::test]
async fn partial_and_unconfirmed_uploads_are_remembered_as_incomplete() {
    let partial = ResponseTemplate::new(400).set_body_json(json!({
        "status": "fail", "new_workouts": 1, "errored_workouts": {"x.gpx": "invalid file"}
    }));
    for response in [partial, ResponseTemplate::new(504)] {
        let setup = setup().await;
        setup.mount("POST", "/api/workouts", response, 1).await;
        let Ok(Outcome::Sent(sent)) = setup.run(false).await else {
            panic!("expected a report")
        };
        assert!(sent.report.shortfall().is_some());
        assert_eq!(setup.recorded(), Some(Disposition::Incomplete));
        assert!(matches!(setup.run(false).await, Ok(Outcome::SentBefore(_))));
    }
}

#[tokio::test]
async fn an_accepted_archive_is_remembered_even_if_the_result_is_lost() {
    let setup = setup().await;
    setup.mount("POST", "/api/workouts", queued(), 1).await;
    setup
        .mount(
            "GET",
            "/api/workouts/upload-tasks/T",
            ResponseTemplate::new(401),
            1,
        )
        .await;
    let Ok(Outcome::Sent(sent)) = setup.run(false).await else {
        panic!("expected a report")
    };
    assert!(sent.report.expired);
    assert_eq!(setup.recorded(), Some(Disposition::Incomplete));
}

#[tokio::test]
async fn definite_failures_can_be_retried() {
    let rejected = ResponseTemplate::new(400).set_body_json(json!({"message": "invalid file"}));
    let setup = setup().await;
    setup.mount("POST", "/api/workouts", rejected, 2).await;
    assert!(setup.run(false).await.is_err());
    assert!(setup.run(false).await.is_err());
    assert_eq!(setup.recorded(), None);
}

#[tokio::test]
async fn an_archive_the_server_could_not_import_is_forgotten() {
    let setup = setup().await;
    setup.mount("POST", "/api/workouts", queued(), 1).await;
    let task = ResponseTemplate::new(200).set_body_json(json!({"status": "success", "task": {
        "id": "T", "status": "errored", "files_count": 0,
        "errored_files": {"archive": "broken", "files": {}}
    }}));
    setup
        .mount("GET", "/api/workouts/upload-tasks/T", task, 1)
        .await;
    assert!(setup.run(false).await.is_err());
    assert_eq!(setup.recorded(), None);
}

#[tokio::test]
async fn nothing_is_sent_while_the_history_is_unreadable() {
    let setup = setup().await;
    setup.mount("POST", "/api/workouts", created(), 0).await;
    std::fs::write(setup.state(), "{").unwrap();
    assert!(matches!(setup.run(false).await, Err(RunError::History(_))));
}
