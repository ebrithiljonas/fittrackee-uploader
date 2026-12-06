//! The login endpoints used by FitTrackee's own web interface.

use std::time::Duration;

use reqwest::{Method, StatusCode, header::LOCATION};
use serde_json::{Value, json};

use super::AuthError;
use crate::{api::Cookies, instance::InstanceUrl};

const TIMEOUT: Duration = Duration::from_secs(30);

pub(super) async fn login(
    http: &reqwest::Client,
    instance: &InstanceUrl,
    email: &str,
    password: &str,
) -> Result<Cookies, AuthError> {
    let response = http
        .post(instance.join("api/auth/login"))
        .timeout(TIMEOUT)
        .json(&json!({ "email": email, "password": password }))
        .send()
        .await
        .map_err(|e| AuthError::Network(e.to_string()))?;
    let status = response.status();
    match status {
        StatusCode::OK => Cookies::from_headers(response.headers()).ok_or(AuthError::Unsupported),
        StatusCode::UNAUTHORIZED => Err(AuthError::InvalidCredentials),
        StatusCode::TOO_MANY_REQUESTS => Err(AuthError::RateLimited),
        _ if status.is_redirection() => Err(AuthError::Redirected(
            response
                .headers()
                .get(LOCATION)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("another address")
                .to_owned(),
        )),
        _ => {
            let body: Option<Value> = response.json().await.ok();
            let message = body
                .as_ref()
                .and_then(|b| b["message"].as_str())
                .map_or_else(|| format!("HTTP {status}"), str::to_owned);
            Err(AuthError::Server(message))
        }
    }
}

/// Ends a session on the server. One that is no longer valid counts as ended.
pub(super) async fn logout(
    http: &reqwest::Client,
    instance: &InstanceUrl,
    cookies: &Cookies,
) -> Result<(), AuthError> {
    let request = http.post(instance.join("api/auth/logout")).timeout(TIMEOUT);
    let response = cookies
        .apply(request, &Method::POST)
        .send()
        .await
        .map_err(|e| AuthError::Network(e.to_string()))?;
    let status = response.status();
    if status.is_success() || status == StatusCode::UNAUTHORIZED {
        Ok(())
    } else {
        Err(AuthError::Server(format!(
            "logout failed with HTTP {status}"
        )))
    }
}
