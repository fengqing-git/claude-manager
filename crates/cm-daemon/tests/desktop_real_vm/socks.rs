//! cm-instance's dev SOCKS server as the account's proxy: it dials out directly from this Mac
//! (local testing only), with a fresh password per run that lives only in memory and in its
//! environment. It can be started again on the same port and password with other shaping,
//! which ends the connections it carries.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use cm_model::ProxyCredentials;
use secrecy::SecretString;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::Mutex;
use zeroize::Zeroizing;

const USER: &str = "chain";
const DEFAULT_PORT: u16 = 21095;

pub struct DevSocks {
    child: Mutex<Option<Child>>,
    binary: PathBuf,
    stderr: PathBuf,
    pub port: u16,
    pub log: PathBuf,
    /// DNS answered over HTTPS, because this network rewrites plain DNS.
    pub is_dns_over_https: bool,
    password: Zeroizing<String>,
}

impl DevSocks {
    /// With the shaping in `CM_CHAIN_SOCKS_ARGS`, e.g. "--bandwidth 16000".
    pub async fn start(aux: &Path) -> Self {
        let binary =
            std::env::var_os("CM_CHAIN_DEV_SOCKS").map_or_else(sibling_binary, PathBuf::from);
        assert!(
            binary.is_file(),
            "{} is missing; build it with `cargo build -p cm-instance --example dev_socks`",
            binary.display()
        );
        let port = std::env::var("CM_CHAIN_SOCKS_PORT")
            .ok()
            .and_then(|port| port.parse().ok())
            .unwrap_or(DEFAULT_PORT);
        let is_dns_over_https =
            std::env::var_os("CM_CHAIN_SYSTEM_DNS").is_none() && is_dns_rewritten().await;
        let log = aux.join("dev-socks.log");
        // The proxy appends; each run counts its own connections.
        let _ = std::fs::remove_file(&log);
        let mut random = [0_u8; 16];
        getrandom::fill(&mut random).unwrap();
        let password = Zeroizing::new(
            random
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>(),
        );
        let socks = Self {
            child: Mutex::new(None),
            binary,
            stderr: aux.join("dev-socks.stderr"),
            port,
            log,
            is_dns_over_https,
            password,
        };
        let shaping = std::env::var("CM_CHAIN_SOCKS_ARGS").unwrap_or_default();
        *socks.child.lock().await = Some(socks.spawn(&shaping).await);
        socks
    }

    /// Stops the proxy and starts it again with `shaping` (empty for none).
    pub async fn restart(&self, shaping: &str) {
        let mut child = self.child.lock().await;
        if let Some(mut old) = child.take() {
            let _ = old.kill().await;
        }
        *child = Some(self.spawn(shaping).await);
    }

    async fn spawn(&self, shaping: &str) -> Child {
        let mut command = Command::new(&self.binary);
        command
            .args(["--port", &self.port.to_string(), "--user", USER, "--log"])
            .arg(&self.log)
            .args(shaping.split_whitespace());
        if self.is_dns_over_https {
            command.arg("--dns-over-https");
        }
        let stderr = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.stderr)
            .unwrap();
        command
            .env("DEV_SOCKS_PASSWORD", self.password.as_str())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(stderr)
            .kill_on_drop(true);
        let mut child = cm_platform::spawn_child(&mut command).unwrap();
        let stdout = child.stdout.take().unwrap();
        let mut lines = BufReader::new(stdout).lines();
        let ready = tokio::time::timeout(Duration::from_secs(10), lines.next_line()).await;
        match ready {
            Ok(Ok(Some(line))) if line.starts_with("listening on") => child,
            other => panic!("dev_socks did not start on port {}: {other:?}", self.port),
        }
    }

    pub fn credentials(&self) -> ProxyCredentials {
        ProxyCredentials {
            username: USER.to_owned(),
            password: SecretString::from(self.password.to_string()),
        }
    }

    pub async fn pid(&self) -> Option<u32> {
        self.child.lock().await.as_ref().and_then(Child::id)
    }

    /// Destinations asked for so far, as the log lists them.
    pub fn destinations(&self) -> Vec<String> {
        std::fs::read_to_string(&self.log)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    pub async fn stop(&self) {
        if let Some(mut child) = self.child.lock().await.take() {
            let _ = child.kill().await;
        }
    }
}

fn sibling_binary() -> PathBuf {
    // The test runs from `<target>/debug/deps/`; cm-instance's examples are in `<target>/debug/examples/`.
    let exe = std::env::current_exe().unwrap();
    exe.parent()
        .and_then(Path::parent)
        .unwrap()
        .join("examples/dev_socks")
}

/// Whether plain DNS from this Mac comes back as fake-ip addresses (198.18.0.0/15), which the
/// account's gateway refuses; the dev proxy then answers DNS over HTTPS.
async fn is_dns_rewritten() -> bool {
    let query: &[u8] = b"\x00\x1d\x12\x34\x01\x00\x00\x01\x00\x00\x00\x00\x00\x00\x07example\x03com\x00\x00\x01\x00\x01";
    let answer = tokio::time::timeout(Duration::from_secs(5), async {
        let mut stream = tokio::net::TcpStream::connect("8.8.8.8:53").await?;
        stream.write_all(query).await?;
        let mut length = [0_u8; 2];
        stream.read_exact(&mut length).await?;
        let mut answer = vec![0_u8; usize::from(u16::from_be_bytes(length))];
        stream.read_exact(&mut answer).await?;
        Ok::<_, std::io::Error>(answer)
    })
    .await;
    match answer {
        Ok(Ok(answer)) if answer.len() >= 4 => {
            let address = &answer[answer.len() - 4..];
            address[0] == 198 && (address[1] & 0xfe) == 18
        }
        _ => false,
    }
}
