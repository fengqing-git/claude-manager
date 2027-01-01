//! A Linux for git's tests: every program runs on this computer, so git works on real
//! repositories in temporary folders. Each argv is recorded, with its folder.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use bytes::Bytes;
use cm_model::InstanceId;
use cm_proto::{ExitStatus, InstanceState, Program};
use futures::future::BoxFuture;
use tokio::sync::{Semaphore, mpsc};
use tokio_util::sync::CancellationToken;

use crate::runtime::SessionOutput;
use crate::team::linux::{FolderShare, Linux, LinuxCapacity, Process};

/// A Linux with nothing to do.
pub(crate) const IDLE: LinuxCapacity = LinuxCapacity {
    memory_available: 64 << 30,
    memory_total: 64 << 30,
    cpus: 4,
    sessions: 0,
    load: 0,
};

/// Programs that wait to be let go, though they count as run.
struct Gate {
    holds: fn(&[String]) -> bool,
    passes: Arc<Semaphore>,
}

pub(crate) struct LocalLinux {
    ran: Mutex<Vec<(PathBuf, Vec<String>)>>,
    /// Each program holds it until it ended.
    running: Arc<()>,
    gate: Mutex<Option<Gate>>,
    /// What it says of its memory and load.
    pub(crate) capacity: Mutex<Option<LinuxCapacity>>,
    /// The accounts whose Linux has nothing to do, whatever `capacity` says.
    pub(crate) idle: Mutex<Vec<InstanceId>>,
    /// The accounts whose Linux does not run.
    pub(crate) stopped: Mutex<Vec<InstanceId>>,
    /// The accounts' engines, where a test says how they stand.
    pub(crate) engines: Mutex<
        std::collections::HashMap<
            InstanceId,
            (cm_model::ClaudeEngineSetting, cm_proto::ClaudeEngines),
        >,
    >,
    /// The accounts whose seats a test says an organisation monitors.
    pub(crate) monitored: Mutex<Vec<InstanceId>>,
    /// Since when every account's runs.
    pub(crate) ready: Mutex<jiff::Timestamp>,
    pub(crate) scratch: Scratch,
}

/// Conversations' temporary files, as a test says they are.
#[derive(Default)]
pub(crate) struct Scratch {
    /// Each time an account was asked to clear those of some conversations.
    pub(crate) asked: Mutex<Vec<(InstanceId, Vec<String>)>>,
    /// The conversations whose files stay.
    pub(crate) in_use: Mutex<Vec<String>>,
    /// Why nothing can be cleared, if so.
    pub(crate) trouble: Mutex<Option<String>>,
    /// Clearing takes a permit of it, when there is one.
    pub(crate) gate: Mutex<Option<Arc<Semaphore>>>,
}

