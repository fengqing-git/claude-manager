use std::fs;

use serde::Deserialize;
use serde_json::Value;

use super::avatar::{pack, unpack};
use super::commit;
use super::format::{Entry, Manifest};
use super::tests::{extracted_stage, fixture};
use crate::avatar::{file, picture};

fn picture() -> picture::Picture {
    picture::normalize(&picture::tests_support::photo(120, 90), None).unwrap()
}

fn with_avatar() -> (tempfile::TempDir, Manifest, picture::Picture) {
    let (source, mut manifest) = fixture();
    let picture = picture();
    file::write(source.path(), &picture.png).unwrap();
    manifest.instance.avatar = Some(picture.version.clone());
    pack(&mut manifest, source.path());
    (source, manifest, picture)
}

#[test]
fn a_copy_carries_the_picture_and_the_import_restores_it() {
    let (source, manifest, picture) = with_avatar();
    assert!(manifest.avatar_image.is_some());
    assert!(
        !manifest
            .entries
            .iter()
            .any(|entry| entry.path.contains("avatar")),
        "the picture is no file entry an older App would refuse"
    );
    let data = tempfile::tempdir().unwrap();
    let instances = data.path().join("instances");
    cm_platform::create_private_dir(&instances).unwrap();
    let stage = extracted_stage(source.path(), &manifest, data.path());
    let account = stage.path().join("account");
    let archive = data.path().join("copy.cmaccount");
    super::codec::write(
        source.path(),
        &archive,
        &manifest,
        &super::tests::password(),
        false,
        4,
        &tokio_util::sync::CancellationToken::new(),
    )
    .unwrap();
    let mut read = super::codec::read(
        &archive,
        &super::tests::password(),
        None,
        &tokio_util::sync::CancellationToken::new(),
    )
    .unwrap();
    assert_eq!(read.avatar_image, manifest.avatar_image);
    assert_eq!(
        read.instance.avatar.as_deref(),
        Some(picture.version.as_str())
    );

    unpack(&mut read, &account);
    assert_eq!(
        read.instance.avatar.as_deref(),
        Some(picture.version.as_str())
    );
    assert!(read.avatar_image.is_none());
    let mut store = cm_store::Store::open(&data.path().join("state.db")).unwrap();
    let secrets = cm_platform::MemoryStore::new();
    let applied = commit::apply(&mut store, &secrets, &instances, stage, read).unwrap();
    let stored = store.instance(applied.instance.id).unwrap().unwrap();
    assert_eq!(stored.avatar.as_deref(), Some(picture.version.as_str()));
    let folder = instances.join(applied.instance.id.to_string());
    assert_eq!(file::read(&folder).unwrap(), Some(picture.png));
}

/// The manifest as Apps before pictures read it (0.1.31 and earlier): every top-level field
/// known, the account's record read leniently as `cm_model::Instance`, which never denied
/// unknown fields.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
struct PreviousWire {
    schema: u32,
    platform: String,
    architecture: String,
    created_at: Value,
    app_version: String,
    instance: Value,
    proxy: Option<Value>,
    #[serde(default)]
    external_folders: Vec<String>,
    #[serde(default)]
    port_forwards: Vec<Value>,
    #[serde(default)]
    browser: Option<Value>,
    entries: Vec<Entry>,
}

#[test]
fn older_apps_read_a_copy_with_a_picture_and_leave_it_out() {
    let (_source, manifest, _) = with_avatar();
    let json = serde_json::to_value(&manifest).unwrap();
    assert!(json["instance"]["avatarImage"].is_string());
    assert!(json.get("avatarImage").is_none());
    let previous: PreviousWire = serde_json::from_value(json.clone()).unwrap();
    // What an older `Instance` reads: the same record, with fields it never heard of.
    let mut record = previous.instance;
    record["fieldFromTheFuture"] = Value::Bool(true);
    let instance: cm_model::Instance = serde_json::from_value(record).unwrap();
    assert_eq!(instance.id, manifest.instance.id);
    // And the whole manifest still reads here, the schema unchanged.
    let back: Manifest = serde_json::from_value(json).unwrap();
    assert_eq!(back.schema, manifest.schema);
    back.validate().unwrap();
}

#[test]
fn copies_from_older_apps_arrive_without_a_picture() {
    let (_source, manifest) = fixture();
    let mut json = serde_json::to_value(&manifest).unwrap();
    let record = json["instance"].as_object_mut().unwrap();
    record.remove("avatar");
    assert!(record.get("avatarImage").is_none());
    let mut read: Manifest = serde_json::from_value(json).unwrap();
    assert!(read.avatar_image.is_none() && read.instance.avatar.is_none());
    let account = tempfile::tempdir().unwrap();
    unpack(&mut read, account.path());
    assert!(read.instance.avatar.is_none());
    assert_eq!(fs::read_dir(account.path()).unwrap().count(), 0);
}

#[test]
fn a_picture_that_cannot_be_used_is_left_out_and_its_version_ignored() {
    let (_source, mut manifest) = fixture();
    manifest.instance.avatar = Some("0123456789abcdef".into());
    manifest.avatar_image = Some("bm90IGEgcGljdHVyZQ==".into());
    let account = tempfile::tempdir().unwrap();
    unpack(&mut manifest, account.path());
    assert!(manifest.instance.avatar.is_none());
    assert_eq!(fs::read_dir(account.path()).unwrap().count(), 0);

    // A version without a picture names nothing either.
    manifest.instance.avatar = Some("0123456789abcdef".into());
    unpack(&mut manifest, account.path());
    assert!(manifest.instance.avatar.is_none());
}

#[test]
fn a_missing_picture_is_left_out_of_the_copy() {
    let (source, mut manifest) = fixture();
    manifest.instance.avatar = Some("0123456789abcdef".into());
    pack(&mut manifest, source.path());
    assert!(manifest.avatar_image.is_none());
    assert!(manifest.instance.avatar.is_none());
}
