use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use cm_instance::testing::disk_location;
use cm_platform::MemoryStore;
use jiff::Timestamp;

use super::*;

/// A computer whose data folder, and other disks, exports have worked in.
struct Computer {
    data: tempfile::TempDir,
}

impl Computer {
    fn new() -> Self {
        let data = tempfile::tempdir().unwrap();
        cm_platform::create_private_dir(data.path()).unwrap();
        files::make_directory(&staging(data.path())).unwrap();
        Self { data }
    }

    fn staging(&self) -> PathBuf {
        staging(self.data.path())
    }

    /// Another disk, with a place for accounts' disks on it and an account's in there.
    fn disk(&self, name: &str) -> DiskLocation {
        let disk = self.data.path().join(name);
        fs::create_dir(&disk).unwrap();
        let place = disk_location(&disk);
        let account = place.root.join(Uuid::new_v4().to_string());
        cm_platform::create_private_dir(&account).unwrap();
        fs::write(account.join("disk.img"), b"the account's").unwrap();
        place
    }

    /// What an export leaves that was cut short: in `place`, or in the data folder without one.
    fn cut_short(&self, place: Option<&DiskLocation>) -> PathBuf {
        let export = Uuid::new_v4();
        let parent = match place {
            None => self.staging(),
            Some(place) => {
                let note = Note::write(&self.staging(), export, &place.root, Some(place.id));
                std::mem::forget(note.unwrap());
                place.root.clone()
            }
        };
        fill(&parent.join(folder_name(export)))
    }

    /// What the daemon does with it all when it starts.
    fn start(&self, store: &Store) {
        super::super::recover(store, &MemoryStore::new(), self.data.path()).unwrap();
    }

    /// Everything has a thread of its own.
    fn wait_for_notes(&self, left: &[String]) {
        let started = Instant::now();
        while names(&self.staging()) != left {
            assert!(
                started.elapsed() < Duration::from_secs(20),
                "still there: {:?}",
                names(&self.staging())
            );
            thread::sleep(Duration::from_millis(10));
        }
    }
}

/// The folder of an export at `folder`, with a copy of an account's disk in it.
fn fill(folder: &Path) -> PathBuf {
    let output = folder.join("export-abc123").join("output");
    cm_platform::create_private_dir(folder).unwrap();
    cm_platform::create_private_dir(&output).unwrap();
    fs::write(output.join("disk.img"), b"nothing encrypts this").unwrap();
    folder.to_owned()
}

fn record(place: &DiskLocation) -> DiskLocationRecord {
    DiskLocationRecord {
        id: place.id.into(),
        path: place.root.to_str().unwrap().to_owned(),
        created_at: Timestamp::now(),
    }
}

fn store_with(places: &[&DiskLocation]) -> Store {
    let mut store = Store::open_in_memory().unwrap();
    for place in places {
        store.add_disk_location(&record(place)).unwrap();
    }
    store
}

fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn finish(clearing: Vec<JoinHandle<()>>) {
    for thread in clearing {
        thread.join().unwrap();
    }
}

#[test]
fn a_start_removes_what_exports_left_and_nothing_of_another_computer() {
    let computer = Computer::new();
    let place = computer.disk("Disk");
    let of_another_computer = fill(&place.root.join(folder_name(Uuid::new_v4())));
    let before = names(&place.root);
    let on_the_disk = computer.cut_short(Some(&place));
    let in_the_data_folder = computer.cut_short(None);
    let of_an_older_version = fill(&computer.staging().join("export-old123"));

    computer.start(&store_with(&[&place]));
    computer.wait_for_notes(&[]);

    for folder in [on_the_disk, in_the_data_folder, of_an_older_version] {
        assert!(!folder.exists(), "{}", folder.display());
    }
    assert!(
        of_another_computer
            .join("export-abc123/output/disk.img")
            .is_file()
    );
    assert_eq!(names(&place.root), before);
    place.check().unwrap();
}

#[test]
fn the_next_export_has_the_room_an_earlier_one_took_before_it_starts() {
    let computer = Computer::new();
    let place = computer.disk("Disk");
    let other = computer.disk("Other disk");
    let known = vec![record(&place), record(&other)];
    let in_the_way = [computer.cut_short(Some(&place)), computer.cut_short(None)];
    let elsewhere = computer.cut_short(Some(&other));

    let clearing = make_room(&computer.staging(), Some(&place), known);

    for folder in in_the_way {
        assert!(!folder.exists(), "{}", folder.display());
    }
    finish(clearing);
    assert!(!elsewhere.exists());
    assert_eq!(names(&computer.staging()), Vec::<String>::new());
}

#[test]
fn what_is_on_a_disk_that_is_away_goes_once_that_is_back() {
    let computer = Computer::new();
    let place = computer.disk("Disk");
    let before = names(&place.root);
    let left = computer.cut_short(Some(&place));
    let notes = names(&computer.staging());
    let disk = place.root.parent().unwrap().to_owned();
    let away = disk.with_file_name("not connected");
    fs::rename(&disk, &away).unwrap();
    let known = || vec![record(&place)];

    finish(make_room(&computer.staging(), None, known()));
    assert!(!disk.exists(), "nothing is made in its place");
    assert_eq!(names(&computer.staging()), notes);

    // Another disk at that path, with a folder of the same name.
    let other = computer.disk("Disk");
    assert_eq!(other.root, place.root);
    let on_the_other = fill(&left);
    finish(make_room(&computer.staging(), None, known()));
    assert!(on_the_other.is_dir());
    assert_eq!(names(&computer.staging()), notes);

    // It comes back at another path, which the user then points the app to.
    let back = DiskLocation {
        root: away.join(place.root.file_name().unwrap()),
        ..place.clone()
    };
    finish(make_room(&computer.staging(), None, vec![record(&back)]));
    assert_eq!(names(&back.root), before);
    assert_eq!(names(&computer.staging()), Vec::<String>::new());
    assert!(on_the_other.is_dir());
}

#[test]
fn a_note_that_was_never_finished_goes_and_one_of_another_version_stays() {
    let computer = Computer::new();
    let unfinished = computer.staging().join(format!("{}.json", Uuid::new_v4()));
    fs::write(&unfinished, br#"{"format":1,"exp"#).unwrap();
    let newer = computer.staging().join(format!("{}.json", Uuid::new_v4()));
    fs::write(&newer, br#"{"format":2,"where":"elsewhere"}"#).unwrap();

    assert!(find(&computer.staging()).is_empty());

    assert!(!unfinished.exists());
    assert!(newer.exists());
}

#[test]
fn a_disk_that_does_not_answer_holds_up_nothing_else() {
    let computer = Computer::new();
    let stuck = computer.disk("Stuck");
    let fine = computer.disk("Fine");
    computer.cut_short(Some(&stuck));
    computer.cut_short(Some(&fine));
    let (answer, waiting) = mpsc::channel::<()>();
    let waiting = Arc::new(Mutex::new(waiting));
    let (sender, cleared) = mpsc::channel();

    let clearing = in_background(find(&computer.staging()), move |leftover| {
        let Leftover::Elsewhere(_, noted) = leftover else {
            return;
        };
        if noted.place == Some(stuck.id) {
            let _ = waiting.lock().unwrap().recv();
        }
        sender.send(noted.place).unwrap();
    });

    let first = cleared.recv_timeout(Duration::from_secs(20)).unwrap();
    assert_eq!(first, Some(fine.id));
    drop(answer);
    finish(clearing);
}
