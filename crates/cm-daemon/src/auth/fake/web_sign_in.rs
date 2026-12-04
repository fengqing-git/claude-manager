//! Signing in in the browser: `GET /auth/app`, which a real server answers with GitHub,
//! Google or a passkey prompt, sends the browser straight back to the app's loopback with a
//! one-time code (or what the test asked for); `POST /v1/auth/app/token` exchanges it.

use std::collections::HashMap;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use cm_proto::SignInMethods;
use jiff::{SignedDuration, Timestamp};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use url::Url;
use uuid::Uuid;

use super::FakeAccountServer;
use super::failure::Failure;
use super::http::{Call, Reply};
use super::random;
use super::session;
use super::state::{State, User, later, normalize_email};
use crate::auth::wire::{AuthResult, Device};

const CODE_TTL: SignedDuration = SignedDuration::from_mins(10);
const LANGUAGES: [&str; 4] = ["zh-TW", "zh-CN", "en", "ja"];

/// What the browser comes back with after `/auth/app`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FakeWebSignIn {
    /// Signed in as this person, who is registered on the way if new (or the server's
    /// `account_banned` for a banned one).
    As(String),
    /// The server's error code, such as `access_denied`.
    Fails(String),
    /// A good code, under someone else's state.
    WrongState,
    /// Nothing: the person never finishes in the browser.
    Stays,
}

/// The browser's side of the fake: what it does next, and the codes it handed out.
pub(super) struct WebSignIns {
    /// `None` acts as a server from before signing in in the browser.
    pub(super) methods: Option<SignInMethods>,
    pub(super) next: FakeWebSignIn,
    codes: HashMap<String, AppCode>,
}

impl Default for WebSignIns {
    fn default() -> Self {
        Self {
            methods: Some(SignInMethods {
                github: true,
                google: true,
                passkey: true,
            }),
            next: FakeWebSignIn::Stays,
            codes: HashMap::new(),
        }
    }
}

struct AppCode {
    user_id: String,
    challenge: String,
    issued_at: Timestamp,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TokenRequest {
    code: String,
    verifier: String,
    device: Device,
}

impl FakeAccountServer {
    /// What the browser comes back with from now on; at first it never comes back.
    pub fn set_web_sign_in(&self, next: FakeWebSignIn) {
        self.lock().web.next = next;
    }

    /// What `/v1/auth/options` offers; `None` leaves `methods` out, as an older server does,
    /// and `/auth/app` doesn't exist.
    pub fn set_web_sign_in_methods(&self, methods: Option<SignInMethods>) {
        self.lock().web.methods = methods;
    }

