//! How this computer itself reaches a LAN destination: the gateway's only exit besides the
//! proxy, used solely for private addresses of accounts that allow LAN access.

use std::io;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::time::Duration;

use async_trait::async_trait;
use tokio::net::{TcpStream, UdpSocket};

/// Opens host connections to LAN destinations. Callers have checked the destination and
/// the account's switch; implementations only dial.
#[async_trait]
pub trait LanConnector: Send + Sync + 'static {
    async fn tcp(&self, dst: SocketAddrV4) -> io::Result<TcpStream>;

    /// A UDP socket connected to `dst`.
    async fn udp(&self, dst: SocketAddrV4) -> io::Result<UdpSocket>;

    /// Sends one ICMP echo request carrying `data`; true when `dst` answered in time.
    async fn echo(&self, dst: Ipv4Addr, data: &[u8], wait: Duration) -> io::Result<bool>;
}

/// Dials from this computer's own network stack, as any program on it would.
pub(crate) struct HostConnector;

#[async_trait]
impl LanConnector for HostConnector {
    async fn tcp(&self, dst: SocketAddrV4) -> io::Result<TcpStream> {
        let stream = TcpStream::connect(dst).await?;
        stream.set_nodelay(true)?;
        Ok(stream)
    }

    async fn udp(&self, dst: SocketAddrV4) -> io::Result<UdpSocket> {
        let socket = UdpSocket::bind(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, 0)).await?;
        socket.connect(dst).await?;
        Ok(socket)
    }

    async fn echo(&self, dst: Ipv4Addr, data: &[u8], wait: Duration) -> io::Result<bool> {
        super::echo::send(dst, data, wait).await
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    #[tokio::test]
    async fn dials_tcp_and_udp_with_the_host_stack() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let std::net::SocketAddr::V4(addr) = listener.local_addr().expect("addr") else {
            panic!("IPv4 listener");
        };
        let server = tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.expect("accept");
            stream.write_all(b"hi").await.expect("write");
        });
        let mut stream = HostConnector.tcp(addr).await.expect("connect");
        assert!(stream.nodelay().expect("nodelay"));
        let mut greeting = [0; 2];
        stream.read_exact(&mut greeting).await.expect("read");
        assert_eq!(&greeting, b"hi");
        server.await.expect("server");

        let peer = UdpSocket::bind("127.0.0.1:0").await.expect("bind");
        let std::net::SocketAddr::V4(peer_addr) = peer.local_addr().expect("addr") else {
            panic!("IPv4 socket");
        };
        let socket = HostConnector.udp(peer_addr).await.expect("udp");
        socket.send(b"ping").await.expect("send");
        let mut buf = [0; 4];
        let (len, _) = peer.recv_from(&mut buf).await.expect("recv");
        assert_eq!(&buf[..len], b"ping");
    }

    #[tokio::test]
    async fn pings_without_privileges() {
        let answered = HostConnector
            .echo(Ipv4Addr::LOCALHOST, b"cm-netstack", Duration::from_secs(2))
            .await
            .expect("ICMP socket");
        assert!(answered, "loopback did not answer");
    }
}
