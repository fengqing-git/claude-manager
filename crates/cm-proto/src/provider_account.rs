//! An account's agent where it has no messages of its own, as Codex has: whether it is installed,
//! who is signed in, its models and its quota. No message here carries a key back, and the address
//! of a sign-in page is in none of them.

use std::fmt;

use cm_chat_proto::ModelChoice;
use cm_model::{InstanceId, Provider, is_service_url};
use jiff::Timestamp;
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::error::ApiError;

/// The longest key taken, in characters.
pub const MAX_PROVIDER_KEY_CHARS: usize = 512;

/// One of an account's agents as last seen; part of `InstanceStatus`, and kept while Linux is
/// stopped. Claude's and Codex's are not among them (`InstanceStatus.engines`,
/// `InstanceStatus.codex`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ProviderStatus {
    pub provider: Provider,
    pub setup: ProviderSetup,
    /// The release in the account's Linux; absent until it was first read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub version: Option<String>,
    pub sign_in: ProviderSignIn,
    /// A sign-in under way, or the last one that failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub signing_in: Option<ProviderSigningIn>,
    /// Why nobody can work with it now, though it is installed and somebody is signed in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub problem: Option<ProviderProblem>,
    /// How many of its conversations run at once, where that is limited apart from the others'.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub chat_limit: Option<ProviderChatLimit>,
}

impl ProviderStatus {
    /// What is said of `provider` before anybody looked.
    pub fn unread(provider: Provider) -> Self {
        Self {
            provider,
            setup: ProviderSetup::Waiting,
            version: None,
            sign_in: ProviderSignIn::Unread,
            signing_in: None,
            problem: None,
            chat_limit: None,
        }
    }
}

/// How far it is in the account's Linux.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ProviderSetup {
    /// It is installed at the next start of Linux, or once what comes before it is done.
    Waiting,
    Installing {
        /// Of the download; absent while it is not known.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        percent: Option<u8>,
    },
    Ready,
    Failed {
        error: ApiError,
    },
    #[serde(other)]
    Unknown,
}

/// Who is signed in to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ProviderSignIn {
    /// Not read yet.
    Unread,
    SignedOut,
    /// A key is kept in the account's Linux. That says nothing of whether the service takes it.
    ApiKey {
        /// Whose address it goes to, where that is not the provider's own: the host alone, and
        /// its port where it names one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        host: Option<String>,
    },
    Account {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        email: Option<String>,
        /// The plan in the provider's own word.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        plan: Option<String>,
    },
    /// The account came from a copy, which no sign-in is ever part of. The daemon notes it when it
    /// takes the copy in: Linux cannot tell.
    LeftBehind,
    /// The account's sign-in is over: somebody has to sign in again.
    Ended {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        email: Option<String>,
    },
    #[serde(other)]
    Unknown,
}

/// A sign-in under way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ProviderSigningIn {
    pub way: ProviderSignInKind,
    pub step: ProviderSignInStep,
    pub started_at: Timestamp,
}

/// [`ProviderSignInWay`] without what it carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ProviderSignInKind {
    ApiKey,
    Browser,
    Code,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ProviderSignInStep {
    /// Linux starts, the program starts, or the account's browser is installed first.
    Starting {
        is_preparing_browser: bool,
    },
    /// The page is open in the account's own browser; with [`ProviderSignInKind::Code`] it shows
    /// a code, which the person hands in here.
    Waiting,
    /// The code is on its way to the provider.
    Checking,
    Failed {
        error: ApiError,
    },
    #[serde(other)]
    Unknown,
}

/// What keeps everybody from working with it until the person does something. `words` are the
/// provider's own, without any key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ProviderProblem {
    /// The provider switched it off for whoever is signed in. Nothing goes to it until the person
    /// says so.
    Suspended {
        words: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        appeal_page: Option<String>,
        at: Timestamp,
    },
    /// Over with another key, or once a turn goes through.
    KeyRefused { words: String, at: Timestamp },
    /// Its own settings file cannot be read.
    SettingsBroken {
        file: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        words: Option<String>,
    },
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ProviderChatLimit {
    pub limit: u32,
    /// Where nobody chose.
    pub usual: u32,
}

