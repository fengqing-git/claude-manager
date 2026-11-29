//! An account's Linux played with the real programs where it can be: each conversation's bridge
//! is `bridge.py` as the daemon sends it, run by `python3 -I -c` and the daemon's loader in a
//! home of its own, and `claude` is `tests/real_plugin/claude.mjs`, which plays Claude Code around
//! the real `cm` plugin that bridge installs. What they would reach outside is stood in for on
//! their `PATH`: `claude --version` names a version the chat takes, and `sudo` refuses, so the
//! bridge's marketplace step never runs as root. No real `claude`, account or network.
//!
//! Its `/` is a folder of the test's, laid out as Claude Manager lays out an account's Linux at
//! every boot: the build guard's installer (`cm-instance/src/builds/install.py`) runs on it, so
//! whatever that puts among Claude Code's managed settings is what `claude.mjs` reads there.
//!
//! Needs Node.js 22.18 or later (it runs the plugin's TypeScript as it is) and `python3` on the
//! test's `PATH`.

use std::io::Write as _;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;
use tempfile::TempDir;

use crate::setup::Players;
use crate::support::file_until;

/// What the plugin's `hello` says of the CLI, which the chat must take.
const CLI_VERSION: &str = "2.1.330 (Claude Code)";

pub struct RealLinux {
    /// The bridges' home: short, as the path of a Unix socket must be.
    home: TempDir,
    /// How long each of the plugin's hooks may run (`claude.mjs`); 1200 s, as 2.1.330's, without.
    hook_budget_ms: Option<u64>,
    /// How soon a bridge withdraws a card the plugin stopped asking about; 60 s without.
    unwatched_s: Option<u32>,
}

fn workspace(path: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(path)
}

/// Runs the build guard's installer on `root` as an account's boot does, builds on this computer.
fn lay_out(root: &Path, python: &Path) {
    let read = |path: &str| std::fs::read_to_string(workspace(path)).unwrap();
    let request = serde_json::json!({
        "user": "nobody-here",
        "place": "host",
        "host": "macos",
        "files": {
            "guard": read("cm-instance/src/builds/guard.py"),
            "shell": read("cm-instance/src/builds/claude-shell"),
            "table": read("cm-model/src/heavy_command/table.json"),
        },
    });
    // The installer is root's in Linux; here it writes the test's own files under `root`.
    let mut command = std::process::Command::new(python);
    command
        .arg("-I")
        .arg(workspace("cm-instance/src/builds/install.py"))
        .arg(root)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped());
    let mut installer = cm_platform::spawn_std_child(&mut command).unwrap();
    installer
        .stdin
        .take()
        .unwrap()
        .write_all(request.to_string().as_bytes())
        .unwrap();
    let done = installer.wait_with_output().unwrap();
    assert!(done.status.success(), "the installer ran: {done:?}");
}

/// `program` on the test's `PATH`.
fn on_path(program: &str) -> PathBuf {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .map(|folder| folder.join(program))
        .find(|candidate| {
            std::fs::metadata(candidate).is_ok_and(|meta| meta.permissions().mode() & 0o111 != 0)
        })
        .unwrap_or_else(|| panic!("this test runs {program}, which is not on PATH"))
}

