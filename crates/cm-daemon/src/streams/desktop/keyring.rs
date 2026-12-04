//! The password of each account's keyring in Linux, where Claude Desktop keeps its sign-in and
//! Google Chrome the key to its cookies and saved passwords. It lives in this computer's
//! keychain, made the first time, and reaches Linux only as the first line of either app's
//! session's stdin. Account copies carry it (`crate::account_archive`).

use std::sync::Arc;

use cm_model::InstanceId;
use cm_platform::{SecretError, SecretStore};
use cm_proto::{ApiError, ErrorCode};
use zeroize::Zeroizing;

use crate::errors::Chain;

/// 32 random bytes, written as 64 lowercase hex digits.
const PASSWORD_BYTES: usize = 32;

#[derive(Debug, thiserror::Error)]
enum KeyringError {
    #[error("the keychain refused")]
    Secret(#[from] SecretError),
    #[error("the stored password is not 64 hex digits")]
    Malformed,
    #[error("no random bytes")]
    Random(#[source] getrandom::Error),
    #[error("a keychain task failed")]
    Task(#[from] tokio::task::JoinError),
}

/// The account's password followed by a newline, made and stored the first time.
pub(super) async fn password_line(
    secrets: &Arc<dyn SecretStore>,
    instance: InstanceId,
) -> Result<Zeroizing<Vec<u8>>, ApiError> {
    let secrets = Arc::clone(secrets);
    let found = tokio::task::spawn_blocking(move || read_or_make(&*secrets, instance))
        .await
        .map_err(KeyringError::from)
        .and_then(|found| found);
    found.map_err(|error| {
        // Never the password itself; the error only says what went wrong.
        tracing::warn!(%instance, error = %Chain(&error), "the password of the keyring in Linux is unavailable");
        ApiError::new(
            ErrorCode::DesktopKeyringFailed,
            "the password of the keyring in the account's Linux could not be read or saved",
        )
    })
}

/// Forgets a deleted account's password; logged when the keychain refuses.
pub(crate) async fn forget(secrets: &Arc<dyn SecretStore>, instance: InstanceId) {
    let secrets = Arc::clone(secrets);
    let result =
        tokio::task::spawn_blocking(move || secrets.delete_desktop_keyring(&instance.to_string()))
            .await;
    match result {
        Ok(Ok(())) => {}
        Ok(Err(error)) => {
            tracing::warn!(%instance, error = %Chain(&error), "cannot forget the keyring password for Claude Desktop");
        }
        Err(error) => {
            tracing::warn!(%instance, error = %Chain(&error), "cannot forget the keyring password for Claude Desktop");
        }
    }
}

fn read_or_make(
    secrets: &dyn SecretStore,
    instance: InstanceId,
) -> Result<Zeroizing<Vec<u8>>, KeyringError> {
    let account = instance.to_string();
    let password = match secrets.desktop_keyring(&account)? {
        Some(stored) => stored,
        None => {
            let made = make()?;
            secrets.set_desktop_keyring(&account, &made)?;
            tracing::info!(%instance, "made a keyring password for Claude Desktop");
            made
        }
    };
    if !is_well_formed(&password) {
        // Replacing it would lock Claude Desktop out of the sign-in it keeps.
        return Err(KeyringError::Malformed);
    }
    let mut line = Zeroizing::new(Vec::with_capacity(password.len() + 1));
    line.extend_from_slice(&password);
    line.push(b'\n');
    Ok(line)
}

fn make() -> Result<Zeroizing<Vec<u8>>, KeyringError> {
    let mut random = Zeroizing::new([0_u8; PASSWORD_BYTES]);
    getrandom::fill(random.as_mut()).map_err(KeyringError::Random)?;
    let mut hex = Zeroizing::new(Vec::with_capacity(PASSWORD_BYTES * 2));
    for byte in random.iter() {
        for nibble in [byte >> 4, byte & 0x0f] {
            hex.push(b"0123456789abcdef"[usize::from(nibble)]);
        }
    }
    Ok(hex)
}

/// 64 lowercase hex digits, as made here; account copies carry nothing else.
pub(crate) fn is_well_formed(password: &[u8]) -> bool {
    password.len() == PASSWORD_BYTES * 2
        && password
            .iter()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(byte))
}

#[cfg(test)]
mod tests {
    use cm_platform::MemoryStore;

    use super::*;

    #[test]
    fn the_first_opening_makes_the_password_and_later_ones_reuse_it() {
        let store = MemoryStore::new();
        let instance = InstanceId::generate();
        let first = read_or_make(&store, instance).unwrap();
        assert_eq!(first.len(), 65);
        assert_eq!(first.last(), Some(&b'\n'));
        assert!(is_well_formed(&first[..64]));
        assert_eq!(read_or_make(&store, instance).unwrap(), first);
        let other = read_or_make(&store, InstanceId::generate()).unwrap();
        assert_ne!(other, first, "each account has its own");
    }

    #[test]
    fn a_damaged_password_is_never_replaced() {
        let store = MemoryStore::new();
        let instance = InstanceId::generate();
        store
            .set_desktop_keyring(&instance.to_string(), b"not hex")
            .unwrap();
        assert!(matches!(
            read_or_make(&store, instance),
            Err(KeyringError::Malformed)
        ));
        assert_eq!(
            store
                .desktop_keyring(&instance.to_string())
                .unwrap()
                .as_deref()
                .map(Vec::as_slice),
            Some(&b"not hex"[..])
        );
    }
}
