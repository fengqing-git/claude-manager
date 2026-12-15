//! The host's end of the plugin channel: what the plugin calls and subscribes to goes out
//! with an id of the host's choosing, and the daemon's answers find their way back by it.

mod logs;
mod reader;
mod writer;

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use cm_plugin_channel::{
    ApiError, Call, CallResult, EventMessage, ExportError, ExportErrorCode, Frame, FromPlugin,
    Hello, LogLevel, LogLine, MAX_FRAME_LEN, Reply, Subscribe, Unsubscribe,
};
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};

use logs::Logs;
pub(crate) use logs::{MAX_LINE, truncate as truncate_line};
pub(crate) use reader::read;
pub(crate) use writer::write;

/// Calls without an answer yet; more are refused here as the daemon would.
const MAX_CALLS: usize = 64;
const MAX_SUBSCRIPTIONS: usize = 64;
/// Events waiting for the plugin to read them, per subscription. When the plugin falls this far
/// behind, its stream ends as when the daemon says it lagged.
const EVENT_QUEUE: usize = 256;
/// How long the plugin waits before it calls again after too many calls at once.
const RETRY_AFTER_MS: u64 = 100;

/// What goes to the writer.
#[derive(Debug)]
pub(crate) enum Outgoing {
    Frame(Frame),
    /// Answered once everything before it is written.
    Flush(oneshot::Sender<()>),
}

#[derive(Debug)]
pub(crate) struct Channel {
    out: mpsc::UnboundedSender<Outgoing>,
    state: Mutex<State>,
    logs: Mutex<Logs>,
}

#[derive(Debug, Default)]
struct State {
    next_id: u64,
    calls: HashMap<u64, oneshot::Sender<Result<Value, ApiError>>>,
    subscriptions: HashMap<u64, mpsc::Sender<EventMessage>>,
    /// Invokes of the daemon not replied to yet.
    unanswered: HashSet<u64>,
    closed: bool,
}

impl State {
    fn next_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    fn admit_call(&self) -> Result<(), ApiError> {
        if self.closed {
            return Err(closed());
        }
        if self.calls.len() >= MAX_CALLS {
            return Err(ApiError::rate_limited(RETRY_AFTER_MS));
        }
        Ok(())
    }
}

fn closed() -> ApiError {
    ApiError::unavailable("the app closed the plugin's channel")
}

/// `message` as the channel carries it; `None` when it is larger than a frame may be.
fn framed(message: &FromPlugin) -> Option<Frame> {
    let frame = message.to_frame().ok()?;
    (frame.payload.len() < MAX_FRAME_LEN).then_some(frame)
}

fn dropped_lines(dropped: u64) -> FromPlugin {
    FromPlugin::Log(LogLine {
        level: LogLevel::Warn,
        message: format!("{dropped} log lines were dropped: the plugin wrote too many"),
    })
}

fn too_large(what: &str) -> String {
    format!(
        "{what} is larger than the {} MiB a message may be",
        MAX_FRAME_LEN >> 20
    )
}

