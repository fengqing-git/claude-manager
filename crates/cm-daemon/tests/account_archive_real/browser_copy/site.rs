use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::task::{JoinHandle, JoinSet};
use tokio_util::sync::CancellationToken;

use super::super::{Result, failed};

pub(super) struct Site {
    pub port: u16,
    nonce: String,
    seed_allowed: Arc<AtomicBool>,
    seeded: Arc<AtomicUsize>,
    checked: Arc<AtomicUsize>,
    stop: CancellationToken,
    task: Option<JoinHandle<()>>,
}

impl Site {
    pub async fn start(nonce: String) -> Result<Self> {
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))
            .await
            .map_err(|_| failed("site_bind_failed"))?;
        let port = listener
            .local_addr()
            .map_err(|_| failed("site_address_failed"))?
            .port();
        let stop = CancellationToken::new();
        let seed_allowed = Arc::new(AtomicBool::new(true));
        let seeded = Arc::new(AtomicUsize::new(0));
        let checked = Arc::new(AtomicUsize::new(0));
        let cancel = stop.clone();
        let state = (
            nonce.clone(),
            seed_allowed.clone(),
            seeded.clone(),
            checked.clone(),
        );
        let task = tokio::spawn(async move {
            let mut clients = JoinSet::new();
            loop {
                tokio::select! {
                    () = cancel.cancelled() => break,
                    Some(_) = clients.join_next(), if !clients.is_empty() => {},
                    accepted = listener.accept() => {
                        let Ok((mut stream, peer)) = accepted else { break; };
                        if !peer.ip().is_loopback() || clients.len() >= 32 { continue }
                        let (nonce, allowed, seeded, checked) = state.clone();
                        clients.spawn(async move {
                            let _ = tokio::time::timeout(Duration::from_secs(10), async {
                                let mut raw = Vec::new();
                                while !raw.ends_with(b"\r\n\r\n") && raw.len() < 16384 { raw.push(stream.read_u8().await?); }
                                let request = std::str::from_utf8(&raw).map_err(std::io::Error::other)?;
                                let seed = format!("GET /{nonce}/seed HTTP/1.1\r\n");
                                let app = format!("GET /{nonce}/app HTTP/1.1\r\n");
                                let check = format!("GET /{nonce}/check HTTP/1.1\r\n");
                                let (status, headers, body) = if request.starts_with(&seed) && allowed.swap(false, Ordering::SeqCst) {
                                    seeded.fetch_add(1, Ordering::SeqCst);
                                    ("200 OK", format!("Content-Type: text/html\r\nSet-Cookie: cm_persist={nonce}; Path=/{nonce}/; Max-Age=86400; HttpOnly; SameSite=Strict\r\nSet-Cookie: cm_session={nonce}; Path=/{nonce}/; HttpOnly; SameSite=Strict\r\n"), format!("<!doctype html><body data-fixture='{nonce}'>source setup</body>"))
                                } else if request.starts_with(&app) {
                                    ("200 OK", "Content-Type: text/html\r\n".into(), format!("<!doctype html><body data-fixture='{nonce}'>owned portable browser</body>"))
                                } else if request.starts_with(&check) {
                                    checked.fetch_add(1, Ordering::SeqCst);
                                    let cookies = request.lines().find_map(|line| line.strip_prefix("Cookie: ").or_else(|| line.strip_prefix("cookie: "))).unwrap_or("");
                                    let contains = |name: &str| cookies.split(';').any(|part| part.trim() == format!("{name}={nonce}"));
                                    ("200 OK", "Content-Type: application/json\r\n".into(), json!({"nonce":nonce,"persist":contains("cm_persist"),"session":contains("cm_session")}).to_string())
                                } else { ("404 Not Found", String::new(), String::new()) };
                                stream.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\nCache-Control: no-store\r\n{headers}\r\n{body}", body.len()).as_bytes()).await
                            }).await;
                        });
                    }
                }
            }
            clients.abort_all();
            while clients.join_next().await.is_some() {}
        });
        Ok(Self {
            port,
            nonce,
            seed_allowed,
            seeded,
            checked,
            stop,
            task: Some(task),
        })
    }

    pub fn url(&self, route: &str) -> String {
        format!(
            "http://host.cm.localhost:{}/{}/{route}",
            self.port, self.nonce
        )
    }
    pub fn seal_setup(&self) {
        self.seed_allowed.store(false, Ordering::SeqCst);
    }
    pub fn report(&self) -> serde_json::Value {
        json!({"seedResponses":self.seeded.load(Ordering::SeqCst),"cookieChecks":self.checked.load(Ordering::SeqCst),"seedingDisabled":!self.seed_allowed.load(Ordering::SeqCst)})
    }
    pub async fn close(&mut self) -> Result<()> {
        self.stop.cancel();
        if let Some(task) = self.task.take() {
            tokio::time::timeout(Duration::from_secs(15), task)
                .await
                .map_err(|_| failed("site_close_timeout"))?
                .map_err(|_| failed("site_task_failed"))?;
        }
        Ok(())
    }
}

impl Drop for Site {
    fn drop(&mut self) {
        self.stop.cancel();
    }
}
