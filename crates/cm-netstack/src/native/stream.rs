use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncWrite, DuplexStream, ReadBuf, copy_bidirectional_with_sizes};
use tokio::net::TcpStream;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;

use super::Session;
use crate::lan::LanSwitch;
use crate::stats::{Counter, Stats};

const BUFFER: usize = 16 * 1024;

/// Bytes to the proxy, or to a LAN host this computer connected to; TLS framing and
/// certificate checks remain in Chromium.
pub struct NativeStream {
    stream: DuplexStream,
    cancelled: CancellationToken,
    route: Route,
}

/// What a stream depends on: the proxy it went through, or the LAN switch it opened under.
/// A change of either closes the stream.
#[derive(Clone)]
pub(super) enum Route {
    Proxy {
        epoch: watch::Receiver<u64>,
        expected: u64,
    },
    Lan {
        switch: watch::Receiver<LanSwitch>,
        generation: u64,
    },
}

impl Route {
    fn is_current(&self) -> bool {
        match self {
            Self::Proxy { epoch, expected } => *epoch.borrow() == *expected,
            Self::Lan { switch, generation } => switch.borrow().generation == *generation,
        }
    }

    fn is_lan(&self) -> bool {
        matches!(self, Self::Lan { .. })
    }

    /// Resolves on the next change, or when the account's gateway is gone.
    async fn changed(&mut self) {
        let _ = match self {
            Self::Proxy { epoch, .. } => epoch.changed().await,
            Self::Lan { switch, .. } => switch.changed().await,
        };
    }
}

/// `held` stays alive as long as the stream: the account's flow slot and, for LAN
/// streams, its LAN slot.
pub(super) fn start(
    session: &Session,
    socket: TcpStream,
    route: Route,
    held: impl Send + 'static,
) -> NativeStream {
    let (stream, mut bridge) = tokio::io::duplex(BUFFER);
    let cancelled = session.cancelled.child_token();
    let stop = cancelled.clone();
    let mut watched = route.clone();
    let mut socket = CountedStream {
        stream: socket,
        stats: Arc::clone(&session.shared.stats),
        lan: route.is_lan(),
    };
    let future = session.tasks.track_future(async move {
        let _held = held;
        let interrupted = tokio::select! {
            biased;
            () = stop.cancelled() => true,
            () = watched.changed() => true,
            result = copy_bidirectional_with_sizes(&mut bridge, &mut socket, BUFFER, BUFFER) => result.is_err(),
        };
        if interrupted {
            stop.cancel();
        }
    });
    session.shared.runners.spawn(future);
    NativeStream {
        stream,
        cancelled,
        route,
    }
}

impl NativeStream {
    fn check(&self) -> io::Result<()> {
        if self.cancelled.is_cancelled() || !self.route.is_current() {
            Err(io::Error::new(
                io::ErrorKind::ConnectionReset,
                "the native stream closed",
            ))
        } else {
            Ok(())
        }
    }
}

impl Drop for NativeStream {
    fn drop(&mut self) {
        self.cancelled.cancel();
    }
}

impl AsyncRead for NativeStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if let Err(error) = self.check() {
            return Poll::Ready(Err(error));
        }
        Pin::new(&mut self.stream).poll_read(cx, buffer)
    }
}

impl AsyncWrite for NativeStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        if let Err(error) = self.check() {
            return Poll::Ready(Err(error));
        }
        Pin::new(&mut self.stream).poll_write(cx, bytes)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        if let Err(error) = self.check() {
            return Poll::Ready(Err(error));
        }
        Pin::new(&mut self.stream).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}

/// Proxied bytes count as the account's traffic; LAN bytes are counted apart.
struct CountedStream {
    stream: TcpStream,
    stats: Arc<Stats>,
    lan: bool,
}

impl CountedStream {
    fn up(&self) -> &Counter {
        if self.lan {
            &self.stats.lan_bytes_up
        } else {
            &self.stats.bytes_up
        }
    }

    fn down(&self) -> &Counter {
        if self.lan {
            &self.stats.lan_bytes_down
        } else {
            &self.stats.bytes_down
        }
    }
}

impl AsyncRead for CountedStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buffer.filled().len();
        let result = Pin::new(&mut self.stream).poll_read(cx, buffer);
        if let Poll::Ready(Ok(())) = &result {
            self.down().add((buffer.filled().len() - before) as u64);
        }
        result
    }
}

impl AsyncWrite for CountedStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let result = Pin::new(&mut self.stream).poll_write(cx, bytes);
        if let Poll::Ready(Ok(size)) = &result {
            self.up().add(*size as u64);
        }
        result
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(cx)
    }
}
