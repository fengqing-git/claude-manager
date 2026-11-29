//! Nodes hold no fds of their own: they must keep working when their fd falls out of the cache,
//! and must notice when the host put something else at their path.
#![cfg(target_os = "macos")]

#[path = "fs_support/mod.rs"]
mod support;

use std::fs;
use std::os::unix::fs::symlink;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread;

use support::{Fs, ROOT, TempFolder, linux, one_share, open};

/// More than the fd cache holds.
const NODE_COUNT: usize = 8192 + 200;

/// Each test here fills a whole cache, and every tree in the process shares the one fd limit
/// that `SharedTree` sized itself to.
fn serial() -> MutexGuard<'static, ()> {
    static SERIAL: Mutex<()> = Mutex::new(());
    SERIAL.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Directories whose fds are forced open by creating something in each.
fn fill_cache(fs: &Fs, parent: u64, prefix: &str) -> Vec<u64> {
    (0..NODE_COUNT)
        .map(|index| {
            let name = format!("{prefix}{index}");
            let dir = fs.mkdir(parent, &name, 0o755, 0).expect("MKDIR").node;
            fs.lookup(dir, "nothing").expect_err("empty");
            dir
        })
        .collect()
}

#[test]
fn nodes_beyond_the_cache_still_work() {
    let _serial = serial();
    let (fs, folder, root) = one_share();
    let directories = fill_cache(&fs, root, "d");

    // The earliest ones have been evicted by now, and must reopen by walking down again.
    for (index, dir) in directories.iter().enumerate().take(50) {
        let (file, fh) = fs.create(*dir, "file").expect("CREATE");
        fs.write(file.node, fh, 0, b"x").expect("WRITE");
        fs.release(file.node, fh).expect("RELEASE");
        assert!(folder.path.join(format!("d{index}/file")).exists());
    }
    assert!(fs.get_attr(directories[60]).is_ok());
}

#[test]
fn a_deep_path_is_reopened_one_step_at_a_time() {
    let _serial = serial();
    let (fs, folder, root) = one_share();
    let mut parent = root;
    let mut nodes = Vec::new();
    for depth in 0..50 {
        parent = fs
            .mkdir(parent, &format!("level{depth}"), 0o755, 0)
            .expect("MKDIR")
            .node;
        nodes.push(parent);
    }
    let deepest = parent;
    fill_cache(&fs, root, "filler");
    let (file, fh) = fs.create(deepest, "file").expect("CREATE");
    fs.release(file.node, fh).expect("RELEASE");

    let path = (0..50).fold(folder.path.clone(), |path, depth| {
        path.join(format!("level{depth}"))
    });
    assert!(path.join("file").exists());
    assert!(fs.get_attr(nodes[0]).is_ok());
}

#[test]
fn a_file_swapped_on_the_host_is_stale_until_looked_up_again() {
    let _serial = serial();
    let (fs, folder, root) = one_share();
    fs::write(folder.join("file"), b"old").expect("write");
    let old = fs.lookup(root, "file").expect("LOOKUP");

    fs::remove_file(folder.join("file")).expect("remove");
    fs::write(
        folder.join("other"),
        b"keeps the inode number from being reused",
    )
    .expect("write");
    fs::write(folder.join("file"), b"new content").expect("write");

    assert_eq!(fs.get_attr(old.node).map(drop), Err(linux::ESTALE));
    assert_eq!(
        fs.open(old.node, open::RDONLY).map(drop),
        Err(linux::ESTALE)
    );
    assert_eq!(
        fs.open(old.node, open::WRONLY | open::TRUNC).map(drop),
        Err(linux::ESTALE)
    );
    assert_eq!(
        fs::read(folder.join("file")).expect("host"),
        b"new content",
        "not truncated"
    );

    let new = fs.lookup(root, "file").expect("LOOKUP");
    assert_ne!(new.node, old.node);
    assert_eq!(new.attr.size, 11);
}

#[test]
fn a_file_replaced_by_a_symlink_is_stale_not_followed() {
    let _serial = serial();
    let (fs, folder, root) = one_share();
    let outside = TempFolder::new();
    fs::write(outside.join("secret"), b"secret").expect("write");
    fs::write(folder.join("file"), b"inside").expect("write");
    let node = fs.lookup(root, "file").expect("LOOKUP").node;

    fs::remove_file(folder.join("file")).expect("remove");
    symlink(outside.join("secret"), folder.join("file")).expect("symlink");

    assert_eq!(fs.get_attr(node).map(drop), Err(linux::ESTALE));
    assert_eq!(fs.open(node, open::RDONLY).map(drop), Err(linux::ESTALE));
    let truncate = support::SetAttrIn {
        valid: 1 << 3,
        ..Default::default()
    };
    assert_eq!(fs.set_attr(node, truncate).map(drop), Err(linux::ESTALE));
    assert_eq!(fs::read(outside.join("secret")).expect("host"), b"secret");
}

