//! Request connections: concurrent requests matched by id, plus pushed events once the client
//! subscribes.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use cm_platform::ipc::Stream as IpcStream;
use cm_proto::method::{self, Method};
use cm_proto::{
    ApiError, ClientKind, Event, Frame, FrameCodec, Hello, Notice, NoticeCode, Request, Response,
    ResponseBody, SubscribeParams,
};
use futures::{SinkExt, StreamExt};
use serde::Serialize;
use serde_json::Value;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{OwnedSemaphorePermit, Semaphore, broadcast, mpsc};
use tokio::task::AbortHandle;
use tokio_util::codec::Framed;

use crate::client_knows::ClientKnows;
use crate::daemon::Daemon;
use crate::dispatch::dispatch;
use crate::errors::Chain;
use crate::origin::{Origin, stays_here};
use crate::plugins::grants::Passage;
use crate::remote::handlers::Caller;
use crate::{resolve, views};

/// Frames waiting to be written; a client that stops reading eventually stalls its senders.
const OUTBOX_DEPTH: usize = 256;
/// Requests one connection may have in progress.
const MAX_IN_FLIGHT: usize = 64;
#[allow(clippy::cast_possible_truncation, reason = "a small constant")]
const ALL_IN_FLIGHT: u32 = MAX_IN_FLIGHT as u32;

type Outbox = mpsc::Sender<Frame>;

/// Tells one client connection from another, for a request that only the connection which
/// started what it finishes may make. Never reused while the daemon runs, and a later one is
/// greater.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct ConnectionId(u64);

static NEXT_CONNECTION: AtomicU64 = AtomicU64::new(1);

impl ConnectionId {
    pub(crate) fn next() -> Self {
        Self(NEXT_CONNECTION.fetch_add(1, Ordering::Relaxed))
    }

    /// The last one given out; what happens now is heard by none after it.
    pub(crate) fn last() -> Self {
        Self(NEXT_CONNECTION.load(Ordering::Relaxed) - 1)
    }

    /// One no real connection gets.
    #[cfg(test)]
    pub(crate) const fn for_tests(id: u64) -> Self {
        Self(u64::MAX - id)
    }
}

pub(crate) async fn serve(
    daemon: Arc<Daemon>,
    framed: Framed<IpcStream, FrameCodec>,
    first: Request,
    hello: Hello,
    origin: &Origin,
) {
    let client = hello.client;
    let knows = ClientKnows::of(&hello);
    let client_version: Arc<str> = hello.version.into();
    let chat = Arc::new(crate::chat::handlers::ChatConnection::new(client));
    let is_local = origin.is_local();
    let caller = Caller {
        client,
        connection: ConnectionId::next(),
        is_local,
        knows,
    };
    let mut gui_client = None;
    let (mut sink, mut frames) = framed.split();
    let (outbox, mut queue) = mpsc::channel::<Frame>(OUTBOX_DEPTH);
    let writer = tokio::spawn(async move {
        while let Some(frame) = queue.recv().await {
            if let Err(error) = sink.send(frame).await {
                tracing::debug!(error = %Chain(&error), "a client connection closed while writing");
                break;
            }
        }
    });
    let in_flight = Arc::new(Semaphore::new(MAX_IN_FLIGHT));
    let mut subscription: Option<AbortHandle> = None;
    let mut next = Some(first);
    loop {
        let request = match next.take() {
            Some(request) => request,
            None => {
                let frame = tokio::select! {
                    () = daemon.closing.cancelled() => break,
                    frame = frames.next() => frame,
                };
                match frame {
                    Some(Ok(Frame::Control(json))) => {
                        match serde_json::from_slice::<Request>(&json) {
                            Ok(request) => request,
                            Err(error) => {
                                tracing::debug!(error = %Chain(&error), "closing a connection that sent an unreadable request");
                                break;
                            }
                        }
                    }
                    Some(Ok(_)) => {
                        tracing::debug!("closing a request connection that sent raw data");
                        break;
                    }
                    Some(Err(error)) => {
                        tracing::debug!(error = %Chain(&error), "a client connection failed");
                        break;
                    }
                    None => break,
                }
            }
        };
        match origin.passage(&request) {
            Passage::Open => {}
            Passage::Refused(error) => {
                answer(&outbox, knows, Response::new(request.id, Err(error))).await;
                continue;
            }
            Passage::Over => break,
        }
        if request.method == method::EventsSubscribe::NAME {
            if let Some(previous) = subscription.take() {
                previous.abort();
            }
            // Counted before the reply, so a sign-in right after it does not open the app. A
            // window on another computer shows nothing to whoever sits at this one.
            if client == ClientKind::Gui && is_local && gui_client.is_none() {
                gui_client = Some(daemon.logins.gui_client());
            }
            subscription = subscribe(&daemon, request, outbox.clone(), is_local, knows).await;
            if subscription.is_none() {
                gui_client = None;
            }
            continue;
        }
        if method::is_stream_method(&request.method) {
            let error = ApiError::invalid_request("stream methods need a connection of their own");
            answer(&outbox, knows, Response::new(request.id, Err(error))).await;
            continue;
        }
        let Some(permit) = room(&in_flight, origin).await else {
            break;
        };
        let daemon = Arc::clone(&daemon);
        let outbox = outbox.clone();
        let client_version = Arc::clone(&client_version);
        let chat = Arc::clone(&chat);
        tokio::spawn(async move {
            let is_shutdown = request.method == method::SystemShutdown::NAME;
            let response = dispatch(&daemon, request, caller, &client_version, &chat).await;
            let is_accepted = matches!(response.body, ResponseBody::Result(_));
            answer(&outbox, knows, response).await;
            if is_shutdown && is_accepted {
                tracing::info!("shutdown requested by a client");
                daemon.shutdown.cancel();
            }
            drop(permit);
        });
    }
    if let Some(subscription) = subscription {
        subscription.abort();
    }
    daemon.notice_window.forget(caller.connection);
    drop(outbox);
    if !is_local {
        // Gone or cut off, it reads no more of what its last requests still answer.
        writer.abort();
    }
    let _ = writer.await;
    // A request that was still under way may have said what a window shows.
    let _all = in_flight.acquire_many(ALL_IN_FLIGHT).await;
    daemon.notice_window.forget(caller.connection);
}

