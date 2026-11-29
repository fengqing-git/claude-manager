//! Reads the guest connection on its own task.
//!
//! russh stops reading its transport while it waits to write. When the guest is busy
//! sending at the same time, both sides can end up waiting for the other to read, and every
//! session on the VM freezes. Reading here never waits for russh, up to a byte budget.

use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, ready};

use bytes::{Buf, Bytes};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, ReadBuf, ReadHalf, WriteHalf};
use tokio::sync::{Semaphore, mpsc};

const READ_CHUNK: usize = 64 * 1024;
/// Read but not yet taken by russh. Legitimate traffic stays far below this: the guest can
/// only send what our channel windows allow.
const MAX_BUFFERED: usize = 64 * 1024 * 1024;

pub(crate) struct ReadAhead<S> {
    writer: WriteHalf<S>,
    chunks: mpsc::UnboundedReceiver<io::Result<Bytes>>,
    current: Bytes,
    budget: Arc<Semaphore>,
}

pub(crate) fn read_ahead<S>(io: S) -> ReadAhead<S>
where
    S: AsyncRead + AsyncWrite + Send + 'static,
{
    with_budget(io, MAX_BUFFERED)
}

fn with_budget<S>(io: S, budget: usize) -> ReadAhead<S>
where
    S: AsyncRead + AsyncWrite + Send + 'static,
{
    let (reader, writer) = tokio::io::split(io);
    let (sender, chunks) = mpsc::unbounded_channel();
    let budget = Arc::new(Semaphore::new(budget));
    tokio::spawn(fill(reader, sender, Arc::clone(&budget)));
    ReadAhead {
        writer,
        chunks,
        current: Bytes::new(),
        budget,
    }
}

async fn fill<S: AsyncRead>(
    mut reader: ReadHalf<S>,
    chunks: mpsc::UnboundedSender<io::Result<Bytes>>,
    budget: Arc<Semaphore>,
) {
    let mut buffer = vec![0; READ_CHUNK];
    loop {
        let room = tokio::select! {
            room = Arc::clone(&budget).acquire_many_owned(READ_CHUNK as u32) => room,
            () = chunks.closed() => return,
        };
        let Ok(room) = room else { return };
        let read = tokio::select! {
            read = reader.read(&mut buffer) => read,
            () = chunks.closed() => return,
        };
        match read {
            Ok(0) => return,
            Ok(count) => {
                room.forget();
                budget.add_permits(READ_CHUNK - count);
                if chunks
                    .send(Ok(Bytes::copy_from_slice(&buffer[..count])))
                    .is_err()
                {
                    return;
                }
            }
            Err(error) => {
                let _ = chunks.send(Err(error));
                return;
            }
        }
    }
}

impl<S: AsyncRead> AsyncRead for ReadAhead<S> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if this.current.is_empty() {
            match ready!(this.chunks.poll_recv(cx)) {
                Some(Ok(chunk)) => this.current = chunk,
                Some(Err(error)) => return Poll::Ready(Err(error)),
                None => return Poll::Ready(Ok(())),
            }
        }
        let count = this.current.len().min(buf.remaining());
        buf.put_slice(&this.current[..count]);
        this.current.advance(count);
        this.budget.add_permits(count);
        Poll::Ready(Ok(()))
    }
}

impl<S: AsyncWrite> AsyncWrite for ReadAhead<S> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.get_mut().writer).poll_write(cx, data)
    }

    fn poll_write_vectored(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        data: &[io::IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.get_mut().writer).poll_write_vectored(cx, data)
    }

    fn is_write_vectored(&self) -> bool {
        self.writer.is_write_vectored()
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().writer).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().writer).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::io::{AsyncReadExt, AsyncWriteExt, duplex};

    use super::*;

    #[tokio::test]
    async fn carries_bytes_both_ways_and_passes_on_the_end() {
        let (near, mut far) = duplex(1024);
        let mut wrapped = read_ahead(near);
        wrapped.write_all(b"to guest").await.unwrap();
        let mut received = [0; 8];
        far.read_exact(&mut received).await.unwrap();
        assert_eq!(&received, b"to guest");
        far.write_all(b"to host").await.unwrap();
        drop(far);
        let mut rest = Vec::new();
        wrapped.read_to_end(&mut rest).await.unwrap();
        assert_eq!(rest, b"to host");
    }

    #[tokio::test]
    async fn keeps_reading_while_nobody_takes_the_bytes() {
        let (near, mut far) = duplex(1024);
        let mut wrapped = read_ahead(near);
        let sent = vec![7; 1 << 20];
        tokio::time::timeout(Duration::from_secs(5), far.write_all(&sent))
            .await
            .expect("the far side can write although nothing reads yet")
            .unwrap();
        drop(far);
        let mut received = Vec::new();
        wrapped.read_to_end(&mut received).await.unwrap();
        assert_eq!(received, sent);
    }

    #[tokio::test]
    async fn stops_reading_at_the_budget_until_bytes_are_taken() {
        let (near, mut far) = duplex(1024);
        let mut wrapped = with_budget(near, 2 * READ_CHUNK);
        let sent = vec![1; 8 * READ_CHUNK];
        let writing = tokio::spawn(async move {
            far.write_all(&sent).await.unwrap();
        });
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(!writing.is_finished(), "the budget holds the far side back");
        let mut received = Vec::new();
        wrapped.read_to_end(&mut received).await.unwrap();
        writing.await.unwrap();
        assert_eq!(received.len(), 8 * READ_CHUNK);
    }
}
