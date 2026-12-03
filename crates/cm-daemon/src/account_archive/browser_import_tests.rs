#![cfg(any(
    all(target_os = "macos", target_arch = "aarch64"),
    all(windows, target_arch = "x86_64")
))]

use std::fs;

use cm_platform::BrowserEncryptionKey;
use cm_proto::ErrorCode;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use super::browser_metadata::{ArchivedBrowser, CHROMIUM_MAJOR, PROFILE_FORMAT_VERSION};
use super::format::{Entry, Manifest};
use super::{browser_import, codec, files, tests};

fn portable() -> (tempfile::TempDir, Manifest) {
    let (source, mut manifest) = tests::fixture();
    manifest.schema = 3;
    manifest
        .entries
        .retain(|entry| !entry.path.starts_with("vm/"));
    manifest.browser = Some(ArchivedBrowser {
        seed: Zeroizing::new([37; 32]),
        algorithm_version: cm_store::BROWSER_FINGERPRINT_VERSION,
        encryption_version: cm_store::BROWSER_ENCRYPTION_VERSION,
        key: BrowserEncryptionKey::from_bytes([83; 32]),
        profile_present: false,
        profile_format_version: PROFILE_FORMAT_VERSION,
        chromium_major: CHROMIUM_MAJOR,
    });
    manifest
        .port_forwards
        .push(crate::port_forward::archive::SavedPortForward {
            id: uuid::Uuid::now_v7().to_string(),
            instance: manifest.instance.id,
            bind_address: "127.0.0.1".into(),
            host_port: 39333,
            guest_port: 3000,
            enabled: true,
        });
    (source, manifest)
}

fn without_copy_identity(manifest: &Manifest) -> serde_json::Value {
    let mut value = serde_json::to_value(manifest).unwrap();
    value["browser"].as_object_mut().unwrap().remove("key");
    value["instance"].as_object_mut().unwrap().remove("id");
    for rule in value["port_forwards"].as_array_mut().unwrap() {
        rule.as_object_mut().unwrap().remove("id");
        rule.as_object_mut().unwrap().remove("instance");
    }
    value
}

#[tokio::test]
async fn copies_keep_the_original_algorithm_and_seed() {
    for version in [1, 2] {
        let (_source, mut manifest) = portable();
        manifest.browser.as_mut().unwrap().algorithm_version = version;
        let original_id = manifest.instance.id;
        let stage = tempfile::tempdir().unwrap();
        browser_import::prepare(
            &mut manifest,
            stage.path(),
            stage.path(),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        manifest.validate().unwrap();
        let browser = manifest.browser.as_ref().unwrap();
        assert_eq!(browser.algorithm_version, version);
        assert_eq!(browser.seed.as_slice(), &[37; 32]);
        assert_ne!(manifest.instance.id, original_id);
        assert_ne!(browser.key.as_bytes(), &[83; 32]);
    }
}

#[tokio::test]
async fn repeated_copies_have_independent_ids_and_keys_without_rewriting_the_archive() {
    let (source, archive) = portable();
    let archive_root = tempfile::tempdir().unwrap();
    let path = archive_root.path().join("portable.cmaccount");
    codec::write(
        source.path(),
        &path,
        &archive,
        &tests::password(),
        false,
        4,
        &CancellationToken::new(),
    )
    .unwrap();
    let untouched = Zeroizing::new(fs::read(&path).unwrap());
    let original_manifest = Zeroizing::new(serde_json::to_vec(&archive).unwrap());
    let first_stage = tempfile::tempdir().unwrap();
    let second_stage = tempfile::tempdir().unwrap();
    fs::write(first_stage.path().join("sentinel"), b"first").unwrap();
    fs::write(second_stage.path().join("sentinel"), b"second").unwrap();
    let mut first =
        codec::read(&path, &tests::password(), None, &CancellationToken::new()).unwrap();
    let mut second =
        codec::read(&path, &tests::password(), None, &CancellationToken::new()).unwrap();
    browser_import::prepare(
        &mut first,
        first_stage.path(),
        first_stage.path(),
        &CancellationToken::new(),
    )
    .await
    .unwrap();
    browser_import::prepare(
        &mut second,
        second_stage.path(),
        second_stage.path(),
        &CancellationToken::new(),
    )
    .await
    .unwrap();
    let first_key = first.browser.as_ref().unwrap().key.as_bytes();
    let second_key = second.browser.as_ref().unwrap().key.as_bytes();
    let original_key = archive.browser.as_ref().unwrap().key.as_bytes();
    assert_ne!(first_key, original_key);
    assert_ne!(second_key, original_key);
    assert_ne!(first_key, second_key);
    assert_ne!(first.instance.id, archive.instance.id);
    assert_ne!(second.instance.id, archive.instance.id);
    assert_ne!(first.instance.id, second.instance.id);
    assert_eq!(first.port_forwards[0].instance, first.instance.id);
    assert_eq!(second.port_forwards[0].instance, second.instance.id);
    assert_ne!(first.port_forwards[0].id, archive.port_forwards[0].id);
    assert_ne!(first.port_forwards[0].id, second.port_forwards[0].id);
    first.validate().unwrap();
    second.validate().unwrap();
    assert_eq!(
        without_copy_identity(&first),
        without_copy_identity(&archive)
    );
    assert_eq!(
        without_copy_identity(&second),
        without_copy_identity(&archive)
    );
    assert_eq!(fs::read(&path).unwrap(), *untouched);
    assert_eq!(serde_json::to_vec(&archive).unwrap(), *original_manifest);
    assert_eq!(
        fs::read(first_stage.path().join("sentinel")).unwrap(),
        b"first"
    );
    assert_eq!(fs::read_dir(first_stage.path()).unwrap().count(), 1);
    assert_eq!(
        fs::read(second_stage.path().join("sentinel")).unwrap(),
        b"second"
    );
    assert_eq!(fs::read_dir(second_stage.path()).unwrap().count(), 1);
}

#[tokio::test]
async fn valid_legacy_manifests_keep_their_original_shape_and_do_not_touch_the_stage() {
    for schema in [1, 2] {
        let (_source, mut manifest) = tests::fixture();
        manifest.schema = schema;
        let before = serde_json::to_vec(&manifest).unwrap();
        let stage = tempfile::tempdir().unwrap();
        fs::write(stage.path().join("sentinel"), b"legacy").unwrap();
        browser_import::prepare(
            &mut manifest,
            stage.path(),
            stage.path(),
            &CancellationToken::new(),
        )
        .await
        .unwrap();
        assert_eq!(serde_json::to_vec(&manifest).unwrap(), before);
        assert_eq!(fs::read(stage.path().join("sentinel")).unwrap(), b"legacy");
        assert_eq!(fs::read_dir(stage.path()).unwrap().count(), 1);
    }
}

#[tokio::test]
async fn cancellation_keeps_the_key_and_both_empty_and_populated_stage_layouts() {
    for present in [false, true] {
        let (_source, mut manifest) = portable();
        manifest.browser.as_mut().unwrap().profile_present = present;
        if present {
            manifest.entries.push(Entry {
                path: "browser".into(),
                directory: true,
                executable: false,
                size: 0,
                content_hash: String::new(),
                extents: Vec::new(),
                source: None,
            });
        }
        let stage = tempfile::tempdir().unwrap();
        files::make_directory(&stage.path().join("account")).unwrap();
        fs::write(stage.path().join("account/sentinel"), b"do not move").unwrap();
        let before = Zeroizing::new(serde_json::to_vec(&manifest).unwrap());
        let token = CancellationToken::new();
        token.cancel();
        let error = browser_import::prepare(&mut manifest, stage.path(), stage.path(), &token)
            .await
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::Cancelled);
        assert_eq!(serde_json::to_vec(&manifest).unwrap(), *before);
        assert_eq!(
            fs::read(stage.path().join("account/sentinel")).unwrap(),
            b"do not move"
        );
        assert!(!stage.path().join(manifest.instance.id.to_string()).exists());
    }
}

