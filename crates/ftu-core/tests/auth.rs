//! Signing in and staying signed in, against a mock server.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use ftu_core::{
    api::{ApiError, http_client, models::NewWorkout},
    auth::{AuthError, MemoryStore, SecretStore, Secrets, Session, account},
    instance::InstanceUrl,
};
use serde_json::json;
use wiremock::{
    Match, Mock, MockServer, Request, ResponseTemplate,
    matchers::{body_json, header, method, path},
};

const EMAIL: &str = "sam@example.test";

struct NoAuthorizationHeader;

impl Match for NoAuthorizationHeader {
    fn matches(&self, request: &Request) -> bool {
        !request.headers.contains_key("authorization")
    }
}

fn instance(server: &MockServer) -> InstanceUrl {
    InstanceUrl::parse(&server.uri()).unwrap()
}

fn with_session(response: ResponseTemplate, name: &str) -> ResponseTemplate {
    response
        .append_header(
            "set-cookie",
            format!("access_token_cookie={name}; Secure; HttpOnly; Path=/").as_str(),
        )
        .append_header(
            "set-cookie",
            format!("csrf_access_token=csrf-{name}; Secure; Path=/").as_str(),
        )
}

fn cookie(name: &str) -> String {
    format!("access_token_cookie={name}; csrf_access_token=csrf-{name}")
}

fn profile() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({"data": {"username": "sam"}}))
}

async fn mount_login(server: &MockServer, password: &str, response: ResponseTemplate, calls: u64) {
    Mock::given(method("POST"))
        .and(path("/api/auth/login"))
        .and(body_json(json!({"email": EMAIL, "password": password})))
        .respond_with(response)
        .expect(calls)
        .mount(server)
        .await;
}

async fn mount_profile(server: &MockServer, session: &str, response: ResponseTemplate) {
    Mock::given(method("GET"))
        .and(path("/api/auth/profile"))
        .and(header("cookie", cookie(session).as_str()))
        .and(NoAuthorizationHeader)
        .respond_with(response)
        .mount(server)
        .await;
}

fn remembered(server: &MockServer, password: &str) -> Arc<MemoryStore> {
    let store = Arc::new(MemoryStore::default());
    let secrets = Secrets {
        password: password.into(),
    };
    store
        .save(&account(&instance(server), EMAIL), &secrets)
        .unwrap();
    store
}

async fn restore(server: &MockServer, store: Arc<MemoryStore>) -> Arc<Session> {
    Session::restore(
        http_client().unwrap(),
        instance(server),
        EMAIL.into(),
        store,
    )
    .await
    .unwrap()
    .unwrap()
}

async fn sign_in(
    server: &MockServer,
    password: &str,
    store: Option<Arc<MemoryStore>>,
) -> Result<Arc<Session>, AuthError> {
    Session::sign_in(
        http_client().unwrap(),
        instance(server),
        EMAIL.into(),
        password.into(),
        store.map(|s| s as Arc<dyn SecretStore>),
    )
    .await
}

fn stored(server: &MockServer, store: &MemoryStore) -> Option<Secrets> {
    store.load(&account(&instance(server), EMAIL)).unwrap()
}

#[tokio::test]
async fn keeps_the_password_only_when_asked_to() {
    let server = MockServer::start().await;
    mount_login(
        &server,
        "pw",
        with_session(ResponseTemplate::new(200), "a"),
        2,
    )
    .await;
    let store = Arc::new(MemoryStore::default());

    let session = sign_in(&server, "pw", None).await.unwrap();
    assert!(!session.remembers_password());
    assert_eq!(stored(&server, &store), None);

    let session = sign_in(&server, "pw", Some(store.clone())).await.unwrap();
    assert!(session.remembers_password());
    assert_eq!(stored(&server, &store).unwrap().password, "pw");
}

#[tokio::test]
async fn a_wrong_password_is_reported_and_not_stored() {
    let server = MockServer::start().await;
    mount_login(&server, "no", ResponseTemplate::new(401), 1).await;
    let store = Arc::new(MemoryStore::default());
    assert!(matches!(
        sign_in(&server, "no", Some(store.clone())).await,
        Err(AuthError::InvalidCredentials)
    ));
    assert_eq!(stored(&server, &store), None);
}

#[tokio::test]
async fn a_login_without_cookies_is_an_unsupported_version() {
    let server = MockServer::start().await;
    let old = ResponseTemplate::new(200).set_body_json(json!({"auth_token": "t"}));
    mount_login(&server, "pw", old, 1).await;
    assert!(matches!(
        sign_in(&server, "pw", None).await,
        Err(AuthError::Unsupported)
    ));
}

#[tokio::test]
async fn concurrent_requests_sign_in_once() {
    let server = MockServer::start().await;
    mount_login(
        &server,
        "pw",
        with_session(ResponseTemplate::new(200), "a"),
        1,
    )
    .await;
    mount_profile(&server, "a", profile()).await;
    let client = restore(&server, remembered(&server, "pw")).await.client();

    let (a, b, c) = tokio::join!(client.profile(), client.profile(), client.profile());
    a.unwrap();
    b.unwrap();
    c.unwrap();
}

