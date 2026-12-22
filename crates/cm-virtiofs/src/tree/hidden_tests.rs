//! Disk locations, on a disk that answers and on one that does not.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nix::errno::Errno;
use nix::sys::stat::stat;

use super::entry_ops::RenameMode;
use super::hidden::HiddenFolders;
use super::{
    DirItem, DirSink, FsResult, Limits, Name, NodeId, Owner, ROOT_NODE, Share, SharedTree, attr,
};

const LIMITS: Limits = Limits {
    nodes: 1 << 10,
    fd_cache: 16,
    handles: 1 << 8,
    handle_fds: 1 << 8,
    snapshot_bytes: 1 << 20,
    total_snapshot_bytes: 1 << 24,
};
/// Longer than a change of the shared folders waits, and shorter than the helper is given.
const SOON: Duration = Duration::from_secs(5);
/// Shorter than a change of the shared folders waits for a disk location.
const AT_ONCE: Duration = Duration::from_millis(900);
const LOCATION: &str = "Claude Manager Linux";

/// `<disk>/Claude Manager Linux` with an account's disk in it, next to a project.
struct Computer {
    disk: PathBuf,
    location: PathBuf,
    _guard: tempfile::TempDir,
}

impl Computer {
    fn new() -> Self {
        let guard = tempfile::tempdir().expect("temporary folder");
        let root = fs::canonicalize(guard.path()).expect("canonical path");
        let disk = root.join("disk");
        let location = disk.join(LOCATION);
        fs::create_dir_all(location.join("account")).expect("mkdir");
        fs::write(location.join("account/disk.img"), b"private").expect("write");
        fs::create_dir(disk.join("project")).expect("mkdir");
        Self {
            disk,
            location,
            _guard: guard,
        }
    }

    fn share(&self, key: &str, path: &Path) -> Share {
        Share {
            key: key.to_owned(),
            path: path.to_owned(),
            read_only: false,
            conversations: None,
        }
    }
}

/// A disk whose looks wait until it is woken, and that says what was looked at.
struct Asleep {
    tree: Arc<SharedTree>,
    looked: Arc<Mutex<Vec<PathBuf>>>,
    wake: Option<Sender<()>>,
}

impl Asleep {
    fn new(hidden: &[&Path], asleep: &Path) -> Self {
        let looked = Arc::new(Mutex::new(Vec::new()));
        let (wake, sleeping) = channel();
        let (seen, sleeping) = (Arc::clone(&looked), Mutex::new(sleeping));
        let asleep = asleep.to_owned();
        let look = move |path: &Path| {
            seen.lock().expect("looked").push(path.to_owned());
            if path.starts_with(&asleep) {
                wait_for_wake(&sleeping);
            }
            let found = stat(path).ok()?;
            Some((attr::device(&found), found.st_ino))
        };
        let hidden = hidden.iter().map(|path| path.to_path_buf()).collect();
        let hidden = HiddenFolders::with_look(hidden, look);
        Self {
            tree: SharedTree::build(Owner { uid: 1, gid: 2 }, LIMITS, hidden),
            looked,
            wake: Some(wake),
        }
    }

    fn has_looked_at(&self, path: &Path) -> bool {
        self.looks_at(path) > 0
    }

    fn looks_at(&self, path: &Path) -> usize {
        let looked = self.looked.lock().expect("looked");
        looked.iter().filter(|looked| *looked == path).count()
    }

    fn wake(&mut self) {
        drop(self.wake.take());
    }
}

fn wait_for_wake(sleeping: &Mutex<Receiver<()>>) {
    // Nothing is sent: it ends when the test drops the other half.
    let _ = sleeping.lock().expect("sleeping").recv();
}

/// Changes the shared folders on another thread, as the helper does, and says how long it took.
fn replace(tree: &Arc<SharedTree>, shares: Vec<Share>) -> Duration {
    let (done, waiting) = channel();
    let tree = Arc::clone(tree);
    let started = Instant::now();
    std::thread::spawn(move || {
        let _ = done.send(tree.replace(shares));
    });
    waiting
        .recv_timeout(SOON)
        .expect("the change still waits for a disk that does not answer")
        .expect("replace");
    started.elapsed()
}

fn name(text: &str) -> Name<'_> {
    Name::new(text.as_bytes()).expect("valid name")
}

fn root(tree: &SharedTree, key: &str) -> NodeId {
    tree.lookup(ROOT_NODE, name(key)).expect("share root").node
}

fn looks_up(tree: &SharedTree, parent: NodeId, text: &str) -> FsResult<NodeId> {
    tree.lookup(parent, name(text)).map(|entry| entry.node)
}

#[derive(Default)]
struct Names(HashSet<String>);

impl DirSink for Names {
    fn fits(&self, _name_len: usize) -> bool {
        true
    }

    fn push(&mut self, item: DirItem<'_>) {
        self.0
            .insert(String::from_utf8(item.name.to_vec()).expect("UTF-8"));
    }
}

fn listing(tree: &SharedTree, node: NodeId) -> HashSet<String> {
    let fh = tree.open_directory(node).expect("OPENDIR");
    let mut names = Names::default();
    tree.read_directory(node, fh, 0, false, &mut names)
        .expect("READDIR");
    tree.release_directory(fh).expect("RELEASEDIR");
    names.0
}

