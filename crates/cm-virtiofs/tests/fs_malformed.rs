//! Requests a real kernel would never send get an error, never a panic.
#![cfg(target_os = "macos")]

#[path = "fs_support/mod.rs"]
mod support;

use std::fs;

use support::{SetAttrIn, in_header, linux, one_share, op, open};

#[test]
fn made_up_node_ids_and_handles_are_refused() {
    let (fs, folder, root) = one_share();
    fs::write(folder.join("file"), b"x").expect("write");
    let file = fs.lookup(root, "file").expect("LOOKUP").node;
    let fh = fs.open(file, open::RDWR).expect("OPEN");
    let dir_fh = fs.open_dir(root).expect("OPENDIR");

    for bad_node in [0, 2_000_000, u64::MAX] {
        assert_eq!(
            fs.get_attr(bad_node).map(drop),
            Err(linux::ESTALE),
            "{bad_node}"
        );
        assert_eq!(
            fs.lookup(bad_node, "file").map(drop),
            Err(linux::ESTALE),
            "{bad_node}"
        );
        assert_eq!(
            fs.create(bad_node, "new").map(drop),
            Err(linux::ESTALE),
            "{bad_node}"
        );
        assert_eq!(
            fs.open(bad_node, 0).map(drop),
            Err(linux::ESTALE),
            "{bad_node}"
        );
        assert_eq!(
            fs.open_dir(bad_node).map(drop),
            Err(linux::ESTALE),
            "{bad_node}"
        );
        assert_eq!(
            fs.read_link(bad_node).map(drop),
            Err(linux::ESTALE),
            "{bad_node}"
        );
        assert_eq!(fs.access(bad_node, 0), Err(linux::ESTALE), "{bad_node}");
        assert_eq!(
            fs.get_xattr(bad_node, "user.x", 10),
            Err(linux::ESTALE),
            "{bad_node}"
        );
        assert_eq!(
            fs.link(bad_node, root, "new").map(drop),
            Err(linux::ESTALE),
            "{bad_node}"
        );
        assert_eq!(
            fs.link(file, bad_node, "new").map(drop),
            Err(linux::ESTALE),
            "{bad_node}"
        );
    }
    for bad_fh in [0, 2_000_000, u64::MAX] {
        assert_eq!(
            fs.read(file, bad_fh, 0, 1).map(drop),
            Err(linux::ESTALE),
            "{bad_fh}"
        );
        assert_eq!(
            fs.write(file, bad_fh, 0, b"x").map(drop),
            Err(linux::ESTALE),
            "{bad_fh}"
        );
        assert_eq!(fs.release(file, bad_fh), Err(linux::ESTALE), "{bad_fh}");
        assert_eq!(
            fs.read_dir(root, bad_fh, 0, 100).map(drop),
            Err(linux::ESTALE),
            "{bad_fh}"
        );
    }

    // A real handle, but of the wrong kind or for another node.
    assert_eq!(fs.read(file, dir_fh, 0, 1).map(drop), Err(linux::EBADF));
    assert_eq!(fs.read(root, fh, 0, 1).map(drop), Err(linux::EBADF));
    assert_eq!(fs.read_dir(root, fh, 0, 100).map(drop), Err(linux::EBADF));
    assert_eq!(fs.release(root, dir_fh + 1000), Err(linux::ESTALE));
    assert_eq!(fs.release_dir(file, fh), Err(linux::EBADF));
    assert_eq!(fs.release(root, dir_fh), Err(linux::EBADF));
    assert_eq!(fs.read(file, fh, 0, 1).expect("READ still works"), b"x");
}

#[test]
fn request_lengths_must_be_truthful() {
    let (fs, _folder, root) = one_share();
    let reply_error = |bytes: Vec<u8>| {
        let (replied, reply) = fs.raw(bytes, 4096);
        assert!(replied);
        let bytes = reply.bytes();
        assert_eq!(bytes.len(), 16);
        i32::from_le_bytes(bytes[4..8].try_into().expect("four bytes"))
    };

    // Claims more than is there, or less.
    let mut request = in_header(op::LOOKUP, 1, root, 100);
    request.extend_from_slice(b"file\0");
    assert_eq!(reply_error(request), -linux::EINVAL);
    let mut request = in_header(op::LOOKUP, 1, root, 41);
    request.extend_from_slice(b"file\0");
    assert_eq!(reply_error(request), -linux::EINVAL);
    assert_eq!(
        reply_error(in_header(op::LOOKUP, 1, root, 0)),
        -linux::EINVAL
    );
    assert_eq!(
        reply_error(in_header(op::LOOKUP, 1, root, u32::MAX)),
        -linux::EINVAL
    );

    // Too short for a header at all.
    for length in [0, 1, 39] {
        assert_eq!(
            reply_error(vec![0; length]),
            -linux::EINVAL,
            "{length} bytes"
        );
    }

    // Extensions were not negotiated.
    let mut request = in_header(op::GETATTR, 1, root, 40 + 16);
    request[36] = 1;
    request.extend_from_slice(&[0; 16]);
    assert_eq!(reply_error(request), -linux::EINVAL);

    // Longer than any request can be.
    let huge = (1 << 20) + 81;
    let mut request = in_header(op::WRITE, 1, root, huge as u32);
    request.resize(huge, 0);
    assert_eq!(reply_error(request), -linux::EINVAL);
}

