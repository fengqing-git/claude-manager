//! The secrets of one sign-in in the browser (RFC 7636 PKCE, RFC 8252 §8.9 state): a verifier
//! that only the daemon ever holds, its challenge for the start address, and the state the
//! browser must bring back.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

/// 32 random bytes, base64url without padding.
const SECRET_BYTES: usize = 32;

pub(super) struct Secrets {
    verifier: Zeroizing<String>,
    state: Zeroizing<String>,
}

impl Secrets {
    pub(super) fn new() -> Result<Self, getrandom::Error> {
        Ok(Self {
            verifier: random_text()?,
            state: random_text()?,
        })
    }

    pub(super) fn verifier(&self) -> &str {
        &self.verifier
    }

    pub(super) fn state(&self) -> &str {
        &self.state
    }

    /// `base64url(sha256(verifier))` without padding (S256).
    pub(super) fn challenge(&self) -> String {
        challenge_of(&self.verifier)
    }

    /// Whether `state` is the one handed out, compared in constant time.
    pub(super) fn is_state(&self, state: &str) -> bool {
        same(self.state.as_bytes(), state.as_bytes())
    }
}

impl std::fmt::Debug for Secrets {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Secrets").finish_non_exhaustive()
    }
}

pub(crate) fn challenge_of(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

fn random_text() -> Result<Zeroizing<String>, getrandom::Error> {
    let mut bytes = Zeroizing::new([0_u8; SECRET_BYTES]);
    getrandom::fill(bytes.as_mut_slice())?;
    Ok(Zeroizing::new(URL_SAFE_NO_PAD.encode(bytes.as_slice())))
}

/// Equal bytes, in time that depends only on the lengths (which are not secret).
fn same(expected: &[u8], given: &[u8]) -> bool {
    if expected.len() != given.len() {
        return false;
    }
    let difference = expected
        .iter()
        .zip(given)
        .fold(0_u8, |difference, (left, right)| {
            difference | (left ^ right)
        });
    std::hint::black_box(difference) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_have_the_shape_the_server_checks() {
        let secrets = Secrets::new().unwrap();
        assert_eq!(secrets.verifier().len(), 43);
        assert_eq!(secrets.state().len(), 43);
        assert_eq!(secrets.challenge().len(), 43);
        for text in [secrets.verifier(), secrets.state(), &secrets.challenge()] {
            assert!(
                text.bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_'),
                "{text}"
            );
        }
        let other = Secrets::new().unwrap();
        assert_ne!(secrets.verifier(), other.verifier());
        assert_ne!(secrets.state(), other.state());
    }

    #[test]
    fn the_challenge_is_s256() {
        // Python's `base64.urlsafe_b64encode(hashlib.sha256(verifier).digest())`, unpadded.
        assert_eq!(
            challenge_of("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWZpRwP4"),
            "7UxGNjxjfOy1pi2mrJqHS5fpr5GY2KS4kWWYBVeluOY"
        );
    }

    #[test]
    fn only_the_handed_out_state_passes() {
        let secrets = Secrets::new().unwrap();
        let state = secrets.state().to_owned();
        assert!(secrets.is_state(&state));
        assert!(!secrets.is_state(""));
        assert!(!secrets.is_state(&state[..42]));
        let mut changed = state.clone().into_bytes();
        changed[42] = if changed[42] == b'A' { b'B' } else { b'A' };
        assert!(!secrets.is_state(std::str::from_utf8(&changed).unwrap()));
        assert!(!format!("{secrets:?}").contains(&state));
    }
}
