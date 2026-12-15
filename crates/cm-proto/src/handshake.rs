//! The first message in each direction. These shapes are frozen forever so that any client
//! can talk to any daemon at least long enough to discover a version mismatch.

use std::time::Duration;

use cm_model::{Language, LoginSession, Profile};
use serde::{Deserialize, Serialize};

/// Bumped on any incompatible protocol change; clients and daemons must match exactly.
pub const PROTOCOL_VERSION: u32 = 4;

/// How long the daemon waits for a client's hello.
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum ClientKind {
    Cli,
    Gui,
    /// A plugin's program, through its own channel (`docs/plugins.md`): never the person, never
    /// the app's windows. No hello can claim it, and it is never sent.
    #[serde(skip)]
    Plugin,
}

/// `{"hello":{"protocol":1,"client":"cli","version":"0.1.0"}}`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ClientHello {
    Hello(Hello),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Hello {
    pub protocol: u32,
    pub client: ClientKind,
    pub version: String,
}

/// The daemon's answer to a hello.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ServerHello {
    Welcome(Welcome),
    /// The client should not continue, except to send `system.shutdown`.
    Mismatch(Mismatch),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Welcome {
    pub protocol: u32,
    pub daemon_version: String,
    pub pid: u32,
    pub profile: Profile,
    pub language: Language,
    /// An update replaced the daemon's program since it started, so it still runs the old
    /// one (which macOS no longer trusts). A client that starts daemons may replace it.
    #[serde(default)]
    pub outdated: bool,
    /// Whether accounts are running, so restarting the daemon would interrupt work.
    #[serde(default)]
    pub busy: bool,
    /// The macOS login the daemon started in. One from an earlier login at the screen can no
    /// longer reach the window server, so the app replaces it while it is idle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub login: Option<LoginSession>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Mismatch {
    pub protocol: u32,
    pub daemon_version: String,
    /// Whether accounts are running, so restarting the daemon would interrupt work.
    pub busy: bool,
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    #[test]
    fn hello_shape_is_frozen() {
        let hello = ClientHello::Hello(Hello {
            protocol: 1,
            client: ClientKind::Cli,
            version: "0.1.0".into(),
        });
        assert_eq!(
            serde_json::to_value(&hello).unwrap(),
            json!({"hello": {"protocol": 1, "client": "cli", "version": "0.1.0"}})
        );
    }

    #[test]
    fn welcome_and_mismatch_shapes_are_frozen() {
        let welcome = ServerHello::Welcome(Welcome {
            protocol: 1,
            daemon_version: "0.1.0".into(),
            pid: 42,
            profile: Profile::Dev,
            language: Language::ZhTw,
            outdated: true,
            busy: false,
            login: None,
        });
        assert_eq!(
            serde_json::to_value(&welcome).unwrap(),
            json!({"welcome": {"protocol": 1, "daemonVersion": "0.1.0", "pid": 42,
                               "profile": "dev", "language": "zh-TW",
                               "outdated": true, "busy": false}})
        );
        let ServerHello::Welcome(mut on_mac) = welcome else {
            panic!("a welcome");
        };
        on_mac.login = Some(LoginSession {
            id: 100_123,
            is_graphical: true,
        });
        assert_eq!(
            serde_json::to_value(&on_mac).unwrap()["login"],
            json!({"id": 100_123, "isGraphical": true})
        );
        // A daemon from before `outdated`, `busy` and `login` is current and idle as far as we
        // know, in no login in particular.
        let older: ServerHello = serde_json::from_value(
            json!({"welcome": {"protocol": 1, "daemonVersion": "0.1.0", "pid": 42,
                               "profile": "dev", "language": "zh-TW"}}),
        )
        .unwrap();
        let ServerHello::Welcome(older) = older else {
            panic!("a welcome");
        };
        assert!(!older.outdated && !older.busy && older.login.is_none());
        let mismatch: ServerHello = serde_json::from_value(
            json!({"mismatch": {"protocol": 2, "daemonVersion": "0.2.0", "busy": true}}),
        )
        .unwrap();
        assert_eq!(
            mismatch,
            ServerHello::Mismatch(Mismatch {
                protocol: 2,
                daemon_version: "0.2.0".into(),
                busy: true,
            })
        );
    }
}
