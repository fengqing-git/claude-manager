//! Collapse tags (remote.md, 通知): one per conversation, or per account for what is about the
//! account, keyed with the pairings' salt so that the server and the push services cannot tell
//! which conversation a notification is about. It stays the same when push keys rotate.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use cm_remote::ComputerId;
use hmac::{Hmac, KeyInit, Mac};

/// Characters of the tag: 132 bits of the HMAC.
const TAG_LEN: usize = 22;

/// The tag for the conversation or account whose UUID is `subject`.
pub(crate) fn collapse_tag(salt: &[u8], computer: &ComputerId, subject: &[u8; 16]) -> String {
    let Ok(mut mac) = Hmac::<sha2::Sha256>::new_from_slice(salt) else {
        // HMAC takes a key of any length; this is never reached.
        return "x".repeat(TAG_LEN);
    };
    mac.update(computer.as_bytes());
    mac.update(subject);
    let digest = mac.finalize().into_bytes();
    let mut tag = URL_SAFE_NO_PAD.encode(digest);
    tag.truncate(TAG_LEN);
    tag
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tag_names_one_conversation_and_hides_it() {
        let computer = ComputerId::from_bytes([1; 16]);
        let salt = [9u8; 32];
        let one = collapse_tag(&salt, &computer, &[3; 16]);
        assert_eq!(one.len(), TAG_LEN);
        assert_eq!(one, collapse_tag(&salt, &computer, &[3; 16]));
        assert_ne!(one, collapse_tag(&salt, &computer, &[4; 16]));
        assert_ne!(one, collapse_tag(&[8u8; 32], &computer, &[3; 16]));
        assert!(
            one.bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
        );
        assert!(cm_remote::push_collapse_id(&computer, &one).is_ok());
    }
}
