//! The password of the account's keyring in the copied Linux (`docs/claude-desktop.md`), which
//! keeps Claude Desktop's sign-in and the key to Google Chrome's cookies and saved passwords.
//! The keyring travels inside the Linux disk, but its password only lives in this computer's
//! secret store, so a copy carries the password too, inside its password-encrypted manifest.

use cm_model::InstanceId;
use cm_platform::SecretStore;
use sha2::{Digest, Sha256};
use zeroize::{Zeroize, Zeroizing};

use super::error::{Result, require};
use crate::streams::desktop::is_keyring_password;

/// A well-formed keyring password (64 lowercase hex digits), wiped when dropped.
pub(super) struct DesktopKeyring(Zeroizing<String>);

impl DesktopKeyring {
    pub fn parse(value: &str) -> Option<Self> {
        is_keyring_password(value.as_bytes()).then(|| Self(Zeroizing::new(value.to_owned())))
    }

    /// What the archived account record holds: any value other than a well-formed password
    /// reads as none, like a copy from before the field.
    pub fn from_archived(value: Option<serde_json::Value>) -> Option<Self> {
        match value? {
            serde_json::Value::String(mut text) => {
                let parsed = Self::parse(&text);
                text.zeroize();
                parsed
            }
            _ => None,
        }
    }

    pub fn as_bytes(&self) -> &[u8] {
        self.0.as_bytes()
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for DesktopKeyring {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("DesktopKeyring(..)")
    }
}

/// The account's password as this computer keeps it; none when Claude Desktop was never
/// opened. A stored value that isn't one this App made could not open the keyring anywhere,
/// so it stays behind.
pub(super) fn collect(secrets: &dyn SecretStore, id: InstanceId) -> Result<Option<DesktopKeyring>> {
    let Some(stored) = secrets.desktop_keyring(&id.to_string())? else {
        return Ok(None);
    };
    let parsed = std::str::from_utf8(&stored)
        .ok()
        .and_then(DesktopKeyring::parse);
    if parsed.is_none() {
        tracing::warn!(instance = %id, "the copy leaves out a damaged keyring password for Claude Desktop");
    }
    Ok(parsed)
}

/// What the import journal records instead of the password.
pub(super) fn digest(password: &[u8]) -> String {
    let mut digest = Sha256::new();
    digest.update(b"cm-account-desktop-keyring-v1\0");
    digest.update(password);
    digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub(super) fn is_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// Removes the password an unfinished import stored for `id`, only while it is still the one
/// the journal names. Nothing stored counts as removed.
pub(super) fn rollback(secrets: &dyn SecretStore, id: InstanceId, expected: &str) -> Result<()> {
    let account = id.to_string();
    let Some(stored) = secrets.desktop_keyring(&account)? else {
        return Ok(());
    };
    require(
        digest(&stored) == expected,
        "Claude Desktop keyring password changed",
    )?;
    secrets.delete_desktop_keyring(&account)?;
    Ok(())
}
