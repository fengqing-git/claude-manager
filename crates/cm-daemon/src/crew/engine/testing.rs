//! A bench for the engines: a worktree, fake programs written by a test, and a run followed by
//! what it says.

use std::collections::VecDeque;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use cm_proto::{CrewSpeaker, HostAgentKind, TeamJobItem, TeamMemberRef};
use cm_store::{HostAgentRecord, Store};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use super::host::Host;
use super::{End, Input, Message, Output, RunSpec, Start, ToolsGrant};
use crate::store_handle::StoreHandle;
use crate::team::Computer;

pub(super) const SESSION: &str = "01a1d6aa-a4c0-72a2-b06f-ce07465de3e5";
/// Longer than anything here takes, also on a busy computer.
const PATIENCE: Duration = Duration::from_secs(30);

pub(super) struct Lab {
    pub(super) dir: tempfile::TempDir,
    pub(super) store: StoreHandle,
    pub(super) computer: Arc<Computer>,
}

impl Lab {
    pub(super) fn new() -> Self {
        Self::with(Vec::new())
    }

    /// With more in the environment programs get; `LAB` in a value is the bench's folder.
    pub(super) fn with(more: Vec<(&str, &str)>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut environment = vec![("PATH".to_owned(), "/usr/bin:/bin".to_owned())];
        environment.extend(more.into_iter().map(|(name, value)| {
            let value = value.replace("LAB", &dir.path().display().to_string());
            (name.to_owned(), value)
        }));
        std::fs::create_dir(dir.path().join("worktree")).unwrap();
        let home = dir.path().join("home");
        std::fs::create_dir(&home).unwrap();
        std::fs::create_dir(dir.path().join("pids")).unwrap();
        let computer = Computer::fixed(
            environment,
            dir.path().join("pids"),
            home.clone(),
            Some(dir.path().join("cm")),
        );
        Self {
            store: StoreHandle::new(Store::open_in_memory().unwrap()),
            computer,
            dir,
        }
    }

    pub(super) fn host(&self) -> Host {
        Host::new(self.store.clone(), Arc::clone(&self.computer))
    }

    pub(super) fn worktree(&self) -> PathBuf {
        self.dir.path().join("worktree")
    }

