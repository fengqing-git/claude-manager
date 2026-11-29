use std::io;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cm_model::{BrowserLocalServiceTarget, InstanceId};
use cm_proto::InstanceState;
use tokio::io::{AsyncRead, AsyncWrite, DuplexStream};
use tokio::net::TcpStream;
use tokio_util::sync::{CancellationToken, DropGuard};
use tokio_util::task::TaskTracker;

use super::LocalServices;
use super::policy::{Endpoint, Key, Source, lock};
use crate::instance::InstanceHandle;

const CONNECT_LIMIT: Duration = Duration::from_secs(5);
const DRAIN_LIMIT: Duration = Duration::from_secs(2);
const BUFFER_SIZE: usize = 32 * 1024;

pub(super) async fn open_host(port: u16) -> io::Result<Opened> {
    if port == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid local service port",
        ));
    }
    let destination = SocketAddrV4::new(Ipv4Addr::LOCALHOST, port);
    Ok(Opened {
        stream: Box::new(TcpStream::connect(destination).await?),
        activity: None,
    })
}

/// Only a verified, packaged Core can opt in; legacy endpoints remain closed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum CoreGate {
    #[default]
    Disabled,
    RequestContextV1,
}

impl CoreGate {
    pub(crate) fn from_manifest_version(version: u8) -> Self {
        if version == 1 {
            Self::RequestContextV1
        } else {
            Self::Disabled
        }
    }

    pub(crate) fn verified(self) -> bool {
        self == Self::RequestContextV1
    }
}

pub(crate) trait Transport: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Transport for T {}
pub(crate) type BoxStream = Box<dyn Transport>;

pub(super) struct Opened {
    pub(super) stream: BoxStream,
    pub(super) activity: Option<Box<dyn Send>>,
}

#[async_trait::async_trait]
pub(super) trait Connector: Send + Sync {
    async fn open(&self, endpoint: Endpoint) -> io::Result<Opened>;
}

struct GuestConnector {
    handle: InstanceHandle,
    generation: Option<u64>,
}

#[async_trait::async_trait]
impl Connector for GuestConnector {
    async fn open(&self, endpoint: Endpoint) -> io::Result<Opened> {
        if endpoint.port == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid local service port",
            ));
        }
        match endpoint.target {
            BrowserLocalServiceTarget::Host => open_host(endpoint.port).await,
            BrowserLocalServiceTarget::Guest => {
                if !matches!(self.handle.status().state, InstanceState::Running) {
                    return Err(io::Error::new(
                        io::ErrorKind::NotConnected,
                        "Linux is stopped",
                    ));
                }
                let generation = self.generation.ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::NotConnected,
                        "Linux was not running when the browser opened",
                    )
                })?;
                let account = self.handle.account().ok_or_else(|| {
                    io::Error::new(io::ErrorKind::NotConnected, "Linux is unavailable")
                })?;
                let activity =
                    self.handle.hold().await.map_err(|_| {
                        io::Error::new(io::ErrorKind::NotConnected, "Linux is stopped")
                    })?;
                let stream = account
                    .open_tcp_for_generation(generation, endpoint.port)
                    .await
                    .map_err(|_| {
                        io::Error::new(
                            io::ErrorKind::ConnectionRefused,
                            "the Linux service is unavailable",
                        )
                    })?;
                Ok(Opened {
                    stream: Box::new(stream),
                    activity: Some(Box::new(activity)),
                })
            }
        }
    }
}

struct Session {
    service: Arc<LocalServices>,
    instance: InstanceId,
    connector: Arc<dyn Connector>,
    stop: CancellationToken,
    registration: Mutex<()>,
    tasks: TaskTracker,
}

impl Drop for Session {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}

#[derive(Clone)]
pub(crate) struct Access {
    inner: Arc<Session>,
}

pub(crate) struct LocalStream {
    stream: DuplexStream,
    _cancel: DropGuard,
}

impl Access {
    pub(super) fn new(
        service: Arc<LocalServices>,
        instance: InstanceId,
        guest: InstanceHandle,
        stop: CancellationToken,
    ) -> Self {
        let generation = guest.account().and_then(|account| account.tcp_generation());
        Self::with_connector_and_stop(
            service,
            instance,
            Arc::new(GuestConnector {
                handle: guest,
                generation,
            }),
            stop.child_token(),
        )
    }

    #[cfg(test)]
    pub(super) fn with_connector(
        service: Arc<LocalServices>,
        instance: InstanceId,
        connector: Arc<dyn Connector>,
    ) -> Self {
        let stop = service.stop.child_token();
        Self::with_connector_and_stop(service, instance, connector, stop)
    }