#[test]
fn a_directory_replaced_on_the_host_is_stale_once_its_fd_is_gone() {
    let _serial = serial();
    let (fs, folder, root) = one_share();
    let outside = TempFolder::new();
    fs::write(outside.join("secret"), b"secret").expect("write");
    let dir = fs.mkdir(root, "dir", 0o755, 0).expect("MKDIR").node;
    fs.lookup(dir, "nothing").expect_err("empty");

    fs::rename(folder.join("dir"), folder.join("moved")).expect("rename");
    symlink(&outside.path, folder.join("dir")).expect("symlink");
    fill_cache(&fs, root, "filler");

    assert_eq!(fs.lookup(dir, "secret").map(drop), Err(linux::ESTALE));
    assert_eq!(fs.create(dir, "planted").map(drop), Err(linux::ESTALE));
    assert!(!outside.join("planted").exists());
}

#[test]
fn a_directory_moved_on_the_host_is_found_again_by_lookup() {
    let _serial = serial();
    let (fs, folder, root) = one_share();
    let dir = fs.mkdir(root, "dir", 0o755, 0).expect("MKDIR").node;
    let (file, fh) = fs.create(dir, "file").expect("CREATE");
    fs.release(file.node, fh).expect("RELEASE");

    fs::rename(folder.join("dir"), folder.join("moved")).expect("rename");
    fill_cache(&fs, root, "filler");
    assert_eq!(fs.get_attr(file.node).map(drop), Err(linux::ESTALE));

    assert_eq!(
        fs.lookup(root, "moved").expect("LOOKUP").node,
        dir,
        "same inode, same node"
    );
    assert!(
        fs.get_attr(file.node).is_ok(),
        "the child's path works again"
    );
}

#[test]
fn directories_swapped_on_the_host_do_not_make_a_loop() {
    let _serial = serial();
    let (fs, folder, root) = one_share();
    let a = fs.mkdir(root, "a", 0o755, 0).expect("MKDIR").node;
    let b = fs.mkdir(a, "b", 0o755, 0).expect("MKDIR").node;
    fs.lookup(b, "nothing").expect_err("empty");

    // a/b becomes b, then a moves under it: the table still says a is b's parent.
    fs::rename(folder.join("a/b"), folder.join("b")).expect("rename");
    fs::rename(folder.join("a"), folder.join("b/a")).expect("rename");

    // b's fd is still cached, so this finds a below b. Recording that would make a loop.
    assert_eq!(fs.lookup(b, "a").expect("LOOKUP").node, a);
    fill_cache(&fs, root, "filler");

    // With the fds gone, the stale location is reported rather than walked forever.
    assert_eq!(fs.get_attr(b).map(drop), Err(linux::ESTALE));
    assert_eq!(fs.lookup(root, "b").expect("LOOKUP").node, b);
    assert!(fs.get_attr(b).is_ok());
    assert_eq!(fs.lookup(b, "a").expect("LOOKUP").node, a);
    assert!(fs.get_attr(a).is_ok());
}

#[test]
fn many_threads_can_share_the_tree() {
    let _serial = serial();
    let (fs, folder, root) = one_share();
    let shared = fs.mkdir(root, "shared", 0o755, 0).expect("MKDIR").node;
    thread::scope(|scope| {
        for worker in 0..8 {
            let fs = &fs;
            scope.spawn(move || {
                for round in 0..200 {
                    let name = format!("w{worker}-{round}");
                    let (file, fh) = fs.create(shared, &name).expect("CREATE");
                    fs.write(file.node, fh, 0, name.as_bytes()).expect("WRITE");
                    assert_eq!(
                        fs.read(file.node, fh, 0, 64).expect("READ"),
                        name.as_bytes()
                    );
                    fs.release(file.node, fh).expect("RELEASE");
                    fs.get_attr(file.node).expect("GETATTR");
                    let dir_fh = fs.open_dir(shared).expect("OPENDIR");
                    fs.read_dir_plus(shared, dir_fh, 0, 4096)
                        .expect("READDIRPLUS");
                    fs.release_dir(shared, dir_fh).expect("RELEASEDIR");
                    if round % 2 == 0 {
                        fs.unlink(shared, &name).expect("UNLINK");
                    }
                }
            });
        }
    });
    let remaining = fs::read_dir(folder.join("shared")).expect("host").count();
    assert_eq!(remaining, 8 * 100);
    assert!(fs.lookup(ROOT, "s").is_ok());
}

#[test]
fn replace_can_race_with_requests() {
    let _serial = serial();
    let (fs, folder, _root) = one_share();
    let other = TempFolder::new();
    thread::scope(|scope| {
        let fs = &fs;
        let folder = &folder;
        let other = &other;
        scope.spawn(move || {
            for _ in 0..200 {
                fs.share(&[("s", &other.path, false)]);
                fs.share(&[("s", &folder.path, false)]);
            }
        });
        for _ in 0..4 {
            scope.spawn(move || {
                for round in 0..2000 {
                    let Ok(root) = fs.lookup(ROOT, "s") else {
                        continue;
                    };
                    if let Ok((file, fh)) = fs.create(root.node, &format!("f{}", round % 7)) {
                        let _ = fs.write(file.node, fh, 0, b"x");
                        let _ = fs.release(file.node, fh);
                        fs.forget(file.node, 1);
                    }
                    fs.forget(root.node, 1);
                }
            });
        }
    });
    assert!(fs.lookup(ROOT, "s").is_ok());
}
