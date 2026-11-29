//! GETATTR, SETATTR, STATFS and ACCESS: what the guest sees, and what reaches the Mac.
#![cfg(target_os = "macos")]

#[path = "fs_support/mod.rs"]
mod support;

use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};

use support::{GID, ROOT, SetAttrIn, UID, linux, one_share, op};

const S_IFREG: u32 = 0o100000;
const S_IFDIR: u32 = 0o40000;
const S_IFIFO: u32 = 0o10000;

#[test]
fn attributes_show_the_owner_and_the_host_inode() {
    let (fs, folder, root) = one_share();
    fs::write(folder.join("file"), b"12345").expect("write");
    fs::set_permissions(folder.join("file"), fs::Permissions::from_mode(0o640)).expect("chmod");
    let host = fs::metadata(folder.join("file")).expect("host");
    let file = fs.lookup(root, "file").expect("LOOKUP");
    assert_eq!(file.attr.size, 5);
    assert_eq!(file.attr.mode, S_IFREG | 0o640);
    assert_eq!((file.attr.uid, file.attr.gid), (UID, GID));
    assert_eq!(file.attr.mtime, host.mtime() as u64);
    assert_eq!(
        file.attr.ino & ((1 << 44) - 1),
        host.ino() & ((1 << 44) - 1)
    );

    // The same inode number after a new session, so a git index stays valid.
    fs.init().expect("INIT");
    let root = fs.lookup(ROOT, "s").expect("LOOKUP").node;
    assert_eq!(
        fs.lookup(root, "file").expect("LOOKUP").attr.ino,
        file.attr.ino
    );
}

#[test]
fn chown_stays_in_memory() {
    let (fs, folder, root) = one_share();
    fs::write(folder.join("file"), b"x").expect("write");
    let host_uid = fs::metadata(folder.join("file")).expect("host").uid();
    let file = fs.lookup(root, "file").expect("LOOKUP");

    let attr = fs.set_attr(
        file.node,
        SetAttrIn {
            valid: 1 << 1,
            uid: 0,
            ..Default::default()
        },
    );
    let attr = attr.expect("SETATTR uid");
    assert_eq!((attr.uid, attr.gid), (0, GID));
    let attr = fs.set_attr(
        file.node,
        SetAttrIn {
            valid: 1 << 2,
            gid: 7,
            ..Default::default()
        },
    );
    assert_eq!(attr.expect("SETATTR gid").gid, 7);

    let attr = fs.get_attr(file.node).expect("GETATTR");
    assert_eq!((attr.uid, attr.gid), (0, 7));
    assert_eq!(fs.lookup(root, "file").expect("LOOKUP").attr.uid, 0);
    assert_eq!(
        fs::metadata(folder.join("file")).expect("host").uid(),
        host_uid
    );
}

#[test]
fn chmod_keeps_only_permission_bits() {
    let (fs, folder, root) = one_share();
    let dir = fs.mkdir(root, "dir", 0o755, 0).expect("MKDIR");
    let (file, fh) = fs.create(root, "file").expect("CREATE");
    fs.release(file.node, fh).expect("RELEASE");

    let change = SetAttrIn {
        valid: 1,
        mode: S_IFREG | 0o6741,
        ..Default::default()
    };
    assert_eq!(
        fs.set_attr(file.node, change).expect("SETATTR").mode,
        S_IFREG | 0o741
    );
    assert_eq!(
        fs::metadata(folder.join("file")).expect("host").mode() & 0o7777,
        0o741
    );

    let change = SetAttrIn {
        valid: 1,
        mode: S_IFDIR | 0o7755,
        ..Default::default()
    };
    assert_eq!(
        fs.set_attr(dir.node, change).expect("SETATTR").mode,
        S_IFDIR | 0o1755
    );
    assert_eq!(
        fs::metadata(folder.join("dir")).expect("host").mode() & 0o7777,
        0o1755
    );
}

#[test]
fn chmod_works_on_files_without_read_permission() {
    let (fs, folder, root) = one_share();
    fs::write(folder.join("locked"), b"x").expect("write");
    fs::set_permissions(folder.join("locked"), fs::Permissions::from_mode(0o000)).expect("chmod");
    let file = fs.lookup(root, "locked").expect("LOOKUP");
    assert_eq!(file.attr.mode & 0o777, 0);
    let change = SetAttrIn {
        valid: 1,
        mode: 0o600,
        ..Default::default()
    };
    assert_eq!(
        fs.set_attr(file.node, change).expect("SETATTR").mode & 0o777,
        0o600
    );
}

