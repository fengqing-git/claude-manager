//! The newest release as its signed pointer on the release site describes it
//! (`latest-<platform>.json`): verified with the release keys built into the app (never the
//! account server's), for this platform, with the one file name a release of that version can
//! have. The download address is built here from the repository and the version, never read
//! from anywhere.

use std::collections::BTreeMap;

use cm_model::Language;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use url::Url;

use super::version::Version;
use crate::auth::signed::{Signed, SignedError, Versioned};
use crate::releases::ReleaseConfig;

/// Larger than any build of the app.
pub(crate) const MAX_SIZE: u64 = 4 << 30;
/// Longest release notes in one language, in characters.
pub(crate) const MAX_NOTES: usize = 8000;
/// The languages notes are written in; Japanese readers get the English ones.
const NOTE_LANGUAGES: [&str; 3] = ["zh-TW", "zh-CN", "en"];

/// The signed pointer's payload (`typ: "latest"`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LatestPayload {
    pub(crate) v: u32,
    pub(crate) typ: String,
    pub(crate) version: String,
    /// `macos-arm64` or `windows-x64`.
    pub(crate) platform: String,
    /// The download's file name.
    pub(crate) file: String,
    pub(crate) size: u64,
    /// Lowercase hex.
    pub(crate) sha256: String,
    pub(crate) created_at: Timestamp,
    /// Plain text by language (`zh-TW`, `zh-CN`, `en`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) notes: Option<BTreeMap<String, String>>,
}

impl Versioned for LatestPayload {
    const TYP: &'static str = "latest";

    fn version(&self) -> u32 {
        self.v
    }

    fn typ(&self) -> &str {
        &self.typ
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum ReleaseError {
    #[error("the release pointer does not verify: {0}")]
    Signature(#[from] SignedError),
    #[error("the release is for {0}")]
    Platform(String),
    #[error("the release has an unusable {0}")]
    Invalid(&'static str),
}

/// A release whose pointer verified.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct VerifiedRelease {
    pub(crate) version: Version,
    pub(crate) notes: ReleaseNotes,
    pub(crate) published_at: Timestamp,
    pub(crate) url: Url,
    pub(crate) file: String,
    pub(crate) size: u64,
    pub(crate) sha256: [u8; 32],
}

impl VerifiedRelease {
    pub(crate) fn sha256_hex(&self) -> String {
        hex(&self.sha256)
    }
}

/// What changed, by language.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ReleaseNotes(BTreeMap<&'static str, String>);

impl ReleaseNotes {
    fn new(notes: Option<BTreeMap<String, String>>) -> Self {
        let mut notes = notes.unwrap_or_default();
        Self(
            NOTE_LANGUAGES
                .into_iter()
                .filter_map(|language| {
                    let text = notes.remove(language)?;
                    let text: String = text.trim().chars().take(MAX_NOTES).collect();
                    (!text.is_empty()).then_some((language, text))
                })
                .collect(),
        )
    }

    /// In `language`, or the closest one written.
    pub(crate) fn pick(&self, language: Language) -> String {
        let order: [&str; 3] = match language {
            Language::ZhTw => ["zh-TW", "zh-CN", "en"],
            Language::ZhCn => ["zh-CN", "zh-TW", "en"],
            Language::En | Language::Ja => ["en", "zh-TW", "zh-CN"],
        };
        order
            .iter()
            .find_map(|language| self.0.get(language))
            .cloned()
            .unwrap_or_default()
    }
}

/// The release `pointer` names, for `platform`.
pub(crate) fn verify(
    pointer: &Signed,
    releases: &ReleaseConfig,
    platform: &str,
) -> Result<VerifiedRelease, ReleaseError> {
    let document: LatestPayload = pointer.open(releases.keys())?;
    if document.platform != platform {
        return Err(ReleaseError::Platform(document.platform));
    }
    let version = Version::parse(&document.version).ok_or(ReleaseError::Invalid("version"))?;
    if document.size == 0 || document.size > MAX_SIZE {
        return Err(ReleaseError::Invalid("size"));
    }
    if Some(&document.file) != file_name(version, platform).as_ref() {
        return Err(ReleaseError::Invalid("file name"));
    }
    let sha256 = decode_sha256(&document.sha256).ok_or(ReleaseError::Invalid("digest"))?;
    let url = releases
        .download_url(&format!("v{version}"), &document.file)
        .ok_or(ReleaseError::Invalid("address"))?;
    Ok(VerifiedRelease {
        version,
        notes: ReleaseNotes::new(document.notes),
        published_at: document.created_at,
        url,
        file: document.file,
        size: document.size,
        sha256,
    })
}

/// The one name a release of `version` has on `platform`.
pub(crate) fn file_name(version: Version, platform: &str) -> Option<String> {
    match platform {
        "macos-arm64" => Some(format!("Claude-Manager-{version}-macos-arm64.zip")),
        "windows-x64" => Some(format!("Claude-Manager-{version}-windows-x64-setup.exe")),
        _ => None,
    }
}

fn decode_sha256(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64
        || !text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return None;
    }
    let mut bytes = [0_u8; 32];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[index * 2..index * 2 + 2], 16).ok()?;
    }
    Some(bytes)
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use ed25519_dalek::SigningKey;

