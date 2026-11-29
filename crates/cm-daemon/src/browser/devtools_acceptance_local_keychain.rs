use std::io;
use std::sync::Arc;

use cm_model::{
    BrowserLocalServiceTarget, Environment, InstanceId, InstanceName, Locale, Resources, Timezone,
};
use cm_store::{BrowserLocalServiceRecord, NewInstanceRecord, Store};
use jiff::Timestamp;
use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::super::protocol::RejectingProxy;
use super::driver::Participant;
use super::server::Server;
use super::{Config, Result, ensure};
use crate::browser::broker::test_counters::observe;
use crate::browser::local_services::{LocalLaunch, LocalServices};
use crate::browser::runtime::Launch;
use crate::instance::InstanceHandle;
use crate::store_handle::StoreHandle;

pub(super) async fn run() -> Result<()> {
    let config = Config::load()?;
    let limit = config.keychain_warmup_limit()?.ok_or_else(|| {
        io::Error::other("the single-browser keychain fixture requires explicit warmup opt-in")
    })?;
    let core: serde_json::Value = serde_json::from_slice(&std::fs::read(config.core_manifest())?)?;
    ensure(
        core["local_services_gate"] == 1,
        "the single-browser fixture requires the request-context core gate",
    )?;
    config.write_json(
        "single-browser-keychain-started.json",
        &json!({"v":1,"started_utc":Timestamp::now(),"browser_count":1,
            "warmup_only":true,"limit_seconds":limit.as_secs(),
            "automatic_keychain_interaction":false,"global_input":"not_used",
            "core_manifest_sha256":config.core_manifest_sha256,
            "runtime_manifest_sha256":config.runtime_manifest_sha256}),
    )?;

    let mut store = Store::open_in_memory()?;
    let instance = store.create_instance(NewInstanceRecord {
        id: InstanceId::generate(),
        name: InstanceName::parse("CM Single Keychain Fixture")?,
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
    let id = instance.id;
    let identity = store.browser_identity(id)?;
    let nonce = format!(
        "cm-local-keychain-{}",
        InstanceId::generate().as_uuid().simple()
    );
    let observed = observe(id)?;
    let host = Server::start(std::slice::from_ref(&nonce), None).await?;
    let proxy = RejectingProxy::start().await?;
    let service = LocalServices::new(StoreHandle::new(store), CancellationToken::new());
    let profile = config
        .output
        .join("profiles")
        .join(id.to_string())
        .join("browser");
    cm_platform::create_private_dir(
        profile
            .parent()
            .ok_or_else(|| io::Error::other("no fixture profile parent"))?,
    )?;
    let mut grant = BrowserLocalServiceRecord {
        instance: id,
        target: BrowserLocalServiceTarget::Host,
        port: host.port,
        enabled: true,
    };
    service.set(grant.clone()).await?;
    let launch = Launch {
        encryption_key: None,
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
    let url = host.url(&nonce, "interactive-keychain-warmup");
    let mut participant = None;
    let outcome = async {
        participant = Some(Participant::launch(&config, "local-a", nonce.clone(), launch).await?);
        let account = participant.as_mut().ok_or_else(|| io::Error::other("no owned browser"))?;
        account.warm_keychain(&config, &url, limit).await?;
        let page = account.cdp(&config,"single-keychain-owned-page","Runtime.evaluate",
            json!({"expression":"new Promise(resolve=>{const read=()=>resolve({nonce:document.body?.dataset.cmFixture ?? '',href:location.href});if(document.readyState==='loading')document.addEventListener('DOMContentLoaded',read,{once:true});else read();})",
                "awaitPromise":true,"returnByValue":true}),true).await?;
        ensure(
            page["result"]["result"]["value"]["nonce"].as_str() == Some(nonce.as_str())
                && page["result"]["result"]["value"]["href"].as_str() == Some(url.as_str())
                && host.hits("/interactive-keychain-warmup") > 0,
            "the single warmup did not display the owned HTTP nonce",
        )
    }.await;
    let broker_before_cleanup = observed.snapshot();
    let host_connections = host.connections();
    let host_hits = host.observed();
    grant.enabled = false;
    let revoked = service.set(grant).await;
    let closed = match participant.as_mut() {
        Some(account) => Some(account.finish().await),
        None => None,
    };
    let core_closed = closed.as_ref().map(std::result::Result::is_ok);
    config.write_json("single-browser-keychain-receipt.json",
        &json!({"v":1,"completed_utc":Timestamp::now(),"account":id,"browser_count":1,
            "warmup_only":true,"warmup_completed":outcome.is_ok() && revoked.is_ok() && core_closed==Some(true),
            "failure":outcome.as_ref().err().map(ToString::to_string),"core_closed":core_closed,
            "permission_removed":revoked.is_ok(),"interactive_keychain_warmup_seconds":limit.as_secs(),
            "network_observation":{"host_connections":host_connections,"host_hits":host_hits,
                "rejected_proxy_attempts":proxy.attempts()},
            "broker_observation":{"before_cleanup":broker_before_cleanup,"after_cleanup":observed.snapshot()},
            "only_new_fixture_profiles":true,"automatic_keychain_interaction":false,"global_input":"not_used",
            "pwa_hmr_acceptance":"not_run","two_profile_isolation":"not_run","guest_vm_runtime":"not_run",
            "installed_product":"not_run","core_manifest_sha256":config.core_manifest_sha256,
            "runtime_manifest_sha256":config.runtime_manifest_sha256}))?;
    outcome?;
    revoked?;
    if let Some(closed) = closed {
        closed?;
    }
    ensure(
        core_closed == Some(true),
        "the sole owned browser did not close normally",
    )
}
