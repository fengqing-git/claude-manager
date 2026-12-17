//! One plugin process's channel: its hello, then frames both ways until either side closes.
//! Calls run side by side; a subscription forwards events until it ends; invokes wait for
//! their replies.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cm_plugin_channel::{
    ApiError, CallResult, ExportError, Frame, FrameCodec, FromDaemon, FromPlugin, Hello, Invoke,
    PROTOCOL, PluginKind, Subscribe, Welcome,
};
use futures::{SinkExt, StreamExt};
use serde_json::Value;
use thiserror::Error;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{Semaphore, mpsc, oneshot};
use tokio::task::AbortHandle;
use tokio_util::codec::{FramedRead, FramedWrite};
use tokio_util::sync::CancellationToken;

use super::InvokeError;
use super::calls::{self, Context};
use super::events;
use super::usage::Usage;

/// How long a plugin has to say hello once started.
pub(crate) const HELLO_TIMEOUT: Duration = Duration::from_secs(10);
/// Calls of one plugin answered at once; more are refused until one ends.
pub(crate) const MAX_CALLS: usize = 64;
/// Subscriptions one plugin may hold.
pub(crate) const MAX_SUBSCRIPTIONS: usize = 64;
/// How long a plugin over [`MAX_CALLS`] is told to wait.
const BUSY_RETRY_MS: u64 = 100;
const OUTBOX_DEPTH: usize = 256;

/// What the plugin's hello must say.
#[derive(Debug, Clone)]
pub(crate) struct Expected {
    pub(crate) slug: String,
    pub(crate) version: String,
    pub(crate) kind: PluginKind,
}

#[derive(Debug, Error)]
pub(crate) enum ChannelError {
    #[error("the plugin did not say hello within {} seconds", HELLO_TIMEOUT.as_secs())]
    HelloTimeout,
    #[error("the channel closed")]
    Closed,
    #[error("the plugin broke the protocol: {0}")]
    Protocol(String),
    #[error("the plugin's hello does not match: {0}")]
    Mismatch(String),
}

/// The ids of the plugin's calls still unanswered and of its subscriptions.
#[derive(Default)]
pub(crate) struct Ids {
    used: HashSet<u64>,
    subscriptions: HashMap<u64, AbortHandle>,
}

pub(crate) type SharedIds = Arc<Mutex<Ids>>;

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The daemon's end of an open channel.
pub(crate) struct Channel {
    outbox: mpsc::Sender<Frame>,
    invokes: Mutex<HashMap<u64, oneshot::Sender<Result<Value, ExportError>>>>,
    next_invoke: AtomicU64,
    closed: CancellationToken,
    usage: Arc<Usage>,
}

impl Channel {
    pub(crate) async fn send(&self, message: FromDaemon) -> Result<(), ChannelError> {
        let frame = message
            .to_frame()
            .map_err(|error| ChannelError::Protocol(error.to_string()))?;
        self.outbox
            .send(frame)
            .await
            .map_err(|_| ChannelError::Closed)?;
        if let FromDaemon::Event(event) = &message {
            self.usage.sent_event(&event.name);
        }
        Ok(())
    }

    /// Calls an export of the plugin and waits at most `limit` for its reply.
    pub(crate) async fn invoke(
        &self,
        export: &str,
        args: Value,
        limit: Duration,
    ) -> Result<Value, InvokeError> {
        let id = self.next_invoke.fetch_add(1, Ordering::Relaxed);
        let (answer, answered) = oneshot::channel();
        {
            let mut invokes = lock(&self.invokes);
            if self.closed.is_cancelled() {
                return Err(InvokeError::Closed);
            }
            invokes.insert(id, answer);
        }
        let invoke = FromDaemon::Invoke(Invoke {
            id,
            export: export.to_owned(),
            args,
        });
        if self.send(invoke).await.is_err() {
            lock(&self.invokes).remove(&id);
            return Err(InvokeError::Closed);
        }
        match tokio::time::timeout(limit, answered).await {
            Err(_) => {
                lock(&self.invokes).remove(&id);
                self.usage.timed_out();
                Err(InvokeError::Timeout)
            }
            Ok(Err(_)) => Err(InvokeError::Closed),
            Ok(Ok(outcome)) => outcome.map_err(InvokeError::Export),
        }
    }

