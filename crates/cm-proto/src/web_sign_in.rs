//! Signing in in the system browser (GitHub, Google, a passkey) and the passkeys and linked
//! accounts of whoever is signed in: the `auth.startWebSignIn` family. The browser comes back
//! to the daemon, which finishes signing in as an email code does.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// The ways of signing in in the browser the account server offers, as `auth.signInOptions`
/// says. All off when the server didn't say (an older server, no answer).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SignInMethods {
    #[serde(default)]
    pub github: bool,
    #[serde(default)]
    pub google: bool,
    #[serde(default)]
    pub passkey: bool,
}

impl SignInMethods {
    pub fn offers(self, method: WebSignInMethod) -> bool {
        match method {
            WebSignInMethod::Github => self.github,
            WebSignInMethod::Google => self.google,
            WebSignInMethod::Passkey => self.passkey,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum WebSignInMethod {
    Github,
    Google,
    Passkey,
}

impl WebSignInMethod {
    /// As the server's `/auth/app?method=` names it.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Github => "github",
            Self::Google => "google",
            Self::Passkey => "passkey",
        }
    }
}

/// Parameters of `auth.startWebSignIn`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StartWebSignIn {
    pub method: WebSignInMethod,
}

/// A page for the system browser: where a sign-in starts, or where a passkey is added.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BrowserLink {
    pub url: String,
}

/// A sign-in in the browser, in `AuthStatus` while it waits and after it failed. It goes away
/// once someone signs in, and with `auth.cancelWebSignIn`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct WebSignIn {
    pub method: WebSignInMethod,
    pub state: WebSignInState,
    /// Why it failed; only with `failed`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub problem: Option<WebSignInProblem>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum WebSignInState {
    /// The browser hasn't come back yet.
    Waiting,
    Failed,
}

/// Why a sign-in in the browser failed. The first five are the server's own words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum WebSignInProblem {
    /// Cancelled at GitHub, Google or the passkey prompt.
    AccessDenied,
    /// The GitHub or Google account has no verified email address.
    NoVerifiedEmail,
    AccountBanned,
    /// The sign-in took too long at the server.
    Expired,
    ServerError,
    /// The server refused the code the browser brought back.
    InvalidCode,
    /// The browser didn't come back within 10 minutes.
    TimedOut,
    ServerUnreachable,
    /// The sign-in couldn't be kept in the keychain.
    NotSaved,
}

impl WebSignInProblem {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AccessDenied => "access_denied",
            Self::NoVerifiedEmail => "no_verified_email",
            Self::AccountBanned => "account_banned",
            Self::Expired => "expired",
            Self::ServerError => "server_error",
            Self::InvalidCode => "invalid_code",
            Self::TimedOut => "timed_out",
            Self::ServerUnreachable => "server_unreachable",
            Self::NotSaved => "not_saved",
        }
    }
}

/// One of the signed-in person's passkeys, as `auth.passkeys` lists them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Passkey {
    pub id: String,
    pub name: String,
    pub created_at: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub last_used_at: Option<Timestamp>,
}

/// Parameters of `auth.removePasskey`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PasskeyTarget {
    pub id: String,
}

/// A GitHub or Google account the person signed in with, as `auth.identities` lists them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct LinkedIdentity {
    pub provider: IdentityProvider,
    pub email: String,
    pub created_at: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum IdentityProvider {
    Github,
    Google,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn problems_travel_as_the_servers_codes() {
        for problem in [
            WebSignInProblem::AccessDenied,
            WebSignInProblem::NoVerifiedEmail,
            WebSignInProblem::AccountBanned,
            WebSignInProblem::Expired,
            WebSignInProblem::ServerError,
            WebSignInProblem::InvalidCode,
            WebSignInProblem::TimedOut,
            WebSignInProblem::ServerUnreachable,
            WebSignInProblem::NotSaved,
        ] {
            assert_eq!(
                serde_json::to_value(problem).unwrap(),
                serde_json::Value::from(problem.as_str())
            );
        }
        let status = WebSignIn {
            method: WebSignInMethod::Github,
            state: WebSignInState::Waiting,
            problem: None,
        };
        assert_eq!(
            serde_json::to_value(status).unwrap(),
            serde_json::json!({"method": "github", "state": "waiting"})
        );
    }

    #[test]
    fn methods_left_out_are_off() {
        let methods: SignInMethods = serde_json::from_str(r#"{"github":true}"#).unwrap();
        assert!(methods.offers(WebSignInMethod::Github));
        assert!(!methods.offers(WebSignInMethod::Google));
        assert!(!methods.offers(WebSignInMethod::Passkey));
    }
}
