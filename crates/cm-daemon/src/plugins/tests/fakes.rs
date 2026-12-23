//! A daemon and programs that are only pretend, for the plugins' tests.

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::io;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context as TaskContext, Poll};

use async_trait::async_trait;
use cm_model::InstanceId;
use cm_platform::ProcessIdentity;
use cm_plugin_channel::Hello;
use cm_plugin_channel::exports::AttachKind;
use cm_plugin_channel::host::ColorScheme;
use cm_plugin_channel::official::BackendToken;
use cm_plugin_channel::testing::{Answers, FakePlugin, hello, lifecycle_answers};
use cm_proto::{ErrorCode, Event};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::{Notify, broadcast, mpsc};
use tokio_util::sync::{CancellationToken, WaitForCancellationFutureOwned};

use super::samples;
use crate::plugins::grant::{Grant, Tier};
use crate::plugins::host::{Caller, Host};
use crate::plugins::process::{Launch, LaunchError, Launched, Process};
use crate::plugins::{PluginSpec, Plugins, Program, SignedFile};

pub(super) const PLUGIN_ID: &str = "0193e4f2-7c1e-7b0e-9a56-2d4c1f7b9e10";
pub(super) const SLUG: &str = "weather-helper";
pub(super) const NAME: &str = "Weather helper";

pub(super) fn account(n: u128) -> InstanceId {
    InstanceId::from(uuid::Uuid::from_u128(n))
}

/// `alice` and `bob`.
pub(super) fn alice() -> InstanceId {
    account(1)
}

pub(super) fn bob() -> InstanceId {
    account(2)
}

/// A daemon with the accounts `alice` and `bob`, whose methods answer with their own name
/// unless told otherwise; those whose answers the checks read answer as the daemon does.
pub(in crate::plugins) struct FakeHost {
    calls: Mutex<Vec<(String, Value)>>,
    answers: Mutex<HashMap<String, Result<Value, cm_proto::ApiError>>>,
    /// While set, methods wait for it before they answer.
    pub(super) hold: Mutex<Option<Arc<Notify>>>,
    events: broadcast::Sender<Event>,
    published: Mutex<Vec<Event>>,
    pub(super) dark: bool,
    /// The language the app shows.
    pub(super) language: Mutex<String>,
    /// While set, ending a plugin's conversations waits for it.
    pub(super) ending: Mutex<Option<Arc<Notify>>>,
    /// The plugins whose conversations were ended, in order.
    pub(super) ended: Mutex<Vec<String>>,
    /// The plugins with a conversation at work, until it is ended.
    pub(in crate::plugins) busy: Mutex<Vec<String>>,
    /// For each call, whether the run it came from has ended (`Caller::ended`).
    pub(super) runs: Mutex<Vec<CancellationToken>>,
    /// The plugins that asked for a token, by slug.
    pub(super) tokens: Mutex<Vec<String>>,
}

impl FakeHost {
    pub(in crate::plugins) fn new(capacity: usize) -> Arc<Self> {
        let views = json!([samples::view_json(alice()), samples::view_json(bob())]);
        let answers = [
            ("accounts.list", views),
            ("accounts.get", samples::view_json(alice())),
            ("accounts.start", samples::status_json()),
            ("accounts.restart", samples::status_json()),
        ]
        .map(|(api, answer)| (samples::internal(api).to_owned(), Ok(answer)));
        Arc::new(Self {
            calls: Mutex::default(),
            answers: Mutex::new(HashMap::from(answers)),
            hold: Mutex::default(),
            events: broadcast::channel(capacity).0,
            published: Mutex::default(),
            dark: true,
            language: Mutex::new("zh-TW".to_owned()),
            ending: Mutex::default(),
            ended: Mutex::default(),
            busy: Mutex::default(),
            runs: Mutex::default(),
            tokens: Mutex::default(),
        })
    }

    pub(super) fn calls(&self) -> Vec<(String, Value)> {
        self.calls.lock().unwrap().clone()
    }

    pub(super) fn answer(&self, method: &str, outcome: Result<Value, cm_proto::ApiError>) {
        self.answers
            .lock()
            .unwrap()
            .insert(method.to_owned(), outcome);
    }

    pub(super) fn emit(&self, event: Event) {
        let _ = self.events.send(event);
    }

    pub(super) fn published(&self) -> Vec<Event> {
        self.published.lock().unwrap().clone()
    }
}

#[async_trait]
impl Host for FakeHost {
    async fn account(&self, reference: &str) -> Result<InstanceId, cm_proto::ApiError> {
        [("alice", alice()), ("bob", bob())]
            .into_iter()
            .find(|(name, id)| *name == reference || id.to_string() == reference)
            .map(|(_, id)| id)
            .ok_or_else(|| {
                cm_proto::ApiError::new(ErrorCode::NotFound, "no such account")
                    .with_param("reference", reference)
            })
    }

