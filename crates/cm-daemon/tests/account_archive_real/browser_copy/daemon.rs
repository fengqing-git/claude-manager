use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use cm_client::{Client, ConnectOptions};
use cm_daemon::{Endpoints, LogFeed, Options, RuntimeChoice, ShortcutOptions, Timing};
use cm_model::{BrowserKeyId, Instance, InstanceId, Profile, Slot};
use cm_platform::{BrowserEncryptionKey, MemoryStore, Paths, SecretStore};
use cm_store::{BrowserIdentity, RestoreRecords, Store};
use cm_vm::qemu::QemuHypervisor;
use jiff::Timestamp;
use serde_json::json;
use sha2::{Digest, Sha256};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;
use zeroize::Zeroizing;

use super::super::{Result, api_code, failed, private};
use super::config::{Seed, ensure};

pub(super) struct Running {
    pub paths: Paths,
    shutdown: CancellationToken,
    task: Option<JoinHandle<std::result::Result<(), cm_daemon::DaemonError>>>,
    joined: bool,
}

impl Running {
    pub fn spawn(paths: Paths, helper: &Path, secrets: Arc<MemoryStore>) -> Result<Self> {
        let home = paths.data_dir().join("owned-home");
        private(&home)?;
        let lock = cm_daemon::acquire_lock(&paths)
            .map_err(|_| failed("private_daemon_lock_failed"))?
            .ok_or_else(|| failed("private_daemon_already_running"))?;
        let shutdown = CancellationToken::new();
        let task = tokio::spawn(cm_daemon::serve(
            Options {
                paths: paths.clone(),
                runtime: RuntimeChoice::Hypervisor(Arc::new(
                    QemuHypervisor::with_helper(helper)
                        .map_err(|_| failed("private_daemon_helper_failed"))?,
                )),
                secrets: secrets.clone(),
                home: home.clone(),
                timing: Timing {
                    backup_work_factor: 4,
                    stop_timeout: Duration::from_secs(30),
                    ..Timing::default()
                },
                shortcuts: ShortcutOptions {
                    home,
                    shell: Some("/bin/zsh".into()),
                    program: None,
                    ssh: None,
                },
                endpoints: Endpoints::unchecked(),
                open_app: Arc::new(|_, _| Ok(())),
                guest_browser: cm_daemon::GuestBrowserChoice::Never,
            },
            lock,
            LogFeed::new(),
            shutdown.clone(),
        ));
        Ok(Self {
            paths,
            shutdown,
            task: Some(task),
            joined: false,
        })
    }

    pub fn connection(&self) -> ConnectOptions {
        ConnectOptions::existing(cm_proto::ClientKind::Cli, self.paths.socket())
    }