    /// Codes handed out to the browser and not yet exchanged.
    pub fn web_sign_in_codes(&self) -> usize {
        self.lock().web.codes.len()
    }
}

/// `GET /auth/app?method&challenge&state&redirect&lang`.
pub(super) fn start(state: &mut State, call: &Call) -> Result<Reply, Failure> {
    let methods = state.web.methods.ok_or_else(Failure::not_found)?;
    let method = call.query("method").unwrap_or_default();
    let is_offered = match method.as_str() {
        "github" => methods.github,
        "google" => methods.google,
        "passkey" => methods.passkey,
        _ => false,
    };
    if !is_offered {
        return Err(Failure::invalid("method is not offered"));
    }
    let challenge = call
        .query("challenge")
        .filter(|challenge| is_secret_text(challenge))
        .ok_or_else(|| Failure::invalid("challenge must be 43 base64url characters"))?;
    let browser_state = call
        .query("state")
        .filter(|browser_state| is_secret_text(browser_state))
        .ok_or_else(|| Failure::invalid("state must be 43 base64url characters"))?;
    let redirect = call
        .query("redirect")
        .and_then(|redirect| loopback(&redirect))
        .ok_or_else(|| Failure::invalid("redirect must be http://127.0.0.1:<port>/callback"))?;
    if !call
        .query("lang")
        .is_some_and(|lang| LANGUAGES.contains(&lang.as_str()))
    {
        return Err(Failure::invalid("lang is not one of the app's languages"));
    }
    let back = |pairs: &[(&str, &str)]| {
        let mut url = redirect.clone();
        url.query_pairs_mut().extend_pairs(pairs);
        Ok(Reply::Redirect(url.into()))
    };
    match state.web.next.clone() {
        FakeWebSignIn::As(email) => {
            let user_id = user_for(state, &email);
            if state.user(&user_id).is_some_and(|user| user.banned) {
                return back(&[("error", "account_banned"), ("state", &browser_state)]);
            }
            let code = hand_out(state, user_id, challenge);
            back(&[("code", &code), ("state", &browser_state)])
        }
        FakeWebSignIn::Fails(error) => back(&[("error", &error), ("state", &browser_state)]),
        FakeWebSignIn::WrongState => {
            let Some(user_id) = state.users.first().map(|user| user.id.clone()) else {
                return Err(Failure::internal("the fake has nobody to sign in"));
            };
            let code = hand_out(state, user_id, challenge);
            back(&[("code", &code), ("state", &random::token(""))])
        }
        FakeWebSignIn::Stays => Ok(Reply::Html {
            body: "<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">\
                   <title>Sign in</title></head><body><p>Signing in…</p></body></html>\n"
                .to_owned(),
            policy: "default-src 'none'".to_owned(),
        }),
    }
}

/// `POST /v1/auth/app/token`: each code works once, for 10 minutes, with its verifier.
pub(super) fn token(state: &mut State, call: &Call) -> Result<AuthResult, Failure> {
    let request: TokenRequest = call.json()?;
    session::check_device(&request.device)?;
    let invalid = || Failure::plain("invalid_code");
    let code = state.web.codes.remove(&request.code).ok_or_else(invalid)?;
    let is_fresh = later(code.issued_at, CODE_TTL) > state.now();
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(request.verifier.as_bytes()));
    if !is_fresh || challenge != code.challenge {
        return Err(invalid());
    }
    if state.user(&code.user_id).is_none_or(|user| user.banned) {
        return Err(Failure::new("user_banned", "the user is banned"));
    }
    Ok(session::start_session(
        state,
        &code.user_id,
        &request.device.id,
    ))
}

fn hand_out(state: &mut State, user_id: String, challenge: String) -> String {
    let code = random::token("cmc_");
    let issued_at = state.now();
    state.web.codes.insert(
        code.clone(),
        AppCode {
            user_id,
            challenge,
            issued_at,
        },
    );
    code
}

/// The person with `email`, registered now if new.
fn user_for(state: &mut State, email: &str) -> String {
    let email = normalize_email(email);
    if let Some(id) = state.user_id_by_email(&email) {
        return id;
    }
    let id = Uuid::new_v4().to_string();
    state.users.push(User {
        id: id.clone(),
        username: session::default_username(&email),
        email,
        avatar_id: None,
        banned: false,
        team_browser: false,
        accounts: Vec::new(),
    });
    id
}

/// 32 random bytes as the app writes them: base64url, no padding.
fn is_secret_text(text: &str) -> bool {
    text.len() == 43
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

fn loopback(redirect: &str) -> Option<Url> {
    let url = Url::parse(redirect).ok()?;
    let is_loopback = url.scheme() == "http"
        && url.host_str() == Some("127.0.0.1")
        && url.port().is_some()
        && url.path() == "/callback"
        && url.query().is_none()
        && url.fragment().is_none()
        && url.username().is_empty()
        && url.password().is_none();
    is_loopback.then_some(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_apps_loopback_is_a_redirect() {
        assert!(loopback("http://127.0.0.1:5123/callback").is_some());
        for bad in [
            "http://localhost:5123/callback",
            "https://127.0.0.1:5123/callback",
            "http://127.0.0.1/callback",
            "http://127.0.0.1:5123/other",
            "http://127.0.0.1:5123/callback?x=1",
            "http://user@127.0.0.1:5123/callback",
            "http://evil.example/callback",
        ] {
            assert!(loopback(bad).is_none(), "{bad}");
        }
        assert!(is_secret_text(&random::token("")));
        assert!(!is_secret_text("short"));
    }
}
