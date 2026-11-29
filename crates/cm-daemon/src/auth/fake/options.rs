//! `GET /v1/auth/options`: whether sending a code needs a Turnstile token, answered as
//! servers of different ages would.

use super::FakeAccountServer;
use super::failure::Failure;
use super::http::Reply;
use crate::auth::wire::AuthOptions;

/// What the options endpoint answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FakeSignInOptions {
    /// `{"turnstile": …, "methods": …}` (`methods` as `set_web_sign_in_methods` says).
    /// Without Turnstile, codes are sent for an empty token.
    Turnstile(bool),
    /// A server from before the switch: no such path (404), and Turnstile is required.
    Missing,
    /// A broken answer that isn't the expected JSON; Turnstile is required.
    Malformed,
}

impl FakeSignInOptions {
    /// Whether `POST /v1/auth/code` needs a token that passed.
    pub(super) fn is_turnstile_required(self) -> bool {
        self != Self::Turnstile(false)
    }
}

impl FakeAccountServer {
    /// What `GET /v1/auth/options` answers and whether codes need Turnstile; at first
    /// `Turnstile(true)`.
    pub fn set_sign_in_options(&self, options: FakeSignInOptions) {
        self.lock().sign_in_options = options;
    }
}

pub(super) fn answer(
    options: FakeSignInOptions,
    methods: Option<cm_proto::SignInMethods>,
) -> Result<Reply, Failure> {
    match options {
        FakeSignInOptions::Turnstile(turnstile) => Reply::json(&AuthOptions { turnstile, methods }),
        FakeSignInOptions::Missing => Err(Failure::not_found()),
        FakeSignInOptions::Malformed => Ok(Reply::Text("turnstile: off")),
    }
}