    /// Closes the daemon's end: the plugin reads the end of its input.
    pub(crate) fn close(&self) {
        let mut invokes = lock(&self.invokes);
        self.closed.cancel();
        invokes.clear();
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.closed.is_cancelled()
    }

    pub(crate) async fn closed(&self) {
        self.closed.cancelled().await;
    }
}

fn check_hello(hello: &Hello, expected: &Expected) -> Result<(), ChannelError> {
    let mismatch = if hello.protocol != PROTOCOL {
        format!("protocol {} instead of {PROTOCOL}", hello.protocol)
    } else if hello.plugin != expected.slug {
        format!("plugin {:?} instead of {:?}", hello.plugin, expected.slug)
    } else if hello.version != expected.version {
        format!(
            "version {:?} instead of {:?}",
            hello.version, expected.version
        )
    } else if hello.kind != expected.kind {
        format!("kind {:?} instead of {:?}", hello.kind, expected.kind)
    } else {
        return Ok(());
    };
    Err(ChannelError::Mismatch(mismatch))
}

/// Waits for the plugin's hello, welcomes it, and serves the channel in the background.
pub(crate) async fn open<R, W>(
    reader: R,
    writer: W,
    expected: &Expected,
    context: Arc<Context>,
) -> Result<Arc<Channel>, ChannelError>
where
    R: AsyncRead + Unpin + Send + 'static,
    W: AsyncWrite + Unpin + Send + 'static,
{
    let mut frames = FramedRead::new(reader, FrameCodec::new());
    let mut sink = FramedWrite::new(writer, FrameCodec::new());
    let first = tokio::time::timeout(HELLO_TIMEOUT, frames.next())
        .await
        .map_err(|_| ChannelError::HelloTimeout)?;
    let frame = match first {
        Some(Ok(frame)) => frame,
        Some(Err(error)) => return Err(ChannelError::Protocol(error.to_string())),
        None => return Err(ChannelError::Closed),
    };
    let hello = match FromPlugin::from_frame(&frame) {
        Ok(FromPlugin::Hello(hello)) => hello,
        Ok(_) => {
            return Err(ChannelError::Protocol(
                "the first frame is not a hello".into(),
            ));
        }
        Err(error) => return Err(ChannelError::Protocol(error.to_string())),
    };
    check_hello(&hello, expected)?;
    let welcome = FromDaemon::Welcome(Welcome {
        protocol: PROTOCOL,
        extensions: Vec::new(),
    })
    .to_frame()
    .map_err(|error| ChannelError::Protocol(error.to_string()))?;
    sink.send(welcome).await.map_err(|_| ChannelError::Closed)?;
    let (outbox, queue) = mpsc::channel(OUTBOX_DEPTH);
    let channel = Arc::new(Channel {
        outbox,
        invokes: Mutex::new(HashMap::new()),
        next_invoke: AtomicU64::new(1),
        closed: CancellationToken::new(),
        usage: Arc::clone(&context.usage),
    });
    tokio::spawn(write(sink, queue, channel.closed.clone()));
    tokio::spawn(serve(frames, Arc::clone(&channel), context));
    Ok(channel)
}

async fn write<W: AsyncWrite + Unpin>(
    mut sink: FramedWrite<W, FrameCodec>,
    mut queue: mpsc::Receiver<Frame>,
    closed: CancellationToken,
) {
    loop {
        let frame = tokio::select! {
            () = closed.cancelled() => break,
            frame = queue.recv() => frame,
        };
        let Some(frame) = frame else { break };
        if sink.send(frame).await.is_err() {
            break;
        }
    }
    closed.cancel();
}

async fn serve<R: AsyncRead + Unpin>(
    mut frames: FramedRead<R, FrameCodec>,
    channel: Arc<Channel>,
    context: Arc<Context>,
) {
    let ids: SharedIds = Arc::default();
    let calls = Arc::new(Semaphore::new(MAX_CALLS));
    loop {
        let next = tokio::select! {
            () = channel.closed.cancelled() => break,
            next = frames.next() => next,
        };
        let problem = match next {
            None => break,
            Some(Err(error)) => error.to_string(),
            Some(Ok(frame)) => match FromPlugin::from_frame(&frame) {
                Err(error) => error.to_string(),
                Ok(message) => match handle(message, &channel, &context, &ids, &calls).await {
                    Ok(()) => continue,
                    Err(problem) => problem,
                },
            },
        };
        context.log.write(
            cm_plugin_channel::LogLevel::Error,
            &format!("the channel was closed: {problem}"),
        );
        break;
    }
    for (_, subscription) in lock(&ids).subscriptions.drain() {
        subscription.abort();
    }
    channel.close();
}