/// `provider.models`: what the account's agent offers, as last read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ProviderModels {
    pub instance: InstanceId,
    pub provider: Provider,
    /// In the provider's order; empty before the first reading.
    pub models: Vec<ModelChoice>,
    /// The model it picks when a conversation names none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub default_model: Option<String>,
    /// Absent before the first reading.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub read_at: Option<Timestamp>,
}

/// The usage limits of whoever is signed in, as the provider last said; part of `InstanceQuota`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ProviderQuota {
    pub provider: Provider,
    pub groups: Vec<ProviderQuotaGroup>,
    /// The plan in the provider's own word.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub plan: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub read_at: Option<Timestamp>,
}

/// Models that share their limits.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ProviderQuotaGroup {
    /// Such as `gemini`; empty where the provider has one set of limits for all its models.
    pub id: String,
    /// The provider's own name for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub name: Option<String>,
    pub windows: Vec<ProviderQuotaWindow>,
    /// Nothing more goes to these models until a window starts afresh.
    pub is_reached: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ProviderQuotaWindow {
    pub kind: QuotaWindowKind,
    /// Share used, 0–100; a reached limit reads as 100.
    pub percent: u8,
    /// When the window starts afresh, if the reading said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub resets_at: Option<Timestamp>,
    /// How long the window is, if the reading said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub minutes: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum QuotaWindowKind {
    FiveHour,
    Weekly,
    #[serde(other)]
    Other,
}

/// Names one of an account's agents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProviderTarget {
    /// Id, name, slot number or `claudeN`.
    pub instance: String,
    pub provider: Provider,
}

/// `provider.signIn`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SignInToProvider {
    /// Id, name, slot number or `claudeN`.
    pub instance: String,
    pub provider: Provider,
    pub way: ProviderSignInWay,
}

#[derive(Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum ProviderSignInWay {
    ApiKey {
        key: ProviderKey,
        /// Where requests go instead of to the provider itself: `https://`, or `http://` to this
        /// computer.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        base_url: Option<String>,
    },
    /// On the provider's page in the account's own browser, which goes back by itself.
    Browser,
    /// The same page, which shows a code to bring back.
    Code,
}

impl ProviderSignInWay {
    pub fn kind(&self) -> ProviderSignInKind {
        match self {
            Self::ApiKey { .. } => ProviderSignInKind::ApiKey,
            Self::Browser => ProviderSignInKind::Browser,
            Self::Code => ProviderSignInKind::Code,
        }
    }

    /// As it is used, without what a paste leaves around it; `invalid_request` with the `field`
    /// that cannot be used. An address left empty is the provider's own.
    pub fn checked(self) -> Result<Self, ApiError> {
        let Self::ApiKey { key, base_url } = self else {
            return Ok(self);
        };
        let trimmed = key.expose().trim();
        let is_key = (1..=MAX_PROVIDER_KEY_CHARS).contains(&trimmed.len())
            && trimmed.bytes().all(|byte| byte.is_ascii_graphic());
        if !is_key {
            return Err(refused("key"));
        }
        let key = ProviderKey::new(trimmed);
        let base_url = base_url
            .map(|url| url.trim().to_owned())
            .filter(|url| !url.is_empty());
        if let Some(url) = &base_url
            && !is_service_url(url, "https", "http")
        {
            return Err(refused("baseUrl"));
        }
        let base_url = base_url.map(|url| in_small_letters(url.trim_end_matches('/')));
        Ok(Self::ApiKey { key, base_url })
    }
}

/// With `https` in small letters: programs that are not ours read it.
fn in_small_letters(url: &str) -> String {
    match url.split_once("://") {
        Some((scheme, rest)) => format!("{}://{rest}", scheme.to_ascii_lowercase()),
        None => url.to_owned(),
    }
}

fn refused(field: &str) -> ApiError {
    ApiError::invalid_request(format!("{field} is not valid")).with_param("field", field)
}

/// Without the key, and without the address, whose path may name the person.
impl fmt::Debug for ProviderSignInWay {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.kind().fmt(formatter)
    }
}

/// An API key on its way from a client to the account's Linux. Never sent the other way.
#[derive(Clone)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(type = "string"))]
pub struct ProviderKey(SecretString);

impl ProviderKey {
    pub fn new(value: impl Into<String>) -> Self {
        Self(SecretString::from(value.into()))
    }

    pub fn expose(&self) -> &str {
        self.0.expose_secret()
    }
}

