//! Run with native_interactive.py after the production bundle passes acceptance.
//! Only a new private fixture directory is used. Login remains a manual action.

use super::{bundle::Bundle, session};
use crate::browser::runtime::{Launch, Session};
use cm_model::{Environment, Instance, InstanceId, InstanceName, Locale, Resources, Timezone};
use cm_netstack::{NetConfig, NetStack, ProxyAuth, ProxyConfig};
use cm_platform::code_signature::SigningIdentity;
use cm_store::{BrowserIdentity, NewInstanceRecord, Store};
use jiff::Timestamp;
use serde::Deserialize;
use serde_json::{Value, json};
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use url::Url;

type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
const OWNER: &str = "claude-manager/native-interactive-v1";
const START_URL: &str = "https://example.com/";

fn ensure(condition: bool, message: &str) -> Result<()> {
    if condition {
        Ok(())
    } else {
        Err(io::Error::other(message).into())
    }
}

fn private_file(path: &Path, limit: u64) -> Result<fs::File> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)?;
    let metadata = file.metadata()?;
    ensure(
        metadata.is_file()
            && metadata.nlink() == 1
            && metadata.mode() & 0o077 == 0
            && metadata.uid() == nix::unistd::geteuid().as_raw()
            && metadata.len() <= limit,
        "expected a bounded private regular file",
    )?;
    Ok(file)
}

fn private_bytes(path: &Path) -> Result<Vec<u8>> {
    let file = private_file(path, 16384)?;
    let mut bytes = Vec::new();
    file.take(16385).read_to_end(&mut bytes)?;
    ensure(bytes.len() <= 16384, "private file exceeded its size limit")?;
    Ok(bytes)
}

