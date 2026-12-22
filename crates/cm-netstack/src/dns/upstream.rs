//! Pipelined DNS over TCP (RFC 7766) to the configured resolvers, through the proxy.

use std::collections::{HashMap, VecDeque};
use std::io;
use std::net::SocketAddrV4;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use futures::{SinkExt, StreamExt, TryFutureExt};
use parking_lot::Mutex;
use tokio::net::tcp::OwnedWriteHalf;
use tokio::sync::{mpsc, oneshot};
use tokio::task::AbortHandle;
use tokio::time::{Instant, sleep, sleep_until};
use tokio_util::codec::{FramedRead, FramedWrite, LengthDelimitedCodec};
use tracing::debug;

use crate::dialer::Dialer;
use crate::race::first_ok;
use crate::socks5::ConnectError;

/// How long one resolver has a question to itself before the next is asked as well.
pub(super) const HEAD_START: Duration = Duration::from_millis(2500);
/// Google's resolvers drop a connection after two idle seconds and Cloudflare's after ten,
/// and word of it can take seconds more to come back through a proxy. A question sent in
/// between is lost, so an idle connection is closed here first.
const IDLE_CLOSE: Duration = Duration::from_millis(1500);
/// Google's resolvers drop a connection after this many answers, with the same consequence.
const QUESTIONS_PER_CONNECTION: usize = 64;
/// A connection that answers nothing for this long, with a question waiting, has stopped
/// working.
const STALE_REQUEST: Duration = Duration::from_secs(5);
/// The same while it has answered nothing yet: many proxies accept a CONNECT first and
/// reach the resolver afterwards, so this wait includes getting there.
const STALE_FIRST_REQUEST: Duration = super::TOTAL_TIMEOUT;
const MAX_MESSAGE_LEN: usize = u16::MAX as usize;

#[derive(Debug, thiserror::Error)]
pub(crate) enum ExchangeError {
    #[error("could not reach the resolver through the proxy")]
    Connect(#[source] ConnectError),
    /// Queued behind a connection attempt that failed.
    #[error("resolver unreachable")]
    Unreachable,
    #[error("resolver connection closed")]
    Closed,
    #[error("no resolver configured")]
    NoResolver,
}

type Reply = oneshot::Sender<Result<Vec<u8>, ExchangeError>>;

pub(crate) struct Upstreams {
    resolvers: Vec<Resolver>,
}

impl Upstreams {
    /// No resolvers at all when there is no proxy to reach them through.
    pub(crate) fn new(addrs: &[SocketAddrV4], dialer: &Arc<Dialer>) -> Self {
        if !dialer.has_upstream() {
            return Self {
                resolvers: Vec::new(),
            };
        }
        let resolvers = addrs
            .iter()
            .map(|&addr| Resolver {
                addr,
                dialer: Arc::clone(dialer),
                connections: Mutex::new(Some(Vec::new())),
            })
            .collect();
        Self { resolvers }
    }

    /// Asks the resolvers in order and returns the first answer. One that is slow is still
    /// listened to after the next has been asked: on a new connection its answer may be the
    /// first to come, and giving up on it would mean starting over.
    pub(crate) async fn exchange(&self, query: &[u8]) -> Result<Vec<u8>, ExchangeError> {
        let attempts = self
            .resolvers
            .iter()
            .map(|resolver| {
                let attempt = resolver.exchange(query).inspect_err(|error| {
                    debug!(resolver = %resolver.addr, %error, "DNS upstream attempt failed");
                });
                (attempt, HEAD_START)
            })
            .collect();
        first_ok(attempts)
            .await
            .unwrap_or(Err(ExchangeError::NoResolver))
    }

    /// Closes every resolver connection for good; nothing new is opened afterwards.
    pub(crate) fn close(&self) {
        for resolver in &self.resolvers {
            resolver.close();
        }
    }
}

impl Drop for Upstreams {
    fn drop(&mut self) {
        self.close();
    }
}

struct Resolver {
    addr: SocketAddrV4,
    dialer: Arc<Dialer>,
    /// `None` once closed, so a late retry cannot reach a replaced proxy.
    connections: Mutex<Option<Vec<Connection>>>,
}

impl Resolver {
    async fn exchange(&self, query: &[u8]) -> Result<Vec<u8>, ExchangeError> {
        let (connection, is_new) = self.pick().ok_or(ExchangeError::Closed)?;
        match ask(&connection, query).await {
            // A pooled connection may have died while idle: retry once on another, which
            // all the questions that were waiting on the dead one share.
            Err(ExchangeError::Closed) if !is_new => {
                let (another, _) = self.pick().ok_or(ExchangeError::Closed)?;
                ask(&another, query).await
            }
            result => result,
        }
    }

    /// The connection to ask one question on, and whether it was opened for that.
    fn pick(&self) -> Option<(mpsc::Sender<Request>, bool)> {
        let mut guard = self.connections.lock();
        let connections = guard.as_mut()?;
        connections.retain(Connection::is_open);
        let usable = connections
            .iter_mut()
            .find(|connection| connection.asked < QUESTIONS_PER_CONNECTION);
        if let Some(connection) = usable {
            connection.asked += 1;
            return Some((connection.requests.clone(), false));
        }
        let connection = Connection::spawn(self.addr, Arc::clone(&self.dialer));
        let requests = connection.requests.clone();
        connections.push(connection);
        Some((requests, true))
    }

