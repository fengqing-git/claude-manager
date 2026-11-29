//! One signed-in SSH connection (plus the jump connections under it): channels for
//! commands, terminals, port forwards and SFTP.

use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use russh::Disconnect;
use russh::client::{Handle, Msg};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

use crate::connect::handler::ClientHandler;
use crate::error::Error;
use crate::keys::HostKey;
use crate::load::{ChannelGuard, Load};
use crate::platform::Platform;
use crate::process::{self, Process, Pty};
use crate::route::{ConnectOptions, Route};
use crate::sftp::Sftp;

/// A pooled, cheaply cloned connection. The connection ends when the last clone (and every
/// channel on it) is dropped, or on [`Connection::disconnect`].
#[derive(Clone)]
pub struct Connection {
    inner: Arc<Inner>,
}

pub(crate) struct Inner {
    pub(crate) handle: Handle<ClientHandler>,
    pub(crate) load: Arc<Load>,
    pub(crate) server_version: String,
    pub(crate) cipher: String,
    /// Jump connections this one tunnels through; they live as long as it does.
    pub(crate) _jumps: Vec<Connection>,
    /// What the route's transport asked to keep for as long as the connection lives.
    pub(crate) _hold: Option<Arc<dyn std::any::Any + Send + Sync>>,
    pub(crate) tools: tokio::sync::OnceCell<crate::transfer::probe::Tools>,
    /// Set once while opening, before the connection is handed out.
    pub(crate) platform: std::sync::OnceLock<Platform>,
    /// A session channel opened ahead of time, so the next command skips the open round
    /// trip.
    pub(crate) spare: std::sync::Mutex<Option<russh::Channel<Msg>>>,
    pub(crate) is_refilling: std::sync::atomic::AtomicBool,
}

impl std::fmt::Debug for Connection {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Connection")
            .field("server_version", &self.inner.server_version)
            .field("cipher", &self.inner.cipher)
            .field("platform", &self.platform())
            .field("channels", &self.inner.load.channels())
            .field("is_closed", &self.is_closed())
            .finish()
    }
}

#[derive(Debug, Clone)]
pub struct ServerInfo {
    /// The server's identification string, e.g. `"SSH-2.0-OpenSSH_9.6p1 Ubuntu-3ubuntu13"`.
    pub server_version: String,
    pub host_key: HostKey,
    pub platform: Platform,
    /// From starting to connect until signed in.
    pub elapsed: Duration,
}

impl Connection {
    /// Connects along `route` and signs in at every hop.
    pub async fn open(
        route: &Route,
        options: &ConnectOptions,
    ) -> Result<(Connection, ServerInfo), Error> {
        let (connection, mut info) = crate::connect::open(route, options).await?;
        let platform = match crate::platform::from_version(&info.server_version) {
            Some(platform) => platform,
            None => crate::platform::probe(&connection).await,
        };
        let _ = connection.inner.platform.set(platform);
        info.platform = platform;
        connection.refill_spare();
        Ok((connection, info))
    }

    pub(crate) fn from_inner(inner: Inner) -> Self {
        Self {
            inner: Arc::new(inner),
        }
    }

    pub(crate) fn inner(&self) -> &Inner {
        &self.inner
    }

    /// Runs a command to completion.
    pub async fn exec(&self, request: crate::ExecRequest) -> Result<crate::ExecOutput, Error> {
        crate::exec::run(self, request).await
    }

    /// Starts a command; with `pty` it gets a terminal of that size.
    pub async fn spawn(&self, command: &str, pty: Option<Pty>) -> Result<Process, Error> {
        let (channel, guard) = self.open_session().await?;
        if let Some(pty) = &pty {
            channel
                .request_pty(
                    false,
                    &pty.term,
                    u32::from(pty.cols),
                    u32::from(pty.rows),
                    0,
                    0,
                    &[],
                )
                .await?;
        }
        channel.exec(true, command).await?;
        let (reader, writer) = channel.split();
        Ok(process::start(reader, writer, guard))
    }

    /// The user's login shell on a terminal.
    pub async fn shell(&self, pty: Pty) -> Result<Process, Error> {
        let (channel, guard) = self.open_session().await?;
        channel
            .request_pty(
                false,
                &pty.term,
                u32::from(pty.cols),
                u32::from(pty.rows),
                0,
                0,
                &[],
            )
            .await?;
        channel.request_shell(true).await?;
        let (reader, writer) = channel.split();
        Ok(process::start(reader, writer, guard))
    }

