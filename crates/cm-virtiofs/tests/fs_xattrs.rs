//! Extended attributes: only `user.`, and nothing of Apple's.
#![cfg(target_os = "macos")]

#[path = "fs_support/mod.rs"]
mod support;

use std::fs;

use support::{ROOT, linux, one_share};

#[test]
fn user_xattrs_round_trip_without_their_prefix_on_the_host() {
    let (fs, folder, root) = one_share();
    let (file, fh) = fs.create(root, "file").expect("CREATE");
    fs.release(file.node, fh).expect("RELEASE");

    assert_eq!(
        fs.get_xattr(file.node, "user.test", 100),
        Err(linux::ENODATA)
    );
    fs.set_xattr(file.node, "user.test", b"value", 0)
        .expect("SETXATTR");
    assert_eq!(
        fs.get_xattr(file.node, "user.test", 100).expect("GETXATTR"),
        b"value"
    );
    let size = fs.get_xattr(file.node, "user.test", 0).expect("size query");
    assert_eq!(
        u32::from_le_bytes(size[..4].try_into().expect("four bytes")),
        5
    );
    assert_eq!(fs.get_xattr(file.node, "user.test", 2), Err(linux::ERANGE));

    // XATTR_CREATE is 1 on Linux and 2 on macOS; XATTR_REPLACE is 2 and 4.
    assert_eq!(
        fs.set_xattr(file.node, "user.test", b"x", 1),
        Err(linux::EEXIST)
    );
    fs.set_xattr(file.node, "user.test", b"new", 2)
        .expect("XATTR_REPLACE");
    assert_eq!(
        fs.set_xattr(file.node, "user.other", b"x", 2),
        Err(linux::ENODATA)
    );
    assert_eq!(
        fs.set_xattr(file.node, "user.other", b"x", 3),
        Err(linux::EINVAL)
    );

    let host = host_xattr(&folder.join("file"), "test");
    assert_eq!(host.as_deref(), Some(&b"new"[..]));

    fs.set_xattr(file.node, "user.second", b"2", 0)
        .expect("SETXATTR");
    let list = fs.list_xattr(file.node, 100).expect("LISTXATTR");
    assert!(list.windows(10).any(|w| w == b"user.test\0"));
    assert!(list.windows(12).any(|w| w == b"user.second\0"));
    let size = fs.list_xattr(file.node, 0).expect("size query");
    assert_eq!(
        u32::from_le_bytes(size[..4].try_into().expect("four bytes")) as usize,
        list.len()
    );
    assert_eq!(fs.list_xattr(file.node, 3), Err(linux::ERANGE));

    fs.remove_xattr(file.node, "user.test")
        .expect("REMOVEXATTR");
    assert_eq!(
        fs.get_xattr(file.node, "user.test", 100),
        Err(linux::ENODATA)
    );
    assert_eq!(fs.remove_xattr(file.node, "user.test"), Err(linux::ENODATA));
    assert!(host_xattr(&folder.join("file"), "test").is_none());
}

#[test]
fn only_the_user_namespace_is_reachable() {
    let (fs, _folder, root) = one_share();
    let (file, fh) = fs.create(root, "file").expect("CREATE");
    fs.release(file.node, fh).expect("RELEASE");
    for name in [
        "security.capability",
        "system.posix_acl_access",
        "trusted.x",
        "plain",
    ] {
        assert_eq!(
            fs.get_xattr(file.node, name, 100),
            Err(linux::ENODATA),
            "{name}"
        );
        assert_eq!(
            fs.set_xattr(file.node, name, b"x", 0),
            Err(linux::EOPNOTSUPP),
            "{name}"
        );
        assert_eq!(
            fs.remove_xattr(file.node, name),
            Err(linux::ENODATA),
            "{name}"
        );
    }
    assert_eq!(fs.get_xattr(ROOT, "user.x", 100), Err(linux::ENODATA));
    assert_eq!(fs.set_xattr(ROOT, "user.x", b"x", 0), Err(linux::EROFS));
    assert_eq!(fs.remove_xattr(ROOT, "user.x"), Err(linux::EROFS));
    assert_eq!(fs.list_xattr(ROOT, 100).expect("LISTXATTR"), b"");
}

