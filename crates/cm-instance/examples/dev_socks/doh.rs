//! Answers DNS over TCP (RFC 7766 framing) by asking a DNS-over-HTTPS server
//! (RFC 8484). Opt-in (`--dns-over-https`) for test networks whose router
//! rewrites plain DNS, e.g. "fake-ip" transparent proxies that answer every
//! query with an address in 198.18.0.0/15 — which the gateway rightly refuses.
//!
//! Such routers usually also route by name, so the bridge remembers which name
//! each answered address belongs to; the server then dials that name instead
//! of the bare address and the Mac's network treats the connection like its own.

use std::collections::HashMap;
use std::io;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::mpsc;

pub const DEFAULT_ENDPOINT: &str = "https://cloudflare-dns.com/dns-query";
const USER_AGENT: &str = "claude-manager-dev";
const MAX_MESSAGE: usize = u16::MAX as usize;
const MAX_NAMES: usize = 4096;

#[derive(Clone)]
pub struct Bridge {
    http: reqwest::Client,
    endpoint: url::Url,
    names: Arc<Mutex<HashMap<Ipv4Addr, String>>>,
}

impl Bridge {
    pub fn new(endpoint: &str) -> anyhow::Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .no_proxy()
            .timeout(Duration::from_secs(10))
            .build()?;
        Ok(Self {
            http,
            endpoint: endpoint.parse()?,
            names: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    /// The name an address was the answer for, if it came through this bridge.
    pub fn name_for(&self, address: Ipv4Addr) -> Option<String> {
        self.names.lock().get(&address).cloned()
    }

    /// Serves one DNS-over-TCP connection; answers may come back out of order.
    pub async fn serve(&self, client: TcpStream) -> io::Result<()> {
        let (mut reader, mut writer) = client.into_split();
        let (answers, mut outgoing) = mpsc::channel::<Vec<u8>>(64);
        let write_task = tokio::spawn(async move {
            while let Some(answer) = outgoing.recv().await {
                let length = u16::try_from(answer.len()).unwrap_or(u16::MAX);
                writer.write_all(&length.to_be_bytes()).await?;
                writer.write_all(&answer).await?;
            }
            writer.shutdown().await
        });
        loop {
            let mut length = [0u8; 2];
            if reader.read_exact(&mut length).await.is_err() {
                break;
            }
            let mut query = vec![0u8; usize::from(u16::from_be_bytes(length))];
            reader.read_exact(&mut query).await?;
            let bridge = self.clone();
            let answers = answers.clone();
            tokio::spawn(async move {
                match bridge.ask(query).await {
                    Ok(answer) => {
                        bridge.remember(&answer);
                        let _ = answers.send(answer).await;
                    }
                    Err(error) => eprintln!("dev_socks: DNS over HTTPS failed: {error}"),
                }
            });
        }
        drop(answers);
        write_task.await.map_err(io::Error::other)?
    }

    async fn ask(&self, query: Vec<u8>) -> anyhow::Result<Vec<u8>> {
        let mut response = self
            .http
            .post(self.endpoint.clone())
            .header("content-type", "application/dns-message")
            .header("accept", "application/dns-message")
            .body(query)
            .send()
            .await?
            .error_for_status()?;
        let mut answer = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            if answer.len() + chunk.len() > MAX_MESSAGE {
                anyhow::bail!("answer too large");
            }
            answer.extend_from_slice(&chunk);
        }
        Ok(answer)
    }

    fn remember(&self, answer: &[u8]) {
        let Some((name, addresses)) = addresses(answer) else {
            return;
        };
        let mut names = self.names.lock();
        if names.len() + addresses.len() > MAX_NAMES {
            names.clear();
        }
        for address in addresses {
            names.insert(address, name.clone());
        }
    }
}

/// The question name and the IPv4 answers of a DNS response (RFC 1035).
fn addresses(message: &[u8]) -> Option<(String, Vec<Ipv4Addr>)> {
    let count = |at: usize| {
        Some(u16::from_be_bytes([
            *message.get(at)?,
            *message.get(at + 1)?,
        ]))
    };
    if count(4)? != 1 {
        return None;
    }
    let (name, mut offset) = question_name(message, 12)?;
    offset += 4;
    let mut addresses = Vec::new();
    for _ in 0..count(6)? {
        offset = skip_name(message, offset)?;
        let record_type = count(offset)?;
        let length = usize::from(count(offset + 8)?);
        let data = message.get(offset + 10..offset + 10 + length)?;
        if record_type == 1
            && let [a, b, c, d] = *data
        {
            addresses.push(Ipv4Addr::new(a, b, c, d));
        }
        offset += 10 + length;
    }
    Some((name, addresses))
}

/// Questions are written without compression.
fn question_name(message: &[u8], mut offset: usize) -> Option<(String, usize)> {
    let mut labels = Vec::new();
    loop {
        let length = usize::from(*message.get(offset)?);
        if length == 0 {
            return Some((labels.join("."), offset + 1));
        }
        if length & 0xc0 != 0 {
            return None;
        }
        let label = message.get(offset + 1..offset + 1 + length)?;
        labels.push(std::str::from_utf8(label).ok()?.to_owned());
        offset += 1 + length;
    }
}

fn skip_name(message: &[u8], mut offset: usize) -> Option<usize> {
    loop {
        let length = *message.get(offset)?;
        if length == 0 {
            return Some(offset + 1);
        }
        if length & 0xc0 == 0xc0 {
            return Some(offset + 2);
        }
        offset += 1 + usize::from(length);
    }
}
