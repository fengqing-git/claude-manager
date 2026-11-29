//! A helper's Linux for tests: git answers from a script, and each `claude` run handed to
//! the test to play.
#![cfg(unix)]

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use cm_model::InstanceId;
use cm_proto::{ExitStatus, InstanceState, NoticeCode, Program};
use futures::future::BoxFuture;
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use super::linux::{FolderShare, Linux, Process};
use crate::runtime::{SessionInput, SessionOutput};

#[path = "testing_gate.rs"]
mod gate;

pub(crate) const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

/// This computer for tests: agents get a plain `PATH`, the home folder is `root/home`, and
/// programs are recorded in `root/pids`.
pub(crate) fn computer(root: &std::path::Path) -> Arc<super::Computer> {
    let (home, pids) = (root.join("home"), root.join("pids"));
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&pids).unwrap();
    super::Computer::fixed(
        vec![
            ("PATH".to_owned(), "/usr/bin:/bin".to_owned()),
            ("HOME".to_owned(), home.display().to_string()),
        ],
        pids,
        home,
        // A stand-in for `cm`: only its path ends up in an agent's arguments.
        Some(root.join("cm")),
    )
}

/// One `claude` run, for the test to play.
pub(crate) struct FakeClaude {
    pub(crate) account: InstanceId,
    pub(crate) args: Vec<String>,
    pub(crate) cwd: PathBuf,
    pub(crate) env: Vec<(String, String)>,
    pub(crate) input: mpsc::Receiver<SessionInput>,
    pub(crate) output: mpsc::Sender<SessionOutput>,
    pub(crate) terminate: CancellationToken,
    /// Fire to say the account stopped under the run.
    pub(crate) ending: Option<oneshot::Sender<NoticeCode>>,
    /// Bytes written to stdin and not read yet.
    pub(crate) pending_input: Vec<u8>,
    /// The run's `task` server, as its MCP configuration names it.
    pub(crate) tools: Option<String>,
}

impl FakeClaude {
    pub(crate) async fn say(&self, line: Value) {
        let text = format!("{line}\n");
        self.output
            .send(SessionOutput::Stdout(Bytes::from(text)))
            .await
            .unwrap();
    }

    pub(crate) async fn exit(&self, code: i32) {
        let _ = self
            .output
            .send(SessionOutput::Exit(ExitStatus::Code(code)))
            .await;
    }

    /// The words of the next stream-json message written to stdin.
    pub(crate) async fn read_input(&mut self) -> String {
        let message = self.read_message().await.expect("a message on stdin");
        message["message"]["content"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|block| block["text"].as_str())
            .collect::<Vec<_>>()
            .join("")
    }

    /// The next stream-json message written to stdin; `None` once stdin ends.
    pub(crate) async fn read_message(&mut self) -> Option<Value> {
        while !self.pending_input.contains(&b'\n') {
            match self.input.recv().await? {
                SessionInput::Data(bytes) => self.pending_input.extend_from_slice(&bytes),
                SessionInput::Eof => return None,
                _ => {}
            }
        }
        let end = self.pending_input.iter().position(|byte| *byte == b'\n')?;
        let line: Vec<u8> = self.pending_input.drain(..=end).collect();
        Some(serde_json::from_slice(&line).expect("a JSON line"))
    }

    /// Waits until stdin ends; what else arrives before then is dropped.
    pub(crate) async fn input_ends(&mut self) -> bool {
        while let Some(message) = self.input.recv().await {
            if matches!(message, SessionInput::Eof) {
                return true;
            }
        }
        false
    }

    /// The next signal sent to the run.
    pub(crate) async fn signal(&mut self) -> Option<cm_proto::Signal> {
        while let Some(message) = self.input.recv().await {
            if let SessionInput::Signal(signal) = message {
                return Some(signal);
            }
        }
        None
    }

