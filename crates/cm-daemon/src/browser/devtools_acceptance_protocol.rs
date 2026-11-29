use super::Result;
use cm_netstack::{NetConfig, NetStack, ProxyConfig};
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::browser) struct Config {
    pub(in crate::browser) v: u8,
    pub(in crate::browser) core: PathBuf,
    pub(in crate::browser) launcher: Option<PathBuf>,
    pub(in crate::browser) runtime: PathBuf,
    pub(in crate::browser) output: PathBuf,
    pub(in crate::browser) core_manifest_sha256: String,
    pub(in crate::browser) runtime_manifest_sha256: String,
    #[serde(default)]
    pub(in crate::browser) interactive_keychain_warmup_seconds: u16,
    /// Only the LAN fixture uses it.
    #[serde(default)]
    pub(in crate::browser) lan: Option<LanService>,
    /// Only the console fixtures use it: how many lines the page logs.
    #[serde(default)]
    pub(in crate::browser) console_lines: Option<usize>,
    /// Only the renderer startup stress fixture uses it.
    #[serde(default)]
    pub(in crate::browser) renderer_stress: Option<RendererStress>,
}

/// Optional bounds for the renderer startup stress fixture; each field keeps its default when
/// absent.
#[derive(Deserialize, Clone, Copy, Default)]
#[serde(deny_unknown_fields)]
pub(in crate::browser) struct RendererStress {
    #[serde(default)]
    pub(in crate::browser) waves: Option<u32>,
    #[serde(default)]
    pub(in crate::browser) documents_per_wave: Option<u32>,
    #[serde(default)]
    pub(in crate::browser) frames_per_document: Option<u32>,
    #[serde(default)]
    pub(in crate::browser) minimum_renderers: Option<u32>,
}

/// A plain HTTP server the user started on this Mac's private address; its `/incident/`
/// page carries `nonce` in `document.body.dataset.cmLan`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::browser) struct LanService {
    pub(in crate::browser) service: std::net::SocketAddrV4,
    pub(in crate::browser) nonce: String,
}

impl Config {
    pub(super) fn load() -> Result<Self> {
        let path = std::env::var_os("BROWSER_DEVTOOLS_ACCEPTANCE_CONFIG")
            .ok_or_else(|| io::Error::other("a dedicated DevTools fixture config is required"))?;
        let file = options(false).open(path)?;
        cm_platform::check_owned_file(&file)?;
        ensure(
            file.metadata()?.len() <= 65536,
            "fixture config exceeds its limit",
        )?;
        let mut bytes = Vec::new();
        file.take(65537).read_to_end(&mut bytes)?;
        ensure(bytes.len() <= 65536, "fixture config grew beyond its limit")?;
        let mut config: Self = serde_json::from_slice(&bytes)?;
        ensure(config.v == 1, "unsupported fixture config")?;
        config.keychain_warmup_limit()?;
        for expected in [
            &config.core_manifest_sha256,
            &config.runtime_manifest_sha256,
        ] {
            ensure(
                expected.len() == 64
                    && expected
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
                "an exact manifest SHA-256 is required",
            )?;
        }
        config.core = canonical(&config.core)?;
        config.runtime = canonical(&config.runtime)?;
        if let Some(launcher) = &mut config.launcher {
            *launcher = canonical(launcher)?;
        }
        let core_manifest = config.core_manifest();
        ensure(
            digest(&core_manifest, 4 * 1024 * 1024)? == config.core_manifest_sha256,
            "the core manifest differs from the pinned fixture",
        )?;
        let core: Value = serde_json::from_slice(&fs::read(core_manifest)?)?;
        ensure(
            core["gate_build"] == false && core["devtools_ipc"] == 1,
            "a production core with private DevTools is required",
        )?;
        ensure(
            digest(&config.runtime.join("manifest.json"), 4 * 1024 * 1024)?
                == config.runtime_manifest_sha256,
            "the pinned official Node runtime manifest differs",
        )?;
        ensure(
            config.output.is_absolute()
                && config
                    .output
                    .components()
                    .all(|part| !matches!(part, std::path::Component::ParentDir)),
            "fixture output must be absolute",
        )?;
        ensure(
            fs::symlink_metadata(&config.output)
                .is_err_and(|error| error.kind() == io::ErrorKind::NotFound),
            "fixture output must be new; existing evidence and profiles are preserved",
        )?;
        let parent = config
            .output
            .parent()
            .ok_or_else(|| io::Error::other("fixture output needs a parent"))?;
        ensure(
            canonical(parent)? == cm_platform::without_verbatim_prefix(parent),
            "fixture output parent must be canonical",
        )?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            fs::DirBuilder::new().mode(0o700).create(&config.output)?;
        }
        #[cfg(windows)]
        cm_platform::create_private_dir_new(&config.output)?;
        config.output = canonical(&config.output)?;
        cm_platform::check_private_directory(&config.output)?;
        Ok(config)
    }

    pub(super) fn keychain_warmup_limit(&self) -> Result<Option<Duration>> {
        keychain_warmup_limit(
            self.interactive_keychain_warmup_seconds,
            cfg!(target_os = "macos"),
        )
    }

    pub(in crate::browser) fn core_manifest(&self) -> PathBuf {
        #[cfg(target_os = "macos")]
        return self
            .core
            .join("Chromium.app/Contents/Resources/cm-browser-manifest.json");
        #[cfg(windows)]
        return self.core.join("cm-browser-manifest.json");
    }

    pub(super) fn write_json(&self, name: &str, value: &Value) -> Result<()> {
        let mut bytes = serde_json::to_vec_pretty(value)?;
        bytes.push(b'\n');
        self.write(name, &bytes)
    }

    pub(super) fn write(&self, name: &str, bytes: &[u8]) -> Result<()> {
        ensure(
            !name.is_empty()
                && name
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
                && !name.starts_with('.'),
            "invalid evidence name",
        )?;
        let mut file = options(true).open(self.output.join(name))?;
        file.write_all(bytes)?;
        file.sync_all()?;
        Ok(())
    }
}

