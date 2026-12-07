mod driver;
mod stream;
mod wire;

#[cfg(test)]
mod flow_control_tests;
#[cfg(test)]
mod batch_tests;
#[cfg(test)]
mod tests;

use std::io;
use std::sync::Arc;
use std::time::Duration;
pub use stream::Stream;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{mpsc, oneshot, watch};

pub const VERSION: u32 = 1;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Host,
    Guest,
}
#[derive(Clone, Copy)]
enum HostHelloOrder {
    SendFirst,
    AfterPeer,
}
struct Handshake {
    role: Role,
    identity: String,
    host_order: HostHelloOrder,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Service {
    Ssh,
    Filesystem,
}
impl Service {
    fn byte(self) -> u8 {
        match self {
            Self::Ssh => 1,
            Self::Filesystem => 2,
        }
    }
    fn parse(value: u8) -> io::Result<Self> {
        match value {
            1 => Ok(Self::Ssh),
            2 => Ok(Self::Filesystem),
            _ => Err(wire::protocol("unknown management service")),
        }
    }
}
pub struct Incoming {
    pub service: Service,
    pub stream: Stream,
}
struct Open {
    service: Service,
    reply: oneshot::Sender<io::Result<Stream>>,
}
struct Inner {
    commands: mpsc::Sender<Open>,
    ready: watch::Receiver<bool>,
    closed: watch::Receiver<Option<String>>,
    task: tokio::task::AbortHandle,
}
#[derive(Clone)]
pub struct Endpoint {
    inner: Arc<Inner>,
}
impl Endpoint {
    pub fn start(
        io: impl AsyncRead + AsyncWrite + Unpin + Send + 'static,
        role: Role,
        identity: &str,
    ) -> io::Result<(Self, mpsc::Receiver<Incoming>)> {
        // Under QEMU a write can be lost before the guest opens its port, on both platforms.
        let order = if cfg!(any(windows, target_os = "macos")) {
            HostHelloOrder::AfterPeer
        } else {
            HostHelloOrder::SendFirst
        };
        Self::start_with_hello_order(io, role, identity, order)
    }

    fn start_with_hello_order(
        io: impl AsyncRead + AsyncWrite + Unpin + Send + 'static,
        role: Role,
        identity: &str,
        host_order: HostHelloOrder,
    ) -> io::Result<(Self, mpsc::Receiver<Incoming>)> {
        if identity.is_empty()
            || identity.len() > 128
            || !identity
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        {
            return Err(wire::protocol("invalid management identity"));
        }
        let (commands, receive) = mpsc::channel(32);
        let (ready_send, ready) = watch::channel(false);
        let (closed_send, closed) = watch::channel(None);
        let (incoming, output) = mpsc::channel(32);
        let task = tokio::spawn(driver::run(
            io,
            Handshake {
                role,
                identity: identity.to_owned(),
                host_order,
            },
            receive,
            incoming,
            ready_send,
            closed_send,
        ));
        Ok((
            Self {
                inner: Arc::new(Inner {
                    commands,
                    ready,
                    closed,
                    task: task.abort_handle(),
                }),
            },
            output,
        ))
    }
    pub async fn ready(&self) -> io::Result<()> {
        let mut ready = self.inner.ready.clone();
        let mut closed = self.inner.closed.clone();
        tokio::time::timeout(Duration::from_secs(30),async {
            loop { if *ready.borrow(){return Ok(());} tokio::select! {
                result=ready.changed()=>if result.is_err(){return Err(io::Error::new(io::ErrorKind::BrokenPipe,"management channel closed"));},
                _=closed.changed()=>return Err(io::Error::new(io::ErrorKind::BrokenPipe,"management handshake failed")),
            }}
        }).await.map_err(|_|io::Error::new(io::ErrorKind::TimedOut,"management handshake timed out"))?
    }
    pub async fn open(&self, service: Service) -> io::Result<Stream> {
        self.ready().await?;
        let (reply, result) = oneshot::channel();
        self.inner
            .commands
            .send(Open { service, reply })
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "management channel closed"))?;
        tokio::time::timeout(Duration::from_secs(10), result)
            .await
            .map_err(|_| {
                io::Error::new(io::ErrorKind::TimedOut, "management service did not answer")
            })?
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "management service closed"))?
    }
    pub fn close(&self) {
        self.inner.task.abort();
    }
    pub async fn closed(&self) {
        let mut closed = self.inner.closed.clone();
        if closed.borrow().is_none() {
            let _ = closed.changed().await;
        }
    }
}
