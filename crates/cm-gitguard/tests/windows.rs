//! Windows runtime checks use only private temporary folders and no installed Git.
#![cfg(windows)]
#![allow(clippy::unwrap_used)]
use cm_gitguard::{Guard, GuardOptions, GuardedFolder, Report};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct Fixture {
    _temp: tempfile::TempDir,
    root: PathBuf,
    data: PathBuf,
    home: PathBuf,
    guard: Option<Guard>,
    reports: Arc<Mutex<Vec<Report>>>,
}
impl Drop for Fixture {
    fn drop(&mut self) {
        self.guard.take();
    }
}

impl Fixture {
    fn new() -> Self {
        let temp = tempfile::tempdir().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let root = base.join("shared");
        let data = base.join("private");
        let home = base.join("home");
        for path in [&root, &home] {
            std::fs::create_dir(path).unwrap();
        }
        let mut fixture = Self {
            _temp: temp,
            root,
            data,
            home,
            guard: None,
            reports: Arc::default(),
        };
        fixture.start();
        fixture
    }
    fn start(&mut self) {
        let reports = self.reports.clone();
        self.guard = Some(
            Guard::start(
                GuardOptions {
                    data_dir: self.data.clone(),
                    home: self.home.clone(),
                    global_config: vec![self.home.join(".gitconfig")],
                },
                move |report| reports.lock().unwrap().push(report),
            )
            .unwrap(),
        );
    }
    fn writers(&self, writers: &[&str]) {
        self.guard
            .as_ref()
            .unwrap()
            .set_folders(vec![GuardedFolder {
                path: self.root.clone(),
                writers: writers.iter().map(|name| (*name).to_owned()).collect(),
            }]);
        // As the background service waits before Linux gets a folder new to the guard.
        if let Some(at) = self.guard.as_ref().unwrap().sharing_ready_at() {
            std::thread::sleep(at.saturating_duration_since(Instant::now()));
        }
        self.settle();
    }
    fn settle(&self) {
        assert!(self.guard.as_ref().unwrap().settle(Duration::from_secs(30)));
    }
    fn repo(&self, relative: &str) -> PathBuf {
        let repo = self.root.join(relative);
        let git = repo.join(".git");
        std::fs::create_dir_all(git.join("objects")).unwrap();
        std::fs::create_dir_all(git.join("refs")).unwrap();
        std::fs::create_dir_all(git.join("hooks")).unwrap();
        std::fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::write(
            git.join("config"),
            "[core]\nrepositoryformatversion=0\nbare=false\n",
        )
        .unwrap();
        repo
    }
    fn taken(&self) -> Vec<cm_gitguard::Item> {
        self.reports
            .lock()
            .unwrap()
            .iter()
            .filter_map(|report| match report {
                Report::Taken { item, .. } => Some(item.clone()),
                _ => None,
            })
            .collect()
    }
}
fn write(path: &Path, value: &str) {
    std::fs::write(path, value).unwrap();
}