    /// What a fake program wrote as `name`.
    pub(super) fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.dir.path().join(name)).unwrap_or_default()
    }

    /// Waits until a fake program wrote `name`.
    pub(super) async fn wrote(&self, name: &str) -> String {
        let path = self.dir.path().join(name);
        tokio::time::timeout(PATIENCE, async {
            while !path.exists() {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("{name} never appeared"));
        self.read(name)
    }

    /// A shell script; `$LAB` is the bench's folder.
    pub(super) fn shell(&self, name: &str, body: &str) -> PathBuf {
        self.script(
            name,
            &format!("#!/bin/sh\nLAB='{}'\n{body}\n", self.dir.path().display()),
        )
    }

    /// A Python script; `LAB` is the bench's folder.
    pub(super) fn python(&self, name: &str, body: &str) -> PathBuf {
        self.script(
            name,
            &format!(
                "#!/usr/bin/python3 -I\nimport json, os, signal, sys, time\nLAB = {:?}\n{body}\n",
                self.dir.path().display().to_string()
            ),
        )
    }

    fn script(&self, name: &str, text: &str) -> PathBuf {
        let path = self.dir.path().join(name);
        std::fs::write(&path, text).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    /// Registers an agent; its id.
    pub(super) async fn agent(
        &self,
        kind: HostAgentKind,
        program: &Path,
        version: Option<&str>,
    ) -> String {
        self.register(kind, None, program, version).await
    }

    /// Registers an agent of the catalog CLI `cli`; its id.
    pub(super) async fn cli_agent(&self, cli: &str, program: &Path) -> String {
        let kind = HostAgentKind::Cli;
        self.register(kind, Some(cli), program, None).await
    }

    async fn register(
        &self,
        kind: HostAgentKind,
        cli: Option<&str>,
        program: &Path,
        version: Option<&str>,
    ) -> String {
        let id = format!("a{}", uuid::Uuid::new_v4().simple());
        let record = HostAgentRecord {
            id: id.clone(),
            name: id.clone(),
            kind: crate::team::agents::kind_name(kind).into(),
            cli: cli.map(str::to_owned),
            program: program.display().to_string(),
            args: Vec::new(),
            model: None,
            effort: None,
            concurrency: 1,
            version: version.map(str::to_owned),
            created_at: jiff::Timestamp::now(),
            codex_home: None,
        };
        self.store
            .call(move |store| store.add_host_agent(&record))
            .await
            .unwrap();
        id
    }

    pub(super) fn spec(&self, worker: TeamMemberRef, start: Start) -> RunSpec {
        RunSpec {
            engine: None,
            task: "t4k2az".into(),
            goal: "o1a2b3".into(),
            project: "gabc12".into(),
            title: "Fix the login".into(),
            worker,
            worktree: self.worktree(),
            model: None,
            effort: None,
            tier: None,
            instructions: "You are a member.".into(),
            start,
            carried: Vec::new(),
            tools: ToolsGrant {
                token: "k0123456789ab".into(),
            },
            env: vec![("GIT_AUTHOR_NAME".into(), "Fake".into())],
            trusts_folder: false,
        }
    }
}

pub(super) fn fresh(prompt: &str) -> Start {
    Start::Fresh {
        prompt: prompt.into(),
    }
}

pub(super) fn resume(message: Option<Message>) -> Start {
    Start::Resume {
        session: SESSION.into(),
        message,
    }
}

pub(super) fn message(id: &str, text: &str) -> Message {
    Message {
        id: id.into(),
        from: CrewSpeaker::You,
        text: text.into(),
        images: Vec::new(),
    }
}

/// A run under way.
pub(super) struct Running {
    pub(super) input: mpsc::Sender<Input>,
    output: mpsc::Receiver<Output>,
    /// Heard and not asked for yet.
    heard: VecDeque<Output>,
    task: JoinHandle<End>,
}

impl Running {
    pub(super) fn start<F>(
        run: impl FnOnce(mpsc::Receiver<Input>, mpsc::Sender<Output>) -> F,
    ) -> Self
    where
        F: Future<Output = End> + Send + 'static,
    {
        let (input, inputs) = mpsc::channel(16);
        let (outputs, output) = mpsc::channel(64);
        Self {
            input,
            output,
            heard: VecDeque::new(),
            task: tokio::spawn(run(inputs, outputs)),
        }
    }

    pub(super) async fn send(&self, message: Message, interrupt: bool) {
        self.input
            .send(Input::Message { message, interrupt })
            .await
            .unwrap();
    }

    /// The next output that meets `wanted`; those before it are kept for later questions.
    pub(super) async fn until(&mut self, what: &str, wanted: impl Fn(&Output) -> bool) -> Output {
        if let Some(at) = self.heard.iter().position(&wanted) {
            return self.heard.remove(at).unwrap();
        }
        let waiting = async {
            while let Some(output) = self.output.recv().await {
                if wanted(&output) {
                    return Some(output);
                }
                self.heard.push_back(output);
            }
            None
        };
        match tokio::time::timeout(PATIENCE, waiting).await {
            Ok(Some(output)) => output,
            Ok(None) => panic!("the run ended before {what}: {:?}", self.heard),
            Err(_) => panic!("no {what} in time: {:?}", self.heard),
        }
    }

    pub(super) async fn started(&mut self) -> Option<String> {
        match self
            .until("a start", |output| matches!(output, Output::Started { .. }))
            .await
        {
            Output::Started { session, .. } => session,
            _ => unreachable!(),
        }
    }

    /// The conversation a fresh run began.
    pub(super) async fn session(&mut self) -> String {
        assert_eq!(self.started().await, None, "not before it can be resumed");
        match self
            .until("a session", |output| matches!(output, Output::Session(_)))
            .await
        {
            Output::Session(session) => session,
            _ => unreachable!(),
        }
    }

    pub(super) async fn turn_ended(&mut self) -> Option<String> {
        match self
            .until("a turn's end", |output| {
                matches!(output, Output::TurnEnded { .. })
            })
            .await
        {
            Output::TurnEnded { text } => text,
            _ => unreachable!(),
        }
    }

    pub(super) async fn delivered(&mut self, id: &str) {
        self.until(
            "a delivery",
            |output| matches!(output, Output::Delivered { id: given } if given == id),
        )
        .await;
    }

    /// A call with `name` began.
    pub(super) async fn tool(&mut self, name: &str) {
        self.until("a call", |output| {
            matches!(output, Output::Items(items) if items.iter().any(
                |item| matches!(item, TeamJobItem::Tool { name: given, .. } if given == name)
            ))
        })
        .await;
    }

    /// Lets go of it as it is, as the crew does with one that does not end.
    #[cfg(feature = "fake")]
    pub(super) async fn abort(self) {
        self.task.abort();
        let _ = self.task.await;
    }

    /// The run's end, and whatever it said that nobody asked for.
    pub(super) async fn ended(mut self) -> (End, Vec<Output>) {
        let mut rest: Vec<Output> = self.heard.drain(..).collect();
        let draining = async {
            while let Some(output) = self.output.recv().await {
                rest.push(output);
            }
        };
        tokio::time::timeout(PATIENCE, draining)
            .await
            .expect("the run ends in time");
        (self.task.await.unwrap(), rest)
    }
}

/// Whether `rest` says message `id` was read.
pub(super) fn is_delivered(rest: &[Output], id: &str) -> bool {
    rest.iter()
        .any(|output| matches!(output, Output::Delivered { id: given } if given == id))
}
