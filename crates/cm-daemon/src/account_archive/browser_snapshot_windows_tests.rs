use super::*;

fn source() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    for name in [
        "Local State",
        "Default/Network/Cookies",
        "Default/Sessions/Session_1",
        "Default/IndexedDB/網站/0001.ldb",
        "Default/Service Worker/CacheStorage/離線/data",
    ] {
        let path = root.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, name.as_bytes()).unwrap();
    }
    root
}

#[test]
fn a_finished_snapshot_removes_the_folder_it_was_given() {
    let source = source();
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().to_owned();
    let token = CancellationToken::new();
    let snapshot = copy(source.path(), &path.join("copy"), &token)
        .unwrap()
        .removing(folder);
    snapshot.scan(&token).unwrap();
    drop(snapshot);
    assert!(!path.exists());
}

#[test]
fn unicode_snapshot_is_private_and_only_changes_the_copy() {
    let source = source();
    fs::create_dir_all(source.path().join("Default/Cache")).unwrap();
    fs::write(source.path().join("Default/Cache/entry"), b"volatile").unwrap();
    let target = tempfile::tempdir().unwrap();
    let token = CancellationToken::new();
    let snapshot = copy(source.path(), &target.path().join("copy"), &token).unwrap();
    assert!(!snapshot.path().join("Default/Cache").exists());
    let original = open_file(&source.path().join("Default/Network/Cookies")).unwrap();
    let copied = open_file(&snapshot.path().join("Default/Network/Cookies")).unwrap();
    assert_ne!(
        files::identity(&original).unwrap(),
        files::identity(&copied).unwrap()
    );
    cm_platform::check_private_file(&copied).unwrap();
    cm_platform::check_private_directory(snapshot.path()).unwrap();
    drop((original, copied));
    fs::write(
        snapshot.path().join("Default/Network/Cookies"),
        b"copy rekey fixture",
    )
    .unwrap();
    snapshot.verify_source(&token).unwrap();
    let entries = snapshot.scan(&token).unwrap();
    assert!(entries.iter().any(|entry| entry.path.contains("網站")));
    assert!(
        entries
            .iter()
            .any(|entry| entry.path.contains("Service Worker"))
    );
    let mut value = Vec::new();
    snapshot
        .open("browser/Default/Network/Cookies")
        .unwrap()
        .read_to_end(&mut value)
        .unwrap();
    assert_eq!(value, b"copy rekey fixture");
    assert_eq!(
        fs::read(source.path().join("Default/Network/Cookies")).unwrap(),
        b"Default/Network/Cookies"
    );
}

#[test]
fn source_hash_detects_content_changes_even_with_restored_mtime() {
    let source = source();
    let target = tempfile::tempdir().unwrap();
    let token = CancellationToken::new();
    let snapshot = copy(source.path(), &target.path().join("copy"), &token).unwrap();
    let path = source.path().join("Local State");
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    fs::write(&path, b"changed-byte").unwrap();
    OpenOptions::new()
        .write(true)
        .open(path)
        .unwrap()
        .set_times(fs::FileTimes::new().set_modified(modified))
        .unwrap();
    assert!(snapshot.verify_source(&token).is_err());
}

#[test]
fn source_and_copy_ancestors_cannot_be_replaced_while_snapshot_is_retained() {
    let source = source();
    let target = tempfile::tempdir().unwrap();
    let destination = target.path().join("copy");
    let token = CancellationToken::new();
    let snapshot = copy(source.path(), &destination, &token).unwrap();
    assert!(
        fs::rename(
            source.path().join("Default"),
            source.path().join("replaced")
        )
        .is_err()
    );
    assert!(fs::rename(&destination, target.path().join("replaced")).is_err());
    snapshot.scan(&token).unwrap();
    assert!(fs::rename(destination.join("Default"), destination.join("replaced")).is_err());
}

#[test]
fn hardlinks_and_existing_destinations_are_rejected_without_overwriting() {
    let source = source();
    let target = tempfile::tempdir().unwrap();
    let victim = target.path().join("victim");
    fs::write(&victim, b"keep").unwrap();
    fs::hard_link(&victim, source.path().join("linked")).unwrap();
    assert!(
        copy(
            source.path(),
            &target.path().join("copy"),
            &CancellationToken::new()
        )
        .is_err()
    );
    assert_eq!(fs::read(victim).unwrap(), b"keep");
    let destination = target.path().join("existing");
    fs::create_dir(&destination).unwrap();
    fs::write(destination.join("keep"), b"untouched").unwrap();
    assert!(copy(source.path(), &destination, &CancellationToken::new()).is_err());
    assert_eq!(fs::read(destination.join("keep")).unwrap(), b"untouched");
}

#[test]
fn extraction_refuses_case_aliases_devices_streams_and_traversal() {
    let root = tempfile::tempdir().unwrap();
    make_directory(root.path(), "browser").unwrap();
    make_directory(root.path(), "browser/資料").unwrap();
    make_directory(root.path(), "browser/Profile A").unwrap();
    assert!(make_directory(root.path(), "browser/profile a").is_err());
    for name in [
        "browser/../outside",
        "browser/NUL",
        "browser/COM¹.txt",
        "browser/資料/file:stream",
        "browser/資料/trailing.",
    ] {
        assert!(fresh(root.path(), name, false).is_err(), "{name}");
    }
    drop(fresh(root.path(), "browser/資料/登入", false).unwrap());
    assert!(fresh(root.path(), "browser/資料/登入", false).is_err());
}

#[test]
fn cancellation_and_recursive_snapshot_cannot_change_source() {
    let source = source();
    let target = tempfile::tempdir().unwrap();
    let token = CancellationToken::new();
    token.cancel();
    assert!(copy(source.path(), &target.path().join("copy"), &token).is_err());
    assert!(!target.path().join("copy").exists());
    assert!(
        copy(
            source.path(),
            &source.path().join("copy"),
            &CancellationToken::new()
        )
        .is_err()
    );
    assert_eq!(
        fs::read(source.path().join("Local State")).unwrap(),
        b"Local State"
    );
}
