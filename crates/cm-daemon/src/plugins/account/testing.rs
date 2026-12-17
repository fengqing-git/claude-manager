//! A pretend account-level plugin, run by [`Plugins`] with pretend programs, for the tests of
//! account-level plugins here and in `crate::mcp::builtin_plugin`.

use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use async_trait::async_trait;
use cm_model::InstanceId;
use cm_plugin_channel::exports::AttachKind;
use cm_plugin_channel::host::ColorScheme;
use cm_plugin_channel::official::BackendToken;
use cm_plugin_channel::testing::{Answers, FakePlugin, hello, lifecycle_answers};
use cm_plugin_channel::{ExportError, ExportErrorCode};
use cm_proto::Event;
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::{broadcast, watch};
use tokio_util::sync::{CancellationToken, WaitForCancellationFutureOwned};

use super::AccountText;
use crate::plugins::grant::{Grant, Tier};
use crate::plugins::host::{Caller, Host};
use crate::plugins::process::{Launch, LaunchError, Launched, Process};
use crate::plugins::{PluginSpec, Plugins, Program};

pub(crate) const ID: &str = "0193e4f2-7c1e-7b0e-9a56-2d4c1f7b9e10";
pub(crate) const SLUG: &str = "weather-helper";

pub(crate) fn account(n: u128) -> InstanceId {
    InstanceId::from(uuid::Uuid::from_u128(n))
}

/// Skills, commands and agents as [`load`](super::load) would have read them.
pub(crate) fn account_text(slug: &str, files: &[(&str, &str)]) -> AccountText {
    let files = files
        .iter()
        .map(|(path, text)| ((*path).to_owned(), (*text).to_owned()))
        .collect();
    AccountText::new(slug, files)
}

/// A plugin that leaves `tools.list` to the test ([`Pretend::program`]).
pub(crate) fn listing_later() -> Answers {
    lifecycle_answers()
}