    use super::*;
    use crate::auth::SigningKeys;
    use crate::auth::signed::VERSION;

    const PLATFORM: &str = "macos-arm64";

    fn key() -> SigningKey {
        SigningKey::from_bytes(&[11; 32])
    }

    fn releases() -> ReleaseConfig {
        let keys = SigningKeys::single(key().verifying_key().to_bytes()).unwrap();
        ReleaseConfig::new("https://github.com", "owner/repo", keys).unwrap()
    }

    fn payload() -> LatestPayload {
        LatestPayload {
            v: VERSION,
            typ: "latest".into(),
            version: "0.2.0".into(),
            platform: PLATFORM.into(),
            file: "Claude-Manager-0.2.0-macos-arm64.zip".into(),
            size: 1234,
            sha256: "ab".repeat(32),
            created_at: Timestamp::now(),
            notes: Some(BTreeMap::from([
                ("zh-TW".into(), "修正".into()),
                ("en".into(), " Fixes ".into()),
                ("fr".into(), "Corrections".into()),
            ])),
        }
    }

    fn sign(payload: &LatestPayload, key: &SigningKey) -> Signed {
        let keys = SigningKeys::single(key.verifying_key().to_bytes()).unwrap();
        Signed::sign(payload, keys.ids()[0], key)
    }

    #[test]
    fn accepts_what_a_release_key_signed() {
        let release = verify(&sign(&payload(), &key()), &releases(), PLATFORM).unwrap();
        assert_eq!(release.version.to_string(), "0.2.0");
        assert_eq!(release.sha256_hex(), "ab".repeat(32));
        assert_eq!(
            release.url.as_str(),
            "https://github.com/owner/repo/releases/download/v0.2.0/Claude-Manager-0.2.0-macos-arm64.zip"
        );
        assert_eq!(release.notes.pick(Language::ZhTw), "修正");
        assert_eq!(release.notes.pick(Language::ZhCn), "修正");
        assert_eq!(release.notes.pick(Language::En), "Fixes");
        assert_eq!(release.notes.pick(Language::Ja), "Fixes");
    }

    #[test]
    fn another_key_never_signs_releases() {
        let other = SigningKey::from_bytes(&[12; 32]);
        let error = verify(&sign(&payload(), &other), &releases(), PLATFORM).unwrap_err();
        assert!(matches!(error, ReleaseError::Signature(_)), "{error}");
    }

