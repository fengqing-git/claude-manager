#![allow(clippy::unwrap_used)]

use std::fs;

use cm_instance::InstanceDir;
use cm_instance::testing::{disk_location, write_location_marker};
use cm_model::Profile;
use cm_platform::Paths;
use pretty_assertions::assert_eq;
use tempfile::TempDir;

use super::*;

/// An account that has started before, with its data folder and a place on another disk. Neither
/// holds a disk of it yet.
struct Computer {
    dir: TempDir,
    paths: Paths,
    data: Place,
    there: Place,
    /// The account's move from one to the other.
    move_id: Uuid,
}

impl Computer {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::with_root(Profile::Dev, dir.path().join("data"));
        let account = InstanceId::generate();
        let own = InstanceDir::new(&paths.instances_dir(), account.as_uuid());
        cm_platform::create_private_dir(own.root()).unwrap();
        fs::write(own.record(), "{}").unwrap();
        let location = disk_location(dir.path());
        let there = Place::new(account, own.clone().at(Some(location)), &paths);
        let data = Place::new(account, own, &paths);
        Self {
            dir,
            paths,
            data,
            there,
            move_id: Uuid::new_v4(),
        }
    }

    /// The account moved to the other disk, started there, and the original is still here.
    fn moved() -> Self {
        let computer = Self::new();
        let left = computer.marker(computer.move_id, State::Left);
        put(&computer.data.home(), "original", Some(left));
        put(&computer.there.home(), "original and more", None);
        computer
    }

    fn marker(&self, move_id: Uuid, state: State) -> Marker {
        Marker::new(self.data.account(), move_id, state)
    }

    /// The move `move_id` to the other disk, which did not switch and ended for `error`.
    fn unswitched(&self, move_id: Uuid, error: &str) -> DiskMoveRecord {
        DiskMoveRecord {
            instance: self.data.account(),
            move_id,
            from: self.data.id(),
            to: self.there.id(),
            step: DiskMoveStep::Copying,
            started_at: Timestamp::now(),
            total_bytes: Some(8),
            error: Some(error.to_owned()),
        }
    }

    fn take_copy(&self, move_id: Uuid) -> Result<Vec<PathBuf>, Kept> {
        take_copy(
            &self.there,
            &self.unswitched(move_id, INTERRUPTED),
            &Permit::default(),
        )
    }

    fn take_original(&self) -> Result<Option<PathBuf>, Kept> {
        self.take_original_of(&self.data, &self.there, Some(8))
    }

    /// `bytes` is what the move had to copy; an account without a disk has nothing.
    fn take_original_of(
        &self,
        from: &Place,
        to: &Place,
        bytes: Option<u64>,
    ) -> Result<Option<PathBuf>, Kept> {
        self.take_original_since(from, to, bytes, Timestamp::now())
    }

    fn take_original_since(
        &self,
        from: &Place,
        to: &Place,
        bytes: Option<u64>,
        began: Timestamp,
    ) -> Result<Option<PathBuf>, Kept> {
        let record = DiskMoveRecord {
            instance: from.account(),
            move_id: self.move_id,
            from: from.id(),
            to: to.id(),
            step: DiskMoveStep::RemovingOld,
            started_at: began,
            total_bytes: bytes,
            error: None,
        };
        take_original(self.paths.data_dir(), &record, from, to, &Permit::default())
    }
}

