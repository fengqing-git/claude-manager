//! Fixed-size digests (written as lowercase hex) and the running hashers
//! that check downloads against them.

use std::fmt;
use std::str::FromStr;

use sha2::{Digest, Sha256, Sha512};

use super::ImageError;

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Sha512Digest([u8; 64]);

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Sha256Digest([u8; 32]);

impl Sha512Digest {
    pub(crate) fn from_slice(bytes: &[u8]) -> Option<Self> {
        bytes.try_into().ok().map(Self)
    }
}

impl Sha256Digest {
    pub(crate) fn from_slice(bytes: &[u8]) -> Option<Self> {
        bytes.try_into().ok().map(Self)
    }
}

impl FromStr for Sha512Digest {
    type Err = ImageError;

    fn from_str(hex: &str) -> Result<Self, Self::Err> {
        decode_hex(hex)
            .map(Self)
            .ok_or_else(|| invalid_hex(hex, "SHA-512"))
    }
}

impl FromStr for Sha256Digest {
    type Err = ImageError;

    fn from_str(hex: &str) -> Result<Self, Self::Err> {
        decode_hex(hex)
            .map(Self)
            .ok_or_else(|| invalid_hex(hex, "SHA-256"))
    }
}

impl fmt::Display for Sha512Digest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_hex(&self.0, formatter)
    }
}

impl fmt::Display for Sha256Digest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_hex(&self.0, formatter)
    }
}

impl fmt::Debug for Sha512Digest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Sha512Digest({self})")
    }
}

impl fmt::Debug for Sha256Digest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Sha256Digest({self})")
    }
}

/// What a downloaded archive must hash to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveDigest {
    Sha512(Sha512Digest),
    Sha256(Sha256Digest),
}

impl ArchiveDigest {
    pub(crate) fn hasher(self) -> DigestHasher {
        match self {
            Self::Sha512(_) => DigestHasher::Sha512(Sha512::new()),
            Self::Sha256(_) => DigestHasher::Sha256(Sha256::new()),
        }
    }
}

/// A running hash using the algorithm of the `ArchiveDigest` that made it.
pub(crate) enum DigestHasher {
    Sha512(Sha512),
    Sha256(Sha256),
}

impl DigestHasher {
    pub(crate) fn update(&mut self, bytes: &[u8]) {
        match self {
            Self::Sha512(hasher) => hasher.update(bytes),
            Self::Sha256(hasher) => hasher.update(bytes),
        }
    }

    pub(crate) fn matches(self, expected: ArchiveDigest) -> bool {
        match (self, expected) {
            (Self::Sha512(hasher), ArchiveDigest::Sha512(digest)) => {
                Sha512Digest::from_slice(&hasher.finalize()) == Some(digest)
            }
            (Self::Sha256(hasher), ArchiveDigest::Sha256(digest)) => {
                Sha256Digest::from_slice(&hasher.finalize()) == Some(digest)
            }
            _ => false,
        }
    }
}

fn decode_hex<const N: usize>(hex: &str) -> Option<[u8; N]> {
    if hex.len() != N * 2 {
        return None;
    }
    let mut bytes = [0u8; N];
    let (pairs, _) = hex.as_bytes().as_chunks::<2>();
    for (byte, [high, low]) in bytes.iter_mut().zip(pairs) {
        let high = char::from(*high).to_digit(16)?;
        let low = char::from(*low).to_digit(16)?;
        *byte = u8::try_from((high << 4) | low).ok()?;
    }
    Some(bytes)
}

fn write_hex(bytes: &[u8], formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
    bytes
        .iter()
        .try_for_each(|byte| write!(formatter, "{byte:02x}"))
}

fn invalid_hex(hex: &str, algorithm: &str) -> ImageError {
    ImageError::Checksums(format!("{hex:?} is not a {algorithm} hex digest"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digests_round_trip_through_lowercase_hex() {
        let hex = "0f".repeat(64);
        assert_eq!(hex.parse::<Sha512Digest>().unwrap().to_string(), hex);
        let hex = "a1".repeat(32);
        assert_eq!(hex.parse::<Sha256Digest>().unwrap().to_string(), hex);
        let upper = "A1B2".repeat(16);
        assert_eq!(
            upper.parse::<Sha256Digest>().unwrap().to_string(),
            upper.to_ascii_lowercase()
        );
    }

    #[test]
    fn rejects_malformed_hex() {
        for hex in [
            String::new(),
            "ab".repeat(31),
            "ab".repeat(33),
            "zz".repeat(32),
            "+f".repeat(32),
            format!("{}é", "a".repeat(62)),
        ] {
            assert!(hex.parse::<Sha256Digest>().is_err(), "{hex}");
        }
        assert!("ab".repeat(32).parse::<Sha512Digest>().is_err());
    }

    #[test]
    fn hasher_matches_only_its_own_algorithm() {
        let sha256 =
            ArchiveDigest::Sha256(Sha256Digest::from_slice(&Sha256::digest(b"x")).unwrap());
        let sha512 =
            ArchiveDigest::Sha512(Sha512Digest::from_slice(&Sha512::digest(b"x")).unwrap());
        for expected in [sha256, sha512] {
            let mut hasher = expected.hasher();
            hasher.update(b"x");
            assert!(hasher.matches(expected));
            let mut hasher = expected.hasher();
            hasher.update(b"y");
            assert!(!hasher.matches(expected));
        }
        assert!(!sha256.hasher().matches(sha512));
    }

    #[test]
    fn debug_names_the_algorithm() {
        let digest: Sha256Digest = "00".repeat(32).parse().unwrap();
        assert_eq!(
            format!("{digest:?}"),
            format!("Sha256Digest({})", "0".repeat(64))
        );
    }
}
