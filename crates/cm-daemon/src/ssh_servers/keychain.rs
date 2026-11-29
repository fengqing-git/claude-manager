//! A server's secret in the keychain (`ssh:<id>`): JSON `{"password": …}` or
//! `{"privateKey": "<OpenSSH, unencrypted>"}`. Reads are bounded and shared like the MCP
//! values' (`crate::mcp::secret_reads`); writes and deletions run on blocking threads.

use std::sync::Arc;

use cm_model::SshServerId;
use cm_platform::SecretStore;
use cm_proto::ApiError;
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Deserializer, Serialize};
use zeroize::Zeroizing;

use crate::errors::{Chain, api};
use crate::mcp::secret_reads::SecretReads;

/// What signs in, held only in memory.
pub(super) enum Secret {
    Password(SecretString),
    /// OpenSSH text without a passphrase.
    PrivateKey(Zeroizing<String>),
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Password(_) => "Secret::Password(..)",
            Self::PrivateKey(_) => "Secret::PrivateKey(..)",
        })
    }
}

#[derive(Serialize)]
struct Stored<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    password: Option<&'a str>,
    #[serde(rename = "privateKey", skip_serializing_if = "Option::is_none")]
    private_key: Option<&'a str>,
}

#[derive(Deserialize)]
struct Read {
    #[serde(default, deserialize_with = "zeroizing")]
    password: Option<Zeroizing<String>>,
    #[serde(default, rename = "privateKey", deserialize_with = "zeroizing")]
    private_key: Option<Zeroizing<String>>,
}

fn zeroizing<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Zeroizing<String>>, D::Error> {
    Option::<String>::deserialize(deserializer).map(|value| value.map(Zeroizing::new))
}

impl Secret {
    pub(super) fn to_bytes(&self) -> Zeroizing<Vec<u8>> {
        let stored = match self {
            Self::Password(password) => Stored {
                password: Some(password.expose_secret()),
                private_key: None,
            },
            Self::PrivateKey(key) => Stored {
                password: None,
                private_key: Some(key.as_str()),
            },
        };
        let length = match self {
            Self::Password(password) => password.expose_secret().len(),
            Self::PrivateKey(key) => key.len(),
        };
        // Room for escapes up front: a reallocation would leave a copy behind.
        let mut bytes = Zeroizing::new(Vec::with_capacity(length * 2 + 64));
        serde_json::to_writer(&mut *bytes, &stored).expect("plain strings always serialize");
        bytes
    }

    pub(super) fn from_bytes(bytes: &[u8]) -> Option<Self> {
        let read: Read = serde_json::from_slice(bytes).ok()?;
        match (read.password, read.private_key) {
            (Some(password), None) => Some(Self::Password(SecretString::from(password.as_str()))),
            (None, Some(key)) => Some(Self::PrivateKey(key)),
            _ => None,
        }
    }
}

pub(super) struct Keychain {
    secrets: Arc<dyn SecretStore>,
    reads: SecretReads,
}

impl Keychain {
    pub(super) fn new(secrets: Arc<dyn SecretStore>) -> Self {
        Self {
            reads: SecretReads::with_reader(Arc::clone(&secrets), |secrets, server| {
                secrets.ssh_secret(server)
            }),
            secrets,
        }
    }

    /// The server's secret; an error names what went wrong without any of it.
    pub(super) async fn read(&self, id: SshServerId) -> Result<Secret, String> {
        match self.reads.read(&id.to_string()).await {
            Ok(Some(bytes)) => Secret::from_bytes(&bytes)
                .ok_or_else(|| "its password or key in the keychain is unreadable".to_owned()),
            Ok(None) => Err("its password or key is missing from the keychain".to_owned()),
            Err(error) => {
                tracing::warn!(server = %id, %error, "cannot read an SSH server's secret");
                Err("its password or key could not be read from the keychain".to_owned())
            }
        }
    }

    pub(super) async fn write(&self, id: SshServerId, secret: &Secret) -> Result<(), ApiError> {
        let secrets = Arc::clone(&self.secrets);
        let bytes = secret.to_bytes();
        tokio::task::spawn_blocking(move || secrets.set_ssh_secret(&id.to_string(), &bytes))
            .await
            .map_err(api)?
            .map_err(api)
    }

    /// Logs rather than fails: the server is gone already.
    pub(super) async fn delete(&self, id: SshServerId) {
        let secrets = Arc::clone(&self.secrets);
        let deleted =
            tokio::task::spawn_blocking(move || secrets.delete_ssh_secret(&id.to_string())).await;
        match deleted {
            Ok(Ok(())) => {}
            Ok(Err(error)) => {
                tracing::warn!(server = %id, error = %Chain(&error), "could not remove an SSH server's secret from the keychain");
            }
            Err(error) => {
                tracing::warn!(server = %id, error = %Chain(&error), "could not remove an SSH server's secret from the keychain");
            }
        }
    }

    pub(super) fn store(&self) -> &Arc<dyn SecretStore> {
        &self.secrets
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_round_trip_as_the_documented_json() {
        let password = Secret::Password(SecretString::from("p\"w"));
        let bytes = password.to_bytes();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&bytes).unwrap(),
            serde_json::json!({"password": "p\"w"})
        );
        let Some(Secret::Password(read)) = Secret::from_bytes(&bytes) else {
            panic!("expected a password");
        };
        assert_eq!(read.expose_secret(), "p\"w");
        let key = Secret::PrivateKey(Zeroizing::new("-----BEGIN OPENSSH".to_owned()));
        let bytes = key.to_bytes();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&bytes).unwrap(),
            serde_json::json!({"privateKey": "-----BEGIN OPENSSH"})
        );
        assert!(matches!(
            Secret::from_bytes(&bytes),
            Some(Secret::PrivateKey(_))
        ));
        assert!(Secret::from_bytes(br#"{"password":"a","privateKey":"b"}"#).is_none());
        assert!(Secret::from_bytes(b"{}").is_none());
        assert!(!format!("{:?}", Secret::from_bytes(&bytes).unwrap()).contains("BEGIN"));
    }
}
