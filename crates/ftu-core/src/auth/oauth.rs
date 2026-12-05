//! OAuth 2.0 authorization code flow with PKCE, as FitTrackee implements it.

use std::{
    fmt,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use oauth2::{
    AuthType, AuthUrl, AuthorizationCode, ClientId, ClientSecret, CsrfToken, EndpointNotSet,
    EndpointSet, HttpRequest, HttpResponse, PkceCodeChallenge, PkceCodeVerifier, RedirectUrl,
    RefreshToken, RequestTokenError, Scope, TokenResponse, TokenUrl,
    basic::{BasicClient, BasicErrorResponseType, BasicTokenResponse},
};

use super::{AuthError, store::TokenSet};
use crate::instance::InstanceUrl;

/// Everything the uploader needs, and nothing more.
pub const SCOPES: [&str; 4] = [
    "profile:read",
    "workouts:read",
    "workouts:write",
    "equipments:read",
];

const TOKEN_TIMEOUT: Duration = Duration::from_secs(30);
/// FitTrackee issues access tokens for ten days; used if a response omits the lifetime.
const DEFAULT_LIFETIME: Duration = Duration::from_secs(864_000);

pub fn redirect_uri(port: u16) -> String {
    format!("http://127.0.0.1:{port}/callback")
}

/// Page of the instance where users register the app.
pub fn app_registration_url(instance: &InstanceUrl) -> String {
    instance.join("profile/apps/new").into()
}

/// The OAuth app a user registered on their instance.
#[derive(Clone)]
pub struct App {
    pub instance: InstanceUrl,
    pub client_id: String,
    pub client_secret: String,
}

impl fmt::Debug for App {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("App")
            .field("instance", &self.instance)
            .field("client_id", &self.client_id)
            .finish_non_exhaustive()
    }
}

type Client = BasicClient<EndpointSet, EndpointNotSet, EndpointNotSet, EndpointNotSet, EndpointSet>;

impl App {
    /// Key under which the secrets of this app are stored.
    pub fn account(&self) -> String {
        account(&self.instance, &self.client_id)
    }

    fn client(&self) -> Client {
        BasicClient::new(ClientId::new(self.client_id.clone()))
            .set_client_secret(ClientSecret::new(self.client_secret.clone()))
            .set_auth_uri(AuthUrl::from_url(
                self.instance.join("profile/apps/authorize"),
            ))
            .set_token_uri(TokenUrl::from_url(self.instance.join("api/oauth/token")))
            // FitTrackee only reads client credentials from the request body.
            .set_auth_type(AuthType::RequestBody)
    }
}

pub fn account(instance: &InstanceUrl, client_id: &str) -> String {
    format!("{client_id}@{instance}")
}

/// An authorization waiting for the user to consent in the browser.
pub struct Pending {
    /// To be opened in a browser.
    pub url: String,
    pub(super) state: String,
    verifier: PkceCodeVerifier,
    redirect: RedirectUrl,
}

impl fmt::Debug for Pending {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pending").finish_non_exhaustive()
    }
}

pub fn begin(app: &App, redirect_port: u16) -> Result<Pending, AuthError> {
    let redirect = RedirectUrl::new(redirect_uri(redirect_port))
        .map_err(|e| AuthError::Protocol(e.to_string()))?;
    let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
    let (url, state) = app
        .client()
        .set_redirect_uri(redirect.clone())
        .authorize_url(CsrfToken::new_random)
        .add_scopes(SCOPES.map(|s| Scope::new(s.to_owned())))
        .set_pkce_challenge(challenge)
        .url();
    Ok(Pending {
        url: url.into(),
        state: state.into_secret(),
        verifier,
        redirect,
    })
}

pub async fn exchange(
    http: &reqwest::Client,
    app: &App,
    pending: Pending,
    code: String,
) -> Result<TokenSet, AuthError> {
    let response = app
        .client()
        .set_redirect_uri(pending.redirect)
        .exchange_code(AuthorizationCode::new(code))
        .set_pkce_verifier(pending.verifier)
        .request_async(&|request| execute(http.clone(), request))
        .await
        .map_err(token_error)?;
    Ok(token_set(&response, None))
}

