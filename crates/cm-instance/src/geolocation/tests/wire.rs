use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use cm_netstack::ProxyConfig;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Notify;
use tokio::task::AbortHandle;

#[derive(Clone)]
pub(super) struct Request {
    pub host: String,
    pub domain: bool,
    pub path: String,
    pub at: Instant,
}

pub(super) struct Fixture {
    address: SocketAddr,
    requests: Arc<Mutex<Vec<Request>>>,
    ready: Arc<Notify>,
    accepting: AbortHandle,
}

impl Fixture {
    pub async fn start(status: &str, headers: &[(&str, &str)], body: Vec<u8>) -> Self {
        let mut response = format!(
            "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n",
            body.len()
        );
        for (key, value) in headers {
            response.push_str(&format!("{key}: {value}\r\n"));
        }
        response.push_str("\r\n");
        let mut bytes = response.into_bytes();
        bytes.extend(body);
        Self::launch(Some(bytes)).await
    }

    pub async fn oversized(declared: bool) -> Self {
        let body = vec![b'x'; super::MAX_BODY + 1];
        if declared {
            Self::start("200 OK", &[], body).await
        } else {
            let mut bytes = b"HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n".to_vec();
            bytes.extend(body);
            Self::launch(Some(bytes)).await
        }
    }

    pub async fn stalled() -> Self {
        Self::launch(None).await
    }

    async fn launch(response: Option<Vec<u8>>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let requests = Arc::new(Mutex::new(Vec::new()));
        let ready = Arc::new(Notify::new());
        let task = {
            let requests = Arc::clone(&requests);
            let ready = Arc::clone(&ready);
            tokio::spawn(async move {
                let mut children = tokio::task::JoinSet::new();
                while let Ok((stream, _)) = listener.accept().await {
                    let requests = Arc::clone(&requests);
                    let ready = Arc::clone(&ready);
                    let response = response.clone();
                    children.spawn(async move {
                        let _ = serve(stream, requests, ready, response).await;
                    });
                }
            })
        };
        Self {
            address,
            requests,
            ready,
            accepting: task.abort_handle(),
        }
    }

    pub fn proxy(&self) -> ProxyConfig {
        ProxyConfig {
            host: self.address.ip().to_string(),
            port: self.address.port(),
            auth: None,
        }
    }

    pub fn requests(&self) -> Vec<Request> {
        self.requests.lock().unwrap().clone()
    }

    pub async fn wait_for_request(&self) {
        tokio::time::timeout(std::time::Duration::from_secs(3), self.ready.notified())
            .await
            .unwrap();
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        self.accepting.abort();
    }
}

async fn serve(
    mut stream: TcpStream,
    requests: Arc<Mutex<Vec<Request>>>,
    ready: Arc<Notify>,
    response: Option<Vec<u8>>,
) -> std::io::Result<()> {
    let mut greeting = [0; 2];
    stream.read_exact(&mut greeting).await?;
    let mut methods = vec![0; usize::from(greeting[1])];
    stream.read_exact(&mut methods).await?;
    assert_eq!(greeting[0], 5);
    assert!(methods.contains(&0));
    stream.write_all(&[5, 0]).await?;
    let mut head = [0; 4];
    stream.read_exact(&mut head).await?;
    assert_eq!(head, [5, 1, 0, 3]);
    let mut length = [0];
    stream.read_exact(&mut length).await?;
    let mut host = vec![0; usize::from(length[0])];
    stream.read_exact(&mut host).await?;
    let mut port = [0; 2];
    stream.read_exact(&mut port).await?;
    assert_eq!(u16::from_be_bytes(port), 80);
    stream.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
    let mut bytes = Vec::new();
    while !bytes.ends_with(b"\r\n\r\n") && bytes.len() < 16 * 1024 {
        let mut byte = [0];
        stream.read_exact(&mut byte).await?;
        bytes.push(byte[0]);
    }
    let header = String::from_utf8(bytes).unwrap();
    let path = header.split_whitespace().nth(1).unwrap().to_owned();
    let host = String::from_utf8(host).unwrap();
    requests.lock().unwrap().push(Request {
        host: host.clone(),
        domain: true,
        path,
        at: Instant::now(),
    });
    ready.notify_one();
    let response = if host == "trace.cm-test.invalid" {
        let body = "ip=203.0.113.7\nloc=US\n";
        Some(
            format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .into_bytes(),
        )
    } else {
        response
    };
    match response {
        Some(response) => stream.write_all(&response).await?,
        None => {
            let mut byte = [0];
            let _ = stream.read(&mut byte).await?;
        }
    }
    stream.shutdown().await
}
