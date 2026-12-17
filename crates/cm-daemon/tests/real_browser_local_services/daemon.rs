use std::num::NonZeroU16;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use cm_client::{Client, ConnectOptions};
use cm_daemon::{Endpoints, LogFeed, Options, RuntimeChoice, ShortcutOptions, Timing};
use cm_instance::testing::{MockSocks, SocksReply};
use cm_model::{
    Environment, Host, InstanceId, InstanceName, Locale, Profile, Proxy, ProxyId, ProxyName,
    Resources, Timezone,
};
use cm_platform::{MemoryStore, Paths};
use cm_proto::{
    AddFolder, BrowserState, ClientKind, InstanceState, InstanceTarget, SetMcpEnabled,
    StartInstance, StopInstance, method,
};
use cm_store::{NewInstanceRecord, Store};
use jiff::Timestamp;
use serde_json::{Value, json};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use url::Url;

use super::config::{Result, Seed, action, api, canonical, ensure, private};

pub struct Account {
    pub id: InstanceId,
    pub project: PathBuf,
    pub nonce: String,
}

pub struct Owned {
    pub paths: Paths,
    pub accounts: [Account; 2],
    pub client: Option<Client>,
    proxy: MockSocks,
    shutdown: CancellationToken,
    task: Option<JoinHandle<std::result::Result<(), cm_daemon::DaemonError>>>,
}

impl Drop for Owned {
    fn drop(&mut self) {
        self.shutdown.cancel();
    }
}