    #[test]
    fn refuses_whatever_disagrees() {
        let check = |change: &dyn Fn(&mut LatestPayload)| {
            let mut document = payload();
            change(&mut document);
            verify(&sign(&document, &key()), &releases(), PLATFORM)
        };
        assert!(check(&|_| {}).is_ok());
        assert!(matches!(
            check(&|document| document.platform = "windows-x64".into()),
            Err(ReleaseError::Platform(_))
        ));
        for change in [
            &|document: &mut LatestPayload| document.version = "0.3.0".into(),
            &|document: &mut LatestPayload| document.version = "0.2".into(),
            &|document: &mut LatestPayload| document.typ = "release".into(),
            &|document: &mut LatestPayload| document.typ = "components".into(),
            &|document: &mut LatestPayload| document.v = 2,
            &|document: &mut LatestPayload| document.sha256 = "AB".repeat(32),
            &|document: &mut LatestPayload| document.sha256 = "ab".repeat(31),
            &|document: &mut LatestPayload| document.file = "../x.zip".into(),
            &|document: &mut LatestPayload| {
                document.file = "Claude-Manager-0.2.0-windows-x64-setup.exe".into();
            },
            &|document: &mut LatestPayload| {
                document.file = "Claude-Manager-0.2.0-macos-arm64.zip.exe".into()
            },
            &|document: &mut LatestPayload| document.size = 0,
            &|document: &mut LatestPayload| document.size = MAX_SIZE + 1,
        ] as [&dyn Fn(&mut LatestPayload); 12]
        {
            assert!(check(change).is_err());
        }
        let tampered = {
            let mut pointer = sign(&payload(), &key());
            let mut other = payload();
            other.sha256 = "cd".repeat(32);
            pointer.payload = sign(&other, &key()).payload;
            pointer
        };
        assert!(matches!(
            verify(&tampered, &releases(), PLATFORM),
            Err(ReleaseError::Signature(_))
        ));
    }

    /// A pointer as the release pipeline writes it: compact JSON with non-ASCII as is, in
    /// unpadded base64url, signed over exactly those bytes.
    #[test]
    fn accepts_the_pipelines_bytes() {
        use base64::Engine;
        use base64::engine::general_purpose::URL_SAFE_NO_PAD;
        use ed25519_dalek::Signer;
        let text = format!(
            r#"{{"v":1,"typ":"latest","version":"0.2.0","platform":"macos-arm64","file":"Claude-Manager-0.2.0-macos-arm64.zip","size":1234,"sha256":"{}","createdAt":"2026-11-28T08:00:00Z","notes":{{"zh-TW":"- 更快\n- 更穩","en":"- Faster"}}}}"#,
            "ab".repeat(32)
        );
        let keys = SigningKeys::single(key().verifying_key().to_bytes()).unwrap();
        let pointer = Signed {
            payload: URL_SAFE_NO_PAD.encode(text.as_bytes()),
            signature: URL_SAFE_NO_PAD.encode(key().sign(text.as_bytes()).to_bytes()),
            key_id: keys.ids()[0].to_owned(),
        };
        let release = verify(&pointer, &releases(), PLATFORM).unwrap();
        assert_eq!(release.notes.pick(Language::ZhTw), "- 更快\n- 更穩");
        assert_eq!(release.notes.pick(Language::ZhCn), "- 更快\n- 更穩");
        assert_eq!(release.size, 1234);
    }

    #[test]
    fn windows_releases_are_setup_programs() {
        let mut document = payload();
        document.platform = "windows-x64".into();
        document.file = "Claude-Manager-0.2.0-windows-x64-setup.exe".into();
        let release = verify(&sign(&document, &key()), &releases(), "windows-x64").unwrap();
        assert!(
            release
                .url
                .as_str()
                .ends_with("/v0.2.0/Claude-Manager-0.2.0-windows-x64-setup.exe")
        );
    }

    #[test]
    fn notes_are_optional_bounded_and_fall_back() {
        let mut document = payload();
        document.notes = None;
        let release = verify(&sign(&document, &key()), &releases(), PLATFORM).unwrap();
        assert_eq!(release.notes.pick(Language::ZhTw), "");
        document.notes = Some(BTreeMap::from([(
            "zh-CN".into(),
            "长".repeat(MAX_NOTES + 10),
        )]));
        let release = verify(&sign(&document, &key()), &releases(), PLATFORM).unwrap();
        assert_eq!(release.notes.pick(Language::Ja).chars().count(), MAX_NOTES);
        assert_eq!(
            release.notes.pick(Language::ZhTw).chars().count(),
            MAX_NOTES
        );
        let null_notes = serde_json::json!({
            "v": 1, "typ": "latest", "version": "0.2.0", "platform": PLATFORM,
            "file": "Claude-Manager-0.2.0-macos-arm64.zip", "size": 1, "sha256": "ab".repeat(32),
            "createdAt": "2026-11-28T00:00:00Z", "notes": null
        });
        let keys = SigningKeys::single(key().verifying_key().to_bytes()).unwrap();
        let pointer = Signed::sign(&null_notes, keys.ids()[0], &key());
        assert!(verify(&pointer, &releases(), PLATFORM).is_ok());
    }
}
