//! API client against a mock server. Response bodies mirror what FitTrackee 1.4.0b2 sends.

#![allow(clippy::unwrap_used)]
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

use ftu_core::{
    api::{
        ApiClient, ApiError, Cookies, SessionFuture, SessionSource, StaticSession, http_client,
        models::{ManualWorkout, NewWorkout, TaskStatus, UploadOutcome},
    },
    instance::InstanceUrl,
};
use serde_json::json;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{body_json, body_string_contains, header, method, path},
};

fn client_with(server: &MockServer, session: Arc<dyn SessionSource>) -> ApiClient {
    let instance = InstanceUrl::parse(&server.uri()).unwrap();
    ApiClient::new(http_client().unwrap(), instance, session)
}

fn cookies(name: &str) -> Cookies {
    Cookies::new(name, "csrf")
}

fn cookie_header(name: &str) -> String {
    format!("access_token_cookie={name}; csrf_access_token=csrf")
}

fn client(server: &MockServer) -> ApiClient {
    client_with(server, Arc::new(StaticSession(cookies("good"))))
}

fn workout() -> serde_json::Value {
    json!({"id": "abc", "title": "Run", "sport_id": 5, "distance": 4.9, "segments": []})
}

async fn mount(server: &MockServer, verb: &str, route: &str, response: ResponseTemplate) {
    Mock::given(method(verb))
        .and(path(route))
        .respond_with(response)
        .mount(server)
        .await;
}

#[tokio::test]
async fn reads_profile_sports_equipment_and_config() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/api/auth/profile"))
        .and(header("cookie", cookie_header("good").as_str()))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "data": {"username": "sam", "timezone": "Europe/Paris", "extra": 1},
            "status": "success"
        })))
        .mount(&server)
        .await;
    mount(
        &server,
        "GET",
        "/api/sports",
        ResponseTemplate::new(200).set_body_json(json!({"data": {"sports": [{
            "id": 5, "label": "Running", "is_active": true, "is_active_for_user": true,
            "color": null, "default_equipments": []
        }]}})),
    )
    .await;
    mount(
        &server,
        "GET",
        "/api/equipments",
        ResponseTemplate::new(200).set_body_json(json!({"data": {"equipments": [{
            "id": "e1", "label": "Strap", "is_active": true,
            "equipment_type": {"id": 10, "label": "Misc", "is_active": true},
            "default_for_sport_ids": [5]
        }]}})),
    )
    .await;
    mount(
        &server,
        "GET",
        "/api/config",
        ResponseTemplate::new(200).set_body_json(json!({"data": {
            "version": "1.4.0b2", "max_single_file_size": 1_048_576,
            "max_zip_file_size": 10_485_760, "file_limit_import": 10
        }})),
    )
    .await;

    let client = client(&server);
    assert_eq!(client.profile().await.unwrap().username, "sam");
    assert!(client.sports().await.unwrap()[0].is_selectable());
    assert!(client.equipment().await.unwrap()[0].is_misc());
    assert!(client.server_config().await.unwrap().is_supported());
}

