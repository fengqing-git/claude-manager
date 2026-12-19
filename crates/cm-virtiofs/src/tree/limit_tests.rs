//! The caps on what a guest can make the server hold, with limits small enough to reach.

use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use nix::errno::Errno;
use nix::fcntl::OFlag;

use super::{DirItem, DirSink, Limits, Name, NodeId, Owner, ROOT_NODE, Share, SharedTree};

const OWNER: Owner = Owner { uid: 1, gid: 2 };
const SMALL: Limits = Limits {
    nodes: 1 << 20,
    fd_cache: 4,
    handles: 1 << 10,
    handle_fds: 1 << 10,
    snapshot_bytes: 1 << 20,
    total_snapshot_bytes: 1 << 24,
};

struct Fixture {
    tree: Arc<SharedTree>,
    path: PathBuf,
    root: NodeId,
    _guard: tempfile::TempDir,
}

fn fixture(limits: Limits) -> Fixture {
    let guard = tempfile::tempdir().expect("temporary folder");
    let path = fs::canonicalize(guard.path()).expect("canonical path");
    let tree = SharedTree::with_limits(OWNER, limits);
    tree.replace(vec![Share {
        key: "s".to_owned(),
        path: path.clone(),
        read_only: false,
        conversations: None,
    }])
    .expect("replace");
    let root = tree.lookup(ROOT_NODE, name("s")).expect("lookup").node;
    Fixture {
        tree,
        path,
        root,
        _guard: guard,
    }
}

fn name(text: &str) -> Name<'_> {
    Name::new(text.as_bytes()).expect("valid name")
}

/// Forces the node's own directory fd to be opened.
fn touch_directory(tree: &SharedTree, node: NodeId) {
    assert_eq!(
        tree.lookup(node, name("nothing")).err(),
        Some(Errno::ENOENT)
    );
}

#[derive(Default)]
struct CountingSink(usize);

impl DirSink for CountingSink {
    fn fits(&self, _name_len: usize) -> bool {
        true
    }

    fn push(&mut self, _item: DirItem<'_>) {
        self.0 += 1;
    }
}

#[test]
fn the_cache_never_holds_more_than_its_limit() {
    let fixture = fixture(SMALL);
    for index in 0..32 {
        let directory = fixture
            .tree
            .make_directory(fixture.root, name(&format!("d{index}")), 0o755, 0)
            .expect("mkdir")
            .node;
        touch_directory(&fixture.tree, directory);
        fixture.tree.with_state(|state| {
            assert!(state.cache.len() <= SMALL.fd_cache);
        });
    }
}

#[test]
fn evicted_nodes_reopen_through_their_ancestors() {
    let fixture = fixture(SMALL);
    let tree = &fixture.tree;
    let mut parent = fixture.root;
    let mut chain = Vec::new();
    for depth in 0..16 {
        let name_text = format!("level{depth}");
        parent = tree
            .make_directory(parent, name(&name_text), 0o755, 0)
            .expect("mkdir")
            .node;
        touch_directory(tree, parent);
        chain.push(parent);
    }
    // The cache holds 4, so the top of the chain is gone; a reopen walks the whole way down.
    tree.with_state(|state| assert!(state.cache.get(chain[0]).is_none()));
    let (entry, fh) = tree
        .create(parent, name("file"), OFlag::O_RDWR, 0o644, 0)
        .expect("create at the bottom");
    tree.release(fh).expect("release");
    assert!(tree.get_attr(entry.node, None).is_ok());
    assert!(tree.get_attr(chain[0], None).is_ok());

    let deep = (0..16).fold(fixture.path.clone(), |path, depth| {
        path.join(format!("level{depth}"))
    });
    assert!(deep.join("file").exists());
}

#[test]
fn a_replaced_ancestor_makes_its_descendants_stale() {
    let fixture = fixture(SMALL);
    let tree = &fixture.tree;
    let parent = tree
        .make_directory(fixture.root, name("a"), 0o755, 0)
        .expect("mkdir")
        .node;
    let child = tree
        .make_directory(parent, name("b"), 0o755, 0)
        .expect("mkdir")
        .node;
    touch_directory(tree, child);

    // Same names, different inodes, after the old fds have gone from the cache.
    fs::rename(fixture.path.join("a"), fixture.path.join("old")).expect("rename");
    fs::create_dir_all(fixture.path.join("a/b")).expect("mkdir");
    for index in 0..8 {
        let filler = tree
            .make_directory(fixture.root, name(&format!("f{index}")), 0o755, 0)
            .expect("mkdir")
            .node;
        touch_directory(tree, filler);
    }

    assert_eq!(tree.lookup(child, name("x")).err(), Some(Errno::ESTALE));
    assert_eq!(tree.lookup(parent, name("b")).err(), Some(Errno::ESTALE));
}

