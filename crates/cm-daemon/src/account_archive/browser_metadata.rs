use cm_platform::BrowserEncryptionKey;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use zeroize::Zeroizing;

use super::error::{Result, require};

pub(super) const PROFILE_FORMAT_VERSION: u32 = 1;
/// The bundled core's major version, written into every export.
pub(super) const CHROMIUM_MAJOR: u32 = 158;
/// The oldest core whose exported profiles the bundled core still opens.
const OLDEST_CHROMIUM_MAJOR: u32 = 156;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ArchivedBrowser {
    #[serde(with = "seed")]
    pub seed: Zeroizing<[u8; 32]>,
    pub algorithm_version: u32,
    pub encryption_version: u32,
    #[serde(with = "key")]
    pub key: BrowserEncryptionKey,
    pub profile_present: bool,
    pub profile_format_version: u32,
    pub chromium_major: u32,
}

impl ArchivedBrowser {
    pub fn validate(&self) -> Result<()> {
        require(
            cm_store::is_supported_browser_fingerprint_version(self.algorithm_version)
                && self.encryption_version == cm_store::BROWSER_ENCRYPTION_VERSION
                && self.profile_format_version == PROFILE_FORMAT_VERSION
                && (OLDEST_CHROMIUM_MAJOR..=CHROMIUM_MAJOR).contains(&self.chromium_major),
            "unsupported browser identity or profile format",
        )
    }
}

impl std::fmt::Debug for ArchivedBrowser {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ArchivedBrowser")
            .field("algorithm_version", &self.algorithm_version)
            .field("encryption_version", &self.encryption_version)
            .field("profile_present", &self.profile_present)
            .field("profile_format_version", &self.profile_format_version)
            .field("chromium_major", &self.chromium_major)
            .finish_non_exhaustive()
    }
}

mod seed {
    use super::*;

    pub fn serialize<S: Serializer>(
        value: &Zeroizing<[u8; 32]>,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        value.as_slice().serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Zeroizing<[u8; 32]>, D::Error> {
        <[u8; 32]>::deserialize(deserializer).map(Zeroizing::new)
    }
}

mod key {
    use super::*;

    pub fn serialize<S: Serializer>(
        value: &BrowserEncryptionKey,
        serializer: S,
    ) -> std::result::Result<S::Ok, S::Error> {
        value.as_bytes().serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<BrowserEncryptionKey, D::Error> {
        let bytes = Zeroizing::new(<[u8; 32]>::deserialize(deserializer)?);
        Ok(BrowserEncryptionKey::from_bytes(*bytes))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(super) fn metadata(profile_present: bool) -> ArchivedBrowser {
        ArchivedBrowser {
            seed: Zeroizing::new([113; 32]),
            algorithm_version: cm_store::BROWSER_FINGERPRINT_VERSION,
            encryption_version: cm_store::BROWSER_ENCRYPTION_VERSION,
            key: BrowserEncryptionKey::from_bytes([227; 32]),
            profile_present,
            profile_format_version: PROFILE_FORMAT_VERSION,
            chromium_major: CHROMIUM_MAJOR,
        }
    }

    #[test]
    fn portable_secrets_roundtrip_without_debug_disclosure() {
        let original = metadata(false);
        let encoded = Zeroizing::new(serde_json::to_vec(&original).unwrap());
        let decoded: ArchivedBrowser = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(decoded.seed.as_slice(), original.seed.as_slice());
        assert_eq!(decoded.key.as_bytes(), original.key.as_bytes());
        assert!(decoded.validate().is_ok());
        let debug = format!("{decoded:?}");
        assert!(!debug.contains("113"));
        assert!(!debug.contains("227"));
        assert!(!debug.contains("seed"));
        assert!(!debug.contains("key"));
    }

    #[test]
    fn preserves_both_supported_algorithms_and_rejects_unknown_versions() {
        for version in [1, 2] {
            let mut original = metadata(false);
            original.algorithm_version = version;
            let encoded = Zeroizing::new(serde_json::to_vec(&original).unwrap());
            let decoded: ArchivedBrowser = serde_json::from_slice(&encoded).unwrap();
            decoded.validate().unwrap();
            assert_eq!(decoded.algorithm_version, version);
            assert_eq!(decoded.seed.as_slice(), original.seed.as_slice());
        }
        for version in [0, 3, u32::MAX] {
            let mut original = metadata(false);
            original.algorithm_version = version;
            assert!(original.validate().is_err());
        }
    }

    #[test]
    fn accepts_profiles_from_older_cores_but_never_from_newer_ones() {
        for (major, accepted) in [
            (OLDEST_CHROMIUM_MAJOR - 1, false),
            (OLDEST_CHROMIUM_MAJOR, true),
            (CHROMIUM_MAJOR, true),
            (CHROMIUM_MAJOR + 1, false),
        ] {
            let mut original = metadata(true);
            original.chromium_major = major;
            assert_eq!(original.validate().is_ok(), accepted, "{major}");
        }
    }

    #[test]
    fn rejects_wrong_key_length_missing_key_and_unknown_formats() {
        let original = metadata(true);
        let mut json = serde_json::to_value(&original).unwrap();
        json["key"] = serde_json::json!([1, 2, 3]);
        assert!(serde_json::from_value::<ArchivedBrowser>(json).is_err());
        let mut json = serde_json::to_value(&original).unwrap();
        json.as_object_mut().unwrap().remove("key");
        assert!(serde_json::from_value::<ArchivedBrowser>(json).is_err());
        for field in [
            "algorithm_version",
            "encryption_version",
            "profile_format_version",
            "chromium_major",
        ] {
            let mut json = serde_json::to_value(&original).unwrap();
            json[field] = serde_json::json!(0);
            assert!(
                serde_json::from_value::<ArchivedBrowser>(json)
                    .unwrap()
                    .validate()
                    .is_err(),
                "{field}"
            );
        }
    }
}