#[tokio::test]
async fn uploads_a_file_with_escaped_metadata() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/workouts"))
        .and(body_string_contains(r#"filename="run.fit""#))
        .and(body_string_contains(
            r#"{"sport_id":5,"title":"Sam's \"run\""}"#,
        ))
        .respond_with(
            ResponseTemplate::new(201)
                .set_body_json(json!({"status": "created", "data": {"workouts": [workout()]}})),
        )
        .expect(1)
        .mount(&server)
        .await;

    let metadata = NewWorkout {
        sport_id: 5,
        title: Some("Sam's \"run\"".into()),
        ..NewWorkout::default()
    };
    let outcome = client(&server)
        .upload_file("run.fit", b"data".to_vec(), &metadata)
        .await
        .unwrap();
    assert!(matches!(outcome, UploadOutcome::Created(w) if w[0].id == "abc"));
}

#[tokio::test]
async fn follows_up_on_queued_archives() {
    let server = MockServer::start().await;
    mount(
        &server,
        "POST",
        "/api/workouts",
        ResponseTemplate::new(200)
            .set_body_json(json!({"status": "in_progress", "data": {"task_id": "T1"}})),
    )
    .await;
    mount(
        &server,
        "GET",
        "/api/workouts/upload-tasks/T1",
        ResponseTemplate::new(200).set_body_json(json!({"status": "success", "task": {
            "id": "T1", "status": "successful", "progress": 100, "files_count": 12,
            "errored_files": {"archive": null, "files": {"x.gpx": "invalid file"}}
        }})),
    )
    .await;

    let client = client(&server);
    let metadata = NewWorkout {
        sport_id: 5,
        ..NewWorkout::default()
    };
    let UploadOutcome::Queued { task_id } = client
        .upload_file("a.zip", Vec::new(), &metadata)
        .await
        .unwrap()
    else {
        panic!("expected a queued upload")
    };
    let task = client.upload_task(&task_id).await.unwrap();
    assert_eq!(task.status, TaskStatus::Successful);
    assert_eq!(task.errored_files.files["x.gpx"], "invalid file");
}

#[tokio::test]
async fn distinguishes_partial_from_failed_uploads() {
    for (created, partial) in [(1, true), (0, false)] {
        let server = MockServer::start().await;
        mount(
            &server,
            "POST",
            "/api/workouts",
            ResponseTemplate::new(400).set_body_json(json!({
                "status": "fail", "new_workouts": created,
                "errored_workouts": {"broken.gpx": "invalid file"}
            })),
        )
        .await;
        let result = client(&server)
            .upload_file("a.zip", Vec::new(), &NewWorkout::default())
            .await;
        if partial {
            assert!(matches!(
                result,
                Ok(UploadOutcome::Partial { created: 1, .. })
            ));
        } else {
            let error = result.unwrap_err().to_string();
            assert!(error.contains("broken.gpx: invalid file"), "{error}");
        }
    }
}

#[tokio::test]
async fn sends_manual_workouts_without_empty_keys() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/workouts/no_gpx"))
        .and(body_json(json!({
            "sport_id": 1, "workout_date": "2026-11-10 04:00",
            "duration": 3600, "distance": 28.4, "calories": 540
        })))
        .respond_with(
            ResponseTemplate::new(201)
                .set_body_json(json!({"status": "created", "data": {"workouts": [workout()]}})),
        )
        .expect(1)
        .mount(&server)
        .await;

    let manual = ManualWorkout {
        sport_id: 1,
        workout_date: "2026-11-10 04:00".into(),
        duration: 3600,
        distance: 28.4,
        ascent: None,
        descent: None,
        calories: Some(540),
        title: None,
        notes: None,
        equipment_ids: None,
        workout_visibility: None,
    };
    client(&server)
        .create_manual_workout(&manual)
        .await
        .unwrap();
}

#[tokio::test]
async fn turns_server_errors_into_readable_ones() {
    let cases = [
        (
            400,
            json!({"status": "error", "message": "invalid file"}),
            "invalid file",
        ),
        (
            500,
            json!({"status": "error", "message": "no valid segments in file"}),
            "no valid segments",
        ),
        (413, json!({}), "larger than the server accepts"),
        (429, json!({}), "too many requests"),
    ];
    for (code, body, expected) in cases {
        let server = MockServer::start().await;
        mount(
            &server,
            "POST",
            "/api/workouts",
            ResponseTemplate::new(code).set_body_json(body),
        )
        .await;
        let error = client(&server)
            .upload_file("run.gpx", Vec::new(), &NewWorkout::default())
            .await
            .unwrap_err();
        assert!(error.to_string().contains(expected), "{error}");
    }
}

#[tokio::test]
async fn refuses_to_follow_redirects() {
    let server = MockServer::start().await;
    mount(
        &server,
        "GET",
        "/api/auth/profile",
        ResponseTemplate::new(301).insert_header("location", "https://elsewhere.example/"),
    )
    .await;
    let error = client(&server).profile().await.unwrap_err();
    assert!(matches!(error, ApiError::Redirected(to) if to == "https://elsewhere.example/"));
}

#[derive(Debug, Default)]
struct Renewing(AtomicUsize);

impl SessionSource for Renewing {
    fn cookies(&self) -> SessionFuture<'_> {
        Box::pin(async { Ok(cookies("stale")) })
    }

    fn renew<'a>(&'a self, rejected: &'a Cookies) -> SessionFuture<'a> {
        assert_eq!(rejected, &cookies("stale"));
        self.0.fetch_add(1, Ordering::SeqCst);
        Box::pin(async { Ok(cookies("fresh")) })
    }

    fn update(&self, _used: &Cookies, _new: Cookies) {}
}

#[tokio::test]
async fn signs_in_once_and_repeats_the_request() {
    let server = MockServer::start().await;
    Mock::given(header("cookie", cookie_header("stale").as_str()))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({"error": "invalid_token"})))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(header("cookie", cookie_header("fresh").as_str()))
        .respond_with(
            ResponseTemplate::new(201)
                .set_body_json(json!({"status": "created", "data": {"workouts": [workout()]}})),
        )
        .expect(1)
        .mount(&server)
        .await;

    let session = Arc::new(Renewing::default());
    client_with(&server, session.clone())
        .upload_file("run.gpx", b"x".to_vec(), &NewWorkout::default())
        .await
        .unwrap();
    assert_eq!(session.0.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn gives_up_when_there_is_no_new_session() {
    let server = MockServer::start().await;
    mount(
        &server,
        "GET",
        "/api/auth/profile",
        ResponseTemplate::new(401),
    )
    .await;
    assert!(matches!(
        client(&server).profile().await,
        Err(ApiError::Unauthorized)
    ));
}