#[test]
fn arguments_must_be_complete_and_exact() {
    let (fs, folder, root) = one_share();
    fs::write(folder.join("file"), b"x").expect("write");
    let file = fs.lookup(root, "file").expect("LOOKUP").node;
    let fh = fs.open(file, open::RDWR).expect("OPEN");

    assert_eq!(
        fs.call(op::LOOKUP, root, b"file"),
        Err(linux::EINVAL),
        "no NUL"
    );
    assert_eq!(fs.call(op::LOOKUP, root, b""), Err(linux::EINVAL));
    assert_eq!(
        fs.call(op::LOOKUP, root, b"file\0extra\0"),
        Err(linux::EINVAL),
        "trailing bytes"
    );
    assert_eq!(fs.call(op::UNLINK, root, b"file"), Err(linux::EINVAL));
    assert_eq!(
        fs.call(op::MKDIR, root, b"\xff\x01\0\0\0\0\0\0dir"),
        Err(linux::EINVAL)
    );
    assert_eq!(
        fs.call(op::SYMLINK, root, b"only-one\0"),
        Err(linux::EINVAL)
    );
    assert_eq!(fs.call(op::RENAME, root, b"short"), Err(linux::EINVAL));
    assert_eq!(fs.call(op::OPEN, file, &[0; 4]), Err(linux::EINVAL));
    assert_eq!(fs.call(op::GETATTR, file, &[0; 8]), Err(linux::EINVAL));
    assert_eq!(fs.call(op::SETATTR, file, &[0; 87]), Err(linux::EINVAL));
    assert_eq!(fs.call(op::READ, file, &[0; 39]), Err(linux::EINVAL));
    assert_eq!(fs.call(op::WRITE, file, &[0; 39]), Err(linux::EINVAL));
    assert_eq!(fs.call(op::READLINK, file, &[1]), Err(linux::EINVAL));
    assert_eq!(fs.call(op::STATFS, file, &[1]), Err(linux::EINVAL));

    // A WRITE whose size disagrees with the data that follows.
    let mut args = fh.to_le_bytes().to_vec();
    args.extend_from_slice(&0u64.to_le_bytes());
    args.extend_from_slice(&100u32.to_le_bytes());
    args.extend_from_slice(&[0; 20]);
    args.extend_from_slice(b"short");
    assert_eq!(fs.call(op::WRITE, file, &args), Err(linux::EINVAL));
    assert_eq!(fs::read(folder.join("file")).expect("host"), b"x");

    // A SETXATTR whose size disagrees with its value.
    let mut args = 100u32.to_le_bytes().to_vec();
    args.extend_from_slice(&[0; 4]);
    args.extend_from_slice(b"user.x\0short");
    assert_eq!(fs.call(op::SETXATTR, file, &args), Err(linux::EINVAL));
}

#[test]
fn sizes_above_the_negotiated_limit_are_refused() {
    let (fs, folder, root) = one_share();
    fs::write(folder.join("file"), b"x").expect("write");
    let file = fs.lookup(root, "file").expect("LOOKUP").node;
    let fh = fs.open(file, open::RDWR).expect("OPEN");
    let dir_fh = fs.open_dir(root).expect("OPENDIR");

    assert_eq!(
        fs.read(file, fh, 0, (1 << 20) + 1).map(drop),
        Err(linux::EINVAL)
    );
    assert_eq!(
        fs.read_dir(root, dir_fh, 0, (1 << 20) + 1).map(drop),
        Err(linux::EINVAL)
    );
    assert_eq!(fs.read(file, fh, u64::MAX, 1).map(drop), Err(27), "EFBIG");
    assert_eq!(
        fs.write(file, fh, u64::MAX, b"x").map(drop),
        Err(27),
        "EFBIG"
    );
    assert_eq!(fs.fallocate(file, fh, u64::MAX, 2, 0), Err(27), "EFBIG");

    let change = SetAttrIn {
        valid: 1 << 3,
        size: u64::MAX,
        ..Default::default()
    };
    assert_eq!(fs.set_attr(file, change).map(drop), Err(27), "EFBIG");
}

#[test]
fn a_small_read_buffer_gets_a_short_read() {
    let (fs, folder, root) = one_share();
    fs::write(folder.join("file"), vec![7; 4096]).expect("write");
    let file = fs.lookup(root, "file").expect("LOOKUP").node;
    let fh = fs.open(file, open::RDONLY).expect("OPEN");
    let mut args = fh.to_le_bytes().to_vec();
    args.extend_from_slice(&0u64.to_le_bytes());
    args.extend_from_slice(&4096u32.to_le_bytes());
    args.extend_from_slice(&[0; 20]);
    let reply = fs
        .call_with_capacity(op::READ, file, &args, 16 + 100)
        .expect("READ");
    assert_eq!(reply, vec![7; 100]);
}
