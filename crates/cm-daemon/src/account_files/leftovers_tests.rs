use std::fs;
use std::time::SystemTime;

use uuid::Uuid;

use super::*;

/// What a deleted account left: a folder with its disk, last written a minute before.
struct Left {
    _dir: tempfile::TempDir,
    folder: std::path::PathBuf,
    record: DiskLeftoverRecord,
}

impl Left {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().to_owned();
        let instance = InstanceId::generate();
        for name in ["disk.img", "seed.img", "console.log"] {
            fs::write(folder.join(name), name).unwrap();
        }
        let left = Self {
            _dir: dir,
            folder,
            record: DiskLeftoverRecord {
                location: DiskLocationId::generate(),
                folder: instance.to_string(),
                instance,
                move_id: None,
                path: "/Volumes/Disk/Claude Manager Linux".into(),
                account: "Work".into(),
                deleted_at: Timestamp::now(),
            },
        };
        for name in ["disk.img", "seed.img", "console.log"] {
            left.written(name, -60);
        }
        left
    }

    /// `name` was last written so many seconds after the account was deleted.
    fn written(&self, name: &str, seconds: i64) {
        let at = self.record.deleted_at + jiff::SignedDuration::from_secs(seconds);
        fs::File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.folder.join(name))
            .unwrap()
            .set_modified(SystemTime::from(at))
            .unwrap();
    }

    /// What the move `move_id` left, under the account's own name, and says so in `state` in a
    /// marker written so many seconds after the account was deleted.
    fn of_move(move_id: Uuid, state: &str, seconds: i64) -> Self {
        let mut left = Self::new();
        left.record.move_id = Some(move_id);
        left.marked(move_id, state, seconds);
        left
    }

    fn marked(&self, move_id: Uuid, state: &str, seconds: i64) {
        let marker = serde_json::json!({
            "format": 1,
            "account": self.record.instance,
            "move": move_id,
            "state": state,
        });
        fs::write(self.folder.join(".cm-move.json"), marker.to_string()).unwrap();
        self.written(".cm-move.json", seconds);
    }

    fn is_as_left(&self) -> bool {
        is_as_left(&self.folder, &self.record).unwrap()
    }
}

#[test]
fn a_disk_nobody_touched_is_as_the_account_left_it() {
    let left = Left::new();
    assert!(left.is_as_left());
    left.written(".DS_Store", 60);
    assert!(left.is_as_left(), "Finder showed the folder");
}

#[test]
fn a_disk_written_since_is_not() {
    for name in ["disk.img", "console.log", "helper.log"] {
        let left = Left::new();
        left.written(name, 1);
        assert!(!left.is_as_left(), "{name}");
        left.written(name, 0);
        assert!(left.is_as_left(), "{name}");
    }
}

#[test]
fn a_disk_written_right_before_is_as_the_account_left_it() {
    let mut left = Left::new();
    left.record.deleted_at = Timestamp::from_microsecond(1_500_000_000_123_456).unwrap();
    left.written("disk.img", 0);
    // The database keeps milliseconds.
    left.record.deleted_at = Timestamp::from_microsecond(1_500_000_000_123_000).unwrap();
    for name in ["seed.img", "console.log"] {
        left.written(name, -60);
    }
    assert!(left.is_as_left());
}

#[test]
fn what_a_move_left_has_to_be_of_the_same_move() {
    for prefix in [".moving-", ""] {
        let mut left = Left::new();
        let move_id = Uuid::new_v4();
        left.record.folder = format!("{prefix}{}", left.record.instance);
        left.record.move_id = Some(move_id);
        assert!(!left.is_as_left(), "{prefix} without a marker");

        left.marked(Uuid::new_v4(), "copying", -60);
        assert!(!left.is_as_left(), "{prefix} of another move");
        left.marked(move_id, "copying", -60);
        assert!(left.is_as_left(), "{prefix}");
        left.written("disk.img", 1);
        // Only the move itself writes to a copy without its final name, however late.
        let is_unfinished = !prefix.is_empty();
        assert_eq!(left.is_as_left(), is_unfinished, "{prefix} written since");
    }
}

