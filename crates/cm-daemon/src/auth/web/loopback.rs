//! The one-shot HTTP listener on `127.0.0.1` the browser comes back to (RFC 8252 §7.3): a
//! random port, only the request line of `GET /callback?…` is read (bounded in size and time),
//! and every answer is a small page that closes the connection.

use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use zeroize::Zeroizing;

use super::page::Page;

const CALLBACK_PATH: &str = "/callback";
/// Far more than a request line with a code and a state takes.
const MAX_REQUEST: usize = 8 * 1024;
/// A connection that has said nothing by then is closed (a browser's spare connection).
const READ_LIMIT: Duration = Duration::from_secs(10);
const WRITE_LIMIT: Duration = Duration::from_secs(5);
/// Codes the server hands out are far shorter.
const MAX_CODE: usize = 512;
const MAX_ERROR: usize = 64;

pub(super) struct Loopback {
    listener: TcpListener,
    address: SocketAddr,
}

impl Loopback {
    /// Listens on a port the system picks, on the IPv4 loopback address only.
    pub(super) async fn bind() -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let address = listener.local_addr()?;
        Ok(Self { listener, address })
    }

    /// Where the server sends the browser back to.
    pub(super) fn redirect(&self) -> String {
        format!("http://{}{CALLBACK_PATH}", self.address)
    }

    pub(super) async fn accept(&self) -> io::Result<TcpStream> {
        self.listener.accept().await.map(|(stream, _)| stream)
    }
}

/// What the browser brought back to `/callback`. Nothing in it is trusted before the state
/// matched.
#[derive(Default)]
pub(super) struct Callback {
    pub(super) state: Option<String>,
    pub(super) code: Option<Zeroizing<String>>,
    pub(super) error: Option<String>,
}

impl std::fmt::Debug for Callback {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Callback")
            .field("has_state", &self.state.is_some())
            .field("has_code", &self.code.is_some())
            .field("error", &self.error)
            .finish()
    }
}

#[derive(Debug)]
pub(super) enum Request {
    Callback(Callback),
    /// Another path or method, or a callback that names something twice.
    Other,
}

/// Reads one request's head; `None` when the connection closed, said too much, or said
/// nothing in time.
pub(super) async fn read(stream: &mut TcpStream) -> Option<Request> {
    let head = tokio::time::timeout(READ_LIMIT, read_head(stream))
        .await
        .ok()??;
    Some(parse(&head))
}

async fn read_head(stream: &mut TcpStream) -> Option<Zeroizing<Vec<u8>>> {
    let mut head = Zeroizing::new(Vec::with_capacity(1024));
    let mut chunk = [0_u8; 1024];
    loop {
        let read = stream.read(&mut chunk).await.ok()?;
        if read == 0 {
            return None;
        }
        head.extend_from_slice(&chunk[..read]);
        chunk.fill(0);
        if head.len() > MAX_REQUEST {
            return None;
        }
        if head.windows(4).any(|window| window == b"\r\n\r\n") {
            return Some(head);
        }
    }
}

fn parse(head: &[u8]) -> Request {
    let Some(line) = head
        .split(|byte| *byte == b'\n')
        .next()
        .and_then(|line| std::str::from_utf8(line).ok())
    else {
        return Request::Other;
    };
    let mut parts = line.trim_end_matches('\r').split(' ');
    let (Some("GET"), Some(target), Some(version), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Request::Other;
    };
    if !version.starts_with("HTTP/1.") {
        return Request::Other;
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if path != CALLBACK_PATH {
        return Request::Other;
    }
    let mut callback = Callback::default();
    for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
        let slot_taken = match key.as_ref() {
            "state" => callback.state.replace(value.into_owned()).is_some(),
            "code" => callback
                .code
                .replace(Zeroizing::new(value.into_owned()))
                .is_some(),
            "error" => callback.error.replace(value.into_owned()).is_some(),
            _ => false,
        };
        if slot_taken {
            return Request::Other;
        }
    }
    Request::Callback(callback)
}

/// A code worth sending to the server: short, printable, nothing that would need escaping.
pub(super) fn is_plausible_code(code: &str) -> bool {
    !code.is_empty() && code.len() <= MAX_CODE && code.bytes().all(|byte| byte.is_ascii_graphic())
}

