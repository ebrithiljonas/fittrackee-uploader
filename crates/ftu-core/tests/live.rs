//! Tests against the real FitTrackee instance in `testing/fittrackee`.
//!
//! ```sh
//! cargo xtask testenv up
//! cargo test -p ftu-core --test live -- --ignored --test-threads=1
//! ```

#![allow(clippy::unwrap_used)]

use std::{sync::Arc, time::Duration};

use ftu_core::{
    api::{ApiError, http_client},
    auth::{App, Authorization, MemoryStore, SecretStore, Session},
    instance::InstanceUrl,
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
