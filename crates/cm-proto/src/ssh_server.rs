//! SSH servers the user registers once in Claude Manager. Accounts the user authorizes reach
//! them through the built-in `ssh` MCP server, and the app opens terminals on them. Passwords
//! and private keys stay in the keychain; nothing here carries one back out. See
//! `docs/ssh-servers.md`.

use std::fmt;

use cm_model::{InstanceId, ProxyId, SshServerId};
use jiff::Timestamp;
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::error::ApiError;
use crate::stream::TtySize;

/// Longest `note`, in characters.
pub const MAX_SSH_NOTE: usize = 500;
/// Most servers one `sshServer.import` takes.
pub const MAX_SSH_IMPORT: usize = 256;

/// A password, private key or passphrase on its way from a client to the daemon over the
/// private socket. Never sent the other way.
#[derive(Clone)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(type = "string"))]
pub struct SshSecret(SecretString);

impl SshSecret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(SecretString::from(value.into()))
    }

    pub fn expose(&self) -> &str {
        self.0.expose_secret()
    }
}

impl fmt::Debug for SshSecret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("SshSecret(..)")
    }
}

impl Serialize for SshSecret {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.0.expose_secret())
    }
}

impl<'de> Deserialize<'de> for SshSecret {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(Self::new)
    }
}

/// One registered server. `name` is what Claude and the app call it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SshServer {
    pub id: SshServerId,
    /// 1–64 of `A-Z a-z 0-9 . _ -`, unique ignoring case.
    pub name: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub auth: SshAuth,
    pub route: SshRoute,
    /// The host key the user trusted. `None` until a test shows one and the user accepts it;
    /// until then nothing signs in.
    pub host_key: Option<SshHostKey>,
    /// Shown to Claude with the server, so it knows what the server is for.
    pub note: String,
    /// Accounts whose Claude may use it, in account order.
    pub accounts: Vec<InstanceId>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// How the daemon signs in. The secret itself never leaves the keychain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SshAuth {
    Password,
    Key(SshKeyInfo),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SshKeyInfo {
    /// Such as `ssh-ed25519`, `ecdsa-sha2-nistp256` or `ssh-rsa`.
    pub algorithm: String,
    /// `SHA256:…`, as `ssh-keygen -l` prints it.
    pub fingerprint: String,
    /// The one-line OpenSSH public key, for `authorized_keys`.
    pub public_key: String,
    pub origin: SshKeyOrigin,
    pub has_passphrase: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum SshKeyOrigin {
    Imported,
    Generated,
}

/// The way from this computer to the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SshRoute {
    Direct,
    /// Through another registered server, as OpenSSH's `ProxyJump`; hops may chain, never loop.
    Jump {
        via: SshServerId,
    },
    /// Through a SOCKS5 proxy from the proxies page.
    Proxy {
        proxy: ProxyId,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SshHostKey {
    pub algorithm: String,
    /// `SHA256:…`.
    pub fingerprint: String,
}

/// How to sign in to a server, with the secret itself; the daemon never gives it back.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SshAuthInput {
    Password {
        password: SshSecret,
    },
    /// A private key as text: OpenSSH, PEM or PKCS#8, at most 64 KiB.
    Key {
        #[serde(rename = "privateKey")]
        private_key: SshSecret,
        #[serde(default)]
        passphrase: Option<SshSecret>,
    },
    /// A private key file on this computer, read once by the daemon; the file is not used
    /// again afterwards and may be deleted.
    KeyFile {
        path: String,
        #[serde(default)]
        passphrase: Option<SshSecret>,
    },
    /// A new ed25519 key made by the daemon. With `installPassword` the daemon signs in with
    /// that password once, adds the public key to the server's `~/.ssh/authorized_keys`, checks
    /// that the key signs in, and keeps the password nowhere.
    Generate {
        #[serde(default, rename = "installPassword")]
        install_password: Option<SshSecret>,
    },
    /// Whatever the server has now; refused for a new one, which has nothing yet.
    Keep,
}

/// Parameters of `sshServer.add`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewSshServer {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub auth: SshAuthInput,
    pub route: SshRoute,
    /// The OpenSSH host key line a test of these settings showed and the user accepted.
    #[serde(default)]
    pub host_key: Option<String>,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub accounts: Vec<InstanceId>,
}

/// Parameters of `sshServer.update`: replaces everything but the accounts.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateSshServer {
    pub server: SshServerId,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub auth: SshAuthInput,
    pub route: SshRoute,
    /// A host key accepted in a test of these settings. Without one the trusted key stays,
    /// unless `host` or `port` changed, which forgets it.
    #[serde(default)]
    pub host_key: Option<String>,
    pub note: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SshServerTarget {
    pub server: SshServerId,
}

/// Parameters of `sshServer.setAccess`: `accounts` replaces the whole list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetSshServerAccess {
    pub server: SshServerId,
    pub accounts: Vec<InstanceId>,
}

/// Settings to test before or instead of saving them.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DraftSshServer {
    /// The saved server whose secret `auth: keep` means.
    #[serde(default)]
    pub base: Option<SshServerId>,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub auth: SshAuthInput,
    pub route: SshRoute,
}

/// Parameters of `sshServer.test`: a saved server or a draft, never both.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TestSshServer {
    #[serde(default)]
    pub server: Option<SshServerId>,
    #[serde(default)]
    pub draft: Option<Box<DraftSshServer>>,
    /// The host key line the user accepted for this test. Without it the test stops before
    /// signing in when the key is not the trusted one. With it, a saved server whose test
    /// succeeds keeps it as its trusted key.
    #[serde(default)]
    pub accept_host_key: Option<String>,
}

