use std::collections::HashSet;
use std::fs;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime};

use cm_conversations::{Folder as Shared, Origin, Rules, project_key};
use serde_json::json;

use super::folder::{Folder, part_name};
use super::merge::{Counts, Merge, Writers};
use super::survey::{Known, has_changed, survey};
use super::{Clock, Places};
use crate::conversation_status::{ConversationLayout, ConversationMove};

const ONE: &str = "11111111-1111-4111-8111-111111111111";
const TWO: &str = "22222222-2222-4222-8222-222222222222";

/// A shared folder `work/app`, an account's own project folders and the library.
struct Sides {
    _scratch: tempfile::TempDir,
    root: PathBuf,
    places: Places,
}

impl Sides {
    fn new() -> Self {
        let scratch = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(scratch.path()).unwrap();
        for name in ["own", "library", "work/app"] {
            fs::create_dir_all(root.join(name)).unwrap();
        }
        let shared = root.join("work/app");
        let shared = shared.to_str().unwrap();
        let places = Places {
            layout: ConversationLayout {
                library: root.join("library"),
                private: root.join("own"),
                rules: Rules::new(vec![Shared::new(shared, shared)]),
            },
            merged: root.join("merged"),
            origin_log: root.join("origins.jsonl"),
            account: "account".into(),
        };
        Self {
            _scratch: scratch,
            root,
            places,
        }
    }

    fn name(&self) -> String {
        project_key(self.root.join("work/app").to_str().unwrap())
    }

    /// `path` in the project folder on `side`.
    fn at(&self, side: &str, path: &str) -> PathBuf {
        self.root.join(side).join(self.name()).join(path)
    }

    fn put(&self, side: &str, path: &str, contents: &str) {
        let path = self.at(side, path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, contents).unwrap();
    }

    fn read(&self, side: &str, path: &str) -> Option<String> {
        fs::read_to_string(self.at(side, path)).ok()
    }

    /// The lines of a conversation held in `folder`, below the root.
    fn said(&self, folder: &str, numbers: std::ops::RangeInclusive<u32>) -> String {
        let cwd = self.root.join(folder);
        numbers
            .map(|number| line(cwd.to_str().unwrap(), number))
            .collect()
    }