/// An error code as the server writes them: short `snake_case`.
pub(super) fn is_plausible_error(error: &str) -> bool {
    !error.is_empty()
        && error.len() <= MAX_ERROR
        && error
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte == b'_')
}

/// Writes `page` and closes the connection; a browser that doesn't read it in time misses it.
pub(super) async fn answer(mut stream: TcpStream, page: Page) {
    let response = page.response();
    let written = tokio::time::timeout(WRITE_LIMIT, async {
        stream.write_all(&response).await?;
        stream.shutdown().await
    })
    .await;
    if !matches!(written, Ok(Ok(()))) {
        tracing::debug!("the browser did not take the sign-in page");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn callback(head: &str) -> Callback {
        match parse(head.as_bytes()) {
            Request::Callback(callback) => callback,
            Request::Other => panic!("not a callback: {head}"),
        }
    }

    #[test]
    fn reads_the_callbacks_query() {
        let found = callback(
            "GET /callback?code=abc%2Fd&state=xyz&other=1 HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n",
        );
        assert_eq!(found.code.as_deref().map(String::as_str), Some("abc/d"));
        assert_eq!(found.state.as_deref(), Some("xyz"));
        assert_eq!(found.error, None);
        let failed = callback("GET /callback?error=access_denied&state=xyz HTTP/1.1\r\n\r\n");
        assert_eq!(failed.error.as_deref(), Some("access_denied"));
        assert!(failed.code.is_none());
        let bare = callback("GET /callback HTTP/1.0\r\n\r\n");
        assert!(bare.state.is_none() && bare.code.is_none() && bare.error.is_none());
        assert!(!format!("{found:?}").contains("abc"));
    }

    #[test]
    fn anything_else_is_not_a_callback() {
        for head in [
            "GET /favicon.ico HTTP/1.1\r\n\r\n",
            "POST /callback?code=a&state=b HTTP/1.1\r\n\r\n",
            "GET /callback/x?code=a&state=b HTTP/1.1\r\n\r\n",
            "GET /callbacks?code=a&state=b HTTP/1.1\r\n\r\n",
            "GET /callback?code=a&state=b HTTP/2\r\n\r\n",
            "GET /callback?code=a&state=b\r\n\r\n",
            "GET  /callback?code=a&state=b HTTP/1.1\r\n\r\n",
            "GET /callback?state=a&state=b&code=c HTTP/1.1\r\n\r\n",
            "GET /callback?code=a&code=b&state=c HTTP/1.1\r\n\r\n",
            "\u{ff}\r\n\r\n",
        ] {
            assert!(matches!(parse(head.as_bytes()), Request::Other), "{head:?}");
        }
    }

    #[test]
    fn codes_and_errors_are_plain_text() {
        assert!(is_plausible_code("cmc_AbC-123._~"));
        assert!(!is_plausible_code(""));
        assert!(!is_plausible_code("a b"));
        assert!(!is_plausible_code(&"a".repeat(MAX_CODE + 1)));
        assert!(is_plausible_error("no_verified_email"));
        assert!(!is_plausible_error("Access Denied"));
        assert!(!is_plausible_error(""));
    }

    #[tokio::test]
    async fn listens_only_on_the_loopback_address_and_bounds_what_it_reads() {
        let loopback = Loopback::bind().await.unwrap();
        assert!(loopback.address.ip().is_loopback());
        let redirect = loopback.redirect();
        assert!(redirect.starts_with("http://127.0.0.1:"), "{redirect}");
        assert!(redirect.ends_with("/callback"));

        let address = loopback.address;
        let sender = tokio::spawn(async move {
            let mut stream = TcpStream::connect(address).await.unwrap();
            let line = format!(
                "GET /callback?state={} HTTP/1.1\r\n",
                "x".repeat(MAX_REQUEST)
            );
            // The listener stops reading before the end; a refused write is fine.
            let _ = stream.write_all(line.as_bytes()).await;
            let _ = stream.write_all(b"\r\n").await;
        });
        let mut stream = loopback.accept().await.unwrap();
        assert!(read(&mut stream).await.is_none());
        sender.await.unwrap();
    }
}
