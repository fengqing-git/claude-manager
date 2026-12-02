//! Chromium's cookie encryption (QUOTAS 9.10). macOS: `v10` AES-128-CBC, IV of 16 spaces, key
//! PBKDF2-HMAC-SHA1 of the keychain's "Safe Storage" password. Windows: `v10`/`v11` AES-256-GCM
//! with the profile's DPAPI-wrapped key; `v20` (app-bound) cannot be read by a user program.
//! Since Chrome 130 (`meta.version` ≥ 24) the plaintext starts with the SHA-256 of `host_key`.

use zeroize::Zeroizing;

#[cfg(any(windows, test))]
use base64::Engine as _;

/// The `meta` version from which values start with the host's hash.
const HOST_HASH_VERSION: i64 = 24;
const HOST_HASH_BYTES: usize = 32;
#[cfg(any(not(windows), test))]
pub(super) const MAC_ITERATIONS: u32 = 1003;
#[cfg(any(not(windows), test))]
const SALT: &[u8] = b"saltysalt";
#[cfg(any(windows, test))]
const NONCE_BYTES: usize = 12;
#[cfg(any(windows, test))]
const TAG_BYTES: usize = 16;
#[cfg(any(windows, test))]
const DPAPI_PREFIX: &[u8] = b"DPAPI";

/// `v10` or `v11`: the versions a user program can decrypt.
pub(super) fn is_readable_version(blob: &[u8]) -> bool {
    blob.starts_with(b"v10") || blob.starts_with(b"v11")
}

/// PBKDF2-HMAC-SHA1(password, `saltysalt`, iterations, 16 bytes).
#[cfg(any(not(windows), test))]
pub(super) fn cbc_key(password: &[u8], iterations: u32) -> Zeroizing<[u8; 16]> {
    let mut key = Zeroizing::new([0_u8; 16]);
    pbkdf2::pbkdf2_hmac::<sha1::Sha1>(password, SALT, iterations, &mut *key);
    key
}

/// A `v10`/`v11` value under AES-128-CBC; `None` for any other version or a bad padding.
#[cfg(any(not(windows), test))]
pub(super) fn decrypt_cbc(
    blob: &[u8],
    key: &[u8; 16],
    meta_version: i64,
) -> Option<Zeroizing<String>> {
    use cbc::cipher::{BlockModeDecrypt, KeyIvInit, block_padding::Pkcs7};

    if !is_readable_version(blob) {
        return None;
    }
    let mut body = Zeroizing::new(blob[3..].to_vec());
    if body.is_empty() || !body.len().is_multiple_of(16) {
        return None;
    }
    let decryptor = cbc::Decryptor::<aes::Aes128>::new(key.into(), &[b' '; 16].into());
    let length = decryptor.decrypt_padded::<Pkcs7>(&mut body).ok()?.len();
    body.truncate(length);
    plaintext(body, meta_version)
}

/// A `v10`/`v11` value under AES-256-GCM: a 12-byte nonce after the prefix, then the
/// ciphertext and its 16-byte tag.
#[cfg(any(windows, test))]
pub(super) fn decrypt_gcm(
    blob: &[u8],
    key: &[u8; 32],
    meta_version: i64,
) -> Option<Zeroizing<String>> {
    use aes_gcm::aead::{Aead, KeyInit};

    if !is_readable_version(blob) || blob.len() < 3 + NONCE_BYTES + TAG_BYTES {
        return None;
    }
    let (nonce, sealed) = blob[3..].split_at(NONCE_BYTES);
    let cipher = aes_gcm::Aes256Gcm::new(key.into());
    let nonce = aes_gcm::aead::Nonce::<aes_gcm::Aes256Gcm>::try_from(nonce).ok()?;
    let opened = Zeroizing::new(cipher.decrypt(&nonce, sealed).ok()?);
    plaintext(opened, meta_version)
}