    pub(crate) fn option(&self, name: &str) -> Option<&str> {
        let at = self.args.iter().position(|arg| arg == name)?;
        self.args.get(at + 1).map(String::as_str)
    }
}

pub(crate) struct FakeLinux {
    pub(crate) programs: Mutex<Vec<(InstanceId, Vec<String>, PathBuf)>>,
    pub(crate) prepare_error: Mutex<Option<String>>,
    pub(crate) state: Mutex<InstanceState>,
    /// When the helper's Linux last started; change it to play a restart.
    pub(crate) started: Mutex<Option<jiff::Timestamp>>,
    /// While set, starting the helper waits for one of its permits.
    pub(crate) booting: Mutex<Option<Arc<tokio::sync::Semaphore>>>,
    /// Whether `git worktree add` says each task's first branch already exists.
    pub(crate) is_first_branch_taken: Mutex<bool>,
    /// Whether git in the helper's Linux knows who commits.
    pub(crate) has_git_identity: Mutex<bool>,
    /// Accounts whose Linux does not run.
    pub(crate) stopped: Mutex<Vec<InstanceId>>,
    /// Worktrees `git worktree add` made and `remove` did not remove, as Linux sees them.
    pub(crate) worktrees: Mutex<Vec<String>>,
    /// The branch each of those worktrees has.
    pub(crate) branches: Mutex<std::collections::HashMap<String, String>>,
    /// While set, `git worktree add` holds its worktree locked until it gets a permit, as
    /// git does while it checks files out; one stopped first stays locked.
    pub(crate) worktree_gate: Mutex<Option<Arc<tokio::sync::Semaphore>>>,
    pub(crate) locked: Arc<Mutex<Vec<String>>>,
    /// Programs held at the gate that were killed.
    pub(crate) killed: Arc<std::sync::atomic::AtomicU32>,
    /// Whether `git status` finds nothing to commit.
    pub(crate) is_worktree_clean: Mutex<bool>,
    /// What `git status --porcelain` says instead, with what the line-ending-blind
    /// `git diff --numstat` says.
    pub(crate) worktree_status: Mutex<Option<(String, String)>>,
    /// Whether `git merge-base --is-ancestor` finds the branch merged.
    pub(crate) is_merged: Mutex<bool>,
    /// Claude Code's registrations in the main account's Linux, by process.
    pub(crate) registered: Mutex<Vec<cm_conversations::Registered>>,
    /// What a search of the transcripts finds, and the searches asked for.
    pub(crate) delegations: Mutex<Vec<cm_instance::FoundDelegation>>,
    pub(crate) searches: Mutex<Vec<Vec<String>>>,
    /// What project checks (`sh -lc …`) say, in turn: exit code and output; once these run
    /// out they pass and say nothing.
    pub(crate) checks: Mutex<std::collections::VecDeque<(i32, String)>>,
    /// What `claude -p /usage` prints in each account, and the accounts asked.
    pub(crate) usage: Mutex<std::collections::HashMap<InstanceId, Result<String, String>>>,
    pub(crate) usage_asked: Mutex<Vec<InstanceId>>,
    /// What sharing a task's folder says instead of sharing it, and the folders shared.
    pub(crate) share_error: Mutex<Option<String>>,
    pub(crate) shares: Mutex<Vec<FolderShare>>,
    /// Accounts whose Claude Code sign-in ended, and those asked to read theirs again.
    pub(crate) sign_in_ended: Mutex<Vec<InstanceId>>,
    pub(crate) sign_in_rechecks: Mutex<Vec<InstanceId>>,
    /// The MCP connections each account holds open.
    pub(crate) connections: Mutex<std::collections::HashMap<InstanceId, usize>>,
    /// What each account's Linux says it has left, and the accounts asked.
    pub(crate) capacities:
        Mutex<std::collections::HashMap<InstanceId, super::linux::LinuxCapacity>>,
    pub(crate) capacity_reads: Mutex<Vec<InstanceId>>,
    /// What `git status` says of a worktree's files set aside, when not what it says in place.
    pub(crate) aside_status: Mutex<Option<String>>,
    /// Whether putting a worktree's files back fails as if Linux stopped under it.
    pub(crate) is_put_back_refused: Mutex<bool>,
    /// What stays in a worktree once its files were set aside, as if written meanwhile.
    pub(crate) left_after_aside: Mutex<Option<String>>,
    claudes: mpsc::UnboundedSender<FakeClaude>,
}