fn keychain_warmup_limit(seconds: u16, is_macos: bool) -> Result<Option<Duration>> {
    ensure(
        seconds <= 180,
        "interactive keychain fixture warmup exceeds 180 seconds",
    )?;
    ensure(
        seconds == 0 || is_macos,
        "interactive keychain fixture warmup is only available on macOS",
    )?;
    Ok((seconds != 0).then(|| Duration::from_secs(u64::from(seconds))))
}

#[path = "devtools_acceptance_protocol_tests.rs"]
mod tests;

fn options(writing: bool) -> OpenOptions {
    let mut options = OpenOptions::new();
    if writing {
        options.write(true).create_new(true);
    } else {
        options.read(true);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .mode(0o600);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x0020_0000);
    }
    options
}

fn canonical(path: &Path) -> io::Result<PathBuf> {
    let path = cm_platform::without_verbatim_prefix(&path.canonicalize()?);
    #[cfg(windows)]
    if !matches!(path.components().next(), Some(std::path::Component::Prefix(prefix))
        if matches!(prefix.kind(), std::path::Prefix::Disk(_)))
    {
        return Err(io::Error::other("only local drive paths are supported"));
    }
    Ok(path)
}

pub(in crate::browser) fn digest(path: &Path, limit: u64) -> Result<String> {
    let file = options(false).open(path)?;
    let metadata = file.metadata()?;
    ensure(
        metadata.is_file() && metadata.len() <= limit,
        "invalid fixture artifact",
    )?;
    let mut file = file.take(limit + 1);
    let mut digest = Sha256::new();
    let mut bytes = [0; 65536];
    let mut count = 0_u64;
    loop {
        let size = file.read(&mut bytes)?;
        if size == 0 {
            break;
        }
        count += size as u64;
        ensure(count <= limit, "artifact grew beyond its limit")?;
        digest.update(&bytes[..size]);
    }
    ensure(count == metadata.len(), "artifact changed while hashing")?;
    Ok(digest
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

pub(super) fn ensure(condition: bool, message: &'static str) -> Result<()> {
    if condition {
        Ok(())
    } else {
        Err(io::Error::other(message).into())
    }
}

pub(super) struct RejectingProxy {
    pub(super) network: Arc<NetStack>,
    attempts: Arc<AtomicU64>,
    stop: CancellationToken,
    task: JoinHandle<()>,
}

impl RejectingProxy {
    pub(super) async fn start() -> Result<Self> {
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await?;
        let port = listener.local_addr()?.port();
        let attempts = Arc::new(AtomicU64::new(0));
        let stop = CancellationToken::new();
        let cancel = stop.clone();
        let counter = Arc::clone(&attempts);
        let task = tokio::spawn(async move {
            loop {
                let accepted = tokio::select! {
                    () = cancel.cancelled() => return,
                    accepted = listener.accept() => accepted,
                };
                let Ok((mut stream, _)) = accepted else {
                    return;
                };
                counter.fetch_add(1, Ordering::Relaxed);
                let rejecting = async {
                    let mut header = [0; 2];
                    stream.read_exact(&mut header).await?;
                    if header[0] != 5 || header[1] > 16 {
                        return Ok::<_, io::Error>(());
                    }
                    let mut methods = vec![0; usize::from(header[1])];
                    stream.read_exact(&mut methods).await?;
                    stream.write_all(&[5, 0]).await?;
                    let mut command = [0; 4];
                    stream.read_exact(&mut command).await?;
                    stream.write_all(&[5, 2, 0, 1, 0, 0, 0, 0, 0, 0]).await
                };
                tokio::select! {
                    () = cancel.cancelled() => return,
                    _ = tokio::time::timeout(Duration::from_secs(2), rejecting) => {}
                }
            }
        });
        Ok(Self {
            network: Arc::new(NetStack::new(NetConfig::new(ProxyConfig {
                host: "127.0.0.1".into(),
                port,
                auth: None,
            }))),
            attempts,
            stop,
            task,
        })
    }

    pub(super) fn attempts(&self) -> u64 {
        self.attempts.load(Ordering::Relaxed)
    }
}

impl Drop for RejectingProxy {
    fn drop(&mut self) {
        self.stop.cancel();
        self.task.abort();
    }
}
