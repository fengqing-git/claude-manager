use std::io;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use cm_netstack::ProxyConfig;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, Notify};
use tokio::task::{JoinHandle, JoinSet};
use tokio_util::sync::CancellationToken;

pub(crate) struct Proxy {
    address: SocketAddr,
    active: Arc<AtomicUsize>,
    changed: Arc<Notify>,
    targets: Arc<Mutex<Vec<SocketAddrV4>>>,
    stop: CancellationToken,
    task: JoinHandle<()>,
}

struct Active(Arc<AtomicUsize>, Arc<Notify>);

impl Drop for Active {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
        self.1.notify_waiters();
    }
}

impl Proxy {
    pub(crate) async fn start() -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let address = listener.local_addr().unwrap();
        let active = Arc::new(AtomicUsize::new(0));
        let changed = Arc::new(Notify::new());
        let targets = Arc::new(Mutex::new(Vec::new()));
        let stop = CancellationToken::new();
        let cancel = stop.clone();
        let counts = Arc::clone(&active);
        let notify = Arc::clone(&changed);
        let connected = Arc::clone(&targets);
        let task = tokio::spawn(async move {
            let mut clients = JoinSet::new();
            loop {
                tokio::select! {
                    () = cancel.cancelled() => break,
                    stream = listener.accept() => {
                        let (stream, _) = stream.unwrap();
                        counts.fetch_add(1, Ordering::SeqCst);
                        let guard = Active(Arc::clone(&counts), Arc::clone(&notify));
                        let connected = Arc::clone(&connected);
                        clients.spawn(async move {
                            let _guard = guard;
                            let _ = echo(stream, connected).await;
                        });
                    }
                    Some(_) = clients.join_next(), if !clients.is_empty() => {}
                }
            }
            clients.abort_all();
            while clients.join_next().await.is_some() {}
        });
        Self {
            address,
            active,
            changed,
            targets,
            stop,
            task,
        }
    }

    pub(crate) fn config(&self) -> ProxyConfig {
        ProxyConfig {
            host: self.address.ip().to_string(),
            port: self.address.port(),
            auth: None,
        }
    }

    pub(crate) async fn targets(&self) -> Vec<SocketAddrV4> {
        self.targets.lock().await.clone()
    }

    pub(crate) async fn closed(&self) {
        tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                let changed = self.changed.notified();
                if self.active.load(Ordering::SeqCst) == 0 {
                    return;
                }
                changed.await;
            }
        })
        .await
        .unwrap();
    }
}

impl Drop for Proxy {
    fn drop(&mut self) {
        self.stop.cancel();
        self.task.abort();
    }
}

async fn echo(mut stream: TcpStream, targets: Arc<Mutex<Vec<SocketAddrV4>>>) -> io::Result<()> {
    let mut header = [0; 2];
    stream.read_exact(&mut header).await?;
    if header != [5, 1] {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let method = stream.read_u8().await?;
    if method != 0 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    stream.write_all(&[5, 0]).await?;
    let mut request = [0; 10];
    stream.read_exact(&mut request).await?;
    if request[..4] != [5, 1, 0, 1] {
        return Err(io::ErrorKind::InvalidData.into());
    }
    targets.lock().await.push(SocketAddrV4::new(
        Ipv4Addr::new(request[4], request[5], request[6], request[7]),
        u16::from_be_bytes([request[8], request[9]]),
    ));
    stream.write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 0]).await?;
    let (mut reader, mut writer) = stream.split();
    tokio::io::copy(&mut reader, &mut writer).await?;
    writer.shutdown().await
}