    fn clock(&self) -> Clock {
        Clock {
            until: Instant::now() + Duration::from_secs(60),
            is_stopped: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Everything, as at the start of Linux.
    fn bring_all(&self) -> Counts {
        let (nobody, clock) = (HashSet::new(), self.clock());
        let found = survey(&self.places.layout, true).unwrap();
        assert_eq!(found.unread, 0);
        let mut merge = Merge::new(&self.places, Writers::None, &nobody, &clock);
        let settled = merge.copy(found.projects);
        merge.put_away(settled);
        merge.counts
    }

    fn has_more(&self) -> bool {
        !survey(&self.places.layout, true).unwrap().is_empty()
    }
}

fn line(cwd: &str, number: u32) -> String {
    let id = |number: u32| format!("00000000-0000-4000-8000-{number:012}");
    let parent = (number > 1).then(|| id(number - 1));
    let said = json!({"type": "user", "uuid": id(number), "parentUuid": parent, "cwd": cwd});
    format!("{said}\n")
}

fn record(session: &str) -> String {
    format!("{session}.jsonl")
}

#[test]
fn what_the_library_lacks_is_copied_and_the_own_folder_is_put_away() {
    let sides = Sides::new();
    let (own, there) = (sides.said("work/app", 1..=3), sides.said("work/app", 5..=6));
    sides.put("library", &record(ONE), &there);
    sides.put("own", &record(TWO), &own);
    sides.put("own", &format!("{TWO}/subagents/agent-1.jsonl"), "sub\n");
    sides.put("own", &format!("{TWO}/tool-results/1.txt"), "output");
    sides.put("own", "memory/notes.md", "remember");
    sides.put("own", "empty.jsonl", "");
    let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    let file = fs::File::options()
        .write(true)
        .open(sides.at("own", &record(TWO)))
        .unwrap();
    file.set_modified(at).unwrap();
    drop(file);

    let counts = sides.bring_all();
    let expected = Counts {
        copied: 4,
        retired: 1,
        ..Counts::default()
    };
    assert_eq!(counts, expected);
    assert_eq!(counts.outcome(), ConversationMove::Done);
    for side in ["library", "merged"] {
        assert_eq!(sides.read(side, &record(TWO)).unwrap(), own, "{side}");
        for (path, contents) in [
            (format!("{TWO}/subagents/agent-1.jsonl"), "sub\n"),
            (format!("{TWO}/tool-results/1.txt"), "output"),
            ("memory/notes.md".into(), "remember"),
        ] {
            let found = sides.read(side, &path);
            assert_eq!(found.as_deref(), Some(contents), "{side} {path}");
        }
        let dated = fs::metadata(sides.at(side, &record(TWO))).unwrap();
        assert_eq!(dated.modified().unwrap(), at, "{side}");
    }
    assert_eq!(sides.read("library", &record(ONE)).unwrap(), there);
    assert!(!sides.at("library", "empty.jsonl").exists());
    assert!(!sides.at("own", "").exists());
    let left: Vec<_> = fs::read_dir(sides.at("library", ""))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.starts_with('.'))
        .collect();
    assert!(left.is_empty(), "{left:?}");

    // The account started it, and only that one.
    let origins = fs::read_to_string(&sides.places.origin_log).unwrap();
    let origins: Vec<Origin> = origins
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(origins.len(), 1);
    assert_eq!(origins[0].session, TWO);
    assert_eq!(origins[0].project, sides.name());
    assert_eq!(origins[0].account, "account");
    assert!(!sides.has_more());
}

#[test]
fn nothing_the_library_has_is_overwritten() {
    let sides = Sides::new();
    let start = sides.said("work/app", 1..=2);
    let other = line(sides.root.join("work/app").to_str().unwrap(), 9)
        .replace("000000000008", "000000000002");
    let own = format!("{start}{}", sides.said("work/app", 3..=3));
    let there = format!("{start}{other}");
    sides.put("library", &record(ONE), &there);
    sides.put("library", "memory/MEMORY.md", "theirs");
    sides.put("own", &record(ONE), &own);
    sides.put("own", "memory/MEMORY.md", "ours");
    let counts = sides.bring_all();
    assert_eq!((counts.diverged, counts.copied, counts.retired), (2, 0, 1));
    assert_eq!(sides.read("library", &record(ONE)).unwrap(), there);
    assert_eq!(sides.read("library", "memory/MEMORY.md").unwrap(), "theirs");
    assert_eq!(sides.read("merged", &record(ONE)).unwrap(), own);
    assert_eq!(sides.read("merged", "memory/MEMORY.md").unwrap(), "ours");
}

#[test]
fn a_longer_copy_in_the_library_stays_as_it_is() {
    let sides = Sides::new();
    let long = sides.said("work/app", 1..=5);
    sides.put("library", &record(ONE), &long);
    sides.put("own", &record(ONE), &sides.said("work/app", 1..=3));
    let counts = sides.bring_all();
    assert_eq!((counts.present, counts.retired), (1, 1));
    assert_eq!(sides.read("library", &record(ONE)).unwrap(), long);
}

#[test]
fn a_second_time_nothing_in_the_backup_is_touched() {
    let sides = Sides::new();
    sides.put("library", &record(ONE), &sides.said("work/app", 1..=1));
    for (until, name) in [(2, ""), (4, "~2"), (6, "~3")] {
        let own = sides.said("work/app", 1..=until);
        sides.put("own", &record(TWO), &own);
        assert_eq!(sides.bring_all().retired, 1);
        let kept = format!("merged/{}{name}/{}", sides.name(), record(TWO));
        assert_eq!(fs::read_to_string(sides.root.join(kept)).unwrap(), own);
        assert_eq!(sides.read("library", &record(TWO)).unwrap(), own);
    }
    assert_eq!(
        sides.read("merged", &record(TWO)).unwrap(),
        sides.said("work/app", 1..=2)
    );
}

#[test]
fn what_a_copy_that_was_broken_off_left_is_removed() {
    let sides = Sides::new();
    let id = "0123456789abcdef0123456789abcdef";
    let old = format!(".cm-6553f100-{id}.part");
    let kept = [
        part_name(),
        ".cm-6553f100-1.part".into(),
        format!(".cm-{id}.part"),
        format!("cm-6553f100-{id}.part"),
        record("x"),
    ];
    for name in kept.iter().chain([&old]) {
        sides.put("library", name, &sides.said("work/app", 1..=1));
    }
    sides.put("own", &record(ONE), &sides.said("work/app", 1..=2));
    assert_eq!(sides.bring_all().retired, 1);
    assert!(!sides.at("library", &old).exists());
    for name in &kept {
        assert!(sides.at("library", name).exists(), "{name}");
    }
}

/// `work-app` has the same name for Claude Code as `work/app`.
#[test]
fn a_conversation_from_elsewhere_stays_with_the_account() {
    let sides = Sides::new();
    let (inside, outside) = (sides.said("work/app", 1..=2), sides.said("work-app", 1..=2));
    sides.put("library", &record("x"), &inside);
    sides.put("own", &record(ONE), &inside);
    sides.put("own", &format!("{ONE}/tool-results/1.txt"), "output");
    sides.put("own", &record(TWO), &outside);
    sides.put("own", "memory/MEMORY.md", "ours");
    let counts = sides.bring_all();
    assert_eq!((counts.copied, counts.retired), (2, 1));
    assert_eq!(sides.read("library", &record(ONE)).unwrap(), inside);
    assert_eq!(sides.read("library", &record(TWO)), None);
    assert_eq!(sides.read("library", "memory/MEMORY.md"), None);
    assert_eq!(sides.read("own", &record(ONE)), None);
    assert_eq!(sides.read("own", &record(TWO)).unwrap(), outside);
    assert_eq!(sides.read("own", "memory/MEMORY.md").unwrap(), "ours");
    let output = format!("{ONE}/tool-results/1.txt");
    assert_eq!(sides.read("merged", &output).unwrap(), "output");
    assert!(!sides.has_more());
}

#[test]
fn a_folder_of_the_library_that_is_not_the_accounts_is_left_alone() {
    let sides = Sides::new();
    sides.put("library", &record("x"), &sides.said("work-app", 1..=2));
    sides.put("own", &record(ONE), &sides.said("work/app", 1..=2));
    assert!(!sides.has_more());
    assert_eq!(sides.bring_all(), Counts::default());
    assert!(sides.at("own", &record(ONE)).exists());
}

#[test]
fn a_project_the_library_has_none_of_is_made_only_where_the_view_would() {
    let sides = Sides::new();
    let said = sides.said("work/app", 1..=2);
    sides.put("own", &record(ONE), &said);
    assert!(survey(&sides.places.layout, false).unwrap().is_empty());
    // Whose folder it would be cannot be told while there is another of that name.
    let twin = sides.root.join("work-app");
    fs::create_dir(&twin).unwrap();
    assert!(!sides.has_more());
    fs::remove_dir(&twin).unwrap();
    let counts = sides.bring_all();
    assert_eq!((counts.copied, counts.retired), (1, 1));
    assert_eq!(sides.read("library", &record(ONE)).unwrap(), said);
}

#[test]
fn while_linux_writes_there_whole_lines_are_copied_and_nothing_is_put_away() {
    let sides = Sides::new();
    let (first, half) = (sides.said("work/app", 1..=3), "{\"type\":\"us");
    sides.put("library", &record("x"), &sides.said("work/app", 1..=1));
    sides.put("own", &record(ONE), &format!("{first}{half}"));
    sides.put("own", &format!("{ONE}/custom-title.json"), "{}");
    let (in_use, clock) = (HashSet::from([ONE.to_owned()]), sides.clock());
    let found = survey(&sides.places.layout, true).unwrap();
    let mut merge = Merge::new(&sides.places, Writers::All, &in_use, &clock);
    assert!(merge.copy(found.projects).is_empty());
    assert_eq!(sides.read("library", &record(ONE)).unwrap(), first);
    let title = format!("{ONE}/custom-title.json");
    assert_eq!(sides.read("library", &title), None, "it may still change");

    // The view leads to the library now, after one more line was said in the account's own.
    sides.put("own", &record(ONE), &sides.said("work/app", 1..=4));
    let mut there = fs::File::options()
        .append(true)
        .open(sides.at("library", &record(ONE)))
        .unwrap();
    there
        .write_all(sides.said("work/app", 5..=6).as_bytes())
        .unwrap();
    let found = survey(&sides.places.layout, false).unwrap();
    let mut merge = Merge::new(&sides.places, Writers::Shown, &in_use, &clock);
    let settled = merge.copy(found.projects);
    assert_eq!(settled.len(), 1);
    // And a last one while its folder is put away.
    let last = sides.said("work/app", 7..=7);
    let mut own = fs::File::options()
        .append(true)
        .open(sides.at("own", &record(ONE)))
        .unwrap();
    own.write_all(last.as_bytes()).unwrap();
    merge.put_away(settled);
    assert_eq!((merge.counts.waiting, merge.counts.retired), (0, 1));
    let read = sides.read("library", &record(ONE)).unwrap();
    for number in 1..=7 {
        assert!(read.contains(&sides.said("work/app", number..=number)));
    }
    assert!(read.ends_with(&last), "{read}");
    assert_eq!(sides.read("library", &title).unwrap(), "{}");
}

#[test]
fn a_conversation_that_began_since_waits_for_the_next_go() {
    let sides = Sides::new();
    sides.put("library", &record("x"), &sides.said("work/app", 1..=1));
    sides.put("own", &record(ONE), &sides.said("work/app", 1..=2));
    let found = survey(&sides.places.layout, true).unwrap();
    sides.put("own", &record(TWO), &sides.said("work-app", 1..=2));
    let (nobody, clock) = (HashSet::new(), sides.clock());
    let mut merge = Merge::new(&sides.places, Writers::Shown, &nobody, &clock);
    assert!(merge.copy(found.projects).is_empty());
    assert_eq!(merge.counts.outcome(), ConversationMove::Unfinished);
    assert!(sides.at("library", &record(ONE)).exists());
    assert!(!sides.at("library", &record(TWO)).exists());
    assert!(sides.at("own", &record(ONE)).exists());
    // Then it is known where that one started.
    assert_eq!(sides.bring_all().retired, 1);
    assert!(sides.at("own", &record(TWO)).exists());
}

#[test]
fn one_that_begins_as_its_folder_is_put_away_comes_along() {
    let sides = Sides::new();
    // Nothing in the library's says where it is from, so that the view shows the account's own.
    sides.put("library", &record("x"), "{\"type\":\"mode\"}\n");
    sides.put("own", &record(ONE), &sides.said("work/app", 1..=2));
    let (nobody, clock) = (HashSet::new(), sides.clock());
    let mut found = survey(&sides.places.layout, false).unwrap();
    assert!(found.projects.iter().all(|project| project.is_shown));
    let mut merge = Merge::new(&sides.places, Writers::Shown, &nobody, &clock);
    let settled = merge.copy(std::mem::take(&mut found.projects));
    assert_eq!(settled.len(), 1);
    let away = sides.at("merged", &record(TWO));
    let said = sides.said("work/app", 1..=1);
    std::thread::scope(|scope| {
        // By the name Linux still remembers.
        scope.spawn(|| {
            while !away.parent().unwrap().exists() {
                std::thread::sleep(Duration::from_millis(5));
            }
            fs::write(&away, &said).unwrap();
        });
        merge.put_away(settled);
    });
    assert_eq!((merge.counts.waiting, merge.counts.retired), (0, 1));
    assert_eq!(sides.read("library", &record(TWO)).unwrap(), said);
    assert_eq!(sides.read("merged", &record(TWO)).unwrap(), said);
}

/// What Claude Code writes anew has two versions while it is copied: the library's must not be
/// the older one.
#[test]
fn what_is_written_anew_is_taken_once_nobody_writes_there() {
    let sides = Sides::new();
    let notes = "memory/MEMORY.md";
    sides.put("library", &record("x"), "{\"type\":\"mode\"}\n");
    sides.put("own", &record(ONE), &sides.said("work/app", 1..=2));
    sides.put("own", notes, "before");
    let (nobody, clock) = (HashSet::new(), sides.clock());
    let found = survey(&sides.places.layout, false).unwrap();
    let mut merge = Merge::new(&sides.places, Writers::Shown, &nobody, &clock);
    let settled = merge.copy(found.projects);
    assert_eq!(settled.len(), 1);
    assert!(sides.at("library", &record(ONE)).exists());
    assert_eq!(sides.read("library", notes), None);
    sides.put("own", notes, "and since");
    merge.put_away(settled);
    assert_eq!((merge.counts.waiting, merge.counts.retired), (0, 1));
    assert_eq!(sides.read("library", notes).unwrap(), "and since");
}

/// The view goes back to the account's own then.
#[test]
fn a_folder_stays_when_the_librarys_is_hidden_by_now() {
    let sides = Sides::new();
    sides.put("library", &record("x"), &sides.said("work/app", 1..=1));
    sides.put("own", &record(ONE), &sides.said("work/app", 1..=2));
    let (nobody, clock) = (HashSet::new(), sides.clock());
    let found = survey(&sides.places.layout, false).unwrap();
    let mut merge = Merge::new(&sides.places, Writers::Shown, &nobody, &clock);
    let settled = merge.copy(found.projects);
    assert_eq!(settled.len(), 1);
    sides.put("library", &record(TWO), &sides.said("work-app", 1..=2));
    merge.put_away(settled);
    assert_eq!((merge.counts.retired, merge.counts.failed), (0, 1));
    assert!(sides.at("own", &record(ONE)).exists());
    assert!(!sides.at("merged", "").exists());
}

#[test]
fn a_folder_goes_back_when_not_all_of_it_can_come_along() {
    let sides = Sides::new();
    sides.put("library", &record("x"), "{\"type\":\"mode\"}\n");
    let said = sides.said("work/app", 1..=2);
    sides.put("own", &record(ONE), &said);
    let (nobody, clock) = (HashSet::new(), sides.clock());
    let found = survey(&sides.places.layout, false).unwrap();
    let mut merge = Merge::new(&sides.places, Writers::Shown, &nobody, &clock);
    let settled = merge.copy(found.projects);
    let away = sides.at("merged", &record(TWO));
    let elsewhere = sides.said("work-app", 1..=1);
    std::thread::scope(|scope| {
        // One from elsewhere begins there at the last moment.
        scope.spawn(|| {
            while !away.parent().unwrap().exists() {
                std::thread::sleep(Duration::from_millis(5));
            }
            fs::write(&away, &elsewhere).unwrap();
        });
        merge.put_away(settled);
    });
    assert_eq!(merge.counts.retired, 0);
    assert_eq!(merge.counts.outcome(), ConversationMove::Unfinished);
    assert_eq!(sides.read("own", &record(ONE)).unwrap(), said);
    assert_eq!(sides.read("own", &record(TWO)).unwrap(), elsewhere);
    assert!(!sides.at("merged", "").exists());
    assert_eq!(sides.read("library", &record(TWO)), None);
}

/// The same where only some conversations of a folder go to the library.
#[cfg(unix)]
#[test]
fn a_conversation_goes_back_when_its_last_line_cannot_come_along() {
    use std::os::unix::fs::PermissionsExt as _;

    let sides = Sides::new();
    sides.put("library", &record("x"), &sides.said("work/app", 1..=1));
    sides.put("own", &record(ONE), &sides.said("work/app", 1..=2));
    let output = format!("{ONE}/tool-results/1.txt");
    sides.put("own", &output, "output");
    sides.put("own", &record(TWO), &sides.said("work-app", 1..=2));
    let (nobody, clock) = (HashSet::new(), sides.clock());
    let found = survey(&sides.places.layout, false).unwrap();
    let mut merge = Merge::new(&sides.places, Writers::Shown, &nobody, &clock);
    let settled = merge.copy(found.projects);
    assert_eq!(settled.len(), 1);
    let there = sides.at("library", &record(ONE));
    fs::set_permissions(&there, fs::Permissions::from_mode(0o400)).unwrap();
    if fs::File::options().append(true).open(&there).is_ok() {
        // Root writes everywhere.
        return;
    }
    let away = sides.at("merged", &record(ONE));
    let last = sides.said("work/app", 3..=3);
    let mut own = fs::File::options()
        .append(true)
        .open(sides.at("own", &record(ONE)))
        .unwrap();
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !away.exists() {
                std::thread::sleep(Duration::from_millis(5));
            }
            own.write_all(last.as_bytes()).unwrap();
        });
        merge.put_away(settled);
    });
    assert_eq!(merge.counts.retired, 0);
    assert_eq!(merge.counts.outcome(), ConversationMove::Unfinished);
    let said = sides.said("work/app", 1..=3);
    assert_eq!(sides.read("own", &record(ONE)).unwrap(), said);
    assert_eq!(sides.read("own", &output).unwrap(), "output");
    assert!(!away.exists());

    // Once it can, nothing is missing.
    fs::set_permissions(&there, fs::Permissions::from_mode(0o600)).unwrap();
    let counts = sides.bring_all();
    assert_eq!((counts.retired, counts.waiting), (1, 0));
    assert_eq!(sides.read("library", &record(ONE)).unwrap(), said);
    assert!(sides.at("own", &record(TWO)).exists());
}