    pub async fn ready(&self) -> Result<Client> {
        for _ in 0..240 {
            if tokio::net::UnixStream::connect(self.paths.socket())
                .await
                .is_ok()
            {
                return Client::connect(&self.connection()).await.map_err(api_code);
            }
            ensure(
                !self.task.as_ref().is_some_and(JoinHandle::is_finished),
                "private_daemon_exited",
            )?;
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        Err(failed("private_daemon_ready_timeout"))
    }

    pub async fn close(&mut self) -> Result<()> {
        self.shutdown.cancel();
        if let Some(task) = self.task.take() {
            tokio::time::timeout(Duration::from_secs(90), task)
                .await
                .map_err(|_| failed("private_daemon_stop_timeout"))?
                .map_err(|_| failed("private_daemon_join_failed"))?
                .map_err(|_| failed("private_daemon_stop_failed"))?;
            self.joined = true;
        }
        ensure(self.joined, "private_daemon_exit_unconfirmed")
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.shutdown.cancel();
    }
}

pub(super) fn prepare_source(
    seed: &Seed,
    paths: &Paths,
    socks: &cm_instance::testing::MockSocks,
    secrets: &MemoryStore,
) -> Result<Instance> {
    use cm_model::{
        Environment, Host, InstanceName, Locale, Proxy, ProxyId, ProxyName, Resources, Timezone,
    };
    let mut store =
        Store::open(&paths.state_db()).map_err(|_| failed("source_store_open_failed"))?;
    let now = Timestamp::now();
    let proxy = Proxy {
        id: ProxyId::generate(),
        name: ProxyName::parse("Private archive test proxy").map_err(|_| failed("proxy_name"))?,
        host: Host::parse("127.0.0.1").map_err(|_| failed("proxy_host"))?,
        port: std::num::NonZeroU16::new(socks.address().port())
            .ok_or_else(|| failed("proxy_port"))?,
        has_credentials: false,
        protocol: cm_model::ProxyProtocol::Socks5,
        detail: None,
        created_at: now,
        updated_at: now,
    };
    let instance = Instance {
        id: InstanceId::generate(),
        slot: Slot::FIRST,
        name: InstanceName::parse("Owned browser copy").map_err(|_| failed("instance_name"))?,
        color: cm_model::Color::Blue,
        proxy_id: Some(proxy.id),
        environment: Environment {
            timezone: Timezone::utc(),
            locale: Locale::parse(Locale::DEFAULT).map_err(|_| failed("instance_locale"))?,
        },
        resources: Resources {
            cpus: 2,
            memory_mib: 2048,
            disk_gib: 16,
        },
        hardware: cm_model::HardwareProfile::default(),
        proxy_location_override: None,
        share_sessions: false,
        sync_host_sessions: false,
        lan_access: false,
        claude_options: Vec::new(),
        task_limit: None,
        build_place: Default::default(),
        engine: Default::default(),
        claude_version: None,
        avatar: None,
        sort_order: 0,
        created_at: now,
        updated_at: now,
    };
    let mut preferences = store
        .load_preferences()
        .map_err(|_| failed("preferences_read"))?;
    preferences.idle_stop_minutes = 0;
    let records = RestoreRecords {
        proxies: vec![proxy],
        instances: vec![instance.clone()],
        folders: Vec::new(),
        port_forwards: Vec::new(),
        next_slot: Slot::new(2).ok_or_else(|| failed("slot"))?,
        preferences,
        restored_at: now,
    };
    let mut transaction = store
        .stage_restore(&records)
        .map_err(|_| failed("source_insert_failed"))?;
    if seed.source_encryption_version == 1 {
        let mut bytes = Zeroizing::new([0_u8; 32]);
        getrandom::fill(bytes.as_mut()).map_err(|_| failed("fixture_random_failed"))?;
        let identity = BrowserIdentity {
            seed: bytes,
            algorithm_version: cm_store::BROWSER_FINGERPRINT_VERSION,
            encryption_version: 1,
            encryption_key_id: Some(BrowserKeyId::generate()),
        };
        let mut key = Zeroizing::new([0_u8; 32]);
        getrandom::fill(key.as_mut()).map_err(|_| failed("fixture_random_failed"))?;
        secrets
            .insert_browser_key(
                identity
                    .encryption_key_id
                    .ok_or_else(|| failed("fixture_key_reference"))?,
                &BrowserEncryptionKey::from_bytes(*key),
            )
            .map_err(|_| failed("fixture_key_insert"))?;
        transaction
            .restore_browser_identity(instance.id, &identity)
            .map_err(|_| failed("fixture_identity_insert"))?;
    }
    transaction
        .commit()
        .map_err(|_| failed("fixture_store_commit"))?;
    Ok(instance)
}

pub(super) fn identity(
    paths: &Paths,
    secrets: &MemoryStore,
    id: InstanceId,
) -> Result<serde_json::Value> {
    let store = Store::open(&paths.state_db()).map_err(|_| failed("identity_store_open"))?;
    let identity = store
        .browser_identity(id)
        .map_err(|_| failed("identity_read"))?;
    let seed_hash = Sha256::digest(identity.seed.as_slice())
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let key_hash = identity
        .encryption_key_id
        .map(|key_id| {
            secrets.browser_key(key_id).map(|key| {
                key.map(|key| {
                    Sha256::digest(key.as_bytes())
                        .iter()
                        .map(|byte| format!("{byte:02x}"))
                        .collect::<String>()
                })
            })
        })
        .transpose()
        .map_err(|_| failed("identity_key_read"))?
        .flatten();
    Ok(
        json!({"seedSha256":seed_hash,"algorithm":identity.algorithm_version,"encryptionVersion":identity.encryption_version,"keyReference":identity.encryption_key_id.map(|id|id.to_string()),"keyPresent":key_hash.is_some(),"keySha256":key_hash}),
    )
}

pub(super) fn browser_key(
    paths: &Paths,
    secrets: &MemoryStore,
    id: InstanceId,
) -> Result<Option<BrowserEncryptionKey>> {
    let store = Store::open(&paths.state_db()).map_err(|_| failed("session_key_store_open"))?;
    let identity = store
        .browser_identity(id)
        .map_err(|_| failed("session_identity_read"))?;
    if identity.encryption_version == 0 {
        return Ok(None);
    }
    ensure(
        identity.encryption_version == 1,
        "session_encryption_version",
    )?;
    let reference = identity
        .encryption_key_id
        .ok_or_else(|| failed("session_key_reference_missing"))?;
    secrets
        .browser_key(reference)
        .map_err(|_| failed("session_key_read"))?
        .map(Some)
        .ok_or_else(|| failed("session_key_missing"))
}

pub(super) fn paths(seed: &Seed, name: &str) -> Paths {
    Paths::with_root(Profile::Dev, seed.root.join(name))
}
