//! A TCP relay that delays every chunk by a fixed one-way time in both directions. It
//! buffers without limit, so the only throughput limit it adds is what the delay implies
//! for the protocols on top (window / RTT).

use std::net::SocketAddr;
use std::time::Duration;

use bytes::{Bytes, BytesMut};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;
use tokio::time::Instant;

/// Listens on a free loopback port and relays each connection to `target`.
pub async fn start(target: SocketAddr, one_way: Duration) -> std::io::Result<SocketAddr> {
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    let address = listener.local_addr()?;
    tokio::spawn(async move {
        while let Ok((inbound, _)) = listener.accept().await {
            tokio::spawn(relay(inbound, target, one_way));
        }
    });
    Ok(address)
}

async fn relay(inbound: TcpStream, target: SocketAddr, one_way: Duration) {
    let Ok(outbound) = TcpStream::connect(target).await else {
        return;
    };
    let _ = inbound.set_nodelay(true);
    let _ = outbound.set_nodelay(true);
    let (inbound_read, inbound_write) = inbound.into_split();
    let (outbound_read, outbound_write) = outbound.into_split();
    tokio::join!(
        delayed(inbound_read, outbound_write, one_way),
        delayed(outbound_read, inbound_write, one_way)
    );
}

async fn delayed(mut reader: OwnedReadHalf, mut writer: OwnedWriteHalf, one_way: Duration) {
    let (sender, mut receiver) = mpsc::unbounded_channel::<(Instant, Option<Bytes>)>();
    let reading = async move {
        let mut buffer = BytesMut::new();
        loop {
            buffer.reserve(256 * 1024);
            match reader.read_buf(&mut buffer).await {
                Ok(0) | Err(_) => {
                    let _ = sender.send((Instant::now() + one_way, None));
                    return;
                }
                Ok(_) => {
                    let due = Instant::now() + one_way;
                    if sender.send((due, Some(buffer.split().freeze()))).is_err() {
                        return;
                    }
                }
            }
        }
    };
    let writing = async move {
        while let Some((due, chunk)) = receiver.recv().await {
            // Only wait for chunks still in flight: the timer's millisecond ticks would
            // otherwise cap throughput at one chunk per tick.
            if due > Instant::now() {
                tokio::time::sleep_until(due).await;
            }
            match chunk {
                Some(chunk) => {
                    if writer.write_all(&chunk).await.is_err() {
                        return;
                    }
                }
                None => {
                    let _ = writer.shutdown().await;
                    return;
                }
            }
        }
    };
    tokio::join!(reading, writing);
}