#[test]
fn apple_attributes_are_hidden_and_cannot_be_removed() {
    let (fs, folder, root) = one_share();
    fs::write(folder.join("downloaded"), b"x").expect("write");
    set_host_xattr(
        &folder.join("downloaded"),
        "com.apple.quarantine",
        b"0081;0;app;",
    );
    set_host_xattr(&folder.join("downloaded"), "visible", b"yes");
    let file = fs.lookup(root, "downloaded").expect("LOOKUP");

    let list = fs.list_xattr(file.node, 1000).expect("LISTXATTR");
    assert_eq!(list, b"user.visible\0");
    for name in ["user.com.apple.quarantine", "user.COM.APPLE.quarantine"] {
        assert_eq!(
            fs.get_xattr(file.node, name, 100),
            Err(linux::ENODATA),
            "{name}"
        );
        assert_eq!(
            fs.remove_xattr(file.node, name),
            Err(linux::ENODATA),
            "{name}"
        );
        assert_eq!(
            fs.set_xattr(file.node, name, b"x", 0),
            Err(linux::EOPNOTSUPP),
            "{name}"
        );
    }
    let kept = host_xattr(&folder.join("downloaded"), "com.apple.quarantine");
    assert_eq!(
        kept.as_deref(),
        Some(&b"0081;0;app;"[..]),
        "the quarantine flag stays on the Mac"
    );
}

#[test]
fn oversize_xattrs_are_refused() {
    let (fs, _folder, root) = one_share();
    let (file, fh) = fs.create(root, "file").expect("CREATE");
    fs.release(file.node, fh).expect("RELEASE");
    let too_big = vec![0; (64 << 10) + 1];
    assert_eq!(
        fs.set_xattr(file.node, "user.big", &too_big, 0),
        Err(7),
        "E2BIG"
    );
    let long_name = format!("user.{}", "x".repeat(128));
    assert_eq!(
        fs.set_xattr(file.node, &long_name, b"x", 0),
        Err(linux::ENAMETOOLONG)
    );
}

fn host_xattr(path: &std::path::Path, name: &str) -> Option<Vec<u8>> {
    let output = std::process::Command::new("/usr/bin/xattr")
        .args(["-p", name])
        .arg(path)
        .output()
        .expect("run xattr");
    output.status.success().then(|| {
        let mut value = output.stdout;
        if value.last() == Some(&b'\n') {
            value.pop();
        }
        value
    })
}

fn set_host_xattr(path: &std::path::Path, name: &str, value: &[u8]) {
    let status = std::process::Command::new("/usr/bin/xattr")
        .args(["-w", name, std::str::from_utf8(value).expect("utf-8 value")])
        .arg(path)
        .status()
        .expect("run xattr");
    assert!(status.success());
}

#[test]
fn directories_and_share_roots_carry_xattrs_too() {
    let (fs, _folder, root) = one_share();
    let dir = fs.mkdir(root, "dir", 0o755, 0).expect("MKDIR").node;
    for node in [root, dir] {
        fs.set_xattr(node, "user.tag", b"value", 0)
            .expect("SETXATTR");
        assert_eq!(
            fs.get_xattr(node, "user.tag", 16).expect("GETXATTR"),
            b"value"
        );
        let list = fs.list_xattr(node, 1024).expect("LISTXATTR");
        assert!(list.windows(9).any(|w| w == b"user.tag\0"));
        fs.remove_xattr(node, "user.tag").expect("REMOVEXATTR");
    }
}

#[test]
fn an_open_file_keeps_its_xattrs_reachable_after_unlink() {
    let (fs, _folder, root) = one_share();
    let (file, fh) = fs.create(root, "file").expect("CREATE");
    fs.set_xattr(file.node, "user.tag", b"value", 0)
        .expect("SETXATTR");
    fs.unlink(root, "file").expect("UNLINK");
    assert_eq!(
        fs.get_xattr(file.node, "user.tag", 16).expect("GETXATTR"),
        b"value"
    );
    fs.release(file.node, fh).expect("RELEASE");
    fs.forget(file.node, 1);
    assert_eq!(fs.get_xattr(file.node, "user.tag", 16), Err(linux::ESTALE));
}