    /// A TCP connection from the server to `host:port`.
    pub async fn direct_tcpip(&self, host: &str, port: u16) -> Result<ChannelStream, Error> {
        let guard = ChannelGuard::new(&self.inner.load);
        let channel = self
            .inner
            .handle
            .channel_open_direct_tcpip(host, u32::from(port), "127.0.0.1", 0)
            .await
            .map_err(open_error)?;
        Ok(ChannelStream {
            stream: channel.into_stream(),
            _guard: guard,
        })
    }

    /// A new SFTP session on its own channel.
    pub async fn sftp(&self) -> Result<Sftp, Error> {
        Sftp::start(self).await
    }

    pub fn is_closed(&self) -> bool {
        self.inner.handle.is_closed()
    }

    /// Channels open right now (commands, terminals, forwards, SFTP sessions).
    pub fn open_channels(&self) -> usize {
        self.inner.load.channels()
    }

    /// The negotiated cipher, e.g. `"aes128-gcm@openssh.com"`.
    pub fn cipher(&self) -> &str {
        &self.inner.cipher
    }

    pub fn server_version(&self) -> &str {
        &self.inner.server_version
    }

    /// Whether commands on this server need the Windows wrapping.
    pub fn platform(&self) -> Platform {
        self.inner.platform.get().copied().unwrap_or(Platform::Unix)
    }

    pub async fn disconnect(&self) {
        let _ = self
            .inner
            .handle
            .disconnect(Disconnect::ByApplication, "", "en")
            .await;
    }

    pub(crate) fn idle_for(&self) -> Duration {
        self.inner.load.idle_for()
    }

    pub(crate) fn touch(&self) {
        self.inner.load.touch();
    }

    pub(crate) fn same_as(&self, other: &Connection) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }

    /// One round trip to the server; fails when the connection is gone.
    pub(crate) async fn ping(&self) -> Result<(), Error> {
        self.inner.handle.send_ping().await.map_err(Error::from)
    }

    pub(crate) async fn open_session(&self) -> Result<(russh::Channel<Msg>, ChannelGuard), Error> {
        let guard = ChannelGuard::new(&self.inner.load);
        let spare = lock(&self.inner.spare).take();
        let channel = match spare {
            Some(channel) => channel,
            None => self
                .inner
                .handle
                .channel_open_session()
                .await
                .map_err(open_error)?,
        };
        self.refill_spare();
        Ok((channel, guard))
    }

    /// Opens the next spare session channel in the background (one at a time).
    fn refill_spare(&self) {
        use std::sync::atomic::Ordering;
        if self.is_closed() || self.inner.is_refilling.swap(true, Ordering::AcqRel) {
            return;
        }
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            self.inner.is_refilling.store(false, Ordering::Release);
            return;
        };
        let inner = Arc::downgrade(&self.inner);
        runtime.spawn(async move {
            let Some(strong) = inner.upgrade() else {
                return;
            };
            let opened = strong.handle.channel_open_session().await;
            if let Ok(channel) = opened {
                let extra = lock(&strong.spare).replace(channel);
                // Never expected; an unused channel would otherwise hold a server session.
                if let Some(extra) = extra {
                    let _ = extra.close().await;
                }
            }
            strong.is_refilling.store(false, Ordering::Release);
        });
    }
}

fn lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn open_error(error: russh::Error) -> Error {
    match error {
        russh::Error::ChannelOpenFailure(failure) => {
            Error::channel(format!("channel open refused ({failure:?})"))
        }
        other => Error::from(other),
    }
}

/// A TCP connection tunnelled through the server.
pub struct ChannelStream {
    stream: russh::ChannelStream<Msg>,
    _guard: ChannelGuard,
}

impl std::fmt::Debug for ChannelStream {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ChannelStream")
    }
}

impl AsyncRead for ChannelStream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.get_mut().stream).poll_read(cx, buf)
    }
}

impl AsyncWrite for ChannelStream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        Pin::new(&mut self.get_mut().stream).poll_write(cx, data)
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.get_mut().stream).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.get_mut().stream).poll_shutdown(cx)
    }
}