impl FakeLinux {
    pub(crate) fn new() -> (Arc<Self>, mpsc::UnboundedReceiver<FakeClaude>) {
        let (claudes, runs) = mpsc::unbounded_channel();
        let linux = Arc::new(Self {
            programs: Mutex::default(),
            prepare_error: Mutex::default(),
            state: Mutex::new(InstanceState::Running),
            started: Mutex::new(Some(jiff::Timestamp::UNIX_EPOCH)),
            booting: Mutex::default(),
            is_first_branch_taken: Mutex::new(false),
            has_git_identity: Mutex::new(false),
            stopped: Mutex::default(),
            worktrees: Mutex::default(),
            branches: Mutex::default(),
            worktree_gate: Mutex::default(),
            locked: Arc::default(),
            killed: Arc::default(),
            is_worktree_clean: Mutex::new(false),
            worktree_status: Mutex::default(),
            is_merged: Mutex::new(false),
            registered: Mutex::default(),
            delegations: Mutex::default(),
            searches: Mutex::default(),
            checks: Mutex::default(),
            usage: Mutex::default(),
            usage_asked: Mutex::default(),
            share_error: Mutex::default(),
            shares: Mutex::default(),
            sign_in_ended: Mutex::default(),
            sign_in_rechecks: Mutex::default(),
            connections: Mutex::default(),
            capacities: Mutex::default(),
            capacity_reads: Mutex::default(),
            aside_status: Mutex::default(),
            is_put_back_refused: Mutex::default(),
            left_after_aside: Mutex::default(),
            claudes,
        });
        (linux, runs)
    }

    /// The git commands run so far, without `git` and the settings it was given for one
    /// command (`-c name=value`).
    pub(crate) fn git(&self) -> Vec<Vec<String>> {
        self.programs
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, argv, _)| argv.first().is_some_and(|program| program != "claude"))
            .map(|(_, argv, _)| without_settings(argv)[1..].to_vec())
            .collect()
    }
}

/// A clean-up's script, run for real on this computer.
fn run_aside(script: &str, paths: &[&str]) -> (i32, String, String) {
    let ran = cm_platform::std_child_output(
        std::process::Command::new("sh")
            .args(["-c", script, "sh"])
            .args(paths),
    );
    match ran {
        Ok(ran) => (
            ran.status.code().unwrap_or(1),
            String::from_utf8_lossy(&ran.stdout).into_owned(),
            String::from_utf8_lossy(&ran.stderr).into_owned(),
        ),
        Err(error) => (127, String::new(), error.to_string()),
    }
}

/// `git -c name=value … <command> …` as `git <command> …`; other programs as they are.
pub(crate) fn without_settings(argv: &[String]) -> Vec<String> {
    let mut plain: Vec<String> = argv.iter().take(1).cloned().collect();
    let mut rest = argv.iter().skip(1).peekable();
    while argv.first().is_some_and(|program| program == "git")
        && rest.peek().is_some_and(|arg| *arg == "-c")
    {
        rest.next();
        rest.next();
    }
    plain.extend(rest.cloned());
    plain
}

