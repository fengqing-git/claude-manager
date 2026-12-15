use std::collections::HashMap;
use std::sync::Mutex;

use cm_plugin_channel::ErrorCode;
use pretty_assertions::assert_eq;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};

use super::*;

/// A CA only these tests trust, and a certificate it gave `fetch.example.com` and
/// `other.example.com`; and one `selfsigned.example.com` gave itself.
const TEST_CA: &[u8] = include_bytes!("fixtures/test-ca.der");
const FETCH_CERT: &[u8] = include_bytes!("fixtures/fetch-cert.der");
const FETCH_KEY: &[u8] = include_bytes!("fixtures/fetch-key.der");
const SELF_SIGNED_CERT: &[u8] = include_bytes!("fixtures/self-signed-cert.der");
const SELF_SIGNED_KEY: &[u8] = include_bytes!("fixtures/self-signed-key.der");

type Seen = Arc<Mutex<Vec<String>>>;

fn request(method: &str, url: &str) -> HttpRequest {
    HttpRequest {
        method: method.into(),
        url: url.into(),
        headers: Vec::new(),
        body: None,
    }
}

fn domains() -> Vec<String> {
    [
        "fetch.example.com",
        "other.example.com",
        "selfsigned.example.com",
        "private.example.com",
        "loopback.example.com",
        "mixed.example.com",
        "placeholder.example.com",
    ]
    .map(String::from)
    .to_vec()
}

fn lookup() -> Lookup {
    let ip = |text: &str| -> IpAddr { text.parse().unwrap() };
    let table = HashMap::from([
        ("private.example.com".to_owned(), vec![ip("10.0.0.5")]),
        (
            "loopback.example.com".to_owned(),
            vec![ip("127.0.0.1"), ip("::1")],
        ),
        (
            "mixed.example.com".to_owned(),
            vec![ip("1.1.1.1"), ip("192.168.1.1")],
        ),
        (
            "placeholder.example.com".to_owned(),
            vec![ip("198.18.0.5"), ip("198.19.0.9")],
        ),
        ("proxy.test".to_owned(), vec![ip("127.0.0.1")]),
    ]);
    Lookup::Fixed(Arc::new(table))
}

fn code(outcome: Result<HttpResponse, ApiError>) -> (ErrorCode, Option<String>) {
    let error = outcome.unwrap_err();
    (error.code, error.app_code)
}

fn header<'a>(response: &'a HttpResponse, name: &str) -> Vec<&'a str> {
    response
        .headers
        .iter()
        .filter(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
        .collect()
}

/// A proxy on this computer that answers each CONNECT itself, over TLS with `cert`, as the
/// server asked for. What it is asked is kept in order.
async fn proxy(cert: &[u8], key: &[u8]) -> (String, Seen) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![CertificateDer::from(cert.to_vec())],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.to_vec())),
        )
        .unwrap();
    let acceptor = TlsAcceptor::from(Arc::new(config));
    let seen: Seen = Arc::default();
    let log = Arc::clone(&seen);
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let (acceptor, log) = (acceptor.clone(), Arc::clone(&log));
            tokio::spawn(async move { drop(serve(stream, acceptor, log).await) });
        }
    });
    (format!("http://{address}"), seen)
}

async fn read_head(stream: &mut (impl AsyncRead + Unpin)) -> std::io::Result<String> {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        if stream.read(&mut byte).await? == 0 {
            break;
        }
        head.push(byte[0]);
    }
    Ok(String::from_utf8_lossy(&head).into_owned())
}

fn value_of<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.eq_ignore_ascii_case(name).then(|| value.trim())
    })
}