    async fn dispatch(
        &self,
        caller: &Caller,
        method: &str,
        params: Value,
    ) -> Result<Value, cm_proto::ApiError> {
        self.calls.lock().unwrap().push((method.to_owned(), params));
        self.runs.lock().unwrap().push(caller.ended.clone());
        let hold = self.hold.lock().unwrap().clone();
        if let Some(hold) = hold {
            hold.notified().await;
        }
        let answer = self.answers.lock().unwrap().get(method).cloned();
        answer.unwrap_or_else(|| Ok(json!({ "method": method })))
    }

    fn events(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    fn publish(&self, event: Event) {
        self.published.lock().unwrap().push(event.clone());
        let _ = self.events.send(event);
    }

    fn language(&self) -> String {
        self.language.lock().unwrap().clone()
    }

    async fn end_conversations(&self, id: &str) {
        let ending = self.ending.lock().unwrap().clone();
        if let Some(ending) = ending {
            ending.notified().await;
        }
        self.ended.lock().unwrap().push(id.to_owned());
        self.busy.lock().unwrap().retain(|plugin| plugin != id);
    }

    fn has_busy_conversation(&self, id: &str) -> bool {
        self.busy.lock().unwrap().iter().any(|plugin| plugin == id)
    }

    async fn theme(&self) -> ColorScheme {
        if self.dark {
            ColorScheme::Dark
        } else {
            ColorScheme::Light
        }
    }

    async fn backend_token(&self, slug: &str) -> Result<BackendToken, cm_plugin_channel::ApiError> {
        self.tokens.lock().unwrap().push(slug.to_owned());
        Ok(BackendToken {
            token: "cmpt_pretend".to_owned(),
            expires_at: "2026-12-15T15:20:00Z".to_owned(),
            server: "https://server.example".to_owned(),
            device: "this-computer".to_owned(),
        })
    }
}

/// A program of its own in `folder`, as a plugin of the store's.
pub(super) fn program(folder: &Path) -> Program {
    Program::Native {
        executable: folder.join("helper"),
        signed: SignedFile::of(b"program"),
    }
}

/// What the next launch starts.
pub(in crate::plugins) enum Script {
    /// No program could be started.
    Missing,
    /// The program is not the one the store signed.
    Altered,
    /// A program that never says hello.
    Silent,
    /// A plugin that says `hello` and answers invokes with `answers`.
    Plugin { hello: Hello, answers: Answers },
}

/// A program that was started, as the test sees it.
pub(in crate::plugins) struct Started {
    pub(in crate::plugins) plugin: Arc<FakePlugin>,
    /// Ends the program, as if it ended by itself.
    pub(in crate::plugins) exit: CancellationToken,
    pub(in crate::plugins) attempt: usize,
}

/// Starts pretend programs: each launch takes the next script, or plays the plugin it launches,
/// which starts.
pub(in crate::plugins) struct FakeLauncher {
    scripts: Mutex<VecDeque<Script>>,
    started: mpsc::UnboundedSender<Started>,
    launches: AtomicUsize,
}

impl FakeLauncher {
    pub(in crate::plugins) fn new() -> (Arc<Self>, mpsc::UnboundedReceiver<Started>) {
        let (started, receiver) = mpsc::unbounded_channel();
        let launcher = Arc::new(Self {
            scripts: Mutex::default(),
            started,
            launches: AtomicUsize::new(0),
        });
        (launcher, receiver)
    }

    pub(in crate::plugins) fn then(&self, script: Script) {
        self.scripts.lock().unwrap().push_back(script);
    }

    pub(in crate::plugins) fn launches(&self) -> usize {
        self.launches.load(Ordering::SeqCst)
    }
}

#[async_trait]
impl Launch for FakeLauncher {
    async fn launch(&self, spec: &PluginSpec) -> Result<Launched, LaunchError> {
        let attempt = self.launches.fetch_add(1, Ordering::SeqCst) + 1;
        let script = self.scripts.lock().unwrap().pop_front();
        let script = script.unwrap_or_else(|| Script::Plugin {
            hello: Hello {
                plugin: spec.slug.clone(),
                version: spec.version.clone(),
                kind: spec.program.kind(),
                ..hello(SLUG)
            },
            answers: lifecycle_answers(),
        });
        let (from_plugin, plugin_writes) = tokio::io::duplex(1 << 20);
        let (plugin_reads, to_plugin) = tokio::io::duplex(1 << 20);
        let exit = CancellationToken::new();
        match script {
            Script::Missing => {
                return Err(io::Error::new(io::ErrorKind::NotFound, "missing").into());
            }
            Script::Altered => return Err(LaunchError::Altered),
            Script::Silent => {
                let held = exit.clone();
                tokio::spawn(async move {
                    let _streams = (plugin_reads, plugin_writes);
                    held.cancelled().await;
                });
            }
            Script::Plugin { hello, answers } => {
                let (started, exit) = (self.started.clone(), exit.clone());
                tokio::spawn(async move {
                    let Ok(plugin) =
                        FakePlugin::connect(plugin_reads, plugin_writes, hello, answers).await
                    else {
                        exit.cancel();
                        return;
                    };
                    let plugin = Arc::new(plugin);
                    let _ = started.send(Started {
                        plugin: Arc::clone(&plugin),
                        exit: exit.clone(),
                        attempt,
                    });
                    // A plugin ends once its input does.
                    tokio::select! {
                        () = plugin.closed() => exit.cancel(),
                        () = exit.cancelled() => {}
                    }
                });
            }
        }
        let pid = u32::try_from(1000 + attempt).ok();
        Ok(Launched {
            pid,
            output: Box::new(UntilExit::new(from_plugin, exit.clone())),
            input: Box::new(UntilExit::new(to_plugin, exit.clone())),
            errors: None,
            process: Box::new(FakeProcess { exit, pid }),
        })
    }
}

/// The process a pretend program with `pid` would have.
pub(super) fn identity(pid: u32) -> ProcessIdentity {
    ProcessIdentity {
        pid,
        start_time_us: u64::from(pid),
        executable: PathBuf::from("/pretend/cm-plugin-host"),
        process_group: pid,
    }
}

struct FakeProcess {
    exit: CancellationToken,
    pid: Option<u32>,
}

#[async_trait]
impl Process for FakeProcess {
    async fn wait(&mut self) -> String {
        self.exit.cancelled().await;
        "the program ended".to_owned()
    }

