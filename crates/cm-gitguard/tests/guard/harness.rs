//! A guard over a temporary shared folder, with a home folder of its own so neither the
//! guard nor git ever reads the real user's configuration.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cm_gitguard::{Guard, GuardOptions, GuardedFolder, Item, Report};
use tempfile::TempDir;

pub const GIT: &str = "/usr/bin/git";
const SETTLE: Duration = Duration::from_secs(30);

pub struct Harness {
    _dirs: Vec<TempDir>,
    pub root: PathBuf,
    pub home: PathBuf,
    pub data: PathBuf,
    pub guard: Option<Guard>,
    pub reports: Arc<Mutex<Vec<Report>>>,
}

fn temp() -> (TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("a temporary folder");
    let path = dir.path().canonicalize().expect("a canonical path");
    (dir, path)
}

impl Harness {
    pub fn new() -> Self {
        let (shared, root) = temp();
        let (home_dir, home) = temp();
        let (data_dir, data) = temp();
        let mut harness = Self {
            _dirs: vec![shared, home_dir, data_dir],
            root,
            home,
            data,
            guard: None,
            reports: Arc::default(),
        };
        harness.start();
        harness
    }

    /// Starts a guard over the same data, as after a restart of the background service.
    pub fn start(&mut self) {
        let reports = Arc::clone(&self.reports);
        let options = GuardOptions {
            data_dir: self.data.join("guard"),
            home: self.home.clone(),
            global_config: vec![self.home.join(".gitconfig")],
        };
        let guard = Guard::start(options, move |report| {
            reports.lock().expect("reports").push(report);
        })
        .expect("the guard starts");
        self.guard = Some(guard);
    }

    pub fn guard(&self) -> &Guard {
        self.guard.as_ref().expect("a running guard")
    }

    /// Guards the shared folder with these accounts running, and waits for the checks.
    pub fn writers(&self, writers: &[&str]) {
        self.guard().set_folders(vec![GuardedFolder {
            path: self.root.clone(),
            writers: writers.iter().map(|writer| (*writer).to_owned()).collect(),
        }]);
        self.settle();
    }

    pub fn settle(&self) {
        assert!(self.guard().settle(SETTLE), "the guard did not settle");
    }

    pub fn path(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }

    pub fn write(&self, relative: &str, contents: &str) {
        let path = self.path(relative);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("folders");
        std::fs::write(&path, contents).expect("a written file");
    }

    pub fn append(&self, relative: &str, contents: &str) {
        let path = self.path(relative);
        let mut text = std::fs::read_to_string(&path).expect("an existing file");
        text.push_str(contents);
        std::fs::write(&path, text).expect("a written file");
    }

    pub fn read(&self, relative: &str) -> String {
        std::fs::read_to_string(self.path(relative)).expect("a readable file")
    }

    /// Runs the real git with an empty environment and a home folder of its own.
    pub fn git(&self, dir: &Path, args: &[&str]) -> Output {
        let mut command = Command::new(GIT);
        command
            .args(args)
            .current_dir(dir)
            .env_clear()
            .env("HOME", &self.home)
            .env("PATH", "/usr/bin:/bin")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", self.home.join(".gitconfig"))
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
            .env("GIT_TERMINAL_PROMPT", "0");
        cm_platform::std_child_output(&mut command).expect("git runs")
    }

    /// A repository at `relative` made by the real git.
    pub fn repo(&self, relative: &str) -> PathBuf {
        let path = self.path(relative);
        std::fs::create_dir_all(&path).expect("folders");
        let output = self.git(&path, &["init", "-q", "-b", "main"]);
        assert!(output.status.success(), "{output:?}");
        path
    }

    pub fn taken(&self) -> Vec<Item> {
        self.reports
            .lock()
            .expect("reports")
            .iter()
            .filter_map(|report| match report {
                Report::Taken { item, .. } => Some(item.clone()),
                Report::Failed { .. } => None,
            })
            .collect()
    }

    pub fn failures(&self) -> Vec<Report> {
        self.reports
            .lock()
            .expect("reports")
            .iter()
            .filter(|report| matches!(report, Report::Failed { .. }))
            .cloned()
            .collect()
    }
}

pub fn is_git_available() -> bool {
    Path::new(GIT).exists()
}