/// The disk answered again only after the account was deleted.
#[test]
fn a_copy_may_say_late_which_move_made_it() {
    let move_id = Uuid::new_v4();
    for state in ["copying", "current"] {
        let left = Left::of_move(move_id, state, 60);
        assert!(left.is_as_left(), "{state}");
        left.written(".cm-move.json.new", 120);
        assert!(left.is_as_left(), "{state}, about to say something else");
    }
}

#[test]
fn a_marker_that_came_late_hides_nothing() {
    let move_id = Uuid::new_v4();
    for name in ["disk.img", "console.log", "helper.log", ".cm-move.json.old"] {
        let left = Left::of_move(move_id, "current", 60);
        left.written(name, 1);
        assert!(!left.is_as_left(), "{name} was written since");
    }

    let left = Left::of_move(move_id, "current", 60);
    left.marked(Uuid::new_v4(), "current", 60);
    assert!(!left.is_as_left(), "of another move");
    fs::write(left.folder.join(".cm-move.json"), "{").unwrap();
    assert!(!left.is_as_left(), "of nobody knows which");

    // Whether an original was used is only known from when its marker was written.
    assert!(Left::of_move(move_id, "left", 0).is_as_left());
    assert!(!Left::of_move(move_id, "left", 60).is_as_left(), "original");
}

/// Another computer had the disk after the move ended and before the account was deleted, and
/// started from the copy.
#[test]
fn a_copy_that_was_used_before_the_deletion_stays() {
    let move_id = Uuid::new_v4();
    for name in ["disk.img", "console.log", "helper.log"] {
        let left = Left::of_move(move_id, "current", -40);
        left.written(name, -30);
        assert!(!left.is_as_left(), "{name}");
        left.written(name, -40);
        assert!(left.is_as_left(), "{name}");
    }
    // Its content comes after that marker, and is what the move wrote.
    let left = Left::of_move(move_id, "copying", -40);
    left.written("disk.img", -30);
    assert!(left.is_as_left());
}

/// The account was started from the copy here, and went back.
#[test]
fn a_copy_that_only_this_computer_used_goes() {
    let left = Left::of_move(Uuid::new_v4(), "current", -40);
    let marker = left.folder.join(".cm-move.json");
    let said = fs::read_to_string(&marker).unwrap();
    fs::write(&marker, said.replace('}', r#","started":true}"#)).unwrap();
    left.written(".cm-move.json", -40);
    left.written("disk.img", -30);
    assert!(left.is_as_left());
    // Whoever did that, it was not the account that was deleted.
    left.written("disk.img", 1);
    assert!(!left.is_as_left());
}

#[test]
fn a_marker_in_the_account_s_own_disk_counts_as_a_change() {
    let mut left = Left::of_move(Uuid::new_v4(), "current", 60);
    left.record.move_id = None;
    assert!(!left.is_as_left());
    left.written(".cm-move.json", 0);
    assert!(left.is_as_left());
    left.written(".cm-move.json.new", 60);
    assert!(!left.is_as_left());
}

#[test]
fn an_unfinished_copy_without_a_move_is_nobodys() {
    let mut left = Left::new();
    left.record.folder = format!(".moving-{}", left.record.instance);
    assert!(!left.is_as_left());
}

#[test]
fn a_record_leads_to_no_other_folder() {
    let mut left = Left::new();
    for folder in [
        InstanceId::generate().to_string(),
        "..".to_owned(),
        ".trash".to_owned(),
        String::new(),
    ] {
        left.record.folder = folder;
        for move_id in [None, Some(Uuid::new_v4())] {
            left.record.move_id = move_id;
            assert!(!left.is_as_left(), "{}", left.record.folder);
        }
    }
}