/// Where a disk has no hard links others see the file from its first line on.
#[test]
fn a_line_written_into_a_file_while_it_is_copied_stays() {
    let sides = Sides::new();
    let said: String = (0..40_000)
        .map(|at| format!("{at} {}\n", "x".repeat(400)))
        .collect();
    sides.put("own", &record(ONE), &said);
    sides.put("library", &record(TWO), "");
    let source = fs::File::open(sides.at("own", &record(ONE))).unwrap();
    let library = Folder::open(&sides.at("library", "")).unwrap().unwrap();
    let there = sides.at("library", &record(ONE));
    let is_over = AtomicBool::new(false);
    let (is_alone, written) = std::thread::scope(|scope| {
        let writer = scope.spawn(|| {
            let mut written = 0;
            while !is_over.load(Ordering::SeqCst) {
                let Ok(mut file) = fs::File::options().append(true).open(&there) else {
                    continue;
                };
                file.write_all(b"another\n").unwrap();
                written += 1;
                std::thread::sleep(Duration::from_millis(1));
            }
            written
        });
        let length = said.len() as u64;
        let filled = library.fill_in_place(&record(ONE), &source, length, SystemTime::now());
        is_over.store(true, Ordering::SeqCst);
        (filled.unwrap(), writer.join().unwrap())
    });
    let read = sides.read("library", &record(ONE)).unwrap();
    let (others, ours): (Vec<&str>, Vec<&str>) = read.lines().partition(|line| *line == "another");
    assert_eq!(ours, said.lines().collect::<Vec<_>>());
    assert_eq!(others.len(), written);
    assert!(!is_alone || others.is_empty() || read.ends_with("another\n"));
}