impl fmt::Debug for ProviderKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("ProviderKey(..)")
    }
}

impl Serialize for ProviderKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.expose())
    }
}

impl<'de> Deserialize<'de> for ProviderKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(Self::new)
    }
}

/// `provider.submitCode`.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SubmitProviderCode {
    /// Id, name, slot number or `claudeN`.
    pub instance: String,
    pub provider: Provider,
    /// As the page shows it.
    pub code: String,
}

impl fmt::Debug for SubmitProviderCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("SubmitProviderCode")
            .field("instance", &self.instance)
            .field("provider", &self.provider)
            .finish_non_exhaustive()
    }
}

/// `provider.setChatLimit`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetProviderChatLimit {
    /// Id, name, slot number or `claudeN`.
    pub instance: String,
    pub provider: Provider,
    /// Absent: the usual one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub limit: Option<u32>,
}

/// `provider.saveInstructions`, by the rules of [`SetClaudeInstructions`].
///
/// [`SetClaudeInstructions`]: crate::SetClaudeInstructions
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SaveProviderInstructions {
    /// Id, name, slot number or `claudeN`.
    pub instance: String,
    pub provider: Provider,
    pub content: String,
    pub revision: Option<String>,
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde::de::DeserializeOwned;
    use serde_json::{Value, json};

    use super::*;
    use crate::error::ErrorCode;
    use crate::status::InstanceStatus;
    use crate::usage::InstanceQuota;

    const AT: &str = "1970-01-01T00:00:00Z";

    fn pins<T>(value: &T, wire: Value)
    where
        T: Serialize + DeserializeOwned + PartialEq + fmt::Debug,
    {
        assert_eq!(serde_json::to_value(value).unwrap(), wire);
        assert_eq!(&serde_json::from_value::<T>(wire).unwrap(), value);
    }

    fn unread() -> ProviderStatus {
        ProviderStatus::unread(Provider::Antigravity)
    }

    #[test]
    fn an_agent_nobody_looked_at_says_only_that() {
        pins(
            &unread(),
            json!({
                "provider": "antigravity",
                "setup": {"kind": "waiting"},
                "signIn": {"kind": "unread"},
            }),
        );
    }

    #[test]
    fn a_suspended_agent_says_so_in_the_providers_words() {
        pins(
            &ProviderStatus {
                setup: ProviderSetup::Ready,
                version: Some("1.6.6".into()),
                sign_in: ProviderSignIn::ApiKey {
                    host: Some("gateway.example.com".into()),
                },
                problem: Some(ProviderProblem::Suspended {
                    words: "Switched off.".into(),
                    appeal_page: Some("https://example.com/appeal".into()),
                    at: Timestamp::UNIX_EPOCH,
                }),
                chat_limit: Some(ProviderChatLimit { limit: 3, usual: 2 }),
                ..unread()
            },
            json!({
                "provider": "antigravity",
                "setup": {"kind": "ready"},
                "version": "1.6.6",
                "signIn": {"kind": "apiKey", "host": "gateway.example.com"},
                "problem": {
                    "kind": "suspended",
                    "words": "Switched off.",
                    "appealPage": "https://example.com/appeal",
                    "at": AT,
                },
                "chatLimit": {"limit": 3, "usual": 2},
            }),
        );
        for (problem, wire) in [
            (
                ProviderProblem::KeyRefused {
                    words: "No.".into(),
                    at: Timestamp::UNIX_EPOCH,
                },
                json!({"kind": "keyRefused", "words": "No.", "at": AT}),
            ),
            (
                ProviderProblem::SettingsBroken {
                    file: "~/settings.json".into(),
                    words: None,
                },
                json!({"kind": "settingsBroken", "file": "~/settings.json"}),
            ),
        ] {
            pins(&problem, wire);
        }
    }

    #[test]
    fn a_sign_in_says_how_it_goes() {
        for (way, step, wire) in [
            (
                ProviderSignInKind::Browser,
                ProviderSignInStep::Starting {
                    is_preparing_browser: true,
                },
                json!({"way": "browser", "startedAt": AT,
                    "step": {"kind": "starting", "isPreparingBrowser": true}}),
            ),
            (
                ProviderSignInKind::Code,
                ProviderSignInStep::Waiting,
                json!({"way": "code", "startedAt": AT, "step": {"kind": "waiting"}}),
            ),
            (
                ProviderSignInKind::ApiKey,
                ProviderSignInStep::Checking,
                json!({"way": "apiKey", "startedAt": AT, "step": {"kind": "checking"}}),
            ),
        ] {
            let started_at = Timestamp::UNIX_EPOCH;
            pins(
                &ProviderSigningIn {
                    way,
                    step,
                    started_at,
                },
                wire,
            );
        }
        for (sign_in, wire) in [
            (ProviderSignIn::SignedOut, json!({"kind": "signedOut"})),
            (
                ProviderSignIn::ApiKey { host: None },
                json!({"kind": "apiKey"}),
            ),
            (
                ProviderSignIn::Account {
                    email: Some("me@example.com".into()),
                    plan: None,
                },
                json!({"kind": "account", "email": "me@example.com"}),
            ),
            (ProviderSignIn::LeftBehind, json!({"kind": "leftBehind"})),
            (
                ProviderSignIn::Ended { email: None },
                json!({"kind": "ended"}),
            ),
        ] {
            pins(&sign_in, wire);
        }
    }

    /// Without any the account reads as it did before there were some.
    #[test]
    fn an_accounts_status_and_quota_hold_them_beside_the_others() {
        let mut status = InstanceStatus::stopped(Timestamp::UNIX_EPOCH);
        let mut quota = InstanceQuota::default();
        let mut wires = [
            serde_json::to_value(&status).unwrap(),
            serde_json::to_value(&quota).unwrap(),
        ];
        assert!(wires.iter().all(|wire| wire.get("providers").is_none()));
        status.providers.push(unread());
        quota.providers.push(ProviderQuota {
            provider: Provider::Antigravity,
            groups: vec![ProviderQuotaGroup {
                id: "gemini".into(),
                name: Some("Gemini".into()),
                windows: vec![ProviderQuotaWindow {
                    kind: QuotaWindowKind::FiveHour,
                    percent: 42,
                    resets_at: Some(Timestamp::UNIX_EPOCH),
                    minutes: Some(300),
                }],
                is_reached: false,
            }],
            plan: None,
            read_at: None,
        });
        wires[0]["providers"] = json!([
            {"provider": "antigravity", "setup": {"kind": "waiting"}, "signIn": {"kind": "unread"}},
        ]);
        wires[1]["providers"] = json!([{
            "provider": "antigravity",
            "groups": [{
                "id": "gemini",
                "name": "Gemini",
                "windows": [
                    {"kind": "fiveHour", "percent": 42, "resetsAt": AT, "minutes": 300},
                ],
                "isReached": false,
            }],
        }]);
        let [status_wire, quota_wire] = wires;
        pins(&status, status_wire);
        pins(&quota, quota_wire);
    }

    #[test]
    fn what_a_later_version_says_leaves_the_account_readable() {
        let status = InstanceStatus::stopped(Timestamp::UNIX_EPOCH);
        let mut wire = serde_json::to_value(&status).unwrap();
        wire["providers"] = json!([
            {"provider": "later", "setup": {"kind": "ready"}, "signIn": {"kind": "unread"}},
            {
                "provider": "antigravity",
                "setup": {"kind": "thawing"},
                "signIn": {"kind": "passkey", "name": "x"},
                "signingIn": {"way": "passkey", "step": {"kind": "touching"}, "startedAt": AT},
                "problem": {"kind": "raining", "words": "Wet."},
            },
        ]);
        let read: InstanceStatus = serde_json::from_value(wire).unwrap();
        assert_eq!(
            read.providers,
            [ProviderStatus {
                setup: ProviderSetup::Unknown,
                sign_in: ProviderSignIn::Unknown,
                signing_in: Some(ProviderSigningIn {
                    way: ProviderSignInKind::Unknown,
                    step: ProviderSignInStep::Unknown,
                    started_at: Timestamp::UNIX_EPOCH,
                }),
                problem: Some(ProviderProblem::Unknown),
                ..unread()
            }]
        );
    }

    fn with_key(key: &str, base_url: Option<&str>) -> ProviderSignInWay {
        ProviderSignInWay::ApiKey {
            key: ProviderKey::new(key),
            base_url: base_url.map(Into::into),
        }
    }

    #[test]
    fn a_key_goes_in_and_is_never_printed() {
        let wire = json!({
            "instance": "agy2",
            "provider": "antigravity",
            "way": {"kind": "apiKey", "key": "made-up-key",
                "baseUrl": "https://gateway.example.com/made-up-path"},
        });
        let read: SignInToProvider = serde_json::from_value(wire.clone()).unwrap();
        let ProviderSignInWay::ApiKey { key, .. } = &read.way else {
            panic!("a key");
        };
        assert_eq!(key.expose(), "made-up-key");
        let printed = format!("{read:?} {key:?}");
        assert!(!printed.contains("made-up"), "{printed}");
        assert_eq!(serde_json::to_value(&read).unwrap(), wire);

        let code = SubmitProviderCode {
            instance: "agy2".into(),
            provider: Provider::Antigravity,
            code: "made-up-code".into(),
        };
        assert!(!format!("{code:?}").contains("made-up"));

        for (way, kind) in [("browser", "Browser"), ("code", "Code")] {
            let way: ProviderSignInWay = serde_json::from_value(json!({"kind": way})).unwrap();
            assert_eq!(format!("{way:?}"), kind);
        }
        let odd = json!({"kind": "apiKey", "key": "k", "url": "https://example.com"});
        assert!(serde_json::from_value::<ProviderSignInWay>(odd).is_err());
    }

    #[test]
    fn a_key_and_its_address_are_used_without_what_a_paste_leaves() {
        let used = |key: &str, base_url| match with_key(key, base_url).checked() {
            Ok(ProviderSignInWay::ApiKey { key, base_url }) => {
                Ok((key.expose().to_owned(), base_url))
            }
            Ok(way) => panic!("{way:?}"),
            Err(error) => {
                assert_eq!(error.code, ErrorCode::InvalidRequest);
                Err(error.param("field").unwrap().to_owned())
            }
        };
        let with = |base_url: Option<&str>| Ok(("k-1".to_owned(), base_url.map(Into::into)));
        assert_eq!(used(" k-1\n", None), with(None));
        assert_eq!(used("k-1", Some("  ")), with(None));
        for (typed, kept) in [
            ("https://example.com/v1/ ", "https://example.com/v1"),
            ("https://example.com:8443", "https://example.com:8443"),
            ("http://127.0.0.1:8080/", "http://127.0.0.1:8080"),
            ("http://localhost:8080", "http://localhost:8080"),
            ("HTTPS://example.com/V1", "https://example.com/V1"),
        ] {
            assert_eq!(used("k-1", Some(typed)), with(Some(kept)));
        }
        let long = "k".repeat(MAX_PROVIDER_KEY_CHARS);
        assert!(used(&long, None).is_ok());
        for key in ["", " ", "k 1", "k\n1", "密钥", &format!("{long}k")] {
            assert_eq!(used(key, None), Err("key".to_owned()), "{key:?}");
        }
        for url in [
            "example.com",
            "http://example.com",
            "https://example.com:70000",
            "https://me:pass@example.com",
            "https://example.com/?key=1",
            "https://example.com/#x",
            &format!("https://example.com/{}", "a".repeat(2048)),
        ] {
            assert_eq!(used("k-1", Some(url)), Err("baseUrl".to_owned()), "{url}");
        }
        for way in [ProviderSignInWay::Browser, ProviderSignInWay::Code] {
            let kind = way.kind();
            assert_eq!(way.checked().unwrap().kind(), kind);
        }
    }

    #[test]
    fn what_a_client_asks_has_these_shapes() {
        let instance = "agy2".to_owned();
        let provider = Provider::Antigravity;
        pins(
            &ProviderTarget {
                instance: instance.clone(),
                provider,
            },
            json!({"instance": "agy2", "provider": "antigravity"}),
        );
        for (limit, wire) in [
            (None, json!({"instance": "agy2", "provider": "antigravity"})),
            (
                Some(4),
                json!({"instance": "agy2", "provider": "antigravity", "limit": 4}),
            ),
        ] {
            let instance = instance.clone();
            pins(
                &SetProviderChatLimit {
                    instance,
                    provider,
                    limit,
                },
                wire,
            );
        }
        pins(
            &SaveProviderInstructions {
                instance,
                provider,
                content: "Be brief.".into(),
                revision: None,
            },
            json!({"instance": "agy2", "provider": "antigravity", "content": "Be brief.",
                "revision": null}),
        );
    }
}
