//! A local SOCKS5 proxy that answers DNS and serves one website, so a real browser can set and
//! read back real site data with no network. Only the account copy acceptance uses it.

use std::io;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, mpsc};
use tokio::task::JoinHandle;
use url::Url;

use super::smoke_test::{PAGE_ADDRESS, answer_dns, socks_destination};

const ORIGIN: &str = "http://cm-account-copy.example";
const REQUEST_LIMIT: usize = 64 * 1024;
const REPORT_LIMIT: Duration = Duration::from_secs(60);

/// What the browser sent back from the site, comparable across copies of one account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Report {
    pub cookies: Vec<String>,
    pub storage: String,
    pub indexed: String,
    pub canvas: String,
    pub language: String,
}

pub(crate) struct Site {
    port: u16,
    nonce: String,
    reports: Mutex<mpsc::UnboundedReceiver<Report>>,
    task: JoinHandle<()>,
}

impl Drop for Site {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Site {
    pub(crate) async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let nonce = uuid::Uuid::new_v4().simple().to_string();
        let (sender, reports) = mpsc::unbounded_channel();
        let page_nonce = nonce.clone();
        let task = tokio::spawn(async move {
            loop {
                let (client, _) = listener.accept().await.unwrap();
                let (nonce, sender) = (page_nonce.clone(), sender.clone());
                tokio::spawn(async move {
                    let _ = serve(client, &nonce, &sender).await;
                });
            }
        });
        Self {
            port,
            nonce,
            reports: Mutex::new(reports),
            task,
        }
    }

    pub(crate) fn port(&self) -> u16 {
        self.port
    }

    pub(crate) fn nonce(&self) -> &str {
        &self.nonce
    }

    /// Writes a cookie, local storage and IndexedDB, then reports what the browser now holds.
    pub(crate) fn seed_url(&self) -> String {
        format!("{ORIGIN}/seed")
    }

    /// Reports what the browser holds without writing anything.
    pub(crate) fn check_url(&self) -> String {
        format!("{ORIGIN}/check")
    }

    pub(crate) async fn next_report(&self) -> io::Result<Report> {
        tokio::time::timeout(REPORT_LIMIT, self.reports.lock().await.recv())
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "the page did not report"))?
            .ok_or_else(|| io::Error::other("the site stopped"))
    }
}

async fn serve(
    mut client: TcpStream,
    nonce: &str,
    reports: &mpsc::UnboundedSender<Report>,
) -> io::Result<()> {
    let (address, port) = socks_destination(&mut client).await?;
    match port {
        53 => answer_dns(client).await,
        80 if address == PAGE_ADDRESS => serve_request(client, nonce, reports).await,
        _ => Ok(()),
    }
}

async fn serve_request(
    mut client: TcpStream,
    nonce: &str,
    reports: &mpsc::UnboundedSender<Report>,
) -> io::Result<()> {
    let mut request = Vec::new();
    let mut block = [0u8; 4096];
    while !request.windows(4).any(|part| part == b"\r\n\r\n") {
        if request.len() > REQUEST_LIMIT {
            return Err(io::Error::other("the request is too long"));
        }
        let size = client.read(&mut block).await?;
        if size == 0 {
            return Ok(());
        }
        request.extend_from_slice(&block[..size]);
    }
    let request = String::from_utf8_lossy(&request);
    let target = request
        .lines()
        .next()
        .and_then(|line| line.split(' ').nth(1))
        .unwrap_or("/");
    let url = Url::parse(&format!("{ORIGIN}{target}")).map_err(io::Error::other)?;
    let response = match url.path() {
        "/seed" => page(
            &format!(
                "Set-Cookie: cm_login={nonce}; Path=/; Max-Age=604800; HttpOnly\r\n\
                 Set-Cookie: cm_session={nonce}; Path=/\r\n"
            ),
            &format!("\"{nonce}\""),
        ),
        "/check" => page("", "null"),
        "/report" => {
            let value = |wanted: &str| {
                url.query_pairs()
                    .find(|(name, _)| name == wanted)
                    .map_or_else(String::new, |(_, value)| value.into_owned())
            };
            let mut cookies: Vec<String> = request
                .lines()
                .find_map(|line| line.strip_prefix("Cookie: "))
                .unwrap_or("")
                .split("; ")
                .filter(|cookie| !cookie.is_empty())
                .map(str::to_owned)
                .collect();
            cookies.sort();
            let _ = reports.send(Report {
                cookies,
                storage: value("storage"),
                indexed: value("indexed"),
                canvas: value("canvas"),
                language: value("language"),
            });
            "HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n".to_owned()
        }
        _ => "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned(),
    };
    client.write_all(response.as_bytes()).await
}

