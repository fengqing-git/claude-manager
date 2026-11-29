use super::{bundle::Bundle, runtime_cdp::Cdp, session};
use crate::browser::runtime::Launch;
use cm_model::{Environment, Instance, InstanceId, InstanceName, Locale, Resources, Timezone};
use cm_netstack::{NetConfig, NetStack};
use cm_platform::code_signature::SigningIdentity;
use cm_store::{NewInstanceRecord, Store};
use jiff::Timestamp;
use serde_json::{Value, json};
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::fd::OwnedFd;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
#[path = "acceptance_test_capture.rs"]
mod capture;
#[path = "acceptance_test_checks.rs"]
mod checks;
#[path = "acceptance_test_cookie.rs"]
mod cookie;
#[path = "acceptance_test_fingerprint.rs"]
mod fingerprint;
#[path = "acceptance_test_lifecycle.rs"]
mod lifecycle;
#[path = "acceptance_test_protocol.rs"]
mod protocol;
#[path = "acceptance_test_routing.rs"]
mod routing;
use checks::{fault_cycle, private_destination, sandbox, tls, validate_sandbox};
use protocol::{Config, document, ensure, page};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

async fn round(
    config: &Config,
    store: &Store,
    account: &Instance,
    network: Arc<NetStack>,
    bundle: Arc<Bundle>,
    phase: u8,
    faults: bool,
) -> Result<Value> {
    let owner = account.id.as_uuid().simple().to_string();
    let url = format!("{}/?cm_native={owner}-r{}", config.origin, phase.min(2));
    let (to_core, from_test) = UnixStream::pair()?;
    let (from_core, to_test) = UnixStream::pair()?;
    let extra = vec![(OwnedFd::from(from_test), 3), (OwnedFd::from(to_test), 4)];
    let launch = Launch {
        encryption_key: None,
        local: None,
        identity: store.browser_identity(account.id)?,
        instance: account.clone(),
        profile: config.output.join(account.id.to_string()).join("browser"),
        url: url.parse()?,
        network: network.clone(),
        location: None,
        ui_language: None,
    };
    let mut browser = match session::launch_bundle(launch, bundle, extra).await {
        Ok(browser) => browser,
        Err(mut failure) => {
            if let Some(session) = failure.retained.as_mut() {
                let _ = session.close().await;
            }
            return Err(
                io::Error::other(format!("real browser startup failed: {failure:?}")).into(),
            );
        }
    };
    let mut cdp = Cdp::new(from_core, to_core);
    let result = async {
        let (target, attached) = page(&mut cdp, &url).await?;
        document(&mut cdp, &attached, &url).await?;
        let first_window = cdp.call("Browser.getWindowForTarget", json!({"targetId":target}), None).await?;
        let storage_expression = config.storage_expression.replace("__OWNER__", &serde_json::to_string(&owner)?).replace(
            "__EXPECTED__", &if phase == 1 { "null".into() } else { serde_json::to_string(&owner)? });
        let storage = cdp.evaluate(&attached, &storage_expression).await?;
        let cookie_written = tokio::time::Instant::now();
        let probe = fingerprint::probe(&mut cdp, config, &attached).await?;
        let fingerprint = config.rpc(json!({"op":"probe","account":account.id,"phase":phase,"storage":storage,"probe":probe})).await?;
        let assigned = config.account_proxy(account.id, false).await?;
        let mut routes = vec![routing::fresh_route(&mut cdp, &attached, config,
            (account.id, phase, "initial"), &network, assigned).await?];
        let tab_url = format!("{}/?cm_native={owner}-tab", config.origin);
        browser.open(tab_url.parse()?).await?;
        let (second, second_session) = page(&mut cdp, &tab_url).await?;
        document(&mut cdp, &second_session, &tab_url).await?;
        let second_window = cdp.call("Browser.getWindowForTarget", json!({"targetId":second}), None).await?;
        let windows = json!({"first":first_window,"second":second_window});
        config.observe(account.id, phase, "window", &windows).await?;
        ensure(windows["first"]["windowId"] == windows["second"]["windowId"] && target != second,
            "open must retain the same native window and create a real second tab")?;
        ensure(windows["second"]["bounds"]["width"].as_u64().is_some_and(|v| v > 100)
            && windows["second"]["bounds"]["height"].as_u64().is_some_and(|v| v > 100), "native window has no usable geometry")?;
        let policies = sandbox(&mut cdp, config).await?;
        config.observe(account.id, phase, "sandbox", &policies).await?;
        validate_sandbox(&policies)?;
        fingerprint::run(&mut cdp, config, account.id, phase, &attached, &target, &policies).await?;
        let mut capture = capture::Capture::begin(config, account.id, phase, faults, &mut cdp).await?;
        let network_result = async {
        if capture.is_some() {
            fingerprint::captured_document(&mut cdp, config, account.id, phase, &attached, &target, &policies).await?;
        }
        let turn = cdp.evaluate(&attached, &config.turn_expression).await?;
        let canary = config.rpc(json!({"op":"canary"})).await?;
        if faults {
            let evidence = fault_cycle(&mut cdp, &attached, config, &owner, account.id, phase).await?;
            config.observe(account.id, phase, "network", &evidence).await?;
        }
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>((turn, canary))
        }.await;
        if let Some(capture) = capture.as_mut() { capture.finish(network_result.is_ok()).await?; }
        let (turn, canary) = network_result?;
        if phase == 1 && faults {
            let replacement = config.account_proxy(account.id, true).await?;
            routes.push(routing::fresh_route(&mut cdp, &attached, config,
                (account.id, phase, "switched"), &network, replacement).await?);
            let evidence = fault_cycle(&mut cdp, &attached, config, &format!("{owner}switch"), account.id, phase).await?;
            config.observe(account.id, phase, "network", &json!({"step":"replacement_proxy_fault_cycle","evidence":evidence})).await?;
        }
        if faults {
            let evidence = tls(&mut cdp, &second_session, config, &tab_url, &owner, account.id, phase).await?;
            config.observe(account.id, phase, "tls", &evidence).await?;
            let evidence = private_destination(&mut cdp, &second_session, config, &tab_url, account.id, phase).await?;
            config.observe(account.id, phase, "network", &evidence).await?;
        }
        if phase == 2 && faults {
            let processes = lifecycle::processes(&mut cdp).await?;
            network.clear_proxy();
            let stopped = lifecycle::wait_for_exit(&*browser, &processes).await?;
            let rejected = browser.open(tab_url.parse()?).await.is_err();
            config.observe(account.id, phase, "network", &json!({"step":"clear_proxy","has_proxy":network.has_proxy(),
                "stopped":stopped,"all_processes_exit_observed":stopped,"processes_before":processes,
                "alive":browser.alive(),"open_rejected":rejected})).await?;
            ensure(stopped && rejected, "proxy-cleared browser remained usable")?;
        }
        let ipc = if phase == 3 {
            let processes = lifecycle::processes(&mut cdp).await?;
            let alive_before = browser.alive();
            let proxy_before = network.has_proxy();
            let shutdown = browser.break_network_ipc_for_test();
            config.observe(account.id, phase, "network", &json!({"step":"network_ipc_shutdown_requested",
                "mechanism":"UnixStream.shutdown(Both)","alive_before":alive_before,
                "proxy_configured":proxy_before,"shutdown_succeeded":shutdown.is_ok()})).await?;
            shutdown?;
            ensure(alive_before && proxy_before, "IPC interruption requires a live browser and configured proxy")?;
            let started = tokio::time::Instant::now();
            let stopped = lifecycle::wait_for_exit(&*browser, &processes).await?;
            let rejected = browser.open(tab_url.parse()?).await.is_err();
            let evidence = json!({"step":"network_ipc_shutdown","mechanism":"UnixStream.shutdown(Both)",
                "stopped_within_15s":stopped,"all_processes_exit_observed":stopped,"processes_before":processes,
                "elapsed_ms":started.elapsed().as_millis(),
                "alive":browser.alive(),"open_rejected":rejected,"proxy_still_configured":network.has_proxy()});
            config.observe(account.id, phase, "network", &evidence).await?;
            ensure(stopped && rejected && network.has_proxy(), "browser remained usable after its network IPC was shut down")?;
            evidence
        } else { Value::Null };
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(json!({"fingerprint":fingerprint,"window":windows,"sandbox":policies,"turn":turn,"canary":canary,"network_ipc_shutdown":ipc,"proxy_routes":routes,
            "cookie_write_to_close_ms":cookie_written.elapsed().as_millis()}))
    }.await;
    let _ = config
        .rpc(json!({"op":"proxy","account":account.id,"enabled":true}))
        .await;
    let closed = browser.close().await;
    network.set_proxy(config.account_proxy(account.id, false).await?);
    config
        .observe(
            account.id,
            phase,
            "close",
            &json!({"closed":closed.is_ok(),"alive":browser.alive()}),
        )
        .await?;
    closed?;
    ensure(!browser.alive(), "Core remained alive after close")?;
    let mut result = result?;
    if phase == 3 {
        result["network_ipc_shutdown"]["close_succeeded"] = json!(true);
    }
    if phase >= 2 {
        result["history"] = config
            .rpc(json!({"op":"history","account":account.id,"phase":phase}))
            .await?;
    }
    Ok(result)
}

