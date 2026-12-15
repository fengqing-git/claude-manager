//! A plugin written straight against the channel, for tests of what runs plugins: it says
//! hello, calls, subscribes, logs, and answers invokes as a test tells it.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use futures::{SinkExt, StreamExt};
use serde_json::Value;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{mpsc, oneshot, watch};
use tokio_util::codec::{FramedRead, FramedWrite};

use crate::error::{ApiError, ErrorCode, ExportError, ExportErrorCode};
use crate::exports;
use crate::frame::{Frame, FrameCodec};
use crate::message::{
    Call, EndReason, EventMessage, FromDaemon, FromPlugin, Hello, Invoke, LogLevel, LogLine,
    PROTOCOL, PluginKind, Reply, Subscribe, Unsubscribe, Welcome,
};

/// How the plugin answers an invoke by itself; `None` leaves it to the test
/// ([`FakePlugin::next_invoke`]).
pub type Answers = Arc<dyn Fn(&Invoke) -> Option<Result<Value, ExportError>> + Send + Sync>;

/// Answers `lifecycle.*` and `ui-messages.on-message` with `null`; leaves the rest to the test.
pub fn lifecycle_answers() -> Answers {
    Arc::new(|invoke: &Invoke| match invoke.export.as_str() {
        exports::LIFECYCLE_START | exports::LIFECYCLE_STOP | exports::UI_MESSAGES_ON_MESSAGE => {
            Some(Ok(Value::Null))
        }
        _ => None,
    })
}

/// A hello of protocol 1 for `plugin` at version `1.0.0`.
pub fn hello(plugin: &str) -> Hello {
    Hello {
        protocol: PROTOCOL,
        plugin: plugin.to_owned(),
        version: "1.0.0".to_owned(),
        kind: PluginKind::Wasm,
        extensions: Vec::new(),
    }
}

/// What a subscription brings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Delivery {
    Event(EventMessage),
    /// The daemon ended it.
    Ended(Option<EndReason>),
}

/// What waits for the daemon. Once the channel closed nothing more is taken in, so nothing
/// waits forever.
struct Waiting {
    open: bool,
    answers: HashMap<u64, oneshot::Sender<Result<Value, ApiError>>>,
    routes: HashMap<u64, mpsc::UnboundedSender<Delivery>>,
}

type Shared = Arc<Mutex<Waiting>>;

/// One end of a channel, playing the plugin.
pub struct FakePlugin {
    outbox: mpsc::UnboundedSender<Frame>,
    waiting: Shared,
    invokes: tokio::sync::Mutex<mpsc::UnboundedReceiver<Invoke>>,
    next_id: AtomicU64,
    welcome: Welcome,
    open: watch::Receiver<bool>,
}

/// Events of one subscription, in order.
pub struct Subscription {
    pub id: u64,
    deliveries: mpsc::UnboundedReceiver<Delivery>,
    outbox: mpsc::UnboundedSender<Frame>,
}

impl Subscription {
    /// The next event or the end; `None` once the channel closed.
    pub async fn next(&mut self) -> Option<Delivery> {
        self.deliveries.recv().await
    }

    /// What arrived and was not read yet, without waiting.
    pub fn try_next(&mut self) -> Option<Delivery> {
        self.deliveries.try_recv().ok()
    }

    pub fn unsubscribe(&self) {
        let message = FromPlugin::Unsubscribe(Unsubscribe {
            subscription: self.id,
            reason: None,
        });
        if let Ok(frame) = message.to_frame() {
            let _ = self.outbox.send(frame);
        }
    }
}

