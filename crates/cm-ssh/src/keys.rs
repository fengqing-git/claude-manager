//! Host keys and the user's sign-in keys: parsing, generating, encoding, fingerprints.

use russh::keys::ssh_key::private::Ed25519Keypair;
use russh::keys::ssh_key::{HashAlg, LineEnding};
use russh::keys::{PrivateKey, PublicKey};
use zeroize::Zeroizing;

use crate::error::Error;

/// Longest key text we parse (an RSA 16384 key in PEM is about 13 KiB).
const MAX_KEY_TEXT: usize = 64 * 1024;

/// A server's public host key.
#[derive(Clone, PartialEq, Eq)]
pub struct HostKey(std::sync::Arc<PublicKey>);

impl HostKey {
    /// Parses `"ssh-ed25519 AAAA… [comment]"`; the comment is ignored.
    pub fn parse_openssh(line: &str) -> Result<Self, Error> {
        let line = line.trim();
        if line.len() > MAX_KEY_TEXT {
            return Err(key_invalid("the host key line is too long"));
        }
        let mut fields = line.split_ascii_whitespace();
        let (Some(algorithm), Some(data)) = (fields.next(), fields.next()) else {
            return Err(key_invalid("expected \"<algorithm> <base64>\""));
        };
        let key = PublicKey::from_openssh(&format!("{algorithm} {data}"))
            .map_err(|error| key_invalid(error.to_string()))?;
        Ok(Self::from_public(key))
    }

    pub(crate) fn from_public(mut key: PublicKey) -> Self {
        key.set_comment("");
        Self(std::sync::Arc::new(key))
    }

    /// `"algorithm base64"`, without a comment.
    pub fn to_openssh(&self) -> String {
        // Encoding a key we hold in memory cannot fail short of allocation failure.
        self.0
            .to_openssh()
            .map(|line| line.trim_end().to_owned())
            .unwrap_or_default()
    }

    /// `"SHA256:<base64 without padding>"`, as `ssh-keygen -l` prints it.
    pub fn fingerprint(&self) -> String {
        self.0.fingerprint(HashAlg::Sha256).to_string()
    }

    pub fn algorithm(&self) -> String {
        self.0.algorithm().as_str().to_owned()
    }

    pub(crate) fn matches(&self, other: &PublicKey) -> bool {
        self.0.key_data() == other.key_data()
    }
}

impl std::fmt::Debug for HostKey {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            formatter,
            "HostKey({} {})",
            self.algorithm(),
            self.fingerprint()
        )
    }
}

/// Decodes an OpenSSH, PEM (PKCS#1, SEC1) or PKCS#8 private key. An encrypted key without
/// the right passphrase is [`Error::PassphraseRequired`].
pub fn decode_private_key(text: &str, passphrase: Option<&str>) -> Result<PrivateKey, Error> {
    if text.len() > MAX_KEY_TEXT {
        return Err(key_invalid("the key file is too large"));
    }
    let is_encrypted = is_encrypted_private_key(text);
    if is_encrypted && passphrase.is_none_or(str::is_empty) {
        return Err(Error::PassphraseRequired);
    }
    match russh::keys::decode_secret_key(text, passphrase) {
        Ok(key) if key.is_encrypted() => Err(Error::PassphraseRequired),
        Ok(key) => Ok(key),
        Err(russh::keys::Error::KeyIsEncrypted) => Err(Error::PassphraseRequired),
        // A wrong passphrase surfaces as a decryption or padding failure.
        Err(_) if is_encrypted => Err(Error::PassphraseRequired),
        Err(error) => Err(key_invalid(error.to_string())),
    }
}

/// Whether the key text needs a passphrase to decode.
pub fn is_encrypted_private_key(text: &str) -> bool {
    if text.contains("-----BEGIN ENCRYPTED PRIVATE KEY-----")
        || text
            .lines()
            .any(|line| line.starts_with("Proc-Type: 4,ENCRYPTED"))
    {
        return true;
    }
    if text.contains("-----BEGIN OPENSSH PRIVATE KEY-----") {
        return PrivateKey::from_openssh(text.trim()).is_ok_and(|key| key.is_encrypted());
    }
    if text.trim_start().starts_with("PuTTY-User-Key-File-") {
        return text
            .lines()
            .any(|line| line.starts_with("Encryption:") && !line.contains("none"));
    }
    false
}

