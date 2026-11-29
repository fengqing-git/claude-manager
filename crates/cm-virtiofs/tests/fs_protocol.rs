//! INIT negotiation, session lifetime, and the wire-level rules every request follows.
#![cfg(target_os = "macos")]

#[path = "fs_support/mod.rs"]
mod support;

use std::fs;

use support::{Fs, ROOT, TempFolder, in_header, linux, names, one_share, op};

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().expect("four bytes"))
}

const ASYNC_READ: u32 = 1 << 0;
const POSIX_LOCKS: u32 = 1 << 1;
const BIG_WRITES: u32 = 1 << 5;
const AUTO_INVAL_DATA: u32 = 1 << 12;
const DO_READDIRPLUS: u32 = 1 << 13;
const READDIRPLUS_AUTO: u32 = 1 << 14;
const WRITEBACK_CACHE: u32 = 1 << 16;
const PARALLEL_DIROPS: u32 = 1 << 18;
const HANDLE_KILLPRIV: u32 = 1 << 19;
const MAX_PAGES: u32 = 1 << 22;
const CACHE_SYMLINKS: u32 = 1 << 23;

#[test]
fn init_replies_with_the_negotiated_limits() {
    let fs = Fs::new();
    let reply = fs.init_with(7, 41, u32::MAX).expect("INIT");
    assert_eq!(reply.len(), 64);
    assert_eq!(u32_at(&reply, 0), 7);
    assert_eq!(u32_at(&reply, 4), 41);
    assert_eq!(
        u32_at(&reply, 8),
        1 << 20,
        "max_readahead is capped at 1 MiB"
    );
    assert_eq!(u32_at(&reply, 20), 1 << 20, "max_write");
    assert_eq!(u32_at(&reply, 24), 1, "time_gran");
    assert_eq!(u16::from_le_bytes([reply[28], reply[29]]), 256, "max_pages");
}

#[test]
fn init_turns_on_only_what_was_asked_for_and_is_wanted() {
    let fs = Fs::new();
    let wanted = ASYNC_READ
        | BIG_WRITES
        | AUTO_INVAL_DATA
        | DO_READDIRPLUS
        | READDIRPLUS_AUTO
        | PARALLEL_DIROPS
        | MAX_PAGES
        | CACHE_SYMLINKS;
    let flags = u32_at(&fs.init_with(7, 41, u32::MAX).expect("INIT"), 12);
    assert_eq!(flags, wanted);
    assert_eq!(flags & (POSIX_LOCKS | WRITEBACK_CACHE | HANDLE_KILLPRIV), 0);

    let flags = u32_at(
        &fs.init_with(7, 41, ASYNC_READ | POSIX_LOCKS).expect("INIT"),
        12,
    );
    assert_eq!(
        flags, ASYNC_READ,
        "a flag the guest did not declare stays off"
    );
    assert_eq!(u32_at(&fs.init_with(7, 41, 0).expect("INIT"), 12), 0);
}

#[test]
fn init_uses_the_smaller_minor_and_a_small_guest_readahead() {
    let fs = Fs::new();
    assert_eq!(u32_at(&fs.init_with(7, 31, 0).expect("INIT"), 4), 31);
    assert_eq!(u32_at(&fs.init_with(7, 99, 0).expect("INIT"), 4), 41);

    let mut args = Vec::new();
    for field in [7u32, 41, 4096, 0] {
        args.extend_from_slice(&field.to_le_bytes());
    }
    let reply = fs.call(op::INIT, 0, &args).expect("INIT");
    assert_eq!(u32_at(&reply, 8), 4096);
}

#[test]
fn init_accepts_the_short_body_firmware_sends() {
    let fs = Fs::new();
    let mut args = Vec::new();
    for field in [7u32, 31, 1 << 16, 0] {
        args.extend_from_slice(&field.to_le_bytes());
    }
    let reply = fs.call(op::INIT, 0, &args).expect("INIT");
    assert_eq!(reply.len(), 64);
    assert_eq!(u32_at(&reply, 4), 31);
}

#[test]
fn init_refuses_protocols_too_old() {
    let fs = Fs::new();
    assert_eq!(fs.init_with(7, 30, 0), Err(linux::EPROTO));
    assert_eq!(fs.init_with(6, 41, 0), Err(linux::EPROTO));
    assert_eq!(fs.call(op::INIT, 0, &[7, 0, 0, 0]), Err(linux::EINVAL));
}

