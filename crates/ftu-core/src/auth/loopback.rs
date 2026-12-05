//! A one-shot HTTP listener on the loopback interface that receives the redirect after the user
//! has answered the consent screen.

use std::{net::Ipv4Addr, time::Duration};

use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    task::JoinSet,
};
use url::Url;

use super::AuthError;

const MAX_REQUEST: usize = 16 * 1024;
const READ_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_CONNECTIONS: usize = 16;

#[derive(Debug)]
pub struct CallbackListener {
    listener: TcpListener,
}

impl CallbackListener {
    pub async fn bind(port: u16) -> Result<Self, AuthError> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
            .await
            .map_err(|source| AuthError::Bind { port, source })?;
        Ok(Self { listener })
    }

    pub fn port(&self) -> u16 {
        self.listener.local_addr().map_or(0, |a| a.port())
    }

    /// Waits for the redirect carrying `state` and returns the authorization code. Anything else
    /// arriving on the port is answered and ignored, so a stray request cannot end the flow.
    pub async fn wait(self, state: &str, timeout: Duration) -> Result<String, AuthError> {
        tokio::time::timeout(timeout, self.serve(state))
            .await
            .unwrap_or(Err(AuthError::TimedOut))
    }

    async fn serve(self, state: &str) -> Result<String, AuthError> {
        // Browsers open spare connections without sending anything, so each is handled on its
        // own instead of blocking the next.
        let mut connections = JoinSet::new();
        loop {
            tokio::select! {
                accepted = self.listener.accept(), if connections.len() < MAX_CONNECTIONS => {
                    match accepted {
                        Ok((stream, _)) => {
                            connections.spawn(handle(stream, state.to_owned()));
                        }
                        Err(error) => {
                            tracing::debug!(%error, "could not accept a connection");
                            tokio::time::sleep(Duration::from_millis(100)).await;
                        }
                    }
                }
                Some(finished) = connections.join_next() => {
                    if let Ok(Some(result)) = finished {
                        return result;
                    }
                }
            }
        }
    }
}

/// Returns `Some` once the connection carried the answer to our authorization request.
async fn handle(mut stream: TcpStream, state: String) -> Option<Result<String, AuthError>> {
    let target = tokio::time::timeout(READ_TIMEOUT, request_target(&mut stream))
        .await
        .ok()??;
    let outcome = interpret(&target, &state);
    let (status, message) = match &outcome {
        Some(Ok(_)) => (
            "200 OK",
            "FitTrackee Uploader is connected. You can close this window.",
        ),
        Some(Err(_)) => (
            "200 OK",
            "Authorization was not granted. You can close this window.",
        ),
        None => ("404 Not Found", "Not found."),
    };
    let body = format!(
        "<!doctype html><meta charset=\"utf-8\"><title>FitTrackee Uploader</title>\
         <body style=\"font-family:sans-serif;text-align:center;margin-top:20vh\"><p>{message}</p>"
    );
    let response = format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\n\
         Content-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    // The browser page is a courtesy; failing to deliver it does not change the outcome.
    let _ = stream.write_all(response.as_bytes()).await;
    let _ = stream.shutdown().await;
    outcome
}

/// Reads the request head and returns the target of a `GET`.
async fn request_target(stream: &mut TcpStream) -> Option<String> {
    let mut head = Vec::new();
    let mut chunk = [0; 1024];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        let read = stream.read(&mut chunk).await.ok()?;
        if read == 0 || head.len() + read > MAX_REQUEST {
            return None;
        }
        head.extend_from_slice(&chunk[..read]);
    }
    let line = head.split(|b| *b == b'\r').next()?;
    let mut parts = std::str::from_utf8(line).ok()?.split(' ');
    (parts.next()? == "GET").then(|| parts.next().map(str::to_owned))?
}

fn interpret(target: &str, state: &str) -> Option<Result<String, AuthError>> {
    let url = Url::parse("http://127.0.0.1").ok()?.join(target).ok()?;
    if url.path() != "/callback" {
        return None;
    }
    let value = |name: &str| {
        url.query_pairs()
            .find(|(key, _)| key == name)
            .map(|(_, v)| v.into_owned())
    };
    if value("state").as_deref() != Some(state) {
        return None;
    }
    if let Some(code) = value("code") {
        return Some(Ok(code));
    }
    value("error").map(|error| {
        Err(if error == "access_denied" {
            AuthError::Denied
        } else {
            AuthError::Protocol(value("error_description").unwrap_or(error))
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn get(port: u16, target: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let request = format!("GET {target} HTTP/1.1\r\nHost: x\r\n\r\n");
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).await.unwrap();
        response
    }

    #[tokio::test]
    async fn ignores_strangers_and_returns_the_code() {
        let listener = CallbackListener::bind(0).await.unwrap();
        let port = listener.port();
        let waiting = tokio::spawn(listener.wait("good", Duration::from_secs(5)));

        // An idle connection must not block the real one.
        let _idle = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        assert!(get(port, "/favicon.ico").await.starts_with("HTTP/1.1 404"));
        assert!(
            get(port, "/callback?code=evil&state=bad")
                .await
                .starts_with("HTTP/1.1 404")
        );
        assert!(
            get(port, "/callback?code=a%2Fb&state=good")
                .await
                .contains("connected")
        );
        assert_eq!(waiting.await.unwrap().unwrap(), "a/b");
    }

    #[tokio::test]
    async fn reports_refusal_and_timeout() {
        let listener = CallbackListener::bind(0).await.unwrap();
        let port = listener.port();
        let waiting = tokio::spawn(listener.wait("s", Duration::from_secs(5)));
        get(port, "/callback?error=access_denied&state=s").await;
        assert!(matches!(waiting.await.unwrap(), Err(AuthError::Denied)));

        let listener = CallbackListener::bind(0).await.unwrap();
        let result = listener.wait("s", Duration::from_millis(20)).await;
        assert!(matches!(result, Err(AuthError::TimedOut)));
    }
}
