//! Which of an account's two sign-ins its conversations and 協作 work with, and authorizing
//! Claude Code for the account Claude Desktop is signed in with (`docs/engines.md`). No message
//! here carries a token; the link's query does not go into logs.

use cm_chat_proto::ClaudeEngine;
use cm_model::{ClaudeEngineSetting, InstanceId, LoginRequestId};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::error::ApiError;

/// Longest code pasted from the page, in characters.
pub const MAX_ENGINE_CODE_CHARS: usize = 512;

/// Whether `id` names an authorization: 32 lower-case hex digits.
pub fn is_authorization_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// An account's sign-ins as last read; part of `InstanceStatus`, and kept while Linux is stopped.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ClaudeEngines {
    /// Claude Code's own.
    pub cli: ClaudeEngineState,
    /// Claude Desktop's, and whether Claude Code is authorized for it.
    pub desktop: ClaudeEngineState,
    /// What 自動 comes to; absent when nobody is signed in to either.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub auto: Option<ClaudeEngine>,
    /// Both are one sign-in of Claude Code's: choosing makes no difference, and there is nothing
    /// to authorize.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_one_sign_in: bool,
    /// Whom the second place holds a sign-in as, whether or not that counts for anything.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub second_email: Option<String>,
    /// With `desktop` `signed_out`: what is known of a Claude Desktop that named no account.
    /// Absent when nobody is signed in to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub desktop_sign_in: Option<DesktopSignIn>,
    /// With `cli` not `ready`: what only a `claude` typed in a terminal works with, because it is
    /// set where a terminal's shell alone reads it. No conversation can start with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub terminal_sign_in: Option<ClaudeSignInKind>,
    /// The `ANTHROPIC_API_KEY` set for Claude Code is not one the person agreed to: it asks before
    /// it works with one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub api_key: Option<ApiKeyAnswer>,
}

/// What the person answered when Claude Code asked whether to work with the key that is set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ApiKeyAnswer {
    /// Nothing yet. `cli` is `ready` with it: Claude Code asks as its next conversation starts.
    Unasked,
    /// No. `cli` is not `ready`: Claude Code has nothing else to work with.
    Refused,
    #[serde(other)]
    Unknown,
}

/// What Claude Code works with where that is not an account it is signed in to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ClaudeSignInKind {
    /// An API, paid for by use: Anthropic's own, a gateway's or a cloud's.
    Api,
    /// The long-lived token of a subscription.
    Token,
    /// Something, though not what; a kind newer than this program reads as this too.
    #[serde(other)]
    Unsure,
}

/// How Claude Desktop is signed in where it named no account. Claude Code cannot be authorized for
/// either.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum DesktopSignIn {
    /// With an API instead of a Claude account, when its Code tab was last used.
    Api,
    /// It was opened in this Linux and says nothing until its Code tab is used.
    Unsure,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ClaudeEngineState {
    pub state: ClaudeEngineStanding,
    /// Whose sign-in it is; for `desktop`, whom Claude Desktop is signed in as. Absent when
    /// nobody is, or Claude Code works with a key or a token that names nobody.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub email: Option<String>,
    /// `desktop`, `needs_authorization`: whom Claude Code is authorized for instead, as when
    /// Claude Desktop signed in to another account since.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub authorized_as: Option<String>,
    /// The organization of the account it is signed in as, as Claude Code recorded it; absent
    /// when it recorded none (`docs/cross-account.md`). Never shown to plugins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub organization: Option<ClaudeOrganization>,
    /// `cli`, `ready`: what it works with instead of an account. Absent with an account, and as
    /// read by a version that did not tell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub sign_in_kind: Option<ClaudeSignInKind>,
}

impl ClaudeEngineState {
    /// Whether it is paid for by use: such a sign-in has no plan, and so no usage limits.
    pub fn is_api(&self) -> bool {
        self.sign_in_kind == Some(ClaudeSignInKind::Api)
    }
}

/// An organization of Claude accounts, as Claude Code records the one it is signed in to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ClaudeOrganization {
    /// `organizationUuid`.
    pub id: uuid::Uuid,
    /// `organizationName`; absent when Claude Code recorded none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum ClaudeEngineStanding {
    /// Claude Code can work with it.
    Ready,
    /// `desktop`: Claude Desktop is signed in, and Claude Code has no sign-in for that account.
    NeedsAuthorization,
    /// Claude Code's sign-in for it ended: it needs a new one.
    Ended,
    SignedOut,
}

