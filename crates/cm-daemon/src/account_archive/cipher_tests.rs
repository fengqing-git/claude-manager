//! The cipher of account copies, checked against an independent implementation, because the
//! Mac build picks its fast NEON code with a build flag (`.cargo/config.toml`) and a copy made
//! with one must open with the other.

use sha2::{Digest, Sha256};

#[test]
fn chacha20_poly1305_matches_an_independent_implementation() {
    let key: [u8; 32] = std::array::from_fn(|index| index as u8);
    // Longer than the four blocks the vector code handles at once, and not a multiple of them.
    let plaintext: Vec<u8> = (0..64 * 1024 + 77)
        .map(|index: usize| (index.wrapping_mul(31) + 7) as u8)
        .collect();
    let ciphertext = age_core::primitives::aead_encrypt(&key, &plaintext);
    assert_eq!(ciphertext.len(), plaintext.len() + 16);
    // OpenSSL's ChaCha20-Poly1305 (Python `cryptography`) with a zero nonce and no data.
    assert_eq!(
        super::files::hex(&Sha256::digest(&ciphertext)),
        "d4036d1b34a1c54d09cf256e76a6cd2100fc568f9f73485e8b3c506cf3b98b42"
    );
    let opened = age_core::primitives::aead_decrypt(&key, plaintext.len(), &ciphertext).unwrap();
    assert_eq!(opened, plaintext);
}
