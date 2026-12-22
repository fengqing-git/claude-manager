//! Signing in to Claude: Claude Code inside Linux asks to open a page, and the daemon turns it
//! into a request, shown in the account's browser in the same Linux and nowhere else.

use cm_model::{InstanceId, LoginRequestId};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::ApiError;

/// A sign-in page Claude Code asked to open; the `login.requested` event, told again when
/// `browser` changes, and the pending list in snapshots.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct LoginRequest {
    pub request_id: LoginRequestId,
    pub instance: InstanceId,
    /// An `https` page on claude.ai, claude.com, or anthropic.com, as Claude Code asked for it.
    /// It returns to Claude Code's listener on `localhost`, which only the account's Linux has.
    pub url: String,
    pub created_at: Timestamp,
    /// Why the page is not open yet; absent once the account's Linux has its browser.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub browser: Option<LoginBrowser>,
}

/// The browser a sign-in page waits for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum LoginBrowser {
    /// It is being installed; the page opens in it afterwards.
    Preparing,
    /// It could not be installed. `browser.open` with the request's `url` tries again.
    Failed { error: ApiError },
}

/// Data of the `login.finished` event: the request is no longer pending.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct LoginFinished {
    pub request_id: LoginRequestId,
    pub instance: InstanceId,
    pub outcome: LoginOutcome,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum LoginOutcome {
    /// Its page went to the account's browser, a client gave up on it (`login.dismiss`), or the
    /// same Claude Code asked anew.
    Dismissed,
    /// The Claude Code that asked no longer waits, or the request was too old.
    Expired,
}

/// Names one pending sign-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct LoginTarget {
    pub request_id: LoginRequestId,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn login_messages_have_the_documented_shapes() {
        let request_id = LoginRequestId::generate();
        let finished = LoginFinished {
            request_id,
            instance: InstanceId::generate(),
            outcome: LoginOutcome::Dismissed,
        };
        let value = serde_json::to_value(finished).unwrap();
        assert_eq!(value["outcome"], "dismissed");
        assert_eq!(value["requestId"], json!(request_id));
        assert_eq!(
            serde_json::to_value(LoginOutcome::Expired).unwrap(),
            "expired"
        );
        let target: LoginTarget = serde_json::from_value(json!({"requestId": request_id})).unwrap();
        assert_eq!(target.request_id, request_id);
    }

    #[test]
    fn a_request_says_what_it_waits_for_only_while_it_does() {
        let mut request = LoginRequest {
            request_id: LoginRequestId::generate(),
            instance: InstanceId::generate(),
            url: "https://claude.ai/oauth/authorize?state=s".into(),
            created_at: Timestamp::UNIX_EPOCH,
            browser: None,
        };
        let value = serde_json::to_value(&request).unwrap();
        assert!(value.get("browser").is_none(), "{value}");
        assert_eq!(
            serde_json::from_value::<LoginRequest>(value).unwrap(),
            request
        );
        request.browser = Some(LoginBrowser::Preparing);
        assert_eq!(
            serde_json::to_value(&request).unwrap()["browser"],
            json!({"kind": "preparing"})
        );
        request.browser = Some(LoginBrowser::Failed {
            error: ApiError::internal("no room"),
        });
        let value = serde_json::to_value(&request).unwrap();
        assert_eq!(value["browser"]["kind"], "failed");
        assert_eq!(value["browser"]["error"]["message"], "no room");
    }
}