    fn close(&self) {
        for connection in self.connections.lock().take().into_iter().flatten() {
            connection.task.abort();
        }
    }
}

struct Connection {
    requests: mpsc::Sender<Request>,
    /// Questions given to it so far, answered or not.
    asked: usize,
    task: AbortHandle,
}

struct Request {
    query: Vec<u8>,
    reply: Reply,
}

impl Connection {
    /// A connection for one question that is about to be asked, and those that follow.
    fn spawn(addr: SocketAddrV4, dialer: Arc<Dialer>) -> Self {
        let (requests, receiver) = mpsc::channel(QUESTIONS_PER_CONNECTION);
        let task = tokio::spawn(run(addr, dialer, receiver)).abort_handle();
        Self {
            requests,
            asked: 1,
            task,
        }
    }

    fn is_open(&self) -> bool {
        !self.requests.is_closed()
    }
}

async fn ask(connection: &mpsc::Sender<Request>, query: &[u8]) -> Result<Vec<u8>, ExchangeError> {
    let (reply, response) = oneshot::channel();
    let request = Request {
        query: query.to_vec(),
        reply,
    };
    connection
        .send(request)
        .await
        .map_err(|_| ExchangeError::Closed)?;
    response.await.map_err(|_| ExchangeError::Closed)?
}

/// One proxied TCP connection, opened when the first request arrives.
async fn run(addr: SocketAddrV4, dialer: Arc<Dialer>, mut requests: mpsc::Receiver<Request>) {
    let Some(first) = requests.recv().await else {
        return;
    };
    let stream = match dialer.connect(addr).await {
        Ok(stream) => stream,
        Err(error) => {
            requests.close();
            let _ = first.reply.send(Err(ExchangeError::Connect(error)));
            // Retrying these would only repeat the same failed connect.
            while let Ok(queued) = requests.try_recv() {
                let _ = queued.reply.send(Err(ExchangeError::Unreachable));
            }
            return;
        }
    };
    let (read, write) = stream.into_split();
    let codec = || {
        LengthDelimitedCodec::builder()
            .length_field_length(2)
            .max_frame_length(MAX_MESSAGE_LEN)
            .new_codec()
    };
    let mut reader = FramedRead::new(read, codec());
    let mut writer = FramedWrite::new(write, codec());
    let mut pipeline = Pipeline::default();
    let mut next = Some(first);
    let mut given = 1;
    let mut answered_at = None;
    loop {
        if let Some(request) = next.take()
            && let Err(error) = pipeline.send(&mut writer, request).await
        {
            debug!(resolver = %addr, %error, "DNS upstream write failed");
            break;
        }
        let stale_at = pipeline.oldest().map(|sent| match answered_at {
            Some(at) => sent.max(at) + STALE_REQUEST,
            None => sent + STALE_FIRST_REQUEST,
        });
        let idle_close = if given < QUESTIONS_PER_CONNECTION {
            IDLE_CLOSE
        } else {
            Duration::ZERO
        };
        tokio::select! {
            request = requests.recv() => match request {
                Some(request) => {
                    given += 1;
                    next = Some(request);
                }
                None => break,
            },
            frame = reader.next() => match frame {
                Some(Ok(frame)) => {
                    if pipeline.complete(&frame)
                        && answered_at.replace(Instant::now()).is_none()
                    {
                        dialer.answered(addr);
                    }
                }
                Some(Err(error)) => {
                    debug!(resolver = %addr, %error, "DNS upstream read failed");
                    break;
                }
                None => break,
            },
            () = sleep(idle_close), if pipeline.len() == 0 => break,
            () = sleep_until(stale_at.unwrap_or_else(Instant::now)), if stale_at.is_some() => {
                debug!(resolver = %addr, "DNS upstream stopped answering");
                break;
            }
        }
    }
    if answered_at.is_none() && pipeline.len() > 0 {
        dialer.unanswered(addr);
    }
    // Close the queue before the waiters are dropped, so retries never pick this
    // connection again; the waiters then observe `Closed`.
    requests.close();
}

/// Requests sent on one connection, matched to answers by our own message IDs.
#[derive(Default)]
struct Pipeline {
    waiting: HashMap<u16, (u64, Reply)>,
    order: VecDeque<(Instant, u16, u64)>,
    next_id: u16,
    sequence: u64,
}

type Writer = FramedWrite<OwnedWriteHalf, LengthDelimitedCodec>;

impl Pipeline {
    fn len(&self) -> usize {
        self.waiting.len()
    }

    async fn send(&mut self, writer: &mut Writer, request: Request) -> io::Result<()> {
        let mut query = request.query;
        if request.reply.is_closed() || query.len() < 2 {
            return Ok(());
        }
        let id = self.free_id();
        query[..2].copy_from_slice(&id.to_be_bytes());
        writer.send(Bytes::from(query)).await?;
        self.sequence += 1;
        self.waiting.insert(id, (self.sequence, request.reply));
        self.order.push_back((Instant::now(), id, self.sequence));
        Ok(())
    }

    /// Hands `response` to the request it answers; false when it answers none.
    fn complete(&mut self, response: &[u8]) -> bool {
        let Some(id) = response
            .get(..2)
            .map(|id| u16::from_be_bytes([id[0], id[1]]))
        else {
            return false;
        };
        let Some((_, reply)) = self.waiting.remove(&id) else {
            return false;
        };
        let _ = reply.send(Ok(response.to_vec()));
        true
    }

    /// When the oldest unanswered request was sent.
    fn oldest(&mut self) -> Option<Instant> {
        while let Some(&(sent, id, sequence)) = self.order.front() {
            if self
                .waiting
                .get(&id)
                .is_some_and(|(seq, _)| *seq == sequence)
            {
                return Some(sent);
            }
            self.order.pop_front();
        }
        None
    }

    fn free_id(&mut self) -> u16 {
        // Terminates: at most QUESTIONS_PER_CONNECTION of the 65536 IDs are in use.
        loop {
            let id = self.next_id;
            self.next_id = self.next_id.wrapping_add(1);
            if !self.waiting.contains_key(&id) {
                return id;
            }
        }
    }
}
