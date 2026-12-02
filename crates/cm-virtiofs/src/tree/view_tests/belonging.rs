//! Which library folders the records in them make an account's, with real folders, links and
//! disks that come and go.

use std::os::unix::fs::symlink;
use std::time::Instant;

use cm_conversations::{RECHECK, project_key};

use super::super::view::View;
use super::*;

struct Disk {
    fixture: Fixture,
    view: View,
    library: fs::File,
}

impl Disk {
    /// `work/app` is shared; `work/app-old` is its sibling.
    fn new() -> Self {
        let fixture = Fixture::new(&[]);
        for folder in ["work/app/src", "work/app-old"] {
            fs::create_dir_all(fixture.base.join(folder)).expect("mkdir");
        }
        let share = view_share(&fixture.base, "library", &[&path(&fixture, "work/app")]);
        let view = View::new(share.conversations.as_ref().expect("a view"));
        fixture.tree.replace(vec![share]).expect("replace");
        let library = fs::File::open(fixture.base.join("library")).expect("library");
        Self {
            fixture,
            view,
            library,
        }
    }

    fn path(&self, at: &str) -> String {
        path(&self.fixture, at)
    }

    /// The library folder named after `named`, with a conversation started in each of `cwds`.
    fn project(&self, named: &str, cwds: &[&str]) -> String {
        let project = project_key(&self.path(named));
        let folder = self.fixture.library(&project);
        fs::create_dir_all(&folder).expect("mkdir");
        for (index, cwd) in cwds.iter().enumerate() {
            let record = format!("{index}b1c2d3e-4f50-4a6b-8c7d-9e0f1a2b3c4d.jsonl");
            write_record(&folder.join(record), &self.path(cwd));
        }
        project
    }

    fn belongs(&self, project: &str, at: Instant) -> bool {
        self.view
            .verdict_at(&self.library, project, 0, at)
            .expect("a verdict")
            .is_shown(|| false)
    }

    fn is_shown(&self, project: &str) -> bool {
        self.fixture.lookup(self.fixture.root, project).is_ok()
    }
}

fn path(fixture: &Fixture, at: &str) -> String {
    let path = fixture.base.join(at);
    path.to_str().expect("a plain path").to_owned()
}

#[test]
fn a_conversation_started_through_a_link_is_shown() {
    let disk = Disk::new();
    symlink(disk.path("work"), disk.fixture.base.join("link")).expect("symlink");
    let whole = disk.project("work/app", &["link/app"]);
    let part = disk.project("work/app/src", &["work/app/src", "link/app/src"]);
    assert!(disk.is_shown(&whole) && disk.is_shown(&part));
    let mut listed = disk.fixture.list(disk.fixture.root);
    listed.sort();
    assert_eq!(listed, [whole, part]);
}

#[test]
fn a_link_that_leads_elsewhere_shows_nothing() {
    let disk = Disk::new();
    let base = &disk.fixture.base;
    fs::create_dir(base.join("secret")).expect("mkdir");
    symlink(disk.path("secret"), base.join("work/app-new")).expect("symlink");
    symlink(disk.path("secret"), base.join("work/app/out")).expect("symlink");
    symlink(disk.path("work/app"), base.join("link")).expect("symlink");
    let hidden = [
        disk.project("work/app-new", &["work/app-new"]),
        disk.project("work/app-old", &["work/app-old"]),
        disk.project("work/app/x", &["link/out"]),
        disk.project("work/app/y", &["work/app/../../secret"]),
        disk.project("work/app/z", &["work/app", "secret"]),
    ];
    for project in &hidden {
        assert!(!disk.is_shown(project), "{project}");
    }
    assert!(disk.fixture.list(disk.fixture.root).is_empty());
    // Written inside the shared folder, as before links were followed.
    assert!(disk.is_shown(&disk.project("work/app/out", &["work/app/out"])));
}