/// A plugin with two tools: `forecast`, which answers with its arguments and the account that
/// called, and `slow`, which never answers.
pub(crate) fn forecast() -> Answers {
    answering(json!([
        {"name": "forecast", "description": "Gets the forecast.", "inputSchema": r#"{"type":"object"}"#},
        {"name": "slow", "description": "Takes forever.", "inputSchema": "{}"},
    ]))
}

/// A plugin whose `tools.list` answers `tools`, and whose tools answer as [`forecast`]'s.
pub(crate) fn answering(tools: Value) -> Answers {
    let lifecycle = lifecycle_answers();
    Arc::new(move |invoke| {
        if let Some(answer) = lifecycle(invoke) {
            return Some(answer);
        }
        match invoke.export.as_str() {
            "tools.list" => Some(Ok(tools.clone())),
            "tools.call" => {
                let call: Value = invoke.args.clone();
                match call["name"].as_str() {
                    Some("slow") => None,
                    Some("fail") => Some(Err(ExportError::new(
                        ExportErrorCode::Failed,
                        "no such city",
                    ))),
                    Some("huge") => Some(Ok(Value::String("x".repeat(200 * 1024)))),
                    _ => Some(Ok(Value::String(
                        json!({"args": call["args"], "account": call["account"]}).to_string(),
                    ))),
                }
            }
            _ => None,
        }
    })
}

/// Pretend plugins of `ID`, one program at a time.
pub(crate) struct Pretend {
    pub(crate) plugins: Arc<Plugins>,
    launcher: Arc<PretendLauncher>,
    folder: tempfile::TempDir,
}

impl Pretend {
    pub(crate) fn new() -> Self {
        let launcher = Arc::new(PretendLauncher::default());
        let plugins = Plugins::with(Arc::new(NoDaemon::default()), launcher.clone());
        Self {
            plugins: Arc::new(plugins),
            launcher,
            folder: tempfile::tempdir().expect("a temporary folder"),
        }
    }

    /// Runs `version` of the plugin, attached to `accounts`, answering with `answers`.
    pub(crate) async fn start(
        &self,
        version: &str,
        accounts: &[InstanceId],
        answers: Answers,
        text: Option<AccountText>,
    ) {
        *self.launcher.answers.lock().unwrap() = Some(answers);
        let grant = Grant::new(
            AttachKind::Account,
            Tier::Regular,
            &[],
            &[],
            accounts.to_vec(),
        )
        .expect("a grant");
        let spec = PluginSpec {
            id: ID.to_owned(),
            slug: SLUG.to_owned(),
            name: "Weather Helper".to_owned(),
            names: Default::default(),
            version: version.to_owned(),
            program: Program::Wasm {
                component: self.folder.path().join("plugin.cwasm"),
            },
            grant,
            data: self.folder.path().join("data"),
            pages: Vec::new(),
            floating: Vec::new(),
            account_text: text.map(Arc::new),
        };
        self.plugins.start(spec).await.expect("the plugin starts");
    }

    /// The running program's end of the channel, for calls its answers left to the test.
    pub(crate) async fn program(&self) -> Arc<FakePlugin> {
        let mut connected = self.launcher.connected.subscribe();
        let program = connected
            .wait_for(Option::is_some)
            .await
            .expect("the launcher is there");
        Arc::clone(program.as_ref().expect("connected"))
    }

    /// Ends the running program, as if it crashed.
    pub(crate) fn crash(&self) {
        if let Some(exit) = self.launcher.exit.lock().unwrap().take() {
            exit.cancel();
        }
    }
}

#[derive(Default)]
struct PretendLauncher {
    answers: Mutex<Option<Answers>>,
    exit: Mutex<Option<CancellationToken>>,
    connected: watch::Sender<Option<Arc<FakePlugin>>>,
}

#[async_trait]
impl Launch for PretendLauncher {
    async fn launch(&self, spec: &PluginSpec) -> Result<Launched, LaunchError> {
        let answers = self
            .answers
            .lock()
            .unwrap()
            .clone()
            .unwrap_or_else(lifecycle_answers);
        let (from_plugin, plugin_writes) = tokio::io::duplex(1 << 20);
        let (plugin_reads, to_plugin) = tokio::io::duplex(1 << 20);
        let exit = CancellationToken::new();
        *self.exit.lock().unwrap() = Some(exit.clone());
        let ended = exit.clone();
        let mut greeting = hello(SLUG);
        greeting.version = spec.version.clone();
        self.connected.send_replace(None);
        let connected = self.connected.clone();
        tokio::spawn(async move {
            let Ok(plugin) =
                FakePlugin::connect(plugin_reads, plugin_writes, greeting, answers).await
            else {
                ended.cancel();
                return;
            };
            let plugin = Arc::new(plugin);
            connected.send_replace(Some(Arc::clone(&plugin)));
            tokio::select! {
                () = plugin.closed() => ended.cancel(),
                () = ended.cancelled() => {}
            }
        });
        Ok(Launched {
            pid: Some(4242),
            output: Box::new(UntilExit::new(from_plugin, &exit)),
            input: Box::new(UntilExit::new(to_plugin, &exit)),
            errors: None,
            process: Box::new(Exits(exit)),
        })
    }
}

struct Exits(CancellationToken);

#[async_trait]
impl Process for Exits {
    async fn wait(&mut self) -> String {
        self.0.cancelled().await;
        "the program ended".to_owned()
    }

    async fn kill(&mut self) {
        self.0.cancel();
    }
}

/// A stream that ends once its program does.
struct UntilExit<T> {
    inner: T,
    exit: CancellationToken,
    ended: Pin<Box<WaitForCancellationFutureOwned>>,
}

impl<T> UntilExit<T> {
    fn new(inner: T, exit: &CancellationToken) -> Self {
        Self {
            inner,
            exit: exit.clone(),
            ended: Box::pin(exit.clone().cancelled_owned()),
        }
    }
}

impl<T: AsyncRead + Unpin> AsyncRead for UntilExit<T> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if self.exit.is_cancelled() || self.ended.as_mut().poll(context).is_ready() {
            return Poll::Ready(Ok(()));
        }
        Pin::new(&mut self.inner).poll_read(context, buffer)
    }
}

impl<T: AsyncWrite + Unpin> AsyncWrite for UntilExit<T> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &[u8],
    ) -> Poll<io::Result<usize>> {
        if self.exit.is_cancelled() {
            return Poll::Ready(Err(io::ErrorKind::BrokenPipe.into()));
        }
        Pin::new(&mut self.inner).poll_write(context, buffer)
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(context)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(context)
    }
}

/// A daemon a pretend plugin never needs: its tools only answer.
struct NoDaemon {
    events: broadcast::Sender<Event>,
}

impl Default for NoDaemon {
    fn default() -> Self {
        Self {
            events: broadcast::channel(16).0,
        }
    }
}

#[async_trait]
impl Host for NoDaemon {
    async fn account(&self, _reference: &str) -> Result<InstanceId, cm_proto::ApiError> {
        Err(cm_proto::ApiError::internal("no daemon here"))
    }

    async fn dispatch(
        &self,
        _caller: &Caller,
        _method: &str,
        _params: Value,
    ) -> Result<Value, cm_proto::ApiError> {
        Err(cm_proto::ApiError::internal("no daemon here"))
    }

    fn events(&self) -> broadcast::Receiver<Event> {
        self.events.subscribe()
    }

    fn publish(&self, _event: Event) {}

    fn language(&self) -> String {
        "en".to_owned()
    }

    async fn theme(&self) -> ColorScheme {
        ColorScheme::Light
    }

    async fn backend_token(
        &self,
        _slug: &str,
    ) -> Result<BackendToken, cm_plugin_channel::ApiError> {
        Err(cm_plugin_channel::ApiError::internal("no daemon here"))
    }
}