#[test]
fn out_of_time_what_is_left_waits() {
    let sides = Sides::new();
    sides.put("library", &record("x"), &sides.said("work/app", 1..=1));
    sides.put("own", &record(ONE), &sides.said("work/app", 1..=2));
    let (nobody, clock) = (HashSet::new(), sides.clock());
    clock.is_stopped.store(true, Ordering::Relaxed);
    let found = survey(&sides.places.layout, true).unwrap();
    let mut merge = Merge::new(&sides.places, Writers::None, &nobody, &clock);
    assert!(merge.copy(found.projects).is_empty());
    assert_eq!(merge.counts.outcome(), ConversationMove::Unfinished);
    assert!(!sides.at("library", &record(ONE)).exists());

    // Nor is a folder put away of which everything was copied in time.
    let clock = sides.clock();
    let found = survey(&sides.places.layout, true).unwrap();
    let mut merge = Merge::new(&sides.places, Writers::None, &nobody, &clock);
    let settled = merge.copy(found.projects);
    assert_eq!(settled.len(), 1);
    clock.is_stopped.store(true, Ordering::Relaxed);
    merge.put_away(settled);
    assert_eq!((merge.counts.retired, merge.counts.waiting), (0, 0));
    assert!(sides.at("own", &record(ONE)).exists());
    let counts = sides.bring_all();
    assert_eq!((counts.present, counts.retired), (1, 1));
}

