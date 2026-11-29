use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::Path;

use tokio_util::sync::CancellationToken;

use super::{copy, fresh, make_directory};

fn directory(path: &Path) {
    fs::create_dir_all(path).expect("create fixture directory");
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))
        .expect("protect fixture directory");
}

fn source() -> tempfile::TempDir {
    let source = tempfile::tempdir().expect("private browser fixture");
    for name in [
        "Default/Network/Cookies",
        "Default/Sessions/Session_001",
        "Default/Session Storage/0001.log",
        "Default/Local Storage/leveldb/0002.ldb",
        "Default/IndexedDB/網站.indexeddb.leveldb/0003.ldb",
        "Default/Service Worker/CacheStorage/離線頁面/data",
        "Default/Extensions/插件/1.0/images/頭像.png",
        "Default/Extension State/LOCK",
        "Default/Preferences",
        "Local State",
        "CM Profile Key",
    ] {
        let path = source.path().join(name);
        directory(path.parent().expect("fixture has a parent"));
        fs::write(path, name.as_bytes()).expect("write persistent browser fixture");
    }
    source
}

#[test]
fn copies_unicode_persistent_state_privately_and_rekeying_copy_leaves_source_intact() {
    let source = source();
    for name in [
        "tmp/upload",
        "Default/Cache/entry",
        "Default/Code Cache/js/entry",
        "Default/GPUCache/data",
    ] {
        let path = source.path().join(name);
        directory(path.parent().unwrap());
        fs::write(path, b"rebuildable fixture").unwrap();
    }
    symlink(
        "/missing-fixture-socket",
        source.path().join("SingletonSocket"),
    )
    .unwrap();
    let output = tempfile::tempdir().unwrap();
    let snapshot = copy(
        source.path(),
        &output.path().join("profile"),
        &CancellationToken::new(),
    )
    .unwrap();
    assert!(!snapshot.path().join("tmp").exists());
    assert!(!snapshot.path().join("Default/Cache").exists());
    assert!(!snapshot.path().join("SingletonSocket").exists());
    let original = source.path().join("Default/Network/Cookies");
    let copied = snapshot.path().join("Default/Network/Cookies");
    assert_ne!(
        fs::metadata(&original).unwrap().ino(),
        fs::metadata(&copied).unwrap().ino()
    );
    assert_eq!(fs::metadata(&copied).unwrap().nlink(), 1);
    assert_eq!(
        fs::metadata(&copied).unwrap().modified().unwrap(),
        fs::metadata(&original).unwrap().modified().unwrap()
    );
    assert_eq!(fs::metadata(&copied).unwrap().mode() & 0o777, 0o600);
    fs::write(&copied, b"copy-only re-encrypted test bytes").unwrap();
    snapshot.verify_source(&CancellationToken::new()).unwrap();
    assert_eq!(fs::read(original).unwrap(), b"Default/Network/Cookies");
    let entries = snapshot.scan(&CancellationToken::new()).unwrap();
    assert!(entries.iter().any(|entry| entry.path.ends_with("頭像.png")));
    assert!(
        entries
            .iter()
            .any(|entry| entry.path.contains("Service Worker/CacheStorage/離線頁面"))
    );
    assert!(
        entries
            .iter()
            .filter(|entry| !entry.directory)
            .all(|entry| entry.source.as_ref().unwrap().override_path.is_some())
    );
}

#[test]
fn refuses_symlink_hardlink_fifo_and_writable_directory_sources() {
    for kind in [
        "symlink",
        "directory-link",
        "hardlink",
        "fifo",
        "writable-directory",
    ] {
        let source = source();
        let outside = tempfile::tempdir().unwrap();
        let victim = outside.path().join("outside");
        fs::write(&victim, b"must never be copied").unwrap();
        let path = source.path().join("unsafe");
        match kind {
            "symlink" => symlink(&victim, &path).unwrap(),
            "directory-link" => symlink(outside.path(), &path).unwrap(),
            "hardlink" => fs::hard_link(&victim, &path).unwrap(),
            "fifo" => nix::unistd::mkfifo(&path, nix::sys::stat::Mode::S_IRWXU).unwrap(),
            "writable-directory" => {
                directory(&path);
                fs::set_permissions(&path, fs::Permissions::from_mode(0o777)).unwrap();
            }
            _ => unreachable!(),
        }
        let target = tempfile::tempdir().unwrap();
        assert!(
            copy(
                source.path(),
                &target.path().join("profile"),
                &CancellationToken::new()
            )
            .is_err(),
            "{kind}"
        );
        assert_eq!(fs::read(victim).unwrap(), b"must never be copied");
    }
}