fn assert_hidden(tree: &SharedTree, parent: NodeId) {
    for spelled in [LOCATION, "claude manager linux", "CLAUDE MANAGER LINUX"] {
        let found = looks_up(tree, parent, spelled);
        assert_eq!(found, Err(Errno::ENOENT), "{spelled}");
        let made = tree.make_directory(parent, name(spelled), 0o755, 0);
        assert_eq!(made.err(), Some(Errno::EACCES), "{spelled}");
    }
    let removed = tree.remove_directory(parent, name(LOCATION));
    assert_eq!(removed, Err(Errno::EACCES));
    let to = name("taken");
    let renamed = tree.rename(parent, name(LOCATION), parent, to, RenameMode::Replace);
    assert_eq!(renamed, Err(Errno::EACCES));
    assert!(!listing(tree, parent).contains(LOCATION));
}

#[test]
fn a_location_that_does_not_answer_holds_up_no_change_and_stays_hidden() {
    let computer = Computer::new();
    let asleep = Asleep::new(&[&computer.location], &computer.location);
    let tree = &asleep.tree;

    replace(tree, vec![computer.share("disk", &computer.disk)]);
    assert!(asleep.has_looked_at(&computer.location));
    let disk = root(tree, "disk");
    assert_hidden(tree, disk);
    assert_eq!(listing(tree, disk).len(), 3, "the project is still there");

    // One thread waits there, however often the shared folders change.
    let mut fastest = SOON;
    for _ in 0..3 {
        let shares = vec![
            computer.share("disk", &computer.disk),
            computer.share("project", &computer.disk.join("project")),
        ];
        fastest = fastest.min(replace(tree, shares));
        replace(tree, vec![computer.share("disk", &computer.disk)]);
    }
    assert!(fastest < AT_ONCE, "waited again: {fastest:?}");
    assert_eq!(asleep.looks_at(&computer.location), 1);
    assert_hidden(tree, disk);
    assert!(computer.location.join("account/disk.img").exists());
}

#[test]
fn an_answer_that_comes_late_still_counts() {
    let computer = Computer::new();
    let mut asleep = Asleep::new(&[&computer.location], &computer.location);
    replace(&asleep.tree, vec![computer.share("disk", &computer.disk)]);
    asleep.wake();
    let known = || {
        let hidden = |state: &mut super::State| state.known.hidden().next().is_some();
        asleep.tree.with_state(hidden)
    };
    let started = Instant::now();
    while !known() {
        assert!(started.elapsed() < SOON, "the answer was dropped");
        std::thread::sleep(Duration::from_millis(5));
    }

    // Renamed on the Mac: nothing but its identity tells what it is.
    fs::rename(&computer.location, computer.disk.join("renamed")).expect("rename");
    let disk = root(&asleep.tree, "disk");
    let found = looks_up(&asleep.tree, disk, "renamed");
    assert_eq!(found, Err(Errno::ENOENT));
    assert!(!listing(&asleep.tree, disk).contains("renamed"));
}

#[test]
fn a_location_that_answers_is_known_before_the_guest_sees_a_folder() {
    let computer = Computer::new();
    let awake = Path::new("/nothing/sleeps");
    let tree = Asleep::new(&[&computer.location], awake).tree;
    replace(&tree, vec![computer.share("disk", &computer.disk)]);
    fs::rename(&computer.location, computer.disk.join("renamed")).expect("rename");
    let disk = root(&tree, "disk");
    assert_eq!(looks_up(&tree, disk, "renamed"), Err(Errno::ENOENT));
}

#[test]
fn a_location_on_a_disk_no_share_reaches_is_not_read() {
    let computer = Computer::new();
    let away = Path::new("/Volumes/Away/Claude Manager Linux");
    let asleep = Asleep::new(&[&computer.location, away], Path::new("/Volumes"));
    let took = replace(
        &asleep.tree,
        vec![computer.share("disk", &computer.disk.join("project"))],
    );
    assert!(took < AT_ONCE, "waited: {took:?}");
    assert!(asleep.has_looked_at(&computer.location));
    assert!(!asleep.has_looked_at(away));
}

#[test]
fn a_location_nobody_registered_is_hidden_by_its_name() {
    let computer = Computer::new();
    // The same disk under the path it had before.
    let before = Path::new("/Volumes/Before/Claude Manager Linux");
    let tree = Asleep::new(&[before], Path::new("/Volumes")).tree;
    let development = computer.disk.join("project/Claude Manager Linux (dev)");
    fs::create_dir(&development).expect("mkdir");
    replace(&tree, vec![computer.share("disk", &computer.disk)]);
    let disk = root(&tree, "disk");
    assert_hidden(&tree, disk);
    let project = looks_up(&tree, disk, "project").expect("the project");
    let found = looks_up(&tree, project, "Claude Manager Linux (dev)");
    assert_eq!(found, Err(Errno::ENOENT));
    assert!(looks_up(&tree, project, "Claude Manager").is_err());
    let made = tree.make_directory(project, name("Claude Manager"), 0o755, 0);
    assert!(made.is_ok(), "only the whole name is taken");
}

#[test]
fn a_share_of_a_location_is_empty() {
    let computer = Computer::new();
    // Not known by this path, as when the disk is mounted elsewhere than before.
    let tree = Asleep::new(&[], Path::new("/Volumes")).tree;
    let account = computer.location.join("account");
    replace(
        &tree,
        vec![
            computer.share("location", &computer.location),
            computer.share("account", &account),
        ],
    );
    for (key, inside) in [("location", "account"), ("account", "disk.img")] {
        let share = root(&tree, key);
        assert_eq!(looks_up(&tree, share, inside), Err(Errno::ENOENT));
        assert_eq!(listing(&tree, share), [".", ".."].map(String::from).into());
        let made = tree.make_directory(share, name("new"), 0o755, 0);
        assert_eq!(made.err(), Some(Errno::EACCES));
    }
}