#[test]
fn folders_are_looked_into_again_once_one_has_changed() {
    let sides = Sides::new();
    let mut known = Known::default();
    let mut is_new = || has_changed(&sides.places.layout, &mut known);
    sides.put("own", &record(ONE), "x\n");
    assert!(!is_new(), "the library has none by that name");
    sides.put("library", &record(TWO), "x\n");
    assert!(is_new());
    assert!(!is_new());
    sides.put("library", &record(ONE), "x\n");
    assert!(is_new());
    assert!(!is_new());
}

#[cfg(unix)]
#[test]
fn links_are_not_followed_on_either_side() {
    use std::os::unix::fs::symlink;

    let sides = Sides::new();
    let secret = sides.root.join("secret");
    fs::write(&secret, sides.said("work/app", 1..=2)).unwrap();
    sides.put("library", &record("x"), &sides.said("work/app", 1..=1));
    sides.put("own", &record(ONE), &sides.said("work/app", 1..=4));
    symlink(&secret, sides.at("own", &record(TWO))).unwrap();
    symlink(&sides.root, sides.at("own", "memory")).unwrap();
    symlink(&secret, sides.at("library", &record(ONE))).unwrap();
    let counts = sides.bring_all();
    assert_eq!((counts.copied, counts.failed, counts.waiting), (0, 1, 1));
    assert_eq!(
        fs::read_to_string(&secret).unwrap(),
        sides.said("work/app", 1..=2),
        "nothing is written through a link"
    );
    assert!(!sides.at("library", &record(TWO)).exists());
    assert!(!sides.at("library", "memory").exists());
    assert!(sides.at("own", &record(ONE)).exists());

    // Nor is a whole folder that is one.
    let other = Sides::new();
    other.put("library", &record("x"), &other.said("work/app", 1..=1));
    symlink(
        sides.at("own", ""),
        other.root.join("own").join(other.name()),
    )
    .unwrap();
    assert!(!other.has_more());
}

#[cfg(unix)]
#[test]
fn what_cannot_be_read_does_not_hold_up_the_others() {
    use std::os::unix::fs::PermissionsExt as _;

    let sides = Sides::new();
    sides.put("library", &record("x"), &sides.said("work/app", 1..=1));
    sides.put("own", &record(ONE), &sides.said("work/app", 1..=2));
    sides.put("own", &record(TWO), &sides.said("work/app", 1..=2));
    let locked = sides.at("own", &record(TWO));
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read(&locked).is_ok() {
        // Root reads everything.
        return;
    }
    let counts = sides.bring_all();
    assert!(sides.at("library", &record(ONE)).exists());
    assert_eq!(counts.outcome(), ConversationMove::Done);
    assert!(sides.at("own", &record(TWO)).exists() || sides.at("merged", &record(TWO)).exists());
}