#[test]
fn too_many_nodes_is_enfile() {
    let limits = Limits { nodes: 2, ..SMALL };
    let fixture = fixture(limits);
    let tree = &fixture.tree;
    let first = tree
        .make_directory(fixture.root, name("first"), 0o755, 0)
        .expect("mkdir")
        .node;
    assert_eq!(
        tree.make_directory(fixture.root, name("second"), 0o755, 0)
            .err(),
        Some(Errno::ENFILE)
    );
    assert!(
        !fixture.path.join("second").exists(),
        "the guest is told it failed, so it must not be left behind"
    );
    tree.forget(first, 1);
    assert!(
        tree.make_directory(fixture.root, name("third"), 0o755, 0)
            .is_ok()
    );
}

#[test]
fn a_failed_create_does_not_remove_a_file_that_was_there() {
    let limits = Limits { nodes: 1, ..SMALL };
    let fixture = fixture(limits);
    fs::write(fixture.path.join("existing"), b"keep").expect("write");
    assert_eq!(
        fixture
            .tree
            .create(fixture.root, name("existing"), OFlag::O_RDWR, 0o644, 0)
            .err(),
        Some(Errno::ENFILE)
    );
    assert_eq!(
        fs::read(fixture.path.join("existing")).expect("host"),
        b"keep"
    );
}

#[test]
fn too_many_handles_is_emfile() {
    let limits = Limits {
        handles: 2,
        ..SMALL
    };
    let fixture = fixture(limits);
    let tree = &fixture.tree;
    let (entry, first) = tree
        .create(fixture.root, name("file"), OFlag::O_RDWR, 0o644, 0)
        .expect("create");
    let second = tree.open(entry.node, OFlag::O_RDONLY).expect("open");
    assert_eq!(
        tree.open(entry.node, OFlag::O_RDONLY).err(),
        Some(Errno::EMFILE)
    );
    assert_eq!(tree.open_directory(fixture.root).err(), Some(Errno::EMFILE));
    assert_eq!(
        tree.create(fixture.root, name("other"), OFlag::O_RDWR, 0o644, 0)
            .err(),
        Some(Errno::EMFILE)
    );
    tree.release(first).expect("release");
    tree.release(second).expect("release");
    assert!(tree.open(entry.node, OFlag::O_RDONLY).is_ok());
}

#[test]
fn a_huge_directory_listing_is_refused_rather_than_held() {
    let limits = Limits {
        snapshot_bytes: 512,
        ..SMALL
    };
    let fixture = fixture(limits);
    for index in 0..64 {
        fs::write(fixture.path.join(format!("entry-{index}")), b"").expect("write");
    }
    let fh = fixture.tree.open_directory(fixture.root).expect("opendir");
    let mut sink = CountingSink::default();
    assert_eq!(
        fixture
            .tree
            .read_directory(fixture.root, fh, 0, false, &mut sink)
            .err(),
        Some(Errno::ENOMEM)
    );
}

#[test]
fn snapshots_share_one_budget_that_release_gives_back() {
    let limits = Limits {
        total_snapshot_bytes: 4096,
        ..SMALL
    };
    let fixture = fixture(limits);
    for index in 0..32 {
        fs::write(fixture.path.join(format!("entry-{index}")), b"").expect("write");
    }
    let tree = &fixture.tree;
    let first = tree.open_directory(fixture.root).expect("opendir");
    let mut sink = CountingSink::default();
    tree.read_directory(fixture.root, first, 0, false, &mut sink)
        .expect("readdir");
    assert_eq!(sink.0, 34);

    let mut held = Vec::new();
    let mut refused = false;
    for _ in 0..64 {
        let fh = tree.open_directory(fixture.root).expect("opendir");
        held.push(fh);
        let mut sink = CountingSink::default();
        match tree.read_directory(fixture.root, fh, 0, false, &mut sink) {
            Ok(()) => {}
            Err(error) => {
                assert_eq!(error, Errno::ENOMEM);
                refused = true;
                break;
            }
        }
    }
    assert!(refused, "the budget should have run out");

    for fh in held {
        tree.release_directory(fh).expect("releasedir");
    }
    tree.release_directory(first).expect("releasedir");
    let fh = tree.open_directory(fixture.root).expect("opendir");
    let mut sink = CountingSink::default();
    tree.read_directory(fixture.root, fh, 0, false, &mut sink)
        .expect("the budget came back");
}