/// Waits until the connection may carry out one more request; `None` when the client is not to
/// be served any more. The requests before it can take long, and a granted session may have
/// ended meanwhile.
pub(crate) async fn room(
    in_flight: &Arc<Semaphore>,
    origin: &Origin,
) -> Option<OwnedSemaphorePermit> {
    let permit = Arc::clone(in_flight).acquire_owned().await.ok()?;
    origin.goes_on().then_some(permit)
}

/// Sends a snapshot (and, to this computer's own clients, a one-time crash notice), answers the
/// request, then forwards events until the connection ends.
async fn subscribe(
    daemon: &Arc<Daemon>,
    request: Request,
    outbox: Outbox,
    is_local: bool,
    knows: ClientKnows,
) -> Option<AbortHandle> {
    let id = request.id;
    let receiver = daemon.events.subscribe();
    match start_subscription(daemon, request, &outbox, is_local).await {
        Ok(filter) => {
            send(&outbox, &Response::new(id, Ok(Value::Null))).await;
            let task = tokio::spawn(forward(
                Arc::clone(daemon),
                receiver,
                filter,
                outbox,
                is_local,
                knows,
            ));
            Some(task.abort_handle())
        }
        Err(error) => {
            answer(&outbox, knows, Response::new(id, Err(error))).await;
            None
        }
    }
}

async fn start_subscription(
    daemon: &Daemon,
    request: Request,
    outbox: &Outbox,
    is_local: bool,
) -> Result<Option<cm_model::InstanceId>, ApiError> {
    let params: SubscribeParams = serde_json::from_value(request.params)
        .map_err(|error| ApiError::invalid_request(format!("invalid parameters: {error}")))?;
    let filter = match params.instance {
        Some(reference) => Some(resolve::instance(daemon, &reference).await?.id),
        None => None,
    };
    let snapshot = views::snapshot(daemon, filter).await?;
    send(outbox, &Event::Snapshot(Box::new(snapshot))).await;
    if !is_local {
        // What is said once is said to the person here.
        return Ok(filter);
    }
    if daemon.take_crash_notice() {
        send(
            outbox,
            &Event::Notice(Notice::new(NoticeCode::DaemonRecovered, None)),
        )
        .await;
    }
    if daemon.take_update_notice() {
        send(
            outbox,
            &Event::Notice(Notice::new(NoticeCode::DaemonUpdated, None)),
        )
        .await;
    }
    for notice in daemon.disk_moves.take_notices() {
        send(outbox, &Event::Notice(notice)).await;
    }
    Ok(filter)
}

async fn forward(
    daemon: Arc<Daemon>,
    mut events: broadcast::Receiver<Event>,
    filter: Option<cm_model::InstanceId>,
    outbox: Outbox,
    is_local: bool,
    knows: ClientKnows,
) {
    loop {
        let event = match events.recv().await {
            Ok(event) => event,
            Err(RecvError::Lagged(skipped)) => {
                tracing::warn!(
                    skipped,
                    "an event subscriber fell behind; sending a fresh snapshot"
                );
                match views::snapshot(&daemon, filter).await {
                    Ok(snapshot) => Event::Snapshot(Box::new(snapshot)),
                    Err(_) => continue,
                }
            }
            Err(RecvError::Closed) => return,
        };
        let is_other_account = matches!(
            (filter, event.instance()),
            (Some(wanted), Some(about)) if wanted != about
        );
        if is_other_account || (!is_local && stays_here(&event)) {
            continue;
        }
        let Some(event) = knows.event(event) else {
            continue;
        };
        if !send(&outbox, &event).await {
            return;
        }
    }
}

/// Sends the answer to a request, as the client can read it.
async fn answer(outbox: &Outbox, knows: ClientKnows, response: Response) {
    send(outbox, &knows.response(response)).await;
}

/// Queues a control message; false once the connection is gone.
async fn send(outbox: &Outbox, message: &impl Serialize) -> bool {
    match Frame::control(message) {
        Ok(frame) => outbox.send(frame).await.is_ok(),
        Err(error) => {
            tracing::error!(error = %Chain(&error), "could not encode a message");
            true
        }
    }
}
