//! Read-only shares, the virtual root, and what `replace` does to what is already open.
#![cfg(target_os = "macos")]

#[path = "fs_support/mod.rs"]
mod support;

use std::fs;

use support::{Fs, ROOT, SetAttrIn, TempFolder, linux, one_share, open};

#[test]
fn a_read_only_share_refuses_every_write() {
    let folder = TempFolder::new();
    fs::write(folder.join("file"), b"content").expect("write");
    fs::create_dir(folder.join("dir")).expect("mkdir");
    fs::write(folder.join("dir/inner"), b"x").expect("write");
    let fs = Fs::new();
    fs.share(&[("s", &folder.path, true)]);
    let root = fs.lookup(ROOT, "s").expect("LOOKUP").node;
    let file = fs.lookup(root, "file").expect("LOOKUP").node;

    assert_eq!(fs.open(file, open::WRONLY).map(drop), Err(linux::EROFS));
    assert_eq!(fs.open(file, open::RDWR).map(drop), Err(linux::EROFS));
    assert_eq!(
        fs.open(file, open::RDONLY | open::TRUNC).map(drop),
        Err(linux::EROFS)
    );
    assert_eq!(fs.create(root, "new").map(drop), Err(linux::EROFS));
    assert_eq!(fs.mkdir(root, "new", 0o755, 0).map(drop), Err(linux::EROFS));
    assert_eq!(fs.mknod(root, "new", 0o644, 0).map(drop), Err(linux::EROFS));
    assert_eq!(fs.symlink(root, "new", "x").map(drop), Err(linux::EROFS));
    assert_eq!(fs.link(file, root, "new").map(drop), Err(linux::EROFS));
    assert_eq!(fs.unlink(root, "file"), Err(linux::EROFS));
    assert_eq!(fs.rmdir(root, "dir"), Err(linux::EROFS));
    assert_eq!(fs.rename(root, "file", root, "new"), Err(linux::EROFS));
    assert_eq!(fs.rename2(root, "file", root, "dir", 2), Err(linux::EROFS));
    for valid in [1, 1 << 1, 1 << 2, 1 << 3, 1 << 4, 1 << 5] {
        let change = SetAttrIn {
            valid,
            ..Default::default()
        };
        assert_eq!(
            fs.set_attr(file, change).map(drop),
            Err(linux::EROFS),
            "SETATTR {valid}"
        );
    }
    assert_eq!(fs.set_xattr(file, "user.x", b"x", 0), Err(linux::EROFS));
    assert_eq!(fs.remove_xattr(file, "user.x"), Err(linux::EROFS));
    assert_eq!(fs.access(file, 2), Err(linux::EROFS));

    // Reading still works, and writing through a read handle hits the share's flag first.
    let fh = fs.open(file, open::RDONLY).expect("OPEN");
    assert_eq!(fs.read(file, fh, 0, 100).expect("READ"), b"content");
    assert_eq!(fs.write(file, fh, 0, b"x"), Err(linux::EROFS));
    assert_eq!(fs.fallocate(file, fh, 0, 10, 0), Err(linux::EROFS));
    let by_handle = SetAttrIn {
        valid: (1 << 3) | (1 << 6),
        fh,
        ..Default::default()
    };
    assert_eq!(fs.set_attr(file, by_handle).map(drop), Err(linux::EROFS));
    fs.release(file, fh).expect("RELEASE");

    assert_eq!(fs::read(folder.join("file")).expect("host"), b"content");
    assert!(folder.join("dir/inner").exists());
}

#[test]
fn the_virtual_root_cannot_be_changed() {
    let (fs, folder, root) = one_share();
    let (file, fh) = fs.create(root, "file").expect("CREATE");
    fs.release(file.node, fh).expect("RELEASE");

    assert_eq!(fs.create(ROOT, "new").map(drop), Err(linux::EACCES));
    assert_eq!(
        fs.mkdir(ROOT, "new", 0o755, 0).map(drop),
        Err(linux::EACCES)
    );
    assert_eq!(
        fs.mknod(ROOT, "new", 0o644, 0).map(drop),
        Err(linux::EACCES)
    );
    assert_eq!(fs.symlink(ROOT, "new", "x").map(drop), Err(linux::EACCES));
    assert_eq!(
        fs.link(file.node, ROOT, "new").map(drop),
        Err(linux::EACCES)
    );
    assert_eq!(fs.unlink(ROOT, "s"), Err(linux::EACCES));
    assert_eq!(fs.rmdir(ROOT, "s"), Err(linux::EACCES));
    assert_eq!(fs.rename(ROOT, "s", ROOT, "t"), Err(linux::EACCES));
    assert_eq!(fs.rename(ROOT, "s", root, "t"), Err(linux::EACCES));
    assert_eq!(fs.rename(root, "file", ROOT, "t"), Err(linux::EACCES));
    let change = SetAttrIn {
        valid: 1,
        mode: 0o777,
        ..Default::default()
    };
    assert_eq!(fs.set_attr(ROOT, change).map(drop), Err(linux::EROFS));
    assert!(folder.path.exists());
    assert!(fs.lookup(ROOT, "s").is_ok());
}

