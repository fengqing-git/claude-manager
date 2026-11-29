#![cfg(any(target_os = "macos", windows))]

use std::fs;

use cm_platform::BrowserEncryptionKey;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use super::super::browser_metadata::{ArchivedBrowser, CHROMIUM_MAJOR, PROFILE_FORMAT_VERSION};
use super::super::{browser_snapshot, codec, files, tests};

fn manifest(profile_present: bool) -> (tempfile::TempDir, super::Manifest) {
    let (source, mut manifest) = tests::fixture();
    manifest.schema = 3;
    manifest
        .entries
        .retain(|entry| !entry.path.starts_with("vm/"));
    manifest.browser = Some(ArchivedBrowser {
        seed: Zeroizing::new([59; 32]),
        algorithm_version: cm_store::BROWSER_FINGERPRINT_VERSION,
        encryption_version: cm_store::BROWSER_ENCRYPTION_VERSION,
        key: BrowserEncryptionKey::from_bytes([173; 32]),
        profile_present,
        profile_format_version: PROFILE_FORMAT_VERSION,
        chromium_major: CHROMIUM_MAJOR,
    });
    (source, manifest)
}

#[test]
fn unlaunched_browser_keeps_original_identity_and_key_inside_encrypted_manifest() {
    let (source, manifest) = manifest(false);
    let output = tempfile::tempdir().unwrap();
    let archive = output.path().join("copy.cmaccount");
    codec::write(
        source.path(),
        &archive,
        &manifest,
        &tests::password(),
        false,
        4,
        &CancellationToken::new(),
    )
    .unwrap();
    let imported = codec::read(
        &archive,
        &tests::password(),
        None,
        &CancellationToken::new(),
    )
    .unwrap();
    let browser = imported.browser.as_ref().unwrap();
    assert_eq!(imported.instance.id, manifest.instance.id);
    assert_eq!(browser.seed.as_slice(), &[59; 32]);
    assert_eq!(browser.key.as_bytes(), &[173; 32]);
    assert!(!browser.profile_present);
    assert_eq!(imported.summary().conversation_scope, "excluded");
    let public = serde_json::to_string(&imported.summary()).unwrap();
    assert!(!public.contains("seed"));
    assert!(!public.contains("key"));
    let plaintext_key = serde_json::to_vec(&browser.key.as_bytes()).unwrap();
    assert!(
        !fs::read(archive)
            .unwrap()
            .windows(plaintext_key.len())
            .any(|part| part == plaintext_key)
    );
}

#[test]
fn full_unicode_browser_roundtrip_uses_copy_and_preserves_source() {
    let (source, mut manifest) = manifest(true);
    let profile = source.path().join("browser");
    files::make_directory(&profile).unwrap();
    files::make_directory(&profile.join("Default")).unwrap();
    files::make_directory(&profile.join("Default/IndexedDB")).unwrap();
    fs::write(
        profile.join("Default/IndexedDB/網站"),
        b"original fixture bytes",
    )
    .unwrap();
    let output = tempfile::tempdir().unwrap();
    let snapshot = browser_snapshot::copy(
        &profile,
        &output.path().join("private-copy"),
        &CancellationToken::new(),
    )
    .unwrap();
    fs::write(
        snapshot.path().join("Default/IndexedDB/網站"),
        b"rekeyed fixture bytes",
    )
    .unwrap();
    manifest
        .entries
        .extend(snapshot.scan(&CancellationToken::new()).unwrap());
    manifest.validate().unwrap();
    let archive = output.path().join("copy.cmaccount");
    assert!(
        codec::write(
            source.path(),
            &archive,
            &manifest,
            &tests::password(),
            false,
            4,
            &CancellationToken::new()
        )
        .is_err()
    );
    assert!(!archive.exists());
    codec::write_with_browser(
        source.path(),
        &archive,
        &manifest,
        &tests::password(),
        false,
        4,
        &CancellationToken::new(),
        Some(&snapshot),
        &crate::account_archive::progress::Progress::silent(),
    )
    .unwrap();
    let extracted = tempfile::tempdir().unwrap();
    let imported = codec::read(
        &archive,
        &tests::password(),
        Some(extracted.path()),
        &CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(
        fs::read(extracted.path().join("browser/Default/IndexedDB/網站")).unwrap(),
        b"rekeyed fixture bytes"
    );
    assert_eq!(
        fs::read(profile.join("Default/IndexedDB/網站")).unwrap(),
        b"original fixture bytes"
    );
    assert_eq!(imported.instance.id, manifest.instance.id);
    assert!(imported.entries.iter().all(|entry| entry.source.is_none()));
    // The browser core's maintenance start accepts only an already private copy.
    #[cfg(windows)]
    cm_platform::check_private_directory(&extracted.path().join("browser")).unwrap();
}

#[test]
fn mismatched_profile_flags_legacy_browser_metadata_and_unicode_outside_browser_are_rejected() {
    let (_, mut manifest) = manifest(false);
    manifest.validate().unwrap();
    for schema in [1, 2] {
        manifest.schema = schema;
        assert!(manifest.validate().is_err());
    }
    manifest.schema = 3;
    manifest.browser.as_mut().unwrap().profile_present = true;
    assert!(manifest.validate().is_err());
    manifest.browser.as_mut().unwrap().profile_present = false;
    let mut entry = manifest.entries[0].clone();
    entry.path = "keys/私有".into();
    manifest.entries.push(entry);
    assert!(manifest.validate().is_err());
}

#[test]
fn changed_source_browser_prevents_archive_publication() {
    let (source, mut manifest) = manifest(true);
    let profile = source.path().join("browser");
    files::make_directory(&profile).unwrap();
    fs::write(profile.join("Local State"), b"original").unwrap();
    let output = tempfile::tempdir().unwrap();
    let snapshot = browser_snapshot::copy(
        &profile,
        &output.path().join("private-copy"),
        &CancellationToken::new(),
    )
    .unwrap();
    manifest
        .entries
        .extend(snapshot.scan(&CancellationToken::new()).unwrap());
    fs::write(profile.join("Local State"), b"changed source").unwrap();
    let archive = output.path().join("rejected.cmaccount");
    assert!(
        codec::write_with_browser(
            source.path(),
            &archive,
            &manifest,
            &tests::password(),
            false,
            4,
            &CancellationToken::new(),
            Some(&snapshot),
            &crate::account_archive::progress::Progress::silent(),
        )
        .is_err()
    );
    assert!(!archive.exists());
}
