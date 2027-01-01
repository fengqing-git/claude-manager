//! The account's Linux in miniature, for the tests of agy's scripts: a folder for its root, and a
//! PATH that starts with stand-ins for what this computer does another way.
#![allow(clippy::unwrap_used)]

use std::fs;
use std::io::Write as _;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use crate::codex::install_tests::guest::{MV, SYSTEM_PATH};
use crate::codex::install_tests::package::{place, program};
use crate::store::UserRecord;

/// Names with all that a shell can stumble over.
const ROOT: &str = r"it's a \ [root] *";
const HOME: &str = "/home/zoe's [own] *";

const STAND_INS: [(&str, &str); 6] = [
    (
        "sha512sum",
        "command -v shasum >/dev/null || exec /usr/bin/sha512sum \"$@\"\nexec shasum -a 512 \"$@\"\n",
    ),
    ("mv", MV),
    ("sync", "exit 0\n"),
    ("sleep", "exec /bin/sleep 0.02\n"),
    // The words before the command that is to run.
    ("setpriv", "shift 3\nexec \"$@\"\n"),
    ("timeout", "shift 3\nexec \"$@\"\n"),
];

pub(super) struct Linux {
    directory: tempfile::TempDir,
}

impl Linux {
    pub(super) fn new() -> Self {
        let linux = Self {
            directory: tempfile::tempdir().unwrap(),
        };
        for folder in ["bin", "home", "tmp"] {
            fs::create_dir(linux.folder().join(folder)).unwrap();
        }
        fs::create_dir_all(linux.path(HOME)).unwrap();
        for (name, body) in STAND_INS {
            linux.stand_in(name, body);
        }
        linux
    }

    /// What the stand-ins, the root and what a script says are in.
    pub(super) fn folder(&self) -> &Path {
        self.directory.path()
    }

    pub(super) fn stand_in(&self, name: &str, body: &str) {
        place(&self.folder().join("bin").join(name), &program(body));
    }

    /// Without links on the way, as in Linux.
    pub(super) fn root(&self) -> String {
        let root = self.folder().canonicalize().unwrap().join(ROOT);
        root.into_os_string().into_string().unwrap()
    }

    pub(super) fn path(&self, linux: &str) -> PathBuf {
        Path::new(&self.root()).join(linux.trim_start_matches('/'))
    }

    /// Something in `~/.gemini/antigravity-cli`.
    pub(super) fn records(&self, name: &str) -> PathBuf {
        let folder = self.path(HOME).join(".gemini/antigravity-cli");
        folder.join(name)
    }

    pub(super) fn home(&self) -> PathBuf {
        self.path(HOME)
    }

    pub(super) fn user(&self) -> UserRecord {
        let owner = self.folder().metadata().unwrap();
        UserRecord {
            name: "zoe".into(),
            uid: owner.uid(),
            gid: owner.gid(),
            home: self.home().to_str().unwrap().into(),
        }
    }

    pub(super) fn write(&self, linux: &str, content: &str) {
        put(&self.path(linux), content);
    }

    /// `version` is installed and in use; it tells how it was started.
    pub(super) fn has(&self, version: &str) {
        let tells = "echo \"pid $$\"\nfor word in \"$@\"; do echo \"word $word\"; done\nenv | grep -E '^(AGY|GEMINI|GOOGLE)' | sort\n";
        let releases = self.path("/usr/local/lib/cm/agy");
        place(&releases.join(version).join("agy"), &program(tells));
        let _ = fs::remove_file(releases.join("current"));
        symlink(version, releases.join("current")).unwrap();
    }

    /// The way the app runs `script`, with `input` on its standard input.
    pub(super) fn run(&self, script: &str, input: &str) -> Output {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]);
        self.finish(command, input)
    }

    /// A program of this Linux, as a terminal starts it.
    pub(super) fn start(&self, linux: &str, words: &[&str], more: &[(&str, &str)]) -> Output {
        let mut command = Command::new(self.path(linux));
        command.args(words).envs(more.iter().copied());
        self.finish(command, "")
    }

    fn finish(&self, mut command: Command, input: &str) -> Output {
        let path = format!("{}:{SYSTEM_PATH}", self.folder().join("bin").display());
        command
            .env("PATH", path)
            .env("HOME", self.home())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cm_platform::spawn_std_child(&mut command).unwrap();
        // One that gives up early leaves the rest unread.
        let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
        child.wait_with_output().unwrap()
    }
}

pub(super) fn put(path: &Path, content: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

pub(super) fn said(output: &Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

/// The last it said about why it failed.
pub(super) fn reason(output: &Output) -> String {
    let text = String::from_utf8(output.stderr.clone()).unwrap();
    text.lines().next_back().unwrap_or_default().to_owned()
}

pub(super) fn mode(path: &Path) -> u32 {
    fs::symlink_metadata(path).unwrap().permissions().mode() & 0o7777
}