impl FakeLinux {
    /// What the scripted git says: exit code, output and errors.
    fn answer(&self, argv: &[String]) -> (i32, String, String) {
        let argv = without_settings(argv);
        let args: Vec<&str> = argv.iter().map(String::as_str).collect();
        let said = |code: i32, text: &str| (code, text.to_owned(), String::new());
        match args.as_slice() {
            ["git", "config", "--get", "user.email"] => {
                if *self.has_git_identity.lock().unwrap() {
                    said(0, "zoe@example.com\n")
                } else {
                    said(1, "")
                }
            }
            [
                "git",
                "worktree",
                "add",
                "--quiet",
                "-b",
                branch,
                worktree,
                _,
            ] if *self.is_first_branch_taken.lock().unwrap()
                && !branch.rsplit('/').next().unwrap_or_default().contains('-') =>
            {
                let _ = worktree;
                (
                    128,
                    String::new(),
                    format!("fatal: a branch named '{branch}' already exists\n"),
                )
            }
            [
                "git",
                "worktree",
                "add",
                "--quiet",
                "-b",
                branch,
                worktree,
                _,
            ] => {
                if self
                    .worktrees
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|known| known == worktree)
                {
                    return (
                        128,
                        String::new(),
                        format!("fatal: '{worktree}' already exists\n"),
                    );
                }
                self.worktrees.lock().unwrap().push((*worktree).to_owned());
                self.branches
                    .lock()
                    .unwrap()
                    .insert((*worktree).to_owned(), (*branch).to_owned());
                // Mac paths: an agent on this computer works in the same folder.
                let _ = std::fs::create_dir_all(worktree);
                said(0, "")
            }
            ["git", "worktree", "list", "--porcelain"] => {
                let listed: String = self
                    .worktrees
                    .lock()
                    .unwrap()
                    .iter()
                    .map(|worktree| {
                        let branches = self.branches.lock().unwrap();
                        let branch = branches.get(worktree).map_or("x", String::as_str);
                        let is_locked = self.locked.lock().unwrap().contains(worktree);
                        let lock = if is_locked {
                            "locked initializing\n"
                        } else {
                            ""
                        };
                        format!("worktree {worktree}\nbranch refs/heads/{branch}\n{lock}\n")
                    })
                    .collect();
                said(0, &listed)
            }
            ["git", "worktree", "remove", .., worktree] => {
                self.worktrees
                    .lock()
                    .unwrap()
                    .retain(|known| known != worktree);
                self.locked
                    .lock()
                    .unwrap()
                    .retain(|known| known != worktree);
                said(0, "")
            }
            ["git", "merge-base", "--is-ancestor", ..] => said(
                if *self.is_merged.lock().unwrap() {
                    0
                } else {
                    1
                },
                "",
            ),
            ["git", "rev-parse", "--verify", .., "nope^{commit}"] => said(1, ""),
            ["git", "rev-parse", "--verify", ..] => {
                said(0, "0123456789abcdef0123456789abcdef01234567\n")
            }
            ["git", "check-ignore", ..] => said(1, ""),
            ["git", "rev-parse", "--git-path", ..] => said(0, ".git/info/exclude\n"),
            ["git", "diff", "--numstat", ..] => said(0, "1\t1\tsrc/a.rs\n-\t-\tlogo.png\n"),
            ["git", "diff", ..] => said(
                0,
                " src/a.rs | 2 +-\n 1 file changed, 1 insertion(+), 1 deletion(-)\n",
            ),
            ["git", "log", ..] => said(0, "abc1234 Fix the test\n"),
            ["git", "--no-optional-locks", "diff", "--numstat", ..] => {
                let status = self.worktree_status.lock().unwrap().clone();
                said(0, &status.map(|(_, numstat)| numstat).unwrap_or_default())
            }
            ["git", "--no-optional-locks", tree, "status", ..]
                if tree.starts_with("--work-tree=") =>
            {
                let aside = self.aside_status.lock().unwrap().clone();
                match aside {
                    Some(status) => said(0, &status),
                    None => self.answer(&[
                        "git".into(),
                        "--no-optional-locks".into(),
                        "status".into(),
                        "--porcelain".into(),
                    ]),
                }
            }
            ["git", "--no-optional-locks", tree, "diff", "--numstat", ..]
                if tree.starts_with("--work-tree=") =>
            {
                let status = self.worktree_status.lock().unwrap().clone();
                said(0, &status.map(|(_, numstat)| numstat).unwrap_or_default())
            }
            ["git", "--no-optional-locks", "status", ..] => {
                if let Some((status, _)) = self.worktree_status.lock().unwrap().clone() {
                    said(0, &status)
                } else if *self.is_worktree_clean.lock().unwrap() {
                    said(0, "")
                } else {
                    said(0, "?? notes.txt\n")
                }
            }
            ["sh", "-c", script] if script.contains("claude-manager-models") => said(
                0,
                concat!(
                    r#"{"type":"control_response","response":{"subtype":"success","request_id":"cm-models","#,
                    r#""response":{"account":{"email":"never@example.invalid"},"models":["#,
                    r#"{"value":"default","displayName":"Default","supportsEffort":true,"supportedEffortLevels":["low","max"]},"#,
                    r#"{"value":"sonnet","displayName":"Sonnet","supportsEffort":true,"supportedEffortLevels":["low"]}]}}}"#,
                    "\n"
                ),
            ),
            // Clean-ups move real files in the test's folders: Mac paths are Linux's here.
            ["sh", "-c", script, "sh", paths @ ..] if script.starts_with("# cm-aside") => {
                if *self.is_put_back_refused.lock().unwrap()
                    && script.starts_with("# cm-aside back")
                {
                    return (2, String::new(), "mv: Linux stopped\n".into());
                }
                if let Some(left) = self.left_after_aside.lock().unwrap().clone()
                    && script.starts_with("# cm-aside left")
                {
                    return (0, left, String::new());
                }
                run_aside(script, paths)
            }
            ["sh", "-lc", _] => {
                let (code, output) = self.checks.lock().unwrap().pop_front().unwrap_or_default();
                said(code, &output)
            }
            _ => said(0, ""),
        }
    }

    fn is_stopped(&self, account: InstanceId) -> bool {
        self.stopped.lock().unwrap().contains(&account)
    }
}

