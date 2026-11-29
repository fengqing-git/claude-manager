//! One SFTP session: requests go out through a writer task (whole packets only, so a
//! cancelled caller never leaves half a packet on the channel); a reader task matches
//! replies to waiting requests by id, so any number of requests can be in flight.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use bytes::{Bytes, BytesMut};
use russh::ChannelMsg;
use tokio::sync::{mpsc, oneshot};

use crate::connection::Connection;
use crate::error::Error;
use crate::load::ChannelGuard;
use crate::sftp::codec::{self, Reply, Request};
use crate::sftp::transport::{Reader, Writer};

/// Read and write sizes without `limits@openssh.com`: every server takes 32 KiB writes;
/// bigger reads just come back short.
const DEFAULT_READ: u32 = 64 * 1024;
const DEFAULT_WRITE: u32 = 32 * 1024;
/// We never ask for more than this per request, whatever the server allows.
const MAX_CHUNK: u64 = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Limits {
    pub(crate) read: u32,
    pub(crate) write: u32,
}

#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct Extensions {
    pub(crate) posix_rename: bool,
    pub(crate) fsync: bool,
    pub(crate) limits: bool,
}

pub(crate) struct Session {
    outgoing: mpsc::UnboundedSender<Bytes>,
    state: Arc<Mutex<State>>,
    pub(crate) extensions: Extensions,
    limits: tokio::sync::OnceCell<Limits>,
    limits_reply: Mutex<Option<Pending>>,
}

#[derive(Default)]
struct State {
    next_id: u32,
    waiting: HashMap<u32, oneshot::Sender<Result<Reply, Error>>>,
    is_closed: bool,
}

/// A reply still to come.
pub(crate) struct Pending(oneshot::Receiver<Result<Reply, Error>>);

impl Future for Pending {
    type Output = Result<Reply, Error>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        Pin::new(&mut self.0)
            .poll(cx)
            .map(|reply| reply.unwrap_or(Err(Error::Closed)))
    }
}

impl Session {
    pub(crate) async fn start(connection: &Connection) -> Result<Arc<Self>, Error> {
        let (mut channel, guard) = connection.open_session().await?;
        channel.request_subsystem(true, "sftp").await?;
        // INIT goes out with the subsystem request: one round trip for both.
        channel.data_bytes(Request::init()).await?;
        let mut buffer = BytesMut::new();
        let version = loop {
            match channel.wait().await {
                Some(ChannelMsg::Data { data }) => {
                    buffer.extend_from_slice(&data);
                    if let Some(frame) = codec::take_frame(&mut buffer)? {
                        break frame;
                    }
                }
                Some(ChannelMsg::Failure) => {
                    return Err(Error::unsupported("the server does not offer SFTP"));
                }
                Some(ChannelMsg::Close | ChannelMsg::Eof) | None => {
                    return Err(Error::unsupported("the server ended the SFTP session"));
                }
                Some(_) => continue,
            }
        };
        let extensions = parse_version(version)?;
        let (reader, writer) = channel.split();
        Self::run(
            Reader::Channel(reader),
            Writer::Channel(writer),
            buffer,
            extensions,
            Some(guard),
        )
    }

    /// A session over any byte stream (a local `sftp-server`'s pipes in tests).
    #[cfg(test)]
    pub(crate) async fn over_stream(
        reader: Box<dyn tokio::io::AsyncRead + Send + Unpin>,
        mut writer: Box<dyn tokio::io::AsyncWrite + Send + Unpin>,
    ) -> Result<Arc<Self>, Error> {
        use tokio::io::AsyncWriteExt;
        writer.write_all(&Request::init()).await?;
        let mut stream = Reader::Stream(reader);
        let mut buffer = BytesMut::new();
        let version = loop {
            if let Some(frame) = codec::take_frame(&mut buffer)? {
                break frame;
            }
            if !stream.fill(&mut buffer).await {
                return Err(Error::Closed);
            }
        };
        let extensions = parse_version(version)?;
        Self::run(stream, Writer::Stream(writer), buffer, extensions, None)
    }

    fn run(
        reader: Reader,
        writer: Writer,
        buffer: BytesMut,
        extensions: Extensions,
        guard: Option<ChannelGuard>,
    ) -> Result<Arc<Self>, Error> {
        let state = Arc::new(Mutex::new(State::default()));
        let (outgoing, queue) = mpsc::unbounded_channel();
        tokio::spawn(write_loop(writer, queue));
        tokio::spawn(read_loop(reader, buffer, Arc::clone(&state), guard));
        let session = Arc::new(Self {
            outgoing,
            state,
            extensions,
            limits: tokio::sync::OnceCell::new(),
            limits_reply: Mutex::new(None),
        });
        if extensions.limits {
            let pending = session.send(|id| {
                Request::new(codec::EXTENDED, id, 32)
                    .string(b"limits@openssh.com")
                    .finish()
            })?;
            *lock(&session.limits_reply) = Some(pending);
        }
        Ok(session)
    }

