//! The dev SOCKS server as a child process, so the test process's own
//! sockets can be inspected separately from the proxy's outbound ones.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use anyhow::{Context, bail};
use cm_instance::{ProxyAuth, ProxyConfig};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::{Child, Command};
use zeroize::Zeroizing;

const USER: &str = "e2e";

pub struct Socks {
    pub port: u16,
    pub log: PathBuf,
    /// DNS goes over HTTPS because this network rewrites plain DNS.
    pub is_dns_over_https: bool,
    binary: PathBuf,
    password: Zeroizing<String>,
    child: Option<Child>,
}

impl Socks {
    pub async fn start(binary: PathBuf, port: u16, log: PathBuf) -> anyhow::Result<Self> {
        let mut socks = Self {
            port,
            log,
            // E2E_SYSTEM_DNS: let a fake-ip network route by name (much faster through its proxy).
            is_dns_over_https: std::env::var_os("E2E_SYSTEM_DNS").is_none()
                && is_dns_rewritten().await,
            binary,
            // A fresh secret per run; it only ever exists in memory and the child's environment.
            password: Zeroizing::new(uuid::Uuid::new_v4().simple().to_string()),
            child: None,
        };
        socks.spawn().await?;
        Ok(socks)
    }

    pub fn proxy(&self) -> ProxyConfig {
        ProxyConfig {
            host: "127.0.0.1".into(),
            port: self.port,
            auth: Some(ProxyAuth {
                username: USER.into(),
                password: self.password.clone(),
            }),
        }
    }

    pub fn pid(&self) -> Option<u32> {
        self.child.as_ref().and_then(Child::id)
    }

    pub async fn stop(&mut self) -> anyhow::Result<()> {
        if let Some(mut child) = self.child.take() {
            child.kill().await.context("stopping dev_socks")?;
        }
        Ok(())
    }

    pub async fn restart(&mut self) -> anyhow::Result<()> {
        self.stop().await?;
        self.spawn().await
    }

    /// Destinations the proxy was asked for since it started logging.
    pub fn connects(&self) -> Vec<String> {
        std::fs::read_to_string(&self.log)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    async fn spawn(&mut self) -> anyhow::Result<()> {
        let mut command = Command::new(&self.binary);
        command
            .args(["--port", &self.port.to_string(), "--user", USER, "--log"])
            .arg(&self.log);
        if self.is_dns_over_https {
            command.arg("--dns-over-https");
        }
        // Test-only shaping, e.g. "--bandwidth 2000000" or "--stall-once downloads.claude.ai".
        if let Ok(extra) = std::env::var("E2E_SOCKS_ARGS") {
            command.args(extra.split_whitespace());
        }
        let mut child = command
            .env("DEV_SOCKS_PASSWORD", self.password.as_str())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .with_context(|| format!("starting {}", self.binary.display()))?;
        let stdout = child.stdout.take().context("no stdout")?;
        let mut lines = BufReader::new(stdout).lines();
        let ready = tokio::time::timeout(Duration::from_secs(10), lines.next_line()).await;
        match ready {
            Ok(Ok(Some(line))) if line.starts_with("listening on") => {}
            other => bail!("dev_socks did not start: {other:?}"),
        }
        self.child = Some(child);
        Ok(())
    }
}

/// `dev_socks` is built next to this example.
pub fn binary() -> anyhow::Result<PathBuf> {
    let executable = std::env::current_exe()?;
    let path = executable
        .parent()
        .unwrap_or(Path::new("."))
        .join("dev_socks");
    if !path.is_file() {
        bail!(
            "{} is missing; run `cargo build -p cm-instance --examples`",
            path.display()
        );
    }
    Ok(path)
}

/// Whether plain DNS from this Mac comes back as "fake-ip" addresses
/// (198.18.0.0/15), as behind some transparent proxies. The gateway refuses
/// such addresses, so the dev proxy must then answer DNS over HTTPS.
async fn is_dns_rewritten() -> bool {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let query: &[u8] = b"\x00\x1d\x12\x34\x01\x00\x00\x01\x00\x00\x00\x00\x00\x00\x07example\x03com\x00\x00\x01\x00\x01";
    let answer = tokio::time::timeout(Duration::from_secs(5), async {
        let mut stream = tokio::net::TcpStream::connect("8.8.8.8:53").await?;
        stream.write_all(query).await?;
        let mut length = [0u8; 2];
        stream.read_exact(&mut length).await?;
        let mut answer = vec![0u8; usize::from(u16::from_be_bytes(length))];
        stream.read_exact(&mut answer).await?;
        Ok::<_, std::io::Error>(answer)
    })
    .await;
    match answer {
        // The last record of a plain A answer ends with its four address bytes.
        Ok(Ok(answer)) if answer.len() >= 4 => {
            let address = &answer[answer.len() - 4..];
            address[0] == 198 && (address[1] & 0xfe) == 18
        }
        _ => false,
    }
}
