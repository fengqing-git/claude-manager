//! Request connections: concurrent requests matched by id, plus pushed events once the client
//! subscribes.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use cm_platform::ipc::Stream as IpcStream;
use cm_proto::method::{self, Method};
use cm_proto::{
    ApiError, ClientKind, Event, Frame, FrameCodec, Notice, NoticeCode, Request, Response,
    ResponseBody, SubscribeParams,
};
use futures::{SinkExt, StreamExt};
use serde::Serialize;
use serde_json::Value;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{Semaphore, broadcast, mpsc};
use tokio::task::AbortHandle;
use tokio_util::codec::Framed;

use crate::daemon::Daemon;
use crate::dispatch::dispatch;
use crate::errors::Chain;
use crate::{resolve, views};

/// Frames waiting to be written; a client that stops reading eventually stalls its senders.
const OUTBOX_DEPTH: usize = 256;
/// Requests one connection may have in progress.
const MAX_IN_FLIGHT: usize = 64;

type Outbox = mpsc::Sender<Frame>;

/// Tells one client connection from another, for a request that only the connection which
/// started what it finishes may make. Never reused while the daemon runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct ConnectionId(u64);

impl ConnectionId {
    pub(crate) fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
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
    client: ClientKind,
    client_version: String,
) {
    let client_version: Arc<str> = client_version.into();
    let chat = Arc::new(crate::chat::handlers::ChatConnection::new(client));
    let connection = ConnectionId::next();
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
        if request.method == method::EventsSubscribe::NAME {
            if let Some(previous) = subscription.take() {
                previous.abort();
            }
            // Counted before the reply, so a sign-in right after it does not open the app.
            if client == ClientKind::Gui && gui_client.is_none() {
                gui_client = Some(daemon.logins.gui_client());
            }
            subscription = subscribe(&daemon, request, outbox.clone()).await;
            if subscription.is_none() {
                gui_client = None;
            }
            continue;
        }
        if method::is_stream_method(&request.method) {
            let error = ApiError::invalid_request("stream methods need a connection of their own");
            send(&outbox, &Response::new(request.id, Err(error))).await;
            continue;
        }
        let Ok(permit) = Arc::clone(&in_flight).acquire_owned().await else {
            break;
        };
        let daemon = Arc::clone(&daemon);
        let outbox = outbox.clone();
        let client_version = Arc::clone(&client_version);
        let chat = Arc::clone(&chat);
        tokio::spawn(async move {
            let is_shutdown = request.method == method::SystemShutdown::NAME;
            let response =
                dispatch(&daemon, request, client, connection, &client_version, &chat).await;
            let is_accepted = matches!(response.body, ResponseBody::Result(_));
            send(&outbox, &response).await;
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
    drop(outbox);
    let _ = writer.await;
}

/// Sends a snapshot (and a one-time crash notice), answers the request, then forwards events
/// until the connection ends.
async fn subscribe(daemon: &Arc<Daemon>, request: Request, outbox: Outbox) -> Option<AbortHandle> {
    let id = request.id;
    let receiver = daemon.events.subscribe();
    match start_subscription(daemon, request, &outbox).await {
        Ok(filter) => {
            send(&outbox, &Response::new(id, Ok(Value::Null))).await;
            let task = tokio::spawn(forward(Arc::clone(daemon), receiver, filter, outbox));
            Some(task.abort_handle())
        }
        Err(error) => {
            send(&outbox, &Response::new(id, Err(error))).await;
            None
        }
    }
}

async fn start_subscription(
    daemon: &Daemon,
    request: Request,
    outbox: &Outbox,
) -> Result<Option<cm_model::InstanceId>, ApiError> {
    let params: SubscribeParams = serde_json::from_value(request.params)
        .map_err(|error| ApiError::invalid_request(format!("invalid parameters: {error}")))?;
    let filter = match params.instance {
        Some(reference) => Some(resolve::instance(daemon, &reference).await?.id),
        None => None,
    };
    let snapshot = views::snapshot(daemon, filter).await?;
    send(outbox, &Event::Snapshot(Box::new(snapshot))).await;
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
    Ok(filter)
}

async fn forward(
    daemon: Arc<Daemon>,
    mut events: broadcast::Receiver<Event>,
    filter: Option<cm_model::InstanceId>,
    outbox: Outbox,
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
        if is_other_account {
            continue;
        }
        if !send(&outbox, &event).await {
            return;
        }
    }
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