fn page(headers: &str, seed: &str) -> String {
    let body = PAGE.replace("__SEED__", seed);
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n\
         Cache-Control: no-store\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

const PAGE: &str = r#"<!doctype html><meta charset="utf-8"><title>CM account copy</title>
<canvas width="240" height="60"></canvas><script>
const seed = __SEED__;
(async () => {
  if (seed) localStorage.setItem('cm_copy', seed);
  const database = await new Promise((resolve, reject) => {
    const request = indexedDB.open('cm_copy', 1);
    request.onupgradeneeded = () => request.result.createObjectStore('values');
    request.onerror = () => reject(request.error);
    request.onsuccess = () => resolve(request.result);
  });
  const indexed = await new Promise((resolve, reject) => {
    const transaction = database.transaction('values', 'readwrite');
    const values = transaction.objectStore('values');
    if (seed) values.put(seed, 'copy');
    const read = values.get('copy');
    transaction.oncomplete = () => resolve(read.result || '');
    transaction.onerror = () => reject(transaction.error);
  });
  const canvas = document.querySelector('canvas');
  const drawing = canvas.getContext('2d');
  drawing.fillStyle = '#336699';
  drawing.fillRect(0, 0, 40, 20);
  drawing.font = '16px sans-serif';
  drawing.fillText('Claude Manager 帳號副本', 4, 40);
  let hash = 2166136261;
  for (const letter of canvas.toDataURL()) {
    hash = Math.imul(hash ^ letter.charCodeAt(0), 16777619);
  }
  const report = new URLSearchParams({
    storage: localStorage.getItem('cm_copy') || '',
    indexed,
    canvas: (hash >>> 0).toString(16),
    language: navigator.language,
  });
  await fetch('/report?' + report, { cache: 'no-store' });
})().catch(() => fetch('/report?storage=failed'));
</script>"#;

#[cfg(test)]
mod tests {
    use super::*;

    /// Goes through the proxy as the browser's network stack does, and returns the raw response.
    async fn ask(site: &Site, request: &str) -> String {
        let mut client = TcpStream::connect(("127.0.0.1", site.port()))
            .await
            .unwrap();
        client.write_all(&[5, 1, 0]).await.unwrap();
        let mut greeting = [0; 2];
        client.read_exact(&mut greeting).await.unwrap();
        let mut connect = vec![5, 1, 0, 1];
        connect.extend_from_slice(&PAGE_ADDRESS.octets());
        connect.extend_from_slice(&80_u16.to_be_bytes());
        client.write_all(&connect).await.unwrap();
        let mut reply = [0; 10];
        client.read_exact(&mut reply).await.unwrap();
        assert_eq!(reply[1], 0);
        client.write_all(request.as_bytes()).await.unwrap();
        let mut response = String::new();
        client.read_to_string(&mut response).await.unwrap();
        response
    }

    #[tokio::test]
    async fn the_seed_page_sets_cookies_and_only_it_writes() {
        let site = Site::start().await;
        let seed = ask(&site, "GET /seed HTTP/1.1\r\nHost: x\r\n\r\n").await;
        assert!(seed.contains(&format!("Set-Cookie: cm_login={}", site.nonce())));
        assert!(seed.contains(&format!("const seed = \"{}\";", site.nonce())));
        let check = ask(&site, "GET /check HTTP/1.1\r\nHost: x\r\n\r\n").await;
        assert!(!check.contains("Set-Cookie"));
        assert!(check.contains("const seed = null;"));
        let declared = check
            .lines()
            .find_map(|line| line.strip_prefix("Content-Length: "))
            .unwrap()
            .parse::<usize>()
            .unwrap();
        assert_eq!(declared, check.split("\r\n\r\n").nth(1).unwrap().len());
    }

    #[tokio::test]
    async fn a_report_keeps_what_the_browser_sent() {
        let site = Site::start().await;
        let response = ask(
            &site,
            "GET /report?storage=a&indexed=b&canvas=c&language=en HTTP/1.1\r\n\
             Host: x\r\nCookie: z=1; a=2\r\n\r\n",
        )
        .await;
        assert!(response.starts_with("HTTP/1.1 204"));
        assert_eq!(
            site.next_report().await.unwrap(),
            Report {
                cookies: vec!["a=2".into(), "z=1".into()],
                storage: "a".into(),
                indexed: "b".into(),
                canvas: "c".into(),
                language: "en".into(),
            }
        );
    }
}