#[test]
fn a_share_fd_budget_is_derived_from_the_process_limit() {
    let budget = Limits::for_fd_limit(15_360);
    assert_eq!(budget.fd_cache, 3840);
    assert_eq!(budget.handle_fds, 15_360 - 3840 - 256);
    let plenty = Limits::for_fd_limit(1 << 20);
    assert_eq!(plenty.fd_cache, 8192);
    let tight = Limits::for_fd_limit(256);
    assert_eq!(tight.fd_cache, 64);
    assert!(tight.handle_fds >= 64);
}

/// Every descriptor a handle holds counts once: a file its own fd (which also pins the node), a
/// directory the node fd it pins, plus its listing fd until it is first listed.
#[test]
fn handles_are_counted_by_the_descriptors_they_hold() {
    let fixture = fixture(SMALL);
    let tree = &fixture.tree;
    let used = || tree.with_state(|state| state.handle_fds());
    assert_eq!(used(), 0);

    let (file, first) = tree
        .create(fixture.root, name("file"), OFlag::O_RDWR, 0o644, 0)
        .expect("create");
    assert_eq!(used(), 1);
    let second = tree.open(file.node, OFlag::O_RDONLY).expect("open");
    assert_eq!(used(), 2);
    // The first fd still pins the node, so it stays open and counted.
    tree.release(first).expect("release");
    assert_eq!(used(), 2);
    tree.release(second).expect("release");
    assert_eq!(used(), 0);

    let directory = tree
        .make_directory(fixture.root, name("directory"), 0o755, 0)
        .expect("mkdir")
        .node;
    let first = tree.open_directory(directory).expect("opendir");
    assert_eq!(used(), 2);
    let second = tree.open_directory(directory).expect("opendir");
    assert_eq!(used(), 3, "one more listing fd, the same pin");
    let mut sink = CountingSink::default();
    tree.read_directory(directory, first, 0, false, &mut sink)
        .expect("readdir");
    assert_eq!(used(), 2, "a listed directory closed its listing fd");
    let mut sink = CountingSink::default();
    tree.read_directory(directory, first, 0, false, &mut sink)
        .expect("rewind");
    assert_eq!(used(), 2, "a rewind's listing fd is closed when it is done");
    tree.release_directory(first).expect("releasedir");
    tree.release_directory(second).expect("releasedir");
    assert_eq!(used(), 0);

    let share_root = tree.open_directory(fixture.root).expect("opendir");
    assert_eq!(used(), 1, "a share's root is pinned with its own fd");
    let mut sink = CountingSink::default();
    tree.read_directory(fixture.root, share_root, 0, false, &mut sink)
        .expect("readdir");
    assert_eq!(used(), 0);
    let virtual_root = tree.open_directory(ROOT_NODE).expect("opendir");
    assert_eq!(used(), 0);
    tree.release_directory(share_root).expect("releasedir");
    tree.release_directory(virtual_root).expect("releasedir");
    assert_eq!(used(), 0);
}

