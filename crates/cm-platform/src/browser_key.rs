use zeroize::Zeroizing;

/// The portable account key; operating-system protection belongs to `SecretStore`.
pub struct BrowserEncryptionKey(Zeroizing<[u8; 32]>);

impl BrowserEncryptionKey {
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(Zeroizing::new(bytes))
    }

    pub fn as_bytes(&self) -> &[u8; 32] {
        &self.0
    }
}

impl Clone for BrowserEncryptionKey {
    fn clone(&self) -> Self {
        Self::from_bytes(*self.0)
    }
}

impl std::fmt::Debug for BrowserEncryptionKey {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("BrowserEncryptionKey([REDACTED])")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_never_discloses_key_material() {
        let key = BrowserEncryptionKey::from_bytes([117; 32]);
        assert_eq!(format!("{key:?}"), "BrowserEncryptionKey([REDACTED])");
        assert_eq!(key.clone().as_bytes(), &[117; 32]);
    }
}
