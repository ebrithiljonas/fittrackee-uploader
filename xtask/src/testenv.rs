//! Controls the throwaway FitTrackee instance in `testing/fittrackee`.
//!
//! The instance is seeded with one user and some equipment.

use std::{collections::HashMap, path::PathBuf, process::Command};

use anyhow::{Context, Result, bail};
use reqwest::blocking::{Client, RequestBuilder};
use serde_json::{Value, json};

use crate::workspace_root;

pub const USERNAME: &str = "uploader";
pub const EMAIL: &str = "uploader@example.test";
pub const PASSWORD: &str = "uploader-test-password";
/// Deliberately far from UTC, so that time zone mistakes show up in tests.
pub const TIMEZONE: &str = "America/New_York";

const DEFAULT_PORT: u16 = 5055;

pub fn base_url() -> String {
    let port = std::env::var("FTU_TEST_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(DEFAULT_PORT);
    format!("http://127.0.0.1:{port}")
}

fn compose_dir() -> PathBuf {
    workspace_root().join("testing/fittrackee")
}

/// `docker compose` for the test instance. Another FitTrackee version, chosen with
/// `FTU_TEST_VERSION`, gets a project of its own: a database cannot be shared between versions.
fn compose_command() -> Command {
    let mut command = Command::new("docker");
    command.arg("compose").current_dir(compose_dir());
    if let Ok(version) = std::env::var("FTU_TEST_VERSION")
        && !version.is_empty()
    {
        command.args(["--project-name", &project_name(&version)]);
    }
    command
}

/// Project names allow only lowercase letters, digits, dashes and underscores.
fn project_name(version: &str) -> String {
    let safe: String = version
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    format!("ftu-testing-{safe}")
}

fn compose(args: &[&str]) -> Result<()> {
    let status = compose_command()
        .args(args)
        .status()
        .context("could not run `docker compose`")?;
    if !status.success() {
        bail!("`docker compose {}` failed", args.join(" "));
    }
    Ok(())
}

pub fn up() -> Result<()> {
    compose(&["up", "-d", "--wait"])?;
    seed()
}

pub fn down(remove_data: bool) -> Result<()> {
    if remove_data {
        compose(&["down", "--volumes"])
    } else {
        compose(&["down"])
    }
}

/// Creates the test user and equipment. Safe to run repeatedly.
pub fn seed() -> Result<()> {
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
    allow_large_archives()
}

/// Archives with more than 10 files are processed by the task queue. The default configuration
/// rejects those outright, so raise the limit to make the asynchronous path testable.
fn allow_large_archives() -> Result<()> {
    let output = compose_command()
        .args(["exec", "-T", "fittrackee-db", "psql", "-U", "fittrackee"])
        .args(["-d", "fittrackee", "-c"])
        .arg("UPDATE app_config SET file_limit_import = 50 WHERE file_limit_import < 50")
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

/// A web session of the test user, to prepare and inspect the instance.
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
