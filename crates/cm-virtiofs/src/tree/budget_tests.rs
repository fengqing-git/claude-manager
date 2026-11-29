//! What a busy guest may hold open on a Mac with the usual file table (122,880), and that every
//! descriptor comes back once Linux closes its files.

use std::fs;

use nix::fcntl::OFlag;
use nix::sys::resource::{Resource, getrlimit, setrlimit};

use super::{Limits, Name, Owner, ROOT_NODE, Share, SharedTree, fd_budget};

const OWNER: Owner = Owner { uid: 1, gid: 2 };
/// Temporary files made and kept open, as a long-running program in Linux does with `mkstemp`.
const CREATED: usize = 2_500;
/// Small files read and kept open alongside them.
const READ: usize = 1_500;

fn name(text: &str) -> Name<'_> {
    Name::new(text.as_bytes()).expect("valid name")
}

/// Descriptors this process has open, as `/dev/fd` lists them (less the one reading it).
fn open_fds() -> usize {
    fs::read_dir("/dev/fd").expect("list /dev/fd").count() - 1
}

/// Raises only the soft limit, so that this process itself can hold what the tree allows.
fn make_room(fds: u64) {
    let (soft, hard) = getrlimit(Resource::RLIMIT_NOFILE).expect("getrlimit");
    if soft < fds {
        setrlimit(Resource::RLIMIT_NOFILE, fds.min(hard), hard).expect("setrlimit");
    }
}

#[test]
fn a_busy_guest_holds_thousands_of_files_open_and_gives_every_descriptor_back() {
    make_room(16_384);
    let limits = Limits::for_fd_limit(fd_budget::budget(122_880, 61_440));
    let guard = tempfile::tempdir().expect("temporary folder");
    let path = fs::canonicalize(guard.path()).expect("canonical path");
    for index in 0..READ {
        fs::write(path.join(format!("small{index}")), b"x").expect("write");
    }
    let tree = SharedTree::with_limits(OWNER, limits);
    tree.replace(vec![Share {
        key: "s".to_owned(),
        path,
        read_only: false,
        conversations: None,
    }])
    .expect("replace");
    let root = tree.lookup(ROOT_NODE, name("s")).expect("lookup").node;
    let baseline = open_fds();

    let mut held = Vec::new();
    for index in 0..CREATED {
        let flags = OFlag::O_RDWR | OFlag::O_EXCL;
        match tree.create(root, name(&format!("tmp{index}")), flags, 0o600, 0o022) {
            Ok((_, fh)) => held.push(fh),
            Err(error) => panic!("temporary file {} of {CREATED}: {error}", index + 1),
        }
    }
    for index in 0..READ {
        let node = tree
            .lookup(root, name(&format!("small{index}")))
            .expect("lookup")
            .node;
        match tree.open(node, OFlag::O_RDONLY) {
            Ok(fh) => held.push(fh),
            Err(error) => panic!("small file {} of {READ}: {error}", index + 1),
        }
    }
    let total = CREATED + READ;
    tree.with_state(|state| assert_eq!(state.handle_fds(), total));
    // Other tests in this process open and close files meanwhile: a tenth either way is noise.
    let opened = open_fds().saturating_sub(baseline);
    assert!(
        opened >= total - total / 10,
        "{opened} descriptors for {total} files"
    );

    for fh in held {
        tree.release(fh).expect("release");
    }
    tree.with_state(|state| assert_eq!(state.handle_fds(), 0));
    let left = open_fds().saturating_sub(baseline);
    assert!(
        left < total / 10,
        "{left} descriptors still open after Linux closed all {total} files"
    );
}