#[test]
fn removing_a_share_revokes_its_nodes_and_handles() {
    let (fs, folder, root) = one_share();
    let kept = TempFolder::new();
    fs.share(&[("s", &folder.path, false), ("kept", &kept.path, false)]);
    let kept_root = fs.lookup(ROOT, "kept").expect("LOOKUP").node;
    let (kept_file, kept_fh) = fs.create(kept_root, "file").expect("CREATE");
    let kept_dir_fh = fs.open_dir(kept_root).expect("OPENDIR");

    let (file, fh) = fs.create(root, "file").expect("CREATE");
    fs.write(file.node, fh, 0, b"data").expect("WRITE");
    let dir = fs.mkdir(root, "dir", 0o755, 0).expect("MKDIR");
    let dir_fh = fs.open_dir(dir.node).expect("OPENDIR");

    fs.share(&[("kept", &kept.path, false)]);

    let stale = Err(linux::ESTALE);
    assert_eq!(fs.get_attr(file.node).map(drop), stale);
    assert_eq!(fs.get_attr(root).map(drop), stale);
    assert_eq!(fs.lookup(root, "file").map(drop), stale);
    assert_eq!(fs.create(root, "new").map(drop), stale);
    assert_eq!(fs.read(file.node, fh, 0, 4).map(drop), stale);
    assert_eq!(fs.write(file.node, fh, 0, b"x").map(drop), stale);
    assert_eq!(fs.fsync(file.node, fh), stale);
    assert_eq!(fs.get_attr_fh(file.node, fh).map(drop), stale);
    assert_eq!(fs.read_dir(dir.node, dir_fh, 0, 4096).map(drop), stale);
    assert_eq!(fs.lookup(ROOT, "s").map(drop), Err(linux::ENOENT));
    assert_eq!(fs.release(file.node, fh), stale);
    assert_eq!(fs::read(folder.join("file")).expect("host"), b"data");

    // The guest's late FORGET of a revoked node is harmless.
    fs.forget(file.node, 1);

    // What was not removed is not touched: its handles still work.
    fs.write(kept_file.node, kept_fh, 0, b"kept")
        .expect("WRITE");
    assert_eq!(
        fs.read(kept_file.node, kept_fh, 0, 10).expect("READ"),
        b"kept"
    );
    assert!(fs.read_dir(kept_root, kept_dir_fh, 0, 4096).is_ok());
    assert_eq!(fs.lookup(ROOT, "kept").expect("LOOKUP").node, kept_root);
}

#[test]
fn listing_the_same_share_again_keeps_everything() {
    let (fs, folder, root) = one_share();
    let (file, fh) = fs.create(root, "file").expect("CREATE");
    fs.share(&[("s", &folder.path, false)]);
    fs.write(file.node, fh, 0, b"x").expect("WRITE");
    assert_eq!(fs.lookup(ROOT, "s").expect("LOOKUP").node, root);
}

#[test]
fn changing_path_or_read_only_counts_as_remove_plus_add() {
    let (fs, folder, root) = one_share();
    let (file, fh) = fs.create(root, "file").expect("CREATE");

    fs.share(&[("s", &folder.path, true)]);
    assert_eq!(fs.read(file.node, fh, 0, 1).map(drop), Err(linux::ESTALE));
    assert_eq!(fs.get_attr(root).map(drop), Err(linux::ESTALE));
    let read_only_root = fs.lookup(ROOT, "s").expect("LOOKUP").node;
    assert_ne!(read_only_root, root);
    assert_eq!(
        fs.create(read_only_root, "new").map(drop),
        Err(linux::EROFS)
    );

    let other = TempFolder::new();
    fs.share(&[("s", &other.path, true)]);
    assert_eq!(fs.get_attr(read_only_root).map(drop), Err(linux::ESTALE));
    let other_root = fs.lookup(ROOT, "s").expect("LOOKUP").node;
    assert_eq!(fs.lookup(other_root, "file").map(drop), Err(linux::ENOENT));
}