#[test]
fn truncate_works_with_and_without_a_handle() {
    let (fs, folder, root) = one_share();
    let (file, fh) = fs.create(root, "file").expect("CREATE");
    fs.write(file.node, fh, 0, b"0123456789").expect("WRITE");

    let by_handle = SetAttrIn {
        valid: (1 << 3) | (1 << 6),
        size: 5,
        fh,
        ..Default::default()
    };
    assert_eq!(fs.set_attr(file.node, by_handle).expect("SETATTR").size, 5);
    assert_eq!(fs::metadata(folder.join("file")).expect("host").len(), 5);

    let by_name = SetAttrIn {
        valid: 1 << 3,
        size: 2,
        ..Default::default()
    };
    assert_eq!(fs.set_attr(file.node, by_name).expect("SETATTR").size, 2);
    assert_eq!(fs::metadata(folder.join("file")).expect("host").len(), 2);

    assert_eq!(fs.set_attr(root, by_name).map(drop), Err(linux::EISDIR));
    let bad_handle = SetAttrIn {
        valid: (1 << 3) | (1 << 6),
        size: 1,
        fh: 999,
        ..Default::default()
    };
    assert_eq!(
        fs.set_attr(file.node, bad_handle).map(drop),
        Err(linux::ESTALE)
    );
}

#[test]
fn times_can_be_set_to_a_value_or_to_now() {
    let (fs, folder, root) = one_share();
    fs::write(folder.join("file"), b"x").expect("write");
    let file = fs.lookup(root, "file").expect("LOOKUP");

    let set = SetAttrIn {
        valid: (1 << 4) | (1 << 5),
        atime: 1_000_000_000,
        mtime: 1_200_000_000,
        mtime_nanos: 500,
        ..Default::default()
    };
    let attr = fs.set_attr(file.node, set).expect("SETATTR");
    assert_eq!(attr.mtime, 1_200_000_000);
    assert_eq!(attr.mtime_nanos, 500);
    assert_eq!(
        fs::metadata(folder.join("file")).expect("host").atime(),
        1_000_000_000
    );

    let now = SetAttrIn {
        valid: (1 << 5) | (1 << 8),
        ..Default::default()
    };
    assert!(fs.set_attr(file.node, now).expect("SETATTR").mtime > 1_200_000_000);

    let bad = SetAttrIn {
        valid: 1 << 5,
        mtime_nanos: 1_000_000_000,
        ..Default::default()
    };
    assert_eq!(fs.set_attr(file.node, bad).map(drop), Err(linux::EINVAL));
}

#[test]
fn a_symlink_can_have_its_times_changed_without_touching_the_target() {
    let (fs, folder, root) = one_share();
    fs::write(folder.join("target"), b"x").expect("write");
    let before = fs::metadata(folder.join("target")).expect("host").mtime();
    symlink("target", folder.join("link")).expect("symlink");
    let link = fs.lookup(root, "link").expect("LOOKUP");
    let set = SetAttrIn {
        valid: 1 << 5,
        mtime: 1_000_000_000,
        ..Default::default()
    };
    assert_eq!(
        fs.set_attr(link.node, set).expect("SETATTR").mtime,
        1_000_000_000
    );
    assert_eq!(
        fs::metadata(folder.join("target")).expect("host").mtime(),
        before
    );
}

#[test]
fn a_fifo_takes_metadata_changes_by_name() {
    let (fs, folder, root) = one_share();
    let fifo = fs.mknod(root, "fifo", S_IFIFO | 0o644, 0).expect("MKNOD");
    let change = SetAttrIn {
        valid: 1 | (1 << 5),
        mode: 0o600,
        mtime: 1_000_000_000,
        ..Default::default()
    };
    let attr = fs.set_attr(fifo.node, change).expect("SETATTR");
    assert_eq!(attr.mode, S_IFIFO | 0o600);
    assert_eq!(attr.mtime, 1_000_000_000);
    assert_eq!(
        fs::symlink_metadata(folder.join("fifo"))
            .expect("host")
            .mode()
            & 0o777,
        0o600
    );
    let truncate = SetAttrIn {
        valid: 1 << 3,
        ..Default::default()
    };
    assert_eq!(
        fs.set_attr(fifo.node, truncate).map(drop),
        Err(linux::EINVAL)
    );
    assert_eq!(fs.list_xattr(fifo.node, 100).expect("LISTXATTR"), b"");
}

