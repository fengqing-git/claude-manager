//! Requires the same isolated production-core fixture configuration as its parent.

use super::mcp::{
    capture, initialize, new_selected_page, page_ids, read_nonce, text, tool, wait_for_pages,
};
use super::protocol::{RejectingProxy, ensure};
use super::{Config, Fixture, Result, fs_profile_normal};
use crate::browser::devtools::Connection;
use crate::browser::runtime::Launch;
use crate::mcp::FixtureMcp;
use cm_model::{Environment, InstanceId, InstanceName, Locale, Resources, Timezone};
use cm_store::{NewInstanceRecord, Store};
use jiff::Timestamp;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

struct Account {
    id: InstanceId,
    profile: PathBuf,
    browser: Fixture,
}

impl Account {
    async fn launch(
        config: &Config,
        store: &mut Store,
        proxy: &RejectingProxy,
        label: &str,
    ) -> Result<Self> {
        let account = store.create_instance(NewInstanceRecord {
            id: InstanceId::generate(),
            name: InstanceName::parse(&format!("CM Isolated Fixture {label}"))?,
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
                .ok_or_else(|| io::Error::other("no fixture parent"))?,
        )?;
        let (identity, key) = super::with_account_key(store.browser_identity(account.id)?)?;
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
        Ok(Self {
            id: account.id,
            profile,
            browser: Fixture::launch(config, launch).await?,
        })
    }
}

async fn cdp(
    connection: &mut Connection,
    config: &Config,
    step: &str,
    method: &str,
    params: Value,
) -> Result<Value> {
    connection
        .send(&json!({"id":1,"method":method,"params":params}))
        .await?;
    let response = tokio::time::timeout(Duration::from_secs(15), async {
        while let Some(packet) = connection.output.recv().await {
            if packet.message["id"] == 1 {
                return Ok::<_, io::Error>(packet.message);
            }
        }
        Err(io::ErrorKind::UnexpectedEof.into())
    })
    .await??;
    config.write_json(&format!("{step}.json"), &response)?;
    Ok(response)
}

fn target_ids(response: &Value) -> Result<BTreeSet<String>> {
    response["result"]["targetInfos"]
        .as_array()
        .ok_or_else(|| io::Error::other("no actual target list"))?
        .iter()
        .map(|target| {
            target["targetId"]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| io::Error::other("an actual target has no ID").into())
        })
        .collect()
}

fn nonce_target(response: &Value, nonce: &str) -> Result<String> {
    let matches = response["result"]["targetInfos"]
        .as_array()
        .ok_or_else(|| io::Error::other("no actual target list"))?
        .iter()
        .filter(|target| {
            target["type"] == "page" && target["url"] == "about:blank" && target["title"] == nonce
        })
        .collect::<Vec<_>>();
    ensure(
        matches.len() == 1,
        "the owned page has no unique actual target",
    )?;
    Ok(matches[0]["targetId"]
        .as_str()
        .ok_or_else(|| io::Error::other("the owned target has no ID"))?
        .to_owned())
}

async fn cannot_attach_peer(
    config: &Config,
    first: &Account,
    second: &Account,
    nonces: &[String; 2],
) -> Result<Value> {
    let mut left = first.browser.hub()?.connect().await?;
    let mut right = second.browser.hub()?.connect().await?;
    let (left_targets, right_targets) = tokio::try_join!(
        cdp(
            &mut left,
            config,
            "a-actual-targets",
            "Target.getTargets",
            json!({})
        ),
        cdp(
            &mut right,
            config,
            "b-actual-targets",
            "Target.getTargets",
            json!({})
        ),
    )?;
    ensure(
        target_ids(&left_targets)?.is_disjoint(&target_ids(&right_targets)?),
        "separate profiles exposed overlapping targets",
    )?;
    let left_target = nonce_target(&left_targets, &nonces[0])?;
    let right_target = nonce_target(&right_targets, &nonces[1])?;
    for (label, connection, foreign) in [
        ("a", &mut left, &right_target),
        ("b", &mut right, &left_target),
    ] {
        for method in ["Target.getTargetInfo", "Target.attachToTarget"] {
            let mut params = json!({"targetId":foreign});
            if method == "Target.attachToTarget" {
                params["flatten"] = true.into();
            }
            let step = format!(
                "{label}-foreign-{}",
                method.strip_prefix("Target.").unwrap_or(method)
            );
            let response = cdp(connection, config, &step, method, params).await?;
            ensure(
                response["error"].is_object() && response.get("result").is_none(),
                "a private connection accepted a foreign profile target",
            )?;
        }
    }
    Ok(
        json!({"actual_target_ids":[left_target,right_target],"target_lists_disjoint":true,
        "foreign_target_info_and_attach_refused_both_directions":true,"actual_private_cdp":true}),
    )
}

