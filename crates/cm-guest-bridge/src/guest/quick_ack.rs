//! The bridge's loopback connection to sshd, acknowledging what sshd sends at once.
//!
//! sshd turns on `TCP_NODELAY` only for sessions with a terminal, so for exec sessions (the
//! desktop's frames, file sends, `cm shell -T`) Nagle holds the last piece of a large message
//! until everything before it is acknowledged. Linux delays that acknowledgement up to 40 ms
//! whenever the bridge has not read the data yet, which happens while the serial port is busy
//! taking the previous message. Linux leaves quick-ACK mode on its own after a while, so it is
//! asked for again after every read.

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;

pub(super) struct QuickAck(pub(super) TcpStream);

impl AsyncRead for QuickAck {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let before = buf.filled().len();
        let polled = Pin::new(&mut self.0).poll_read(cx, buf);
        if matches!(polled, Poll::Ready(Ok(()))) && buf.filled().len() > before {
            // Only a hint to the kernel; the data is relayed either way.
            let _ = self.0.set_quickack(true);
        }
        polled
    }
}

impl AsyncWrite for QuickAck {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.0).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    async fn pair() -> (TcpStream, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (connected, accepted) = tokio::join!(TcpStream::connect(address), listener.accept());
        (connected.unwrap(), accepted.unwrap().0)
    }

    // Only the asking can be checked here: whether a delayed ACK happens depends on timing, so
    // the stall itself was measured end to end on Windows (docs/vm.md).
    #[tokio::test]
    async fn asks_for_quick_acks_after_each_read() {
        let (bridge, mut sshd) = pair().await;
        let mut bridge = QuickAck(bridge);
        bridge.0.set_quickack(false).unwrap();
        sshd.write_all(b"hello").await.unwrap();
        let mut buffer = [0; 5];
        bridge.read_exact(&mut buffer).await.unwrap();
        assert!(bridge.0.quickack().unwrap());
    }
}
