//! Run native_regional.py with a signed diagnostic Core and a macOS GUI session.
//! Uses only fresh profiles, example.com, and a selected HTTPS header echo service.

use super::{bundle::Bundle, runtime_cdp::Cdp, session};
use crate::browser::{location::BrowserLocation, runtime::Launch};
use cm_model::{Environment, Instance, InstanceId, InstanceName, Locale, Resources, Timezone};
use cm_netstack::{NetConfig, NetStack};
use cm_platform::code_signature::SigningIdentity;
use cm_store::{BrowserIdentity, NewInstanceRecord, Store};
use jiff::Timestamp;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::fs;
use std::os::fd::OwnedFd;
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::time::Duration;

#[path = "regional_checks.rs"]
mod checks;
#[path = "regional_protocol.rs"]
mod protocol;
use checks::{REGIONS, Region, validate_echo, validate_location, validate_sample};
use protocol::{Config, ensure};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

async fn location_checks(
    cdp: &mut Cdp,
    session: &str,
    location: Option<&BrowserLocation>,
    evidence: &mut Value,
) -> Result<()> {
    protocol::permission(cdp, "granted").await?;
    let granted = protocol::geolocation(cdp, session).await?;
    evidence["granted"] = granted.clone();
    validate_location(location, &granted)?;
    cdp.call("Browser.resetPermissions", json!({}), None)
        .await?;
    let reset = cdp
        .evaluate(
            session,
            "navigator.permissions.query({name:'geolocation'}).then(value=>value.state)",
        )
        .await?;
    evidence["reset"] = reset.clone();
    ensure(
        reset == "prompt",
        "permission reset did not restore the website prompt",
    )?;
    protocol::permission(cdp, "denied").await?;
    let denied = protocol::geolocation(cdp, session).await?;
    evidence["denied"] = denied.clone();
    ensure(
        denied["permission"] == "denied" && denied["ok"] == false && denied["code"] == 1,
        "website geolocation denial must remain effective",
    )?;
    cdp.call("Browser.resetPermissions", json!({}), None)
        .await?;
    Ok(())
}

struct Account<'a> {
    instance: Instance,
    identity: BrowserIdentity,
    network: Arc<NetStack>,
    region: &'a Region,
    location: Option<BrowserLocation>,
}

