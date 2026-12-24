//! A guard over a temporary shared folder, with a home folder of its own so neither the
//! guard nor git ever reads the real user's configuration.

use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cm_gitguard::{Guard, GuardOptions, GuardedFolder, Item, Report};
use cm_platform::folder_events::{RawEvent, Stream};
use jiff::Timestamp;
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
    /// How many reports the guard has made, with any that wait for `reports` to be free.
    reported: Arc<AtomicUsize>,
    /// The global configuration files the guard reads, from `start`.
    pub global_config: Vec<PathBuf>,
    /// When set, git reads its global configuration from this `XDG_CONFIG_HOME` and the
    /// home folder, rather than from the home folder's `.gitconfig` alone.
    pub xdg_config: Option<PathBuf>,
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
            global_config: vec![home.join(".gitconfig")],
            home,
            data,
            guard: None,
            reports: Arc::default(),
            reported: Arc::default(),
            xdg_config: None,
        };
        harness.start();
        harness
    }

    /// Starts a guard over the same data, as after a restart of the background service.
    pub fn start(&mut self) {
        let reports = Arc::clone(&self.reports);
        let reported = Arc::clone(&self.reported);
        let options = GuardOptions {
            data_dir: self.data.join("guard"),
            home: self.home.clone(),
            global_config: self.global_config.clone(),
        };
        let guard = Guard::start(options, move |report| {
            reported.fetch_add(1, Ordering::SeqCst);
            reports.lock().expect("reports").push(report);
        })
        .expect("the guard starts");
        self.guard = Some(guard);
    }

    pub fn guard(&self) -> &Guard {
        self.guard.as_ref().expect("a running guard")
    }

    /// Guards the shared folder with these accounts running, and waits until their Linux may
    /// have it and the guard has checked it.
    pub fn writers(&self, writers: &[&str]) {
        self.guard().set_folders(vec![guarded(&self.root, writers)]);
        self.wait_until_shareable();
        self.settle();
    }

    pub fn settle(&self) {
        assert!(self.guard().settle(SETTLE), "the guard did not settle");
    }

    /// Waits until the system has told of every change made in the shared folder so far. A guard
    /// that watches it only from then on hears of none of them, and finds them in its walk.
    pub fn wait_until_told(&self) {
        let last = self.path("last-change");
        let (tell, told) = channel();
        let wanted = last.clone();
        let handler = move |events: &[RawEvent<'_>]| {
            let is_last = |event: &RawEvent<'_>| event.path == wanted.as_os_str().as_bytes();
            if events.iter().any(is_last) {
                let _ = tell.send(());
            }
        };
        let _stream = Stream::start(&self.root, Duration::ZERO, Box::new(handler))
            .expect("the system watches the folder");
        std::fs::write(&last, "").expect("a written file");
        told.recv_timeout(SETTLE)
            .expect("the system tells of changes");
    }

    /// Waits as the background service does before Linux is given the folders.
    pub fn wait_until_shareable(&self) {
        if let Some(at) = self.guard().sharing_ready_at() {
            std::thread::sleep(at.saturating_duration_since(Instant::now()));
        }
    }

    /// When the epoch of a guarded folder started, from its record on disk.
    pub fn epoch_start(&self, folder: &Path) -> Timestamp {
        let records = std::fs::read_dir(self.data.join("guard/folders")).expect("records");
        for entry in records {
            let path = entry.expect("a record").path();
            if path.extension().is_none_or(|extension| extension != "json") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let record: serde_json::Value = serde_json::from_str(&text).expect("a record");
            if record["path"].as_str() == folder.to_str() {
                let since = record["epoch"]["since"].as_str().expect("an epoch");
                return since.parse().expect("a time");
            }
        }
        panic!("no record of {}", folder.display());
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
            .env("GIT_AUTHOR_NAME", "Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
            .env("GIT_COMMITTER_NAME", "Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
            .env("GIT_TERMINAL_PROMPT", "0");
        match &self.xdg_config {
            Some(xdg) => command.env("XDG_CONFIG_HOME", xdg),
            None => command.env("GIT_CONFIG_GLOBAL", self.home.join(".gitconfig")),
        };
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

    pub fn reported(&self) -> usize {
        self.reported.load(Ordering::SeqCst)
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

/// `path` guarded, with these accounts running.
pub fn guarded(path: &Path, writers: &[&str]) -> GuardedFolder {
    GuardedFolder {
        path: path.to_owned(),
        writers: writers.iter().map(|writer| (*writer).to_owned()).collect(),
    }
}