impl LocalLinux {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            ran: Mutex::default(),
            running: Arc::default(),
            gate: Mutex::default(),
            capacity: Mutex::new(Some(IDLE)),
            idle: Mutex::default(),
            stopped: Mutex::default(),
            engines: Mutex::default(),
            monitored: Mutex::default(),
            ready: Mutex::new(jiff::Timestamp::UNIX_EPOCH),
            scratch: Scratch::default(),
        })
    }

    pub(crate) fn argvs(&self) -> Vec<Vec<String>> {
        let ran = self.ran.lock().unwrap();
        ran.iter().map(|(_, argv)| argv.clone()).collect()
    }

    /// The folders in which the programs `counts` names ran, in order.
    pub(crate) fn folders_of(&self, counts: fn(&[String]) -> bool) -> Vec<PathBuf> {
        let ran = self.ran.lock().unwrap();
        ran.iter()
            .filter(|(_, argv)| counts(argv))
            .map(|(cwd, _)| cwd.clone())
            .collect()
    }

    /// Whether a program has not ended yet.
    pub(crate) fn is_running(&self) -> bool {
        Arc::strong_count(&self.running) > 1
    }

    /// From now on, each program `holds` names goes on only with a permit of these; with any
    /// once they are closed.
    pub(crate) fn hold(&self, holds: fn(&[String]) -> bool) -> Arc<Semaphore> {
        let passes = Arc::new(Semaphore::new(0));
        *self.gate.lock().unwrap() = Some(Gate {
            holds,
            passes: Arc::clone(&passes),
        });
        passes
    }

    fn began(&self, cwd: &Path, argv: &[String]) -> Option<Arc<Semaphore>> {
        self.ran
            .lock()
            .unwrap()
            .push((cwd.to_owned(), argv.to_vec()));
        let gate = self.gate.lock().unwrap();
        let gate = gate.as_ref().filter(|gate| (gate.holds)(argv))?;
        Some(Arc::clone(&gate.passes))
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
        let passes = self.began(&cwd, &argv);
        let running = Arc::clone(&self.running);
        Box::pin(async move {
            if let Some(passes) = passes
                && let Ok(pass) = passes.acquire().await
            {
                pass.forget();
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
                let _running = running;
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
                terminate: CancellationToken::new(),
                _keep: Box::new(keep),
            })
        })
    }

    fn state(&self, account: InstanceId) -> InstanceState {
        if self.stopped.lock().unwrap().contains(&account) {
            InstanceState::Stopped
        } else {
            InstanceState::Running
        }
    }

    fn is_sign_in_ended(&self, _account: InstanceId) -> bool {
        false
    }

    fn is_paid_by_use(&self, account: InstanceId) -> bool {
        let engines = self.engines.lock().unwrap();
        engines
            .get(&account)
            .is_some_and(|(_, engines)| engines.cli.is_api())
    }

    fn is_on_plan(&self, account: InstanceId) -> bool {
        let engines = self.engines.lock().unwrap();
        engines
            .get(&account)
            .is_some_and(|(_, engines)| crate::team::linux::works_with_plan(engines))
    }

    fn is_monitored(&self, account: InstanceId) -> bool {
        self.monitored.lock().unwrap().contains(&account)
    }

    fn engine(
        &self,
        account: InstanceId,
        choice: Option<cm_proto::ClaudeEngine>,
    ) -> Option<crate::engines::standing::Standing> {
        let engines = self.engines.lock().unwrap();
        let (setting, engines) = engines.get(&account)?;
        let mut status = cm_proto::InstanceStatus::stopped(jiff::Timestamp::UNIX_EPOCH);
        status.engines = Some(Box::new(engines.clone()));
        Some(crate::engines::standing::standing(
            &status, *setting, choice,
        ))
    }

    fn mcp_connections(&self, _account: InstanceId) -> usize {
        0
    }

    fn recheck_sign_in(&self, _account: InstanceId) {}

    fn running_since(&self, _account: InstanceId) -> Option<jiff::Timestamp> {
        Some(*self.ready.lock().unwrap())
    }

    fn read_usage(&self, _account: InstanceId) -> BoxFuture<'static, Result<Vec<u8>, String>> {
        Box::pin(async { Err("no usage here".to_owned()) })
    }

    fn clear_scratch(
        &self,
        account: InstanceId,
        sessions: Vec<String>,
        _quiet: std::time::Duration,
    ) -> BoxFuture<'static, Result<cm_instance::ClearedScratch, String>> {
        let in_use = self.scratch.in_use.lock().unwrap().clone();
        let trouble = self.scratch.trouble.lock().unwrap().clone();
        let gate = self.scratch.gate.lock().unwrap().clone();
        let asked = (account, sessions.clone());
        self.scratch.asked.lock().unwrap().push(asked);
        Box::pin(async move {
            if let Some(gate) = gate {
                gate.acquire().await.unwrap().forget();
            }
            if let Some(trouble) = trouble {
                return Err(trouble);
            }
            let mut answer = cm_instance::ClearedScratch::default();
            for session in sessions {
                if in_use.contains(&session) {
                    answer.kept.insert(session, "used".into());
                } else {
                    answer.cleared.insert(session, 4096);
                }
            }
            Ok(answer)
        })
    }

    fn share_folder(&self, _share: FolderShare) -> BoxFuture<'static, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }

    fn read_capacity(&self, account: InstanceId) -> BoxFuture<'static, Option<LinuxCapacity>> {
        let is_idle = self.idle.lock().unwrap().contains(&account);
        let now = if is_idle {
            Some(IDLE)
        } else {
            *self.capacity.lock().unwrap()
        };
        Box::pin(async move { now })
    }
}