#[test]
fn init_with_a_newer_major_asks_for_a_retry_without_starting_the_session() {
    let tree = cm_virtiofs::tree::SharedTree::new(cm_virtiofs::tree::Owner { uid: 1, gid: 1 });
    let server = cm_virtiofs::fuse::FuseServer::new(tree);
    let mut args = in_header(op::INIT, 1, 0, 40 + 16);
    for field in [8u32, 0, 0, 0] {
        args.extend_from_slice(&field.to_le_bytes());
    }
    let mut request = support::TestRequest::new(args);
    let mut reply = support::TestReply::new(4096);
    assert!(cm_virtiofs::Handler::handle(
        &server,
        &mut request,
        &mut reply
    ));
    assert_eq!(u32_at(reply.bytes(), 4), 0, "no error");
    assert_eq!(u32_at(reply.bytes(), 16), 7, "our major");

    let mut request = support::TestRequest::new(in_header(op::STATFS, 2, ROOT, 40));
    let mut reply = support::TestReply::new(4096);
    assert!(cm_virtiofs::Handler::handle(
        &server,
        &mut request,
        &mut reply
    ));
    assert_eq!(u32_at(reply.bytes(), 4) as i32, -linux::EIO);
}

#[test]
fn requests_before_init_and_after_destroy_fail() {
    let (fs, _folder, root) = one_share();
    fs.call(op::DESTROY, 0, &[]).expect("DESTROY");
    assert_eq!(fs.lookup(ROOT, "s").map(drop), Err(linux::EIO));
    assert_eq!(fs.get_attr(root).map(drop), Err(linux::EIO));
    fs.forget(root, 1);
    fs.init().expect("INIT");
    assert!(fs.lookup(ROOT, "s").is_ok());
}

#[test]
fn init_and_destroy_can_repeat() {
    let fs = Fs::new();
    for _ in 0..3 {
        fs.call(op::DESTROY, 0, &[]).expect("DESTROY");
        fs.init().expect("INIT");
    }
    assert!(fs.get_attr(ROOT).is_ok());
}

#[test]
fn a_new_init_forgets_nodes_and_handles_but_not_shares() {
    let (fs, folder, root) = one_share();
    let (file, fh) = fs.create(root, "file").expect("create");
    let dir_fh = fs.open_dir(root).expect("opendir");

    fs.init().expect("second INIT");

    assert_eq!(fs.get_attr(file.node).map(drop), Err(linux::ESTALE));
    assert_eq!(fs.get_attr(root).map(drop), Err(linux::ESTALE));
    assert_eq!(fs.read(file.node, fh, 0, 10).map(drop), Err(linux::ESTALE));
    assert_eq!(
        fs.read_dir(root, dir_fh, 0, 4096).map(drop),
        Err(linux::ESTALE)
    );

    let new_root = fs.lookup(ROOT, "s").expect("the share is still there").node;
    assert_ne!(new_root, root, "node ids are not reused");
    let new_file = fs.lookup(new_root, "file").expect("and its files");
    assert_ne!(new_file.node, file.node);
    assert!(folder.join("file").exists());
}

#[test]
fn unknown_opcodes_are_enosys() {
    let (fs, _folder, root) = one_share();
    for opcode in [
        7, 19, 31, 32, 33, 37, 39, 40, 41, 47, 48, 50, 51, 52, 4096, 999_999,
    ] {
        assert_eq!(
            fs.call(opcode, root, &[]),
            Err(linux::ENOSYS),
            "opcode {opcode}"
        );
    }
}

#[test]
fn forget_batch_forget_and_interrupt_get_no_reply() {
    let (fs, _folder, root) = one_share();
    let (file, fh) = fs.create(root, "file").expect("create");
    fs.release(file.node, fh).expect("release");
    let other = fs.mkdir(root, "dir", 0o755, 0).expect("mkdir");

    fs.send_no_reply(op::INTERRUPT, 0, &42u64.to_le_bytes());

    fs.forget(file.node, 1);
    assert_eq!(fs.get_attr(file.node).map(drop), Err(linux::ESTALE));

    let mut batch = 2u32.to_le_bytes().to_vec();
    batch.extend_from_slice(&[0; 4]);
    for (node, count) in [(other.node, 1u64), (999_999, 5)] {
        batch.extend_from_slice(&node.to_le_bytes());
        batch.extend_from_slice(&count.to_le_bytes());
    }
    fs.send_no_reply(op::BATCH_FORGET, 0, &batch);
    assert_eq!(fs.get_attr(other.node).map(drop), Err(linux::ESTALE));
}