/// FitTrackee revokes the old refresh token when it issues a new one, so the result must be
/// stored before it is used for anything else.
pub async fn refresh(
    http: &reqwest::Client,
    app: &App,
    refresh_token: &str,
) -> Result<TokenSet, AuthError> {
    let response = app
        .client()
        .exchange_refresh_token(&RefreshToken::new(refresh_token.to_owned()))
        .request_async(&|request| execute(http.clone(), request))
        .await
        .map_err(token_error)?;
    Ok(token_set(&response, Some(refresh_token)))
}

/// Revoking an access token also invalidates its refresh token.
///
/// Done by hand because `oauth2` refuses revocation over plain HTTP.
pub async fn revoke(http: &reqwest::Client, app: &App, token: &str) -> Result<(), AuthError> {
    let response = http
        .post(app.instance.join("api/oauth/revoke"))
        .timeout(TOKEN_TIMEOUT)
        .form(&[
            ("client_id", app.client_id.as_str()),
            ("client_secret", app.client_secret.as_str()),
            ("token", token),
        ])
        .send()
        .await
        .map_err(|e| AuthError::Network(e.to_string()))?;
    if response.status().is_success() {
        Ok(())
    } else {
        Err(AuthError::Protocol(format!(
            "revocation failed with HTTP {}",
            response.status()
        )))
    }
}

pub(super) fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX))
}

fn token_set(response: &BasicTokenResponse, previous_refresh: Option<&str>) -> TokenSet {
    let lifetime = response.expires_in().unwrap_or(DEFAULT_LIFETIME);
    TokenSet {
        access_token: response.access_token().secret().clone(),
        refresh_token: response
            .refresh_token()
            .map(|t| t.secret().clone())
            .or_else(|| previous_refresh.map(str::to_owned)),
        expires_at: unix_now().saturating_add(i64::try_from(lifetime.as_secs()).unwrap_or(0)),
    }
}

async fn execute(
    http: reqwest::Client,
    request: HttpRequest,
) -> Result<HttpResponse, reqwest::Error> {
    let mut request = reqwest::Request::try_from(request)?;
    *request.timeout_mut() = Some(TOKEN_TIMEOUT);
    let response = http.execute(request).await?;
    let status = response.status();
    let headers = response.headers().clone();
    let mut result = HttpResponse::new(response.bytes().await?.to_vec());
    *result.status_mut() = status;
    *result.headers_mut() = headers;
    Ok(result)
}

fn token_error(
    error: RequestTokenError<reqwest::Error, oauth2::basic::BasicErrorResponse>,
) -> AuthError {
    match error {
        RequestTokenError::ServerResponse(response) => match response.error() {
            BasicErrorResponseType::InvalidGrant => AuthError::InvalidGrant,
            BasicErrorResponseType::InvalidClient => AuthError::InvalidClient,
            other => AuthError::Protocol(other.to_string()),
        },
        RequestTokenError::Request(e) => AuthError::Network(e.to_string()),
        // Some failures come back in FitTrackee's own error format.
        RequestTokenError::Parse(_, body)
            if String::from_utf8_lossy(&body).contains("invalid_grant") =>
        {
            AuthError::InvalidGrant
        }
        other => AuthError::Protocol(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authorization_url_carries_pkce_and_state() {
        let app = App {
            instance: InstanceUrl::parse("fit.example.org").unwrap(),
            client_id: "abc".into(),
            client_secret: "hidden".into(),
        };
        let pending = begin(&app, 8765).unwrap();
        let url = url::Url::parse(&pending.url).unwrap();
        assert_eq!(url.path(), "/profile/apps/authorize");
        let query: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(query["response_type"], "code");
        assert_eq!(query["client_id"], "abc");
        assert_eq!(query["code_challenge_method"], "S256");
        assert_eq!(query["state"], pending.state);
        assert_eq!(query["redirect_uri"], "http://127.0.0.1:8765/callback");
        assert_eq!(query["scope"], SCOPES.join(" "));
        assert!(!pending.url.contains("hidden"));
    }
}
