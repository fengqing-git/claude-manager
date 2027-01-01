use std::collections::HashMap;
use std::pin::Pin;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll};

use cm_proto::method::{self, Method, Unary};
use cm_proto::{ApiError, Event, Frame, Request, ServerMessage, SubscribeParams, Welcome};
use futures::{SinkExt, Stream, StreamExt};
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};

use crate::establish::{self, Connection};
use crate::left_out::LeftOut;
use crate::options::ConnectOptions;

const OUTBOX_DEPTH: usize = 64;
/// Events not yet consumed; when full, reading from the daemon pauses.
const EVENT_DEPTH: usize = 1024;

type Pending = Mutex<HashMap<u32, oneshot::Sender<Result<Value, ApiError>>>>;

/// A request connection. Calls may run concurrently; answers are matched by id.
pub struct Client {
    welcome: Welcome,
    outbox: mpsc::Sender<Frame>,
    pending: Arc<Pending>,
    next_id: AtomicU32,
    events: Mutex<Option<mpsc::Receiver<Event>>>,
    left_out: LeftOut,
}

impl Client {
    pub async fn connect(options: &ConnectOptions) -> Result<Self, ApiError> {
        let (connection, welcome) = establish::open(options).await?;
        Ok(Self::start(connection, welcome))
    }

    fn start(connection: Connection, welcome: Welcome) -> Self {
        let (mut sink, mut frames) = connection.split();
        let (outbox, mut queue) = mpsc::channel::<Frame>(OUTBOX_DEPTH);
        tokio::spawn(async move {
            while let Some(frame) = queue.recv().await {
                if sink.send(frame).await.is_err() {
                    break;
                }
            }
        });
        let pending: Arc<Pending> = Arc::default();
        let (event_sender, events) = mpsc::channel(EVENT_DEPTH);
        let answers = Arc::clone(&pending);
        tokio::spawn(async move {
            let left_out = LeftOut::default();
            while let Some(Ok(frame)) = frames.next().await {
                let read = || frame.decode_control::<ServerMessage>();
                let Some(Ok(message)) = left_out.note(method::EventsSubscribe::NAME, read) else {
                    tracing::debug!("ignoring an unexpected frame from the daemon");
                    continue;
                };
                match message {
                    ServerMessage::Response(response) => {
                        let waiter = lock(&answers).remove(&response.id);
                        if let Some(waiter) = waiter {
                            let _ = waiter.send(response.into_result());
                        }
                    }
                    ServerMessage::Event(event) => {
                        if event_sender.send(*event).await.is_err() {
                            // Nobody listens for events on this connection.
                        }
                    }
                }
            }
            for (_, waiter) in lock(&answers).drain() {
                let _ = waiter.send(Err(ApiError::disconnected()));
            }
        });
        Self {
            welcome,
            outbox,
            pending,
            next_id: AtomicU32::new(1),
            events: Mutex::new(Some(events)),
            left_out: LeftOut::default(),
        }
    }

    /// What the daemon said when the connection opened, including the interface language.
    pub fn welcome(&self) -> &Welcome {
        &self.welcome
    }

    pub async fn call<M: Unary>(&self, params: M::Params) -> Result<M::Output, ApiError> {
        let params = serde_json::to_value(params)
            .map_err(|error| ApiError::invalid_request(error.to_string()))?;
        let result = self.request(M::NAME, params).await?;
        let read = self.left_out.note(M::NAME, || M::read(result));
        read.map_err(|error| {
            ApiError::internal(format!("unexpected answer to {}: {error}", M::NAME))
        })
    }

    /// Starts receiving events, beginning with a snapshot. Only one subscription per client.
    pub async fn subscribe(&self, instance: Option<String>) -> Result<EventStream, ApiError> {
        let receiver = lock(&self.events)
            .take()
            .ok_or_else(|| ApiError::invalid_request("this client is already subscribed"))?;
        let params = serde_json::to_value(SubscribeParams { instance })
            .map_err(|error| ApiError::invalid_request(error.to_string()))?;
        match self.request(method::EventsSubscribe::NAME, params).await {
            Ok(_) => Ok(EventStream { receiver }),
            Err(error) => {
                *lock(&self.events) = Some(receiver);
                Err(error)
            }
        }
    }

    async fn request(&self, method: &str, params: Value) -> Result<Value, ApiError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (reply, answer) = oneshot::channel();
        lock(&self.pending).insert(id, reply);
        let request = Request {
            id,
            method: method.to_owned(),
            params,
        };
        let frame = Frame::control(&request)
            .map_err(|error| ApiError::invalid_request(error.to_string()))?;
        if self.outbox.send(frame).await.is_err() {
            lock(&self.pending).remove(&id);
            return Err(ApiError::disconnected());
        }
        answer
            .await
            .unwrap_or_else(|_closed| Err(ApiError::disconnected()))
    }
}

/// Events in the order the daemon sent them. Ends when the connection closes.
pub struct EventStream {
    receiver: mpsc::Receiver<Event>,
}

impl EventStream {
    pub async fn next_event(&mut self) -> Option<Event> {
        self.receiver.recv().await
    }

    /// The next event already received, without waiting. Events the daemon sent before an
    /// answer are here once that answer arrived.
    pub fn try_next_event(&mut self) -> Option<Event> {
        self.receiver.try_recv().ok()
    }
}

impl Stream for EventStream {
    type Item = Event;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Event>> {
        self.receiver.poll_recv(cx)
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    // The guarded maps stay consistent even if a holder panicked.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