    async fn kill(&mut self) {
        self.exit.cancel();
    }

    fn identity(&self) -> Option<ProcessIdentity> {
        self.pid.map(identity)
    }
}

/// A stream that ends when its program does.
struct UntilExit<T> {
    inner: T,
    exit: CancellationToken,
    ended: Pin<Box<WaitForCancellationFutureOwned>>,
}

impl<T> UntilExit<T> {
    fn new(inner: T, exit: CancellationToken) -> Self {
        let ended = Box::pin(exit.clone().cancelled_owned());
        Self { inner, exit, ended }
    }

    fn has_ended(&mut self, context: &mut TaskContext<'_>) -> bool {
        self.exit.is_cancelled() || self.ended.as_mut().poll(context).is_ready()
    }
}

impl<T: AsyncRead + Unpin> AsyncRead for UntilExit<T> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut TaskContext<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if self.has_ended(context) {
            return Poll::Ready(Ok(()));
        }
        Pin::new(&mut self.inner).poll_read(context, buffer)
    }
}

impl<T: AsyncWrite + Unpin> AsyncWrite for UntilExit<T> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut TaskContext<'_>,
        buffer: &[u8],
    ) -> Poll<io::Result<usize>> {
        if self.has_ended(context) {
            return Poll::Ready(Err(io::ErrorKind::BrokenPipe.into()));
        }
        Pin::new(&mut self.inner).poll_write(context, buffer)
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut TaskContext<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(context)
    }

    fn poll_shutdown(
        mut self: Pin<&mut Self>,
        context: &mut TaskContext<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(context)
    }
}

pub(super) fn grant(kind: AttachKind, permissions: &[&str], accounts: &[InstanceId]) -> Grant {
    let permissions: Vec<String> = permissions.iter().map(|name| (*name).to_owned()).collect();
    Grant::new(kind, Tier::Regular, &permissions, &[], accounts.to_vec()).unwrap()
}

pub(super) fn spec(grant: Grant, folder: &Path) -> PluginSpec {
    PluginSpec {
        id: PLUGIN_ID.to_owned(),
        slug: SLUG.to_owned(),
        name: NAME.to_owned(),
        names: Default::default(),
        version: "1.0.0".to_owned(),
        program: Program::Wasm {
            component: folder.join("plugin.cwasm"),
        },
        grant,
        data: folder.join("data"),
        pages: vec!["panel".to_owned()],
        floating: Vec::new(),
        account_text: None,
    }
}

/// A plugin started with `grant`, with all it needs to look at.
pub(super) struct Run {
    pub(super) plugins: Plugins,
    pub(super) host: Arc<FakeHost>,
    pub(super) launcher: Arc<FakeLauncher>,
    pub(super) started: mpsc::UnboundedReceiver<Started>,
    pub(super) plugin: Arc<FakePlugin>,
    pub(super) exit: CancellationToken,
    pub(super) folder: tempfile::TempDir,
}

impl Run {
    pub(super) async fn start(grant: Grant) -> Self {
        Self::with_events(grant, 1024).await
    }

    pub(super) async fn with_events(grant: Grant, capacity: usize) -> Self {
        Self::with_spec(grant, capacity, |_| {}).await
    }

    pub(super) async fn with_spec(
        grant: Grant,
        capacity: usize,
        edit: impl FnOnce(&mut PluginSpec),
    ) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let host = FakeHost::new(capacity);
        let (launcher, mut started) = FakeLauncher::new();
        let plugins = Plugins::with(host.clone(), launcher.clone());
        let mut spec = spec(grant, folder.path());
        edit(&mut spec);
        plugins.start(spec).await.unwrap();
        let first = started.recv().await.unwrap();
        Self {
            plugins,
            host,
            launcher,
            started,
            plugin: first.plugin,
            exit: first.exit,
            folder,
        }
    }
}