#[test]
fn detects_content_change_with_restored_mtime_and_added_or_replaced_directories() {
    for kind in ["content", "new-file", "replace-directory"] {
        let source = source();
        let empty = source.path().join("empty");
        directory(&empty);
        let target = tempfile::tempdir().unwrap();
        let snapshot = copy(
            source.path(),
            &target.path().join("profile"),
            &CancellationToken::new(),
        )
        .unwrap();
        match kind {
            "content" => {
                let path = source.path().join("Default/Network/Cookies");
                let modified = fs::metadata(&path).unwrap().modified().unwrap();
                fs::write(&path, b"same-size changed value").unwrap();
                fs::OpenOptions::new()
                    .write(true)
                    .open(path)
                    .unwrap()
                    .set_times(fs::FileTimes::new().set_modified(modified))
                    .unwrap();
            }
            "new-file" => fs::write(source.path().join("new"), b"new fixture").unwrap(),
            "replace-directory" => {
                fs::rename(&empty, source.path().join("old-empty")).unwrap();
                directory(&empty);
            }
            _ => unreachable!(),
        }
        assert!(
            snapshot.verify_source(&CancellationToken::new()).is_err(),
            "{kind}"
        );
    }
}

#[test]
fn rejects_existing_destination_and_cancellation_without_touching_existing_files() {
    let source = source();
    let target = tempfile::tempdir().unwrap();
    let existing = target.path().join("profile");
    directory(&existing);
    fs::write(existing.join("keep"), b"unchanged").unwrap();
    assert!(copy(source.path(), &existing, &CancellationToken::new()).is_err());
    assert_eq!(fs::read(existing.join("keep")).unwrap(), b"unchanged");
    let token = CancellationToken::new();
    token.cancel();
    assert!(copy(source.path(), &target.path().join("cancelled"), &token).is_err());
    assert!(!target.path().join("cancelled").exists());
    assert!(
        copy(
            source.path(),
            &source.path().join("recursive"),
            &CancellationToken::new()
        )
        .is_err()
    );
}

#[test]
fn extraction_uses_exclusive_names_and_refuses_linked_ancestors() {
    let target = tempfile::tempdir().unwrap();
    make_directory(target.path(), "browser").unwrap();
    make_directory(target.path(), "browser/資料").unwrap();
    assert!(make_directory(target.path(), "browser/資料").is_err());
    let file = fresh(target.path(), "browser/資料/登入", false).unwrap();
    drop(file);
    assert!(fresh(target.path(), "browser/資料/登入", false).is_err());
    let outside = tempfile::tempdir().unwrap();
    symlink(outside.path(), target.path().join("browser/linked")).unwrap();
    assert!(fresh(target.path(), "browser/linked/secret", false).is_err());
    assert!(make_directory(target.path(), "browser/linked/new").is_err());
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
}

#[test]
fn replaced_snapshot_root_is_rejected_before_scan_or_read() {
    let source = source();
    let target = tempfile::tempdir().unwrap();
    let path = target.path().join("profile");
    let snapshot = copy(source.path(), &path, &CancellationToken::new()).unwrap();
    fs::rename(&path, target.path().join("retained-original")).unwrap();
    directory(&path);
    assert!(snapshot.scan(&CancellationToken::new()).is_err());
    assert!(snapshot.open("browser/Local State").is_err());
}

#[test]
fn unicode_or_case_aliases_never_reuse_an_existing_extraction_directory() {
    for (first, alias) in [("é", "e\u{301}"), ("Profile A", "profile a")] {
        let target = tempfile::tempdir().unwrap();
        make_directory(target.path(), "browser").unwrap();
        make_directory(target.path(), &format!("browser/{first}")).unwrap();
        let aliases = target.path().join("browser").join(alias).exists();
        let result = make_directory(target.path(), &format!("browser/{alias}"));
        if aliases {
            assert!(result.is_err(), "filesystem alias must not be reused");
        } else {
            result.unwrap();
        }
    }
}

#[test]
fn only_root_running_version_marker_is_omitted_without_following_or_removing_it() {
    let source = source();
    let marker = source.path().join("RunningChromeVersion");
    let version = Path::new("156.0.8078.48:1");
    symlink(version, &marker).unwrap();
    let target = tempfile::tempdir().unwrap();
    let snapshot = copy(
        source.path(),
        &target.path().join("profile"),
        &CancellationToken::new(),
    )
    .unwrap();
    assert!(!snapshot.path().join("RunningChromeVersion").exists());
    assert_eq!(fs::read_link(&marker).unwrap(), version);
    assert!(
        snapshot
            .scan(&CancellationToken::new())
            .unwrap()
            .iter()
            .all(|entry| entry.path != "browser/RunningChromeVersion")
    );
    for relative in ["Default/RunningChromeVersion", "other-link"] {
        let nested = source.path().join(relative);
        symlink(version, &nested).unwrap();
        let rejected = tempfile::tempdir().unwrap();
        assert!(
            copy(
                source.path(),
                &rejected.path().join("profile"),
                &CancellationToken::new()
            )
            .is_err()
        );
        assert_eq!(fs::read_link(&marker).unwrap(), version);
        fs::remove_file(nested).unwrap();
    }
}