    fn with_connector_and_stop(
        service: Arc<LocalServices>,
        instance: InstanceId,
        connector: Arc<dyn Connector>,
        stop: CancellationToken,
    ) -> Self {
        Self {
            inner: Arc::new(Session {
                stop,
                service,
                instance,
                connector,
                registration: Mutex::new(()),
                tasks: TaskTracker::new(),
            }),
        }
    }

    pub(crate) fn account(&self) -> InstanceId {
        self.inner.instance
    }

    pub(crate) fn check(&self, destination: Endpoint, source: Source) -> io::Result<()> {
        if self.inner.stop.is_cancelled() {
            return Err(closed());
        }
        self.inner
            .service
            .authorize(self.inner.instance, destination, source)
    }

    #[cfg(test)]
    pub(crate) async fn open(&self, destination: Endpoint) -> io::Result<LocalStream> {
        let revision = lock(&self.inner.service.state).revision(self.inner.instance);
        self.open_revision(destination, revision).await
    }

    pub(crate) async fn open_revision(
        &self,
        destination: Endpoint,
        revision: u32,
    ) -> io::Result<LocalStream> {
        let (lease, session_task) = {
            let state = lock(&self.inner.service.state);
            let _registration = lock(&self.inner.registration);
            if self.inner.stop.is_cancelled() {
                return Err(closed());
            }
            if revision == 0 || state.revision(self.inner.instance) != revision {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "the local service policy changed",
                ));
            }
            (
                state.lease(Key {
                    instance: self.inner.instance,
                    endpoint: destination,
                })?,
                self.inner.tasks.token(),
            )
        };
        let mut opened = tokio::select! {
            biased;
            () = self.inner.stop.cancelled() => return Err(closed()),
            () = lease.cancel.cancelled() => return Err(closed()),
            result = tokio::time::timeout(CONNECT_LIMIT, self.inner.connector.open(destination)) => {
                result.map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "the local service timed out"))??
            },
        };
        if lease.cancel.is_cancelled() || self.inner.stop.is_cancelled() {
            return Err(closed());
        }
        let (stream, mut relay) = tokio::io::duplex(BUFFER_SIZE);
        let connection_cancel = lease.cancel.clone();
        let session_cancel = self.inner.stop.clone();
        tokio::spawn(async move {
            let lease = lease;
            let _session_task = session_task;
            let _activity = opened.activity;
            tokio::select! {
                biased;
                () = session_cancel.cancelled() => {},
                () = lease.cancel.cancelled() => {},
                _ = tokio::io::copy_bidirectional(&mut relay, &mut opened.stream) => {},
            }
        });
        Ok(LocalStream {
            stream,
            _cancel: connection_cancel.drop_guard(),
        })
    }

    pub(crate) async fn close(&self) -> io::Result<()> {
        self.cancel();
        tokio::time::timeout(DRAIN_LIMIT, self.inner.tasks.wait())
            .await
            .map_err(|_| {
                io::Error::new(
                    io::ErrorKind::TimedOut,
                    "the local service session did not close",
                )
            })
    }

    pub(crate) fn cancel(&self) {
        let _registration = lock(&self.inner.registration);
        self.inner.stop.cancel();
        self.inner.tasks.close();
    }
}

fn closed() -> io::Error {
    io::Error::new(
        io::ErrorKind::ConnectionAborted,
        "the local service connection is closed",
    )
}

impl AsyncRead for LocalStream {
    fn poll_read(
        self: std::pin::Pin<&mut Self>,
        context: &mut std::task::Context<'_>,
        buffer: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<io::Result<()>> {
        std::pin::Pin::new(&mut self.get_mut().stream).poll_read(context, buffer)
    }
}

impl AsyncWrite for LocalStream {
    fn poll_write(
        self: std::pin::Pin<&mut Self>,
        context: &mut std::task::Context<'_>,
        buffer: &[u8],
    ) -> std::task::Poll<io::Result<usize>> {
        std::pin::Pin::new(&mut self.get_mut().stream).poll_write(context, buffer)
    }

    fn poll_flush(
        self: std::pin::Pin<&mut Self>,
        context: &mut std::task::Context<'_>,
    ) -> std::task::Poll<io::Result<()>> {
        std::pin::Pin::new(&mut self.get_mut().stream).poll_flush(context)
    }

    fn poll_shutdown(
        self: std::pin::Pin<&mut Self>,
        context: &mut std::task::Context<'_>,
    ) -> std::task::Poll<io::Result<()>> {
        std::pin::Pin::new(&mut self.get_mut().stream).poll_shutdown(context)
    }
}
