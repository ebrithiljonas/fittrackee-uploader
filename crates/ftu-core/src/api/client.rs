use std::{fmt, future::Future, pin::Pin, sync::Arc, time::Duration};

use reqwest::{
    Method, RequestBuilder, Response, StatusCode,
    multipart::{Form, Part},
    redirect,
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;

use super::{
    ApiError, Cookies,
    models::{
        Equipment, FileErrors, ManualWorkout, NewWorkout, Profile, ServerConfig, Sport,
        UploadOutcome, UploadTask, Workout,
    },
};
use crate::instance::InstanceUrl;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// The server parses files and renders a map before answering.
const UPLOAD_TIMEOUT: Duration = Duration::from_secs(300);

pub type SessionFuture<'a> = Pin<Box<dyn Future<Output = Result<Cookies, ApiError>> + Send + 'a>>;

/// Supplies the session the client authenticates with.
pub trait SessionSource: Send + Sync + fmt::Debug {
    /// The current session, signing in first if there is none.
    fn cookies(&self) -> SessionFuture<'_>;

    /// Called after the server refused `rejected`. Returns a different session or
    /// [`ApiError::Unauthorized`].
    fn renew<'a>(&'a self, rejected: &'a Cookies) -> SessionFuture<'a>;

    /// The server extended the session `used` for a request.
    fn update(&self, used: &Cookies, new: Cookies);
}

/// A fixed session that cannot be renewed.
#[derive(Debug)]
pub struct StaticSession(pub Cookies);

impl SessionSource for StaticSession {
    fn cookies(&self) -> SessionFuture<'_> {
        Box::pin(async move { Ok(self.0.clone()) })
    }

    fn renew<'a>(&'a self, _rejected: &'a Cookies) -> SessionFuture<'a> {
        Box::pin(async { Err(ApiError::Unauthorized) })
    }

    fn update(&self, _used: &Cookies, _new: Cookies) {}
}

/// HTTP client with the settings every request to FitTrackee needs.
///
/// Redirects are not followed: they silently turn a `POST` into a `GET`, and credentials must
/// not travel to another address.
pub fn http_client() -> Result<reqwest::Client, ApiError> {
    Ok(reqwest::Client::builder()
        .user_agent(crate::USER_AGENT)
        .connect_timeout(CONNECT_TIMEOUT)
        .redirect(redirect::Policy::none())
        .build()?)
}

/// Fetches the public configuration. Needs no authentication, so it is also used to check an
/// address before connecting.
pub async fn server_config(
    http: &reqwest::Client,
    instance: &InstanceUrl,
) -> Result<ServerConfig, ApiError> {
    let response = http
        .get(instance.join("api/config"))
        .timeout(REQUEST_TIMEOUT)
        .send()
        .await?;
    Ok(read::<Data<ServerConfig>>(response).await?.data)
}

#[derive(Debug, Clone)]
pub struct ApiClient {
    http: reqwest::Client,
    instance: InstanceUrl,
    session: Arc<dyn SessionSource>,
}

impl ApiClient {
    pub fn new(
        http: reqwest::Client,
        instance: InstanceUrl,
        session: Arc<dyn SessionSource>,
    ) -> Self {
        Self {
            http,
            instance,
            session,
        }
    }

    pub fn instance(&self) -> &InstanceUrl {
        &self.instance
    }

    pub async fn server_config(&self) -> Result<ServerConfig, ApiError> {
        server_config(&self.http, &self.instance).await
    }

    pub async fn profile(&self) -> Result<Profile, ApiError> {
        Ok(self.get::<Data<Profile>>("api/auth/profile").await?.data)
    }

    /// All sports, including inactive ones; see [`Sport::is_selectable`].
    pub async fn sports(&self) -> Result<Vec<Sport>, ApiError> {
        #[derive(Deserialize)]
        struct Sports {
            sports: Vec<Sport>,
        }
        Ok(self.get::<Data<Sports>>("api/sports").await?.data.sports)
    }

    pub async fn equipment(&self) -> Result<Vec<Equipment>, ApiError> {
        #[derive(Deserialize)]
        struct Equipments {
            equipments: Vec<Equipment>,
        }
        Ok(self
            .get::<Data<Equipments>>("api/equipments")
            .await?
            .data
            .equipments)
    }

    /// Uploads a workout file or archive. `file_name` determines how the server parses it.
    pub async fn upload_file(
        &self,
        file_name: &str,
        content: Vec<u8>,
        workout: &NewWorkout,
    ) -> Result<UploadOutcome, ApiError> {
        let metadata = serde_json::to_string(workout)
            .map_err(|e| ApiError::UnexpectedResponse(e.to_string()))?;
        let response = self
            .send(Method::POST, "api/workouts", |request| {
                let file = Part::bytes(content.clone()).file_name(file_name.to_owned());
                let form = Form::new()
                    .part("file", file)
                    .text("data", metadata.clone());
                request.multipart(form).timeout(UPLOAD_TIMEOUT)
            })
            .await?;
        parse_upload(response).await
    }

    pub async fn create_manual_workout(
        &self,
        workout: &ManualWorkout,
    ) -> Result<UploadOutcome, ApiError> {
        let response = self
            .send(Method::POST, "api/workouts/no_gpx", |request| {
                request.json(workout).timeout(UPLOAD_TIMEOUT)
            })
            .await?;
        parse_upload(response).await
    }