impl Channel {
    pub(crate) fn new() -> (Self, mpsc::UnboundedReceiver<Outgoing>) {
        let (out, outgoing) = mpsc::unbounded_channel();
        let channel = Self {
            out,
            state: Mutex::default(),
            logs: Mutex::new(Logs::new(Instant::now())),
        };
        (channel, outgoing)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// False when `message` is too large to send.
    fn send(&self, message: &FromPlugin) -> bool {
        let Some(frame) = framed(message) else {
            return false;
        };
        // The writer is gone only when the process is ending.
        let _ = self.out.send(Outgoing::Frame(frame));
        true
    }

    pub(crate) fn hello(&self, hello: Hello) {
        self.send(&FromPlugin::Hello(hello));
    }

    /// Waits until everything sent so far is written.
    pub(crate) async fn flush(&self) {
        let (done, written) = oneshot::channel();
        if self.out.send(Outgoing::Flush(done)).is_ok() {
            let _ = written.await;
        }
    }

    /// Calls a daemon method or host service by its public name.
    pub(crate) async fn call(&self, api: &str, params: Value) -> Result<Value, ApiError> {
        let (id, answer) = {
            let mut state = self.state();
            state.admit_call()?;
            let id = state.next_id();
            let (sender, answer) = oneshot::channel();
            state.calls.insert(id, sender);
            (id, answer)
        };
        let call = FromPlugin::Call(Call {
            id,
            api: api.to_owned(),
            params,
            account: None,
        });
        if !self.send(&call) {
            self.state().calls.remove(&id);
            return Err(ApiError::invalid(too_large("the call")));
        }
        answer.await.unwrap_or_else(|_| Err(closed()))
    }

    /// Subscribes to events by their public names. The events come on the receiver, which ends
    /// when the subscription does.
    pub(crate) async fn subscribe(
        &self,
        events: Vec<String>,
    ) -> Result<(u64, mpsc::Receiver<EventMessage>), ApiError> {
        let (id, answer, receiver) = {
            let mut state = self.state();
            state.admit_call()?;
            if state.subscriptions.len() >= MAX_SUBSCRIPTIONS {
                return Err(ApiError::invalid(format!(
                    "a plugin has at most {MAX_SUBSCRIPTIONS} subscriptions"
                )));
            }
            let id = state.next_id();
            let (sender, answer) = oneshot::channel();
            state.calls.insert(id, sender);
            // Ready before the daemon's answer: its first event may follow right behind it.
            let (events, receiver) = mpsc::channel(EVENT_QUEUE);
            state.subscriptions.insert(id, events);
            (id, answer, receiver)
        };
        if !self.send(&FromPlugin::Subscribe(Subscribe { id, events })) {
            let mut state = self.state();
            state.calls.remove(&id);
            state.subscriptions.remove(&id);
            return Err(ApiError::invalid(too_large("the subscription")));
        }
        match answer.await.unwrap_or_else(|_| Err(closed())) {
            Ok(_) => Ok((id, receiver)),
            Err(error) => {
                self.state().subscriptions.remove(&id);
                Err(error)
            }
        }
    }

    /// The plugin dropped its stream of a subscription.
    pub(crate) fn unsubscribe(&self, subscription: u64) {
        let known = self.state().subscriptions.remove(&subscription).is_some();
        if known {
            self.send(&FromPlugin::Unsubscribe(Unsubscribe {
                subscription,
                reason: None,
            }));
        }
    }

    fn logs(&self) -> MutexGuard<'_, Logs> {
        self.logs.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn log(&self, level: LogLevel, message: &str) {
        let now = Instant::now();
        let (report, admitted) = {
            let mut logs = self.logs();
            (logs.report(now), logs.admit(now))
        };
        if let Some(dropped) = report {
            self.send(&dropped_lines(dropped));
        }
        if admitted {
            self.send(&FromPlugin::Log(LogLine {
                level,
                message: logs::truncate(message).to_owned(),
            }));
        }
    }

    /// Reports the lines dropped since the last report, also when the plugin has gone quiet
    /// since: `run` calls it every second.
    pub(crate) fn report_dropped_lines(&self) {
        let report = self.logs().report(Instant::now());
        if let Some(dropped) = report {
            self.send(&dropped_lines(dropped));
        }
    }

    /// Answers an invoke of the daemon, once.
    pub(crate) fn reply(&self, id: u64, outcome: Result<Value, ExportError>) {
        if !self.state().unanswered.remove(&id) {
            return;
        }
        if !self.send(&FromPlugin::Reply(Reply::new(id, outcome))) {
            let error = ExportError::new(ExportErrorCode::Failed, too_large("the plugin's answer"));
            self.send(&FromPlugin::Reply(Reply::new(id, Err(error))));
        }
    }

    /// Answers every invoke still open with `error`.
    pub(crate) fn reply_all(&self, error: &ExportError) {
        let open: Vec<u64> = self.state().unanswered.drain().collect();
        for id in open {
            self.send(&FromPlugin::Reply(Reply::new(id, Err(error.clone()))));
        }
    }

    // What the reader hands over.

    /// A new invoke; false when its id is already open.
    fn invoked(&self, id: u64) -> bool {
        self.state().unanswered.insert(id)
    }

    fn answered(&self, result: CallResult) {
        let waiting = self.state().calls.remove(&result.id);
        if let Some(waiting) = waiting {
            let _ = waiting.send(result.outcome);
        }
    }

    fn event(&self, event: EventMessage) {
        let mut state = self.state();
        let id = event.subscription;
        let Some(events) = state.subscriptions.get(&id) else {
            return;
        };
        match events.try_send(event) {
            Ok(()) => {}
            Err(mpsc::error::TrySendError::Full(_)) => {
                // The plugin stopped reading: end its stream, as a lagged subscription ends.
                state.subscriptions.remove(&id);
                drop(state);
                self.send(&FromPlugin::Unsubscribe(Unsubscribe {
                    subscription: id,
                    reason: None,
                }));
            }
            Err(mpsc::error::TrySendError::Closed(_)) => {
                state.subscriptions.remove(&id);
            }
        }
    }

    /// The daemon ended a subscription.
    fn ended(&self, subscription: u64) {
        self.state().subscriptions.remove(&subscription);
    }

    /// The daemon is gone: calls fail and streams end.
    fn close(&self) {
        let mut state = self.state();
        state.closed = true;
        state.calls.clear();
        state.subscriptions.clear();
    }
}

#[cfg(test)]
#[path = "tests.rs"]
mod tests;
