//! Which of the proxy's addresses gets a connection, and how long that takes.

use std::net::{Ipv4Addr, Ipv6Addr};
use std::sync::atomic::{AtomicUsize, Ordering};

use tokio::net::{TcpListener, TcpSocket};
use tokio::time::sleep;

use super::*;

fn client() -> Socks5 {
    Socks5::new(ProxyConfig {
        host: "localhost".into(),
        port: 1080,
        auth: None,
    })
}

fn addr(last: u8) -> SocketAddr {
    SocketAddr::from((Ipv4Addr::new(203, 0, 113, last), 1080))
}

/// Connects to an address that turns out to be the proxy.
async fn open<S, F>(
    client: &Socks5,
    addrs: &[SocketAddr],
    connect: impl Fn(SocketAddr) -> F,
) -> io::Result<S>
where
    F: Future<Output = io::Result<S>>,
{
    let (addr, stream) = client.connect_any(addrs, connect).await?;
    client.remember(addr, true);
    Ok(stream)
}

/// `localhost` as Windows has it: `[::1]` comes first, the proxy listens on 127.0.0.1 only,
/// and being refused by the other one takes two seconds.
struct Localhost {
    client: Socks5,
    addrs: [SocketAddr; 2],
    refused: AtomicUsize,
    _proxy: TcpListener,
}

impl Localhost {
    async fn new() -> Self {
        let proxy = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .expect("bind");
        let v4 = proxy.local_addr().expect("address");
        let v6 = SocketAddr::from((Ipv6Addr::LOCALHOST, v4.port()));
        Self {
            client: client(),
            addrs: [v6, v4],
            refused: AtomicUsize::new(0),
            _proxy: proxy,
        }
    }

    async fn connect(&self) -> io::Result<TcpStream> {
        let connect = |addr: SocketAddr| async move {
            if addr.is_ipv6() {
                self.refused.fetch_add(1, Ordering::SeqCst);
                sleep(Duration::from_secs(2)).await;
                return Err(io::ErrorKind::ConnectionRefused.into());
            }
            TcpStream::connect(addr).await
        };
        open(&self.client, &self.addrs, connect).await
    }
}

#[tokio::test]
async fn an_address_that_is_slow_to_refuse_does_not_hold_up_the_next() {
    let localhost = Localhost::new().await;
    let started = Instant::now();
    let stream = localhost.connect().await.expect("the proxy listens");
    assert!(stream.peer_addr().expect("address").is_ipv4());
    let elapsed = started.elapsed();
    assert!(elapsed < Duration::from_millis(1500), "{elapsed:?}");
}

#[tokio::test]
async fn the_address_that_worked_is_the_only_one_tried_from_then_on() {
    let localhost = Localhost::new().await;
    for _ in 0..5 {
        localhost.connect().await.expect("the proxy listens");
    }
    assert_eq!(localhost.refused.load(Ordering::SeqCst), 1);
}

#[tokio::test(start_paused = true)]
async fn a_distant_proxy_is_not_sent_two_connections_for_every_one() {
    let client = client();
    let attempts = AtomicUsize::new(0);
    let connect = |addr: SocketAddr| {
        let attempts = &attempts;
        async move {
            attempts.fetch_add(1, Ordering::SeqCst);
            sleep(Duration::from_millis(400)).await;
            Ok(addr)
        }
    };
    let addrs = [addr(1), addr(2)];
    for _ in 0..5 {
        assert_eq!(
            open(&client, &addrs, connect).await.expect("accepted"),
            addr(1)
        );
    }
    // Both were tried only while neither was known to work.
    assert_eq!(attempts.load(Ordering::SeqCst), 6);
}

#[tokio::test(start_paused = true)]
async fn an_address_that_stops_working_gives_way_to_another() {
    let client = client();
    let addrs = [addr(1), addr(2)];
    let only = |working: SocketAddr| {
        move |addr: SocketAddr| async move {
            if addr == working {
                Ok(addr)
            } else {
                Err(io::Error::from(io::ErrorKind::ConnectionRefused))
            }
        }
    };
    let started = Instant::now();
    for working in [addr(1), addr(2), addr(2), addr(1)] {
        let connected = open(&client, &addrs, only(working)).await;
        assert_eq!(connected.expect("one address works"), working);
    }
    assert_eq!(started.elapsed(), Duration::ZERO, "waited for nothing");

    let failed = open(&client, &addrs, only(addr(3))).await;
    assert_eq!(
        failed.expect_err("no address works").kind(),
        io::ErrorKind::ConnectionRefused
    );
    let nowhere = open(&client, &[], only(addr(1))).await;
    assert_eq!(
        nowhere.expect_err("no address at all").kind(),
        io::ErrorKind::NotFound
    );
}

#[tokio::test]
async fn an_address_that_accepts_but_is_no_proxy_is_not_tried_first_again() {
    let any_port = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
    let proxy = TcpSocket::new_v4().expect("socket");
    proxy.bind(any_port).expect("bind");
    let stranger = TcpListener::bind(any_port).await.expect("bind");
    let client = client();
    *client.resolved.lock() = Some(Resolved {
        addrs: Arc::from([
            proxy.local_addr().expect("address"),
            stranger.local_addr().expect("address"),
        ]),
        expires: Instant::now() + RESOLVED_TTL,
    });
    tokio::spawn(async move {
        while let Ok(accepted) = stranger.accept().await {
            drop(accepted);
        }
    });
    let dst = SocketAddrV4::new(Ipv4Addr::new(203, 0, 113, 9), 443);

    // The proxy is starting, and meanwhile only the other address accepts connections.
    let error = client.connect(dst).await.expect_err("nobody speaks SOCKS");
    assert!(error.is_proxy_fault(), "{error:?}");

    let proxy = proxy.listen(8).expect("listen");
    tokio::select! {
        accepted = proxy.accept() => drop(accepted.expect("accept")),
        result = client.connect(dst) => panic!("went to the other address: {result:?}"),
    }
}
