//! The account's agy in the fake Linux: what its scripts (`# cm-agy: …`) find there, change and
//! answer. Nothing is downloaded and nothing runs.

use std::collections::BTreeMap;
use std::time::Duration;

use tokio::time::Instant;

use super::fake_codex::variables;
use super::fake_guest::GuestOs;
use super::guest_scripts::{Reply, STEP_DELAY};
use crate::provision::{MARKER_CHECK, MARKER_CHECK_WITHOUT_CLAUDE};

/// The release this app installs.
pub const AGY_VERSION: &str = crate::agy::VERSION;
/// One from before that the app works with as well.
pub const EARLIER_AGY_VERSION: &str = "1.6.2";

/// Before the name of each script; not always on the first line, as `install` is wrapped in
/// another script.
const MARK: &str = "# cm-agy: ";
/// Those that run as the account's user.
const THEIRS: [&str; 5] = ["project", "run", "settings", "sign-in", "sign-out"];
const PACKAGE_BYTES: u64 = 123_000_000;
const SETTINGS: &str = "/home/user/.gemini/antigravity-cli/settings.json";

/// The account's agy: its program, how it is signed in and what is left of a download.
#[derive(Debug, Default)]
pub struct FakeAgy {
    /// The release `/usr/local/lib/cm/agy/current` leads to.
    pub installed: Option<String>,
    /// The file with the person's key, word for word.
    pub key: Option<String>,
    /// agy's own sign-in is there.
    pub has_account: bool,
    /// The sum of the Google project that it keeps.
    pub project: Option<String>,
    /// The person's settings.
    pub settings: serde_json::Map<String, serde_json::Value>,
    /// Why agy cannot read them.
    pub broken_settings: Option<String>,
    /// There are conversations.
    pub has_records: bool,
    /// There is something in agy's folder that nobody knows whose it is.
    pub has_unknown: bool,
    /// `~/.gemini` leads to another folder.
    pub is_folder_linked: bool,
    /// What agy prints for these arguments, one after another with a space between, and how it
    /// ends then.
    pub answers: BTreeMap<String, (u32, String)>,
    /// The arguments of each run so far.
    pub runs: Vec<String>,
    /// The next N times our files cannot be put in place.
    pub file_failures: u32,
    /// The next N installs end before anything arrived, as without a network.
    pub install_failures: u32,
    /// The next N installs after those end with more of the package here than before.
    pub cut_downloads: u32,
    /// Installs find too little room on the disk.
    pub is_disk_full: bool,
    /// The release that comes in does not run here.
    pub is_broken: bool,
    /// How long an install takes, when longer than any other step.
    pub install_time: Duration,
    /// What each removal was told.
    pub removals: Vec<BTreeMap<String, String>>,
    /// How much of the package is there, until an install is through.
    downloaded: u64,
    /// The release that is on its way, and when it is there: it goes on without whoever started it.
    installing: Option<(String, Instant)>,
    /// The boot that `installing` is of.
    boot: usize,
}

impl GuestOs {
    /// agy's scripts so far, by name (`files`, `install`, …).
    pub fn agy_scripts(&self) -> Vec<&str> {
        self.scripts
            .iter()
            .filter_map(|script| Some(parts(script)?.0))
            .collect()
    }
}

/// The name of one of agy's scripts, and what follows that line.
fn parts(script: &str) -> Option<(&str, &str)> {
    script.split_once(MARK)?.1.split_once('\n')
}

/// What the guest answers to `script`, if it is one of agy's.
pub(super) fn answer(os: &mut GuestOs, script: &str, input: &[u8], is_root: bool) -> Option<Reply> {
    let (name, text) = parts(script)?;
    if is_root == THEIRS.contains(&name) {
        let said = format!("fake guest: {MARK}{name} must run as root: {}", !is_root);
        return Some(failure(99, &said));
    }
    // Each boot asks one of the two once, before anything of agy's.
    let boot = os.count(MARKER_CHECK) + os.count(MARKER_CHECK_WITHOUT_CLAUDE);
    let agy = &mut os.agy;
    agy.catch_up(boot);
    let input = String::from_utf8_lossy(input);
    Some(match name {
        "files" => agy.files(),
        "install" => agy.install(variables(text)),
        "stop" => {
            agy.installing = None;
            Reply::ok("stopped\n")
        }
        "key" => agy.keep(&variables(text), &input),
        "settings" => agy.look_at_settings(text, &input),
        "sign-in" => agy.sign_in(),
        "project" => agy.look_at_project(&variables(text)),
        "sign-out" => {
            (agy.has_account, agy.project) = (false, None);
            Reply::ok("")
        }
        "run" => agy.run(text),
        "remove" => agy.remove(variables(text)),
        _ => failure(1, &format!("fake guest: unknown script {MARK}{name}")),
    })
}

impl FakeAgy {
    /// What went by since the last script: Linux started again, or an install came to its end.
    fn catch_up(&mut self, boot: usize) {
        if self.boot != boot {
            self.boot = boot;
            self.installing = None;
        }
        let done = self
            .installing
            .take_if(|(_, done_at)| *done_at <= Instant::now());
        if let Some((version, _)) = done {
            self.downloaded = 0;
            self.installed = Some(version);
        }
    }

    fn look_at_project(&mut self, told: &BTreeMap<String, String>) -> Reply {
        self.project.take_if(|sum| told["was"] == *sum);
        Reply::ok(self.project.clone().unwrap_or_default())
    }