async fn exercise(config: &Config, first: &Account, second: &Account) -> Result<Value> {
    let states = config.output.join("instances");
    let mut left =
        FixtureMcp::spawn(&config.runtime, &states, first.id, first.browser.hub()?).await?;
    let mut right =
        FixtureMcp::spawn(&config.runtime, &states, second.id, second.browser.hub()?).await?;
    let mut owned = [0; 2];
    let nonces = [
        format!("cm-profile-{}", first.id),
        format!("cm-profile-{}", second.id),
    ];
    for (index, label, client) in [(0, "a", &mut left), (1, "b", &mut right)] {
        initialize(client, config, label).await?;
        let before = wait_for_pages(client, config, label).await?;
        ensure(
            super::mcp::pages(&before)?
                .iter()
                .all(|page| page["url"] == "about:blank"),
            "a new profile has an unexpected page",
        )?;
        let created = tool(
            client,
            config,
            &format!("{label}-new-page"),
            "new_page",
            json!({"url":"about:blank","background":true}),
        )
        .await?;
        owned[index] = new_selected_page(&created, &page_ids(&before)?)?;
        let expression = format!(
            "() => {{const nonce={};document.title=nonce;document.body.replaceChildren();const heading=document.createElement('h1');heading.textContent=nonce;document.body.append(heading);document.body.dataset.cmFixture=nonce;return nonce;}}",
            serde_json::to_string(&nonces[index])?
        );
        tool(
            client,
            config,
            &format!("{label}-set-dom"),
            "evaluate_script",
            json!({"pageId":owned[index],"function":expression,"waitForStableDom":false}),
        )
        .await?;
    }
    let (a, b) = tokio::try_join!(
        read_nonce(&mut left, config, "a-read-nonce", owned[0]),
        read_nonce(&mut right, config, "b-read-nonce", owned[1])
    )?;
    ensure(
        text(&a).contains(&nonces[0])
            && !text(&a).contains(&nonces[1])
            && text(&b).contains(&nonces[1])
            && !text(&b).contains(&nonces[0]),
        "separate account DOM responses crossed",
    )?;
    let target_checks = cannot_attach_peer(config, first, second, &nonces).await?;
    let images = [
        capture(&mut left, config, "a", &nonces[0], owned[0]).await?,
        capture(&mut right, config, "b", &nonces[1], owned[1]).await?,
    ];
    for (index, label, client) in [(0, "a", &mut left), (1, "b", &mut right)] {
        let observed = read_nonce(
            client,
            config,
            &format!("{label}-before-close"),
            owned[index],
        )
        .await?;
        ensure(
            text(&observed).contains(&nonces[index]),
            "only an owned nonce page may close",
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
    tokio::time::timeout(Duration::from_secs(20), left.eof()).await??;
    ensure(
        first.browser.alive() && second.browser.alive(),
        "MCP EOF closed an account browser",
    )?;
    tool(
        &mut right,
        config,
        "b-after-peer-eof",
        "list_pages",
        json!({}),
    )
    .await?;
    tokio::time::timeout(Duration::from_secs(20), right.disconnect()).await??;
    ensure(
        first.browser.alive() && second.browser.alive(),
        "MCP cancellation closed an account browser",
    )?;
    Ok(
        json!({"tools_per_account":32,"two_actual_profiles":true,"dom_nonces":nonces,"page_images":images,
        "targets":target_checks,"owned_pages_closed":owned,"node_eof_exit_zero_verified":true,
        "browser_alive_after_eof_and_disconnect":true,"production_lazy_startup_tested_here":false,
        "preconnected_test_bridge":true,"new_page_background":true,"official_page_focus_emulation":true,
        "os_focus_keyboard_mouse_operations":false}),
    )
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens two new production-core profiles; requires explicit authorization and BROWSER_DEVTOOLS_ACCEPTANCE_CONFIG"]
async fn official_mcp_cannot_control_another_new_account_profile() -> Result<()> {
    let config = Config::load()?;
    config.write_json("started.json", &json!({"v":1,"started_utc":Timestamp::now(),"scope":"two new account profiles, real MCP and private CDP",
        "core_manifest_sha256":config.core_manifest_sha256,"runtime_manifest_sha256":config.runtime_manifest_sha256}))?;
    let proxy = RejectingProxy::start().await?;
    let mut store = Store::open_in_memory()?;
    let mut first = Account::launch(&config, &mut store, &proxy, "A").await?;
    let mut second = match Account::launch(&config, &mut store, &proxy, "B").await {
        Ok(account) => account,
        Err(error) => {
            let _ = first.browser.close().await;
            return Err(error);
        }
    };
    let operations = exercise(&config, &first, &second).await;
    let (left_close, right_close) = tokio::join!(first.browser.close(), second.browser.close());
    let normal = [
        fs_profile_normal(&first.profile),
        fs_profile_normal(&second.profile),
    ];
    let passed = operations.is_ok()
        && left_close.is_ok()
        && right_close.is_ok()
        && normal
            .iter()
            .all(|result| result.as_ref().is_ok_and(|value| *value))
        && !first.browser.alive()
        && !second.browser.alive();
    config.write_json("receipt.json", &json!({"v":1,"functional_passed":passed,"finished_utc":Timestamp::now(),"accounts":[first.id,second.id],
        "core_manifest_sha256":config.core_manifest_sha256,"runtime_manifest_sha256":config.runtime_manifest_sha256,
        "operations":operations.as_ref().ok(),"operation_error":operations.as_ref().err().map(ToString::to_string),
        "close_errors":[left_close.as_ref().err().map(ToString::to_string),right_close.as_ref().err().map(ToString::to_string)],
        "profile_normal_exit":normal.iter().map(|result| result.as_ref().is_ok_and(|value| *value)).collect::<Vec<_>>(),
        "profile_errors":normal.iter().map(|result| result.as_ref().err().map(ToString::to_string)).collect::<Vec<_>>(),
        "browsers_alive_after_close":[first.browser.alive(),second.browser.alive()],"loopback_proxy_connections_rejected":proxy.attempts(),
        "external_sites_requested":false,"hardware_requested":false,"existing_account_service_wfp_modified":false,
        "windows_wfp_verified":false,"network_isolation_tested":false,"network_isolation_passed":Value::Null,
        "limitations":["fresh-profile functional isolation only; installed daemon, VM and OS/network isolation require separate evidence"]}))?;
    operations?;
    left_close?;
    right_close?;
    for result in normal {
        ensure(
            result?,
            "a new account profile did not record a Normal exit",
        )?;
    }
    ensure(
        !first.browser.alive() && !second.browser.alive(),
        "a new account browser survived normal close",
    )
}