async fn serve(mut stream: TcpStream, acceptor: TlsAcceptor, seen: Seen) -> std::io::Result<()> {
    let connect = read_head(&mut stream).await?;
    let push = |line: String| seen.lock().unwrap().push(line);
    push(connect.lines().next().unwrap_or_default().to_owned());
    stream
        .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
        .await?;
    let mut tls = acceptor.accept(stream).await?;
    loop {
        let head = read_head(&mut tls).await?;
        if head.is_empty() {
            return Ok(());
        }
        let mut words = head.split_whitespace();
        let (method, target) = (
            words.next().unwrap_or_default(),
            words.next().unwrap_or("/"),
        );
        push(format!("{method} {target}"));
        let length: usize = value_of(&head, "content-length").map_or(0, |n| n.parse().unwrap());
        let mut body = vec![0; length];
        tls.read_exact(&mut body).await?;
        let (path, query) = target.split_once('?').unwrap_or((target, ""));
        let (status, extra, content): (&str, String, Vec<u8>) = match path {
            "/hello" => (
                "200 OK",
                "set-cookie: session=1\r\nx-multi: 1\r\nx-multi: 2\r\n".into(),
                b"hello".to_vec(),
            ),
            "/cookie" => (
                "200 OK",
                String::new(),
                value_of(&head, "cookie").unwrap_or("").into(),
            ),
            "/echo" => (
                "200 OK",
                format!("x-seen: {}\r\n", value_of(&head, "x-test").unwrap_or("")),
                body,
            ),
            "/to" => ("302 Found", format!("location: {query}\r\n"), Vec::new()),
            "/big" => {
                let head = format!(
                    "HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n",
                    MAX_BODY_BYTES + 1
                );
                tls.write_all(head.as_bytes()).await?;
                return Ok(());
            }
            "/stream" => {
                tls.write_all(b"HTTP/1.1 200 OK\r\ntransfer-encoding: chunked\r\n\r\n")
                    .await?;
                let chunk = vec![b'x'; 1024 * 1024];
                for _ in 0..11 {
                    tls.write_all(format!("{:x}\r\n", chunk.len()).as_bytes())
                        .await?;
                    tls.write_all(&chunk).await?;
                    tls.write_all(b"\r\n").await?;
                }
                return Ok(());
            }
            loop_path if loop_path.starts_with("/loop/") => {
                let n: u32 = loop_path["/loop/".len()..].parse().unwrap();
                let next = format!("location: https://fetch.example.com/loop/{}\r\n", n + 1);
                ("302 Found", next, Vec::new())
            }
            _ => ("404 Not Found", String::new(), Vec::new()),
        };
        let response = format!(
            "HTTP/1.1 {status}\r\n{extra}content-length: {}\r\n\r\n",
            content.len()
        );
        tls.write_all(response.as_bytes()).await?;
        tls.write_all(&content).await?;
    }
}

async fn through_proxy(cert: &[u8], key: &[u8]) -> (Network, Seen) {
    let (address, seen) = proxy(cert, key).await;
    let network = Network::with(
        domains(),
        lookup(),
        Route::Proxy(address),
        vec![TEST_CA.to_vec()],
    );
    (network, seen)
}

#[tokio::test]
async fn http_and_other_schemes_are_refused() {
    let network = Network::with(domains(), lookup(), Route::Direct, Vec::new());
    for url in [
        "http://fetch.example.com/",
        "ftp://fetch.example.com/",
        "ws://fetch.example.com/",
    ] {
        assert_eq!(
            code(network.fetch(request("GET", url)).await),
            (ErrorCode::Denied, Some("not_https".into())),
            "{url}"
        );
    }
}

#[tokio::test]
async fn only_the_declared_hosts_by_name_are_reached() {
    let network = Network::with(domains(), lookup(), Route::Direct, Vec::new());
    for url in [
        "https://1.1.1.1/",
        "https://[2606:4700::1111]/",
        "https://127.0.0.1/",
        "https://[::1]/",
        "https://localhost/",
        "https://undeclared.example.org/",
        "https://sub.fetch.example.com/",
        "https://example.com/",
    ] {
        assert_eq!(
            code(network.fetch(request("GET", url)).await),
            (ErrorCode::Denied, Some("domain_not_declared".into())),
            "{url}"
        );
    }
}

#[tokio::test]
async fn names_resolving_to_private_addresses_are_refused() {
    let network = Network::with(domains(), lookup(), Route::Direct, Vec::new());
    for url in [
        "https://private.example.com/",
        "https://loopback.example.com/",
        "https://mixed.example.com/",
    ] {
        assert_eq!(
            code(network.fetch(request("GET", url)).await),
            (ErrorCode::Denied, Some("address_not_public".into())),
            "{url}"
        );
    }
}

#[tokio::test]
async fn stand_ins_of_proxy_programs_and_proxies_themselves_resolve() {
    let guard = Guard {
        domains: Arc::new(domains()),
        lookup: lookup(),
    };
    let resolved: Vec<SocketAddr> = guard
        .resolve("placeholder.example.com".parse().unwrap())
        .await
        .unwrap()
        .collect();
    assert_eq!(
        resolved,
        [
            "198.18.0.5:0".parse().unwrap(),
            "198.19.0.9:0".parse().unwrap()
        ] as [SocketAddr; 2]
    );
    // A proxy's own name is no declared host: its address is not checked.
    let proxy: Vec<SocketAddr> = guard
        .resolve("proxy.test".parse().unwrap())
        .await
        .unwrap()
        .collect();
    assert_eq!(proxy, ["127.0.0.1:0".parse().unwrap()] as [SocketAddr; 1]);
    let refused = guard
        .resolve("private.example.com".parse().unwrap())
        .await
        .err()
        .unwrap();
    assert!(refused.is::<NotPublic>());
}

