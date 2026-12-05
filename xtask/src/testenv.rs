//! Controls the throwaway FitTrackee instance in `testing/fittrackee`.
//!
//! The instance is seeded with one user, one OAuth app and some equipment. The OAuth consent
//! screen can be answered programmatically, so the whole authorization flow is testable without
//! a browser.

use std::{collections::HashMap, fs, path::PathBuf, process::Command};

use anyhow::{Context, Result, bail};
use reqwest::blocking::{Client, RequestBuilder, multipart::Form};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use url::Url;

use crate::workspace_root;

pub const USERNAME: &str = "uploader";
pub const EMAIL: &str = "uploader@example.test";
pub const PASSWORD: &str = "uploader-test-password";
/// Deliberately far from UTC, so that time zone mistakes show up in tests.
pub const TIMEZONE: &str = "America/New_York";
pub const REDIRECT_PORT: u16 = 8765;
pub const SCOPES: &str = "profile:read workouts:read workouts:write equipments:read";

const DEFAULT_PORT: u16 = 5055;

pub fn base_url() -> String {
    let port = std::env::var("FTU_TEST_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(DEFAULT_PORT);
    format!("http://127.0.0.1:{port}")
}

pub fn redirect_uri() -> String {
    format!("http://127.0.0.1:{REDIRECT_PORT}/callback")
}

/// OAuth app registered on the test instance.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Credentials {
    pub base_url: String,
    pub client_id: String,
    pub client_secret: String,
}

fn compose_dir() -> PathBuf {
    workspace_root().join("testing/fittrackee")
}

fn state_file() -> PathBuf {
    compose_dir().join(".state/credentials.json")
}

fn compose(args: &[&str]) -> Result<()> {
    let status = Command::new("docker")
        .arg("compose")
        .args(args)
        .current_dir(compose_dir())
        .status()
        .context("could not run `docker compose`")?;
    if !status.success() {
        bail!("`docker compose {}` failed", args.join(" "));
    }
    Ok(())
}

pub fn up() -> Result<Credentials> {
    compose(&["up", "-d", "--wait"])?;
    seed()
}

pub fn down(remove_data: bool) -> Result<()> {
    if remove_data {
        compose(&["down", "--volumes"])?;
        match fs::remove_file(state_file()) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    } else {
        compose(&["down"])
    }
}

/// Reads the credentials written by [`seed`].
pub fn credentials() -> Result<Credentials> {
    let path = state_file();
    let text = fs::read_to_string(&path)
        .with_context(|| format!("{} missing, run `cargo xtask testenv up`", path.display()))?;
    Ok(serde_json::from_str(&text)?)
}

/// Creates the test user, OAuth app and equipment. Safe to run repeatedly.
pub fn seed() -> Result<Credentials> {
    let session = match Session::login() {
        Ok(session) => session,
        Err(_) => {
            compose(&[
                "exec",
                "-T",
                "fittrackee",
                "ftcli",
                "users",
                "create",
                USERNAME,
                "--email",
                EMAIL,
                "--password",
                PASSWORD,
                "--tz",
                TIMEZONE,
            ])?;
            Session::login()?
        }
    };

    session.seed_equipment()?;
    allow_large_archives()?;
    let session = Session::login()?;

    if let Ok(existing) = credentials()
        && existing.base_url == base_url()
        && session.has_app(&existing.client_id)?
    {
        return Ok(existing);
    }

    let credentials = session.create_app()?;
    let path = state_file();
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir)?;
    }
    fs::write(&path, serde_json::to_string_pretty(&credentials)?)?;
    Ok(credentials)
}

/// Archives with more than 10 files are processed by the task queue. The default configuration
/// rejects those outright, so raise the limit to make the asynchronous path testable.
fn allow_large_archives() -> Result<()> {
    let output = Command::new("docker")
        .args([
            "compose",
            "exec",
            "-T",
            "fittrackee-db",
            "psql",
            "-U",
            "fittrackee",
        ])
        .args(["-d", "fittrackee", "-c"])
        .arg("UPDATE app_config SET file_limit_import = 50 WHERE file_limit_import < 50")
        .current_dir(compose_dir())
        .output()
        .context("could not run `docker compose`")?;
    if !output.status.success() {
        bail!("{}", String::from_utf8_lossy(&output.stderr));
    }
    // The server reads its configuration at start up.
    if String::from_utf8_lossy(&output.stdout).trim() != "UPDATE 0" {
        compose(&["restart", "fittrackee", "fittrackee-workers"])?;
        compose(&["up", "-d", "--wait"])?;
    }
    Ok(())
}

/// A first-party (web UI) session. FitTrackee only lets those register and authorize apps.
#[derive(Debug)]
pub struct Session {
    http: Client,
    cookie: String,
    csrf: String,
}