#[test]
fn a_folder_on_a_disk_that_is_away_is_looked_for_again() {
    let disk = Disk::new();
    let project = disk.project("work/app", &["volume/app"]);
    let start = Instant::now();
    assert!(!disk.belongs(&project, start));
    symlink(disk.path("work"), disk.fixture.base.join("volume")).expect("symlink");
    assert!(
        !disk.belongs(&project, start + RECHECK / 2),
        "not each time"
    );
    assert!(disk.belongs(&project, start + RECHECK));
    // And the other way: a link is not trusted for longer than it stays as it is.
    fs::remove_file(disk.fixture.base.join("volume")).expect("remove");
    fs::create_dir_all(disk.fixture.base.join("volume/app")).expect("mkdir");
    assert!(disk.belongs(&project, start + RECHECK + RECHECK / 2));
    assert!(!disk.belongs(&project, start + RECHECK * 2));
}

#[test]
fn an_answer_stands_for_the_folder_as_it_was() {
    let disk = Disk::new();
    let inside = disk.project("work/app", &["work/app"]);
    let mixed = disk.project("work/app/src", &["work/app/src", "work/app-old"]);
    let start = Instant::now();
    assert!(disk.belongs(&inside, start) && !disk.belongs(&mixed, start));
    let odd = disk.fixture.library(&format!(
        "{mixed}/1b1c2d3e-4f50-4a6b-8c7d-9e0f1a2b3c4d.jsonl"
    ));
    fs::remove_file(odd).expect("remove");
    assert!(disk.belongs(&mixed, start));
    disk.project("work/app", &["work/app", "work/app-old"]);
    assert!(!disk.belongs(&inside, start));
    fs::remove_dir_all(disk.fixture.library(&inside)).expect("remove");
    assert_eq!(
        disk.view.verdict_at(&disk.library, &inside, 0, start),
        Err(Errno::ENOENT)
    );
}

/// Rewriting a record in place leaves the folder as it is.
#[test]
fn a_record_written_anew_shows_after_a_while() {
    let disk = Disk::new();
    let project = disk.project("work/app", &["work/app"]);
    let start = Instant::now();
    assert!(disk.belongs(&project, start));
    disk.project("work/app", &["work/app-old"]);
    assert!(
        !disk.belongs(&project, start + RECHECK),
        "a record is read again"
    );
}

#[test]
fn a_folder_is_judged_by_its_first_record_however_late_it_comes() {
    let disk = Disk::new();
    let project = disk.project("work/app/src", &[]);
    let start = Instant::now();
    assert!(disk.belongs(&project, start));
    disk.project("work/app/src", &["work/app-src"]);
    assert!(!disk.belongs(&project, start));
}

/// While the library's could not be told to be the account's, its conversations went to its own
/// folder; they stay where they are seen.
#[test]
fn a_folder_known_by_a_link_never_hides_the_accounts_own() {
    let disk = Disk::new();
    let base = &disk.fixture.base;
    symlink(disk.path("work"), base.join("link")).expect("symlink");
    let linked = disk.project("work/app", &["link/app"]);
    let written = disk.project("work/app/src", &["work/app/src"]);
    for project in [&linked, &written] {
        fs::create_dir(disk.fixture.own(project)).expect("mkdir");
        fs::write(disk.fixture.own(&format!("{project}/mine")), b"x").expect("write");
    }
    let record = "0b1c2d3e-4f50-4a6b-8c7d-9e0f1a2b3c4d.jsonl";
    let listed = |project: &str| {
        let node = disk.fixture.lookup(disk.fixture.root, project);
        disk.fixture.list(node.expect("shown"))
    };
    assert_eq!(listed(&linked), ["mine"]);
    assert_eq!(listed(&written), [record]);
    let mut names = disk.fixture.list(disk.fixture.root);
    names.sort();
    assert_eq!(names, [linked.clone(), written]);
    fs::remove_dir_all(disk.fixture.own(&linked)).expect("remove");
    assert_eq!(listed(&linked), [record]);
}
