//! `run`: says hello at once, then reads the plugin's `.cwasm`, closes the sandbox around itself
//! and only then turns the file into code, and serves the daemon's invokes until standard input
//! closes.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use cm_plugin_channel::exports::LIFECYCLE_START;
use cm_plugin_channel::{
    ExportError, ExportErrorCode, Hello, Invoke, LogLevel, PROTOCOL, PluginKind,
};
use tokio::sync::{mpsc, oneshot};
use wasmtime::component::{Component, InstancePre};
use wasmtime::{Engine, Store};

use crate::api::Api;
use crate::busy::Busy;
use crate::channel::{self, Channel};
use crate::exports::{self, Exports};
use crate::link::{self, Host};
use crate::state::{self, State};
use crate::{Exit, alloc, cache, code, engine, imports, limits, sandbox};

/// Room for the host itself beside the plugin's memory: its code, buffers and the values a call
/// is converted into.
const HOST_HEAP: u64 = 192 << 20;
/// The largest `.cwasm` read.
pub(crate) const MAX_COMPILED: u64 = 1 << 30;

#[derive(Debug)]
pub(crate) struct Options {
    pub(crate) plugin: String,
    pub(crate) version: String,
    pub(crate) component: PathBuf,
    pub(crate) memory: Option<u64>,
    pub(crate) busy_limit: Duration,
    #[cfg(windows)]
    pub(crate) sandboxed: Option<usize>,
}

pub(crate) fn main(options: Options) -> Exit {
    #[cfg(windows)]
    if options.sandboxed.is_none() {
        return sandbox::windows::launch_run(&options);
    }
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("cm-plugin-host: {error}");
            return Exit::Failed;
        }
    };
    let exit = runtime.block_on(session(options));
    // Standard input may still be open; nothing else needs to finish.
    runtime.shutdown_background();
    exit
}

async fn session(options: Options) -> Exit {
    let (channel, outgoing) = Channel::new();
    let channel = Arc::new(channel);
    let (welcome, welcomed) = oneshot::channel();
    let (invoked, invokes) = mpsc::unbounded_channel();
    channel.hello(Hello {
        protocol: PROTOCOL,
        plugin: options.plugin.clone(),
        version: options.version.clone(),
        kind: PluginKind::Wasm,
        extensions: Vec::new(),
    });
    let writer = tokio::spawn(channel::write(outgoing, welcomed, tokio::io::stdout()));
    let reader = tokio::spawn(channel::read(
        Arc::clone(&channel),
        tokio::io::stdin(),
        welcome,
        invoked,
    ));
    tokio::spawn({
        let channel = Arc::clone(&channel);
        async move {
            let mut every = tokio::time::interval(Duration::from_secs(1));
            loop {
                every.tick().await;
                channel.report_dropped_lines();
            }
        }
    });
    // Lets the writer send the hello before the plugin is loaded, which holds the thread.
    tokio::task::yield_now().await;
    let exit = match Plugin::load(&options, &channel) {
        Ok(plugin) => plugin.serve(invokes, &channel).await,
        Err(failure) => failure.answer(invokes, &channel).await,
    };
    channel.flush().await;
    if writer.is_finished()
        && let Ok(Err(error)) = writer.await
    {
        eprintln!("cm-plugin-host: the channel broke: {error}");
    }
    if reader.is_finished()
        && let Ok(Err(error)) = reader.await
    {
        eprintln!("cm-plugin-host: {error}");
        return if exit == Exit::Done {
            Exit::Failed
        } else {
            exit
        };
    }
    exit
}

/// Why the plugin cannot start; the daemon hears it as the answer to `lifecycle.start`.
struct Failure {
    exit: Exit,
    reason: String,
}

impl Failure {
    fn new(exit: Exit, reason: impl std::fmt::Display) -> Self {
        Self {
            exit,
            reason: reason.to_string(),
        }
    }

