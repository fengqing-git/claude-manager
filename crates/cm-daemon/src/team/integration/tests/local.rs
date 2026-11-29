//! A Linux for the merge queue's tests: every program runs on this computer, so git works on
//! real repositories in temporary folders. Each argv is recorded; one hook may run just before
//! the first compare and swap of a merge, to move the branch behind the queue's back.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use cm_model::InstanceId;
use cm_proto::{ExitStatus, InstanceState, Program};
use futures::future::BoxFuture;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::runtime::SessionOutput;
use crate::team::linux::{FolderShare, Linux, LinuxCapacity, Process};

type Hook = Box<dyn FnOnce() + Send>;

#[derive(Default)]
pub(in crate::team::integration) struct LocalLinux {
    pub(super) argvs: Mutex<Vec<Vec<String>>>,
    /// Runs once, before the first `update-ref` that moves a goal's branch for a merge.
    pub(super) before_merge_moves: Mutex<Option<Hook>>,
}

impl LocalLinux {
    pub(super) fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    pub(super) fn argvs(&self) -> Vec<Vec<String>> {
        self.argvs.lock().unwrap().clone()
    }

    fn hook_for(&self, argv: &[String]) -> Option<Hook> {
        let is_merge_move = argv.iter().any(|arg| arg == "update-ref")
            && argv
                .iter()
                .any(|arg| arg.starts_with("Claude Manager: merge"));
        if is_merge_move {
            self.before_merge_moves.lock().unwrap().take()
        } else {
            None
        }
    }
}

impl Linux for LocalLinux {
    fn prepare(&self, _account: InstanceId) -> BoxFuture<'static, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }

    fn open(
        &self,
        _account: InstanceId,
        program: Program,
        cwd: PathBuf,
        env: Vec<(String, String)>,
        _origin: String,
        _tools: Option<String>,
    ) -> BoxFuture<'static, Result<Process, String>> {
        let Program::Shell { argv: Some(argv) } = program else {
            return Box::pin(async { Err("only programs with arguments run here".to_owned()) });
        };
        self.argvs.lock().unwrap().push(argv.clone());
        let hook = self.hook_for(&argv);
        Box::pin(async move {
            if let Some(hook) = hook {
                hook();
            }
            let mut command = tokio::process::Command::new(&argv[0]);
            command
                .args(&argv[1..])
                .current_dir(&cwd)
                // No identity of the user's: the queue says who commits.
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .envs(env)
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped());
            let child =
                cm_platform::spawn_child(&mut command).map_err(|error| error.to_string())?;
            let (input, keep) = mpsc::channel(4);
            let (sender, output) = mpsc::channel(4);
            tokio::spawn(async move {
                let Ok(done) = child.wait_with_output().await else {
                    return;
                };
                let _ = sender
                    .send(SessionOutput::Stdout(Bytes::from(done.stdout)))
                    .await;
                let _ = sender
                    .send(SessionOutput::Stderr(Bytes::from(done.stderr)))
                    .await;
                let code = done.status.code().unwrap_or(-1);
                let _ = sender
                    .send(SessionOutput::Exit(ExitStatus::Code(code)))
                    .await;
            });
            Ok(Process {
                input,
                output,
                ending: None,
                terminate: CancellationToken::new(),
                _keep: Box::new(keep),
            })
        })
    }

    fn state(&self, _account: InstanceId) -> InstanceState {
        InstanceState::Running
    }

    fn is_sign_in_ended(&self, _account: InstanceId) -> bool {
        false
    }

    fn mcp_connections(&self, _account: InstanceId) -> usize {
        0
    }

    fn recheck_sign_in(&self, _account: InstanceId) {}

    fn running_since(&self, _account: InstanceId) -> Option<jiff::Timestamp> {
        Some(jiff::Timestamp::UNIX_EPOCH)
    }

    fn open_conversations(
        &self,
        _account: InstanceId,
    ) -> BoxFuture<'static, Vec<cm_conversations::Registered>> {
        Box::pin(async { Vec::new() })
    }

    fn read_usage(&self, _account: InstanceId) -> BoxFuture<'static, Result<Vec<u8>, String>> {
        Box::pin(async { Err("no usage here".to_owned()) })
    }

    fn find_delegations(
        &self,
        _account: InstanceId,
        _jobs: Vec<String>,
        _since_ms: i64,
    ) -> BoxFuture<'static, Result<Vec<cm_instance::FoundDelegation>, String>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn shareable(&self, _folder: cm_store::FolderRecord) -> BoxFuture<'static, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }

    fn share_folder(&self, _share: FolderShare) -> BoxFuture<'static, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }

    fn read_capacity(&self, _account: InstanceId) -> BoxFuture<'static, Option<LinuxCapacity>> {
        Box::pin(async { None })
    }

    fn capacity(&self, _account: InstanceId) -> Option<LinuxCapacity> {
        None
    }
}
