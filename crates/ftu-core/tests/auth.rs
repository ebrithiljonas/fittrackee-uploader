//! Token renewal against a mock server.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use ftu_core::{
    api::{ApiError, http_client},
    auth::{MemoryStore, SecretStore, Secrets, Session, TokenSet, account},
    instance::InstanceUrl,
};
use serde_json::json;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{body_string_contains, header, method, path},
};

async fn session(server: &MockServer, store: Arc<MemoryStore>, expires_at: i64) -> Arc<Session> {
    let instance = InstanceUrl::parse(&server.uri()).unwrap();
    let secrets = Secrets {
        client_secret: "shh".into(),
        tokens: TokenSet {
            access_token: "old".into(),
            refresh_token: Some("refresh-1".into()),
            expires_at,
        },
    };
    store.save(&account(&instance, "id"), &secrets).unwrap();
    Session::restore(http_client().unwrap(), instance, "id".into(), store)
        .await
        .unwrap()
        .unwrap()
}

async fn mount_profile(server: &MockServer, token: &str) {
    Mock::given(method("GET"))
        .and(path("/api/auth/profile"))
        .and(header("authorization", format!("Bearer {token}").as_str()))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({"data": {"username": "sam"}})),
        )
        .mount(server)
        .await;
}

async fn mount_refresh(server: &MockServer, response: ResponseTemplate, calls: u64) {
    Mock::given(method("POST"))
        .and(path("/api/oauth/token"))
        .and(body_string_contains("grant_type=refresh_token"))
        .and(body_string_contains("refresh_token=refresh-1"))
        .and(body_string_contains("client_secret=shh"))
        .respond_with(response)
        .expect(calls)
        .mount(server)
        .await;
}

fn new_token() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "access_token": "new", "refresh_token": "refresh-2", "expires_in": 864000,
        "scope": "profile:read", "token_type": "Bearer"
    }))
}

#[tokio::test]
async fn concurrent_requests_refresh_an_expired_token_once_and_store_it() {
    let server = MockServer::start().await;
    mount_profile(&server, "new").await;
    mount_refresh(&server, new_token(), 1).await;
    let store = Arc::new(MemoryStore::default());
    let client = session(&server, store.clone(), 0).await.client();

    let (a, b, c) = tokio::join!(client.profile(), client.profile(), client.profile());
    a.unwrap();
    b.unwrap();
    c.unwrap();

    let saved = store
        .load(&account(client.instance(), "id"))
        .unwrap()
        .unwrap();
    assert_eq!(saved.tokens.access_token, "new");
    assert_eq!(saved.tokens.refresh_token.as_deref(), Some("refresh-2"));
}

#[tokio::test]
async fn adopts_a_token_renewed_by_another_process() {
    let server = MockServer::start().await;
    mount_profile(&server, "theirs").await;
    Mock::given(header("authorization", "Bearer old"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&server)
        .await;
    mount_refresh(&server, new_token(), 0).await;
    let store = Arc::new(MemoryStore::default());
    let client = session(&server, store.clone(), i64::MAX / 2).await.client();

    let key = account(client.instance(), "id");
    let mut secrets = store.load(&key).unwrap().unwrap();
    secrets.tokens.access_token = "theirs".into();
    store.save(&key, &secrets).unwrap();

    client.profile().await.unwrap();
}

#[tokio::test]
async fn asks_to_reconnect_when_the_refresh_token_is_dead() {
    // Both error formats FitTrackee uses.
    for body in [
        json!({"error": "invalid_grant"}),
        json!({"status": "error", "message": "invalid_grant"}),
    ] {
        let server = MockServer::start().await;
        mount_refresh(&server, ResponseTemplate::new(400).set_body_json(body), 1).await;
        let store = Arc::new(MemoryStore::default());
        let client = session(&server, store, 0).await.client();
        assert!(matches!(
            client.profile().await,
            Err(ApiError::Unauthorized)
        ));
    }
}

#[tokio::test]
async fn a_server_outage_does_not_end_the_connection() {
    let server = MockServer::start().await;
    mount_refresh(&server, ResponseTemplate::new(502), 1).await;
    let store = Arc::new(MemoryStore::default());
    let client = session(&server, store.clone(), 0).await.client();
    assert!(matches!(client.profile().await, Err(ApiError::Refresh(_))));
    assert!(
        store
            .load(&account(client.instance(), "id"))
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn disconnecting_revokes_and_forgets() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/api/oauth/revoke"))
        .and(body_string_contains("token=old"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({})))
        .expect(1)
        .mount(&server)
        .await;
    let store = Arc::new(MemoryStore::default());
    let session = session(&server, store.clone(), i64::MAX / 2).await;
    session.disconnect().await.unwrap();
    let key = session.app().account();
    assert!(store.load(&key).unwrap().is_none());
}