/// Whether the key the server showed is the one the user trusted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum SshHostKeyStatus {
    Trusted,
    /// Nothing trusted yet; the user may accept it.
    New,
    /// Differs from the trusted key: someone may be in the middle, or the server was rebuilt.
    Changed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SshPresentedHostKey {
    pub algorithm: String,
    pub fingerprint: String,
    /// The OpenSSH host key line, to hand back as `acceptHostKey` or `hostKey`.
    pub key: String,
    pub status: SshHostKeyStatus,
}

/// Result of `sshServer.test`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SshTestResult {
    /// Signed in and ran a command.
    pub is_ok: bool,
    /// What the server (the last hop) showed, when it got that far.
    pub host_key: Option<SshPresentedHostKey>,
    /// Connect, key exchange and sign-in, in milliseconds.
    pub latency_ms: Option<u32>,
    /// The server's version string, such as `SSH-2.0-OpenSSH_9.6`.
    pub server_version: Option<String>,
    /// First line of `uname -srm`, at most 200 characters.
    pub system: Option<String>,
    pub error: Option<ApiError>,
}

/// Parameters of `sshServer.installKey`: signs in with `password` once to add the server's
/// key to `~/.ssh/authorized_keys`. The password is kept nowhere.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InstallSshKey {
    pub server: SshServerId,
    pub password: SshSecret,
}

/// What `sshServer.scanConfig` found about a host's key file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum SshConfigKeyState {
    /// No `IdentityFile` and no default key: the import asks for a password.
    None,
    Ready,
    NeedsPassphrase,
    Unreadable,
    Unsupported,
}

/// One `Host` of the user's `~/.ssh/config` (and its `Include`s) that names one machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SshConfigHost {
    pub alias: String,
    pub host: String,
    pub port: u16,
    pub user: String,
    pub identity_file: Option<String>,
    pub key: SshConfigKeyState,
    /// The `ProxyJump` alias, when it is one host of this file.
    pub jump: Option<String>,
    /// The key `~/.ssh/known_hosts` holds for it, trusted on import.
    pub known_host_key: Option<SshHostKey>,
    /// A server already registered with the same host, port and user.
    pub existing: Option<SshServerId>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ImportSshHost {
    pub alias: String,
    /// The name to register it under; the alias when absent.
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub passphrase: Option<SshSecret>,
    /// For a host without a key file.
    #[serde(default)]
    pub password: Option<SshSecret>,
}

/// Parameters of `sshServer.import`. The daemon reads the config again; only aliases come
/// from the client.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ImportSshServers {
    pub hosts: Vec<ImportSshHost>,
    #[serde(default)]
    pub accounts: Vec<InstanceId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SshImportResult {
    pub alias: String,
    pub server: Option<SshServer>,
    pub error: Option<ApiError>,
}

/// A port in an account's Linux that reaches `target` from the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SshForward {
    pub id: String,
    pub server: SshServerId,
    pub instance: InstanceId,
    /// Port on `127.0.0.1` and `::1` inside the account's Linux.
    pub guest_port: u16,
    /// `host:port` as seen from the server.
    pub target: String,
    pub connections: u32,
    pub opened_at: Timestamp,
}

/// What is happening on a server right now. Kept only in the daemon's memory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SshServerActivity {
    pub server: SshServerId,
    /// Open connections in the pool.
    pub connections: u32,
    pub jobs: u32,
    pub transfers: u32,
    pub terminals: u32,
    pub forwards: Vec<SshForward>,
    /// Last time anything used it.
    pub last_used_at: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SshForwardTarget {
    pub id: String,
}

/// Parameters of `sshServer.terminal`: an interactive login shell on the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpenSshTerminal {
    pub server: SshServerId,
    pub tty: TtySize,
}

/// Result of `sshServer.terminal`. Bytes then travel as DATA frames in both directions;
/// `resize`, `eof` and `close` work as for `terminal.attach`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SshTerminalOpened {}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;

    #[test]
    fn secrets_never_print() {
        let input = SshAuthInput::Password {
            password: SshSecret::new("hunter2"),
        };
        assert!(!format!("{input:?}").contains("hunter2"));
    }

    #[test]
    fn auth_input_reads_each_kind() {
        let key: SshAuthInput = serde_json::from_value(json!({
            "kind": "key", "privateKey": "-----BEGIN", "passphrase": "p"
        }))
        .unwrap();
        assert!(matches!(
            key,
            SshAuthInput::Key {
                passphrase: Some(_),
                ..
            }
        ));
        let generate: SshAuthInput =
            serde_json::from_value(json!({"kind": "generate", "installPassword": "pw"})).unwrap();
        let SshAuthInput::Generate {
            install_password: Some(password),
        } = generate
        else {
            panic!("expected an install password");
        };
        assert_eq!(password.expose(), "pw");
        let keep: SshAuthInput = serde_json::from_value(json!({"kind": "keep"})).unwrap();
        assert!(matches!(keep, SshAuthInput::Keep));
    }

    #[test]
    fn routes_are_tagged() {
        let id = "01920000-0000-7000-8000-000000000001";
        let route: SshRoute = serde_json::from_value(json!({"kind": "jump", "via": id})).unwrap();
        assert_eq!(
            serde_json::to_value(route).unwrap(),
            json!({"kind": "jump", "via": id})
        );
        assert_eq!(
            serde_json::to_value(SshRoute::Direct).unwrap(),
            json!({"kind": "direct"})
        );
    }
}