#[test]
fn a_bad_batch_forget_changes_nothing() {
    let (fs, _folder, root) = one_share();
    let dir = fs.mkdir(root, "dir", 0o755, 0).expect("mkdir");
    let mut batch = 2u32.to_le_bytes().to_vec();
    batch.extend_from_slice(&[0; 4]);
    batch.extend_from_slice(&dir.node.to_le_bytes());
    batch.extend_from_slice(&1u64.to_le_bytes());
    fs.send_no_reply(op::BATCH_FORGET, 0, &batch);
    assert!(fs.get_attr(dir.node).is_ok());
}

#[test]
fn lookups_are_counted_until_forgotten() {
    let (fs, _folder, root) = one_share();
    let dir = fs.mkdir(root, "dir", 0o755, 0).expect("mkdir");
    assert_eq!(fs.lookup(root, "dir").expect("lookup").node, dir.node);
    fs.forget(dir.node, 1);
    assert!(fs.get_attr(dir.node).is_ok(), "one lookup is left");
    fs.forget(dir.node, 1);
    assert_eq!(fs.get_attr(dir.node).map(drop), Err(linux::ESTALE));
    assert_ne!(fs.lookup(root, "dir").expect("lookup").node, dir.node);
}

#[test]
fn a_parent_outlives_its_forgotten_children_order_of_forgets_does_not_matter() {
    let (fs, _folder, root) = one_share();
    let parent = fs.mkdir(root, "parent", 0o755, 0).expect("mkdir");
    let child = fs.mkdir(parent.node, "child", 0o755, 0).expect("mkdir");
    fs.forget(parent.node, 1);
    assert!(
        fs.get_attr(child.node).is_ok(),
        "the child still reaches the host through its parent"
    );
    fs.forget(child.node, 1);
    assert_eq!(fs.get_attr(parent.node).map(drop), Err(linux::ESTALE));
}

#[test]
fn the_virtual_root_lists_the_keys() {
    let one = TempFolder::new();
    let two = TempFolder::new();
    let fs = Fs::new();
    fs.share(&[("b-key", &one.path, false), ("a-key", &two.path, true)]);

    let attr = fs.get_attr(ROOT).expect("GETATTR");
    assert_eq!(attr.ino, 1);
    assert_eq!(attr.mode, 0o40555);
    assert_eq!((attr.uid, attr.gid), (support::UID, support::GID));

    let fh = fs.open_dir(ROOT).expect("OPENDIR");
    let listing = fs.read_dir(ROOT, fh, 0, 4096).expect("READDIR");
    assert_eq!(names(&listing), [".", "..", "a-key", "b-key"]);
    let plus = fs.read_dir_plus(ROOT, fh, 0, 4096).expect("READDIRPLUS");
    let a_key = plus[2].entry.expect("a-key has a node");
    assert!(plus[0].entry.is_none() && plus[1].entry.is_none());
    assert_eq!(fs.lookup(ROOT, "a-key").expect("lookup").node, a_key.node);
    fs.release_dir(ROOT, fh).expect("RELEASEDIR");

    assert_eq!(fs.lookup(ROOT, "missing").map(drop), Err(linux::ENOENT));
    let stats = fs.call(op::STATFS, ROOT, &[]).expect("STATFS");
    assert_eq!(stats.len(), 80);
}

#[test]
fn a_reply_that_cannot_fit_is_an_error_not_a_panic() {
    let (fs, folder, root) = one_share();
    fs::write(folder.join("file"), b"data").expect("write");
    assert_eq!(
        fs.call_with_capacity(op::LOOKUP, root, b"file\0", 64)
            .map(drop),
        Err(linux::EIO),
        "an entry does not fit in 48 bytes"
    );
    let (replied, reply) = fs.raw(in_header(op::STATFS, 9, ROOT, 40), 8);
    assert!(replied);
    assert!(reply.bytes().is_empty(), "not even the header fits");
}
