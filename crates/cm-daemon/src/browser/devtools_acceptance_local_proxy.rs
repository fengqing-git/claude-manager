use std::io;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;

use cm_netstack::{NetConfig, NetStack, ProxyConfig};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::{JoinHandle, JoinSet};
use tokio_util::sync::CancellationToken;

pub(super) struct Proxy {
    pub(super) network: Arc<NetStack>,
    stop: CancellationToken,
    task: JoinHandle<()>,
}

impl Proxy {
    pub(super) async fn start(public_port: u16) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let proxy_port = listener.local_addr()?.port();
        let stop = CancellationToken::new();
        let cancel = stop.clone();
        let task = tokio::spawn(async move {
            let mut clients = JoinSet::new();
            loop {
                tokio::select! {
                    biased;
                    () = cancel.cancelled() => break,
                    Some(_) = clients.join_next(), if !clients.is_empty() => {},
                    accepted = listener.accept() => {
                        let Ok((stream, peer)) = accepted else { break; };
                        if !peer.ip().is_loopback() || clients.len() >= 64 { continue; }
                        clients.spawn(async move {
                            let _ = tokio::time::timeout(Duration::from_secs(120), relay(stream, public_port)).await;
                        });
                    }
                }
            }
            clients.abort_all();
            while clients.join_next().await.is_some() {}
        });
        Ok(Self {
            network: Arc::new(NetStack::new(NetConfig::new(ProxyConfig {
                host: "127.0.0.1".into(),
                port: proxy_port,
                auth: None,
            }))),
            stop,
            task,
        })
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.stop.cancel();
        self.task.abort();
    }
}

async fn relay(mut stream: TcpStream, port: u16) -> io::Result<()> {
    let mut header = [0; 2];
    stream.read_exact(&mut header).await?;
    if header[0] != 5 || header[1] == 0 || header[1] > 16 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut methods = vec![0; usize::from(header[1])];
    stream.read_exact(&mut methods).await?;
    if !methods.contains(&0) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    stream.write_all(&[5, 0]).await?;
    let mut request = [0; 10];
    stream.read_exact(&mut request).await?;
    if request[..8] != [5, 1, 0, 1, 93, 184, 216, 34]
        || u16::from_be_bytes([request[8], request[9]]) != port
    {
        stream.write_all(&[5, 2, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
        return Ok(());
    }
    let mut own_service = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await?;
    stream.write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 0]).await?;
    tokio::io::copy_bidirectional(&mut stream, &mut own_service).await?;
    Ok(())
}
