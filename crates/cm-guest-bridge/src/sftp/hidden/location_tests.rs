//! Disk locations, on a disk that answers and on one that does not.
use super::survey::{Folder, Hidden};
use crate::sftp::operations::entries;
use crate::sftp::roots::{SharedDirectory, SharedRoots};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Longer than a change of the shared folders waits for a disk location.
const SOON: Duration = Duration::from_secs(5);
/// Shorter than that wait.
const AT_ONCE: Duration = Duration::from_millis(900);

/// A disk with an account's Linux on it, next to a project.
struct Disk {
    path: PathBuf,
    location: PathBuf,
    _temp: tempfile::TempDir,
}

impl Disk {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().canonicalize().unwrap();
        let location = path.join("Claude Manager Linux");
        fs::create_dir_all(location.join("account")).unwrap();
        fs::write(location.join("account/disk.img"), b"private").unwrap();
        fs::create_dir(path.join("project")).unwrap();
        Self {
            path,
            location,
            _temp: temp,
        }
    }

    /// Renamed on the computer: nothing but its identity tells what it is.
    fn rename_location(&self) {
        fs::rename(&self.location, self.path.join("renamed")).unwrap();
    }
}

/// Shared folders whose looks at a disk location wait until its disk is woken.
struct Asleep {
    roots: Arc<SharedRoots>,
    looks: Arc<AtomicUsize>,
    wake: Sender<()>,
    answered: Receiver<()>,
}

impl Asleep {
    fn new(location: &Path) -> Self {
        let looks = Arc::new(AtomicUsize::new(0));
        let (wake, woken) = channel();
        let (answer, answered) = channel();
        let (counted, woken) = (looks.clone(), Mutex::new(woken));
        let look = move |folder: &Folder| {
            counted.fetch_add(1, Ordering::SeqCst);
            // Fails once the test is over: the thread ends with it.
            let _ = woken.lock().unwrap().recv();
            let found = folder.look();
            let _ = answer.send(());
            found
        };
        let hidden = Hidden::with_look(vec![location.to_owned()], look);
        Self {
            roots: Arc::new(SharedRoots::hiding(hidden)),
            looks,
            wake,
            answered,
        }
    }

    fn looks(&self) -> usize {
        self.looks.load(Ordering::SeqCst)
    }

    /// Changes the shared folders on another thread, and says how long that took.
    fn replace(&self, shares: Vec<SharedDirectory>) -> Duration {
        let (done, waiting) = channel();
        let roots = self.roots.clone();
        let started = Instant::now();
        std::thread::spawn(move || done.send(roots.replace(shares)));
        waiting
            .recv_timeout(SOON)
            .expect("the change still waits for a disk that does not answer")
            .unwrap();
        started.elapsed()
    }
}

fn share(key: &str, path: &Path) -> SharedDirectory {
    SharedDirectory {
        key: key.into(),
        path: path.to_owned(),
        read_only: false,
        conversations: None,
    }
}

fn refusal(result: io::Result<()>) -> Option<io::ErrorKind> {
    result.err().map(|error| error.kind())
}

fn read(roots: &SharedRoots, path: &str) -> io::Result<()> {
    roots.with_snapshot(|snapshot| snapshot.location(path)?.check_visible())
}

fn change(roots: &SharedRoots, path: &str) -> io::Result<()> {
    roots.with_snapshot(|snapshot| snapshot.location(path)?.check_changeable())
}

fn make(roots: &SharedRoots, path: &str) -> io::Result<()> {
    roots.with_snapshot(|snapshot| snapshot.new_folder(path)?.check_new_folder())
}

fn listing(roots: &SharedRoots, key: &str) -> Vec<String> {
    let listed = roots.with_snapshot(|snapshot| {
        let root = snapshot.location(&format!("/{key}"))?;
        entries(&root.directory, root.visibility.as_ref())
    });
    let mut names: Vec<String> = listed.unwrap().into_iter().map(|(name, _)| name).collect();
    names.sort();
    names
}

fn assert_hidden(roots: &SharedRoots) {
    let (missing, denied) = (
        Some(io::ErrorKind::NotFound),
        Some(io::ErrorKind::PermissionDenied),
    );
    for name in ["Claude Manager Linux", "claude manager LINUX"] {
        let path = format!("/p/{name}");
        assert_eq!(refusal(read(roots, &path)), missing, "{path}");
        assert_eq!(refusal(change(roots, &path)), denied, "{path}");
        assert_eq!(refusal(make(roots, &path)), denied, "{path}");
        let inside = format!("{path}/account/disk.img");
        assert_eq!(refusal(read(roots, &inside)), missing, "{inside}");
    }
    assert_eq!(listing(roots, "p"), ["project"]);
}

#[test]
fn a_location_that_does_not_answer_holds_up_no_change_and_stays_hidden() {
    let disk = Disk::new();
    let asleep = Asleep::new(&disk.location);
    asleep.replace(vec![share("p", &disk.path)]);
    assert_hidden(&asleep.roots);
    // One thread waits there, however often the shared folders change.
    let mut fastest = SOON;
    for _ in 0..3 {
        let took = asleep.replace(vec![
            share("p", &disk.path),
            share("q", &disk.path.join("project")),
        ]);
        fastest = fastest.min(took);
        asleep.replace(vec![share("p", &disk.path)]);
    }
    assert!(fastest < AT_ONCE, "waited again: {fastest:?}");
    assert_eq!(asleep.looks(), 1);
    assert_hidden(&asleep.roots);
}

#[test]
fn an_answer_that_comes_late_still_counts() {
    let disk = Disk::new();
    let asleep = Asleep::new(&disk.location);
    asleep.replace(vec![share("p", &disk.path)]);
    asleep.wake.send(()).unwrap();
    asleep.answered.recv_timeout(SOON).unwrap();
    disk.rename_location();
    let started = Instant::now();
    while read(&asleep.roots, "/p/renamed").is_ok() {
        assert!(started.elapsed() < SOON, "the answer was dropped");
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(listing(&asleep.roots, "p"), ["project"]);

    // The next change looks again.
    let took = asleep.replace(vec![share("p", &disk.path)]);
    assert!(took > AT_ONCE, "nobody looked");
    assert_eq!(asleep.looks(), 2);
}

#[test]
fn a_location_that_answers_is_known_before_the_guest_sees_a_folder() {
    let disk = Disk::new();
    let roots = SharedRoots::with_hidden(vec![disk.location.clone()]);
    roots.replace(vec![share("p", &disk.path)]).unwrap();
    disk.rename_location();
    let found = refusal(read(&roots, "/p/renamed"));
    assert_eq!(found, Some(io::ErrorKind::NotFound));
    assert_eq!(listing(&roots, "p"), ["project"]);
}

#[test]
fn without_shares_no_location_is_looked_at() {
    let disk = Disk::new();
    let asleep = Asleep::new(&disk.location);
    let took = asleep.replace(Vec::new());
    assert!(took < AT_ONCE, "waited: {took:?}");
    assert_eq!(asleep.looks(), 0);
}