impl Linux for FakeLinux {
    fn prepare(&self, _account: InstanceId) -> BoxFuture<'static, Result<(), String>> {
        let error = self.prepare_error.lock().unwrap().clone();
        let booting = self.booting.lock().unwrap().clone();
        Box::pin(async move {
            if let Some(booting) = booting {
                let _ = booting.acquire().await;
            }
            error.map_or(Ok(()), Err)
        })
    }

    fn open(
        &self,
        account: InstanceId,
        program: Program,
        cwd: PathBuf,
        env: Vec<(String, String)>,
        _origin: String,
        tools: Option<String>,
    ) -> BoxFuture<'static, Result<Process, String>> {
        let (input, inputs) = mpsc::channel(64);
        let (outputs, output) = mpsc::channel(64);
        let terminate = CancellationToken::new();
        let (ending_sender, ending) = oneshot::channel();
        match program {
            Program::Claude { args } => {
                self.programs.lock().unwrap().push((
                    account,
                    std::iter::once("claude".to_owned())
                        .chain(args.clone())
                        .collect(),
                    cwd.clone(),
                ));
                let _ = self.claudes.send(FakeClaude {
                    account,
                    args,
                    cwd,
                    env,
                    input: inputs,
                    output: outputs,
                    terminate: terminate.clone(),
                    ending: Some(ending_sender),
                    pending_input: Vec::new(),
                    tools,
                });
            }
            Program::Shell { argv } => {
                let argv = argv.unwrap_or_default();
                self.programs
                    .lock()
                    .unwrap()
                    .push((account, argv.clone(), cwd));
                if let Some(gate) = self.gated_add(&argv) {
                    self.hold(gate, inputs, outputs, ending_sender);
                    return Box::pin(async move {
                        Ok(Process {
                            input,
                            output,
                            ending: Some(ending),
                            terminate,
                            _keep: Box::new(()),
                        })
                    });
                }
                let (code, said, errors) = self.answer(&argv);
                tokio::spawn(async move {
                    let _keep = (inputs, ending_sender);
                    if !said.is_empty() {
                        let _ = outputs.send(SessionOutput::Stdout(Bytes::from(said))).await;
                    }
                    if !errors.is_empty() {
                        let _ = outputs
                            .send(SessionOutput::Stderr(Bytes::from(errors)))
                            .await;
                    }
                    let _ = outputs
                        .send(SessionOutput::Exit(ExitStatus::Code(code)))
                        .await;
                });
            }
        }
        Box::pin(async move {
            Ok(Process {
                input,
                output,
                ending: Some(ending),
                terminate,
                _keep: Box::new(()),
            })
        })
    }

    fn state(&self, account: InstanceId) -> InstanceState {
        if self.is_stopped(account) {
            return InstanceState::Stopped;
        }
        self.state.lock().unwrap().clone()
    }

    fn is_sign_in_ended(&self, account: InstanceId) -> bool {
        self.sign_in_ended.lock().unwrap().contains(&account)
    }

    fn mcp_connections(&self, account: InstanceId) -> usize {
        self.connections
            .lock()
            .unwrap()
            .get(&account)
            .copied()
            .unwrap_or(0)
    }

    fn recheck_sign_in(&self, account: InstanceId) {
        self.sign_in_rechecks.lock().unwrap().push(account);
    }

    fn running_since(&self, account: InstanceId) -> Option<jiff::Timestamp> {
        if self.is_stopped(account) {
            return None;
        }
        *self.started.lock().unwrap()
    }

    fn open_conversations(
        &self,
        _account: InstanceId,
    ) -> BoxFuture<'static, Vec<cm_conversations::Registered>> {
        let registered = self.registered.lock().unwrap().clone();
        Box::pin(async move { registered })
    }

    fn read_usage(&self, account: InstanceId) -> BoxFuture<'static, Result<Vec<u8>, String>> {
        self.usage_asked.lock().unwrap().push(account);
        let said = self
            .usage
            .lock()
            .unwrap()
            .get(&account)
            .cloned()
            .unwrap_or_else(|| Err("no usage scripted".to_owned()));
        Box::pin(async move { said.map(String::into_bytes) })
    }

    fn find_delegations(
        &self,
        _account: InstanceId,
        jobs: Vec<String>,
        _since_ms: i64,
    ) -> BoxFuture<'static, Result<Vec<cm_instance::FoundDelegation>, String>> {
        self.searches.lock().unwrap().push(jobs);
        let found = self.delegations.lock().unwrap().clone();
        Box::pin(async move { Ok(found) })
    }

    fn shareable(&self, _folder: cm_store::FolderRecord) -> BoxFuture<'static, Result<(), String>> {
        let error = self.share_error.lock().unwrap().clone();
        Box::pin(async move { error.map_or(Ok(()), Err) })
    }

    fn share_folder(&self, share: FolderShare) -> BoxFuture<'static, Result<(), String>> {
        let error = self.share_error.lock().unwrap().clone();
        if error.is_none() {
            self.shares.lock().unwrap().push(share);
        }
        Box::pin(async move { error.map_or(Ok(()), Err) })
    }

    fn read_capacity(
        &self,
        account: InstanceId,
    ) -> BoxFuture<'static, Option<super::linux::LinuxCapacity>> {
        self.capacity_reads.lock().unwrap().push(account);
        let read = self.capacity(account);
        Box::pin(async move { read })
    }

    fn capacity(&self, account: InstanceId) -> Option<super::linux::LinuxCapacity> {
        if self.is_stopped(account) {
            return None;
        }
        self.capacities.lock().unwrap().get(&account).copied()
    }
}