#[test]
fn a_failed_replace_adds_nothing_but_keeps_its_removals() {
    let (fs, folder, root) = one_share();
    let good = TempFolder::new();
    let shares = support::shares_of(&[
        ("new-good", &good.path, false),
        ("new-bad", &folder.join("missing"), false),
    ]);
    assert!(fs.tree.replace(shares).is_err());
    assert_eq!(
        fs.lookup(ROOT, "s").map(drop),
        Err(linux::ENOENT),
        "the removal stays"
    );
    assert_eq!(fs.get_attr(root).map(drop), Err(linux::ESTALE));
    assert_eq!(
        fs.lookup(ROOT, "new-good").map(drop),
        Err(linux::ENOENT),
        "nothing was added"
    );
}

#[test]
fn a_share_cannot_be_left_by_rename_or_link() {
    let one = TempFolder::new();
    let two = TempFolder::new();
    let read_only = TempFolder::new();
    let fs = Fs::new();
    fs.share(&[
        ("a", &one.path, false),
        ("b", &two.path, false),
        ("ro", &read_only.path, true),
    ]);
    let a = fs.lookup(ROOT, "a").expect("LOOKUP").node;
    let b = fs.lookup(ROOT, "b").expect("LOOKUP").node;
    let ro = fs.lookup(ROOT, "ro").expect("LOOKUP").node;
    fs::write(one.join("file"), b"x").expect("write");
    let file = fs.lookup(a, "file").expect("LOOKUP");

    assert_eq!(fs.rename(a, "file", b, "moved"), Err(linux::EXDEV));
    assert_eq!(fs.rename2(a, "file", b, "moved", 1), Err(linux::EXDEV));
    assert_eq!(fs.link(file.node, b, "linked").map(drop), Err(linux::EXDEV));
    assert_eq!(fs.rename(a, "file", ro, "moved"), Err(linux::EROFS));
    assert!(one.join("file").exists());
    assert!(!two.join("moved").exists());
    assert!(!two.join("linked").exists());
}

#[test]
fn the_same_file_in_two_shares_keeps_each_share_s_rules() {
    let parent = TempFolder::new();
    fs::create_dir(parent.join("one")).expect("mkdir");
    fs::create_dir(parent.join("two")).expect("mkdir");
    fs::write(parent.join("one/file"), b"x").expect("write");
    fs::hard_link(parent.join("one/file"), parent.join("two/file")).expect("link");
    let fs = Fs::new();
    fs.share(&[
        ("rw", &parent.join("one"), false),
        ("ro", &parent.join("two"), true),
    ]);
    let rw = fs.lookup(ROOT, "rw").expect("LOOKUP").node;
    let ro = fs.lookup(ROOT, "ro").expect("LOOKUP").node;
    let writable = fs.lookup(rw, "file").expect("LOOKUP");
    let read_only = fs.lookup(ro, "file").expect("LOOKUP");
    assert_ne!(writable.node, read_only.node);
    assert_eq!(writable.attr.ino, read_only.attr.ino);
    assert_eq!(
        fs.open(read_only.node, open::WRONLY).map(drop),
        Err(linux::EROFS)
    );
    assert!(fs.open(writable.node, open::WRONLY).is_ok());
}

/// A lookup already under way when a share is withdrawn must not bring it back: until the guest
/// reconnects, such a node would keep the whole folder reachable.
#[test]
fn a_lookup_racing_a_withdrawal_cannot_bring_the_share_back() {
    use std::sync::atomic::{AtomicBool, Ordering};

    let folder = TempFolder::new();
    fs::write(folder.join("file"), b"content").expect("write");
    let fs = Fs::new();
    for _ in 0..300 {
        fs.share(&[("s", &folder.path, false)]);
        let withdrawn = AtomicBool::new(false);
        let nodes = std::thread::scope(|scope| {
            let lookups: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| {
                        let mut nodes = Vec::new();
                        // Stops some time after the withdrawal, so the two overlap.
                        let mut extra = 32;
                        while extra > 0 {
                            if withdrawn.load(Ordering::Acquire) {
                                extra -= 1;
                            }
                            if let Ok(entry) = fs.lookup(ROOT, "s") {
                                nodes.push(entry.node);
                            }
                        }
                        nodes
                    })
                })
                .collect();
            std::thread::yield_now();
            fs.share(&[]);
            withdrawn.store(true, Ordering::Release);
            lookups
                .into_iter()
                .flat_map(|lookup| lookup.join().expect("the lookup thread"))
                .collect::<Vec<_>>()
        });
        assert_eq!(fs.lookup(ROOT, "s").map(drop), Err(linux::ENOENT));
        for node in nodes {
            assert!(
                fs.lookup(node, "file").is_err(),
                "node {node} still reaches a withdrawn folder"
            );
        }
    }
}
