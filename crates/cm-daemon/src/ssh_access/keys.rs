//! The key pair an account's SSH access signs in with: Ed25519, without a passphrase, made
//! here and kept only in the managed folder of the user's SSH settings.

use std::fmt;

use cm_proto::ApiError;
use russh::keys::PrivateKey;
use russh::keys::ssh_key::LineEnding;
use zeroize::Zeroizing;

use crate::errors::internal;

/// Also what marks the key's line in Linux.
const COMMENT: &str = "cm-local-access";

pub(super) struct KeyPair {
    /// OpenSSH's private key file format.
    pub(super) private: Zeroizing<String>,
    /// The public key line.
    pub(super) public: String,
}

impl fmt::Debug for KeyPair {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("KeyPair")
            .field("public", &self.public)
            .finish_non_exhaustive()
    }
}

pub(super) fn generate() -> Result<KeyPair, ApiError> {
    let key = cm_guest::keys::generate_ed25519(COMMENT)
        .map_err(|error| internal("could not generate an SSH key", &error))?;
    let private = key
        .to_openssh(LineEnding::LF)
        .map_err(|error| internal("could not encode an SSH key", &error))?;
    let public = key
        .public_key()
        .to_openssh()
        .map_err(|error| internal("could not encode an SSH key", &error))?;
    Ok(KeyPair { private, public })
}

/// The pair a private key file holds, or `None` unless it is a key [`generate`] could have
/// made. The public key comes from the private one, never from a file beside it.
pub(super) fn parse(private: Zeroizing<String>) -> Option<KeyPair> {
    let key = PrivateKey::from_openssh(private.as_bytes()).ok()?;
    key.key_data().ed25519()?;
    let public = key.public_key().to_openssh().ok()?;
    Some(KeyPair { private, public })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_generated_key_reads_back_as_the_same_pair() {
        let made = generate().unwrap();
        assert!(
            made.private
                .starts_with("-----BEGIN OPENSSH PRIVATE KEY-----\n")
        );
        assert!(
            made.private
                .ends_with("-----END OPENSSH PRIVATE KEY-----\n")
        );
        assert!(
            made.public
                .starts_with("ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAI")
        );
        assert!(made.public.ends_with(" cm-local-access"));
        let read = parse(made.private.clone()).unwrap();
        assert_eq!(read.public, made.public);
        assert_ne!(generate().unwrap().public, made.public);
    }

    #[test]
    fn only_a_private_key_of_its_own_kind_is_read() {
        for text in ["", "not a key", "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAI"] {
            assert!(parse(Zeroizing::new(text.to_owned())).is_none(), "{text:?}");
        }
        let made = generate().unwrap();
        let cut = made.private[..made.private.len() / 2].to_owned();
        assert!(parse(Zeroizing::new(cut)).is_none());
    }

    #[test]
    fn debug_output_leaves_the_private_key_out() {
        let made = generate().unwrap();
        let shown = format!("{made:?}");
        assert!(shown.contains("ssh-ed25519 "));
        assert!(!shown.contains("PRIVATE KEY"));
        let body = made.private.lines().nth(1).unwrap();
        assert!(!shown.contains(body));
    }
}