#[test]
fn statfs_reports_the_share_s_volume() {
    let (fs, _folder, root) = one_share();
    let stats = fs.call(op::STATFS, root, &[]).expect("STATFS");
    assert_eq!(stats.len(), 80);
    let blocks = u64::from_le_bytes(stats[..8].try_into().expect("eight bytes"));
    let bsize = u32::from_le_bytes(stats[40..44].try_into().expect("four bytes"));
    let namelen = u32::from_le_bytes(stats[44..48].try_into().expect("four bytes"));
    assert!(blocks > 0);
    assert!(bsize > 0);
    assert_eq!(namelen, 255);
}

#[test]
fn access_reports_existence_and_read_only() {
    let (fs, folder, root) = one_share();
    fs::write(folder.join("file"), b"x").expect("write");
    let file = fs.lookup(root, "file").expect("LOOKUP");
    fs.access(file.node, 0).expect("F_OK");
    fs.access(file.node, 2).expect("W_OK");
    fs.access(ROOT, 4).expect("R_OK on the root");
    assert_eq!(fs.access(ROOT, 2), Err(linux::EROFS));
    assert_eq!(fs.access(file.node, 8), Err(linux::EINVAL));
    fs::remove_file(folder.join("file")).expect("remove");
    assert_eq!(fs.access(file.node, 0), Err(linux::ESTALE));
}

#[test]
fn a_share_root_takes_metadata_changes_through_its_own_fd() {
    let (fs, folder, root) = one_share();
    let change = SetAttrIn {
        valid: 1 | (1 << 5),
        mode: 0o750,
        mtime: 1_000_000_000,
        ..Default::default()
    };
    let attr = fs.set_attr(root, change).expect("SETATTR");
    assert_eq!(attr.mode & 0o777, 0o750);
    assert_eq!(attr.mtime, 1_000_000_000);
    assert_eq!(
        fs::metadata(&folder.path).expect("host").mode() & 0o777,
        0o750
    );
    let chown = SetAttrIn {
        valid: 1 << 1,
        uid: 0,
        ..Default::default()
    };
    assert_eq!(fs.set_attr(root, chown).expect("SETATTR").uid, 0);
}

#[test]
fn a_directory_with_a_cached_fd_takes_metadata_changes_through_it() {
    let (fs, folder, root) = one_share();
    let dir = fs.mkdir(root, "dir", 0o755, 0).expect("MKDIR").node;
    fs.lookup(dir, "nothing")
        .expect_err("this caches the directory's fd");
    let change = SetAttrIn {
        valid: 1 | (1 << 5),
        mode: 0o700,
        mtime: 1_000_000_000,
        ..Default::default()
    };
    let attr = fs.set_attr(dir, change).expect("SETATTR");
    assert_eq!(attr.mode & 0o777, 0o700);
    assert_eq!(
        fs::metadata(folder.join("dir")).expect("host").mtime(),
        1_000_000_000
    );
}

#[test]
fn a_directory_without_permissions_can_be_given_some_back() {
    let (fs, folder, root) = one_share();
    let dir = fs.mkdir(root, "dir", 0o755, 0).expect("MKDIR").node;
    let lock = SetAttrIn {
        valid: 1,
        mode: 0o000,
        ..Default::default()
    };
    assert_eq!(fs.set_attr(dir, lock).expect("SETATTR").mode & 0o777, 0);
    assert_eq!(fs.get_attr(dir).expect("GETATTR").mode & 0o777, 0);
    let unlock = SetAttrIn {
        valid: 1,
        mode: 0o755,
        ..Default::default()
    };
    assert_eq!(
        fs.set_attr(dir, unlock).expect("SETATTR").mode & 0o777,
        0o755
    );
    assert!(fs.create(dir, "file").is_ok());
    assert!(folder.join("dir/file").exists());
}
