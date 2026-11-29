//! Reaching an account's Linux with this computer's own `ssh`, as in `ssh claude1`. Off for
//! every account until turned on; turning it on adds the account to the user's SSH settings.

use cm_model::InstanceId;
use serde::{Deserialize, Serialize};

use crate::error::ApiError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum SshAccessState {
    /// Off: nothing of this account is in the user's SSH settings.
    Disabled,
    /// On, but the account is not running, so connections fail until it is started.
    Stopped,
    /// On, and `command` connects.
    Ready,
    /// On, but `command` cannot work; `problem` says why.
    Error,
}

/// One account's SSH access from this computer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SshAccess {
    pub instance_id: InstanceId,
    /// The `Host` name in the user's SSH settings, such as `claude1`.
    pub alias: String,
    /// What to type or hand to another program: `ssh claude1`.
    pub command: String,
    /// The Linux user a connection signs in as.
    pub user: String,
    pub enabled: bool,
    pub state: SshAccessState,
    /// Set while `state` is `error`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub problem: Option<ApiError>,
}

/// What `ssh.test` found by running this computer's `ssh` against the account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SshAccessTest {
    pub instance_id: InstanceId,
    /// Whether `ssh` signed in and ran a command.
    pub is_reachable: bool,
    /// Why not: the last line `ssh` printed, at most 600 characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub detail: Option<String>,
}

/// Parameters of `ssh.connect`: a byte stream to the SSH server inside the account's Linux,
/// for the `ProxyCommand` in the user's SSH settings. Never starts the account.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConnectSsh {
    pub instance: String,
}

/// Result of `ssh.connect`. Bytes then travel as DATA frames in both directions.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SshConnected {}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;
    use crate::error::ErrorCode;

    const ID: &str = "01920000-0000-7000-8000-000000000001";

    fn access() -> SshAccess {
        SshAccess {
            instance_id: ID.parse().unwrap(),
            alias: "claude1".into(),
            command: "ssh claude1".into(),
            user: "george".into(),
            enabled: true,
            state: SshAccessState::Ready,
            problem: None,
        }
    }

    #[test]
    fn access_has_the_documented_shape() {
        assert_eq!(
            serde_json::to_value(access()).unwrap(),
            json!({
                "instanceId": ID,
                "alias": "claude1",
                "command": "ssh claude1",
                "user": "george",
                "enabled": true,
                "state": "ready",
            })
        );
        let broken = SshAccess {
            state: SshAccessState::Error,
            problem: Some(
                ApiError::new(ErrorCode::SshAliasConflict, "claude1 is taken")
                    .with_param("alias", "claude1"),
            ),
            ..access()
        };
        let wire = serde_json::to_value(&broken).unwrap();
        assert_eq!(wire["state"], "error");
        assert_eq!(wire["problem"]["code"], "ssh_alias_conflict");
        assert_eq!(wire["problem"]["params"]["alias"], "claude1");
        assert_eq!(serde_json::from_value::<SshAccess>(wire).unwrap(), broken);
    }

    #[test]
    fn states_are_camel_case_words() {
        let states = [
            SshAccessState::Disabled,
            SshAccessState::Stopped,
            SshAccessState::Ready,
            SshAccessState::Error,
        ];
        assert_eq!(
            serde_json::to_value(states).unwrap(),
            json!(["disabled", "stopped", "ready", "error"])
        );
    }

    #[test]
    fn a_test_reports_why_ssh_failed() {
        let failed = SshAccessTest {
            instance_id: ID.parse().unwrap(),
            is_reachable: false,
            detail: Some("Permission denied (publickey).".into()),
        };
        assert_eq!(
            serde_json::to_value(&failed).unwrap(),
            json!({
                "instanceId": ID,
                "isReachable": false,
                "detail": "Permission denied (publickey).",
            })
        );
        let passed: SshAccessTest =
            serde_json::from_value(json!({"instanceId": ID, "isReachable": true})).unwrap();
        assert_eq!(passed.detail, None);
    }

    #[test]
    fn connecting_names_only_the_account() {
        let params: ConnectSsh = serde_json::from_value(json!({"instance": ID})).unwrap();
        assert_eq!(params.instance, ID);
        assert!(
            serde_json::from_value::<ConnectSsh>(json!({"instance": ID, "port": 2222})).is_err()
        );
        assert_eq!(serde_json::to_value(SshConnected {}).unwrap(), json!({}));
    }
}
