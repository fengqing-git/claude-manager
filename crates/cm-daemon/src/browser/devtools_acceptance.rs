//! Ignored real MCP/private-CDP fixture. Never run without explicit browser-test authorization.
//! BROWSER_DEVTOOLS_ACCEPTANCE_CONFIG names a dedicated config; output must not exist.
//! Uses only new profiles and owned fixture pages. No OS focus, keyboard or mouse input.

#[path = "devtools_acceptance_claude_links.rs"]
mod claude_links;
#[path = "devtools_acceptance_console.rs"]
mod console;
#[path = "devtools_acceptance_isolation.rs"]
mod isolation;
#[path = "devtools_acceptance_lan.rs"]
mod lan;
#[path = "devtools_acceptance_local_services.rs"]
mod local_services;
#[path = "devtools_acceptance_mcp.rs"]
mod mcp;
#[path = "devtools_acceptance_protocol.rs"]
mod protocol;
#[path = "devtools_acceptance_renderer_stress.rs"]
mod renderer_stress;
#[path = "devtools_acceptance_upgrade.rs"]
mod upgrade;

use super::devtools_fixture::Fixture;
use crate::browser::runtime::Launch;
use crate::mcp::FixtureMcp;
use cm_model::{Environment, InstanceId, InstanceName, Locale, Resources, Timezone};
use cm_store::{NewInstanceRecord, Store};
use jiff::Timestamp;
use mcp::{
    capture, initialize, new_selected_page, page_ids, pages, read_nonce, text, tool, wait_for_pages,
};
pub(super) use protocol::Config;
use protocol::{RejectingProxy, ensure};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::io;
use std::sync::Arc;
use std::time::Duration;

pub(super) type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

/// Gives a fresh fixture identity an account key, as every current account has, so the core
/// never waits on the Keychain (a fresh profile without one stalls and fails to launch).
pub(super) fn with_account_key(
    mut identity: cm_store::BrowserIdentity,
) -> Result<(cm_store::BrowserIdentity, cm_platform::BrowserEncryptionKey)> {
    identity.encryption_version = cm_store::BROWSER_ENCRYPTION_VERSION;
    identity.encryption_key_id = Some(cm_model::BrowserKeyId::generate());
    let mut key = [0; 32];
    getrandom::fill(&mut key)?;
    Ok((identity, cm_platform::BrowserEncryptionKey::from_bytes(key)))
}

