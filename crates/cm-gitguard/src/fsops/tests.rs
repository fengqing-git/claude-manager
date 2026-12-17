//! File operations against links, FIFOs, and folders moved into place.

use std::os::unix::fs::{PermissionsExt, symlink};

use super::*;

fn temp_root() -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    (dir, root)
}

#[test]
fn never_reads_or_writes_through_links() {
    let (_dir, root) = temp_root();
    let outside = root.join("outside");
    std::fs::write(&outside, b"secret").unwrap();
    let inside = root.join("folder");
    std::fs::create_dir(&inside).unwrap();
    symlink(&outside, inside.join("config")).unwrap();
    symlink(&root, inside.join("up")).unwrap();

    assert!(matches!(
        read(&inside.join("config"), 100).unwrap(),
        Contents::Link { ref target, .. } if target == outside.as_os_str().as_bytes()
    ));
    assert!(read(&inside.join("up/outside"), 100).is_err());
    replace(&inside.join("config"), b"new", 0o644).unwrap();
    assert_eq!(std::fs::read(&outside).unwrap(), b"secret");
    assert_eq!(std::fs::read(inside.join("config")).unwrap(), b"new");
    assert!(replace(&inside.join("up/outside"), b"x", 0o644).is_err());
    assert_eq!(std::fs::read(&outside).unwrap(), b"secret");
}

#[test]
fn replaces_atomically_and_keeps_permissions() {
    let (_dir, root) = temp_root();
    let file = root.join("hook");
    replace(&file, b"#!/bin/sh\n", 0o755).unwrap();
    let mode = std::fs::metadata(&file).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o755);
    assert!(!place(&file, b"other", 0o644).unwrap());
    assert_eq!(std::fs::read(&file).unwrap(), b"#!/bin/sh\n");
    let leftovers: Vec<_> = std::fs::read_dir(&root)
        .unwrap()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_name().to_string_lossy().starts_with(TEMP_PREFIX))
        .collect();
    assert!(leftovers.is_empty());
}

#[test]
fn takes_files_and_links_but_not_folders() {
    let (_dir, root) = temp_root();
    std::fs::write(root.join("a"), b"data").unwrap();
    symlink("/somewhere", root.join("b")).unwrap();
    std::fs::create_dir(root.join("c")).unwrap();
    assert!(
        matches!(take(&root.join("a"), 100).unwrap(), Contents::File { ref bytes, .. } if bytes == b"data")
    );
    assert!(
        matches!(take(&root.join("b"), 100).unwrap(), Contents::Link { ref target, .. } if target == b"/somewhere")
    );
    assert!(matches!(
        take(&root.join("c"), 100).unwrap(),
        Contents::Other(_)
    ));
    assert_eq!(take(&root.join("a"), 100).unwrap(), Contents::Missing);
    assert!(root.join("c").is_dir());
    assert!(!root.join("a").exists() && std::fs::symlink_metadata(root.join("b")).is_err());
}

#[test]
fn reading_a_fifo_does_not_block() {
    let (_dir, root) = temp_root();
    let fifo = root.join("config");
    nix::unistd::mkfifo(&fifo, Mode::from_bits_truncate(0o600)).unwrap();
    assert!(matches!(read(&fifo, 100).unwrap(), Contents::Other(_)));
    assert!(matches!(take(&fifo, 100).unwrap(), Contents::Other(_)));
}

#[test]
fn change_times_include_moved_parent_folders() {
    let (_dir, root) = temp_root();
    std::fs::create_dir_all(root.join("a/b")).unwrap();
    std::fs::write(root.join("a/b/config"), b"x").unwrap();
    let before = last_change(&root.join("a/b/config"), &root).unwrap();
    std::thread::sleep(Duration::from_millis(20));
    std::fs::rename(root.join("a"), root.join("z")).unwrap();
    let after = last_change(&root.join("z/b/config"), &root).unwrap();
    assert!(after > before);
}

#[test]
fn a_path_naming_the_root_in_another_case_is_dated_up_to_the_root() {
    let (_dir, temp) = temp_root();
    let root = temp.join("Shared");
    std::fs::create_dir_all(root.join("hooks")).unwrap();
    std::fs::write(root.join("hooks/pre-commit"), b"#!/bin/sh\n").unwrap();
    let other = temp.join("shared/hooks/pre-commit");
    if std::fs::symlink_metadata(&other).is_err() {
        eprintln!("skipped: this disk tells cases apart");
        return;
    }

    assert!(last_change(&other, &root).unwrap() > UNIX_EPOCH);
}