/// A fresh ed25519 key with the comment `claude-manager`.
pub fn generate_ed25519() -> PrivateKey {
    let mut seed = Zeroizing::new([0u8; 32]);
    // The OS random source failing is not recoverable; nothing safe can be generated.
    #[allow(clippy::expect_used)]
    getrandom::fill(seed.as_mut_slice()).expect("the system random source is available");
    let mut key = PrivateKey::from(Ed25519Keypair::from_seed(&seed));
    key.set_comment("claude-manager");
    key
}

/// The key in OpenSSH format, unencrypted.
pub fn encode_private_key(key: &PrivateKey) -> Result<Zeroizing<String>, Error> {
    key.to_openssh(LineEnding::LF)
        .map_err(|error| key_invalid(error.to_string()))
}

/// The `authorized_keys` line: `"algorithm base64 comment"`.
pub fn public_key_line(key: &PrivateKey, comment: &str) -> String {
    let mut public = key.public_key().clone();
    public.set_comment(comment.trim());
    public
        .to_openssh()
        .map(|line| line.trim_end().to_owned())
        .unwrap_or_default()
}

pub fn key_fingerprint(key: &PrivateKey) -> String {
    key.fingerprint(HashAlg::Sha256).to_string()
}

pub fn key_algorithm(key: &PrivateKey) -> String {
    key.algorithm().as_str().to_owned()
}

fn key_invalid(detail: impl Into<String>) -> Error {
    Error::KeyInvalid {
        detail: detail.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_key_round_trips_through_openssh_encoding() {
        let key = generate_ed25519();
        let text = encode_private_key(&key).unwrap();
        let decoded = decode_private_key(&text, None).unwrap();
        assert_eq!(key_fingerprint(&decoded), key_fingerprint(&key));
        assert_eq!(key_algorithm(&key), "ssh-ed25519");
        assert!(!is_encrypted_private_key(&text));
        let line = public_key_line(&key, "claude-manager");
        assert!(line.starts_with("ssh-ed25519 AAAA"));
        assert!(line.ends_with(" claude-manager"));
    }

    #[test]
    fn host_key_parses_ignores_comment_and_formats_fingerprint() {
        let key = generate_ed25519();
        let line = public_key_line(&key, "some comment here");
        let host = HostKey::parse_openssh(&line).unwrap();
        assert_eq!(host.algorithm(), "ssh-ed25519");
        assert_eq!(host.to_openssh().split(' ').count(), 2);
        let fingerprint = host.fingerprint();
        assert!(fingerprint.starts_with("SHA256:"));
        assert!(!fingerprint.ends_with('='));
        assert_eq!(fingerprint, key_fingerprint(&key));
        assert!(HostKey::parse_openssh("ssh-ed25519").is_err());
        assert!(HostKey::parse_openssh("ssh-ed25519 !!!!").is_err());
    }

    #[test]
    fn encrypted_key_needs_the_right_passphrase() {
        let key = generate_ed25519();
        let encrypted = key
            .encrypt(&mut russh::keys::key::safe_rng(), "correct horse")
            .unwrap()
            .to_openssh(LineEnding::LF)
            .unwrap();
        assert!(is_encrypted_private_key(&encrypted));
        assert!(matches!(
            decode_private_key(&encrypted, None),
            Err(Error::PassphraseRequired)
        ));
        assert!(matches!(
            decode_private_key(&encrypted, Some("wrong")),
            Err(Error::PassphraseRequired)
        ));
        let decoded = decode_private_key(&encrypted, Some("correct horse")).unwrap();
        assert_eq!(key_fingerprint(&decoded), key_fingerprint(&key));
    }

    #[test]
    fn garbage_is_an_invalid_key() {
        assert!(matches!(
            decode_private_key("not a key", None),
            Err(Error::KeyInvalid { .. })
        ));
    }
}