#[tokio::test]
async fn a_service_with_a_certificate_of_its_own_making_is_refused() {
    let (network, seen) = through_proxy(SELF_SIGNED_CERT, SELF_SIGNED_KEY).await;
    assert_eq!(
        code(
            network
                .fetch(request("GET", "https://selfsigned.example.com/hello"))
                .await
        ),
        (ErrorCode::Unavailable, Some("connect_failed".into()))
    );
    assert_eq!(
        seen.lock().unwrap().as_slice(),
        ["CONNECT selfsigned.example.com:443 HTTP/1.1"]
    );
    // Nor is the right certificate for another name.
    let (network, _) = through_proxy(FETCH_CERT, FETCH_KEY).await;
    assert_eq!(
        code(
            network
                .fetch(request("GET", "https://selfsigned.example.com/hello"))
                .await
        ),
        (ErrorCode::Unavailable, Some("connect_failed".into()))
    );
}

#[tokio::test]
async fn answers_come_back_whole_and_without_cookies_kept() {
    let (network, seen) = through_proxy(FETCH_CERT, FETCH_KEY).await;
    let hello = network
        .fetch(request("GET", "https://FETCH.example.com./hello"))
        .await
        .unwrap();
    assert_eq!((hello.status, hello.body.as_slice()), (200, &b"hello"[..]));
    assert_eq!(header(&hello, "x-multi"), ["1", "2"]);
    let cookie = network
        .fetch(request("GET", "https://fetch.example.com/cookie"))
        .await
        .unwrap();
    assert_eq!(cookie.body, b"");
    let mut echo = request("POST", "https://fetch.example.com/echo");
    echo.headers = vec![("X-Test".into(), "yes".into())];
    echo.body = Some(b"ping".to_vec());
    let echo = network.fetch(echo).await.unwrap();
    assert_eq!(
        (echo.body.as_slice(), header(&echo, "x-seen")),
        (&b"ping"[..], vec!["yes"])
    );
    let missing = network
        .fetch(request("GET", "https://fetch.example.com/missing"))
        .await
        .unwrap();
    assert_eq!(missing.status, 404);
    // The cookie of the first answer went nowhere: the second request had none to echo.
    assert!(
        seen.lock()
            .unwrap()
            .iter()
            .any(|line| line == "GET /cookie")
    );
}

#[tokio::test]
async fn redirects_are_followed_to_declared_https_hosts_only() {
    let (network, _) = through_proxy(FETCH_CERT, FETCH_KEY).await;
    let followed = network
        .fetch(request(
            "GET",
            "https://fetch.example.com/to?https://other.example.com/hello",
        ))
        .await
        .unwrap();
    assert_eq!(
        (followed.status, followed.body.as_slice()),
        (200, &b"hello"[..])
    );
    for elsewhere in [
        "https://undeclared.example.org/hello",
        "http://fetch.example.com/hello",
    ] {
        let url = format!("https://fetch.example.com/to?{elsewhere}");
        let stopped = network.fetch(request("GET", &url)).await.unwrap();
        assert_eq!(
            (stopped.status, header(&stopped, "location")),
            (302, vec![elsewhere])
        );
    }
    let looping = network
        .fetch(request("GET", "https://fetch.example.com/loop/0"))
        .await
        .unwrap();
    assert_eq!(
        (looping.status, header(&looping, "location")),
        (302, vec!["https://fetch.example.com/loop/6"])
    );
}

#[tokio::test]
async fn bodies_have_limits_both_ways() {
    let (network, _) = through_proxy(FETCH_CERT, FETCH_KEY).await;
    for path in ["/big", "/stream"] {
        let url = format!("https://fetch.example.com{path}");
        assert_eq!(
            code(network.fetch(request("GET", &url)).await),
            (ErrorCode::Unavailable, Some("too_large".into())),
            "{path}"
        );
    }
    let mut upload = request("POST", "https://fetch.example.com/echo");
    upload.body = Some(vec![0; MAX_BODY_BYTES + 1]);
    assert_eq!(
        code(network.fetch(upload).await),
        (ErrorCode::Invalid, Some("too_large".into()))
    );
}

#[tokio::test]
async fn requests_plugins_may_not_shape_are_refused() {
    let network = Network::with(domains(), lookup(), Route::Direct, Vec::new());
    let url = "https://fetch.example.com/";
    for (name, value) in [
        ("Host", "elsewhere.example.com"),
        ("Content-Length", "1"),
        ("Transfer-Encoding", "chunked"),
        ("Connection", "close"),
        ("Proxy-Authorization", "Basic eA=="),
        ("X-Ok", "line\r\nbreak"),
        ("bad name", "x"),
    ] {
        let mut shaped = request("GET", url);
        shaped.headers = vec![(name.into(), value.into())];
        assert_eq!(
            code(network.fetch(shaped).await),
            (ErrorCode::Invalid, None),
            "{name}"
        );
    }
    for method in ["TRACE", "CONNECT", "get", ""] {
        assert_eq!(
            code(network.fetch(request(method, url)).await),
            (ErrorCode::Invalid, None),
            "{method}"
        );
    }
    for url in ["not a url", "https://user:secret@fetch.example.com/"] {
        assert_eq!(
            code(network.fetch(request("GET", url)).await),
            (ErrorCode::Invalid, None),
            "{url}"
        );
    }
}
