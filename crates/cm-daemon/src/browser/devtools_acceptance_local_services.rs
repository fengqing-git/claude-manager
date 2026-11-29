//! Real-core local-service fixture support; never opens an existing profile.

#[path = "devtools_acceptance_local_cases.rs"]
mod cases;
#[path = "devtools_acceptance_local_cleanup.rs"]
mod cleanup;
#[path = "devtools_acceptance_local_denials.rs"]
mod denials;
#[path = "devtools_acceptance_local_driver.rs"]
mod driver;
#[path = "devtools_acceptance_local_proxy.rs"]
mod proxy;
#[path = "devtools_acceptance_local_request_events.rs"]
mod request_events;
#[path = "devtools_acceptance_local_resources.rs"]
mod resources;
#[path = "devtools_acceptance_local_server.rs"]
mod server;
#[cfg(target_os = "macos")]
#[path = "devtools_acceptance_local_keychain.rs"]
mod single_keychain;

use std::io;
use std::sync::Arc;

use cm_model::{
    BrowserLocalServiceTarget, Environment, InstanceId, InstanceName, Locale, Resources, Timezone,
};
use cm_store::{BrowserLocalServiceRecord, NewInstanceRecord, Store};
use jiff::Timestamp;
use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::protocol::ensure;
use super::{Config, Fixture, Result, mcp};
use crate::browser::broker::test_counters::{Observation, observe};
use crate::browser::local_services::{LocalLaunch, LocalServices};
use crate::browser::runtime::Launch;
use crate::instance::InstanceHandle;
use crate::store_handle::StoreHandle;
use driver::Participant;

#[test]
fn the_host_only_fixture_handle_has_no_actor_or_guest_connection() {
    let handle = crate::instance::InstanceHandle::unstarted_browser_fixture();
    assert!(matches!(
        handle.status().state,
        cm_proto::InstanceState::Stopped
    ));
    assert!(handle.account().is_none());
}

#[cfg(target_os = "macos")]
#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens exactly one fresh owned browser for interactive keychain warmup; requires explicit nonzero warmup config and authorization"]
async fn single_owned_browser_keychain_warmup() -> Result<()> {
    single_keychain::run().await
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens two fresh real core profiles and owned loopback fixtures; requires explicit authorization and BROWSER_DEVTOOLS_ACCEPTANCE_CONFIG"]
async fn host_policy_service_worker_and_cache_are_isolated() -> Result<()> {
    let config = Config::load()?;
    let core: serde_json::Value = serde_json::from_slice(&std::fs::read(config.core_manifest())?)?;
    ensure(
        core["local_services_gate"] == 1,
        "the real fixture requires a core with the request-context gate",
    )?;
    config.write_json("local-services-started.json", &json!({"v":1,"started_utc":Timestamp::now(),
        "scope":"fresh core + host loopback only; no real VM or installed product",
        "core_manifest_sha256":config.core_manifest_sha256,"runtime_manifest_sha256":config.runtime_manifest_sha256}))?;
    let mut store = Store::open_in_memory()?;
    let mut entries = Vec::new();
    for label in ["a", "b"] {
        let instance = store.create_instance(NewInstanceRecord {
            id: InstanceId::generate(),
            name: InstanceName::parse(&format!("CM Local Fixture {label}"))?,
            color: None,
            proxy_id: None,
            environment: Environment {
                timezone: Timezone::utc(),
                locale: Locale::parse("en_US.UTF-8")?,
            },
            resources: Resources::DEFAULT,
            hardware: cm_model::HardwareProfile::default(),
            share_sessions: false,
            sync_host_sessions: false,
            claude_version: None,
            created_at: Timestamp::now(),
        })?;
        let identity = store.browser_identity(instance.id)?;
        let nonce = format!(
            "cm-local-{label}-{}",
            InstanceId::generate().as_uuid().simple()
        );
        entries.push((instance, identity, nonce));
    }
    let observations = entries
        .iter()
        .map(|entry| observe(entry.0.id).map(|observation| (entry.0.id, observation)))
        .collect::<io::Result<Vec<_>>>()?;
    let nonces = entries
        .iter()
        .map(|entry| entry.2.clone())
        .collect::<Vec<_>>();
    let host = server::Server::start(&nonces, None).await?;
    let public = server::Server::start(&nonces, Some(host.port)).await?;
    let proxy = proxy::Proxy::start(public.port).await?;
    let service = LocalServices::new(StoreHandle::new(store), CancellationToken::new());
    let accounts = [entries[0].0.id, entries[1].0.id];
    let mut launches = Vec::new();
    for (instance, identity, nonce) in entries {
        let profile = config
            .output
            .join("profiles")
            .join(instance.id.to_string())
            .join("browser");
        cm_platform::create_private_dir(
            profile
                .parent()
                .ok_or_else(|| io::Error::other("no fixture profile parent"))?,
        )?;
        let (identity, key) = super::with_account_key(identity)?;
        let launch = Launch {
            encryption_key: Some(key),
            local: Some(LocalLaunch {
                service: Arc::clone(&service),
                guest: InstanceHandle::unstarted_browser_fixture(),
            }),
            instance,
            profile,
            identity,
            url: "about:blank".parse()?,
            network: Arc::clone(&proxy.network),
            location: None,
            ui_language: None,
        };
        launches.push(Some((nonce, launch)));
    }
    let report = cleanup::run(&mut HostScenario {
        config: &config,
        service: &service,
        host: &host,
        public: &public,
        launches,
        accounts,
        observations: &observations,
    })
    .await;
    let result = report.result();
    let saved = config.write_json("local-services-receipt.json", &json!({"v":1,"completed_utc":Timestamp::now(),
        "passed":report.passed,
        "exercise":report.exercise,"failure":result.as_ref().err().map(ToString::to_string),
        "interactive_keychain_warmup_seconds":config.interactive_keychain_warmup_seconds,
        "network_observation":report.before_cleanup["network"],
        "broker_observation":{"before_cleanup":report.before_cleanup["broker"],"after_cleanup":report.after_cleanup["broker"]},
        "first_core_closed":report.closes[0].passed,"second_core_closed":report.closes[1].passed,
        "first_permission_removed":report.revocations[0].passed,"cross_port_permission_removed":report.revocations[1].passed,"second_permission_removed":report.revocations[2].passed,"only_new_fixture_profiles":true,
        "cleanup":report,
        "guest_vm_runtime":"not_run","installed_product_wfp_etw":"not_run",
        "core_manifest_sha256":config.core_manifest_sha256,"runtime_manifest_sha256":config.runtime_manifest_sha256}));
    match (result, saved) {
        (result, Ok(())) => result,
        (Ok(()), Err(error)) => Err(error),
        (Err(failure), Err(error)) => Err(io::Error::other(format!(
            "{failure}; saving the fixture cleanup receipt failed: {error}"
        ))
        .into()),
    }
}

struct HostScenario<'a> {
    config: &'a Config,
    service: &'a LocalServices,
    host: &'a server::Server,
    public: &'a server::Server,
    launches: Vec<Option<(String, Launch)>>,
    accounts: [InstanceId; 2],
    observations: &'a [(InstanceId, Observation)],
}