impl ClaudeEngines {
    pub fn of(&self, engine: ClaudeEngine) -> &ClaudeEngineState {
        match engine {
            ClaudeEngine::Cli => &self.cli,
            ClaudeEngine::Desktop => &self.desktop,
        }
    }

    /// The engine a conversation starts with: its own choice, the account's setting, or what
    /// 自動 comes to (Claude Code's own when nobody is signed in).
    pub fn resolve(
        &self,
        choice: Option<ClaudeEngine>,
        setting: ClaudeEngineSetting,
    ) -> ClaudeEngine {
        choice.unwrap_or(match setting {
            ClaudeEngineSetting::Cli => ClaudeEngine::Cli,
            ClaudeEngineSetting::Desktop => ClaudeEngine::Desktop,
            ClaudeEngineSetting::Auto => self.auto.unwrap_or(ClaudeEngine::Cli),
        })
    }

    /// What a conversation that chose none and last ran with `last` goes on with: that, or the
    /// other where it is the same account and works.
    pub fn goes_on_with(&self, last: ClaudeEngine) -> ClaudeEngine {
        let other = match last {
            ClaudeEngine::Cli => ClaudeEngine::Desktop,
            ClaudeEngine::Desktop => ClaudeEngine::Cli,
        };
        let email = |engine| {
            let email: Option<&String> = self.of(engine).email.as_ref();
            email.map(|email| email.trim().to_lowercase())
        };
        let is_ready = |engine| self.of(engine).state == ClaudeEngineStanding::Ready;
        let is_same_account = email(last).is_some() && email(last) == email(other);
        if !is_ready(last) && is_ready(other) && is_same_account {
            other
        } else {
            last
        }
    }
}

/// `engine.authorize`: a person asks to sign Claude Code in to the account of `engine`, in the
/// account's browser; never anything else's idea. One at a time per account: it takes the place
/// of one under way. Linux starts when it has to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AuthorizeEngine {
    pub instance: String,
    /// `desktop`: the account Claude Desktop is signed in with, and no other. `cli`: Claude
    /// Code's own sign-in, whoever signs in.
    pub engine: ClaudeEngine,
    /// The organization's single sign-on (`claude auth login --sso`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_sso: bool,
}

/// Names one authorization.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EngineAuthorizationTarget {
    pub id: String,
}

/// `engine.signOut`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SignOutEngine {
    pub instance: String,
    pub engine: ClaudeEngine,
}

/// The code the page shows, for Claude Code. Never kept or logged.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SubmitEngineCode {
    pub id: String,
    /// At most [`MAX_ENGINE_CODE_CHARS`] characters of one line.
    pub code: String,
}

impl std::fmt::Debug for SubmitEngineCode {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SubmitEngineCode")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

/// One authorization, whole: the `engine.authorization` event, the snapshot's list, and what the
/// methods answer. One that ended stays for a few minutes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct EngineAuthorization {
    pub id: String,
    pub instance: InstanceId,
    pub engine: ClaudeEngine,
    /// Whom it is for, when that is known beforehand.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub email: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_sso: bool,
    pub state: EngineAuthorizationState,
    pub started_at: Timestamp,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum EngineAuthorizationState {
    /// Linux starts, or Claude Code does.
    Starting {
        /// Linux has no browser: it is installed before Claude Code starts, so that the page
        /// can open.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
        is_preparing_browser: bool,
    },
    /// The page was handed to the account's browser, and Claude Code waits for the code it
    /// shows.
    Waiting {
        /// The `login.requested` it is.
        request: LoginRequestId,
        /// The code before was not right.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
        is_code_refused: bool,
        /// The page returns to Claude Code by itself: there is no code to bring back.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
        is_automatic: bool,
    },
    /// Claude Code checks the code.
    Checking,
    Done {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        email: Option<String>,
    },
    /// Another account was signed in to than Claude Desktop's: that sign-in was taken out again.
    WrongAccount {
        expected: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        got: Option<String>,
    },
    Failed {
        error: ApiError,
    },
    Cancelled,
    /// Nobody finished it in time.
    Expired,
}

impl EngineAuthorizationState {
    pub fn is_over(&self) -> bool {
        !matches!(
            self,
            Self::Starting { .. } | Self::Waiting { .. } | Self::Checking
        )
    }
}

/// Somebody just signed in to an account's Claude Desktop, and its conversations may use that
/// account once a person agrees on the official page: what the app asks, until it is answered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct EngineOffer {
    pub instance: InstanceId,
    /// What `engine.authorize` is called with for it: `cli` while nobody knows whose sign-in it
    /// was, as only `desktop` is held against Claude Desktop's account.
    pub engine: ClaudeEngine,
    /// Whom Claude Desktop is signed in as; absent while that is not known, which it is once
    /// somebody uses its Code tab.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub email: Option<String>,
}