/// A tree walk holds each directory open while it lists what is below: once listed, a directory
/// costs only the pin on its node, so twice as many fit the same budget.
#[test]
fn listed_directories_hold_only_their_pins() {
    let limits = Limits {
        handle_fds: 8,
        ..SMALL
    };
    let fixture = fixture(limits);
    let tree = &fixture.tree;
    for index in 0..16 {
        fs::create_dir(fixture.path.join(format!("d{index}"))).expect("mkdir");
    }
    let mut held = Vec::new();
    for index in 0..16 {
        let node = tree
            .lookup(fixture.root, name(&format!("d{index}")))
            .expect("lookup")
            .node;
        let fh = match tree.open_directory(node) {
            Ok(fh) => fh,
            Err(error) => {
                assert_eq!(error, Errno::EMFILE);
                break;
            }
        };
        let mut sink = CountingSink::default();
        tree.read_directory(node, fh, 0, false, &mut sink)
            .expect("readdir");
        assert_eq!(sink.0, 2);
        held.push((node, fh));
    }
    // Room for two is needed to open one; listed, each holds one.
    assert_eq!(held.len(), 7, "four when a listing fd stayed open");
    tree.with_state(|state| {
        assert_eq!(state.handle_fds(), 7);
        assert_eq!(state.handles.fds(), 0, "no listing fd is left open");
    });

    let (node, fh) = held[0];
    fs::write(fixture.path.join("d0").join("late"), b"").expect("write");
    let mut sink = CountingSink::default();
    tree.read_directory(node, fh, 0, false, &mut sink)
        .expect("rewind at the cap");
    assert_eq!(sink.0, 3, "a rewind lists the directory again");
    let mut sink = CountingSink::default();
    tree.read_directory(node, fh, 0, true, &mut sink)
        .expect("readdirplus after the listing fd closed");
    assert_eq!(sink.0, 3);
    tree.sync_directory(node, fh).expect("fsyncdir");
    tree.with_state(|state| assert_eq!(state.handle_fds(), 7));

    for (_, fh) in held {
        tree.release_directory(fh).expect("releasedir");
    }
    tree.with_state(|state| assert_eq!(state.handle_fds(), 0));
}

/// A directory removed while it is open lists as empty on a rewind, as it would through an fd
/// held all along.
#[test]
fn a_removed_directory_rewinds_to_nothing() {
    let fixture = fixture(SMALL);
    let tree = &fixture.tree;
    let gone = fixture.path.join("gone");
    fs::create_dir(&gone).expect("mkdir");
    fs::write(gone.join("file"), b"").expect("write");
    let node = tree
        .lookup(fixture.root, name("gone"))
        .expect("lookup")
        .node;
    let fh = tree.open_directory(node).expect("opendir");
    let mut sink = CountingSink::default();
    tree.read_directory(node, fh, 0, false, &mut sink)
        .expect("readdir");
    assert_eq!(sink.0, 3);
    fs::remove_dir_all(&gone).expect("remove");
    let mut sink = CountingSink::default();
    tree.read_directory(node, fh, 0, false, &mut sink)
        .expect("rewind");
    assert_eq!(sink.0, 2, "only `.` and `..`");
    tree.release_directory(fh).expect("releasedir");
}

#[test]
fn a_full_descriptor_budget_refuses_opens_but_not_lookups() {
    let limits = Limits {
        handle_fds: 8,
        ..SMALL
    };
    let fixture = fixture(limits);
    let tree = &fixture.tree;
    for index in 0..16 {
        fs::create_dir(fixture.path.join(format!("d{index}"))).expect("mkdir");
        fs::write(fixture.path.join(format!("f{index}")), b"x").expect("write");
    }
    let mut held = Vec::new();
    for index in 0..16 {
        let node = tree
            .lookup(fixture.root, name(&format!("d{index}")))
            .expect("lookup")
            .node;
        match tree.open_directory(node) {
            Ok(fh) => held.push(fh),
            Err(error) => {
                assert_eq!(error, Errno::EMFILE);
                break;
            }
        }
    }
    assert_eq!(held.len(), 4, "two descriptors each");
    tree.with_state(|state| assert!(state.handle_fds() <= 8));
    let file = tree.lookup(fixture.root, name("f0")).expect("lookup").node;
    assert_eq!(tree.open(file, OFlag::O_RDONLY).err(), Some(Errno::EMFILE));
    assert_eq!(
        tree.create(fixture.root, name("new"), OFlag::O_RDWR, 0o644, 0)
            .err(),
        Some(Errno::EMFILE)
    );

    // What needs no handle still works: the guest can go on looking around.
    for index in 0..16 {
        let node = tree
            .lookup(fixture.root, name(&format!("f{index}")))
            .expect("lookup at the cap")
            .node;
        assert!(tree.get_attr(node, None).is_ok());
    }

    for fh in held {
        tree.release_directory(fh).expect("releasedir");
    }
    tree.with_state(|state| assert_eq!(state.handle_fds(), 0));
    let fh = tree
        .open(file, OFlag::O_RDONLY)
        .expect("open after the release");
    tree.release(fh).expect("release");
}

