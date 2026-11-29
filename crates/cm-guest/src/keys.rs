//! Per-instance SSH keys, generated on the Mac.
//!
//! `keys/client_ed25519` (0600) authenticates us; `keys/host_ed25519.pub`
//! pins the guest. The host private key only ever lives in the seed image.

#[cfg(unix)]
use std::fs::DirBuilder;
use std::fs::OpenOptions;
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;

use russh::keys::ssh_key::LineEnding;
use russh::keys::ssh_key::private::Ed25519Keypair;
use russh::keys::{PrivateKey, PublicKey};
use zeroize::Zeroizing;

use crate::client::GuestAuth;
use crate::error::GuestError;

const CLIENT_KEY_FILE: &str = "client_ed25519";
const HOST_PUBLIC_KEY_FILE: &str = "host_ed25519.pub";

/// Key material for a brand-new instance's seed.
pub struct NewInstanceKeys {
    /// `authorized_keys` line for the guest user.
    pub client_public: String,
    /// OpenSSH-encoded host private key, to be baked into the seed and then forgotten.
    pub host_private: Zeroizing<String>,
    pub host_public: String,
}

impl std::fmt::Debug for NewInstanceKeys {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("NewInstanceKeys")
            .field("client_public", &self.client_public)
            .field("host_public", &self.host_public)
            .finish_non_exhaustive()
    }
}

/// Generates both key pairs and stores the client key and host public key in `dir`.
/// Fails rather than replacing keys that already exist.
pub fn create_instance_keys(dir: &Path) -> Result<NewInstanceKeys, GuestError> {
    #[cfg(unix)]
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(GuestError::io("creating the key directory"))?;
    #[cfg(windows)]
    cm_platform::create_private_dir(dir).map_err(|error| {
        GuestError::io("creating the key directory")(std::io::Error::other(error))
    })?;
    let client = generate_ed25519("cm-client")?;
    let host = generate_ed25519("cm-host")?;
    let keys = NewInstanceKeys {
        client_public: client.public_key().to_openssh()?,
        host_private: host.to_openssh(LineEnding::LF)?,
        host_public: host.public_key().to_openssh()?,
    };
    write_new(
        &dir.join(CLIENT_KEY_FILE),
        client.to_openssh(LineEnding::LF)?.as_bytes(),
        0o600,
    )?;
    write_new(
        &dir.join(HOST_PUBLIC_KEY_FILE),
        format!("{}\n", keys.host_public).as_bytes(),
        0o644,
    )?;
    Ok(keys)
}

/// Loads what a connection to an existing instance needs.
pub fn load_guest_auth(dir: &Path, user: &str) -> Result<GuestAuth, GuestError> {
    let client_text = Zeroizing::new(
        std::fs::read_to_string(dir.join(CLIENT_KEY_FILE))
            .map_err(GuestError::io("reading the client key"))?,
    );
    let host_text = std::fs::read_to_string(dir.join(HOST_PUBLIC_KEY_FILE))
        .map_err(GuestError::io("reading the host key"))?;
    Ok(GuestAuth {
        user: user.to_owned(),
        client_key: PrivateKey::from_openssh(client_text.as_bytes())?,
        host_key: PublicKey::from_openssh(host_text.trim())?,
    })
}

/// Ed25519 from 32 bytes of OS randomness; errors surface instead of panicking.
pub fn generate_ed25519(comment: &str) -> Result<PrivateKey, GuestError> {
    let mut seed = Zeroizing::new([0u8; 32]);
    getrandom::fill(seed.as_mut_slice()).map_err(GuestError::Random)?;
    let mut key = PrivateKey::from(Ed25519Keypair::from_seed(&seed));
    key.set_comment(comment);
    Ok(key)
}

fn write_new(path: &Path, contents: &[u8], mode: u32) -> Result<(), GuestError> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(mode);
    #[cfg(windows)]
    let _ = mode; // Inherited user-only DACL from the private keys directory.
    let mut file = options
        .open(path)
        .map_err(GuestError::io("creating a key file"))?;
    file.write_all(contents)
        .and_then(|()| file.sync_all())
        .map_err(GuestError::io("writing a key file"))
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn stores_client_key_privately_and_round_trips() {
        let directory = tempfile::tempdir().unwrap();
        let keys_dir = directory.path().join("keys");
        let created = create_instance_keys(&keys_dir).unwrap();
        assert!(created.client_public.starts_with("ssh-ed25519 "));
        assert!(
            created
                .host_private
                .starts_with("-----BEGIN OPENSSH PRIVATE KEY-----")
        );

        #[cfg(unix)]
        {
            let mode = |name: &str| {
                std::fs::metadata(keys_dir.join(name))
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777
            };
            assert_eq!(mode(CLIENT_KEY_FILE), 0o600);
            assert_eq!(
                std::fs::metadata(&keys_dir).unwrap().permissions().mode() & 0o777,
                0o700
            );
        }

        let auth = load_guest_auth(&keys_dir, "zoe").unwrap();
        assert_eq!(
            auth.client_key.public_key().to_openssh().unwrap(),
            created.client_public
        );
        assert_eq!(auth.host_key.to_openssh().unwrap(), created.host_public);
        assert!(!keys_dir.join("host_ed25519").exists());
    }

    #[test]
    fn refuses_to_replace_existing_keys() {
        let directory = tempfile::tempdir().unwrap();
        create_instance_keys(directory.path()).unwrap();
        assert!(create_instance_keys(directory.path()).is_err());
    }

    #[test]
    fn generated_keys_differ() {
        let first = generate_ed25519("a").unwrap();
        let second = generate_ed25519("a").unwrap();
        assert_ne!(
            first.public_key().key_data(),
            second.public_key().key_data()
        );
    }
}