#[tokio::test]
async fn incompatible_platform_is_rejected_before_key_rotation_or_relocation() {
    let (_source, mut manifest) = portable();
    manifest.platform = if cfg!(windows) { "macos" } else { "windows" }.into();
    manifest.architecture = if cfg!(windows) { "aarch64" } else { "x86_64" }.into();
    let stage = tempfile::tempdir().unwrap();
    files::make_directory(&stage.path().join("account")).unwrap();
    fs::write(stage.path().join("account/sentinel"), b"original").unwrap();
    let before = Zeroizing::new(serde_json::to_vec(&manifest).unwrap());
    let error = browser_import::prepare(
        &mut manifest,
        stage.path(),
        stage.path(),
        &CancellationToken::new(),
    )
    .await
    .unwrap_err();
    assert_eq!(error.code, ErrorCode::AccountArchiveUnsupported);
    assert_eq!(serde_json::to_vec(&manifest).unwrap(), *before);
    assert_eq!(
        fs::read(stage.path().join("account/sentinel")).unwrap(),
        b"original"
    );
    assert!(!stage.path().join(manifest.instance.id.to_string()).exists());
}

#[tokio::test]
async fn invalid_browser_format_cannot_mutate_manifest_or_files() {
    let (_source, mut manifest) = portable();
    manifest.browser.as_mut().unwrap().encryption_version = 0;
    let stage = tempfile::tempdir().unwrap();
    let before = Zeroizing::new(serde_json::to_vec(&manifest).unwrap());
    assert!(
        browser_import::prepare(
            &mut manifest,
            stage.path(),
            stage.path(),
            &CancellationToken::new()
        )
        .await
        .is_err()
    );
    assert_eq!(serde_json::to_vec(&manifest).unwrap(), *before);
    assert_eq!(fs::read_dir(stage.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn an_imported_profile_is_left_out_of_the_staged_account_only() {
    let (_source, mut manifest) = portable();
    manifest.browser.as_mut().unwrap().profile_present = true;
    for path in ["browser", "browser/Default"] {
        manifest.entries.push(Entry {
            path: path.into(),
            directory: true,
            executable: false,
            size: 0,
            content_hash: String::new(),
            extents: Vec::new(),
            source: None,
        });
    }
    // The stage as an extraction leaves it: the account's files and the profile.
    let stage = tempfile::tempdir().unwrap();
    let account = stage.path().join("account");
    fs::create_dir_all(account.join("browser/Default")).unwrap();
    fs::write(account.join("browser/Default/Cookies"), b"cookies").unwrap();
    fs::write(account.join("instance.json"), b"{}").unwrap();

    browser_import::leave_out(&mut manifest, stage.path())
        .await
        .unwrap();

    assert!(!account.join("browser").exists());
    assert!(account.join("instance.json").exists());
    assert!(!manifest.browser.as_ref().unwrap().profile_present);
    assert!(
        manifest
            .entries
            .iter()
            .all(|entry| !entry.path.starts_with("browser"))
    );
    manifest.validate().unwrap();
    // A copy without one is left as it is.
    browser_import::leave_out(&mut manifest, stage.path())
        .await
        .unwrap();
}