/// The `engine.offer` event: what an account's people are asked now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct EngineOfferChanged {
    pub instance: InstanceId,
    /// Absent: nothing any more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub offer: Option<EngineOffer>,
}

/// `engine.declineOffer`: not now, and never again by itself for that account of Claude
/// Desktop's. It can still be authorized (`engine.authorize`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeclineEngineOffer {
    pub instance: String,
    /// As the offer had it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub email: Option<String>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn state(state: ClaudeEngineStanding, email: Option<&str>) -> ClaudeEngineState {
        ClaudeEngineState {
            state,
            email: email.map(str::to_owned),
            authorized_as: None,
            organization: None,
            sign_in_kind: None,
        }
    }

    #[test]
    fn a_choice_comes_before_the_accounts_setting_and_auto_last() {
        let engines = ClaudeEngines {
            cli: state(ClaudeEngineStanding::SignedOut, None),
            desktop: state(ClaudeEngineStanding::Ready, Some("a@example.com")),
            auto: Some(ClaudeEngine::Desktop),
            is_one_sign_in: false,
            second_email: None,
            desktop_sign_in: None,
            terminal_sign_in: None,
            api_key: None,
        };
        let resolve = |choice, setting| engines.resolve(choice, setting);
        assert_eq!(
            resolve(Some(ClaudeEngine::Cli), ClaudeEngineSetting::Desktop),
            ClaudeEngine::Cli
        );
        assert_eq!(resolve(None, ClaudeEngineSetting::Cli), ClaudeEngine::Cli);
        assert_eq!(
            resolve(None, ClaudeEngineSetting::Auto),
            ClaudeEngine::Desktop
        );
        let nobody = ClaudeEngines {
            auto: None,
            ..engines
        };
        assert_eq!(
            nobody.resolve(None, ClaudeEngineSetting::Auto),
            ClaudeEngine::Cli
        );
    }

    #[test]
    fn what_is_known_of_claude_desktop_comes_beside_the_state_older_clients_take() {
        let out = state(ClaudeEngineStanding::SignedOut, None);
        let engines = |desktop_sign_in| ClaudeEngines {
            cli: out.clone(),
            desktop: out.clone(),
            auto: None,
            is_one_sign_in: false,
            second_email: None,
            desktop_sign_in,
            terminal_sign_in: None,
            api_key: None,
        };
        let plain = json!({"cli": {"state": "signed_out"}, "desktop": {"state": "signed_out"}});
        for (known, word) in [
            (None, None),
            (Some(DesktopSignIn::Api), Some("api")),
            (Some(DesktopSignIn::Unsure), Some("unsure")),
        ] {
            let mut expected = plain.clone();
            if let Some(word) = word {
                expected["desktopSignIn"] = word.into();
            }
            let sent = engines(known);
            assert_eq!(serde_json::to_value(&sent).unwrap(), expected);
            let read: ClaudeEngines = serde_json::from_value(expected).unwrap();
            assert_eq!(read, sent);
        }
    }

    #[test]
    fn what_claude_code_works_with_comes_beside_the_state_older_clients_take() {
        for (kind, word) in [
            (ClaudeSignInKind::Api, "api"),
            (ClaudeSignInKind::Token, "token"),
            (ClaudeSignInKind::Unsure, "unsure"),
        ] {
            let sent = ClaudeEngineState {
                sign_in_kind: Some(kind),
                ..state(ClaudeEngineStanding::Ready, None)
            };
            let shape = json!({"state": "ready", "signInKind": word});
            assert_eq!(serde_json::to_value(&sent).unwrap(), shape);
            let read: ClaudeEngineState = serde_json::from_value(shape).unwrap();
            assert_eq!(read, sent);
        }
        let later = json!({"state": "ready", "signInKind": "passkey"});
        let read: ClaudeEngineState = serde_json::from_value(later).unwrap();
        assert_eq!(read.sign_in_kind, Some(ClaudeSignInKind::Unsure));
        let out = state(ClaudeEngineStanding::SignedOut, None);
        let engines = ClaudeEngines {
            cli: out.clone(),
            desktop: out,
            auto: None,
            is_one_sign_in: false,
            second_email: None,
            desktop_sign_in: None,
            terminal_sign_in: Some(ClaudeSignInKind::Api),
            api_key: None,
        };
        let shape = json!({
            "cli": {"state": "signed_out"},
            "desktop": {"state": "signed_out"},
            "terminalSignIn": "api",
        });
        assert_eq!(serde_json::to_value(&engines).unwrap(), shape);
        let read: ClaudeEngines = serde_json::from_value(shape).unwrap();
        assert_eq!(read, engines);
    }

    #[test]
    fn a_key_the_person_did_not_agree_to_comes_beside_the_state_older_clients_take() {
        for (answer, word) in [
            (ApiKeyAnswer::Unasked, "unasked"),
            (ApiKeyAnswer::Refused, "refused"),
        ] {
            let shape = json!({
                "cli": {"state": "ended"},
                "desktop": {"state": "signed_out"},
                "apiKey": word,
            });
            let read: ClaudeEngines = serde_json::from_value(shape.clone()).unwrap();
            assert_eq!(read.api_key, Some(answer));
            assert_eq!(serde_json::to_value(&read).unwrap(), shape);
        }
        let later = json!({
            "cli": {"state": "ended"},
            "desktop": {"state": "signed_out"},
            "apiKey": "postponed",
        });
        let read: ClaudeEngines = serde_json::from_value(later).unwrap();
        assert_eq!(read.api_key, Some(ApiKeyAnswer::Unknown));
    }

    #[test]
    fn authorizations_have_the_documented_shapes() {
        let request = LoginRequestId::generate();
        assert_eq!(
            serde_json::to_value(EngineAuthorizationState::Waiting {
                request,
                is_code_refused: false,
                is_automatic: false,
            })
            .unwrap(),
            json!({"kind": "waiting", "request": request})
        );
        assert_eq!(
            serde_json::to_value(EngineAuthorizationState::WrongAccount {
                expected: "a@example.com".into(),
                got: None,
            })
            .unwrap(),
            json!({"kind": "wrong_account", "expected": "a@example.com"})
        );
        assert!(EngineAuthorizationState::Expired.is_over());
        assert!(!EngineAuthorizationState::Checking.is_over());
        assert!(is_authorization_id(&"0a".repeat(16)));
        assert!(!is_authorization_id(&"0A".repeat(16)));
        assert!(!is_authorization_id("0a"));
    }

    #[test]
    fn an_offer_names_an_account_only_once_it_is_known() {
        let instance = InstanceId::generate();
        let early = EngineOffer {
            instance,
            engine: ClaudeEngine::Cli,
            email: None,
        };
        assert_eq!(
            serde_json::to_value(EngineOfferChanged {
                instance,
                offer: Some(early),
            })
            .unwrap(),
            json!({"instance": instance, "offer": {"instance": instance, "engine": "cli"}})
        );
        assert_eq!(
            serde_json::to_value(EngineOfferChanged {
                instance,
                offer: None,
            })
            .unwrap(),
            json!({"instance": instance})
        );
        let declined: DeclineEngineOffer =
            serde_json::from_value(json!({"instance": "work"})).unwrap();
        assert_eq!(declined.email, None);
    }

    #[test]
    fn the_code_stays_out_of_debug_output() {
        let code = SubmitEngineCode {
            id: "0a".repeat(16),
            code: "secret-code".into(),
        };
        assert!(!format!("{code:?}").contains("secret"));
    }
}