/// `Local State`'s `os_crypt.encrypted_key`, base64-decoded with its `DPAPI` prefix dropped:
/// what DPAPI unwraps into the profile's cookie key.
#[cfg(any(windows, test))]
pub(super) fn wrapped_key(local_state: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    #[derive(serde::Deserialize)]
    struct State {
        os_crypt: Option<OsCrypt>,
    }
    #[derive(serde::Deserialize)]
    struct OsCrypt {
        encrypted_key: Option<String>,
    }
    let state: State = serde_json::from_slice(local_state).ok()?;
    let encoded = Zeroizing::new(state.os_crypt?.encrypted_key?);
    let decoded = Zeroizing::new(
        base64::engine::general_purpose::STANDARD
            .decode(encoded.trim())
            .ok()?,
    );
    let wrapped = decoded.strip_prefix(DPAPI_PREFIX)?;
    (!wrapped.is_empty()).then(|| Zeroizing::new(wrapped.to_vec()))
}

fn plaintext(bytes: Zeroizing<Vec<u8>>, meta_version: i64) -> Option<Zeroizing<String>> {
    let value = if meta_version >= HOST_HASH_VERSION {
        bytes.get(HOST_HASH_BYTES..)?
    } else {
        &bytes[..]
    };
    let text = std::str::from_utf8(value).ok()?;
    Some(Zeroizing::new(text.to_owned()))
}

#[cfg(test)]
pub(super) mod tests {
    use aes_gcm::aead::{Aead, KeyInit};
    use cbc::cipher::{BlockModeEncrypt, KeyIvInit, block_padding::Pkcs7};
    use sha2::{Digest, Sha256};

    use super::*;