    fn files(&mut self) -> Reply {
        if self.file_failures > 0 {
            self.file_failures -= 1;
            return failure(1, "cannot write /usr/local/libexec/cm/agy");
        }
        match &self.installed {
            Some(version) => Reply::ok(format!("installed {version}\n")),
            None => Reply::ok("missing\n"),
        }
    }

    fn install(&mut self, mut told: BTreeMap<String, String>) -> Reply {
        let Some(version) = told.remove("version") else {
            return failure(99, "fake guest: agy's installer was told no version");
        };
        if self.installing.is_some() {
            return failure(99, "fake guest: an earlier installer of agy still runs");
        }
        if self.installed.as_ref() == Some(&version) {
            return Reply::ok(format!("installed {version}\n"));
        }
        if self.is_disk_full {
            let why = "not enough disk space for agy: it needs 700 MB, 300 MB are free";
            return failure(20, why);
        }
        let before = self.downloaded;
        if self.install_failures > 0 {
            self.install_failures -= 1;
            return Reply {
                stdout: progress(before, before),
                ..failure(
                    1,
                    "curl: (6) Could not resolve host: storage.googleapis.com",
                )
            };
        }
        if self.cut_downloads > 0 {
            self.cut_downloads -= 1;
            self.downloaded += (PACKAGE_BYTES - before) / 4;
            return Reply {
                stdout: progress(before, self.downloaded),
                ..failure(1, "curl: (18) transfer closed with data remaining")
            };
        }
        self.downloaded = PACKAGE_BYTES;
        if self.is_broken {
            return Reply {
                stdout: progress(before, PACKAGE_BYTES),
                ..failure(
                    1,
                    &format!("agy {version} does not run here: it gave no answer"),
                )
            };
        }
        let delay = STEP_DELAY.max(self.install_time);
        let stdout = format!(
            "{}unpacking\ninstalled {version}\n",
            progress(before, PACKAGE_BYTES)
        );
        self.installing = Some((version, Instant::now() + delay));
        Reply {
            delay,
            ..Reply::ok(stdout)
        }
    }

    fn keep(&mut self, told: &BTreeMap<String, String>, input: &str) -> Reply {
        const PROVIDER: &str = "modelProvider";
        let is_kept = told.get("what").is_some_and(|what| what == "keep");
        if !is_kept {
            self.key = None;
        }
        if let Some(why) = &self.broken_settings {
            return failure(78, &format!("agy cannot read {SETTINGS}: {why}"));
        }
        if !is_kept {
            self.settings.remove(PROVIDER);
        } else if input.ends_with("\nend\n") {
            self.key = Some(input.to_owned());
            self.settings.insert(PROVIDER.into(), "gemini".into());
        } else {
            return failure(1, "the key did not arrive whole");
        }
        Reply::ok("")
    }

    fn look_at_settings(&mut self, text: &str, input: &str) -> Reply {
        if let Some(why) = &self.broken_settings {
            return failure(78, &format!("agy cannot read {SETTINGS}: {why}"));
        }
        if text.trim_end().ends_with(" change") {
            let Ok(changes) = serde_json::from_str::<serde_json::Map<_, _>>(input) else {
                return failure(99, "fake guest: a change of agy's settings is not JSON");
            };
            for (name, value) in changes {
                match value {
                    serde_json::Value::Null => self.settings.remove(&name),
                    value => self.settings.insert(name, value),
                };
            }
        }
        Reply::ok("")
    }

    fn sign_in(&self) -> Reply {
        let host = |key: &String| {
            let line = key.lines().find_map(|line| line.strip_prefix("host="));
            line.unwrap_or_default().to_owned()
        };
        let goes_by_key = self
            .settings
            .get("modelProvider")
            .is_some_and(|it| it == "gemini");
        match &self.key {
            Some(key) if goes_by_key => Reply::ok(format!("key {}\n", host(key))),
            None if goes_by_key => Reply::ok("nothing\n"),
            _ if self.has_account => Reply::ok("google\n"),
            _ => Reply::ok("nothing\n"),
        }
    }

    fn run(&mut self, text: &str) -> Reply {
        let words = text.trim_end().split(' ').skip(2);
        let words: Vec<&str> = words.map(|word| word.trim_matches('\'')).collect();
        let words = words.join(" ");
        let (code, stdout) = match self.answers.get(&words) {
            Some(answer) => answer.clone(),
            None => return failure(2, &format!("fake guest: agy {words}")),
        };
        self.runs.push(words);
        Reply {
            stdout,
            ..Reply::code(code)
        }
    }

    fn remove(&mut self, told: BTreeMap<String, String>) -> Reply {
        let deletes_records = told.get("deletes_records").is_some_and(|it| it == "yes");
        self.removals.push(told);
        if self.is_folder_linked && deletes_records {
            let why = "will not delete agy's conversations: their folder leads to another one";
            return failure(3, why);
        }
        self.installed = None;
        self.downloaded = 0;
        self.key = None;
        self.has_account = false;
        self.has_records &= !deletes_records;
        if std::mem::take(&mut self.has_unknown) {
            return Reply::ok("set aside ~/.gemini/removed-antigravity-cli\n");
        }
        Reply::ok("")
    }
}

fn failure(code: u32, why: &str) -> Reply {
    Reply {
        stderr: format!("{why}\n"),
        ..Reply::code(code)
    }
}

/// As the installer says it, every second.
fn progress(from: u64, to: u64) -> String {
    [from, u64::midpoint(from, to), to]
        .map(|received| format!("bytes {received} {PACKAGE_BYTES}\n"))
        .concat()
}