async fn execute(config: &Config) -> Result<Value> {
    let signer = SigningIdentity::for_signed_file(&config.launcher)?;
    let bundle = Arc::new(Bundle::load(
        &config.bundle,
        &config.launcher,
        signer,
        true,
    )?);
    let mut store = Store::open_in_memory()?;
    let mut accounts = Vec::new();
    for number in 1..=3 {
        let account = store.create_instance(NewInstanceRecord {
            id: InstanceId::generate(),
            name: InstanceName::parse(&format!("Native acceptance {number}"))?,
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
        fs::DirBuilder::new()
            .mode(0o700)
            .create(config.output.join(account.id.to_string()))?;
        let assigned = config.account_proxy(account.id, false).await?;
        accounts.push((account, Arc::new(NetStack::new(NetConfig::new(assigned)))));
    }
    let mut rounds = Vec::new();
    for phase in 1..=2 {
        for (number, (account, network)) in accounts.iter().enumerate() {
            let value = round(
                config,
                &store,
                account,
                network.clone(),
                bundle.clone(),
                phase,
                number == 0,
            )
            .await?;
            rounds.push(json!({"account":account.id,"phase":phase,"result":value}));
        }
    }
    let (account, network) = &accounts[0];
    rounds.push(json!({"account":account.id,"phase":3,"result":round(config, &store, account, network.clone(), bundle, 3, false).await?}));
    let complete = config
        .rpc(json!({"op":"finish","require_proxy_routes":true}))
        .await?;
    ensure(
        complete["cross_account_proxy_routing_verified"] == true
            && complete["proxy_switch_verified"] == true,
        "independent account proxy routing and replacement must both be verified",
    )?;
    for (_, network) in accounts {
        network.shutdown().await;
    }
    Ok(
        json!({"rounds":rounds,"checks":complete,"production_cm_netstack_used":true,
        "full_packet_containment_verified":false,"claude_login_verified":false,
        "cross_account_proxy_routing_verified":true,"native_window_geometry_only":true}),
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires private fixture configuration, signed real Core and the macOS GUI"]
async fn native_account_acceptance() {
    let config = Config::load().expect("private native acceptance configuration");
    let result = execute(&config).await;
    let report = match &result {
        Ok(value) => json!({"passed":true,"result":value}),
        Err(error) => {
            json!({"passed":false,"error":error.to_string(),"full_packet_containment_verified":false})
        }
    };
    let path = config.output.join("acceptance-result.json");
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .unwrap();
    file.write_all(&serde_json::to_vec_pretty(&report).unwrap())
        .unwrap();
    assert!(result.is_ok(), "native account acceptance failed: {report}");
}
