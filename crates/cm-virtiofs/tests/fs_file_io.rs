//! Opening, creating, reading and writing files, checked against what happens on the host.
#![cfg(target_os = "macos")]

#[path = "fs_support/mod.rs"]
mod support;

use std::fs;
use std::os::unix::fs::MetadataExt;

use support::{ROOT, SetAttrIn, linux, one_share, op, open};

const S_IFREG: u32 = 0o100000;

#[test]
fn create_write_read_release_round_trip() {
    let (fs, folder, root) = one_share();
    let (file, fh) = fs.create(root, "hello.txt").expect("CREATE");
    assert_eq!(file.attr.mode & 0o170000, S_IFREG);
    assert_eq!(
        fs.write(file.node, fh, 0, b"hello world").expect("WRITE"),
        11
    );
    assert_eq!(fs.write(file.node, fh, 6, b"there").expect("WRITE"), 5);
    assert_eq!(
        fs.read(file.node, fh, 0, 100).expect("READ"),
        b"hello there"
    );
    assert_eq!(fs.read(file.node, fh, 6, 3).expect("READ"), b"the");
    assert_eq!(
        fs.read(file.node, fh, 100, 3).expect("READ past the end"),
        b""
    );
    fs.fsync(file.node, fh).expect("FSYNC");
    fs.call(
        op::FLUSH,
        file.node,
        &[&fh.to_le_bytes()[..], &[0; 16]].concat(),
    )
    .expect("FLUSH");
    fs.release(file.node, fh).expect("RELEASE");

    assert_eq!(
        fs::read(folder.join("hello.txt")).expect("host file"),
        b"hello there"
    );
    assert_eq!(
        fs.read(file.node, fh, 0, 1).map(drop),
        Err(linux::ESTALE),
        "a released handle"
    );
    assert_eq!(fs.release(file.node, fh), Err(linux::ESTALE));
}

#[test]
fn large_writes_and_reads_use_the_negotiated_size() {
    let (fs, folder, root) = one_share();
    let (file, fh) = fs.create(root, "big").expect("CREATE");
    let data: Vec<u8> = (0..1 << 20).map(|i: u32| i as u8).collect();
    assert_eq!(fs.write(file.node, fh, 0, &data).expect("WRITE"), 1 << 20);
    assert_eq!(fs.read(file.node, fh, 0, 1 << 20).expect("READ"), data);
    assert_eq!(
        fs::metadata(folder.join("big")).expect("host").len(),
        1 << 20
    );
}

#[test]
fn open_respects_access_mode_and_flags() {
    let (fs, folder, root) = one_share();
    fs::write(folder.join("file"), b"content").expect("write");
    let file = fs.lookup(root, "file").expect("LOOKUP");

    let read_only = fs.open(file.node, open::RDONLY).expect("OPEN");
    assert_eq!(
        fs.read(file.node, read_only, 0, 100).expect("READ"),
        b"content"
    );
    assert_eq!(fs.write(file.node, read_only, 0, b"x"), Err(linux::EBADF));
    fs.release(file.node, read_only).expect("RELEASE");

    let appending = fs
        .open(file.node, open::WRONLY | open::APPEND)
        .expect("OPEN");
    fs.write(file.node, appending, 0, b"+more").expect("WRITE");
    assert_eq!(fs.read(file.node, appending, 0, 100), Err(linux::EBADF));
    fs.release(file.node, appending).expect("RELEASE");
    assert_eq!(
        fs::read(folder.join("file")).expect("host"),
        b"content+more"
    );

    let truncating = fs
        .open(file.node, open::WRONLY | open::TRUNC)
        .expect("OPEN");
    fs.release(file.node, truncating).expect("RELEASE");
    assert_eq!(fs::read(folder.join("file")).expect("host"), b"");

    assert_eq!(
        fs.open(file.node, 3).map(drop),
        Err(linux::EINVAL),
        "impossible access mode"
    );
    assert_eq!(fs.open(root, open::RDONLY).map(drop), Err(linux::EISDIR));
    assert_eq!(fs.open(ROOT, open::RDONLY).map(drop), Err(linux::EISDIR));
}

#[test]
fn open_does_not_create_even_if_asked() {
    let (fs, folder, root) = one_share();
    fs::write(folder.join("file"), b"content").expect("write");
    let file = fs.lookup(root, "file").expect("LOOKUP");
    fs::remove_file(folder.join("file")).expect("remove");
    assert_eq!(
        fs.open(file.node, open::WRONLY | open::CREAT).map(drop),
        Err(linux::ESTALE)
    );
    assert!(!folder.join("file").exists());
}