#[test]
fn actual_windows_notifications_quarantine_config_and_hooks_and_restore() {
    let fixture = Fixture::new();
    let repo = fixture.repo("unicode-專案");
    fixture.writers(&[]);
    fixture.writers(&["account1"]);
    write(&repo.join(".git/config"), "[core]\nsshCommand=untrusted\n");
    write(&repo.join(".git/hooks/pre-commit"), "untrusted hook");
    fixture.settle();
    assert!(
        !std::fs::read_to_string(repo.join(".git/config"))
            .unwrap()
            .contains("untrusted")
    );
    assert!(!repo.join(".git/hooks/pre-commit").exists());
    let taken = fixture.taken();
    assert_eq!(taken.len(), 2);
    for item in taken {
        fixture.guard.as_ref().unwrap().restore(&item.id).unwrap();
    }
    fixture.settle();
    assert_eq!(
        std::fs::read_to_string(repo.join(".git/hooks/pre-commit")).unwrap(),
        "untrusted hook"
    );
    assert!(
        std::fs::read_to_string(repo.join(".git/config"))
            .unwrap()
            .contains("untrusted")
    );
}
#[test]
fn stopped_writer_epoch_is_checked_on_restart_and_user_edits_are_kept() {
    let mut fixture = Fixture::new();
    let repo = fixture.repo("repo");
    fixture.writers(&[]);
    fixture.writers(&["account1"]);
    fixture.guard.take();
    write(&repo.join(".git/config"), "[core]\npager=untrusted\n");
    fixture.start();
    fixture.writers(&[]);
    assert!(
        !std::fs::read_to_string(repo.join(".git/config"))
            .unwrap()
            .contains("untrusted")
    );
    write(&repo.join(".git/config"), "[core]\npager=user-choice\n");
    fixture.settle();
    fixture.writers(&["account1"]);
    fixture.settle();
    assert!(
        std::fs::read_to_string(repo.join(".git/config"))
            .unwrap()
            .contains("user-choice")
    );
}
#[test]
fn root_rename_and_new_repository_do_not_silently_disable_guarding() {
    let fixture = Fixture::new();
    fixture.writers(&["account1"]);
    let moved = fixture.root.with_extension("moved");
    std::fs::rename(&fixture.root, &moved).unwrap();
    std::fs::create_dir(&fixture.root).unwrap();
    let repo = fixture.repo("new");
    write(&repo.join(".git/config"), "[core]\nsshCommand=untrusted\n");
    fixture.settle();
    assert!(
        !std::fs::read_to_string(repo.join(".git/config"))
            .unwrap()
            .contains("untrusted")
    );
}
#[test]
fn linux_worktree_pointers_into_the_folder_stay_and_others_are_moved_away() {
    let fixture = Fixture::new();
    let repo = fixture.repo("repo");
    fixture.writers(&[]);
    fixture.writers(&["account1"]);
    let guest = |path: &Path| cm_model::guest_path(path).unwrap();
    // What `git worktree add` inside Linux writes.
    let admin = repo.join(".git/worktrees/cm-x");
    let tree = repo.join(".claude/worktrees/cm-x");
    std::fs::create_dir_all(&admin).unwrap();
    std::fs::create_dir_all(&tree).unwrap();
    write(&admin.join("HEAD"), "ref: refs/heads/cm/x\n");
    write(&admin.join("commondir"), "../..\n");
    write(
        &admin.join("gitdir"),
        &format!("{}\n", guest(&tree.join(".git"))),
    );
    let pointer = format!("gitdir: {}\n", guest(&admin));
    write(&tree.join(".git"), &pointer);
    let common = repo.join(".git/worktrees/cm-y");
    std::fs::create_dir_all(&common).unwrap();
    write(&common.join("HEAD"), "ref: refs/heads/cm/y\n");
    let common_pointer = format!("{}\n", guest(&repo.join(".git")));
    write(&common.join("commondir"), &common_pointer);

    let admin_guest = guest(&admin);
    let (drive, rest) = admin_guest
        .strip_prefix("/mnt/cm-host/")
        .unwrap()
        .split_at(1);
    let other = if drive == "z" { "y" } else { "z" };
    let outside = [
        format!("/mnt/cm-host/{drive}/Windows/System32"),
        "/home/u/repo/.git".to_owned(),
        format!("/mnt/cm-host/{other}{rest}"),
        format!("/mnt/cm-host/{drive}{drive}{rest}"),
        format!("/mnt/cm-host/{}{rest}", drive.to_ascii_uppercase()),
        format!("{admin_guest}/../cm-x"),
    ];
    let mut moved = Vec::new();
    for (index, target) in outside.iter().enumerate() {
        let dir = fixture.root.join(format!("out-{index}"));
        std::fs::create_dir_all(&dir).unwrap();
        write(&dir.join(".git"), &format!("gitdir: {target}\n"));
        moved.push(dir.join(".git"));
    }
    let stray = repo.join(".git/worktrees/cm-z");
    std::fs::create_dir_all(&stray).unwrap();
    write(&stray.join("HEAD"), "ref: refs/heads/cm/z\n");
    write(&stray.join("commondir"), "/home/u/repo/.git\n");
    moved.push(stray.join("commondir"));
    fixture.settle();

    assert_eq!(std::fs::read_to_string(tree.join(".git")).unwrap(), pointer);
    assert_eq!(
        std::fs::read_to_string(common.join("commondir")).unwrap(),
        common_pointer
    );
    for path in &moved {
        assert!(!path.exists(), "{}", path.display());
    }
    let taken = fixture.taken();
    let mut paths: Vec<_> = taken.iter().map(|item| item.path.clone()).collect();
    paths.sort();
    paths.dedup();
    moved.sort();
    assert_eq!(paths, moved, "{taken:?}");
    assert!(
        taken
            .iter()
            .all(|item| item.kind == cm_gitguard::ItemKind::Link)
    );
}