async fn handle(
    message: FromPlugin,
    channel: &Arc<Channel>,
    context: &Arc<Context>,
    ids: &SharedIds,
    calls: &Arc<Semaphore>,
) -> Result<(), String> {
    match message {
        FromPlugin::Call(call) => {
            if !lock(ids).used.insert(call.id) {
                return Err(format!("the id {} is in use", call.id));
            }
            context.usage.called(&call.api);
            let Ok(permit) = Arc::clone(calls).try_acquire_owned() else {
                lock(ids).used.remove(&call.id);
                let busy = ApiError::rate_limited(BUSY_RETRY_MS);
                context.usage.refused(&call.api, &busy);
                return reply(channel, CallResult::new(call.id, Err(busy))).await;
            };
            let (channel, context, ids) =
                (Arc::clone(channel), Arc::clone(context), Arc::clone(ids));
            tokio::spawn(async move {
                let outcome = calls::answer(&context, &call).await;
                lock(&ids).used.remove(&call.id);
                let _ = channel
                    .send(FromDaemon::Result(CallResult::new(call.id, outcome)))
                    .await;
                drop(permit);
            });
            Ok(())
        }
        FromPlugin::Subscribe(subscribe) => self::subscribe(subscribe, channel, context, ids).await,
        FromPlugin::Unsubscribe(ended) => {
            let mut ids = lock(ids);
            if let Some(subscription) = ids.subscriptions.remove(&ended.subscription) {
                subscription.abort();
                ids.used.remove(&ended.subscription);
            }
            Ok(())
        }
        FromPlugin::Reply(answer) => {
            if let Some(waiting) = lock(&channel.invokes).remove(&answer.id) {
                let _ = waiting.send(answer.outcome);
            }
            Ok(())
        }
        FromPlugin::Log(line) => {
            context.log.write(line.level, &line.message);
            Ok(())
        }
        FromPlugin::Hello(_) => Err("a second hello".into()),
        FromPlugin::Extension(frame) => Err(format!(
            "a frame of tag {:#04x} without an extension agreed on",
            frame.tag
        )),
    }
}

async fn reply(channel: &Channel, result: CallResult) -> Result<(), String> {
    channel
        .send(FromDaemon::Result(result))
        .await
        .map_err(|error| error.to_string())
}

async fn subscribe(
    subscribe: Subscribe,
    channel: &Arc<Channel>,
    context: &Arc<Context>,
    ids: &SharedIds,
) -> Result<(), String> {
    let id = subscribe.id;
    let full = {
        let mut ids = lock(ids);
        if ids.used.contains(&id) {
            return Err(format!("the id {id} is in use"));
        }
        let full = ids.subscriptions.len() >= MAX_SUBSCRIPTIONS;
        if !full {
            ids.used.insert(id);
        }
        full
    };
    context.usage.subscribed(&subscribe.events);
    if full {
        let full = ApiError::invalid(format!(
            "a plugin holds at most {MAX_SUBSCRIPTIONS} subscriptions"
        ));
        return reply(channel, CallResult::new(id, Err(full))).await;
    }
    let subscribed = match context.gate.check_subscribe(&subscribe.events) {
        Ok(subscribed) => subscribed,
        Err((error, name)) => {
            lock(ids).used.remove(&id);
            if let Some(name) = name {
                context.usage.refused(name, &error);
            }
            return reply(channel, CallResult::new(id, Err(error))).await;
        }
    };
    // Listening starts before the answer goes out, and events go out after it.
    let receiver = context.host.events();
    reply(channel, CallResult::new(id, Ok(Value::Null))).await?;
    let forwarding = tokio::spawn(events::forward(
        receiver,
        subscribed,
        id,
        Arc::clone(context),
        Arc::clone(channel),
        Arc::clone(ids),
    ));
    lock(ids)
        .subscriptions
        .insert(id, forwarding.abort_handle());
    Ok(())
}

/// Forgets a subscription the daemon ends.
pub(crate) fn forget(ids: &SharedIds, subscription: u64) {
    let mut ids = lock(ids);
    ids.subscriptions.remove(&subscription);
    ids.used.remove(&subscription);
}
