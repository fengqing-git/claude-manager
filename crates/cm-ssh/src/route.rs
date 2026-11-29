//! How to reach a server: the transport to the first hop, then each hop in order.

use std::any::Any;
use std::sync::Arc;
use std::time::Duration;

use russh::keys::PrivateKey;
use secrecy::SecretString;

use crate::keys::HostKey;

#[derive(Clone)]
pub enum Credentials {
    Password(SecretString),
    Key(Arc<PrivateKey>),
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Password(_) => formatter.write_str("Password(<redacted>)"),
            Self::Key(key) => write!(
                formatter,
                "Key({})",
                crate::keys::key_fingerprint(key.as_ref())
            ),
        }
    }
}

#[derive(Debug, Clone)]
pub enum HostKeyCheck {
    /// Only this key is accepted; anything else is [`crate::Error::HostKeyChanged`].
    Expect(HostKey),
    /// Nothing is trusted yet: the connection stops before signing in with
    /// [`crate::Error::HostKeyUnknown`], so no credential reaches an unconfirmed host.
    Unknown,
}

#[derive(Debug, Clone)]
pub struct Hop {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub credentials: Credentials,
    pub host_key: HostKeyCheck,
}

#[derive(Clone)]
pub enum Transport {
    Direct,
    Socks5 {
        host: String,
        port: u16,
        credentials: Option<(String, SecretString)>,
        /// Kept by every connection opened through the proxy, for as long as it lives: what
        /// keeps a local proxy (such as the daemon's proxy engine) running.
        hold: Option<Arc<dyn Any + Send + Sync>>,
    },
}

impl std::fmt::Debug for Transport {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Direct => formatter.write_str("Direct"),
            Self::Socks5 {
                host,
                port,
                credentials,
                ..
            } => formatter
                .debug_struct("Socks5")
                .field("host", host)
                .field("port", port)
                .field("user", &credentials.as_ref().map(|(user, _)| user))
                .finish_non_exhaustive(),
        }
    }
}

/// The last hop is the destination; earlier ones are jump hosts, in order.
#[derive(Debug, Clone)]
pub struct Route {
    pub transport: Transport,
    pub hops: Vec<Hop>,
}

#[derive(Debug, Clone)]
pub struct ConnectOptions {
    /// TCP (or proxy) connection to the first hop.
    pub connect_timeout: Duration,
    /// SSH banner, key exchange and sign-in, per hop.
    pub handshake_timeout: Duration,
    /// SSH keepalive interval; three unanswered ones end the connection.
    pub keepalive: Duration,
}

impl Default for ConnectOptions {
    fn default() -> Self {
        Self {
            connect_timeout: Duration::from_secs(10),
            handshake_timeout: Duration::from_secs(20),
            keepalive: Duration::from_secs(15),
        }
    }
}
