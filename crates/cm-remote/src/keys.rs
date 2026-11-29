use std::fmt;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use curve25519_dalek::montgomery::MontgomeryPoint;
use zeroize::Zeroizing;

use crate::error::Error;
use crate::random;

pub const KEY_LEN: usize = 32;

/// A device's long-term X25519 public key. It is how a computer and a phone recognise each other.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct PublicKey([u8; KEY_LEN]);

impl PublicKey {
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, Error> {
        random::exact(bytes).map(Self)
    }

    pub(crate) const fn from_array(bytes: [u8; KEY_LEN]) -> Self {
        Self(bytes)
    }

    pub fn as_bytes(&self) -> &[u8; KEY_LEN] {
        &self.0
    }
}

impl fmt::Debug for PublicKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "PublicKey({})", URL_SAFE_NO_PAD.encode(self.0))
    }
}

/// A device's long-term key pair. The private half never leaves the device: the daemon keeps it
/// in the system keychain, the phone under its keystore.
pub struct StaticKeypair {
    private: Zeroizing<[u8; KEY_LEN]>,
    public: PublicKey,
}

impl StaticKeypair {
    pub fn generate() -> Result<Self, Error> {
        Ok(Self::from_private(random::secret_bytes()?))
    }

    pub fn from_private_bytes(bytes: &[u8]) -> Result<Self, Error> {
        random::exact_secret(bytes).map(Self::from_private)
    }

    fn from_private(private: Zeroizing<[u8; KEY_LEN]>) -> Self {
        let public = PublicKey(MontgomeryPoint::mul_base_clamped(*private).to_bytes());
        Self { private, public }
    }

    pub fn public(&self) -> PublicKey {
        self.public
    }

    /// For the platform's secure storage only.
    pub fn private_bytes(&self) -> &[u8; KEY_LEN] {
        &self.private
    }
}

impl fmt::Debug for StaticKeypair {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("StaticKeypair")
            .field("public", &self.public)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restores_the_same_public_key_from_the_private_bytes() {
        let keys = StaticKeypair::generate().unwrap();
        let restored = StaticKeypair::from_private_bytes(keys.private_bytes()).unwrap();
        assert_eq!(restored.public(), keys.public());
    }

    #[test]
    fn matches_the_rfc_7748_test_vector() {
        let private = [
            0x77, 0x07, 0x6d, 0x0a, 0x73, 0x18, 0xa5, 0x7d, 0x3c, 0x16, 0xc1, 0x72, 0x51, 0xb2,
            0x66, 0x45, 0xdf, 0x4c, 0x2f, 0x87, 0xeb, 0xc0, 0x99, 0x2a, 0xb1, 0x77, 0xfb, 0xa5,
            0x1d, 0xb9, 0x2c, 0x2a,
        ];
        let public = [
            0x85, 0x20, 0xf0, 0x09, 0x89, 0x30, 0xa7, 0x54, 0x74, 0x8b, 0x7d, 0xdc, 0xb4, 0x3e,
            0xf7, 0x5a, 0x0d, 0xbf, 0x3a, 0x0d, 0x26, 0x38, 0x1a, 0xf4, 0xeb, 0xa4, 0xa9, 0x8e,
            0xaa, 0x9b, 0x4e, 0x6a,
        ];
        let keys = StaticKeypair::from_private_bytes(&private).unwrap();
        assert_eq!(keys.public().as_bytes(), &public);
    }

    #[test]
    fn rejects_a_key_of_the_wrong_length() {
        assert!(matches!(
            PublicKey::from_bytes(&[0u8; 31]),
            Err(Error::KeyLength {
                expected: 32,
                actual: 31
            })
        ));
    }

    #[test]
    fn debug_output_leaves_the_private_key_out() {
        let keys = StaticKeypair::from_private_bytes(&[7u8; KEY_LEN]).unwrap();
        let private = URL_SAFE_NO_PAD.encode([7u8; KEY_LEN]);
        assert!(!format!("{keys:?}").contains(&private));
    }
}