fn save(path: &Path, value: &Value) -> Result<()> {
    match fs::symlink_metadata(path) {
        Ok(_) => {
            private_bytes(path)?;
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error.into()),
    }
    let temporary = path.with_file_name(format!(".state-{}.tmp", InstanceId::generate()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&temporary)?;
    file.write_all(&serde_json::to_vec_pretty(value)?)?;
    file.sync_all()?;
    fs::rename(temporary, path)?;
    fs::File::open(
        path.parent()
            .ok_or_else(|| io::Error::other("missing output parent"))?,
    )?
    .sync_all()?;
    Ok(())
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    version: u8,
    bundle: PathBuf,
    launcher: PathBuf,
    output: PathBuf,
    proxy_port: u16,
    username: String,
    password: String,
    timeout_seconds: u64,
    locale: String,
    timezone: String,
}

impl Config {
    fn load() -> Result<Self> {
        let path = std::env::var_os("BROWSER_NATIVE_INTERACTIVE_CONFIG")
            .ok_or_else(|| io::Error::other("private interactive configuration required"))?;
        let config: Self = serde_json::from_slice(&private_bytes(Path::new(&path))?)?;
        Locale::parse(&config.locale)?;
        Timezone::parse(&config.timezone)?;
        let metadata = fs::symlink_metadata(&config.output)?;
        let marker: Value = serde_json::from_slice(&private_bytes(
            &config.output.join(".cm-native-interactive.json"),
        )?)?;
        let is_hex = |value: &str, length| {
            value.len() == length
                && value
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        };
        ensure(
            config.version == 1
                && (60..=1200).contains(&config.timeout_seconds)
                && config.proxy_port != 0
                && is_hex(&config.username, 32)
                && is_hex(&config.password, 64)
                && config.output.is_absolute()
                && config.output.canonicalize()? == config.output
                && metadata.is_dir()
                && metadata.mode() & 0o077 == 0
                && metadata.uid() == nix::unistd::geteuid().as_raw()
                && marker == json!({"owner":OWNER})
                && config.bundle.is_absolute()
                && config.launcher.is_absolute(),
            "interactive fixture scope is invalid",
        )?;
        ensure(
            Path::new(&path).parent() == Some(config.output.as_path()),
            "configuration must be inside the fixture",
        )?;
        ensure(
            !config.output.join("control.json").try_exists()?,
            "control file must not predate the session",
        )?;
        Ok(config)
    }

    fn proxy(&self) -> ProxyConfig {
        ProxyConfig {
            host: "127.0.0.1".into(),
            port: self.proxy_port,
            auth: Some(ProxyAuth {
                username: self.username.clone(),
                password: self.password.clone().into(),
            }),
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Operation {
    Reopen,
    Open,
    Finish,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Command {
    id: u64,
    op: Operation,
    url: Option<String>,
}

impl Command {
    fn parse(bytes: &[u8], previous: u64) -> Result<(Self, Option<Url>)> {
        let command: Self = serde_json::from_slice(bytes)?;
        ensure(command.id > previous, "command identifiers must increase")?;
        let url = match (&command.op, &command.url) {
            (Operation::Open, Some(value)) => {
                ensure(
                    value.len() <= 8192 && !value.chars().any(char::is_control),
                    "invalid URL size or characters",
                )?;
                let url = Url::parse(value)?;
                ensure(
                    matches!(url.scheme(), "http" | "https")
                        && url.has_host()
                        && url.username().is_empty()
                        && url.password().is_none(),
                    "only credential-free HTTP(S) URLs are accepted",
                )?;
                Some(url)
            }
            (Operation::Reopen | Operation::Finish, None) => None,
            _ => return Err(io::Error::other("unexpected or missing command URL").into()),
        };
        Ok((command, url))
    }
}

fn create_account(config: &Config) -> Result<(Instance, BrowserIdentity)> {
    let output = &config.output;
    let path = output.join("interactive.sqlite3");
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(&path)?;
    let mut store = Store::open(&path)?;
    let account = store.create_instance(NewInstanceRecord {
        id: InstanceId::generate(),
        name: InstanceName::parse("Native production interactive")?,
        color: None,
        proxy_id: None,
        environment: Environment {
            timezone: Timezone::parse(&config.timezone)?,
            locale: Locale::parse(&config.locale)?,
        },
        resources: Resources::DEFAULT,
        hardware: cm_model::HardwareProfile::default(),
        share_sessions: false,
        sync_host_sessions: false,
        claude_version: None,
        created_at: Timestamp::now(),
    })?;
    let identity = store.browser_identity(account.id)?;
    store.checkpoint()?;
    fs::DirBuilder::new()
        .mode(0o700)
        .create(output.join(account.id.to_string()))?;
    Ok((account, identity))
}

struct Fixture {
    config: Config,
    account: Instance,
    identity: BrowserIdentity,
    network: Arc<NetStack>,
    bundle: Arc<Bundle>,
    browser: Option<Box<dyn Session>>,
    launches: u32,
    last_id: u64,
    identity_verified: bool,
}

impl Fixture {
    async fn state(&self, status: &str, command_error: bool) -> Result<()> {
        let path = self.config.output.join("state.json");
        let value = json!({"version":1,"status":status,"host_pid":std::process::id(),
            "account":self.account.id,"profile":self.config.output.join(self.account.id.to_string()).join("browser"),
            "database":self.config.output.join("interactive.sqlite3"),
            "environment":self.account.environment,
            "launches":self.launches,"last_command_id":self.last_id,"command_rejected":command_error,
            "browser_alive":self.browser.as_ref().is_some_and(|browser| browser.alive()),
            "identity_stable":self.identity_verified,"diagnostic_gate":false,"extra_descriptors":0,
            "page_load_verified":false,"login_persistence_verified":false,
            "timeout_seconds":self.config.timeout_seconds});
        tokio::task::spawn_blocking(move || save(&path, &value)).await?
    }

    async fn close(&mut self) -> Result<()> {
        if let Some(browser) = self.browser.as_mut() {
            browser.close().await?;
            ensure(
                !browser.alive(),
                "native browser remained alive after close",
            )?;
        }
        self.browser = None;
        Ok(())
    }

    async fn launch(&mut self, url: Url) -> Result<()> {
        ensure(
            self.browser.is_none(),
            "previous browser must close before relaunch",
        )?;
        let path = self.config.output.join("interactive.sqlite3");
        let id = self.account.id;
        self.identity_verified = false;
        let (account, identity) = tokio::task::spawn_blocking(move || {
            private_file(&path, 16 * 1024 * 1024)?;
            let store = Store::open(&path)?;
            ensure(
                store.list_instances()?.len() == 1,
                "fixture must contain exactly one account",
            )?;
            let account = store
                .instance(id)?
                .ok_or_else(|| io::Error::other("fixture account disappeared"))?;
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>((
                account,
                store.browser_identity(id)?,
            ))
        })
        .await??;
        ensure(
            identity.algorithm_version == self.identity.algorithm_version
                && identity.seed == self.identity.seed
                && account.id == self.account.id,
            "persisted browser identity changed",
        )?;
        self.identity_verified = true;
        let launch = Launch {
            encryption_key: None,
            local: None,
            instance: account,
            identity,
            url,
            profile: self.config.output.join(id.to_string()).join("browser"),
            network: self.network.clone(),
            location: None,
            ui_language: None,
        };
        match session::launch_bundle(launch, self.bundle.clone(), Vec::new()).await {
            Ok(browser) => {
                self.browser = Some(browser);
                self.launches += 1;
                Ok(())
            }
            Err(mut failure) => {
                self.browser = failure.retained.take();
                Err(io::Error::other("production browser could not start").into())
            }
        }
    }

    async fn interact(&mut self) -> Result<&'static str> {
        let deadline =
            tokio::time::Instant::now() + Duration::from_secs(self.config.timeout_seconds);
        self.launch(START_URL.parse()?).await?;
        self.state("ready", false).await?;
        let mut previous = Vec::new();
        let mut commands = 0_u16;
        let mut rejected = 0_u8;
        let mut alive = true;
        while tokio::time::Instant::now() < deadline {
            let path = self.config.output.join("control.json");
            let bytes = tokio::task::spawn_blocking(move || match private_bytes(&path) {
                Ok(bytes) => Ok(Some(bytes)),
                Err(error)
                    if error
                        .downcast_ref::<io::Error>()
                        .is_some_and(|error| error.kind() == io::ErrorKind::NotFound) =>
                {
                    Ok(None)
                }
                Err(error) => Err(error),
            })
            .await??;
            if let Some(bytes) = bytes.filter(|bytes| *bytes != previous) {
                previous.clone_from(&bytes);
                let Ok((command, url)) = Command::parse(&bytes, self.last_id) else {
                    rejected += 1;
                    self.state("command_rejected", true).await?;
                    ensure(rejected < 32, "too many invalid commands")?;
                    continue;
                };
                commands += 1;
                ensure(commands <= 256, "interactive command limit exceeded")?;
                self.last_id = command.id;
                match command.op {
                    Operation::Finish => return Ok("finished"),
                    Operation::Reopen => {
                        self.close().await?;
                        self.launch(START_URL.parse()?).await?;
                    }
                    Operation::Open => {
                        let url = url.ok_or_else(|| io::Error::other("missing validated URL"))?;
                        if let Some(browser) =
                            self.browser.as_mut().filter(|browser| browser.alive())
                        {
                            browser.open(url).await?;
                        } else {
                            self.close().await?;
                            self.launch(url).await?;
                        }
                    }
                }
                self.state("ready", false).await?;
            }
            let current = self.browser.as_ref().is_some_and(|browser| browser.alive());
            if current != alive {
                self.state(if current { "ready" } else { "window_closed" }, false)
                    .await?;
                alive = current;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
        Ok("timed_out")
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires a signed production Core and explicit manual interaction"]
async fn native_production_interactive() -> Result<()> {
    let _ = tracing_subscriber::fmt()
        .with_env_filter("cm_daemon::browser=debug,cm_netstack=debug")
        .with_ansi(false)
        .with_writer(std::io::stderr)
        .try_init();
    let config = tokio::task::spawn_blocking(Config::load).await??;
    let prepared = config.clone();
    let (account, identity, bundle) = tokio::task::spawn_blocking(move || {
        let signer = SigningIdentity::for_signed_file(&prepared.launcher)?;
        let bundle = Bundle::load(&prepared.bundle, &prepared.launcher, signer, false)?;
        let (account, identity) = create_account(&prepared)?;
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>((account, identity, Arc::new(bundle)))
    })
    .await??;
    let network = Arc::new(NetStack::new(NetConfig::new(config.proxy())));
    let mut fixture = Fixture {
        config,
        account,
        identity,
        network,
        bundle,
        browser: None,
        launches: 0,
        last_id: 0,
        identity_verified: false,
    };
    let result = fixture.interact().await;
    let closed = fixture.close().await;
    fixture.network.shutdown().await;
    let status = if closed.is_err() || result.is_err() {
        "failed"
    } else {
        *result.as_ref().expect("checked result")
    };
    fixture.state(status, false).await?;
    ensure(
        closed.is_ok() && result.is_ok(),
        "interactive run failed; inspect the private state and process log",
    )
}

#[test]
fn interactive_commands_reject_unsafe_or_ambiguous_input() {
    for bytes in [
        br#"{"id":1,"op":"open","url":"file:///tmp/x"}"#.as_slice(),
        br#"{"id":1,"op":"open","url":"https://user:password@example.com"}"#,
        br#"{"id":1,"op":"reopen","url":"https://example.com"}"#,
        br#"{"id":1,"op":"finish","unexpected":true}"#,
        br#"{"id":0,"op":"finish"}"#,
    ] {
        assert!(Command::parse(bytes, 0).is_err());
    }
    assert!(Command::parse(br#"{"id":2,"op":"open","url":"https://claude.ai/"}"#, 1).is_ok());
    assert!(Command::parse(br#"{"id":1,"op":"finish"}"#, 1).is_err());
}
