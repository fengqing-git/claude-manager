//! A relay server in memory: the subsystem dials it through [`MemoryTransport`], and the test
//! answers the upgrade, sends frames and reads what the computer sent.

use std::collections::VecDeque;
use std::io;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use cm_remote::DeviceId;
use futures::{SinkExt, StreamExt};
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio::sync::mpsc;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tokio_tungstenite::tungstenite::http::{HeaderValue, StatusCode};
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use url::Url;

use crate::remote::relay::connect::{BoxedStream, PROTOCOL, Transport};
use crate::remote::relay::frame;

/// Hands each dial's far end to the [`FakeRelay`].
pub(crate) struct MemoryTransport {
    dials: mpsc::UnboundedSender<DuplexStream>,
}

#[async_trait]
impl Transport for MemoryTransport {
    async fn open(&self, _url: &Url) -> io::Result<BoxedStream> {
        let (near, far) = tokio::io::duplex(1 << 20);
        self.dials
            .send(far)
            .map_err(|_| io::Error::from(io::ErrorKind::ConnectionRefused))?;
        Ok(Box::new(near))
    }
}

/// How the next upgrade is answered.
#[derive(Clone)]
pub(crate) enum Answer {
    Upgrade,
    Refuse {
        status: u16,
        code: &'static str,
        retry_after: Option<u64>,
    },
    /// Cuts the connection once the upgrade was asked for and this much was answered.
    Cut(&'static [u8]),
}

/// What a computer's upgrade request carried.
#[derive(Debug, Clone, Default)]
pub(crate) struct Upgrade {
    pub(crate) authorization: Option<String>,
    pub(crate) protocol: Option<String>,
    pub(crate) device: Option<String>,
    pub(crate) app_version: Option<String>,
    pub(crate) platform: Option<String>,
}

pub(crate) struct FakeRelay {
    dials: mpsc::UnboundedReceiver<DuplexStream>,
    answers: Arc<Mutex<VecDeque<Answer>>>,
    pub(crate) upgrades: Arc<Mutex<Vec<Upgrade>>>,
}

pub(crate) fn pair() -> (MemoryTransport, FakeRelay) {
    let (dials, receiver) = mpsc::unbounded_channel();
    (
        MemoryTransport { dials },
        FakeRelay {
            dials: receiver,
            answers: Arc::default(),
            upgrades: Arc::default(),
        },
    )
}

impl FakeRelay {
    /// Answers the next upgrades this way, in order; then upgrades.
    pub(crate) fn answer_next(&self, answer: Answer) {
        lock(&self.answers).push_back(answer);
    }

    pub(crate) fn upgrades(&self) -> Vec<Upgrade> {
        lock(&self.upgrades).clone()
    }

    /// The next dial, answered; `None` when it was refused.
    pub(crate) async fn accept(&mut self) -> Option<RelayConn> {
        let mut stream = self.dials.recv().await.expect("the transport stays");
        let answer = lock(&self.answers).pop_front().unwrap_or(Answer::Upgrade);
        if let Answer::Cut(answered) = answer {
            let mut asked = Vec::new();
            while !asked.ends_with(b"\r\n\r\n") {
                asked.push(stream.read_u8().await.ok()?);
            }
            stream.write_all(answered).await.ok()?;
            return None;
        }
        let upgrades = Arc::clone(&self.upgrades);
        #[allow(
            clippy::result_large_err,
            reason = "the callback type is tungstenite's"
        )]
        let callback = move |request: &Request, mut response: Response| {
            let header = |name: &str| {
                request
                    .headers()
                    .get(name)
                    .and_then(|value| value.to_str().ok())
                    .map(str::to_owned)
            };
            lock(&upgrades).push(Upgrade {
                authorization: header("authorization"),
                protocol: header("sec-websocket-protocol"),
                device: header("x-cm-device"),
                app_version: header("x-cm-app-version"),
                platform: header("x-cm-platform"),
            });
            match answer {
                Answer::Upgrade => {
                    response
                        .headers_mut()
                        .insert("sec-websocket-protocol", HeaderValue::from_static(PROTOCOL));
                    Ok(response)
                }
                Answer::Refuse {
                    status,
                    code,
                    retry_after,
                } => {
                    let body =
                        format!(r#"{{"error":{{"code":"{code}","message":"no","params":{{}}}}}}"#);
                    let mut refusal = ErrorResponse::new(Some(body));
                    *refusal.status_mut() = StatusCode::from_u16(status).expect("a status");
                    if let Some(seconds) = retry_after {
                        refusal
                            .headers_mut()
                            .insert("retry-after", HeaderValue::from(seconds));
                    }
                    Err(refusal)
                }
                Answer::Cut(_) => unreachable!("cut before"),
            }
        };
        let socket = tokio_tungstenite::accept_hdr_async(stream, callback)
            .await
            .ok()?;
        let (sink, mut stream) = socket.split();
        let (sender, received) = mpsc::unbounded_channel();
        // Reading all the time answers the computer's pings, as the relay does.
        let reader = tokio::spawn(async move {
            loop {
                let message = match stream.next().await {
                    Some(Ok(Message::Binary(bytes))) => from_computer(bytes.to_vec()),
                    Some(Ok(Message::Close(close))) => {
                        FromComputer::Closed(close.map(|close| u16::from(close.code)))
                    }
                    Some(Ok(_)) => continue,
                    Some(Err(_)) | None => FromComputer::Closed(None),
                };
                let is_closed = matches!(message, FromComputer::Closed(_));
                if sender.send(message).is_err() || is_closed {
                    return;
                }
            }
        });
        Some(RelayConn {
            sink,
            received,
            reader,
        })
    }