#[test]
fn create_flags_and_mode_are_honored() {
    let (fs, folder, root) = one_share();
    let (file, fh) = fs
        .create_full(root, "a", open::RDWR | open::EXCL, 0o666, 0o027)
        .expect("CREATE");
    assert_eq!(file.attr.mode & 0o7777, 0o640);
    assert_eq!(
        fs::metadata(folder.join("a")).expect("host").mode() & 0o7777,
        0o640
    );
    fs.release(file.node, fh).expect("RELEASE");
    assert_eq!(
        fs.create_full(root, "a", open::RDWR | open::EXCL, 0o644, 0)
            .map(drop),
        Err(linux::EEXIST)
    );
    let (again, fh) = fs
        .create_full(root, "a", open::RDWR, 0o644, 0)
        .expect("reopen");
    assert_eq!(again.node, file.node);
    fs.release(file.node, fh).expect("RELEASE");
}

#[test]
fn creation_drops_setuid_and_setgid() {
    let (fs, folder, root) = one_share();
    let (file, fh) = fs
        .create_full(root, "suid", open::RDWR, 0o6755, 0)
        .expect("CREATE");
    fs.release(file.node, fh).expect("RELEASE");
    assert_eq!(
        fs::metadata(folder.join("suid")).expect("host").mode() & 0o7777,
        0o755
    );

    fs.mknod(root, "node", S_IFREG | 0o6644, 0).expect("MKNOD");
    assert_eq!(
        fs::metadata(folder.join("node")).expect("host").mode() & 0o7777,
        0o644
    );

    fs.mkdir(root, "dir", 0o2755, 0).expect("MKDIR");
    assert_eq!(
        fs::metadata(folder.join("dir")).expect("host").mode() & 0o6000,
        0
    );
}

#[test]
fn a_deleted_file_stays_usable_through_its_open_handle() {
    let (fs, _folder, root) = one_share();
    let (file, fh) = fs.create(root, "file").expect("CREATE");
    fs.write(file.node, fh, 0, b"still here").expect("WRITE");
    fs.unlink(root, "file").expect("UNLINK");
    fs.forget(file.node, 1);

    // fstat in the guest arrives without a handle number.
    let attr = fs.get_attr(file.node).expect("GETATTR");
    assert_eq!(attr.size, 10);
    assert_eq!(attr.nlink, 0);
    assert_eq!(
        fs.get_attr_fh(file.node, fh)
            .expect("GETATTR by handle")
            .size,
        10
    );
    assert_eq!(fs.read(file.node, fh, 0, 100).expect("READ"), b"still here");
    let change = SetAttrIn {
        valid: 1,
        mode: 0o600,
        ..Default::default()
    };
    assert_eq!(
        fs.set_attr(file.node, change).expect("SETATTR").mode & 0o777,
        0o600
    );

    fs.release(file.node, fh).expect("RELEASE");
    assert_eq!(fs.get_attr(file.node).map(drop), Err(linux::ESTALE));
}

#[test]
fn fallocate_extends_and_only_supports_mode_zero() {
    let (fs, folder, root) = one_share();
    let (file, fh) = fs.create(root, "file").expect("CREATE");
    fs.fallocate(file.node, fh, 100, 900, 0).expect("FALLOCATE");
    assert_eq!(fs::metadata(folder.join("file")).expect("host").len(), 1000);
    fs.fallocate(file.node, fh, 0, 10, 0)
        .expect("inside the file");
    assert_eq!(fs::metadata(folder.join("file")).expect("host").len(), 1000);
    for mode in [1, 2, 3, 0x10] {
        assert_eq!(
            fs.fallocate(file.node, fh, 0, 10, mode),
            Err(linux::EOPNOTSUPP),
            "{mode}"
        );
    }
    assert_eq!(fs.fallocate(file.node, fh, 0, 0, 0), Err(linux::EINVAL));
    assert_eq!(fs.fallocate(file.node, 999, 0, 10, 0), Err(linux::ESTALE));
}

#[test]
fn lseek_uses_the_linux_numbers_for_data_and_holes() {
    let (fs, folder, root) = one_share();
    let (file, fh) = fs.create(root, "file").expect("CREATE");
    fs.write(file.node, fh, 0, b"data").expect("WRITE");
    assert_eq!(
        fs.lseek(file.node, fh, 0, 3).expect("SEEK_DATA"),
        0,
        "data is at the start"
    );
    assert_eq!(
        fs.lseek(file.node, fh, 0, 4).expect("SEEK_HOLE"),
        4,
        "the implicit hole at the end"
    );
    assert_eq!(
        fs.lseek(file.node, fh, 100, 3),
        Err(linux::ENXIO),
        "no data past the end"
    );
    assert_eq!(fs.lseek(file.node, fh, 0, 2).expect("SEEK_END"), 4);
    assert_eq!(
        fs.lseek(file.node, fh, 0, 1),
        Err(linux::EINVAL),
        "SEEK_CUR"
    );
    assert_eq!(fs.lseek(file.node, fh, 0, 99), Err(linux::EINVAL));
    assert!(folder.join("file").exists());
}