/// Something that spoils a computer, with what it is.
type Spoiled = (&'static str, fn(&Computer));

/// A disk in `folder` that holds `content`.
fn put(folder: &Path, content: &str, marker: Option<Marker>) {
    cm_platform::create_private_dir(folder).unwrap();
    for name in files::NEEDED {
        fs::write(folder.join(name), content).unwrap();
    }
    if let Some(marker) = marker {
        marker::write(folder, &marker).unwrap();
    }
}

/// The disk in `folder` was last written at `time`.
fn written_at(folder: &Path, time: SystemTime) {
    let disk = fs::File::options()
        .write(true)
        .open(folder.join("disk.img"))
        .unwrap();
    disk.set_modified(time).unwrap();
}

fn holds(folder: &Path, content: &str) -> bool {
    files::NEEDED
        .iter()
        .all(|name| fs::read(folder.join(name)).is_ok_and(|found| found == content.as_bytes()))
}

#[test]
fn only_the_copy_of_this_very_move_is_taken() {
    let computer = Computer::new();
    let (there, move_id) = (&computer.there, Uuid::new_v4());
    let folders = [there.staging(), there.home()];
    let others = [
        Some(Marker::new(InstanceId::generate(), move_id, State::Copying)),
        Some(computer.marker(Uuid::new_v4(), State::Copying)),
        // Whosever it is.
        None,
    ];
    for marker in others {
        for folder in &folders {
            put(folder, "other", marker);
        }
        assert_eq!(computer.take_copy(move_id).unwrap(), Vec::<PathBuf>::new());
        for folder in &folders {
            assert!(holds(folder, "other"), "{marker:?}");
            fs::remove_dir_all(folder).unwrap();
        }
    }
    for state in [State::Copying, State::Current] {
        for folder in &folders {
            put(folder, "copy", Some(computer.marker(move_id, state)));
        }
        let trashed = computer.take_copy(move_id).unwrap();
        assert_eq!(trashed.len(), 2);
        for folder in &trashed {
            assert_eq!(folder.parent().unwrap(), there.parent().join(".trash"));
            assert!(holds(folder, "copy"));
        }
        assert!(folders.iter().all(|folder| !folder.exists()));
        assert!(computer.take_copy(move_id).unwrap().is_empty());
    }
}

/// Two computers can use one disk and know the same account. One of them started from the copy of
/// a move that the other gave up on.
#[test]
fn a_copy_that_another_computer_used_stays() {
    let computer = Computer::new();
    let (there, move_id) = (&computer.there, Uuid::new_v4());
    let current = computer.marker(move_id, State::Current);
    let (before, later) = (
        SystemTime::UNIX_EPOCH,
        SystemTime::now() + Duration::from_secs(3600),
    );
    // One that notes its starts may have a clock that is wrong.
    for (is_noted, time) in [(false, later), (true, later), (true, before)] {
        put(&there.home(), "used", Some(current));
        if is_noted {
            marker::note_start(&there.home(), there.account(), None).unwrap();
        }
        written_at(&there.home(), time);
        // What was still being copied is of no use to anyone.
        let copying = computer.marker(move_id, State::Copying);
        put(&there.staging(), "copy", Some(copying));
        written_at(&there.staging(), later);
        let trashed = computer.take_copy(move_id).unwrap();
        assert_eq!(trashed.len(), 1);
        assert!(holds(&trashed[0], "copy"));
        assert!(holds(&there.home(), "used"), "{is_noted}");
        fs::remove_dir_all(there.home()).unwrap();
        fs::remove_dir_all(&trashed[0]).unwrap();
    }
    put(&there.home(), "copy", Some(current));
    written_at(&there.home(), before);
    assert_eq!(computer.take_copy(move_id).unwrap().len(), 1);
}

/// Linux wrote to the copy here before the account went back, or before a power cut took the
/// switch back.
#[test]
fn a_copy_that_only_this_computer_used_goes() {
    let computer = Computer::new();
    let (data, there) = (&computer.data, &computer.there);
    let move_id = Uuid::new_v4();
    let current = computer.marker(move_id, State::Current);
    let later = SystemTime::now() + Duration::from_secs(3600);
    let copy = |place: &Place| {
        put(&place.home(), "copy", Some(current));
        written_at(&place.home(), later);
    };

    copy(there);
    let went_back = computer.unswitched(move_id, WENT_BACK);
    assert_eq!(
        take_copy(there, &went_back, &Permit::default())
            .unwrap()
            .len(),
        1
    );

    copy(there);
    marker::note_start(&there.home(), there.account(), Some(move_id)).unwrap();
    written_at(&there.home(), later);
    assert_eq!(computer.take_copy(move_id).unwrap().len(), 1);

    // Nobody else uses the data folder.
    copy(data);
    let interrupted = computer.unswitched(move_id, INTERRUPTED);
    assert_eq!(
        take_copy(data, &interrupted, &Permit::default())
            .unwrap()
            .len(),
        1
    );

    // Even then only the copy of that move.
    copy(there);
    let other = computer.unswitched(Uuid::new_v4(), WENT_BACK);
    assert!(
        take_copy(there, &other, &Permit::default())
            .unwrap()
            .is_empty()
    );
    assert!(holds(&there.home(), "copy"));
}

#[test]
fn a_folder_with_half_a_marker_goes_only_when_nothing_else_is_in_it() {
    for (name, text) in [
        (".cm-move.json", ""),
        (".cm-move.json", r#"{"format":1,"acc"#),
        (".cm-move.json.new", r#"{"format":1,"acc"#),
    ] {
        let computer = Computer::new();
        let (there, move_id) = (&computer.there, Uuid::new_v4());
        for folder in [there.staging(), there.home()] {
            put(&folder, "whose", None);
            fs::write(folder.join(name), text).unwrap();
        }
        assert!(computer.take_copy(move_id).unwrap().is_empty(), "{text}");
        assert!(holds(&there.staging(), "whose"));
        assert!(holds(&there.home(), "whose"));

        for folder in [there.staging(), there.home()] {
            for name in files::NEEDED {
                fs::remove_file(folder.join(name)).unwrap();
            }
        }
        assert_eq!(computer.take_copy(move_id).unwrap().len(), 1, "{text}");
        assert!(!there.staging().exists());
        assert!(there.home().exists());
    }
}

#[cfg(unix)]
#[test]
fn nothing_is_taken_through_a_link() {
    use std::os::unix::fs::symlink;

    let computer = Computer::new();
    let (there, move_id) = (&computer.there, Uuid::new_v4());
    let marker = Some(computer.marker(move_id, State::Copying));
    let elsewhere = computer.dir.path().join("elsewhere");
    put(&elsewhere, "mine", marker);
    for link in [there.staging(), there.home()] {
        symlink(&elsewhere, &link).unwrap();
        let taken = computer.take_copy(move_id);
        assert!(matches!(taken, Err(Kept::Failed(_))), "{taken:?}");
        assert!(holds(&elsewhere, "mine"));
        fs::remove_file(link).unwrap();
    }

    let other = computer.dir.path().join("other");
    fs::create_dir(&other).unwrap();
    symlink(&other, there.parent().join(".trash")).unwrap();
    put(&there.staging(), "copy", marker);
    let taken = computer.take_copy(move_id);
    assert!(matches!(taken, Err(Kept::Failed(_))), "{taken:?}");
    assert!(holds(&there.staging(), "copy"));
    assert_eq!(fs::read_dir(&other).unwrap().count(), 0);
}

#[test]
fn the_original_goes_once_the_copy_is_the_disk() {
    let computer = Computer::moved();
    let trashed = computer.take_original().unwrap().unwrap();
    assert_eq!(trashed.parent().unwrap(), computer.paths.trash_dir());
    assert!(holds(&trashed, "original"));
    assert!(!computer.data.home().exists());
    assert!(holds(&computer.there.home(), "original and more"));
    assert_eq!(computer.take_original().unwrap(), None);
}

#[test]
fn the_original_stays_while_anything_is_wrong_with_the_copy() {
    let breaks: [Spoiled; 9] = [
        ("its place is away", |computer| {
            let away = computer.dir.path().join("away");
            fs::rename(computer.there.parent(), away).unwrap();
        }),
        ("another disk is in its place", |computer| {
            let other = serde_json::json!({
                "format": 1,
                "id": Uuid::new_v4(),
                "profile": Profile::Dev,
            });
            write_location_marker(computer.there.parent(), &other.to_string());
        }),
        ("it is gone", |computer| {
            fs::remove_dir_all(computer.there.home()).unwrap();
        }),
        ("it has no disk", |computer| {
            fs::remove_file(computer.there.home().join("disk.img")).unwrap();
        }),
        ("it has no seed", |computer| {
            fs::remove_file(computer.there.home().join("seed.img")).unwrap();
        }),
        ("its disk is empty", |computer| {
            fs::write(computer.there.home().join("disk.img"), "").unwrap();
        }),
        ("its disk is shorter", |computer| {
            fs::write(computer.there.home().join("disk.img"), "origina").unwrap();
        }),
        ("it is only being made", |computer| {
            let marker = computer.marker(Uuid::new_v4(), State::Copying);
            marker::write(&computer.there.home(), &marker).unwrap();
        }),
        ("the original is another account's", |computer| {
            let marker = Marker::new(InstanceId::generate(), Uuid::new_v4(), State::Left);
            marker::write(&computer.data.home(), &marker).unwrap();
        }),
    ];
    for (what, break_it) in breaks {
        let computer = Computer::moved();
        break_it(&computer);
        let taken = computer.take_original();
        assert!(taken.is_err(), "{what}: {taken:?}");
        assert!(holds(&computer.data.home(), "original"), "{what}");
    }
}

/// What a power cut could still take away must not be all there is.
#[cfg(all(feature = "fake", unix))]
#[test]
fn the_original_stays_until_the_copy_and_the_database_are_on_their_disks() {
    let computer = Computer::moved();
    let folders = [
        computer.there.home(),
        computer.there.parent().to_owned(),
        computer.paths.data_dir().to_owned(),
    ];
    for folder in folders {
        let fault = crate::disk_move::gate::fail_flushes_of(&folder);
        let taken = computer.take_original();
        assert!(taken.is_err(), "{}: {taken:?}", folder.display());
        assert!(holds(&computer.data.home(), "original"));
        drop(fault);
    }
    assert!(computer.take_original().unwrap().is_some());
}

#[test]
fn an_original_on_a_disk_that_is_away_waits_for_it() {
    let computer = Computer::new();
    let (data, there) = (&computer.data, &computer.there);
    let left = computer.marker(computer.move_id, State::Left);
    put(&there.home(), "original", Some(left));
    put(&data.home(), "original", None);
    let away = computer.dir.path().join("away");
    fs::rename(there.parent(), &away).unwrap();
    let taken = computer.take_original_of(there, data, Some(8));
    let id = there.id().unwrap();
    assert!(
        matches!(taken, Err(Kept::Away(location)) if location == id),
        "{taken:?}"
    );

    fs::rename(&away, there.parent()).unwrap();
    let taken = computer.take_original_of(there, data, Some(8)).unwrap();
    assert!(holds(&taken.unwrap(), "original"));
    assert!(holds(&data.home(), "original"));
}

/// While the disk was away, another computer may have made its own there under the same name.
#[test]
fn on_another_disk_only_what_this_move_left_goes() {
    let computer = Computer::new();
    let (data, there) = (&computer.data, &computer.there);
    put(&data.home(), "original and more", None);
    let another_move = computer.marker(Uuid::new_v4(), State::Current);
    let another_account = Marker::new(InstanceId::generate(), computer.move_id, State::Left);
    let long_ago = Timestamp::UNIX_EPOCH;
    for (marker, began) in [
        (Some(another_move), None),
        (Some(another_account), None),
        // Made after the move began.
        (None, Some(long_ago)),
    ] {
        put(&there.home(), "whose", marker);
        let began = began.unwrap_or_else(Timestamp::now);
        let taken = computer.take_original_since(there, data, Some(8), began);
        assert!(matches!(taken, Err(Kept::NotOurs(_))), "{taken:?}");
        assert!(holds(&there.home(), "whose"));
        assert_eq!(marker_in(&there.home()).unwrap(), marker);
        fs::remove_dir_all(there.home()).unwrap();
    }

    let left = computer.marker(computer.move_id, State::Left);
    put(&there.home(), "original", Some(left));
    let taken = computer.take_original_since(there, data, Some(8), long_ago);
    assert!(holds(&taken.unwrap().unwrap(), "original"));
    // A disk that is full takes no marker, but nobody wrote to the original since either.
    put(&there.home(), "original", None);
    let taken = computer.take_original_of(there, data, Some(8));
    assert!(holds(&taken.unwrap().unwrap(), "original"));
}

/// Two computers can use one disk and know the same account, such as after a change to a new
/// one. What the other wrote to the original is nowhere else.
#[test]
fn an_original_that_was_used_since_stays() {
    let computer = Computer::new();
    let (data, there) = (&computer.data, &computer.there);
    let left = computer.marker(computer.move_id, State::Left);
    let later = SystemTime::now() + Duration::from_secs(3600);
    for (from, to) in [(data, there), (there, data)] {
        put(&to.home(), "original and more", None);
        // Marking it may have failed.
        for marker in [Some(left), None] {
            put(&from.home(), "original", marker);
            written_at(&from.home(), later);
            let taken = computer.take_original_of(from, to, Some(8));
            assert!(
                matches!(&taken, Err(Kept::NotOurs(folder)) if *folder == from.home()),
                "{taken:?}"
            );
            assert!(holds(&from.home(), "original"));

            written_at(&from.home(), SystemTime::UNIX_EPOCH);
            let taken = computer.take_original_of(from, to, Some(8)).unwrap();
            assert!(holds(&taken.unwrap(), "original"));
        }
        fs::remove_dir_all(to.home()).unwrap();
    }
}

/// The other computer notes that it started from there. Its clock was wrong, so all it wrote
/// seems older than the move.
#[test]
fn an_original_that_another_computer_started_from_stays() {
    let computer = Computer::new();
    let (data, there) = (&computer.data, &computer.there);
    put(&data.home(), "original and more", None);
    let left = computer.marker(computer.move_id, State::Left);
    put(&there.home(), "original", Some(left));
    marker::note_start(&there.home(), there.account(), None).unwrap();
    for name in ["disk.img", "seed.img", marker::NAME] {
        let file = fs::File::options()
            .write(true)
            .open(there.home().join(name));
        file.unwrap().set_modified(SystemTime::UNIX_EPOCH).unwrap();
    }
    let taken = computer.take_original_of(there, data, Some(8));
    assert!(matches!(taken, Err(Kept::NotOurs(_))), "{taken:?}");
    assert!(holds(&there.home(), "original"));
}

/// A person put a folder into it, or another program did.
#[test]
fn an_original_with_something_else_in_it_stays() {
    let computer = Computer::moved();
    let home = computer.data.home();
    fs::create_dir(home.join("snapshots")).unwrap();
    for _ in 0..2 {
        let taken = computer.take_original();
        assert!(matches!(taken, Err(Kept::NotOurs(_))), "{taken:?}");
        assert!(holds(&home, "original") && home.join("snapshots").exists());
    }
}

/// A power cut took back the switch after which the original was marked.
#[test]
fn an_original_that_is_the_disk_again_loses_its_marker() {
    let computer = Computer::moved();
    let data = &computer.data;
    keep_original(data, Uuid::new_v4(), &Permit::default()).unwrap();
    assert!(marker_in(&data.home()).unwrap().is_some());
    for _ in 0..2 {
        keep_original(data, computer.move_id, &Permit::default()).unwrap();
        assert_eq!(marker_in(&data.home()).unwrap(), None);
    }
    assert!(holds(&data.home(), "original"));
}

/// The copy that Linux runs from says nothing of a move any more, wherever the original is.
#[test]
fn a_copy_that_started_is_simply_the_disk() {
    let computer = Computer::moved();
    let (data, there) = (&computer.data, &computer.there);
    let current = computer.marker(computer.move_id, State::Current);
    marker::write(&there.home(), &current).unwrap();
    let record = DiskMoveRecord {
        instance: data.account(),
        move_id: computer.move_id,
        from: data.id(),
        to: there.id(),
        step: DiskMoveStep::RemovingOld,
        started_at: Timestamp::now(),
        total_bytes: Some(8),
        error: None,
    };
    let folder = computer.paths.data_dir();
    let away = DiskLocationId::generate();
    let taken = take_left(folder, &record, data, there, Some(away), &Permit::default());
    assert!(
        matches!(taken, Err(Kept::Away(location)) if location == away),
        "{taken:?}"
    );
    assert_eq!(marker_in(&there.home()).unwrap(), None);
    assert!(holds(&data.home(), "original"));
    let taken = take_left(folder, &record, data, there, None, &Permit::default());
    assert!(holds(&taken.unwrap().unwrap(), "original"));
    assert!(holds(&there.home(), "original and more"));
}

#[test]
fn an_account_that_moved_without_a_disk_leaves_only_what_it_was_making() {
    let computer = Computer::new();
    let (data, there) = (&computer.data, &computer.there);
    let own = data.parent();
    fs::remove_file(own.join("instance.json")).unwrap();
    // Another computer's, whose account has the same id.
    for marker in [None, Some(computer.marker(computer.move_id, State::Left))] {
        put(&there.home(), "other", marker);
        // Being made in the data folder does not make this one ours.
        for creating in [None, Some("")] {
            if let Some(creating) = creating {
                fs::write(own.join(".creating"), creating).unwrap();
            }
            let taken = computer.take_original_of(there, data, None).unwrap();
            assert_eq!(taken, None);
            assert!(holds(&there.home(), "other"));
        }
        fs::remove_file(own.join(".creating")).unwrap();
        fs::remove_dir_all(there.home()).unwrap();
    }

    put(&there.home(), "parts", None);
    let here = there.id().unwrap().to_string();
    fs::write(own.join(".creating"), here).unwrap();
    let taken = computer.take_original_of(there, data, None).unwrap();
    assert!(holds(&taken.unwrap(), "parts"));
    assert!(!there.home().exists());
}

#[test]
fn a_switch_whose_new_name_was_lost_is_completed() {
    let computer = Computer::new();
    let (there, move_id) = (&computer.there, Uuid::new_v4());
    let copying = computer.marker(move_id, State::Copying);
    put(&there.staging(), "copy", Some(copying));
    // Again and again, as when the computer loses power meanwhile.
    for _ in 0..3 {
        complete_switch(there, move_id, &Permit::default()).unwrap();
        assert!(!there.staging().exists());
        assert!(holds(&there.home(), "copy"));
        let marker = marker_in(&there.home()).unwrap();
        assert_eq!(marker, Some(computer.marker(move_id, State::Current)));
        there.holds_disk().unwrap();
        marker::write(&there.home(), &copying).unwrap();
        assert!(there.holds_disk().is_err());
    }
}

#[test]
fn the_copy_of_another_move_never_becomes_the_disk() {
    let computer = Computer::new();
    let (there, move_id) = (&computer.there, Uuid::new_v4());
    let other = computer.marker(Uuid::new_v4(), State::Copying);
    put(&there.staging(), "other", Some(other));
    complete_switch(there, move_id, &Permit::default()).unwrap();
    assert!(!there.home().exists());

    put(&there.home(), "disk", None);
    complete_switch(there, move_id, &Permit::default()).unwrap();
    assert!(holds(&there.home(), "disk"));
    assert_eq!(marker_in(&there.home()).unwrap(), None);
    assert!(holds(&there.staging(), "other"));
}

#[test]
fn the_data_folder_is_tidied_when_the_disk_is_elsewhere() {
    let computer = Computer::new();
    let (data, there) = (&computer.data, &computer.there);
    let left = computer.marker(Uuid::new_v4(), State::Left);
    let copying = computer.marker(Uuid::new_v4(), State::Copying);
    put(&data.home(), "original", Some(left));
    put(&data.staging(), "copy", Some(copying));
    // Not before the account's own disk is seen.
    assert!(take_unrecorded(data, there, &Permit::default()).is_err());
    assert!(clear_data_folder(data, there, &Permit::default()).is_err());
    assert!(holds(&data.home(), "original"));
    assert!(holds(&data.staging(), "copy"));

    put(&there.home(), "disk", None);
    assert_eq!(
        take_unrecorded(data, there, &Permit::default())
            .unwrap()
            .len(),
        2
    );
    assert!(!data.home().exists());
    assert!(!data.staging().exists());
    assert!(holds(&there.home(), "disk"));

    // Without a sign that a move left it, it may be anything.
    put(&data.home(), "unknown", None);
    assert!(
        take_unrecorded(data, there, &Permit::default())
            .unwrap()
            .is_empty()
    );
    assert!(
        clear_data_folder(data, there, &Permit::default())
            .unwrap()
            .is_empty()
    );
    assert!(holds(&data.home(), "unknown"));
}

#[test]
fn the_data_folder_keeps_a_disk_that_may_be_the_newest() {
    let computer = Computer::new();
    let (data, there) = (&computer.data, &computer.there);
    let left = computer.marker(Uuid::new_v4(), State::Left);
    put(&there.home(), "disk", None);
    put(&data.home(), "original", Some(left));
    written_at(&data.home(), SystemTime::now() + Duration::from_secs(3600));
    assert!(
        take_unrecorded(data, there, &Permit::default())
            .unwrap()
            .is_empty()
    );
    assert!(
        clear_data_folder(data, there, &Permit::default())
            .unwrap()
            .is_empty()
    );
    assert!(holds(&data.home(), "original"));

    // The disk the database names was left by a move, so it is not the last one.
    written_at(&data.home(), SystemTime::UNIX_EPOCH);
    marker::write(&there.home(), &left).unwrap();
    assert!(
        take_unrecorded(data, there, &Permit::default())
            .unwrap()
            .is_empty()
    );
    assert!(
        clear_data_folder(data, there, &Permit::default())
            .unwrap()
            .is_empty()
    );
    assert!(holds(&data.home(), "original"));

    marker::remove(&there.home()).unwrap();
    // Nor is anything certain about an account without a record.
    let record = data.parent().join("instance.json");
    fs::remove_file(&record).unwrap();
    assert!(
        clear_data_folder(data, there, &Permit::default())
            .unwrap()
            .is_empty()
    );
    assert!(holds(&data.home(), "original"));
    fs::write(&record, "{}").unwrap();
    assert_eq!(
        clear_data_folder(data, there, &Permit::default())
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn the_disk_in_the_data_folder_only_loses_its_marker() {
    let computer = Computer::new();
    let data = &computer.data;
    let marker = computer.marker(Uuid::new_v4(), State::Current);
    put(&data.home(), "disk", Some(marker));
    put(
        &data.staging(),
        "copy",
        Some(computer.marker(Uuid::new_v4(), State::Copying)),
    );
    let trashed = take_unrecorded(data, data, &Permit::default()).unwrap();
    assert_eq!(trashed.len(), 1);
    assert!(holds(&trashed[0], "copy"));
    assert!(holds(&data.home(), "disk"));
    assert_eq!(marker_in(&data.home()).unwrap(), None);
}

/// Another computer may use the same disk, with the same accounts after restoring a backup.
#[test]
fn what_no_record_speaks_of_stays_on_another_disk() {
    let computer = Computer::new();
    let (data, there) = (&computer.data, &computer.there);
    put(&data.home(), "disk", None);
    let folders = [
        (there.home(), State::Current),
        (there.staging(), State::Copying),
    ];
    for (folder, state) in &folders {
        let marker = computer.marker(Uuid::new_v4(), *state);
        put(folder, "other", Some(marker));
    }
    assert!(
        take_unrecorded(data, data, &Permit::default())
            .unwrap()
            .is_empty()
    );
    assert!(
        clear_data_folder(there, data, &Permit::default())
            .unwrap()
            .is_empty()
    );
    for (folder, _) in &folders {
        assert!(holds(folder, "other"));
    }
}

#[test]
fn an_account_that_never_started_has_a_data_folder_all_the_same() {
    let computer = Computer::new();
    fs::remove_dir_all(computer.data.parent()).unwrap();
    computer.data.check().unwrap();
    assert!(!computer.data.is_created().unwrap());
    let taken = clear_data_folder(&computer.data, &computer.there, &Permit::default()).unwrap();
    assert!(taken.is_empty());
}