fn closed() -> ApiError {
    ApiError::new(ErrorCode::Unavailable, "the channel closed")
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl FakePlugin {
    /// Says `hello` on `writer` and waits for the welcome on `reader`; `Err` with what came
    /// instead, or `None` when the channel closed.
    pub async fn connect<R, W>(
        reader: R,
        writer: W,
        hello: Hello,
        answers: Answers,
    ) -> Result<Self, Option<FromDaemon>>
    where
        R: AsyncRead + Unpin + Send + 'static,
        W: AsyncWrite + Unpin + Send + 'static,
    {
        let mut frames = FramedRead::new(reader, FrameCodec::new());
        let mut sink = FramedWrite::new(writer, FrameCodec::new());
        let hello = FromPlugin::Hello(hello).to_frame().map_err(|_| None)?;
        sink.send(hello).await.map_err(|_| None)?;
        let welcome = match frames.next().await {
            Some(Ok(frame)) => match FromDaemon::from_frame(&frame) {
                Ok(FromDaemon::Welcome(welcome)) => welcome,
                Ok(other) => return Err(Some(other)),
                Err(_) => return Err(None),
            },
            _ => return Err(None),
        };
        let (outbox, mut queue) = mpsc::unbounded_channel::<Frame>();
        tokio::spawn(async move {
            while let Some(frame) = queue.recv().await {
                if sink.send(frame).await.is_err() {
                    break;
                }
            }
        });
        let waiting: Shared = Arc::new(Mutex::new(Waiting {
            open: true,
            answers: HashMap::new(),
            routes: HashMap::new(),
        }));
        let (invoked, invokes) = mpsc::unbounded_channel();
        let (set_open, open) = watch::channel(true);
        tokio::spawn(route(
            frames,
            Arc::clone(&waiting),
            invoked,
            answers,
            outbox.clone(),
            set_open,
        ));
        Ok(Self {
            outbox,
            waiting,
            invokes: tokio::sync::Mutex::new(invokes),
            next_id: AtomicU64::new(1),
            welcome,
            open,
        })
    }

    pub fn welcome(&self) -> &Welcome {
        &self.welcome
    }

    fn next_id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::Relaxed)
    }

    fn send(&self, message: &FromPlugin) {
        if let Ok(frame) = message.to_frame() {
            let _ = self.outbox.send(frame);
        }
    }

    /// Sends a frame as it is, such as one the daemon should refuse.
    pub fn send_frame(&self, frame: Frame) {
        let _ = self.outbox.send(frame);
    }

    pub async fn call(&self, api: &str, params: Value) -> Result<Value, ApiError> {
        self.call_for(api, params, None).await
    }

    /// A call that says which account it acts for.
    pub async fn call_for(
        &self,
        api: &str,
        params: Value,
        account: Option<&str>,
    ) -> Result<Value, ApiError> {
        let id = self.next_id();
        let (answer, answered) = oneshot::channel();
        {
            let mut waiting = lock(&self.waiting);
            if !waiting.open {
                return Err(closed());
            }
            waiting.answers.insert(id, answer);
        }
        self.send(&FromPlugin::Call(Call {
            id,
            api: api.to_owned(),
            params,
            account: account.map(str::to_owned),
        }));
        answered.await.unwrap_or_else(|_| Err(closed()))
    }

    pub async fn subscribe(&self, events: &[&str]) -> Result<Subscription, ApiError> {
        let id = self.next_id();
        let (answer, answered) = oneshot::channel();
        let (deliver, deliveries) = mpsc::unbounded_channel();
        {
            let mut waiting = lock(&self.waiting);
            if !waiting.open {
                return Err(closed());
            }
            waiting.answers.insert(id, answer);
            waiting.routes.insert(id, deliver);
        }
        self.send(&FromPlugin::Subscribe(Subscribe {
            id,
            events: events.iter().map(|name| (*name).to_owned()).collect(),
        }));
        match answered.await.unwrap_or_else(|_| Err(closed())) {
            Ok(_) => Ok(Subscription {
                id,
                deliveries,
                outbox: self.outbox.clone(),
            }),
            Err(error) => {
                lock(&self.waiting).routes.remove(&id);
                Err(error)
            }
        }
    }

    pub fn log(&self, level: LogLevel, message: &str) {
        self.send(&FromPlugin::Log(LogLine {
            level,
            message: message.to_owned(),
        }));
    }

    /// The next invoke the answers left to the test; `None` once the channel closed.
    pub async fn next_invoke(&self) -> Option<Invoke> {
        self.invokes.lock().await.recv().await
    }

    pub fn reply(&self, id: u64, outcome: Result<Value, ExportError>) {
        self.send(&FromPlugin::Reply(Reply::new(id, outcome)));
    }

    /// Waits until the daemon closes its end.
    pub async fn closed(&self) {
        let mut open = self.open.clone();
        let _ = open.wait_for(|is_open| !is_open).await;
    }

    pub fn is_open(&self) -> bool {
        *self.open.borrow()
    }
}

