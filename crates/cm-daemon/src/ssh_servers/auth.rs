//! Turning what a client sent to sign in with into what is stored: the record's description
//! of the key and the keychain secret. Private keys are decrypted here, once; passphrases
//! and install passwords are kept nowhere.

use std::io::Read;
use std::path::PathBuf;

use cm_proto::{ApiError, ErrorCode, SshAuthInput, SshSecret};
use cm_store::SshAuthRecord;
use secrecy::{ExposeSecret, SecretString};
use zeroize::Zeroizing;

use super::errors;
use super::keychain::Secret;
use crate::errors::api;

/// Longest private key, as text or as a file.
pub(crate) const MAX_KEY: usize = 64 * 1024;
const MAX_PASSWORD: usize = 4096;
/// The comment on keys the app makes, as `authorized_keys` shows it.
const GENERATED_COMMENT: &str = "claude-manager";

/// A new way to sign in.
pub(crate) struct Prepared {
    pub(crate) auth: SshAuthRecord,
    pub(crate) secret: Secret,
    /// A generated key goes onto the server by signing in once with this.
    pub(crate) install_password: Option<SecretString>,
}

/// `None` for [`SshAuthInput::Keep`].
pub(crate) async fn prepare(input: SshAuthInput) -> Result<Option<Prepared>, ApiError> {
    let prepared = match input {
        SshAuthInput::Keep => return Ok(None),
        SshAuthInput::Password { password } => Prepared {
            auth: SshAuthRecord::Password,
            secret: Secret::Password(password_secret(&password)?),
            install_password: None,
        },
        SshAuthInput::Key {
            private_key,
            passphrase,
        } => {
            if private_key.expose().len() > MAX_KEY {
                return Err(key_invalid("the private key is larger than 64 KiB"));
            }
            imported(private_key.expose(), passphrase.as_ref())?
        }
        SshAuthInput::KeyFile { path, passphrase } => {
            let text = read_key_file(PathBuf::from(path)).await?;
            imported(&text, passphrase.as_ref())?
        }
        SshAuthInput::Generate { install_password } => {
            let key = cm_ssh::generate_ed25519();
            let install_password = install_password.as_ref().map(password_secret).transpose()?;
            Prepared {
                auth: key_record(&key, "generated", false),
                secret: Secret::PrivateKey(
                    cm_ssh::encode_private_key(&key).map_err(|error| errors::api(&error, ""))?,
                ),
                install_password,
            }
        }
    };
    Ok(Some(prepared))
}

fn password_secret(password: &SshSecret) -> Result<SecretString, ApiError> {
    let length = password.expose().len();
    if length == 0 || length > MAX_PASSWORD {
        return Err(
            ApiError::invalid_request("the password must be 1 to 4096 bytes")
                .with_param("field", "password"),
        );
    }
    Ok(SecretString::from(password.expose()))
}

fn imported(text: &str, passphrase: Option<&SshSecret>) -> Result<Prepared, ApiError> {
    let passphrase = passphrase
        .map(SshSecret::expose)
        .filter(|passphrase| !passphrase.is_empty());
    let has_passphrase = cm_ssh::is_encrypted_private_key(text);
    let key = cm_ssh::decode_private_key(text, passphrase).map_err(|error| match error {
        cm_ssh::Error::PassphraseRequired => ApiError::new(
            ErrorCode::SshKeyPassphraseRequired,
            "the private key needs its passphrase",
        ),
        other => errors::api(&other, ""),
    })?;
    Ok(Prepared {
        auth: key_record(&key, "imported", has_passphrase),
        secret: Secret::PrivateKey(
            cm_ssh::encode_private_key(&key).map_err(|error| errors::api(&error, ""))?,
        ),
        install_password: None,
    })
}

pub(crate) fn key_record(
    key: &cm_ssh::PrivateKey,
    origin: &str,
    has_passphrase: bool,
) -> SshAuthRecord {
    let comment = if origin == "generated" {
        GENERATED_COMMENT
    } else {
        ""
    };
    SshAuthRecord::Key {
        algorithm: cm_ssh::key_algorithm(key),
        fingerprint: cm_ssh::key_fingerprint(key),
        public_key: cm_ssh::public_key_line(key, comment),
        origin: origin.to_owned(),
        has_passphrase,
    }
}

