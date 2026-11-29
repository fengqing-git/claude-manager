//! Signing in to Claude on another device: Claude Code inside Linux asks to open a page, and
//! the daemon turns it into a request whose link sends the browser to Claude Code's manual
//! sign-in page, which shows a code to paste into Claude Code.

use cm_model::{InstanceId, LoginRequestId};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// A sign-in page Claude Code asked to open; the `login.requested` event and the pending list
/// in snapshots.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct LoginRequest {
    pub request_id: LoginRequestId,
    pub instance: InstanceId,
    /// An `https` page on claude.ai, claude.com, or anthropic.com. A `redirect_uri` to
    /// Claude Code's listener on `localhost` is replaced by Claude Code's manual one,
    /// `https://platform.claude.com/oauth/code/callback`.
    pub url: String,
    pub created_at: Timestamp,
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
    /// A client gave up on it (`login.dismiss`).
    Dismissed,
    /// The Claude Code that asked has gone, or the request was too old.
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
}