    fn hex(text: &str) -> Vec<u8> {
        (0..text.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&text[at..at + 2], 16).unwrap())
            .collect()
    }

    /// What Chrome on macOS stores: `v10` + AES-128-CBC of (host hash +) the value.
    pub(in crate::team::agent_quota::vendor) fn encrypt_cbc(
        value: &str,
        password: &str,
        host: Option<&str>,
    ) -> Vec<u8> {
        let mut plain = host
            .map(|host| Sha256::digest(host.as_bytes()).to_vec())
            .unwrap_or_default();
        plain.extend_from_slice(value.as_bytes());
        let key = cbc_key(password.as_bytes(), MAC_ITERATIONS);
        let length = plain.len();
        plain.resize(length + 16 - length % 16, 0);
        let sealed = cbc::Encryptor::<aes::Aes128>::new((&*key).into(), &[b' '; 16].into())
            .encrypt_padded::<Pkcs7>(&mut plain, length)
            .unwrap();
        [b"v10".as_slice(), sealed].concat()
    }

    /// What Chrome on Windows stores: `v10` + nonce + AES-256-GCM of (host hash +) the value.
    pub(in crate::team::agent_quota::vendor) fn encrypt_gcm(
        value: &str,
        key: &[u8; 32],
        host: Option<&str>,
        prefix: &[u8],
    ) -> Vec<u8> {
        let mut plain = host
            .map(|host| Sha256::digest(host.as_bytes()).to_vec())
            .unwrap_or_default();
        plain.extend_from_slice(value.as_bytes());
        let nonce = [7_u8; 12];
        let sealed = aes_gcm::Aes256Gcm::new(key.into())
            .encrypt(
                &aes_gcm::aead::Nonce::<aes_gcm::Aes256Gcm>::try_from(&nonce[..]).unwrap(),
                plain.as_slice(),
            )
            .unwrap();
        [prefix, &nonce, &sealed].concat()
    }

    #[test]
    fn macos_values_decrypt_like_the_reference_vectors() {
        // spec/fixtures/quota-cases.json `vendors.cookies`, made with openssl.
        let key = cbc_key(b"mac-safe-storage-password", MAC_ITERATIONS);
        let plain = decrypt_cbc(&hex("7631305e0374686d6a83eecf38c2ce7dd7552a"), &key, 23);
        assert_eq!(
            plain.as_deref().map(String::as_str),
            Some("qoder-session-1")
        );
        let hashed = hex(
            "76313029a6c029cb944196fb8cf0ff5ec8692452640c38e1e0db949b7cae93a3bfa93e2d032448f507cf88b39c7a4b7802b5ef",
        );
        assert_eq!(
            decrypt_cbc(&hashed, &key, 24)
                .as_deref()
                .map(String::as_str),
            Some("qoder-session-2"),
            "the host's hash is dropped from version 24 on"
        );
        let linux = cbc_key(b"peanuts", 1);
        assert_eq!(
            decrypt_cbc(&hex("763130cf541b5310c45dabb5989e33f6b59c2c"), &linux, 23)
                .as_deref()
                .map(String::as_str),
            Some("wb-session")
        );
        assert_eq!(
            decrypt_cbc(&hashed, &cbc_key(b"wrong", MAC_ITERATIONS), 24),
            None
        );
    }

    #[test]
    fn cbc_round_trips_and_refuses_other_versions() {
        let blob = encrypt_cbc("sid-value", "pw", Some(".qoder.com"));
        let key = cbc_key(b"pw", MAC_ITERATIONS);
        assert_eq!(
            decrypt_cbc(&blob, &key, 24).as_deref().map(String::as_str),
            Some("sid-value")
        );
        let plain = encrypt_cbc("sid-value", "pw", None);
        assert_eq!(
            decrypt_cbc(&plain, &key, 23).as_deref().map(String::as_str),
            Some("sid-value")
        );
        let mut v20 = blob.clone();
        v20[..3].copy_from_slice(b"v20");
        assert_eq!(decrypt_cbc(&v20, &key, 24), None);
        assert_eq!(decrypt_cbc(b"v10", &key, 24), None);
        assert_eq!(decrypt_cbc(b"v10short", &key, 24), None);
    }

    #[test]
    fn windows_values_decrypt_the_gcm_vector_and_skip_v20() {
        // `GCM_VECTOR` of spec/tools/quota_vendors.py.
        let key: [u8; 32] = std::array::from_fn(|at| u8::try_from(at).unwrap());
        let nonce: Vec<u8> = (0..12).map(|at| 0xA0 + at).collect();
        let sealed =
            hex("957d0f5e2ca46c820506eafe6415afb519c97466f3db370979330478b4637df5c1fcbcfa51a6ed7b");
        let blob = [b"v10".as_slice(), &nonce, &sealed].concat();
        assert_eq!(
            decrypt_gcm(&blob, &key, 23).as_deref().map(String::as_str),
            Some("session=gcm-cookie-value")
        );
        let v11 = [b"v11".as_slice(), &nonce, &sealed].concat();
        assert!(decrypt_gcm(&v11, &key, 23).is_some());
        let v20 = [b"v20".as_slice(), &nonce, &sealed].concat();
        assert_eq!(decrypt_gcm(&v20, &key, 23), None);
        let hashed = encrypt_gcm("gcm-hashed", &key, Some("qoder.com"), b"v10");
        assert_eq!(
            decrypt_gcm(&hashed, &key, 24)
                .as_deref()
                .map(String::as_str),
            Some("gcm-hashed")
        );
        assert_eq!(
            decrypt_gcm(&hashed, &[9; 32], 24),
            None,
            "the tag is checked"
        );
        assert_eq!(decrypt_gcm(b"v10tooshort", &key, 24), None);
    }

    #[test]
    fn the_local_state_key_drops_its_dpapi_prefix() {
        let encoded = base64::engine::general_purpose::STANDARD.encode(b"DPAPIwrapped-bytes");
        let state = format!(r#"{{"os_crypt":{{"encrypted_key":"{encoded}"}},"other":1}}"#);
        assert_eq!(
            wrapped_key(state.as_bytes()).as_deref().map(Vec::as_slice),
            Some(&b"wrapped-bytes"[..])
        );
        let unprefixed = base64::engine::general_purpose::STANDARD.encode(b"wrapped-bytes");
        let state = format!(r#"{{"os_crypt":{{"encrypted_key":"{unprefixed}"}}}}"#);
        assert_eq!(wrapped_key(state.as_bytes()), None);
        assert_eq!(wrapped_key(br#"{"os_crypt":{}}"#), None);
        assert_eq!(wrapped_key(b"{"), None);
    }

    #[test]
    fn a_hashed_value_shorter_than_the_hash_is_refused() {
        let key = cbc_key(b"pw", MAC_ITERATIONS);
        assert_eq!(
            decrypt_cbc(&encrypt_cbc("short", "pw", None), &key, 24),
            None
        );
    }
}