    /// The next dial with the relay's hello and an empty presence.
    pub(crate) async fn connected(&mut self, computer: DeviceId) -> RelayConn {
        let mut conn = self.accept().await.expect("the upgrade is accepted");
        conn.send(frame::server::hello(computer, 65_536, 60)).await;
        conn.send(frame::server::presence(&[])).await;
        conn
    }

    /// Whether the computer dialled again within `wait`.
    pub(crate) async fn dials_within(&mut self, wait: Duration) -> bool {
        tokio::time::timeout(wait, async {
            loop {
                if !self.dials.is_empty() {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .is_ok()
    }
}

pub(crate) struct RelayConn {
    sink: futures::stream::SplitSink<WebSocketStream<DuplexStream>, Message>,
    received: mpsc::UnboundedReceiver<FromComputer>,
    reader: tokio::task::JoinHandle<()>,
}

/// Dropping it cuts the socket off without a close frame, as a lost network does.
impl Drop for RelayConn {
    fn drop(&mut self) {
        self.reader.abort();
    }
}

fn from_computer(bytes: Vec<u8>) -> FromComputer {
    if bytes.first() == Some(&frame::DATA) && bytes.len() > frame::DATA_HEADER {
        let mut to = [0u8; 16];
        to.copy_from_slice(&bytes[1..17]);
        let sequence = u32::from_be_bytes([bytes[17], bytes[18], bytes[19], bytes[20]]);
        return FromComputer::Data {
            to: DeviceId::from_bytes(to),
            sequence,
            payload: bytes[frame::DATA_HEADER..].to_vec(),
        };
    }
    FromComputer::Relay(bytes)
}

/// What the computer sent: a data frame, a status, or the end of the socket.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum FromComputer {
    Data {
        to: DeviceId,
        sequence: u32,
        payload: Vec<u8>,
    },
    Relay(Vec<u8>),
    Closed(Option<u16>),
}

impl RelayConn {
    pub(crate) async fn send(&mut self, frame: Vec<u8>) {
        self.sink
            .send(Message::Binary(frame.into()))
            .await
            .expect("the computer reads");
    }

    /// `payload` from `from`, as the relay passes it on.
    pub(crate) async fn deliver(&mut self, from: DeviceId, payload: &[u8]) {
        self.send(frame::data(from, 1, payload)).await;
    }

    pub(crate) async fn next(&mut self) -> FromComputer {
        self.received
            .recv()
            .await
            .unwrap_or(FromComputer::Closed(None))
    }

    /// The next data frame's destination and payload, skipping relay frames.
    pub(crate) async fn next_data(&mut self) -> (DeviceId, Vec<u8>) {
        loop {
            match self.next().await {
                FromComputer::Data { to, payload, .. } => return (to, payload),
                FromComputer::Relay(_) => {}
                FromComputer::Closed(code) => panic!("the socket closed ({code:?})"),
            }
        }
    }

    /// Closes as the relay would, with `code`.
    pub(crate) async fn close(&mut self, code: u16) {
        let frame = CloseFrame {
            code: code.into(),
            reason: "".into(),
        };
        let _ = self.sink.send(Message::Close(Some(frame))).await;
        let _ = tokio::time::timeout(Duration::from_secs(1), self.received.recv()).await;
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