impl Owned {
    pub async fn prepare(seed: &Seed) -> Result<Self> {
        let paths = Paths::with_root(Profile::Dev, seed.root.join("data"));
        paths.create_all().map_err(|error| error.to_string())?;
        let base = super::assets::clone_base(seed, &paths).await?;
        super::config::save(&seed.root.join("base-receipt.json"), &base)?;
        let proxy = MockSocks::start().await;
        proxy.reply("8.8.8.8", 53, SocksReply::Echo);
        proxy.reply(
            "trace.cm-local.invalid",
            80,
            SocksReply::Http("ip=198.18.0.1\nloc=ZZ\n".into()),
        );
        proxy.reply("geo.cm-local.invalid", 80, SocksReply::Http(r#"{"success":true,"ip":"198.18.0.1","latitude":0,"longitude":0,"country":"Fixture","country_code":"ZZ","timezone":{"id":"Etc/UTC"}}"#.into()));
        proxy.reply(
            "93.184.216.34",
            80,
            SocksReply::Http("owned-external-fixture".into()),
        );
        let target = paths.clone();
        let fixture = seed.clone();
        let port = proxy.address().port();
        let accounts = tokio::task::spawn_blocking(move || {
            let mut store = Store::open(&target.state_db()).map_err(|error| error.to_string())?;
            let now = Timestamp::now();
            let proxy = Proxy {
                id: ProxyId::generate(),
                name: ProxyName::parse("Owned local-service refusing proxy")
                    .map_err(|error| error.to_string())?,
                host: Host::parse("127.0.0.1").map_err(|error| error.to_string())?,
                port: NonZeroU16::new(port).ok_or("zero proxy port")?,
                has_credentials: false,
                protocol: cm_model::ProxyProtocol::Socks5,
                detail: None,
                created_at: now,
                updated_at: now,
            };
            store
                .create_proxy(&proxy)
                .map_err(|error| error.to_string())?;
            let mut preferences = store
                .load_preferences()
                .map_err(|error| error.to_string())?;
            preferences.idle_stop_minutes = 0;
            store
                .save_preferences(&preferences)
                .map_err(|error| error.to_string())?;
            let mut accounts = Vec::new();
            for label in ["a", "b"] {
                let project = fixture.root.join(format!("project-{label}"));
                private(&project)?;
                let record = store
                    .create_instance(NewInstanceRecord {
                        id: InstanceId::generate(),
                        name: InstanceName::parse(&format!(
                            "Owned local-service {label} {}",
                            &fixture.nonce[..8]
                        ))
                        .map_err(|error| error.to_string())?,
                        color: None,
                        proxy_id: Some(proxy.id),
                        environment: Environment {
                            timezone: Timezone::utc(),
                            locale: Locale::parse(Locale::DEFAULT)
                                .map_err(|error| error.to_string())?,
                        },
                        resources: Resources {
                            cpus: 2,
                            memory_mib: 2048,
                            disk_gib: 16,
                        },
                        hardware: cm_model::HardwareProfile::default(),
                        share_sessions: false,
                        sync_host_sessions: false,
                        claude_version: None,
                        created_at: now,
                    })
                    .map_err(|error| error.to_string())?;
                accounts.push(Account {
                    id: record.id,
                    project,
                    nonce: format!("{}-{label}", fixture.nonce),
                });
            }
            <[Account; 2]>::try_from(accounts).map_err(|_| "invalid owned account count".to_owned())
        })
        .await
        .map_err(|error| error.to_string())??;
        Ok(Self {
            paths,
            accounts,
            client: None,
            proxy,
            shutdown: CancellationToken::new(),
            task: None,
        })
    }

    pub fn client(&self) -> Result<&Client> {
        self.client
            .as_ref()
            .ok_or_else(|| "private daemon is not connected".into())
    }

    pub async fn start(&mut self, seed: &Seed) -> Result<()> {
        let home = seed.root.join("host-home");
        private(&home)?;
        let lock = cm_daemon::acquire_lock(&self.paths)
            .map_err(|error| error.to_string())?
            .ok_or("another daemon owns the new fixture socket")?;
        let exit_ip = cm_instance::ExitIpService {
            trace_url: Url::parse("http://trace.cm-local.invalid/trace")
                .map_err(|error| error.to_string())?,
            fallback_url: Url::parse("http://trace.cm-local.invalid/fallback")
                .map_err(|error| error.to_string())?,
            second_fallback_url: Url::parse("http://trace.cm-local.invalid/fallback2")
                .map_err(|error| error.to_string())?,
        };
        let geolocation = cm_instance::GeolocationService::with_endpoints(
            Url::parse("http://geo.cm-local.invalid/search").map_err(|error| error.to_string())?,
            Url::parse("http://geo.cm-local.invalid/ip/").map_err(|error| error.to_string())?,
        )
        .map_err(|error| error.to_string())?
        .with_exit_ip_service(exit_ip.clone());
        self.task = Some(tokio::spawn(cm_daemon::serve(
            Options {
                paths: self.paths.clone(),
                runtime: RuntimeChoice::Virtualization,
                secrets: Arc::new(MemoryStore::new()),
                home: home.clone(),
                timing: Timing {
                    stop_timeout: Duration::from_secs(30),
                    ..Timing::default()
                },
                shortcuts: ShortcutOptions {
                    home,
                    shell: Some("/bin/zsh".into()),
                    program: None,
                    ssh: None,
                },
                endpoints: Endpoints {
                    exit_ip,
                    geolocation,
                    ..Endpoints::unchecked()
                },
                open_app: Arc::new(|_, _| Ok(())),
                guest_browser: cm_daemon::GuestBrowserChoice::Never,
            },
            lock,
            LogFeed::new(),
            self.shutdown.clone(),
        )));
        let options = ConnectOptions::existing(ClientKind::Cli, self.paths.socket());
        let client = tokio::time::timeout(Duration::from_secs(30), async {
            loop {
                if let Ok(client) = Client::connect(&options).await {
                    return client;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await
        .map_err(|_| "private daemon connect timed out")?;
        action(&seed.root, "system.snapshot", "begin")?;
        let snapshot = api(
            &seed.root,
            "system.snapshot",
            client.call::<method::SystemSnapshot>(()).await,
        )?;
        let mut actual = snapshot
            .instances
            .iter()
            .map(|view| view.instance.id)
            .collect::<Vec<_>>();
        actual.sort();
        let mut expected = self
            .accounts
            .iter()
            .map(|account| account.id)
            .collect::<Vec<_>>();
        expected.sort();
        ensure(
            snapshot.system.pid == std::process::id()
                && snapshot.system.profile == Profile::Dev
                && snapshot.system.runtime == cm_proto::RuntimeKind::Real
                && snapshot.system.sessions == 0
                && canonical(std::path::Path::new(&snapshot.system.data_dir))?
                    == canonical(self.paths.data_dir())?
                && actual == expected
                && snapshot.folders.is_empty(),
            "private daemon identity or initial state differs",
        )?;
        self.client = Some(client);
        for (index, account) in self.accounts.iter().enumerate() {
            let label = if index == 0 { "a" } else { "b" };
            let client = self.client()?;
            let name = format!("folder.add.{label}");
            action(&seed.root, &name, "begin")?;
            api(
                &seed.root,
                &name,
                client
                    .call::<method::FolderAdd>(AddFolder {
                        path: account.project.to_string_lossy().into_owned(),
                        instances: vec![account.id.to_string()],
                        replace: false,
                    })
                    .await,
            )?;
            let name = format!("instance.start.{label}");
            action(&seed.root, &name, "begin")?;
            let status = api(
                &seed.root,
                &name,
                tokio::time::timeout(
                    Duration::from_secs(180),
                    client.call::<method::InstanceStart>(StartInstance {
                        instance: account.id.to_string(),
                        wait: true,
                    }),
                )
                .await
                .map_err(|_| format!("{name}: timeout"))?,
            )?;
            ensure(
                status.state == InstanceState::Running,
                "private VM is not running",
            )?;
            let name = format!("mcp.enable.{label}");
            action(&seed.root, &name, "begin")?;
            api(
                &seed.root,
                &name,
                client
                    .call::<method::McpSetEnabled>(SetMcpEnabled {
                        server: "builtin:chrome-devtools".into(),
                        instance: account.id.to_string(),
                        enabled: true,
                    })
                    .await,
            )?;
        }
        Ok(())
    }

    pub async fn stop(&mut self, seed: &Seed) -> Result<Value> {
        let mut steps = Vec::new();
        if let Some(client) = &self.client {
            for (index, account) in self.accounts.iter().enumerate() {
                let label = if index == 0 { "a" } else { "b" };
                let target = InstanceTarget {
                    instance: account.id.to_string(),
                };
                let browser = tokio::time::timeout(
                    Duration::from_secs(30),
                    client.call::<method::BrowserClose>(target),
                )
                .await;
                let browser_code = match &browser {
                    Ok(Ok(_)) => "ok".to_owned(),
                    Ok(Err(error)) => error.code.to_string(),
                    Err(_) => "timeout".to_owned(),
                };
                let _ = action(
                    &seed.root,
                    &format!("cleanup.browser.close.{label}"),
                    &browser_code,
                );
                let stopped = tokio::time::timeout(
                    Duration::from_secs(90),
                    client.call::<method::InstanceStop>(StopInstance {
                        instance: account.id.to_string(),
                        force: false,
                    }),
                )
                .await;
                let stopped_code = match &stopped {
                    Ok(Ok(_)) => "ok".to_owned(),
                    Ok(Err(error)) => error.code.to_string(),
                    Err(_) => "timeout".to_owned(),
                };
                let _ = action(
                    &seed.root,
                    &format!("cleanup.instance.stop.{label}"),
                    &stopped_code,
                );
                let closed =
                    matches!(&browser, Ok(Ok(status)) if status.state == BrowserState::Stopped);
                let stopped = matches!(&stopped, Ok(Ok(status)) if status.state == InstanceState::Stopped && status.sessions == 0);
                steps.push(json!({"instance":account.id,"browser_closed":closed,"normal_vm_stopped":stopped,
                    "browser_code":browser_code,"stop_code":stopped_code}));
            }
        }
        self.shutdown.cancel();
        let joined = if let Some(task) = self.task.as_mut() {
            matches!(
                tokio::time::timeout(Duration::from_secs(90), task).await,
                Ok(Ok(Ok(())))
            )
        } else {
            true
        };
        let passed = joined
            && steps
                .iter()
                .all(|step| step["browser_closed"] == true && step["normal_vm_stopped"] == true);
        let receipt = json!({"passed":passed,"accounts":steps,"daemon_joined":joined,"force_stop_used":false,
            "private_disks_retained":true,"proxy_connects":self.proxy.connects().iter().map(|entry| json!({"host":entry.host,"port":entry.port})).collect::<Vec<_>>()});
        super::config::save(&seed.root.join("cleanup.json"), &receipt)?;
        ensure(
            passed,
            "normal private daemon/VM cleanup did not complete; see cleanup.json",
        )?;
        Ok(receipt)
    }
}
