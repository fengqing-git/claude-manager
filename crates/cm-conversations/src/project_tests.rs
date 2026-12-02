use std::cell::Cell;
use std::fs::{self, File};
use std::path::PathBuf;

use super::*;
use crate::Folder;
use crate::records::Said;

/// A folder on the disk that counts what is read of it.
struct Counted {
    _guard: tempfile::TempDir,
    path: PathBuf,
    listed: Cell<usize>,
    opened: Cell<usize>,
    /// Fails with this when a record is opened.
    refuses: Cell<Option<io::ErrorKind>>,
}

impl Counted {
    fn new() -> Self {
        let guard = tempfile::tempdir().unwrap();
        Self {
            path: guard.path().canonicalize().unwrap(),
            _guard: guard,
            listed: Cell::new(0),
            opened: Cell::new(0),
            refuses: Cell::new(None),
        }
    }

    fn record(&self, name: &str, cwd: &str) {
        let line = format!("{{\"cwd\":\"{cwd}\"}}\n");
        fs::write(self.path.join(format!("{name}.jsonl")), line).unwrap();
    }

    /// Folders listed and records opened since the last time.
    fn read(&self) -> (usize, usize) {
        (self.listed.take(), self.opened.take())
    }
}

fn stamp(metadata: &fs::Metadata) -> Stamp {
    let nanoseconds = |time: io::Result<SystemTime>| {
        let since = time.unwrap().duration_since(UNIX_EPOCH).unwrap();
        i128::try_from(since.as_nanos()).unwrap()
    };
    Stamp {
        identity: (0, 0),
        length: metadata.len(),
        modified: nanoseconds(metadata.modified()),
        changed: 0,
    }
}

impl Source for Counted {
    fn stamp(&self) -> io::Result<Stamp> {
        Ok(stamp(&fs::metadata(&self.path)?))
    }

    fn records(&self, limit: usize) -> io::Result<Option<Vec<(String, Stamp)>>> {
        self.listed.set(self.listed.get() + 1);
        let records: Vec<_> = fs::read_dir(&self.path)?
            .map(|entry| {
                let entry = entry.unwrap();
                let name = entry.file_name().into_string().unwrap();
                (name, stamp(&entry.metadata().unwrap()))
            })
            .collect();
        Ok((records.len() <= limit).then_some(records))
    }

    fn record(&self, name: &str) -> io::Result<Option<Stamp>> {
        Ok(Some(stamp(&fs::metadata(self.path.join(name))?)))
    }

    fn open(&self, name: &str) -> io::Result<Option<(File, Stamp)>> {
        if let Some(kind) = self.refuses.get() {
            return Err(kind.into());
        }
        self.opened.set(self.opened.get() + 1);
        let file = File::open(self.path.join(name))?;
        let stamp = stamp(&file.metadata()?);
        Ok(Some((file, stamp)))
    }
}

fn rules(path: &str) -> Rules {
    Rules::new(vec![Folder::new(path, path)])
}

struct Judged {
    project: Project,
    source: Counted,
    rules: Rules,
    generation: u64,
}

impl Judged {
    fn new() -> Self {
        Self {
            project: Project::default(),
            source: Counted::new(),
            rules: rules("/x/app"),
            generation: 0,
        }
    }

    fn at(&mut self, now: Instant) -> Verdict {
        let rules = (&self.rules, self.generation);
        self.project
            .verdict(&self.source, rules, (0, "-x-app"), now)
            .unwrap()
    }
}

#[test]
fn only_what_is_new_or_changed_is_read() {
    let mut judged = Judged::new();
    let start = Instant::now();
    judged.source.record("a", "/x/app");
    judged.source.record("b", "/x/app/src");
    assert_eq!(judged.at(start), Verdict::Inside);
    assert_eq!(judged.source.read(), (1, 2));
    assert_eq!(judged.at(start), Verdict::Inside);
    assert_eq!(judged.source.read(), (0, 0), "nothing changed");
    assert_eq!(judged.at(start + RECHECK), Verdict::Inside);
    assert_eq!(judged.source.read(), (1, 0), "looked through after a while");
    judged.source.record("c", "/x/app");
    assert_eq!(judged.at(start + RECHECK), Verdict::Inside);
    assert_eq!(judged.source.read(), (1, 1));
    judged.source.record("a", "/x/app-old");
    assert_eq!(
        judged.at(start + RECHECK * 2),
        if cfg!(target_os = "macos") {
            Verdict::Hidden(Hidden::Unresolved)
        } else {
            Verdict::Hidden(Hidden::Outside)
        }
    );
    assert_eq!(judged.source.read(), (1, 1));
}

