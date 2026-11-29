//! READDIR and READDIRPLUS.
#![cfg(target_os = "macos")]

#[path = "fs_support/mod.rs"]
mod support;

use std::fs;
use std::os::unix::fs::symlink;

use support::{GID, UID, linux, names, one_share, op};

const S_IFDIR: u32 = 0o40000;
const S_IFLNK: u32 = 0o120000;

#[test]
fn readdir_lists_with_stable_offsets() {
    let (fs, folder, root) = one_share();
    for name in ["a", "b", "c"] {
        fs::write(folder.join(name), b"x").expect("write");
    }
    fs::create_dir(folder.join("d")).expect("mkdir");
    let fh = fs.open_dir(root).expect("OPENDIR");
    let listing = fs.read_dir(root, fh, 0, 4096).expect("READDIR");
    assert_eq!(&names(&listing)[..2], [".", ".."]);
    let mut found = names(&listing)[2..].to_vec();
    found.sort_unstable();
    assert_eq!(found, ["a", "b", "c", "d"]);
    for (index, entry) in listing.iter().enumerate() {
        assert_eq!(entry.next_offset, index as u64 + 1);
    }
    assert_eq!(
        listing.iter().find(|e| e.name == "d").expect("d").kind,
        4,
        "DT_DIR"
    );
    assert_eq!(
        listing.iter().find(|e| e.name == "a").expect("a").kind,
        8,
        "DT_REG"
    );

    // Continuing from each offset gives exactly the rest of the listing.
    for start in 0..listing.len() {
        let rest = fs
            .read_dir(root, fh, listing[start].next_offset, 4096)
            .expect("READDIR");
        assert_eq!(rest, listing[start + 1..], "after {start}");
    }
    assert!(
        fs.read_dir(root, fh, 1_000_000, 4096)
            .expect("READDIR past the end")
            .is_empty()
    );

    // A small buffer stops early, on a record boundary.
    let some = fs.read_dir(root, fh, 2, 64).expect("READDIR");
    assert!(!some.is_empty() && some.len() < 4);
    fs.release_dir(root, fh).expect("RELEASEDIR");
    assert_eq!(fs.read_dir(root, fh, 0, 4096).map(drop), Err(linux::ESTALE));
}

#[test]
fn a_rewind_sees_changes_but_a_continued_listing_does_not() {
    let (fs, folder, root) = one_share();
    fs::write(folder.join("first"), b"x").expect("write");
    let fh = fs.open_dir(root).expect("OPENDIR");
    assert_eq!(fs.read_dir(root, fh, 0, 4096).expect("READDIR").len(), 3);
    fs::write(folder.join("second"), b"x").expect("write");
    assert!(fs.read_dir(root, fh, 3, 4096).expect("READDIR").is_empty());
    assert_eq!(fs.read_dir(root, fh, 0, 4096).expect("rewind").len(), 4);
}

#[test]
fn readdirplus_gives_nodes_and_counts_lookups() {
    let (fs, folder, root) = one_share();
    fs::write(folder.join("file"), b"data").expect("write");
    fs::create_dir(folder.join("dir")).expect("mkdir");
    symlink("/nowhere", folder.join("link")).expect("symlink");

    let fh = fs.open_dir(root).expect("OPENDIR");
    let listing = fs.read_dir_plus(root, fh, 0, 4096).expect("READDIRPLUS");
    assert_eq!(&names(&listing)[..2], [".", ".."]);
    assert!(listing[0].entry.is_none(), "`.` has no node");
    assert!(listing[1].entry.is_none(), "`..` has no node");

    let file = listing.iter().find(|e| e.name == "file").expect("file");
    let entry = file.entry.expect("file has a node");
    assert_eq!(entry.attr.size, 4);
    assert_eq!(entry.attr.ino, file.ino);
    assert_eq!((entry.attr.uid, entry.attr.gid), (UID, GID));
    let link = listing
        .iter()
        .find(|e| e.name == "link")
        .expect("link")
        .entry
        .expect("node");
    assert_eq!(link.attr.mode & 0o170000, S_IFLNK);

    // READDIRPLUS counted one lookup, LOOKUP another.
    assert_eq!(fs.lookup(root, "file").expect("LOOKUP").node, entry.node);
    fs.forget(entry.node, 1);
    assert!(fs.get_attr(entry.node).is_ok());
    fs.forget(entry.node, 1);
    assert_eq!(fs.get_attr(entry.node).map(drop), Err(linux::ESTALE));
}

#[test]
fn readdirplus_counts_lookups_only_for_what_fits() {
    let (fs, folder, root) = one_share();
    for name in ["a", "b", "c"] {
        fs::write(folder.join(name), b"x").expect("write");
    }
    let fh = fs.open_dir(root).expect("OPENDIR");
    let first = fs.read_dir_plus(root, fh, 2, 160).expect("READDIRPLUS");
    assert_eq!(first.len(), 1);
    let node = first[0].entry.expect("node").node;
    let rest = fs
        .read_dir_plus(root, fh, first[0].next_offset, 4096)
        .expect("READDIRPLUS");
    assert_eq!(rest.len(), 2);
    assert!(
        rest.iter()
            .all(|entry| entry.entry.expect("node").node != node)
    );
}

#[test]
fn a_removed_directory_stays_listable_through_its_open_handle() {
    let (fs, _folder, root) = one_share();
    let dir = fs.mkdir(root, "dir", 0o755, 0).expect("MKDIR");
    let fh = fs.open_dir(dir.node).expect("OPENDIR");
    fs.rmdir(root, "dir").expect("RMDIR");
    assert_eq!(
        fs.get_attr(dir.node).expect("GETATTR").mode & 0o170000,
        S_IFDIR
    );
    assert_eq!(
        names(&fs.read_dir(dir.node, fh, 0, 4096).expect("READDIR")),
        [".", ".."]
    );
    fs.call(
        op::FSYNCDIR,
        dir.node,
        &[&fh.to_le_bytes()[..], &[0; 8]].concat(),
    )
    .expect("FSYNCDIR");
    fs.release_dir(dir.node, fh).expect("RELEASEDIR");
}