fn executable(path: &Path, text: &str) {
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

fn quoted(path: &Path) -> String {
    let text = path.to_str().unwrap();
    assert!(!text.contains('\''), "{text} goes in single quotes");
    format!("'{text}'")
}

impl RealLinux {
    pub fn new() -> Self {
        let home = tempfile::Builder::new()
            .prefix("cm-real-")
            .tempdir_in("/tmp")
            .unwrap();
        let stand_ins = home.path().join("bin");
        std::fs::create_dir(&stand_ins).unwrap();
        executable(
            &stand_ins.join("claude"),
            &format!("#!/bin/sh\necho '{CLI_VERSION}'\n"),
        );
        executable(&stand_ins.join("sudo"), "#!/bin/sh\nexit 1\n");
        let root = home.path().join("root");
        std::fs::create_dir(&root).unwrap();
        lay_out(&root, &on_path("python3"));
        Self {
            home,
            hook_budget_ms: None,
            unwatched_s: None,
        }
    }

    /// Claude Code holds each of the plugin's hooks to `ms`.
    pub fn with_hook_budget(mut self, ms: u64) -> Self {
        self.hook_budget_ms = Some(ms);
        self
    }

    /// A bridge withdraws a card nobody asked about for `seconds`.
    pub fn with_unwatched(mut self, seconds: u32) -> Self {
        self.unwatched_s = Some(seconds);
        self
    }

    /// The account's `/`.
    pub fn root(&self) -> PathBuf {
        self.home.path().join("root")
    }

    /// The players, for `Computer::start_with`.
    pub fn players(&self) -> impl FnOnce(&Path) -> Players + use<> {
        let home = self.home.path().to_owned();
        let budget = self
            .hook_budget_ms
            .map(|ms| format!("export CM_TEST_HOOK_BUDGET_MS={ms}\n"))
            .unwrap_or_default();
        let unwatched = self
            .unwatched_s
            .map(|seconds| format!("CM_BRIDGE_UNWATCHED_S={seconds}"));
        move |ctl| {
            let engine = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/real_plugin/claude.mjs");
            let claude = format!(
                "#!/bin/sh\n{budget}exec {} {} {} {} \"$@\"\n",
                quoted(&on_path("node")),
                quoted(&engine),
                quoted(ctl),
                quoted(&home.join("root"))
            );
            let python = on_path("python3");
            let bridge = Arc::new(move |_host: &str| {
                let mut command = vec![
                    "/usr/bin/env".to_owned(),
                    "-i".to_owned(),
                    format!("HOME={}", home.display()),
                    format!("PATH={}:/usr/bin:/bin", home.join("bin").display()),
                ];
                command.extend(unwatched.clone());
                command.extend([
                    python.to_str().unwrap().to_owned(),
                    "-I".to_owned(),
                    "-c".to_owned(),
                    cm_daemon::testing::BRIDGE_LOADER.to_owned(),
                ]);
                command
            });
            Players { claude, bridge }
        }
    }
}

/// What the `run`th Claude Code did with its tool calls, in order (see `claude.mjs`).
pub fn outcomes(ctl: &Path, run: u32) -> Vec<Value> {
    let text = std::fs::read_to_string(ctl.join(format!("claude-{run}.outcomes.jsonl")))
        .unwrap_or_default();
    text.lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

/// The first outcome of the `run`th Claude Code's calls to `tool`, once there is one.
pub async fn outcome_of(ctl: &Path, run: u32, tool: &str) -> Value {
    let wanted = format!("\"tool\":\"{tool}\"");
    let path = ctl.join(format!("claude-{run}.outcomes.jsonl"));
    file_until(&path, |bytes| {
        String::from_utf8_lossy(bytes).contains(&wanted)
    })
    .await;
    outcomes(ctl, run)
        .into_iter()
        .find(|entry| entry["tool"] == tool)
        .unwrap()
}

/// What went wrong in the `run`th Claude Code, for a failure's message.
pub fn trouble(ctl: &Path, run: u32) -> String {
    std::fs::read_to_string(ctl.join(format!("claude-{run}.log"))).unwrap_or_default()
}

/// What every bridge of the daemon on `data` said, line by line, for a failure's message.
pub fn bridge_lines(data: &Path) -> String {
    let mut said = String::new();
    let chats = data.join("run").join("chats");
    for host in std::fs::read_dir(chats).into_iter().flatten().flatten() {
        for run in std::fs::read_dir(host.path())
            .into_iter()
            .flatten()
            .flatten()
        {
            let text = std::fs::read_to_string(run.path().join("bridge.jsonl")).unwrap_or_default();
            said.push_str(&text);
        }
    }
    said
}