#[test]
fn new_rules_judge_again_without_reading_again() {
    let mut judged = Judged::new();
    let start = Instant::now();
    judged.source.record("a", "/x/app");
    assert_eq!(judged.at(start), Verdict::Inside);
    judged.source.read();
    judged.rules = rules("/y");
    judged.generation = 1;
    assert!(matches!(judged.at(start), Verdict::Hidden(_)));
    assert_eq!(judged.source.read(), (1, 0));
}

#[test]
fn a_record_that_says_nothing_yet_is_looked_at_each_time() {
    let mut judged = Judged::new();
    let start = Instant::now();
    judged.source.record("a", "/x/app");
    fs::write(judged.source.path.join("b.jsonl"), b"{}\n").unwrap();
    assert_eq!(judged.at(start), Verdict::Inside);
    judged.source.read();
    assert_eq!(judged.at(start), Verdict::Inside);
    assert_eq!(judged.source.read(), (0, 0));
    judged.source.record("b", "/x/app/../app-old");
    assert!(matches!(judged.at(start), Verdict::Hidden(_)));
    assert_eq!(judged.source.read(), (1, 1));
}

#[test]
fn what_is_not_read_hides_the_folder() {
    let mut judged = Judged::new();
    let start = Instant::now();
    judged.source.record("a", "/x/app");
    assert_eq!(judged.at(start), Verdict::Inside);
    judged.source.record("b", "/x/app");
    judged
        .source
        .refuses
        .set(Some(io::ErrorKind::PermissionDenied));
    assert_eq!(judged.at(start), Verdict::Hidden(Hidden::Unread));
    // A moment's failure decides nothing, and a changed record keeps its word meanwhile.
    judged.source.refuses.set(Some(io::ErrorKind::Other));
    judged.source.record("c", "/x/app");
    let rules_now = (&judged.rules, 0);
    let failed = judged
        .project
        .verdict(&judged.source, rules_now, (0, "-x-app"), start);
    assert_eq!(failed.unwrap_err().kind(), io::ErrorKind::Other);
    judged.source.refuses.set(None);
    assert_eq!(judged.at(start), Verdict::Inside);
    judged.source.refuses.set(Some(io::ErrorKind::Other));
    judged.source.record("a", "/x/app/src");
    assert_eq!(judged.at(start + RECHECK), Verdict::Inside);
}

#[test]
fn too_many_records_hide_the_folder() {
    let said = Said::default();
    assert!(!said.is_complete);
    let rules = rules("/x/app");
    let verdict = Judge::new(&rules).project(0, "-x-app", &said);
    assert_eq!(verdict, Verdict::Hidden(Hidden::Unread));
}

#[test]
fn without_a_word_the_code_has_to_tell() {
    let disk = tempfile::tempdir().unwrap();
    let base = disk.path().canonicalize().unwrap();
    fs::create_dir_all(base.join("app/src")).unwrap();
    let shared = base.join("app").to_str().unwrap().to_owned();
    let rules = rules(&shared);
    let judge = Judge::new(&rules);
    let code = |at: &str| crate::project_key(base.join(at).to_str().unwrap());
    let quiet = Said {
        is_complete: true,
        ..Said::default()
    };
    assert_eq!(judge.project(0, &code("app/src"), &quiet), Verdict::Unsaid);
    assert_eq!(
        judge.project(0, &code("app/gone"), &quiet),
        Verdict::Hidden(Hidden::Unproven)
    );
    // One that says nothing in what was read of it has to be told as well.
    let mut half = quiet.clone();
    half.cwds.insert(shared.as_str().into());
    assert_eq!(judge.project(0, &code("app/gone"), &half), Verdict::Inside);
    half.has_unsaid = true;
    assert_eq!(judge.project(0, &code("app/src"), &half), Verdict::Inside);
    assert_eq!(
        judge.project(0, &code("app/gone"), &half),
        Verdict::Hidden(Hidden::Unproven)
    );
    assert!(!judge.is_told_by_code(1, &code("app/src")));
}

#[test]
fn what_an_account_may_write_there_is_bounded_in_memory_and_in_looks() {
    let mut judged = Judged::new();
    let start = Instant::now();
    let long = format!("/x/app/{}", "y".repeat(crate::MAX_CWD));
    judged.source.record("a", &long);
    assert_eq!(judged.at(start), Verdict::Hidden(Hidden::Outside));
    let many = Said {
        cwds: (0..300).map(|n| format!("/z/{n}").into()).collect(),
        is_complete: true,
        has_unsaid: false,
    };
    let verdict = Judge::new(&judged.rules).project(0, "-x-app", &many);
    assert_eq!(verdict, Verdict::Hidden(Hidden::Unread));
    let inside = Said {
        cwds: (0..300).map(|n| format!("/x/app/{n}").into()).collect(),
        ..many
    };
    let verdict = Judge::new(&judged.rules).project(0, "-x-app", &inside);
    assert_eq!(verdict, Verdict::Inside);
}