#[test]
fn revoking_a_share_gives_its_handles_descriptors_back() {
    let fixture = fixture(SMALL);
    let tree = &fixture.tree;
    let directory = tree
        .make_directory(fixture.root, name("directory"), 0o755, 0)
        .expect("mkdir")
        .node;
    let (_, file) = tree
        .create(fixture.root, name("file"), OFlag::O_RDWR, 0o644, 0)
        .expect("create");
    let listing = tree.open_directory(directory).expect("opendir");
    assert_eq!(tree.with_state(|state| state.handle_fds()), 3);
    tree.replace(Vec::new()).expect("replace");
    tree.with_state(|state| assert_eq!(state.handle_fds(), 0));
    assert_eq!(tree.release(file).err(), Some(Errno::ESTALE));
    assert_eq!(tree.release_directory(listing).err(), Some(Errno::ESTALE));
}

#[test]
fn the_reference_counts_let_nothing_leak() {
    let fixture = fixture(SMALL);
    let tree = &fixture.tree;
    let baseline = tree.with_state(|state| state.nodes.len());
    let parent = tree
        .make_directory(fixture.root, name("parent"), 0o755, 0)
        .expect("mkdir");
    let child = tree
        .make_directory(parent.node, name("child"), 0o755, 0)
        .expect("mkdir");
    let (file, fh) = tree
        .create(child.node, name("file"), OFlag::O_RDWR, 0o644, 0)
        .expect("create");
    assert_eq!(tree.with_state(|state| state.nodes.len()), baseline + 3);

    // Forgotten from the top down: everything stays until the open file is released.
    tree.forget(parent.node, 1);
    tree.forget(child.node, 1);
    tree.forget(file.node, 1);
    assert_eq!(tree.with_state(|state| state.nodes.len()), baseline + 3);
    assert!(tree.get_attr(file.node, None).is_ok());

    tree.release(fh).expect("release");
    assert_eq!(tree.with_state(|state| state.nodes.len()), baseline);
    tree.with_state(|state| assert!(state.cache.get(parent.node).is_none()));
}

#[test]
fn renaming_a_node_moves_its_reference_to_the_new_parent() {
    let fixture = fixture(SMALL);
    let tree = &fixture.tree;
    let baseline = tree.with_state(|state| state.nodes.len());
    let old_parent = tree
        .make_directory(fixture.root, name("old"), 0o755, 0)
        .expect("mkdir");
    let new_parent = tree
        .make_directory(fixture.root, name("new"), 0o755, 0)
        .expect("mkdir");
    let child = tree
        .make_directory(old_parent.node, name("child"), 0o755, 0)
        .expect("mkdir");
    tree.rename(
        old_parent.node,
        name("child"),
        new_parent.node,
        name("child"),
        super::RenameMode::Replace,
    )
    .expect("rename");

    tree.forget(old_parent.node, 1);
    assert!(
        tree.get_attr(old_parent.node, None).is_err(),
        "no child holds the old parent"
    );
    tree.forget(new_parent.node, 1);
    assert!(
        tree.get_attr(new_parent.node, None).is_ok(),
        "the child holds the new one"
    );
    tree.forget(child.node, 1);
    assert_eq!(tree.with_state(|state| state.nodes.len()), baseline);
}

#[test]
fn a_directory_that_can_only_be_passed_through_still_works() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = fixture(SMALL);
    let tree = &fixture.tree;
    let dir = fixture.path.join("gate");
    fs::create_dir(&dir).expect("mkdir");
    fs::write(dir.join("inner"), b"inside").expect("write");
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o100)).expect("chmod");
    let restore = || fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).expect("chmod");

    let gate = tree
        .lookup(fixture.root, name("gate"))
        .expect("lookup")
        .node;
    let inner = tree.lookup(gate, name("inner")).expect("through --x");
    let fh = tree
        .open(inner.node, OFlag::O_RDONLY)
        .expect("open through --x");
    tree.release(fh).expect("release");
    assert_eq!(
        tree.open_directory(gate).err(),
        Some(Errno::EACCES),
        "not listable"
    );
    restore();
}
