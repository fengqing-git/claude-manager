use super::wire::{self, Frame};
use std::io;
use std::pin::Pin;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, DuplexStream, ReadBuf};
use tokio::sync::{Semaphore, mpsc};

mod incoming;

pub(super) enum Local {
    Eof(u32),
    Drained(u32),
    Close(u32),
}
pub struct Stream {
    io: DuplexStream,
}
impl AsyncRead for Stream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        out: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_read(cx, out)
    }
}
impl AsyncWrite for Stream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.io).poll_write(cx, bytes)
    }
    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_flush(cx)
    }
    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.io).poll_shutdown(cx)
    }
}
pub(super) struct Channel {
    pub input: Option<incoming::Sender>,
    pub credit: Arc<Semaphore>,
    pub receive_credit: Arc<AtomicUsize>,
    pub local_eof: bool,
    pub remote_eof: bool,
    pub incoming_done: bool,
    tasks: Vec<tokio::task::JoinHandle<()>>,
}
impl Drop for Channel {
    fn drop(&mut self) {
        self.credit.close();
        for task in &self.tasks {
            task.abort();
        }
    }
}

pub(super) fn channel(
    id: u32,
    frames: mpsc::Sender<Frame>,
    events: mpsc::Sender<Local>,
) -> (Stream, Channel) {
    let (io, peer) = tokio::io::duplex(64 * 1024);
    let (mut read, mut write) = tokio::io::split(peer);
    let (input, incoming) = incoming::channel();
    let credit = Arc::new(Semaphore::new(wire::WINDOW));
    let receive_credit = Arc::new(AtomicUsize::new(wire::WINDOW));
    let outbound_credit = credit.clone();
    let outbound_frames = frames.clone();
    let outgoing_events = events.clone();
    let outgoing = tokio::spawn(async move {
        let mut bytes = vec![0; wire::SEND_LIMIT];
        loop {
            let count = match read.read(&mut bytes).await {
                Ok(0) => {
                    let _ = outgoing_events.send(Local::Eof(id)).await;
                    return;
                }
                Ok(count) => count,
                Err(_) => break,
            };
            let Ok(permit) = outbound_credit
                .clone()
                .acquire_many_owned(count as u32)
                .await
            else {
                break;
            };
            permit.forget();
            if outbound_frames
                .send(Frame {
                    kind: wire::DATA,
                    id,
                    data: bytes[..count].to_vec(),
                })
                .await
                .is_err()
            {
                break;
            }
        }
        let _ = outgoing_events.send(Local::Close(id)).await;
    });
    let inbound_credit = receive_credit.clone();
    let inbound_events = events.clone();
    let incoming = tokio::spawn(async move {
        while let Some(bytes) = incoming.recv().await {
            if write.write_all(&bytes).await.is_err() {
                let _ = inbound_events.send(Local::Close(id)).await;
                return;
            }
            inbound_credit.fetch_add(bytes.len(), Ordering::SeqCst);
            if frames
                .send(Frame {
                    kind: wire::CREDIT,
                    id,
                    data: (bytes.len() as u32).to_be_bytes().to_vec(),
                })
                .await
                .is_err()
            {
                return;
            }
        }
        let _ = write.shutdown().await;
        let _ = inbound_events.send(Local::Drained(id)).await;
    });
    (
        Stream { io },
        Channel {
            input: Some(input),
            credit,
            receive_credit,
            local_eof: false,
            remote_eof: false,
            incoming_done: false,
            tasks: vec![outgoing, incoming],
        },
    )
}