/// Reads a key file on this computer once: a regular file of at most [`MAX_KEY`] bytes.
pub(crate) async fn read_key_file(path: PathBuf) -> Result<Zeroizing<String>, ApiError> {
    if !path.is_absolute() {
        return Err(key_invalid("the key file's path must be absolute"));
    }
    tokio::task::spawn_blocking(move || read_key_file_now(&path))
        .await
        .map_err(api)?
}

fn read_key_file_now(path: &std::path::Path) -> Result<Zeroizing<String>, ApiError> {
    let unreadable = || key_invalid("the key file cannot be read");
    let file = std::fs::File::open(path).map_err(|_| unreadable())?;
    let metadata = file.metadata().map_err(|_| unreadable())?;
    if !metadata.is_file() {
        return Err(key_invalid("the key file is not a regular file"));
    }
    if metadata.len() > MAX_KEY as u64 {
        return Err(key_invalid("the key file is larger than 64 KiB"));
    }
    let mut bytes = Zeroizing::new(Vec::with_capacity(MAX_KEY + 1));
    file.take(MAX_KEY as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| unreadable())?;
    if bytes.len() > MAX_KEY {
        return Err(key_invalid("the key file is larger than 64 KiB"));
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| key_invalid("the key file is not text"))?;
    Ok(Zeroizing::new(text.to_owned()))
}

fn key_invalid(detail: &str) -> ApiError {
    ApiError::new(ErrorCode::SshKeyInvalid, "the private key cannot be used")
        .with_param("detail", detail)
}

/// The secret a password sign-in uses once, for installing a key.
pub(crate) fn password_credentials(password: &SecretString) -> cm_ssh::Credentials {
    cm_ssh::Credentials::Password(SecretString::from(password.expose_secret()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn key_files_must_be_small_regular_files() {
        let dir = tempfile::tempdir().unwrap();
        let relative = read_key_file(PathBuf::from("id_ed25519"))
            .await
            .unwrap_err();
        assert_eq!(relative.code, ErrorCode::SshKeyInvalid);
        // Windows does not open a folder as a file at all.
        let folder = read_key_file(dir.path().to_owned()).await.unwrap_err();
        assert!(matches!(
            folder.param("detail"),
            Some("the key file is not a regular file" | "the key file cannot be read")
        ));
        let large = dir.path().join("large");
        std::fs::write(&large, vec![b'k'; MAX_KEY + 1]).unwrap();
        assert_eq!(
            read_key_file(large).await.unwrap_err().param("detail"),
            Some("the key file is larger than 64 KiB")
        );
        let small = dir.path().join("small");
        std::fs::write(&small, "-----BEGIN").unwrap();
        assert_eq!(read_key_file(small).await.unwrap().as_str(), "-----BEGIN");
        let missing = read_key_file(dir.path().join("missing")).await.unwrap_err();
        assert_eq!(missing.param("detail"), Some("the key file cannot be read"));
    }

    #[tokio::test]
    async fn passwords_must_not_be_empty_and_keep_means_nothing_new() {
        let empty = SshAuthInput::Password {
            password: SshSecret::new(""),
        };
        assert!(prepare(empty).await.is_err());
        assert!(prepare(SshAuthInput::Keep).await.unwrap().is_none());
        let password = prepare(SshAuthInput::Password {
            password: SshSecret::new("pw"),
        })
        .await
        .unwrap()
        .unwrap();
        assert_eq!(password.auth, SshAuthRecord::Password);
    }

    #[tokio::test]
    async fn generated_keys_are_ed25519_with_the_app_comment() {
        let generated = prepare(SshAuthInput::Generate {
            install_password: Some(SshSecret::new("pw")),
        })
        .await
        .unwrap()
        .unwrap();
        let SshAuthRecord::Key {
            algorithm,
            public_key,
            origin,
            has_passphrase,
            ..
        } = &generated.auth
        else {
            panic!("expected a key");
        };
        assert_eq!(algorithm, "ssh-ed25519");
        assert!(public_key.starts_with("ssh-ed25519 ") && public_key.ends_with(" claude-manager"));
        assert_eq!(origin, "generated");
        assert!(!has_passphrase);
        assert!(generated.install_password.is_some());
        let Secret::PrivateKey(text) = &generated.secret else {
            panic!("expected a private key");
        };
        assert!(cm_ssh::decode_private_key(text, None).is_ok());
    }
}