async fn route<R: AsyncRead + Unpin>(
    mut frames: FramedRead<R, FrameCodec>,
    waiting: Shared,
    invoked: mpsc::UnboundedSender<Invoke>,
    answers: Answers,
    outbox: mpsc::UnboundedSender<Frame>,
    open: watch::Sender<bool>,
) {
    while let Some(Ok(frame)) = frames.next().await {
        let Ok(message) = FromDaemon::from_frame(&frame) else {
            break;
        };
        match message {
            FromDaemon::Result(result) => {
                if let Some(answer) = lock(&waiting).answers.remove(&result.id) {
                    let _ = answer.send(result.outcome);
                }
            }
            FromDaemon::Event(event) => {
                if let Some(route) = lock(&waiting).routes.get(&event.subscription) {
                    let _ = route.send(Delivery::Event(event));
                }
            }
            FromDaemon::Unsubscribe(ended) => {
                if let Some(route) = lock(&waiting).routes.remove(&ended.subscription) {
                    let _ = route.send(Delivery::Ended(ended.reason));
                }
            }
            FromDaemon::Invoke(invoke) => match answers(&invoke) {
                Some(outcome) => {
                    if let Ok(frame) = FromPlugin::Reply(Reply::new(invoke.id, outcome)).to_frame()
                    {
                        let _ = outbox.send(frame);
                    }
                }
                None => {
                    let _ = invoked.send(invoke);
                }
            },
            FromDaemon::Welcome(_) | FromDaemon::Extension(_) => {}
        }
    }
    {
        let mut waiting = lock(&waiting);
        waiting.open = false;
        waiting.answers.clear();
        waiting.routes.clear();
    }
    let _ = open.send(false);
}

/// Plays a plugin on this process's standard input and output until the daemon invokes
/// `lifecycle.stop` or closes the channel: answers `lifecycle.*` with `null`, everything else
/// with `unavailable`, and writes one log line once started.
pub async fn serve_stdio(hello: Hello) {
    let answers: Answers = Arc::new(|invoke: &Invoke| {
        Some(match invoke.export.as_str() {
            exports::LIFECYCLE_START | exports::LIFECYCLE_STOP => Ok(Value::Null),
            _ => Err(ExportError::new(
                ExportErrorCode::Unavailable,
                "the fake plugin has no such export",
            )),
        })
    });
    let stopping = Arc::new(tokio::sync::Notify::new());
    let stopped = Arc::clone(&stopping);
    let watching: Answers = Arc::new(move |invoke: &Invoke| {
        if invoke.export == exports::LIFECYCLE_STOP {
            stopped.notify_one();
        }
        answers(invoke)
    });
    let Ok(plugin) =
        FakePlugin::connect(tokio::io::stdin(), tokio::io::stdout(), hello, watching).await
    else {
        return;
    };
    plugin.log(LogLevel::Info, "started");
    tokio::select! {
        () = plugin.closed() => {}
        () = stopping.notified() => {
            // Lets the reply to the stop go out before the process ends.
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    }
}

#[cfg(test)]
#[path = "testing_tests.rs"]
mod tests;