impl Session {
    pub fn login() -> Result<Self> {
        let http = Client::new();
        let response = http
            .post(format!("{}/api/auth/login", base_url()))
            .json(&json!({ "email": EMAIL, "password": PASSWORD }))
            .send()?
            .error_for_status()?;

        // The cookies are flagged `Secure` while the test instance is plain HTTP, so they are
        // forwarded by hand instead of going through a cookie jar.
        let cookies: HashMap<String, String> = response
            .headers()
            .get_all(reqwest::header::SET_COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .filter_map(|v| v.split(';').next()?.split_once('='))
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect();
        let csrf = cookies
            .get("csrf_access_token")
            .context("login returned no CSRF cookie")?
            .clone();
        let cookie = cookies
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join("; ");
        Ok(Self { http, cookie, csrf })
    }

    fn authed(&self, request: RequestBuilder) -> RequestBuilder {
        request
            .header(reqwest::header::COOKIE, &self.cookie)
            .header("X-CSRF-TOKEN", &self.csrf)
    }

    fn send(&self, request: RequestBuilder) -> Result<Value> {
        let response = self.authed(request).send()?;
        let status = response.status();
        let body = response.text()?;
        if !status.is_success() {
            bail!("FitTrackee answered {status}: {body}");
        }
        Ok(serde_json::from_str(&body)?)
    }

    pub fn get(&self, path: &str) -> Result<Value> {
        self.send(self.http.get(format!("{}/api/{path}", base_url())))
    }

    pub fn post(&self, path: &str, body: &Value) -> Result<Value> {
        self.send(
            self.http
                .post(format!("{}/api/{path}", base_url()))
                .json(body),
        )
    }

    pub fn delete(&self, path: &str) -> Result<()> {
        self.authed(self.http.delete(format!("{}/api/{path}", base_url())))
            .send()?
            .error_for_status()?;
        Ok(())
    }

    fn has_app(&self, client_id: &str) -> Result<bool> {
        let request = self
            .http
            .get(format!("{}/api/oauth/apps/{client_id}", base_url()));
        Ok(self.authed(request).send()?.status().is_success())
    }

    fn create_app(&self) -> Result<Credentials> {
        let body = self.post(
            "oauth/apps",
            &json!({
                "client_name": "FitTrackee Uploader (tests)",
                "client_uri": "https://github.com/ebrithiljonas/fittrackee-uploader",
                "redirect_uris": [redirect_uri()],
                "scope": SCOPES,
            }),
        )?;
        let client = &body["data"]["client"];
        let field = |name: &str| {
            client[name]
                .as_str()
                .map(str::to_owned)
                .with_context(|| format!("app response has no `{name}`"))
        };
        Ok(Credentials {
            base_url: base_url(),
            client_id: field("client_id")?,
            client_secret: field("client_secret")?,
        })
    }

    fn seed_equipment(&self) -> Result<()> {
        // (label, equipment type id, sports it is the default for)
        const EQUIPMENT: [(&str, u32, &[u32]); 5] = [
            ("Road Shoes", 1, &[5]),
            ("Trail Shoes", 1, &[8]),
            ("Gravel Bike", 2, &[1]),
            ("Heart Rate Strap", 10, &[]),
            ("Head Torch", 10, &[]),
        ];
        let existing = self.get("equipments")?;
        let existing: Vec<&str> = existing["data"]["equipments"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|e| e["label"].as_str())
            .collect();
        for (label, type_id, sports) in EQUIPMENT {
            if !existing.contains(&label) {
                self.post(
                    "equipments",
                    &json!({
                        "label": label,
                        "equipment_type_id": type_id,
                        "default_for_sport_ids": sports,
                    }),
                )?;
            }
        }
        Ok(())
    }

    /// Answers the consent screen for `authorize_url` and returns the URL FitTrackee would
    /// redirect the browser to.
    pub fn approve(&self, authorize_url: &str) -> Result<String> {
        let url = Url::parse(authorize_url)?;
        let mut form = Form::new().text("confirm", "true");
        for (key, value) in url.query_pairs() {
            form = form.text(key.into_owned(), value.into_owned());
        }
        let body = self.send(
            self.http
                .post(format!("{}/api/oauth/authorize", base_url()))
                .multipart(form),
        )?;
        body["redirect_url"]
            .as_str()
            .map(str::to_owned)
            .context("authorize response has no redirect URL")
    }

    /// Removes every workout of the test user, so uploads can be repeated from a clean slate.
    pub fn delete_all_workouts(&self) -> Result<usize> {
        let mut removed = 0;
        loop {
            let page = self.get("workouts?per_page=100")?;
            let ids: Vec<String> = page["data"]["workouts"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|w| w["id"].as_str().map(str::to_owned))
                .collect();
            if ids.is_empty() {
                return Ok(removed);
            }
            for id in ids {
                self.delete(&format!("workouts/{id}"))?;
                removed += 1;
            }
        }
    }
}
