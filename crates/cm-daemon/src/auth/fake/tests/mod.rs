//! The fake server driven over real HTTP, the way the daemon talks to the real one.

mod accounts;
mod auth;
mod claude_versions;
mod mailbox_proxies;
mod mailbox_renewals;
mod monitoring;
mod seat_plans;
mod service;

use reqwest::header::HeaderMap;
use reqwest::{Method, StatusCode};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use url::Url;

use super::{FakeAccountServer, TURNSTILE_TOKEN};
use crate::auth::wire::AuthResult;

const DEVICE: &str = "6f1c1c0e-6d5e-4b8f-9d61-0d8f3c1e2a10";

/// A client of the fake; it sends the headers the daemon sends.
#[derive(Clone)]
struct Client {
    http: reqwest::Client,
    base: Url,
    token: Option<String>,
    device: Option<&'static str>,
}

struct Answer {
    status: StatusCode,
    headers: HeaderMap,
    body: Vec<u8>,
}

impl Answer {
    fn json<T: DeserializeOwned>(&self) -> T {
        serde_json::from_slice(&self.body).unwrap_or_else(|error| {
            panic!(
                "{} is not the expected JSON ({error}): {}",
                self.status,
                String::from_utf8_lossy(&self.body)
            )
        })
    }

    /// The error code, after checking the body is an error body.
    fn code(&self) -> String {
        let body: Value = self.json();
        body["error"]["code"]
            .as_str()
            .unwrap_or_else(|| panic!("not an error: {body}"))
            .to_owned()
    }

    fn params(&self) -> Value {
        self.json::<Value>()["error"]["params"].clone()
    }

    #[track_caller]
    fn fails(&self, status: u16, code: &str) {
        assert_eq!(
            (self.status.as_u16(), self.code().as_str()),
            (status, code),
            "{}",
            String::from_utf8_lossy(&self.body)
        );
    }

    #[track_caller]
    fn ok<T: DeserializeOwned>(&self) -> T {
        assert!(
            self.status.is_success(),
            "{}: {}",
            self.status,
            String::from_utf8_lossy(&self.body)
        );
        self.json()
    }
}

impl Client {
    fn new(server: &FakeAccountServer) -> Self {
        Self {
            http: reqwest::Client::builder().no_proxy().build().unwrap(),
            base: server.url(),
            token: None,
            device: Some(DEVICE),
        }
    }

    fn signed_in(&self, auth: &AuthResult) -> Self {
        Self {
            token: Some(auth.access_token.clone()),
            ..self.clone()
        }
    }

    async fn try_send(
        &self,
        method: Method,
        path: &str,
        body: Option<(&str, Vec<u8>)>,
    ) -> reqwest::Result<Answer> {
        let mut request = self
            .http
            .request(method, self.base.join(path).unwrap())
            .header("x-cm-platform", "macos")
            .header("x-cm-app-version", "0.1.0")
            .header("accept-language", "en");
        if let Some(device) = self.device {
            request = request.header("x-cm-device", device);
        }
        if let Some(token) = &self.token {
            request = request.bearer_auth(token);
        }
        if let Some((content_type, bytes)) = body {
            request = request.header("content-type", content_type).body(bytes);
        }
        let response = request.send().await?;
        Ok(Answer {
            status: response.status(),
            headers: response.headers().clone(),
            body: response.bytes().await?.to_vec(),
        })
    }

    async fn send(&self, method: Method, path: &str, body: Option<Value>) -> Answer {
        let body = body.map(|body| ("application/json", serde_json::to_vec(&body).unwrap()));
        self.try_send(method, path, body).await.unwrap()
    }

    async fn get(&self, path: &str) -> Answer {
        self.send(Method::GET, path, None).await
    }

    async fn post(&self, path: &str, body: Value) -> Answer {
        self.send(Method::POST, path, Some(body)).await
    }

    async fn patch(&self, path: &str, body: Value) -> Answer {
        self.send(Method::PATCH, path, Some(body)).await
    }

    async fn delete(&self, path: &str) -> Answer {
        self.send(Method::DELETE, path, None).await
    }
}

fn device() -> Value {
    json!({"id": DEVICE, "name": "Test Mac", "os": "macos", "appVersion": "0.1.0"})
}

async fn send_code(client: &Client, email: &str, purpose: &str) -> Answer {
    client
        .post(
            "/v1/auth/code",
            json!({"email": email, "purpose": purpose, "turnstileToken": TURNSTILE_TOKEN}),
        )
        .await
}

/// Logs in a user `create_user` made.
async fn log_in(server: &FakeAccountServer, client: &Client, email: &str) -> AuthResult {
    assert_eq!(send_code(client, email, "login").await.status, 204);
    let code = server.code_for(email).unwrap();
    client
        .post(
            "/v1/auth/login",
            json!({"email": email, "code": code, "device": device()}),
        )
        .await
        .ok()
}

/// A server with a user, logged in.
async fn signed_in() -> (FakeAccountServer, Client, AuthResult) {
    let server = FakeAccountServer::start().await;
    let client = Client::new(&server);
    server.create_user("zoe@example.com");
    let auth = log_in(&server, &client, "zoe@example.com").await;
    let client = client.signed_in(&auth);
    (server, client, auth)
}

fn account_id(index: u8) -> String {
    format!("00000000-0000-4000-8000-0000000000{index:02x}")
}