#[async_trait::async_trait(?Send)]
impl cleanup::Scenario for HostScenario<'_> {
    type Participant = Participant;

    async fn launch(&mut self, index: usize) -> Result<Participant> {
        let (nonce, launch) = self
            .launches
            .get_mut(index)
            .and_then(Option::take)
            .ok_or_else(|| io::Error::other("fixture launch was not prepared"))?;
        if index == 0 {
            self.service
                .set(BrowserLocalServiceRecord {
                    instance: self.accounts[0],
                    target: BrowserLocalServiceTarget::Host,
                    port: self.host.port,
                    enabled: true,
                })
                .await?;
        }
        let label = if index == 0 { "local-a" } else { "local-b" };
        Participant::launch(self.config, label, nonce, launch).await
    }

    async fn exercise(&mut self, participants: &mut [Participant]) -> Result<serde_json::Value> {
        let (first, second) = participants.split_at_mut(1);
        let (first, second) = (&mut first[0], &mut second[0]);
        if let Some(limit) = self.config.keychain_warmup_limit()? {
            let url = self.host.url(&first.nonce, "interactive-keychain-warmup");
            first.warm_keychain(self.config, &url, limit).await?;
        }
        cases::exercise(
            self.config,
            self.service,
            self.host,
            self.public,
            first,
            second,
        )
        .await
    }

    async fn revoke(&mut self, index: usize) -> Result<()> {
        let (instance, port) = [
            (self.accounts[0], self.host.port),
            (self.accounts[0], self.public.port),
            (self.accounts[1], self.host.port),
        ][index];
        self.service
            .set(BrowserLocalServiceRecord {
                instance,
                target: BrowserLocalServiceTarget::Host,
                port,
                enabled: false,
            })
            .await?;
        Ok(())
    }

    async fn close(participant: &mut Participant) -> Result<()> {
        participant.finish().await
    }

    fn observe(&self) -> serde_json::Value {
        json!({"broker":broker_observation(self.observations),
            "network":{"host_connections":self.host.connections(),"host_hits":self.host.observed(),
            "public_connections":self.public.connections(),"public_hits":self.public.observed()}})
    }
}

fn broker_observation(observations: &[(InstanceId, Observation)]) -> serde_json::Value {
    json!(
        observations
            .iter()
            .map(|(account, observation)| {
                json!({"account":account,"counters":observation.snapshot()})
            })
            .collect::<Vec<_>>()
    )
}
