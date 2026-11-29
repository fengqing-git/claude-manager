//! Nothing the guest sends may reach outside a share: symlinks, odd names, odd share paths.
#![cfg(target_os = "macos")]

#[path = "fs_support/mod.rs"]
mod support;

use std::fs;
use std::os::unix::fs::symlink;

use support::{Fs, ROOT, SetAttrIn, TempFolder, linux, one_share, open};

const S_IFLNK: u32 = 0o120000;
const SECRET: &[u8] = b"outside the share";

fn share_with_escapes() -> (Fs, TempFolder, TempFolder, u64) {
    let (fs, folder, root) = one_share();
    let outside = TempFolder::new();
    fs::write(outside.join("secret"), SECRET).expect("write");
    symlink(outside.join("secret"), folder.join("escape")).expect("symlink");
    symlink(&outside.path, folder.join("escape-dir")).expect("symlink");
    (fs, folder, outside, root)
}

#[test]
fn a_symlink_out_of_the_share_is_only_ever_a_symlink() {
    let (fs, _folder, outside, root) = share_with_escapes();
    let link = fs.lookup(root, "escape").expect("LOOKUP");
    assert_eq!(link.attr.mode & 0o170000, S_IFLNK);
    assert_ne!(link.attr.size, SECRET.len() as u64);
    assert_eq!(
        fs.get_attr(link.node).expect("GETATTR").mode & 0o170000,
        S_IFLNK
    );
    let target = fs.read_link(link.node).expect("READLINK");
    assert_eq!(std::path::Path::new(&target), outside.join("secret"));

    assert_eq!(
        fs.open(link.node, open::RDONLY).map(drop),
        Err(linux::ELOOP)
    );
    assert_eq!(
        fs.open(link.node, open::WRONLY | open::TRUNC).map(drop),
        Err(linux::ELOOP)
    );
    assert_eq!(
        fs::read(outside.join("secret")).expect("still there"),
        SECRET
    );
}

#[test]
fn a_symlink_cannot_be_walked_through() {
    let (fs, _folder, _outside, root) = share_with_escapes();
    let link = fs.lookup(root, "escape-dir").expect("LOOKUP");
    assert_eq!(
        fs.lookup(link.node, "secret").map(drop),
        Err(linux::ENOTDIR)
    );
    assert_eq!(fs.open_dir(link.node).map(drop), Err(linux::ENOTDIR));
    assert_eq!(
        fs.create(link.node, "planted").map(drop),
        Err(linux::ENOTDIR)
    );
    assert_eq!(
        fs.mkdir(link.node, "planted", 0o755, 0).map(drop),
        Err(linux::ENOTDIR)
    );
    assert_eq!(
        fs.symlink(link.node, "planted", "x").map(drop),
        Err(linux::ENOTDIR)
    );
    assert_eq!(fs.unlink(link.node, "secret"), Err(linux::ENOTDIR));
    assert_eq!(
        fs.rename(link.node, "secret", root, "stolen"),
        Err(linux::ENOTDIR)
    );
}

#[test]
fn creating_through_a_dangling_symlink_is_refused() {
    let (fs, folder, root) = one_share();
    let outside = TempFolder::new();
    symlink(outside.join("planted"), folder.join("dangling")).expect("symlink");
    assert_eq!(fs.create(root, "dangling").map(drop), Err(linux::ELOOP));
    assert!(!outside.join("planted").exists());
}

#[test]
fn metadata_changes_on_a_symlink_leave_the_target_alone() {
    let (fs, folder, outside, root) = share_with_escapes();
    let before = fs::metadata(outside.join("secret")).expect("host");
    let link = fs.lookup(root, "escape").expect("LOOKUP");

    let chmod = SetAttrIn {
        valid: 1,
        mode: 0o600,
        ..Default::default()
    };
    fs.set_attr(link.node, chmod).expect("SETATTR");
    let truncate = SetAttrIn {
        valid: 1 << 3,
        size: 0,
        ..Default::default()
    };
    assert_eq!(
        fs.set_attr(link.node, truncate).map(drop),
        Err(linux::EINVAL)
    );
    fs.set_xattr(link.node, "user.tag", b"x", 0)
        .expect("SETXATTR on the link itself");

    let after = fs::metadata(outside.join("secret")).expect("host");
    assert_eq!(after.len(), SECRET.len() as u64);
    assert_eq!(
        std::os::unix::fs::PermissionsExt::mode(&after.permissions()),
        std::os::unix::fs::PermissionsExt::mode(&before.permissions())
    );
    assert_eq!(
        fs.get_xattr(link.node, "user.tag", 10).expect("GETXATTR"),
        b"x"
    );
    let list_attributes = |arguments: &[&str], path: &std::path::Path| {
        let output = std::process::Command::new("/usr/bin/xattr")
            .args(arguments)
            .arg(path)
            .output()
            .expect("run xattr");
        String::from_utf8(output.stdout).expect("utf-8 output")
    };
    assert!(
        !list_attributes(&[], &outside.join("secret")).contains("tag"),
        "the target has no new attribute"
    );
    assert!(
        list_attributes(&["-s"], &folder.join("escape")).contains("tag"),
        "the link itself does"
    );
}

#[test]
fn a_hard_link_to_a_symlink_stays_a_symlink() {
    let (fs, folder, _outside, root) = share_with_escapes();
    let link = fs.lookup(root, "escape").expect("LOOKUP");
    let linked = fs.link(link.node, root, "second").expect("LINK");
    assert_eq!(linked.attr.mode & 0o170000, S_IFLNK);
    assert!(
        fs::symlink_metadata(folder.join("second"))
            .expect("host")
            .is_symlink()
    );
}

