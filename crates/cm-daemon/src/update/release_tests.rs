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
        patches: None,
    }
}

fn patch(from: &str) -> PatchPayload {
    PatchPayload {
        from: from.into(),
        file: format!("Claude-Manager-0.2.0-macos-arm64-from-{from}.cmpatch"),
        size: 12,
        sha256: "cd".repeat(32),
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
    assert_eq!(release.whole.sha256_hex(), "ab".repeat(32));
    assert!(release.patches.is_empty());
    assert_eq!(
        release.whole.url.as_str(),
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
    assert_eq!(release.whole.size, 1234);
}

#[test]
fn windows_releases_are_setup_programs() {
    let mut document = payload();
    document.platform = "windows-x64".into();
    document.file = "Claude-Manager-0.2.0-windows-x64-setup.exe".into();
    let release = verify(&sign(&document, &key()), &releases(), "windows-x64").unwrap();
    assert!(
        release
            .whole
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

#[test]
fn lists_the_patches_from_earlier_versions() {
    let mut document = payload();
    document.patches = Some(vec![patch("0.1.9"), patch("0.1.8")]);
    let release = verify(&sign(&document, &key()), &releases(), PLATFORM).unwrap();
    assert_eq!(release.patches.len(), 2);
    let from = Version::parse("0.1.9").unwrap();
    let found = release.patch_for(from, PLATFORM).unwrap();
    assert_eq!(found.file.size, 12);
    assert_eq!(found.file.sha256_hex(), "cd".repeat(32));
    assert_eq!(
        found.file.url.as_str(),
        "https://github.com/owner/repo/releases/download/v0.2.0/Claude-Manager-0.2.0-macos-arm64-from-0.1.9.cmpatch"
    );
    assert!(
        release
            .patch_for(Version::parse("0.1.7").unwrap(), PLATFORM)
            .is_none()
    );
    // The whole release is still what the pointer names.
    assert_eq!(release.whole.file, "Claude-Manager-0.2.0-macos-arm64.zip");
}

#[test]
fn a_patch_list_that_does_not_check_out_is_ignored() {
    type Change = dyn Fn(&mut Vec<PatchPayload>);
    let changes: [&Change; 9] = [
        &|patches| patches[0].from = "0.2.0".into(),
        &|patches| patches[0].from = "0.3.0".into(),
        &|patches| patches[0].from = "0.1".into(),
        &|patches| patches.push(patch("0.1.9")),
        &|patches| patches[0].file = "../Claude-Manager-0.2.0-macos-arm64.zip".into(),
        &|patches| patches[0].file = "Claude-Manager-0.2.0-macos-arm64-from-0.1.8.cmpatch".into(),
        &|patches| patches[0].size = 0,
        &|patches| patches[0].size = 1235,
        &|patches| patches[0].sha256 = "CD".repeat(32),
    ];
    for (index, change) in changes.iter().enumerate() {
        let mut patches = vec![patch("0.1.9")];
        change(&mut patches);
        let mut document = payload();
        document.patches = Some(patches);
        let release = verify(&sign(&document, &key()), &releases(), PLATFORM).unwrap();
        assert!(release.patches.is_empty(), "change {index}");
        assert_eq!(release.whole.size, 1234);
    }
    let mut document = payload();
    document.patches = Some(
        ["0.1.1", "0.1.2", "0.1.3", "0.1.4", "0.1.5", "0.1.6"]
            .into_iter()
            .map(patch)
            .collect(),
    );
    let release = verify(&sign(&document, &key()), &releases(), PLATFORM).unwrap();
    assert!(release.patches.is_empty());
}

/// What apps up to 0.1.54 parse: the same payload without `patches`. serde ignores the
/// field they don't know, so a pointer with patches still names the whole release to them.
#[test]
fn apps_before_patches_read_a_pointer_with_patches() {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    #[allow(dead_code)]
    struct OldLatestPayload {
        v: u32,
        typ: String,
        version: String,
        platform: String,
        file: String,
        size: u64,
        sha256: String,
        created_at: Timestamp,
        #[serde(default)]
        notes: Option<BTreeMap<String, String>>,
    }
    let mut document = payload();
    document.patches = Some(vec![patch("0.1.9")]);
    let bytes = serde_json::to_vec(&document).unwrap();
    assert!(String::from_utf8_lossy(&bytes).contains("\"patches\":[{\"from\":\"0.1.9\""));
    let old: OldLatestPayload = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(old.file, "Claude-Manager-0.2.0-macos-arm64.zip");
    assert_eq!(old.size, 1234);
    // And a pointer without patches has no trace of the field.
    let plain = serde_json::to_string(&payload()).unwrap();
    assert!(!plain.contains("patches"));
}

#[test]
fn patch_names_follow_the_versions_and_platform() {
    let v = |text| Version::parse(text).unwrap();
    assert_eq!(
        patch_file_name(v("0.1.56"), "macos-arm64", v("0.1.55")).as_deref(),
        Some("Claude-Manager-0.1.56-macos-arm64-from-0.1.55.cmpatch")
    );
    assert_eq!(
        patch_file_name(v("0.1.56"), "windows-x64", v("0.1.55")).as_deref(),
        Some("Claude-Manager-0.1.56-windows-x64-from-0.1.55-patch.exe")
    );
    assert_eq!(patch_file_name(v("0.1.56"), "linux-x64", v("0.1.55")), None);
    assert!(applies_patches("macos-arm64"));
    assert!(applies_patches("windows-x64"));
    assert!(!applies_patches("linux-x64"));
}

#[test]
fn windows_patches_are_chosen_for_their_version() {
    let mut document = payload();
    document.platform = "windows-x64".into();
    document.file = "Claude-Manager-0.2.0-windows-x64-setup.exe".into();
    let mut windows = patch("0.1.9");
    windows.file = "Claude-Manager-0.2.0-windows-x64-from-0.1.9-patch.exe".into();
    document.patches = Some(vec![windows]);
    let release = verify(&sign(&document, &key()), &releases(), "windows-x64").unwrap();
    assert_eq!(release.patches.len(), 1);
    let patch = release
        .patch_for(Version::parse("0.1.9").unwrap(), "windows-x64")
        .unwrap();
    assert_eq!(
        patch.file.file,
        "Claude-Manager-0.2.0-windows-x64-from-0.1.9-patch.exe"
    );
    assert!(
        patch
            .file
            .url
            .as_str()
            .ends_with("/v0.2.0/Claude-Manager-0.2.0-windows-x64-from-0.1.9-patch.exe")
    );
    assert!(
        release
            .patch_for(Version::parse("0.1.8").unwrap(), "windows-x64")
            .is_none()
    );
}
