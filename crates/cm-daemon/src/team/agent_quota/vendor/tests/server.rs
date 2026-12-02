//! A stand-in vendor on 127.0.0.1: answers each connection with the next scripted reply (the
//! last one repeats), records every request, and counts connections.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use url::Url;

/// What a request carried, header names in lowercase.
#[derive(Debug, Clone)]
pub(super) struct Recorded {
    pub(super) line: String,
    pub(super) headers: Vec<(String, String)>,
    pub(super) body: Vec<u8>,
}

impl Recorded {
    pub(super) fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    pub(super) fn names(&self) -> Vec<&str> {
        let mut names: Vec<&str> = self.headers.iter().map(|(key, _)| key.as_str()).collect();
        names.sort_unstable();
        names
    }
}

#[derive(Clone)]
pub(super) enum Reply {
    /// A status with a JSON body and, when given, a `Date`.
    Json(u16, &'static str, Option<&'static str>),
    /// A redirect to `location`.
    Redirect(String),
    /// A 200 with a Kimi answer padded by `size` bytes, its length given or not: only the cap
    /// can refuse it.
    Large(usize, bool),
    /// Reads the request and never answers.
    Silent,
}

pub(super) struct Server {
    address: std::net::SocketAddr,
    requests: Arc<Mutex<Vec<Recorded>>>,
    connections: Arc<AtomicUsize>,
    task: tokio::task::JoinHandle<()>,
}

impl Server {
    pub(super) async fn start(replies: Vec<Reply>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let connections = Arc::new(AtomicUsize::new(0));
        let task = tokio::spawn({
            let requests = requests.clone();
            let connections = connections.clone();
            async move {
                loop {
                    let Ok((stream, _)) = listener.accept().await else {
                        return;
                    };
                    let index = connections.fetch_add(1, Ordering::SeqCst);
                    let reply = replies[index.min(replies.len() - 1)].clone();
                    let requests = requests.clone();
                    tokio::spawn(async move { serve(stream, reply, &requests).await });
                }
            }
        });
        Self {
            address,
            requests,
            connections,
            task,
        }
    }

    pub(super) fn url(&self) -> Url {
        Url::parse(&format!("http://{}/", self.address)).unwrap()
    }

    pub(super) fn requests(&self) -> Vec<Recorded> {
        self.requests.lock().unwrap().clone()
    }

    pub(super) fn connections(&self) -> usize {
        self.connections.load(Ordering::SeqCst)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn serve(mut stream: TcpStream, reply: Reply, requests: &Mutex<Vec<Recorded>>) {
    let Some(request) = read_request(&mut stream).await else {
        return;
    };
    requests.lock().unwrap().push(request);
    let head = |status: u16, extra: &str| {
        format!("HTTP/1.1 {status} X\r\nConnection: close\r\n{extra}\r\n").into_bytes()
    };
    let bytes = match reply {
        Reply::Json(status, body, date) => {
            let date = date
                .map(|date| format!("Date: {date}\r\n"))
                .unwrap_or_default();
            let mut bytes = head(
                status,
                &format!(
                    "Content-Type: application/json\r\nContent-Length: {}\r\n{date}",
                    body.len()
                ),
            );
            bytes.extend_from_slice(body.as_bytes());
            bytes
        }
        Reply::Redirect(location) => head(
            302,
            &format!("Location: {location}\r\nContent-Length: 0\r\n"),
        ),
        Reply::Large(size, is_announced) => {
            let body = format!(
                r#"{{"usages":{{"limit_5h":{{"used_ratio":0.1}}}},"pad":"{}"}}"#,
                "a".repeat(size)
            );
            let length = if is_announced {
                format!("Content-Length: {}\r\n", body.len())
            } else {
                String::new()
            };
            let mut bytes = head(200, &format!("Content-Type: application/json\r\n{length}"));
            bytes.extend_from_slice(body.as_bytes());
            bytes
        }
        Reply::Silent => {
            std::future::pending::<()>().await;
            return;
        }
    };
    // The client may hang up once it has seen enough.
    let _ = stream.write_all(&bytes).await;
    let _ = stream.shutdown().await;
}

async fn read_request(stream: &mut TcpStream) -> Option<Recorded> {
    let mut buffer = Vec::new();
    let mut chunk = [0_u8; 4096];
    let end = loop {
        if let Some(at) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
            break at;
        }
        let read = stream.read(&mut chunk).await.ok()?;
        if read == 0 {
            return None;
        }
        buffer.extend_from_slice(&chunk[..read]);
    };
    let head = String::from_utf8_lossy(&buffer[..end]).into_owned();
    let mut lines = head.split("\r\n");
    let line = lines.next()?.to_owned();
    let headers: Vec<(String, String)> = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned()))
        .collect();
    let length = headers
        .iter()
        .find(|(name, _)| name == "content-length")
        .and_then(|(_, value)| value.parse::<usize>().ok())
        .unwrap_or(0);
    let mut body = buffer[end + 4..].to_vec();
    while body.len() < length {
        let read = stream.read(&mut chunk).await.ok()?;
        if read == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..read]);
    }
    Some(Recorded {
        line,
        headers,
        body,
    })
}
