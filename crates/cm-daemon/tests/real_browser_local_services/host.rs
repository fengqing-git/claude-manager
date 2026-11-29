use std::net::Ipv4Addr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::task::{JoinHandle, JoinSet};
use tokio_util::sync::CancellationToken;

use super::config::Result;

pub struct Host {
    pub port: u16,
    pub nonce: String,
    hits: Arc<AtomicUsize>,
    stop: CancellationToken,
    task: JoinHandle<()>,
}

impl Host {
    pub async fn start(nonce: String) -> Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .map_err(|error| error.to_string())?;
        let port = listener
            .local_addr()
            .map_err(|error| error.to_string())?
            .port();
        let stop = CancellationToken::new();
        let cancel = stop.clone();
        let hits = Arc::new(AtomicUsize::new(0));
        let observed = Arc::clone(&hits);
        let body = Arc::new(nonce.clone());
        let task = tokio::spawn(async move {
            let mut clients = JoinSet::new();
            loop {
                tokio::select! {
                    () = cancel.cancelled() => break,
                    Some(_) = clients.join_next(), if !clients.is_empty() => {},
                    accepted = listener.accept() => {
                        let Ok((mut stream,peer)) = accepted else { break; };
                        if !peer.ip().is_loopback() || clients.len() >= 32 { continue; }
                    observed.fetch_add(1,Ordering::SeqCst);
                    let body = Arc::clone(&body);
                        clients.spawn(async move { let _ = tokio::time::timeout(Duration::from_secs(10),async {
                            let mut header = Vec::new();
                            while !header.ends_with(b"\r\n\r\n") && header.len() < 8192 { header.push(stream.read_u8().await?); }
                            let route = format!("GET /{body}/asset HTTP/1.1\r\n");
                            let (status,response) = if header.starts_with(route.as_bytes()) { ("200 OK",body.as_str()) } else { ("404 Not Found","") };
                            stream.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\nAccess-Control-Allow-Origin: *\r\n\r\n{response}",response.len()).as_bytes()).await
                        }).await; });
                    }
                }
            }
            clients.abort_all();
            while clients.join_next().await.is_some() {}
        });
        Ok(Self {
            port,
            nonce,
            hits,
            stop,
            task,
        })
    }

    pub fn url(&self) -> String {
        format!(
            "http://host.cm.localhost:{}/{}/asset",
            self.port, self.nonce
        )
    }
    pub fn hits(&self) -> usize {
        self.hits.load(Ordering::SeqCst)
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.stop.cancel();
        self.task.abort();
    }
}
