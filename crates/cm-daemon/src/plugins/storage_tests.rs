use cm_plugin_channel::ErrorCode;
use pretty_assertions::assert_eq;

use super::*;

fn storage(tier: Tier) -> (tempfile::TempDir, Storage) {
    let folder = tempfile::tempdir().unwrap();
    let storage = Storage::new(folder.path().join("data"), tier);
    (folder, storage)
}

fn code(outcome: Result<impl std::fmt::Debug, ApiError>) -> (ErrorCode, Option<String>) {
    let error = outcome.unwrap_err();
    (error.code, error.app_code)
}

#[tokio::test]
async fn keys_are_kept_listed_by_prefix_and_deleted() {
    let (_folder, storage) = storage(Tier::Regular);
    assert_eq!(storage.get("missing".into()).await.unwrap(), None);
    for key in ["b", "a/2", "a/1", "c"] {
        storage
            .set(key.into(), format!("value of {key}"))
            .await
            .unwrap();
    }
    storage.set("a/1".into(), "again".into()).await.unwrap();
    assert_eq!(
        storage.get("a/1".into()).await.unwrap().as_deref(),
        Some("again")
    );
    assert_eq!(storage.keys("a/".into()).await.unwrap(), ["a/1", "a/2"]);
    assert_eq!(
        storage.keys(String::new()).await.unwrap(),
        ["a/1", "a/2", "b", "c"]
    );
    storage.delete("b".into()).await.unwrap();
    storage.delete("b".into()).await.unwrap();
    assert_eq!(storage.get("b".into()).await.unwrap(), None);
}

#[tokio::test]
async fn keys_and_values_have_limits() {
    let (_folder, storage) = storage(Tier::Regular);
    assert_eq!(
        code(storage.get(String::new()).await),
        (ErrorCode::Invalid, None)
    );
    assert_eq!(
        code(storage.get("k".repeat(MAX_KEY_BYTES + 1)).await),
        (ErrorCode::Invalid, None)
    );
    assert_eq!(
        code(
            storage
                .set("k".into(), "v".repeat(MAX_VALUE_BYTES + 1))
                .await
        ),
        (ErrorCode::Invalid, Some("too_large".into()))
    );
    storage
        .set("k".into(), "v".repeat(MAX_VALUE_BYTES))
        .await
        .unwrap();
}

#[tokio::test]
async fn files_are_written_whole_read_listed_and_deleted() {
    let (_folder, storage) = storage(Tier::Regular);
    storage
        .write_file("notes/today.txt".into(), b"one".to_vec())
        .await
        .unwrap();
    storage
        .write_file("notes/today.txt".into(), b"two".to_vec())
        .await
        .unwrap();
    storage
        .write_file("cache.bin".into(), vec![0; 10])
        .await
        .unwrap();
    assert_eq!(
        storage.read_file("notes/today.txt".into()).await.unwrap(),
        b"two"
    );
    assert_eq!(
        storage.files().await.unwrap(),
        [
            ("cache.bin".to_owned(), 10),
            ("notes/today.txt".to_owned(), 3)
        ]
    );
    storage.delete_file("cache.bin".into()).await.unwrap();
    storage.delete_file("cache.bin".into()).await.unwrap();
    assert_eq!(
        code(storage.read_file("cache.bin".into()).await),
        (ErrorCode::NotFound, None)
    );
    assert_eq!(
        code(storage.read_file("notes".into()).await),
        (ErrorCode::NotFound, None)
    );
    assert_eq!(
        code(
            storage
                .write_file("notes/today.txt/x".into(), vec![1])
                .await
        ),
        (ErrorCode::Invalid, None)
    );
}

#[test]
fn paths_stay_inside_the_plugins_folder() {
    for path in [
        "",
        "/a",
        "a/",
        "a//b",
        "../a",
        "a/../b",
        ".hidden",
        "a/.b",
        "a\\b",
        "a b",
        "名字",
        "a/b/c/d/e/f/g/h/i",
    ] {
        assert!(check_path(path).is_err(), "{path:?}");
    }
    let long = "a".repeat(MAX_SEGMENT_CHARS + 1);
    assert!(check_path(&long).is_err());
    for path in ["a", "a.b", "a/b-c/d_e", "1/2/3/4/5/6/7/8"] {
        assert!(check_path(path).is_ok(), "{path:?}");
    }
}

#[tokio::test]
async fn the_quota_counts_keys_and_files_together() {
    let (folder, storage) = storage(Tier::Regular);
    let file = vec![0; MAX_FILE_BYTES];
    for n in 0..10 {
        storage
            .write_file(format!("f{n}"), file.clone())
            .await
            .unwrap();
    }
    let error = storage
        .write_file("f10".into(), file.clone())
        .await
        .unwrap_err();
    assert_eq!(
        (error.code, error.app_code.as_deref()),
        (ErrorCode::Denied, Some("storage_full"))
    );
    assert_eq!(
        error.params.get("limit").map(String::as_str),
        Some("104857600")
    );
    assert!(storage.set("k".into(), "v".into()).await.is_err());
    // Replacing a file with one no larger always fits.
    storage.write_file("f0".into(), file.clone()).await.unwrap();
    storage.delete_file("f0".into()).await.unwrap();
    storage
        .set("k".into(), "v".repeat(MAX_VALUE_BYTES))
        .await
        .unwrap();

    // A new start counts what is already there.
    let again = Storage::new(folder.path().join("data"), Tier::Regular);
    assert_eq!(
        code(again.write_file("f10".into(), file).await),
        (ErrorCode::Denied, Some("storage_full".into()))
    );
    let official = Storage::new(folder.path().join("data"), Tier::Official);
    official
        .set("k2".into(), "v".repeat(MAX_VALUE_BYTES))
        .await
        .unwrap();
}

#[tokio::test]
async fn files_larger_than_ten_mebibytes_are_refused() {
    let (_folder, storage) = storage(Tier::Official);
    assert_eq!(
        code(
            storage
                .write_file("big".into(), vec![0; MAX_FILE_BYTES + 1])
                .await
        ),
        (ErrorCode::Invalid, Some("too_large".into()))
    );
}

#[cfg(unix)]
#[tokio::test]
async fn links_are_never_followed() {
    let (folder, storage) = storage(Tier::Regular);
    let outside = folder.path().join("outside");
    fs::create_dir_all(&outside).unwrap();
    fs::write(outside.join("secret"), b"secret").unwrap();
    let files = folder.path().join("data").join(FILES);
    fs::create_dir_all(&files).unwrap();
    std::os::unix::fs::symlink(&outside, files.join("link")).unwrap();
    std::os::unix::fs::symlink(outside.join("secret"), files.join("file")).unwrap();
    assert_eq!(
        code(storage.read_file("link/secret".into()).await),
        (ErrorCode::NotFound, None)
    );
    assert_eq!(
        code(storage.read_file("file".into()).await),
        (ErrorCode::NotFound, None)
    );
    assert!(
        storage
            .write_file("link/new".into(), vec![1])
            .await
            .is_err()
    );
    assert!(storage.write_file("file".into(), vec![1]).await.is_err());
    storage.delete_file("file".into()).await.unwrap();
    assert_eq!(fs::read(outside.join("secret")).unwrap(), b"secret");
    assert!(!outside.join("new").exists());
    assert_eq!(storage.files().await.unwrap(), []);
}