#[test]
fn names_that_could_escape_are_refused_by_every_operation() {
    let (fs, folder, root) = one_share();
    let outside = TempFolder::new();
    let (file, fh) = fs.create(root, "file").expect("CREATE");
    fs.release(file.node, fh).expect("RELEASE");
    let escape = format!(
        "../{}",
        outside
            .path
            .file_name()
            .expect("name")
            .to_str()
            .expect("utf-8")
    );

    for bad in [
        "..",
        ".",
        "a/b",
        "/",
        "/etc/passwd",
        "../x",
        escape.as_str(),
        "",
    ] {
        let is_dot = bad == "." || bad == "..";
        let expected_lookup = if is_dot { linux::ENOENT } else { linux::EINVAL };
        assert_eq!(
            fs.lookup(root, bad).map(drop),
            Err(expected_lookup),
            "LOOKUP {bad:?}"
        );
        assert_eq!(
            fs.create(root, bad).map(drop),
            Err(linux::EINVAL),
            "CREATE {bad:?}"
        );
        assert_eq!(
            fs.mkdir(root, bad, 0o755, 0).map(drop),
            Err(linux::EINVAL),
            "MKDIR {bad:?}"
        );
        assert_eq!(
            fs.mknod(root, bad, 0o644, 0).map(drop),
            Err(linux::EINVAL),
            "MKNOD {bad:?}"
        );
        assert_eq!(
            fs.symlink(root, bad, "x").map(drop),
            Err(linux::EINVAL),
            "SYMLINK {bad:?}"
        );
        assert_eq!(
            fs.link(file.node, root, bad).map(drop),
            Err(linux::EINVAL),
            "LINK {bad:?}"
        );
        assert_eq!(fs.unlink(root, bad), Err(linux::EINVAL), "UNLINK {bad:?}");
        assert_eq!(fs.rmdir(root, bad), Err(linux::EINVAL), "RMDIR {bad:?}");
        assert_eq!(
            fs.rename(root, bad, root, "x"),
            Err(linux::EINVAL),
            "RENAME from {bad:?}"
        );
        assert_eq!(
            fs.rename(root, "file", root, bad),
            Err(linux::EINVAL),
            "RENAME to {bad:?}"
        );
    }
    assert!(folder.join("file").exists());
    assert!(outside.path.exists());
}

#[test]
fn names_over_the_limit_are_too_long() {
    let (fs, _folder, root) = one_share();
    let long = "x".repeat(1025);
    assert_eq!(fs.lookup(root, &long).map(drop), Err(linux::ENAMETOOLONG));
    assert_eq!(fs.create(root, &long).map(drop), Err(linux::ENAMETOOLONG));
    // The volume's own limit is 255 characters, not bytes.
    assert_eq!(
        fs.create(root, &"x".repeat(256)).map(drop),
        Err(linux::ENAMETOOLONG)
    );
    assert!(fs.create(root, &"x".repeat(255)).is_ok());
    assert!(fs.create(root, &"專".repeat(100)).is_ok());
}

#[test]
fn a_share_path_through_a_symlink_is_refused() {
    let real = TempFolder::new();
    fs::create_dir(real.join("inner")).expect("mkdir");
    symlink(real.join("inner"), real.join("alias")).expect("symlink");
    fs::create_dir(real.join("inner/deep")).expect("mkdir");

    let fs = Fs::new();
    let via_alias = real.join("alias");
    let through = real.join("alias/deep");
    for path in [&via_alias, &through] {
        let result = fs.tree.replace(support::shares_of(&[("s", path, false)]));
        let error = result.expect_err("refused").raw_os_error();
        assert!(
            matches!(error, Some(libc::ELOOP | libc::ENOTDIR)),
            "{path:?}: {error:?}"
        );
    }
    // macOS's own /tmp is a symlink to /private/tmp.
    let result = fs.tree.replace(support::shares_of(&[(
        "s",
        std::path::Path::new("/tmp"),
        false,
    )]));
    assert!(result.is_err());

    assert_eq!(fs.lookup(ROOT, "s").map(drop), Err(linux::ENOENT));
    fs.share(&[("s", &real.join("inner/deep"), false)]);
    assert!(fs.lookup(ROOT, "s").is_ok());
}

#[test]
fn a_share_path_must_be_canonical_and_a_directory() {
    let real = TempFolder::new();
    fs::write(real.join("file"), b"x").expect("write");
    let fs = Fs::new();
    let bad_paths = [
        std::path::PathBuf::from("relative/path"),
        std::path::PathBuf::from("/"),
        real.path.join("."),
        real.path
            .join("..")
            .join(real.path.file_name().expect("name")),
        std::path::PathBuf::from(format!("{}/", real.path.display())),
        real.join("file"),
        real.join("missing"),
    ];
    for path in &bad_paths {
        let shares = support::shares_of(&[("s", path, false)]);
        assert!(fs.tree.replace(shares).is_err(), "{path:?}");
    }
    assert_eq!(fs.lookup(ROOT, "s").map(drop), Err(linux::ENOENT));
}

#[test]
fn bad_share_keys_are_refused() {
    let folder = TempFolder::new();
    let fs = Fs::new();
    for key in ["", ".", "..", "a/b"] {
        let shares = support::shares_of(&[(key, &folder.path, false)]);
        assert!(fs.tree.replace(shares).is_err(), "{key:?}");
    }
    let twice = support::shares_of(&[("s", &folder.path, false), ("s", &folder.path, true)]);
    assert!(fs.tree.replace(twice).is_err());
    assert_eq!(fs.lookup(ROOT, "s").map(drop), Err(linux::ENOENT));
}
