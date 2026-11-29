//! The task that owns an open relay socket: it writes what the subsystem queues, reads what the
//! relay sends, pings every 25 seconds and gives the socket up when a pong is 10 seconds late.
//! The subsystem never waits on it: it queues with `try_send` and reads events as they come.

use std::time::Duration;

use futures::{SinkExt, StreamExt};
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;

use super::connect::Stream;

/// Frames waiting to be written, which the subsystem's own pacing keeps well below this.
pub(crate) const OUTGOING_DEPTH: usize = 64;
const INCOMING_DEPTH: usize = 256;
/// A write the relay does not take within this long ends the socket, as it would on the server.
const WRITE_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a closing handshake may take.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Heartbeat {
    pub(crate) interval: Duration,
    pub(crate) timeout: Duration,
}

impl Heartbeat {
    pub(crate) const RELAY: Self = Self {
        interval: Duration::from_secs(25),
        timeout: Duration::from_secs(10),
    };
}

#[derive(Debug)]
pub(crate) enum Outgoing {
    Frame(Vec<u8>),
    /// Answered with [`SocketEvent::Flushed`] once everything before it is written.
    Flush(u64),
    /// Closes with this code after what was queued before it.
    Close(u16),
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum SocketEvent {
    Frame(Vec<u8>),
    Flushed(u64),
    /// The relay closed the socket with `code`, or it was lost without one.
    Closed {
        code: Option<u16>,
        why: &'static str,
    },
}

pub(crate) struct SocketHandle {
    pub(crate) outgoing: mpsc::Sender<Outgoing>,
    pub(crate) incoming: mpsc::Receiver<SocketEvent>,
}

pub(crate) fn spawn<S>(socket: WebSocketStream<S>, heartbeat: Heartbeat) -> SocketHandle
where
    S: Stream + 'static,
{
    let (outgoing, commands) = mpsc::channel(OUTGOING_DEPTH);
    let (events, incoming) = mpsc::channel(INCOMING_DEPTH);
    tokio::spawn(run(socket, heartbeat, commands, events));
    SocketHandle { outgoing, incoming }
}

async fn run<S: Stream>(
    socket: WebSocketStream<S>,
    heartbeat: Heartbeat,
    mut commands: mpsc::Receiver<Outgoing>,
    events: mpsc::Sender<SocketEvent>,
) {
    let (mut sink, mut stream) = socket.split();
    let mut next_ping = Instant::now() + heartbeat.interval;
    let mut pong_due: Option<Instant> = None;
    let mut pings: u64 = 0;
    let ended = loop {
        let wake = pong_due.map_or(next_ping, |due| due.min(next_ping));
        tokio::select! {
            message = stream.next() => match message {
                Some(Ok(Message::Binary(bytes))) => {
                    if events.send(SocketEvent::Frame(bytes.to_vec())).await.is_err() {
                        break None;
                    }
                }
                Some(Ok(Message::Pong(_))) => pong_due = None,
                Some(Ok(Message::Close(frame))) => {
                    let code = frame.map(|frame| u16::from(frame.code));
                    break Some(SocketEvent::Closed { code, why: "closed" });
                }
                // The relay answers pings and sends nothing else; a text message is dropped.
                Some(Ok(Message::Ping(_) | Message::Text(_) | Message::Frame(_))) => {}
                Some(Err(_)) => break Some(lost("read failed")),
                None => break Some(lost("ended")),
            },
            command = commands.recv() => match command {
                Some(Outgoing::Frame(frame)) => {
                    let sent = tokio::time::timeout(
                        WRITE_TIMEOUT,
                        sink.send(Message::Binary(frame.into())),
                    )
                    .await;
                    if !matches!(sent, Ok(Ok(()))) {
                        break Some(lost("write failed"));
                    }
                }
                Some(Outgoing::Flush(token)) => {
                    let flushed = tokio::time::timeout(WRITE_TIMEOUT, sink.flush()).await;
                    if !matches!(flushed, Ok(Ok(()))) {
                        break Some(lost("write failed"));
                    }
                    if events.send(SocketEvent::Flushed(token)).await.is_err() {
                        break None;
                    }
                }
                Some(Outgoing::Close(code)) => {
                    close(&mut sink, code).await;
                    return;
                }
                None => {
                    close(&mut sink, 1000).await;
                    return;
                }
            },
            () = tokio::time::sleep_until(wake) => {
                let now = Instant::now();
                if pong_due.is_some_and(|due| due <= now) {
                    break Some(lost("no pong"));
                }
                if next_ping <= now {
                    pings = pings.wrapping_add(1);
                    let ping = sink.send(Message::Ping(pings.to_be_bytes().to_vec().into()));
                    if !matches!(tokio::time::timeout(WRITE_TIMEOUT, ping).await, Ok(Ok(()))) {
                        break Some(lost("write failed"));
                    }
                    pong_due.get_or_insert(now + heartbeat.timeout);
                    next_ping = now + heartbeat.interval;
                }
            }
        }
    };
    if let Some(event) = ended {
        let _ = events.send(event).await;
    }
}

fn lost(why: &'static str) -> SocketEvent {
    SocketEvent::Closed { code: None, why }
}

async fn close<S: Stream>(
    sink: &mut futures::stream::SplitSink<WebSocketStream<S>, Message>,
    code: u16,
) {
    let frame = CloseFrame {
        code: CloseCode::from(code),
        reason: "".into(),
    };
    let _ = tokio::time::timeout(CLOSE_TIMEOUT, sink.send(Message::Close(Some(frame)))).await;
    let _ = tokio::time::timeout(CLOSE_TIMEOUT, sink.close()).await;
}

#[cfg(test)]
#[path = "pump_tests.rs"]
mod tests;
