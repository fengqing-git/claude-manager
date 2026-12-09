//! Signing in and the profile: the `auth.*` and `profile.*` methods. The daemon talks to the Claude Manager server on the clients' behalf;
//! clients never see the session's tokens.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::web_sign_in::{SignInMethods, WebSignIn};

/// Whether the app may be used, and by whom.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AuthStatus {
    pub state: AuthState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub user: Option<AuthUser>,
    /// Since when the server could not be reached, while it can't.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub offline_since: Option<Timestamp>,
    pub server: ServerInfo,
    #[serde(default)]
    pub announcements: Vec<Announcement>,
    /// A sign-in in the browser that waits for the browser or failed; only while signed out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub web_sign_in: Option<WebSignIn>,
    /// The server ended the last sign-in on its own (not signing out here); kept until someone
    /// signs in again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub ended: Option<SignInEnded>,
}

/// Why the server ended this computer's sign-in, and what went with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SignInEnded {
    pub reason: SignInEndReason,
    /// The phones paired with this computer then: their pairings ended with the sign-in, so
    /// each has to be added again in Settings › Phones.
    pub phones: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum SignInEndReason {
    /// A refresh token the server had already replaced came back (`refresh_reuse`), as when
    /// the answer to a renewal was lost around sleep.
    RefreshReuse,
    /// An administrator ended it (`admin`).
    Admin,
    /// This computer was removed from the member's devices (`removed`).
    Removed,
    /// The member account is suspended (`user_banned`).
    Banned,
    /// The sign-in ran out or the server no longer knows it (`unauthorized`).
    Expired,
    /// The server said no reason this version knows.
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum AuthState {
    /// Nobody is signed in: only signing in or registering is possible.
    SignedOut,
    /// Signed in. Stays so while the server can't be reached, for as long as that lasts.
    SignedIn,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AuthUser {
    pub id: String,
    pub email: String,
    pub username: String,
    /// The avatar as a `data:` URL the daemon keeps, at most 256 KB.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub avatar: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ServerInfo {
    pub url: String,
    /// The page with the Cloudflare Turnstile widget, embedded by the sign-in screens.
    pub turnstile_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Announcement {
    pub id: String,
    pub level: AnnouncementLevel,
    pub title: String,
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub starts_at: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub ends_at: Option<Timestamp>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum AnnouncementLevel {
    Info,
    Warning,
}

/// What the sign-in screens need, as the account server says: the result of
/// `auth.signInOptions`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SignInOptions {
    /// Whether sending a code needs a Turnstile token. `true` whenever the server could not
    /// say otherwise (an older server, a broken answer, no answer), the safe default.
    pub turnstile: bool,
    /// Signing in in the browser; all off whenever the server could not say.
    #[serde(default)]
    pub methods: SignInMethods,
}

/// Parameters of `auth.sendCode`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SendAuthCode {
    pub email: String,
    pub purpose: AuthPurpose,
    /// Empty when `auth.signInOptions` says no Turnstile is needed; the server decides.
    pub turnstile_token: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum AuthPurpose {
    Register,
    Login,
}

/// Parameters of `auth.register`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct RegisterAccount {
    pub email: String,
    pub code: String,
}

/// Parameters of `auth.login`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SignIn {
    pub email: String,
    pub code: String,
}

/// Parameters of `profile.update`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct UpdateProfile {
    pub username: String,
}

/// Parameters of `profile.setAvatar`: the picture the person chose, as it was read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SetAvatar {
    /// Base64 of a PNG, JPEG or WebP file of at most 5 MB.
    pub image: String,
    pub mime: String,
}
