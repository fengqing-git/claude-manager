//! Opens a stream connection and turns what arrives on it into a caller's events.

use bytes::Bytes;
use cm_proto::method::{Method, Streaming};
use cm_proto::{ApiError, ErrorCode, Frame, Request, Response, Welcome};
use futures::{SinkExt, StreamExt};
use serde::de::DeserializeOwned;
use tokio::sync::mpsc;

use crate::establish::{self, Connection};
use crate::options::ConnectOptions;
use crate::stream::SessionControl;

const OUTBOX_DEPTH: usize = 64;
/// Output chunks not yet consumed; when full, reading pauses and the session is slowed down.
const EVENT_DEPTH: usize = 32;

/// The events one kind of stream hands its caller.
pub(crate) trait Incoming: Sized + Send + 'static {
    /// What its CONTROL frames carry.
    type Message: DeserializeOwned;
    fn output(bytes: Bytes) -> Self;
    fn errors(bytes: Bytes) -> Self;
    /// `None` for a message this kind of stream does not use.
    fn message(event: Self::Message) -> Option<Self>;
    fn failed(error: ApiError) -> Self;
    /// Nothing follows it.
    fn is_last(&self) -> bool;
}

pub(crate) type Opened<M, E> = (
    <M as Method>::Output,
    Welcome,
    SessionControl,
    mpsc::Receiver<E>,
);

pub(crate) async fn open<M: Streaming, E: Incoming>(
    options: &ConnectOptions,
    params: M::Params,
) -> Result<Opened<M, E>, ApiError> {
    let (accepted, welcome, connection) = open_connection::<M>(options, params).await?;
    let (control, events) = start(connection);
    Ok((accepted, welcome, control, events))
}

/// Connects, sends the stream method, and returns its answer and the connection, which
/// carries the stream from then on.
async fn open_connection<M: Streaming>(
    options: &ConnectOptions,
    params: M::Params,
) -> Result<(M::Output, Welcome, Connection), ApiError> {
    let (mut connection, welcome) = establish::open(options).await?;
    let params = serde_json::to_value(params)
        .map_err(|error| ApiError::invalid_request(error.to_string()))?;
    let request = Request {
        id: 1,
        method: M::NAME.to_owned(),
        params,
    };
    establish::send(&mut connection, &request).await?;
    let accepted = match connection.next().await {
        Some(Ok(frame)) => match frame.decode_control::<Response>() {
            Some(Ok(response)) => response.into_result()?,
            Some(Err(error)) => {
                return Err(ApiError::internal(format!("unexpected answer: {error}")));
            }
            None => return Err(ApiError::internal("unexpected answer")),
        },
        Some(Err(_)) | None => return Err(ApiError::disconnected()),
    };
    let accepted: M::Output = serde_json::from_value(accepted)
        .map_err(|error| ApiError::internal(format!("unexpected answer: {error}")))?;
    Ok((accepted, welcome, connection))
}

fn start<E: Incoming>(connection: Connection) -> (SessionControl, mpsc::Receiver<E>) {
    let (mut sink, mut frames) = connection.split();
    let (outbox, mut queue) = mpsc::channel::<Frame>(OUTBOX_DEPTH);
    tokio::spawn(async move {
        while let Some(frame) = queue.recv().await {
            if sink.send(frame).await.is_err() {
                break;
            }
        }
    });
    let (events, receiver) = mpsc::channel(EVENT_DEPTH);
    tokio::spawn(async move {
        let last = loop {
            // A caller that dropped the events has let go: stop reading, so the connection
            // closes once its controls are gone too, rather than at the next message.
            let frame = tokio::select! {
                frame = frames.next() => frame,
                () = events.closed() => return,
            };
            let event = match frame {
                Some(Ok(Frame::Data(bytes))) => E::output(bytes),
                Some(Ok(Frame::Stderr(bytes))) => E::errors(bytes),
                Some(Ok(frame @ Frame::Control(_))) => match frame.decode_control::<E::Message>() {
                    Some(Ok(message)) => match E::message(message) {
                        Some(event) if event.is_last() => break event,
                        Some(event) => event,
                        None => continue,
                    },
                    Some(Err(error)) => {
                        break E::failed(ApiError::internal(format!(
                            "unexpected stream message: {error}"
                        )));
                    }
                    None => continue,
                },
                Some(Err(error)) => {
                    break E::failed(ApiError::new(ErrorCode::Disconnected, error.to_string()));
                }
                None => break E::failed(ApiError::disconnected()),
            };
            if events.send(event).await.is_err() {
                return;
            }
        };
        let _ = events.send(last).await;
    });
    (SessionControl::new(outbox), receiver)
}
