use std::sync::Arc;

use cm_instance::{InstanceRuntime, StopMode};
use cm_model::{BrowserLocalServiceTarget, InstanceId};
use cm_platform::{MemoryStore, Paths};
use cm_proto::{
    BrowserLocalServicesQuery, CreateAccountArchive, InstanceTarget, OpenAccountArchive,
    RemoveBrowserLocalService, SetBrowserLocalService, SetMcpEnabled, StartInstance, StopInstance,
    method,
};
use serde_json::{Value, json};

use super::super::{PASSWORD, Result, api_code, failed, private, whole_hash};
use super::{
    bridge::Guest,
    config::{Seed, ensure, tree_hash},
    daemon::{self, Running},
    linux_identity,
    mcp::Page,
    profile_canary, session_archive, sessions,
    site::Site,
    storage,
};

#[path = "workflow_linux.rs"]
mod linux;
#[path = "workflow_run.rs"]
mod run;

pub(super) struct Owned {
    pub seed: Seed,
    source_paths: Paths,
    target_paths: Paths,
    source_keys: Arc<MemoryStore>,
    target_keys: Arc<MemoryStore>,
    source: Option<Running>,
    target: Option<Running>,
    bootstrap: Option<InstanceRuntime>,
    guest: Option<Guest>,
    site: Option<Site>,
    proxy: Option<cm_instance::testing::MockSocks>,
    id: Option<InstanceId>,
    target_id: Option<InstanceId>,
    args: Vec<String>,
}

impl Owned {
    pub fn new(seed: Seed) -> Self {
        Self {
            source_paths: daemon::paths(&seed, "s"),
            target_paths: daemon::paths(&seed, "t"),
            source_keys: Arc::new(MemoryStore::new()),
            target_keys: Arc::new(MemoryStore::new()),
            seed,
            source: None,
            target: None,
            bootstrap: None,
            guest: None,
            site: None,
            proxy: None,
            id: None,
            target_id: None,
            args: Vec::new(),
        }
    }

    fn phase(&self, report: &mut Value, name: &str) -> Result<()> {
        report["phase"] = name.into();
        self.seed.save("receipt.json", report)
    }

    fn account_id(&self, target: bool) -> Result<InstanceId> {
        if target { self.target_id } else { self.id }.ok_or_else(|| failed("account_missing"))
    }

    async fn source_snapshot(&self) -> Result<Value> {
        let paths = self.source_paths.clone();
        let keys = self.source_keys.clone();
        let id = self.account_id(false)?;
        let url = self
            .site
            .as_ref()
            .ok_or_else(|| failed("site_missing"))?
            .url("app");
        let nonce = self.seed.nonce.clone();
        let canary_required = self.seed.source_encryption_version == 1;
        tokio::task::spawn_blocking(move || {
            let root=paths.instance_dir(id);
            let key=daemon::browser_key(&paths,&keys,id)?;
            let canary=if canary_required {Some(profile_canary::verify(&root.join("browser"),key.as_ref().ok_or_else(||failed("canary_source_key_missing"))?,&nonce)?)}else{None};
            Ok(json!({"identity":daemon::identity(&paths,&keys,id)?,"virtualMachine":linux_identity::machine_state(&root)?,"diskSha256":whole_hash(&root.join("vm/disk.img"))?,"profileSha256":tree_hash(&root.join("browser"))?,"sessions":sessions::snapshot(&root.join("browser"),key.as_ref(),&url,&nonce)?,"canary":canary}))
        }).await.map_err(|_|failed("source_hash_worker_failed"))?
    }

    async fn canary(&self, target: bool, inject: bool) -> Result<Value> {
        if self.seed.source_encryption_version == 0 {
            return Ok(Value::Null);
        }
        let paths = if target {
            self.target_paths.clone()
        } else {
            self.source_paths.clone()
        };
        let keys = if target {
            self.target_keys.clone()
        } else {
            self.source_keys.clone()
        };
        let id = self.account_id(target)?;
        let nonce = self.seed.nonce.clone();
        tokio::task::spawn_blocking(move || {
            let key = daemon::browser_key(&paths, &keys, id)?
                .ok_or_else(|| failed("canary_key_missing"))?;
            let profile = paths.instance_dir(id).join("browser");
            let proof = if inject {
                profile_canary::inject(&profile, &key, &nonce)?
            } else {
                profile_canary::verify(&profile, &key, &nonce)?
            };
            serde_json::to_value(proof).map_err(|_| failed("canary_proof_json"))
        })
        .await
        .map_err(|_| failed("canary_worker_failed"))?
    }