#[tokio::test]
async fn takes_over_the_session_the_server_extends() {
    let server = MockServer::start().await;
    mount_login(
        &server,
        "pw",
        with_session(ResponseTemplate::new(200), "a"),
        1,
    )
    .await;
    mount_profile(&server, "a", with_session(profile(), "b")).await;
    mount_profile(&server, "b", profile()).await;
    let client = sign_in(&server, "pw", None).await.unwrap().client();

    client.profile().await.unwrap();
    client.profile().await.unwrap();
}

#[tokio::test]
async fn changing_requests_carry_the_csrf_token() {
    let server = MockServer::start().await;
    mount_login(
        &server,
        "pw",
        with_session(ResponseTemplate::new(200), "a"),
        1,
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/api/workouts"))
        .and(header("cookie", cookie("a").as_str()))
        .and(header("x-csrf-token", "csrf-a"))
        .and(NoAuthorizationHeader)
        .respond_with(
            ResponseTemplate::new(201)
                .set_body_json(json!({"status": "created", "data": {"workouts": []}})),
        )
        .expect(1)
        .mount(&server)
        .await;
    let client = sign_in(&server, "pw", None).await.unwrap().client();
    client
        .upload_file("run.gpx", b"x".to_vec(), &NewWorkout::default())
        .await
        .unwrap();
}

#[tokio::test]
async fn signs_in_again_when_the_session_has_ended() {
    let server = MockServer::start().await;
    mount_login(
        &server,
        "pw",
        with_session(ResponseTemplate::new(200), "new"),
        1,
    )
    .await;
    mount_profile(&server, "new", profile()).await;
    let client = restore(&server, remembered(&server, "pw")).await.client();
    client.profile().await.unwrap();

    server.reset().await;
    mount_profile(&server, "new", ResponseTemplate::new(401)).await;
    mount_profile(&server, "newer", profile()).await;
    mount_login(
        &server,
        "pw",
        with_session(ResponseTemplate::new(200), "newer"),
        1,
    )
    .await;
    client.profile().await.unwrap();
}

#[tokio::test]
async fn without_a_stored_password_an_ended_session_stays_ended() {
    let server = MockServer::start().await;
    mount_login(
        &server,
        "pw",
        with_session(ResponseTemplate::new(200), "a"),
        1,
    )
    .await;
    mount_profile(&server, "a", ResponseTemplate::new(401)).await;
    let client = sign_in(&server, "pw", None).await.unwrap().client();
    for _ in 0..2 {
        assert!(matches!(
            client.profile().await,
            Err(ApiError::Unauthorized)
        ));
    }
}

#[tokio::test]
async fn a_refused_stored_password_is_tried_once() {
    let server = MockServer::start().await;
    mount_login(&server, "outdated", ResponseTemplate::new(401), 1).await;
    let store = remembered(&server, "outdated");
    let client = restore(&server, store.clone()).await.client();
    for _ in 0..3 {
        assert!(matches!(
            client.profile().await,
            Err(ApiError::Unauthorized)
        ));
    }

    // A password stored meanwhile, e.g. by the command line, is used.
    mount_login(
        &server,
        "fresh",
        with_session(ResponseTemplate::new(200), "a"),
        1,
    )
    .await;
    mount_profile(&server, "a", profile()).await;
    let secrets = Secrets {
        password: "fresh".into(),
    };
    store
        .save(&account(client.instance(), EMAIL), &secrets)
        .unwrap();
    client.profile().await.unwrap();
}

#[tokio::test]
async fn a_server_outage_does_not_ask_for_the_password() {
    let server = MockServer::start().await;
    mount_login(&server, "pw", ResponseTemplate::new(502), 1).await;
    let store = remembered(&server, "pw");
    let client = restore(&server, store.clone()).await.client();
    assert!(matches!(client.profile().await, Err(ApiError::SignIn(_))));
    assert!(stored(&server, &store).is_some());
}

#[tokio::test]
async fn forgetting_the_password_keeps_the_session() {
    let server = MockServer::start().await;
    mount_login(
        &server,
        "pw",
        with_session(ResponseTemplate::new(200), "a"),
        1,
    )
    .await;
    mount_profile(&server, "a", profile()).await;
    let store = Arc::new(MemoryStore::default());
    let session = sign_in(&server, "pw", Some(store.clone())).await.unwrap();
    session.forget_password().await.unwrap();
    assert_eq!(stored(&server, &store), None);
    session.client().profile().await.unwrap();
}

#[tokio::test]
async fn signing_out_ends_the_session_and_forgets_the_password() {
    let server = MockServer::start().await;
    mount_login(
        &server,
        "pw",
        with_session(ResponseTemplate::new(200), "a"),
        1,
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/api/auth/logout"))
        .and(header("cookie", cookie("a").as_str()))
        .and(header("x-csrf-token", "csrf-a"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    let store = Arc::new(MemoryStore::default());
    let session = sign_in(&server, "pw", Some(store.clone())).await.unwrap();
    session.sign_out().await.unwrap();
    assert_eq!(stored(&server, &store), None);
    assert!(matches!(
        session.client().profile().await,
        Err(ApiError::Unauthorized)
    ));
}