async fn round(
    config: &Config,
    store: &Store,
    account: &Account<'_>,
    bundle: Arc<Bundle>,
    phase: u8,
) -> Result<Value> {
    config.check_active()?;
    let id = account.instance.id;
    let identity = store.browser_identity(id)?;
    ensure(
        identity.seed[..] == account.identity.seed[..]
            && identity.algorithm_version == account.identity.algorithm_version,
        "account browser identity changed between opens",
    )?;
    let nonce = InstanceId::generate().as_uuid().simple().to_string();
    let url = format!("https://example.com/?cm_regional={nonce}");
    let (writer, child_read) = UnixStream::pair()?;
    let (reader, child_write) = UnixStream::pair()?;
    let launch = Launch {
        encryption_key: None,
        local: None,
        identity,
        instance: account.instance.clone(),
        profile: config.output.join(id.to_string()).join("browser"),
        url: url.parse()?,
        network: account.network.clone(),
        location: account.location.clone(),
        ui_language: None,
    };
    let mut browser = match session::launch_bundle(
        launch,
        bundle,
        vec![
            (OwnedFd::from(child_read), 3),
            (OwnedFd::from(child_write), 4),
        ],
    )
    .await
    {
        Ok(browser) => browser,
        Err(mut failure) => {
            let cleanup = if let Some(retained) = failure.retained.as_mut() {
                retained.close().await.is_ok()
            } else {
                true
            };
            config.save(&format!("region-{id}-{phase}.json"), &json!({"passed":false,
                "stage":"startup","reason":format!("{:?}",failure.reason),"cleanup_confirmed":cleanup}))?;
            return Err("controlled regional browser did not start".into());
        }
    };
    let mut cdp = Cdp::new(reader, writer);
    let mut observed = Vec::new();
    let mut evidence = json!({"account":id,"phase":phase,"language":account.region.language,
        "timezone":account.region.timezone,"identity_stable":true,"geolocation":{},
        "service_worker_source":"one exact test-only same-origin script fulfilled through CDP",
        "ordinary_https_and_echo_tls_verification_unchanged":true,
        "os_location_or_user_position_requested":false,"full_packet_containment_verified":false});
    let verification = tokio::select! {
      result = tokio::time::timeout(Duration::from_secs(90), async {
        observed = protocol::processes(&mut cdp).await?;
        let attached = protocol::page(&mut cdp, config, &url).await?;
        let contexts = cdp
            .evaluate(
                &attached,
                &protocol::contexts_expression(&format!(
                    "https://example.com/?cm_regional_frame={nonce}"
                ))?,
            )
            .await?;
        evidence["contexts"] = contexts.clone();
        for context in ["main", "iframe", "dedicatedWorker", "sharedWorker"] {
            validate_sample(account.region, &contexts[context])?;
            ensure(
                contexts[context] == contexts["main"],
                "regional values differ across browsing contexts",
            )?;
        }
        let worker = protocol::service_worker(&mut cdp, &attached, &nonce).await?;
        evidence["serviceWorker"] = worker.clone();
        validate_sample(account.region, &worker["sample"])?;
        ensure(
            worker["sample"] == contexts["main"],
            "ServiceWorker regional values differ from the page",
        )?;
        let echo = protocol::echo(&mut cdp, &attached, &config.echo_url).await?;
        evidence["echo"] = echo.clone();
        validate_echo(account.region, &echo, &config.echo_url)?;
        location_checks(
            &mut cdp,
            &attached,
            account.location.as_ref(),
            &mut evidence["geolocation"],
        )
        .await?;
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>(())
      }) => result,
      () = config.cancelled() => Ok(Err("regional fixture was cancelled".into())),
    };
    let passed = matches!(verification, Ok(Ok(())));
    if let Ok(processes) = protocol::processes(&mut cdp).await {
        for process in processes {
            if !observed.iter().any(|known| known.is_same_process(&process)) {
                observed.push(process);
            }
        }
    }
    let closed = browser.close().await;
    let exited = matches!(protocol::stopped(&observed).await, Ok(true));
    let cleanup = closed.is_ok() && !browser.alive() && !observed.is_empty() && exited;
    evidence["cleanup"] = json!({"close_succeeded":closed.is_ok(),"browser_alive":browser.alive(),
        "observed_processes":observed,"all_observed_processes_exited":exited,"confirmed":cleanup});
    evidence["passed"] = json!(passed && cleanup);
    if !passed {
        evidence["failure"] = json!(match verification {
            Ok(Err(error)) => error.to_string(),
            _ => "regional verification deadline exceeded".into(),
        });
    }
    config.save(&format!("region-{id}-{phase}.json"), &evidence)?;
    ensure(
        passed && cleanup,
        "regional verification or clean browser shutdown failed",
    )?;
    Ok(evidence)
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
    let mut rounds = Vec::new();
    let mut canvas_fingerprints = BTreeSet::new();
    let mut first_account = None;
    let deadline = tokio::time::Instant::now() + Duration::from_secs(config.timeout_seconds);
    for (number, region) in REGIONS.iter().enumerate() {
        let instance = store.create_instance(NewInstanceRecord {
            id: InstanceId::generate(),
            name: InstanceName::parse(&format!("Native regional {}", number + 1))?,
            color: None,
            proxy_id: None,
            environment: Environment {
                locale: Locale::parse(region.locale)?,
                timezone: Timezone::parse(region.timezone)?,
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
            .create(config.output.join(instance.id.to_string()))?;
        if first_account.is_none() {
            first_account = Some(instance.clone());
        }
        let account = Account {
            identity: store.browser_identity(instance.id)?,
            instance,
            region,
            location: region
                .coordinates
                .map(|(latitude, longitude)| BrowserLocation::new(latitude, longitude, 100_000.0))
                .transpose()?,
            network: Arc::new(NetStack::new(NetConfig::new(config.proxy()))),
        };
        let result: Result<()> = async {
            let mut baseline = None;
            for phase in 1..=2 {
                ensure(deadline.saturating_duration_since(tokio::time::Instant::now()) > Duration::from_secs(180),
                    "insufficient regional fixture time for another bounded round")?;
                let value = round(config, &store, &account, bundle.clone(), phase).await?;
                if phase == 1 {
                    canvas_fingerprints.insert(value["contexts"]["main"]["canvasFingerprint"]
                        .as_str().ok_or("missing first-round Canvas fingerprint")?.to_owned());
                }
                let sample = json!({"contexts":value["contexts"],"serviceWorker":value["serviceWorker"]["sample"],
                    "location":value["geolocation"]["granted"],"header":value["echo"]["header"]});
                if let Some(first) = &baseline {
                    ensure(first == &sample, "regional values changed after reopening the same profile")?;
                } else { baseline = Some(sample); }
                rounds.push(value);
            }
            Ok(())
        }.await;
        account.network.shutdown().await;
        result?;
    }
    ensure(
        canvas_fingerprints.len() == REGIONS.len(),
        "Canvas fingerprints were shared across accounts",
    )?;
    config.check_active()?;
    ensure(
        deadline.saturating_duration_since(tokio::time::Instant::now()) > Duration::from_secs(225),
        "insufficient fixture time for real GeoIP resolution and the final browser round",
    )?;
    let location = resolve_proxy_location(config).await?;
    let instance = first_account.ok_or("missing regional account")?;
    let account = Account {
        identity: store.browser_identity(instance.id)?,
        instance,
        region: &REGIONS[0],
        location: Some(location),
        network: Arc::new(NetStack::new(NetConfig::new(config.proxy()))),
    };
    let actual = round(config, &store, &account, bundle, 3).await;
    account.network.shutdown().await;
    rounds.push(actual?);
    Ok(
        json!({"rounds":rounds,"accounts":4,"controlled_rounds_per_account":2,"reopen_values_stable":true,
        "production_cm_netstack_used":true,"native_regional_checks_passed":true,
        "real_proxy_geoip_to_website_verified":true,"additional_real_geoip_rounds":1,
        "service_worker_canvas_verified":true,"cross_account_canvas_unique":true,
        "canvas_fingerprints":canvas_fingerprints,"audio_coverage":"native_account_acceptance",
        "service_worker_uses_test_script_interception":true,"full_packet_containment_verified":false}),
    )
}

async fn resolve_proxy_location(config: &Config) -> Result<BrowserLocation> {
    let before = config.proxy_snapshot().await?;
    let started = tokio::time::Instant::now();
    let result = tokio::time::timeout(
        Duration::from_secs(10),
        crate::browser::location::resolve(
            &config.proxy(),
            &cm_instance::ExitIpService::default(),
            &cm_instance::GeolocationService::default(),
        ),
    )
    .await;
    let elapsed_ms = started.elapsed().as_millis();
    let after = config.proxy_snapshot().await?;
    let mut evidence = json!({"before":before,"after":after,"resolved":false,
        "uses_default_exit_and_geolocation_services":true,"os_location_requested":false,
        "timeout_seconds":10,"elapsed_ms":elapsed_ms});
    let location = match result {
        Ok(Ok(location)) => location,
        error => {
            evidence["error"] = json!(match error {
                Ok(Err(error)) => error.to_string(),
                _ => "proxy location deadline exceeded".into(),
            });
            config.save("geoip-resolution.json", &evidence)?;
            return Err("real proxy GeoIP resolution failed; inspect private evidence".into());
        }
    };
    let increased = |key: &str, host: &str| {
        after[key][host].as_u64().unwrap_or(0) > before[key][host].as_u64().unwrap_or(0)
    };
    let proxy_proven = [
        "www.cloudflare.com",
        "api.ipify.org",
        "checkip.amazonaws.com",
    ]
    .iter()
    .any(|host| increased("domain_connections", host))
        && increased("domain_connections", "ipwho.is")
        && ["bytes_to_upstream", "bytes_from_upstream"]
            .iter()
            .all(|key| after[key].as_u64().unwrap_or(0) > before[key].as_u64().unwrap_or(0));
    evidence["resolved"] = json!(true);
    evidence["location"] = json!({"latitude":location.latitude,"longitude":location.longitude,"accuracy":location.accuracy});
    evidence["proxy_request_evidence_verified"] = json!(proxy_proven);
    config.save("geoip-resolution.json", &evidence)?;
    ensure(
        proxy_proven,
        "real GeoIP lookup lacked matching proxy request evidence",
    )?;
    Ok(location)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "requires signed diagnostic Core, dedicated proxy fixture, external HTTPS and a macOS GUI"]
async fn native_account_regional() {
    let config = Config::load().expect("private regional fixture configuration");
    let result = execute(&config).await;
    let report = match &result {
        Ok(value) => json!({"passed":true,"result":value}),
        Err(error) => {
            json!({"passed":false,"error":error.to_string(),"full_packet_containment_verified":false})
        }
    };
    config.save("regional-result.json", &report).unwrap();
    assert!(
        result.is_ok(),
        "native regional acceptance failed; inspect its private evidence"
    );
}