    async fn answer(self, mut invokes: mpsc::UnboundedReceiver<Invoke>, channel: &Channel) -> Exit {
        eprintln!("cm-plugin-host: {}", self.reason);
        while let Some(invoke) = invokes.recv().await {
            let error = ExportError::new(ExportErrorCode::Crashed, self.reason.clone());
            channel.reply(invoke.id, Err(error));
            if invoke.export == LIFECYCLE_START {
                break;
            }
        }
        self.exit
    }
}

struct Plugin {
    engine: Engine,
    component: Component,
    pre: InstancePre<State>,
    store: Store<State>,
}

impl Plugin {
    fn load(options: &Options, channel: &Arc<Channel>) -> Result<Self, Failure> {
        let file = read(options)
            .map_err(|error| Failure::new(Exit::Failed, format!("the plugin's file: {error}")))?;
        sandbox::enter_run().map_err(|error| {
            Failure::new(
                Exit::Failed,
                format!("the sandbox could not be set up: {error}"),
            )
        })?;
        if let Some(memory) = options.memory {
            alloc::cap(usize::try_from(memory + HOST_HEAP).unwrap_or(usize::MAX));
        }
        let failed = |error: wasmtime::Error| Failure::new(Exit::Failed, format!("{error:#}"));
        let engine = engine::new().map_err(failed)?;
        let opened = cache::open(&engine::fingerprint(&engine), &file).map_err(|stale| {
            Failure::new(
                Exit::Stale,
                format!("the compiled plugin is out of date ({stale}); compile it again"),
            )
        })?;
        let component = code::load(&engine, opened.compiled).map_err(failed)?;
        drop(file);
        imports::check(&engine, &component)
            .map_err(|refused| Failure::new(Exit::Failed, refused))?;
        let busy = Arc::new(Busy::default());
        let host = Host {
            channel: Arc::clone(channel),
            api: Arc::new(Api::embedded().map_err(|error| Failure::new(Exit::Failed, error))?),
            busy: Arc::clone(&busy),
        };
        let pre = link::prepare(&engine, &component, &host).map_err(failed)?;
        let state = State::new(channel, options.memory);
        let store = state::store(&engine, state, &busy, options.busy_limit);
        limits::tick(engine.clone())
            .map_err(|error| Failure::new(Exit::Failed, format!("the clock: {error}")))?;
        Ok(Self {
            engine,
            component,
            pre,
            store,
        })
    }

    async fn serve(mut self, invokes: mpsc::UnboundedReceiver<Invoke>, channel: &Channel) -> Exit {
        let instance = match self.pre.instantiate_async(&mut self.store).await {
            Ok(instance) => instance,
            Err(error) => {
                return Failure::new(Exit::Crashed, exports::describe(&error))
                    .answer(invokes, channel)
                    .await;
            }
        };
        let exports = Exports::find(&mut self.store, &self.engine, &self.component, &instance);
        let served = self
            .store
            .run_concurrent(async |accessor| {
                exports::serve(accessor, &exports, invokes, channel).await
            })
            .await;
        match served {
            Ok(exit) => exit,
            Err(error) => {
                let reason = exports::describe(&error);
                eprintln!("cm-plugin-host: the plugin stopped: {reason}");
                channel.log(LogLevel::Error, &format!("the plugin stopped: {reason}"));
                channel.reply_all(&ExportError::new(ExportErrorCode::Crashed, reason));
                Exit::Crashed
            }
        }
    }
}

/// The `.cwasm`, read before the sandbox closes: inside it the host reads no files at all.
fn read(options: &Options) -> std::io::Result<Vec<u8>> {
    #[cfg(windows)]
    if let Some(handle) = options.sandboxed {
        return sandbox::windows::read_inherited(handle, MAX_COMPILED);
    }
    use std::io::Read;
    let mut bytes = Vec::new();
    std::fs::File::open(&options.component)?
        .take(MAX_COMPILED + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_COMPILED {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "the compiled plugin is too large",
        ));
    }
    Ok(bytes)
}
