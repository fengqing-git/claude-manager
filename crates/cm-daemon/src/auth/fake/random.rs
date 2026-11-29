//! Randomness for tokens and codes.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;

pub(super) const DIGITS: &[u8] = b"0123456789";

pub(super) fn fill(bytes: &mut [u8]) {
    getrandom::fill(bytes).expect("the system random source works");
}

/// An opaque bearer token: 32 random bytes, base64url.
pub(super) fn token(prefix: &str) -> String {
    let mut bytes = [0_u8; 32];
    fill(&mut bytes);
    format!("{prefix}{}", URL_SAFE_NO_PAD.encode(bytes))
}

/// `length` characters drawn uniformly from `alphabet` (at most 256 symbols).
pub(super) fn text(alphabet: &[u8], length: usize) -> String {
    let accepted = 256 / alphabet.len() * alphabet.len();
    let mut text = String::with_capacity(length);
    let mut bytes = [0_u8; 32];
    while text.len() < length {
        fill(&mut bytes);
        for byte in bytes {
            if usize::from(byte) < accepted && text.len() < length {
                text.push(char::from(alphabet[usize::from(byte) % alphabet.len()]));
            }
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_uses_only_the_alphabet() {
        let value = text(b"AB", 64);
        assert_eq!(value.len(), 64);
        assert!(value.bytes().all(|byte| byte == b'A' || byte == b'B'));
        assert_ne!(token("t_"), token("t_"));
    }
}