async fn exercise(config: &Config, browser: &Fixture, instance: InstanceId) -> Result<Value> {
    let hub = browser.hub()?;
    let states = config.output.join("instances");
    let mut first = FixtureMcp::spawn(&config.runtime, &states, instance, Arc::clone(&hub)).await?;
    let mut second = FixtureMcp::spawn(&config.runtime, &states, instance, hub).await?;
    initialize(&mut first, config, "a").await?;
    initialize(&mut second, config, "b").await?;
    let mut owned = Vec::new();
    let mut nonces = Vec::new();
    for (label, client) in [("a", &mut first), ("b", &mut second)] {
        let before = wait_for_pages(client, config, label).await?;
        ensure(
            pages(&before)?.iter().all(|page| {
                page["url"].as_str().is_some_and(|url| {
                    matches!(
                        url,
                        "about:blank" | "chrome://newtab/" | "chrome://new-tab-page/"
                    )
                })
            }),
            "a fresh fixture must not contain external pages",
        )?;
        let created = tool(
            client,
            config,
            &format!("{label}-new-page"),
            "new_page",
            json!({"url":"about:blank","background":true}),
        )
        .await?;
        let page = new_selected_page(&created, &page_ids(&before)?)?;
        let nonce = format!(
            "cm-fixture-{}-{label}",
            InstanceId::generate().as_uuid().simple()
        );
        let expression = format!(
            "() => {{const nonce={};document.title=nonce;document.body.replaceChildren();const heading=document.createElement('h1');heading.textContent=nonce;document.body.append(heading);document.body.dataset.cmFixture=nonce;return {{nonce,href:location.href}};}}",
            serde_json::to_string(&nonce)?
        );
        tool(
            client,
            config,
            &format!("{label}-set-dom"),
            "evaluate_script",
            json!({"pageId":page,"function":expression,"waitForStableDom":false}),
        )
        .await?;
        owned.push(page);
        nonces.push(nonce);
    }
    let (left, right) = tokio::try_join!(
        read_nonce(&mut first, config, "a-read-nonce", owned[0]),
        read_nonce(&mut second, config, "b-read-nonce", owned[1])
    )?;
    ensure(
        text(&left).contains(&nonces[0])
            && !text(&left).contains(&nonces[1])
            && text(&right).contains(&nonces[1])
            && !text(&right).contains(&nonces[0]),
        "private generations or requested page IDs crossed connections",
    )?;
    let first_image = capture(&mut first, config, "a", &nonces[0], owned[0]).await?;
    let second_image = capture(&mut second, config, "b", &nonces[1], owned[1]).await?;
    for (index, label, client) in [(0, "a", &mut first), (1, "b", &mut second)] {
        let observed = read_nonce(
            client,
            config,
            &format!("{label}-before-close"),
            owned[index],
        )
        .await?;
        ensure(
            text(&observed).contains(&nonces[index]),
            "only a page with the owned nonce may close",
        )?;
        let closed = tool(
            client,
            config,
            &format!("{label}-close-page"),
            "close_page",
            json!({"pageId":owned[index]}),
        )
        .await?;
        ensure(
            !page_ids(&closed)?.contains(&owned[index]),
            "the owned page did not close",
        )?;
    }
    tokio::time::timeout(Duration::from_secs(20), first.eof()).await??;
    ensure(browser.alive(), "MCP EOF closed the managed browser")?;
    tool(
        &mut second,
        config,
        "b-after-peer-eof",
        "list_pages",
        json!({}),
    )
    .await?;
    tokio::time::timeout(Duration::from_secs(20), second.disconnect()).await??;
    tokio::time::sleep(Duration::from_millis(350)).await;
    ensure(
        browser.alive(),
        "MCP cancellation closed the managed browser",
    )?;
    Ok(
        json!({"tools":32,"two_actual_private_connections":true,"per_connection_dom_nonces":nonces,
        "responses_and_page_ids_correctly_routed":true,"per_connection_page_ids":owned,"created_pages_closed":owned,
        "page_images":[first_image,second_image],"browser_alive_after_eof":true,
        "eof_node_exit_zero_verified":true,"disconnect_stopped_only_own_node":true,
        "browser_alive_after_disconnect":true,"preconnected_test_bridge":true,
        "production_lazy_startup_tested_here":false,"new_page_background":true,
        "official_page_focus_emulation":true,"os_focus_keyboard_mouse_operations":false}),
    )
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens only a fresh real production-core profile; requires explicit authorization and BROWSER_DEVTOOLS_ACCEPTANCE_CONFIG"]
async fn official_mcp_controls_only_its_new_private_profile() -> Result<()> {
    let config = Config::load()?;
    config.write_json("started.json", &json!({"v":1,"started_utc":Timestamp::now(),"scope":"real MCP to private CDP, fresh profile only",
        "core_manifest_sha256":config.core_manifest_sha256,"runtime_manifest_sha256":config.runtime_manifest_sha256}))?;
    let proxy = RejectingProxy::start().await?;
    let mut store = Store::open_in_memory()?;
    let account = store.create_instance(NewInstanceRecord {
        id: InstanceId::generate(),
        name: InstanceName::parse("CM DevTools Fixture")?,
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
    let profile = config
        .output
        .join("profiles")
        .join(account.id.to_string())
        .join("browser");
    cm_platform::create_private_dir(
        profile
            .parent()
            .ok_or_else(|| io::Error::other("fixture profile has no parent"))?,
    )?;
    let (identity, key) = with_account_key(store.browser_identity(account.id)?)?;
    let launch = Launch {
        encryption_key: Some(key),
        local: None,
        identity,
        instance: account.clone(),
        profile: profile.clone(),
        url: "about:blank".parse()?,
        network: Arc::clone(&proxy.network),
        location: None,
        ui_language: None,
    };
    let mut browser = Fixture::launch(&config, launch).await?;
    let operations = exercise(&config, &browser, account.id).await;
    let closed = browser.close().await;
    let normal = fs_profile_normal(&profile);
    let passed = operations.is_ok()
        && closed.is_ok()
        && normal.as_ref().is_ok_and(|normal| *normal)
        && !browser.alive();
    let receipt = json!({"v":1,"functional_passed":passed,"finished_utc":Timestamp::now(),"account":account.id,
        "core_manifest_sha256":config.core_manifest_sha256,"runtime_manifest_sha256":config.runtime_manifest_sha256,
        "operations":operations.as_ref().ok(),"operation_error":operations.as_ref().err().map(ToString::to_string),
        "close_error":closed.as_ref().err().map(ToString::to_string),"profile_normal_exit":normal.as_ref().is_ok_and(|normal| *normal),
        "profile_check_error":normal.as_ref().err().map(ToString::to_string),"browser_alive_after_close":browser.alive(),
        "loopback_proxy_connections_rejected":proxy.attempts(),"external_sites_requested":false,"hardware_requested":false,
        "existing_account_service_wfp_modified":false,"windows_wfp_verified":false,"network_isolation_tested":false,
        "network_isolation_passed":Value::Null,"limitations":["functional private-CDP fixture only; OS/network isolation requires independent evidence"]});
    config.write_json("receipt.json", &receipt)?;
    operations?;
    closed?;
    ensure(normal?, "the fresh profile did not record a Normal exit")?;
    ensure(
        !browser.alive(),
        "the fixture browser remained alive after normal close",
    )
}

fn fs_profile_normal(profile: &std::path::Path) -> Result<bool> {
    let path = profile.join("Default/Preferences");
    ensure(
        std::fs::symlink_metadata(&path)?.is_file()
            && std::fs::metadata(&path)?.len() <= 4 * 1024 * 1024,
        "the fresh profile preferences are not a bounded regular file",
    )?;
    let value: Value = serde_json::from_slice(&std::fs::read(path)?)?;
    Ok(value["profile"]["exit_type"] == "Normal")
}

#[test]
fn only_a_new_selected_blank_page_can_be_owned_for_closing() {
    let existing = BTreeSet::from([0]);
    let response = |id, url, selected| json!({"result":{"structuredContent":{"pages":[{"id":id,"url":url,"selected":selected}]}}});
    assert!(new_selected_page(&response(0, "about:blank", true), &existing).is_err());
    assert!(new_selected_page(&response(1, "https://example.invalid/", true), &existing).is_err());
    assert!(new_selected_page(&response(1, "about:blank", false), &existing).is_err());
    let incremental = json!({"result":{"structuredContent":{"openedPages":[{"id":1,"url":"about:blank","selected":true}]}}});
    assert!(new_selected_page(&incremental, &existing).is_err());
    assert!(matches!(
        new_selected_page(&response(1, "about:blank", true), &existing),
        Ok(1)
    ));
}
