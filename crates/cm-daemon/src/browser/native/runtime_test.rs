// Run with BROWSER_NATIVE_CONFIG pointing to a private diagnostic configuration:
// cargo test -p cm-daemon native_core_runtime -- --ignored --nocapture
// Requires a signed diagnostic core, private launcher, local SOCKS fixture and a GUI session.
use std::os::fd::OwnedFd;
use std::os::unix::fs::DirBuilderExt;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use cm_model::{Environment, InstanceId, InstanceName, Locale, Resources, Timezone};
use cm_netstack::{NetConfig, NetStack, ProxyAuth, ProxyConfig};
use cm_platform::code_signature::SigningIdentity;
use cm_store::{NewInstanceRecord, Store};
use jiff::Timestamp;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::time::timeout;

use super::{bundle::Bundle, runtime_cdp::Cdp, session};
use crate::browser::runtime::Launch;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    bundle: PathBuf,
    launcher: PathBuf,
    output: PathBuf,
    proxy_port: u16,
    username: String,
    password: String,
}

#[tokio::test]
#[ignore = "requires the signed real Chromium core, GUI and explicit isolated SOCKS fixture"]
async fn native_core_runtime() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter("cm_daemon=debug")
        .try_init();
    let path = std::env::var_os("BROWSER_NATIVE_CONFIG").expect("private runtime config required");
    let config: Config = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let identity = SigningIdentity::for_signed_file(&config.launcher).unwrap();
    let bundle = Arc::new(Bundle::load(&config.bundle, &config.launcher, identity, true).unwrap());
    let mut store = Store::open_in_memory().unwrap();
    let instance = store
        .create_instance(NewInstanceRecord {
            id: InstanceId::generate(),
            name: InstanceName::parse("CM Native Verification").unwrap(),
            color: None,
            proxy_id: None,
            environment: Environment {
                timezone: Timezone::utc(),
                locale: Locale::parse("en_US.UTF-8").unwrap(),
            },
            resources: Resources::DEFAULT,
            hardware: cm_model::HardwareProfile::default(),
            share_sessions: false,
            sync_host_sessions: false,
            claude_version: None,
            created_at: Timestamp::now(),
        })
        .unwrap();
    let parent = config.output.join(instance.id.to_string());
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&parent)
        .unwrap();
    let profile = parent.join("browser");
    let network = Arc::new(NetStack::new(NetConfig::new(ProxyConfig {
        host: "127.0.0.1".into(),
        port: config.proxy_port,
        auth: Some(ProxyAuth {
            username: config.username,
            password: config.password.into(),
        }),
    })));
    let (cdp_write, child_read) = UnixStream::pair().unwrap();
    let (cdp_read, child_write) = UnixStream::pair().unwrap();
    let extra = vec![
        (OwnedFd::from(child_read), 3),
        (OwnedFd::from(child_write), 4),
    ];
    let launch = Launch {
        encryption_key: None,
        local: None,
        identity: store.browser_identity(instance.id).unwrap(),
        instance,
        profile,
        url: "https://example.com/".parse().unwrap(),
        network: Arc::clone(&network),
        location: None,
        ui_language: None,
    };
    let mut browser = session::launch_bundle(launch, bundle, extra)
        .await
        .expect("controlled native browser must acknowledge a visible window");
    let mut cdp = Cdp::new(cdp_read, cdp_write);
    let version = cdp
        .call("Browser.getVersion", json!({}), None)
        .await
        .unwrap();
    let targets = cdp
        .call("Target.getTargets", json!({}), None)
        .await
        .unwrap();
    let page = targets["targetInfos"]
        .as_array()
        .unwrap()
        .iter()
        .find(|target| target["type"] == "page")
        .unwrap();
    let target = page["targetId"].as_str().unwrap();
    let attached = cdp
        .call(
            "Target.attachToTarget",
            json!({"targetId":target,"flatten":true}),
            None,
        )
        .await
        .unwrap();
    let session_id = attached["sessionId"].as_str().unwrap();
    let page = timeout(Duration::from_secs(45), async {
        loop {
            let state = cdp
                .evaluate(
                    session_id,
                    "({url:location.href,title:document.title,ready:document.readyState})",
                )
                .await
                .unwrap();
            if state["title"] == "Example Domain" && state["ready"] == "complete" {
                break state;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    })
    .await
    .expect("real HTTPS page must load through the private broker");
    let processes = cdp
        .call("SystemInfo.getProcessInfo", json!({}), None)
        .await
        .unwrap();
    browser
        .open("https://example.com/?second-tab=1".parse().unwrap())
        .await
        .unwrap();
    let tabs = cdp
        .call("Target.getTargets", json!({}), None)
        .await
        .unwrap();
    assert!(
        tabs["targetInfos"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|target| target["type"] == "page")
            .count()
            >= 2
    );
    browser.close().await.unwrap();
    assert!(!browser.alive());
    let report: Value =
        json!({"version":version,"page":page,"processes":processes,"tabs":tabs,"closed":true});
    std::fs::write(
        config.output.join("runtime-result.json"),
        serde_json::to_vec_pretty(&report).unwrap(),
    )
    .unwrap();
    network.shutdown().await;
}
