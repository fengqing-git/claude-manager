//! Ed25519 public keys in OpenSSH's one-line text form.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;

/// The longest line read as a public key, comment included.
const MAX_LINE_BYTES: usize = 512;
const KEY_TYPE: &str = "ssh-ed25519";
/// How the key data starts: the key type, then the length of the 32-byte key.
const BLOB_START: &[u8] = b"\0\0\0\x0bssh-ed25519\0\0\0\x20";
const BLOB_BYTES: usize = BLOB_START.len() + 32;

/// Why a line is not accepted as an Ed25519 public key.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PublicKeyProblem {
    #[error("the line is longer than {MAX_LINE_BYTES} bytes")]
    TooLong,
    #[error("the line contains a line break or another control character")]
    ControlCharacter,
    #[error("the line does not start with `ssh-ed25519 ` followed by the key")]
    NotEd25519,
    #[error("the key is not valid base64")]
    Encoding(#[source] base64::DecodeError),
    #[error("the key data is not an Ed25519 public key")]
    Malformed,
}

/// The base64 key data of the one public key `line` holds: `ssh-ed25519 <base64>`, optionally
/// followed by a comment, which is dropped. Anything before the key type (`authorized_keys`
/// options, spaces), other key types, line breaks and control characters are refused.
pub(crate) fn key_data(line: &str) -> Result<&str, PublicKeyProblem> {
    if line.len() > MAX_LINE_BYTES {
        return Err(PublicKeyProblem::TooLong);
    }
    if line.chars().any(char::is_control) {
        return Err(PublicKeyProblem::ControlCharacter);
    }
    let mut fields = line.splitn(3, ' ');
    let encoded = match (fields.next(), fields.next()) {
        (Some(KEY_TYPE), Some(encoded)) if !encoded.is_empty() => encoded,
        _ => return Err(PublicKeyProblem::NotEd25519),
    };
    let blob = STANDARD
        .decode(encoded)
        .map_err(PublicKeyProblem::Encoding)?;
    if blob.len() != BLOB_BYTES || !blob.starts_with(BLOB_START) {
        return Err(PublicKeyProblem::Malformed);
    }
    Ok(encoded)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A well-formed key whose 32 bytes are all `fill`.
    pub(crate) fn encoded(fill: u8) -> String {
        let mut blob = BLOB_START.to_vec();
        blob.extend_from_slice(&[fill; 32]);
        STANDARD.encode(blob)
    }

    #[test]
    fn accepts_a_bare_key_and_drops_its_comment() {
        let key = encoded(7);
        assert_eq!(key.len(), 68);
        for line in [
            format!("ssh-ed25519 {key}"),
            format!("ssh-ed25519 {key} zoe@laptop"),
            format!("ssh-ed25519 {key} cm-local-access"),
            format!("ssh-ed25519 {key}  two words, 中文 and command=\"x\""),
            format!("ssh-ed25519 {key} "),
        ] {
            assert_eq!(key_data(&line), Ok(key.as_str()), "{line:?}");
        }
    }

    #[test]
    fn accepts_the_keys_claude_manager_generates() {
        let key = cm_guest::keys::generate_ed25519("fixture").unwrap();
        let line = key.public_key().to_openssh().unwrap();
        let encoded = line.split(' ').nth(1).unwrap();
        assert!(line.ends_with(" fixture"), "{line}");
        assert_eq!(key_data(&line), Ok(encoded));
    }

    #[test]
    fn rejects_line_breaks_and_control_characters() {
        let key = encoded(1);
        for line in [
            format!("ssh-ed25519 {key}\n"),
            format!("ssh-ed25519 {key}\nssh-ed25519 {key}"),
            format!("ssh-ed25519 {key} one\r\nssh-rsa AAAA two"),
            format!("ssh-ed25519 {key}\r"),
            format!("ssh-ed25519\t{key}"),
            format!("ssh-ed25519 {key} tab\there"),
            format!("ssh-ed25519 {key} nul\0"),
            format!("ssh-ed25519 {key} \u{1b}[31m"),
            format!("ssh-ed25519 {key} \u{7f}"),
            format!("ssh-ed25519 {key} \u{85}"),
            format!("\nssh-ed25519 {key}"),
        ] {
            assert_eq!(
                key_data(&line),
                Err(PublicKeyProblem::ControlCharacter),
                "{line:?}"
            );
        }
    }

    #[test]
    fn rejects_options_other_key_types_and_stray_spaces() {
        let key = encoded(1);
        for line in [
            format!("no-pty ssh-ed25519 {key}"),
            format!("command=\"sh\" ssh-ed25519 {key}"),
            format!("command=\"ssh-ed25519 {key}\" ssh-ed25519 {key}"),
            format!("restrict,port-forwarding ssh-ed25519 {key}"),
            format!(" ssh-ed25519 {key}"),
            format!("ssh-ed25519  {key}"),
            format!("SSH-ED25519 {key}"),
            format!("ssh-rsa {key}"),
            format!("sk-ssh-ed25519@openssh.com {key}"),
            format!("ssh-ed25519-cert-v01@openssh.com {key}"),
            format!("# ssh-ed25519 {key}"),
            "ssh-ed25519".to_owned(),
            "ssh-ed25519 ".to_owned(),
            key.clone(),
            String::new(),
        ] {
            assert_eq!(
                key_data(&line),
                Err(PublicKeyProblem::NotEd25519),
                "{line:?}"
            );
        }
    }

    #[test]
    fn rejects_key_data_that_is_not_one_ed25519_key() {
        let key = encoded(1);
        for encoded in [
            &key[..64],
            &format!("{key}AAAA"),
            &format!("{}=", &key[..67]),
            &format!("{}-", &key[..67]),
            &format!("{key}="),
            "AAAA",
            "!!!!",
        ] {
            let problem = key_data(&format!("ssh-ed25519 {encoded} comment")).unwrap_err();
            assert!(
                matches!(
                    problem,
                    PublicKeyProblem::Encoding(_) | PublicKeyProblem::Malformed
                ),
                "{encoded:?}: {problem:?}"
            );
        }
        // The right length, but an RSA key's type inside.
        let mut blob = b"\0\0\0\x07ssh-rsa".to_vec();
        blob.resize(BLOB_BYTES, 0);
        assert_eq!(
            key_data(&format!("ssh-ed25519 {}", STANDARD.encode(blob))),
            Err(PublicKeyProblem::Malformed)
        );
        // An Ed25519 key that claims 33 bytes.
        let mut blob = b"\0\0\0\x0bssh-ed25519\0\0\0\x21".to_vec();
        blob.resize(BLOB_BYTES, 0);
        assert_eq!(
            key_data(&format!("ssh-ed25519 {}", STANDARD.encode(blob))),
            Err(PublicKeyProblem::Malformed)
        );
    }

    #[test]
    fn rejects_lines_over_the_limit() {
        let key = encoded(1);
        let room = MAX_LINE_BYTES - "ssh-ed25519  ".len() - key.len();
        let longest = format!("ssh-ed25519 {key} {}", "c".repeat(room));
        assert_eq!(longest.len(), MAX_LINE_BYTES);
        assert!(key_data(&longest).is_ok());
        assert_eq!(
            key_data(&format!("{longest}c")),
            Err(PublicKeyProblem::TooLong)
        );
    }
}