    /// Queues a request; the reply arrives through the returned [`Pending`].
    pub(crate) fn send(&self, build: impl FnOnce(u32) -> Bytes) -> Result<Pending, Error> {
        let (sender, receiver) = oneshot::channel();
        let id = {
            let mut state = lock(&self.state);
            if state.is_closed {
                return Err(Error::Closed);
            }
            let id = state.next_id;
            state.next_id = state.next_id.wrapping_add(1);
            state.waiting.insert(id, sender);
            id
        };
        if self.outgoing.send(build(id)).is_err() {
            lock(&self.state).waiting.remove(&id);
            return Err(Error::Closed);
        }
        Ok(Pending(receiver))
    }

    pub(crate) async fn call(&self, build: impl FnOnce(u32) -> Bytes) -> Result<Reply, Error> {
        self.send(build)?.await
    }

    /// Read and write sizes for this server (waits for the `limits@openssh.com` reply,
    /// which was sent right after the handshake).
    pub(crate) async fn limits(&self) -> Limits {
        *self
            .limits
            .get_or_init(|| async {
                let pending = lock(&self.limits_reply).take();
                let reply = match pending {
                    Some(pending) => pending.await.ok(),
                    None => None,
                };
                match reply {
                    Some(Reply::Extended(body)) => match codec::decode_limits(body) {
                        Ok([_, read, write, _]) => Limits {
                            read: chunk(read, DEFAULT_READ),
                            write: chunk(write, DEFAULT_WRITE),
                        },
                        Err(_) => default_limits(),
                    },
                    _ => default_limits(),
                }
            })
            .await
    }
}

fn default_limits() -> Limits {
    Limits {
        read: DEFAULT_READ,
        write: DEFAULT_WRITE,
    }
}

/// A server limit of 0 means "no limit".
fn chunk(limit: u64, fallback: u32) -> u32 {
    match limit {
        0 => fallback.max(256 * 1024),
        limit => limit.min(MAX_CHUNK) as u32,
    }
}

fn parse_version(mut frame: Bytes) -> Result<Extensions, Error> {
    let (kind, version) = codec::split_header(&mut frame)?;
    if kind != codec::VERSION {
        return Err(Error::invalid_data(
            "the SFTP server did not start with VERSION",
        ));
    }
    if version < 3 {
        return Err(Error::unsupported(format!(
            "the server speaks SFTP version {version}; 3 is needed"
        )));
    }
    let mut extensions = Extensions::default();
    for (name, _) in codec::decode_extensions(frame)? {
        match name.as_str() {
            "posix-rename@openssh.com" => extensions.posix_rename = true,
            "fsync@openssh.com" => extensions.fsync = true,
            "limits@openssh.com" => extensions.limits = true,
            _ => {}
        }
    }
    Ok(extensions)
}

async fn write_loop(mut writer: Writer, mut queue: mpsc::UnboundedReceiver<Bytes>) {
    while let Some(packet) = queue.recv().await {
        if let Err(error) = writer.send(packet).await {
            tracing::debug!(%error, "SFTP channel stopped taking requests");
            break;
        }
    }
    writer.finish().await;
}

async fn read_loop(
    mut reader: Reader,
    mut buffer: BytesMut,
    state: Arc<Mutex<State>>,
    _guard: Option<ChannelGuard>,
) {
    let error = loop {
        if let Err(error) = dispatch(&mut buffer, &state) {
            break error;
        }
        if !reader.fill(&mut buffer).await {
            break Error::Closed;
        }
    };
    if !matches!(error, Error::Closed) {
        tracing::debug!(%error, "SFTP session failed");
    }
    let waiting = {
        let mut state = lock(&state);
        state.is_closed = true;
        std::mem::take(&mut state.waiting)
    };
    for (_, sender) in waiting {
        let _ = sender.send(Err(Error::Closed));
    }
}

fn dispatch(buffer: &mut BytesMut, state: &Mutex<State>) -> Result<(), Error> {
    while let Some(mut frame) = codec::take_frame(buffer)? {
        let (kind, id) = codec::split_header(&mut frame)?;
        let reply = codec::decode_reply(kind, frame);
        let sender = lock(state).waiting.remove(&id);
        match sender {
            Some(sender) => {
                let _ = sender.send(reply);
            }
            None => return Err(Error::invalid_data("SFTP reply to no request")),
        }
    }
    Ok(())
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