    pub async fn upload_task(&self, task_id: &str) -> Result<UploadTask, ApiError> {
        #[derive(Deserialize)]
        struct Task {
            task: UploadTask,
        }
        if task_id.is_empty() || !task_id.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err(ApiError::UnexpectedResponse("malformed task id".into()));
        }
        Ok(self
            .get::<Task>(&format!("api/workouts/upload-tasks/{task_id}"))
            .await?
            .task)
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, ApiError> {
        let response = self
            .send(Method::GET, path, |request| {
                request.timeout(REQUEST_TIMEOUT)
            })
            .await?;
        read(response).await
    }

    /// Sends an authenticated request, signing in again once if the server refuses it.
    ///
    /// Repeating after a 401 is safe even for uploads, as the server rejects the request before
    /// acting on it. Nothing else is ever retried automatically.
    async fn send(
        &self,
        method: Method,
        path: &str,
        build: impl Fn(RequestBuilder) -> RequestBuilder,
    ) -> Result<Response, ApiError> {
        let url = self.instance.join(path);
        let attempt = async |cookies: &Cookies| {
            let request = self.http.request(method.clone(), url.clone());
            let response = build(cookies.apply(request, &method)).send().await?;
            // Like a browser, take over the extended session the server hands out.
            if let Some(new) = Cookies::from_headers(response.headers()) {
                self.session.update(cookies, new);
            }
            Ok::<_, ApiError>(response)
        };
        let cookies = self.session.cookies().await?;
        let response = attempt(&cookies).await?;
        if response.status() != StatusCode::UNAUTHORIZED {
            return Ok(response);
        }
        let cookies = self.session.renew(&cookies).await?;
        let response = attempt(&cookies).await?;
        if response.status() == StatusCode::UNAUTHORIZED {
            return Err(ApiError::Unauthorized);
        }
        Ok(response)
    }
}

#[derive(Deserialize)]
struct Data<T> {
    data: T,
}

async fn read<T: DeserializeOwned>(response: Response) -> Result<T, ApiError> {
    if !response.status().is_success() {
        return Err(error_from(response).await);
    }
    let body = response.bytes().await?;
    serde_json::from_slice(&body).map_err(|e| ApiError::UnexpectedResponse(e.to_string()))
}

async fn error_from(response: Response) -> ApiError {
    let status = response.status();
    if status.is_redirection() {
        let target = response
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("another address");
        return ApiError::Redirected(target.to_owned());
    }
    let body: Option<Value> = response.json().await.ok();
    error_for(status, body.as_ref())
}

fn error_for(status: StatusCode, body: Option<&Value>) -> ApiError {
    match status {
        StatusCode::UNAUTHORIZED => ApiError::Unauthorized,
        StatusCode::PAYLOAD_TOO_LARGE => ApiError::TooLarge,
        StatusCode::TOO_MANY_REQUESTS => ApiError::RateLimited,
        _ => {
            let message = body
                .and_then(|b| {
                    ["message", "error_description", "error"]
                        .iter()
                        .find_map(|key| b[key].as_str())
                })
                .map(str::to_owned)
                .unwrap_or_else(|| format!("HTTP {status}"));
            ApiError::Rejected { status, message }
        }
    }
}

async fn parse_upload(response: Response) -> Result<UploadOutcome, ApiError> {
    #[derive(Deserialize)]
    struct Created {
        workouts: Vec<Workout>,
    }
    #[derive(Deserialize)]
    struct Queued {
        task_id: String,
    }
    #[derive(Deserialize)]
    struct Failed {
        new_workouts: u32,
        errored_workouts: FileErrors,
    }

    let status = response.status();
    if status.is_redirection() {
        return Err(error_from(response).await);
    }
    let body: Option<Value> = response.json().await.ok();
    let parsed = |e: serde_json::Error| ApiError::UnexpectedResponse(e.to_string());

    match (status, body) {
        (StatusCode::CREATED, Some(body)) => {
            let created: Data<Created> = serde_json::from_value(body).map_err(parsed)?;
            Ok(UploadOutcome::Created(created.data.workouts))
        }
        (StatusCode::OK, Some(body)) if body["status"] == "in_progress" => {
            let queued: Data<Queued> = serde_json::from_value(body).map_err(parsed)?;
            Ok(UploadOutcome::Queued {
                task_id: queued.data.task_id,
            })
        }
        (StatusCode::BAD_REQUEST, Some(body)) if body.get("errored_workouts").is_some() => {
            match serde_json::from_value::<Failed>(body.clone()) {
                Ok(failed) if failed.new_workouts > 0 => Ok(UploadOutcome::Partial {
                    created: failed.new_workouts,
                    errors: failed.errored_workouts,
                }),
                Ok(failed) => Err(ApiError::Rejected {
                    status,
                    message: failed
                        .errored_workouts
                        .iter()
                        .map(|(file, reason)| format!("{file}: {reason}"))
                        .collect::<Vec<_>>()
                        .join("; "),
                }),
                Err(_) => Err(error_for(status, Some(&body))),
            }
        }
        (status, body) if status.is_success() => Err(ApiError::UnexpectedResponse(format!(
            "HTTP {status} {}",
            body.map(|b| b.to_string()).unwrap_or_default()
        ))),
        (status, body) => Err(error_for(status, body.as_ref())),
    }
}