    async fn browse(&mut self, target: bool, setup: bool, label: &str) -> Result<Value> {
        let id = self.account_id(target)?;
        let running = if target {
            self.target.as_ref()
        } else {
            self.source.as_ref()
        }
        .ok_or_else(|| failed("daemon_missing"))?;
        let client = running.ready().await?;
        let project = self.seed.project(target);
        private(&project)?;
        super::checks::share(&client, id, &project).await?;
        let port = self
            .site
            .as_ref()
            .ok_or_else(|| failed("site_missing"))?
            .port;
        client
            .call::<method::McpSetEnabled>(SetMcpEnabled {
                server: "builtin:chrome-devtools".into(),
                instance: id.to_string(),
                enabled: true,
            })
            .await
            .map_err(api_code)?;
        // A rule for this computer's websites only works while host control is on.
        client
            .call::<method::McpSetEnabled>(SetMcpEnabled {
                server: "builtin:hostctl".into(),
                instance: id.to_string(),
                enabled: true,
            })
            .await
            .map_err(api_code)?;
        client
            .call::<method::BrowserLocalServiceSet>(SetBrowserLocalService {
                instance: id.to_string(),
                target: BrowserLocalServiceTarget::Host,
                port,
                enabled: true,
            })
            .await
            .map_err(api_code)?;
        client
            .call::<method::InstanceStart>(StartInstance {
                instance: id.to_string(),
                wait: true,
            })
            .await
            .map_err(api_code)?;
        let network = linux_identity::probe(
            running,
            id,
            &project,
            &self.seed.nonce,
            self.account_id(false)?,
        )
        .await?;
        self.guest = Some(Guest::start(running, id, &project, &self.seed.nonce).await?);
        let guest = self.guest.as_mut().ok_or_else(|| failed("guest_missing"))?;
        let site = self.site.as_ref().ok_or_else(|| failed("site_missing"))?;
        let page = Page::open(
            guest,
            &self.seed,
            label,
            &site.url(if setup { "seed" } else { "app" }),
        )
        .await?;
        if setup {
            page.navigate(guest, &self.seed, &format!("{label}-app"), &site.url("app"))
                .await?;
        }
        let state = page
            .evaluate(
                guest,
                &self.seed,
                &format!("{label}-state"),
                &storage::script(&self.seed.nonce, setup)?,
            )
            .await?;
        storage::verify(&state, &self.seed.nonce)?;
        if setup {
            ensure(
                state["sessionStorage"] == self.seed.nonce,
                "source_session_storage_write_missing",
            )?;
        }
        let boot = guest.ready.clone();
        ensure(
            network["bootId"] == boot["bootId"],
            "browser_guest_restarted",
        )?;
        let closed = guest.close().await?;
        self.guest = None;
        Self::stop_runtime(running, id).await?;
        Ok(
            json!({"state":state,"guest":boot,"network":network,"bridgeCleanup":closed,"mcpTools":32}),
        )
    }

    async fn stop_runtime(running: &Running, id: InstanceId) -> Result<()> {
        let client = running.ready().await?;
        let browser = client
            .call::<method::BrowserClose>(InstanceTarget {
                instance: id.to_string(),
            })
            .await
            .map_err(api_code)?;
        ensure(
            browser.state == cm_proto::BrowserState::Stopped,
            "owned_browser_did_not_stop",
        )?;
        let status = client
            .call::<method::InstanceStop>(StopInstance {
                instance: id.to_string(),
                force: false,
            })
            .await
            .map_err(api_code)?;
        ensure(
            status.state == cm_proto::InstanceState::Stopped && status.sessions == 0,
            "owned_vm_did_not_stop",
        )?;
        let rules = client
            .call::<method::BrowserLocalServicesList>(BrowserLocalServicesQuery {
                instance: id.to_string(),
            })
            .await
            .map_err(api_code)?;
        for rule in rules {
            client
                .call::<method::BrowserLocalServiceRemove>(RemoveBrowserLocalService {
                    instance: id.to_string(),
                    target: rule.target,
                    port: rule.port,
                })
                .await
                .map_err(api_code)?;
        }
        client
            .call::<method::McpSetEnabled>(SetMcpEnabled {
                server: "builtin:chrome-devtools".into(),
                instance: id.to_string(),
                enabled: false,
            })
            .await
            .map_err(api_code)?;
        client
            .call::<method::McpSetEnabled>(SetMcpEnabled {
                server: "builtin:hostctl".into(),
                instance: id.to_string(),
                enabled: false,
            })
            .await
            .map_err(api_code)?;
        Ok(())
    }

    pub async fn close(&mut self) -> Value {
        let mut errors = Vec::new();
        let mut components = serde_json::Map::new();
        if let Some(guest) = &mut self.guest
            && let Err(error) = guest.close().await
        {
            errors.push(error);
        }
        self.guest = None;
        for (name, id, running) in [
            ("source", self.id, &mut self.source),
            ("target", self.target_id, &mut self.target),
        ] {
            let Some(running) = running else { continue };
            let mut stopped = false;
            if let Some(id) = id {
                match Self::stop_runtime(running, id).await {
                    Ok(()) => stopped = true,
                    Err(error) => errors.push(error),
                }
            }
            let joined = match running.close().await {
                Ok(()) => true,
                Err(error) => {
                    errors.push(error);
                    false
                }
            };
            components.insert(
                name.into(),
                json!({"browserAndVmStopped":stopped,"daemonJoined":joined}),
            );
        }
        if let Some(runtime) = &self.bootstrap
            && runtime.stop(StopMode::Graceful).await.is_err()
        {
            errors.push(failed("bootstrap_stop_failed"));
        }
        if let Some(site) = &mut self.site
            && let Err(error) = site.close().await
        {
            errors.push(error);
        }
        json!({"passed":errors.is_empty(),"errors":errors,"components":components,"forceStopUsed":false})
    }
}
