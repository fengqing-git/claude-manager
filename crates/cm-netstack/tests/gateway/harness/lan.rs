//! A stand-in for the user's LAN: LAN destinations map to local echo servers, and every
//! dial is recorded, so tests can tell what this computer would have connected to.

use std::collections::{HashMap, HashSet};
use std::io;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use cm_netstack::LanConnector;
use parking_lot::Mutex;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};

#[derive(Default)]
pub struct FakeLan {
    tcp: Mutex<HashMap<SocketAddrV4, SocketAddr>>,
    udp: Mutex<HashMap<SocketAddrV4, SocketAddr>>,
    unreachable: Mutex<HashSet<Ipv4Addr>>,
    answers_pings: Mutex<HashSet<Ipv4Addr>>,
    dials: Mutex<Vec<SocketAddrV4>>,
    pings: Mutex<Vec<Ipv4Addr>>,
}

impl FakeLan {
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// `dst` accepts TCP and echoes what it receives.
    pub async fn echo_tcp(&self, dst: SocketAddrV4) {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        self.tcp
            .lock()
            .insert(dst, listener.local_addr().expect("address"));
        tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                tokio::spawn(async move {
                    let mut buf = vec![0; 64 * 1024];
                    while let Ok(n) = stream.read(&mut buf).await {
                        if n == 0 || stream.write_all(&buf[..n]).await.is_err() {
                            break;
                        }
                    }
                });
            }
        });
    }

    /// `dst` answers every datagram with the same bytes.
    pub async fn echo_udp(&self, dst: SocketAddrV4) {
        let socket = UdpSocket::bind("127.0.0.1:0").await.expect("bind");
        self.udp
            .lock()
            .insert(dst, socket.local_addr().expect("address"));
        tokio::spawn(async move {
            let mut buf = vec![0; 64 * 1024];
            while let Ok((n, from)) = socket.recv_from(&mut buf).await {
                let _ = socket.send_to(&buf[..n], from).await;
            }
        });
    }

    pub fn set_unreachable(&self, host: Ipv4Addr) {
        self.unreachable.lock().insert(host);
    }

    pub fn answer_pings(&self, host: Ipv4Addr) {
        self.answers_pings.lock().insert(host);
    }

    /// Every TCP and UDP destination this computer was asked to reach.
    pub fn dials(&self) -> Vec<SocketAddrV4> {
        self.dials.lock().clone()
    }

    pub fn pings(&self) -> Vec<Ipv4Addr> {
        self.pings.lock().clone()
    }
}

#[async_trait]
impl LanConnector for FakeLan {
    async fn tcp(&self, dst: SocketAddrV4) -> io::Result<TcpStream> {
        self.dials.lock().push(dst);
        if self.unreachable.lock().contains(dst.ip()) {
            return Err(io::ErrorKind::HostUnreachable.into());
        }
        let local = self.tcp.lock().get(&dst).copied();
        match local {
            Some(local) => TcpStream::connect(local).await,
            None => Err(io::ErrorKind::ConnectionRefused.into()),
        }
    }

    async fn udp(&self, dst: SocketAddrV4) -> io::Result<UdpSocket> {
        self.dials.lock().push(dst);
        let local = self
            .udp
            .lock()
            .get(&dst)
            .copied()
            .ok_or(io::ErrorKind::HostUnreachable)?;
        let socket = UdpSocket::bind("127.0.0.1:0").await?;
        socket.connect(local).await?;
        Ok(socket)
    }

    async fn echo(&self, dst: Ipv4Addr, _data: &[u8], _wait: Duration) -> io::Result<bool> {
        self.pings.lock().push(dst);
        Ok(self.answers_pings.lock().contains(&dst))
    }
}
