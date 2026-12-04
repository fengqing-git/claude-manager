//! Ignored real-core fixture for the account browser's LAN access (`docs/browser.md`〈區網〉).
//! Never run without explicit browser-test authorization. BROWSER_DEVTOOLS_ACCEPTANCE_CONFIG
//! names a dedicated config whose `lan` entry points at a plain HTTP server the tester started
//! on this Mac's private IPv4 address (`python3 -m http.server --bind <LAN IP> <port>`) whose
//! `/incident/` page sets `document.body.dataset.cmLan` to `lan.nonce`; the core's manifest
//! must have `lan_access: 1`. Public pages come from an owned loopback server behind an owned
//! SOCKS5 proxy, so no real site is contacted. Only a fresh profile is opened.

use std::io;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use cm_model::{Environment, InstanceId, InstanceName, Language, Locale, Resources, Timezone};
use cm_netstack::{NetConfig, NetStack, ProxyConfig};
use cm_store::{NewInstanceRecord, Store};
use jiff::Timestamp;
use serde_json::{Value, json};
use std::sync::Mutex;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::{JoinHandle, JoinSet};

use super::mcp::{capture, initialize, new_selected_page, page_ids, text, tool, wait_for_pages};
use super::protocol::ensure;
use super::{Config, Fixture, Result};
use crate::browser::runtime::Launch;
use crate::mcp::FixtureMcp;

/// The proxy answers for this public address with the owned loopback site.
pub(super) const PUBLIC: Ipv4Addr = Ipv4Addr::new(93, 184, 216, 34);
const NOTICE_HEADING: &str = "這個帳號尚未開啟「區網」";

/// Serves one page carrying `nonce` to whoever reaches it; only the proxy can.
pub(super) struct PublicSite {
    pub(super) port: u16,
    requests: Arc<AtomicU64>,
    task: JoinHandle<()>,
}

impl PublicSite {
    pub(super) async fn start(nonce: &str) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let port = listener.local_addr()?.port();
        let requests = Arc::new(AtomicU64::new(0));
        let body = format!(
            "<!doctype html><html><head><title>{nonce}</title></head><body data-cm-public=\"{nonce}\"><h1>{nonce}</h1></body></html>"
        );
        let counted = Arc::clone(&requests);
        let task = tokio::spawn(async move {
            while let Ok((mut stream, _)) = listener.accept().await {
                let body = body.clone();
                let counted = Arc::clone(&counted);
                tokio::spawn(async move {
                    if read_head(&mut stream).await.is_ok() {
                        counted.fetch_add(1, Ordering::Relaxed);
                        let response = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        );
                        let _ = stream.write_all(response.as_bytes()).await;
                    }
                });
            }
        });
        Ok(Self {
            port,
            requests,
            task,
        })
    }
}

impl Drop for PublicSite {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn read_head(stream: &mut TcpStream) -> io::Result<()> {
    let mut head = Vec::new();
    let mut buffer = [0; 1024];
    while !head.windows(4).any(|window| window == b"\r\n\r\n") {
        let read = stream.read(&mut buffer).await?;
        if read == 0 || head.len() + read > 16 * 1024 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        head.extend_from_slice(&buffer[..read]);
    }
    Ok(())
}

/// A SOCKS5 proxy that records every CONNECT and opens only the public site.
pub(super) struct RecordingProxy {
    pub(super) network: Arc<NetStack>,
    connects: Arc<Mutex<Vec<SocketAddrV4>>>,
    task: JoinHandle<()>,
}

impl RecordingProxy {
    pub(super) async fn start(public_port: u16) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let port = listener.local_addr()?.port();
        let connects = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&connects);
        let task = tokio::spawn(async move {
            let mut clients = JoinSet::new();
            while let Ok((stream, peer)) = listener.accept().await {
                while clients.try_join_next().is_some() {}
                if !peer.ip().is_loopback() || clients.len() >= 64 {
                    continue;
                }
                let recorded = Arc::clone(&recorded);
                clients.spawn(async move {
                    let _ = tokio::time::timeout(
                        Duration::from_secs(120),
                        relay(stream, public_port, recorded),
                    )
                    .await;
                });
            }
        });
        Ok(Self {
            network: Arc::new(NetStack::new(NetConfig::new(ProxyConfig {
                host: "127.0.0.1".into(),
                port,
                auth: None,
            }))),
            connects,
            task,
        })
    }

    fn connects(&self) -> Vec<SocketAddrV4> {
        self.connects
            .lock()
            .map(|connects| connects.clone())
            .unwrap_or_default()
    }
}

impl Drop for RecordingProxy {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn relay(
    mut stream: TcpStream,
    public_port: u16,
    recorded: Arc<Mutex<Vec<SocketAddrV4>>>,
) -> io::Result<()> {
    let mut header = [0; 2];
    stream.read_exact(&mut header).await?;
    if header[0] != 5 || header[1] == 0 || header[1] > 16 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut methods = vec![0; usize::from(header[1])];
    stream.read_exact(&mut methods).await?;
    if !methods.contains(&0) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    stream.write_all(&[5, 0]).await?;
    let mut request = [0; 10];
    stream.read_exact(&mut request).await?;
    if request[..4] != [5, 1, 0, 1] {
        stream.write_all(&[5, 8, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
        return Ok(());
    }
    let target = SocketAddrV4::new(
        Ipv4Addr::new(request[4], request[5], request[6], request[7]),
        u16::from_be_bytes([request[8], request[9]]),
    );
    if let Ok(mut connects) = recorded.lock() {
        connects.push(target);
    }
    if target != SocketAddrV4::new(PUBLIC, public_port) {
        stream.write_all(&[5, 2, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
        return Ok(());
    }
    let mut site = TcpStream::connect((Ipv4Addr::LOCALHOST, public_port)).await?;
    stream.write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 0]).await?;
    tokio::io::copy_bidirectional(&mut stream, &mut site).await?;
    Ok(())
}

fn is_lan(ip: Ipv4Addr) -> bool {
    ip.is_private() || (ip.octets()[0] == 100 && (64..128).contains(&ip.octets()[1]))
}

/// The JSON an `evaluate_script` call returned.
pub(super) fn script_result(response: &Value) -> Result<Value> {
    let content = text(response);
    let start = content
        .find("```json\n")
        .ok_or_else(|| io::Error::other("evaluate_script returned no JSON block"))?
        + "```json\n".len();
    let end = content[start..]
        .find("\n```")
        .ok_or_else(|| io::Error::other("evaluate_script JSON block is unterminated"))?;
    Ok(serde_json::from_str(&content[start..start + end])?)
}

const READ_PAGE: &str = "() => ({href: location.href, title: document.title, \
    lang: document.documentElement.lang, \
    notice: document.querySelector('meta[name=\"cm-lan-access\"]') !== null, \
    heading: (document.querySelector('h1') || {}).textContent || '', \
    text: document.body ? document.body.innerText.slice(0, 4000) : '', \
    lan: (document.body && document.body.dataset.cmLan) || '', \
    public: (document.body && document.body.dataset.cmPublic) || ''})";

async fn visit(
    client: &mut FixtureMcp,
    config: &Config,
    step: &str,
    page: u64,
    url: &str,
) -> Result<Value> {
    let navigated = tool(
        client,
        config,
        &format!("{step}-navigate"),
        "navigate_page",
        json!({"pageId":page,"type":"url","url":url,"timeout":20000}),
    )
    .await?;
    let read = tool(
        client,
        config,
        &format!("{step}-read"),
        "evaluate_script",
        json!({"pageId":page,"function":READ_PAGE,"waitForStableDom":false}),
    )
    .await?;
    let mut observed = script_result(&read)?;
    observed["navigation"] = Value::String(text(&navigated));
    Ok(observed)
}

fn shows_notice(observed: &Value, host: &str) -> bool {
    observed["notice"] == true
        && observed["lang"] == "zh-TW"
        && observed["heading"] == NOTICE_HEADING
        && observed["text"].as_str().is_some_and(|text| {
            text.contains(host) && text.contains("連線 → 區網") && !text.contains("<script")
        })
}

struct Scene<'a> {
    config: &'a Config,
    lan: SocketAddrV4,
    lan_nonce: &'a str,
    public: &'a PublicSite,
    public_nonce: &'a str,
    proxy: &'a RecordingProxy,
}

async fn exercise(scene: &Scene<'_>, browser: &Fixture, instance: InstanceId) -> Result<Value> {
    let Scene {
        config,
        lan,
        lan_nonce,
        public,
        public_nonce,
        proxy,
    } = *scene;
    let host = lan.ip().to_string();
    // A distinct query per step: a page cached while LAN access was on may otherwise be
    // shown again without any connection.
    let lan_url = |step: &str| format!("http://{lan}/incident/?step={step}");
    let public_url = format!("http://{PUBLIC}:{}/", public.port);
    let mut client = FixtureMcp::spawn(
        &config.runtime,
        &config.output.join("instances"),
        instance,
        browser.hub()?,
    )
    .await?;
    initialize(&mut client, config, "lan").await?;
    let before = wait_for_pages(&mut client, config, "lan").await?;
    let created = tool(
        &mut client,
        config,
        "lan-new-page",
        "new_page",
        json!({"url":"about:blank","background":true}),
    )
    .await?;
    let page = new_selected_page(&created, &page_ids(&before)?)?;

    let off = visit(&mut client, config, "off", page, &lan_url("off")).await?;
    ensure(
        shows_notice(&off, &host),
        "with LAN access off the browser did not show the LAN notice",
    )?;
    let off_image = capture(&mut client, config, "off", NOTICE_HEADING, page).await?;
    let lan_down_before = proxy.network.stats().lan_bytes_down;

    proxy.network.set_lan_access(true);
    let on = visit(&mut client, config, "on", page, &lan_url("on")).await?;
    ensure(
        on["lan"] == lan_nonce && on["notice"] == false,
        "with LAN access on the browser did not open the LAN page",
    )?;
    let on_image = capture(&mut client, config, "on", lan_nonce, page).await?;
    let stats = proxy.network.stats();
    ensure(
        stats.lan_tcp_total >= 1 && stats.lan_bytes_down > lan_down_before,
        "the LAN page did not come through this computer's direct connection",
    )?;

    let public_before = public.requests.load(Ordering::Relaxed);
    let opened = visit(&mut client, config, "public", page, &public_url).await?;
    ensure(
        opened["public"] == public_nonce,
        "the public page did not load through the proxy",
    )?;
    ensure(
        public.requests.load(Ordering::Relaxed) > public_before
            && proxy
                .connects()
                .contains(&SocketAddrV4::new(PUBLIC, public.port)),
        "the public page did not go through the account's proxy",
    )?;

    proxy.network.set_lan_access(false);
    let off_again = visit(
        &mut client,
        config,
        "off-again",
        page,
        &lan_url("off-again"),
    )
    .await?;
    ensure(
        shows_notice(&off_again, &host),
        "turning LAN access off did not take effect at once",
    )?;

    let connects = proxy.connects();
    ensure(
        connects.iter().all(|target| target.ip() != lan.ip()),
        "a LAN connection reached the proxy",
    )?;
    tool(
        &mut client,
        config,
        "lan-close-page",
        "close_page",
        json!({"pageId":page}),
    )
    .await?;
    tokio::time::timeout(Duration::from_secs(20), client.disconnect()).await??;
    Ok(json!({
        "lan_url": lan_url("<step>"),
        "off": off,
        "on": on,
        "public": opened,
        "off_again": off_again,
        "images": [off_image, on_image],
        "proxy_connects": connects.iter().map(ToString::to_string).collect::<Vec<_>>(),
        "public_site_requests": public.requests.load(Ordering::Relaxed),
        "lan_tcp_total": proxy.network.stats().lan_tcp_total,
        "lan_bytes_up": proxy.network.stats().lan_bytes_up,
        "lan_bytes_down": proxy.network.stats().lan_bytes_down,
        "proxied_traffic": proxy.network.traffic().down,
    }))
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a fresh real core profile and reaches a tester-owned HTTP server on this Mac's LAN address; requires explicit authorization and BROWSER_DEVTOOLS_ACCEPTANCE_CONFIG with `lan`"]
async fn lan_access_follows_the_account_switch() -> Result<()> {
    let config = Config::load()?;
    let lan = config
        .lan
        .as_ref()
        .ok_or_else(|| io::Error::other("the LAN fixture needs `lan` in its config"))?;
    let (service, lan_nonce) = (lan.service, lan.nonce.clone());
    ensure(
        is_lan(*service.ip()) && service.port() != 0,
        "the LAN service must listen on this Mac's private IPv4 address",
    )?;
    ensure(
        (16..=128).contains(&lan_nonce.len())
            && lan_nonce
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-'),
        "the LAN nonce must be a short token",
    )?;
    let core: Value = serde_json::from_slice(&std::fs::read(config.core_manifest())?)?;
    ensure(
        core["lan_access"] == 1,
        "the LAN fixture requires a core with the LAN notice",
    )?;
    config.write_json("lan-started.json", &json!({"v":1,"started_utc":Timestamp::now(),
        "scope":"fresh core profile, owned loopback proxy and public site, tester-owned LAN HTTP server",
        "lan_service":service.to_string(),
        "core_manifest_sha256":config.core_manifest_sha256,"runtime_manifest_sha256":config.runtime_manifest_sha256}))?;
    let public_nonce = format!("cm-public-{}", InstanceId::generate().as_uuid().simple());
    let public = PublicSite::start(&public_nonce).await?;
    let proxy = RecordingProxy::start(public.port).await?;
    let mut store = Store::open_in_memory()?;
    let account = store.create_instance(NewInstanceRecord {
        id: InstanceId::generate(),
        name: InstanceName::parse("CM LAN Fixture")?,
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
    // An account key, as every current account has, keeps the fresh core off the Keychain.
    let mut identity = store.browser_identity(account.id)?;
    identity.encryption_version = cm_store::BROWSER_ENCRYPTION_VERSION;
    identity.encryption_key_id = Some(cm_model::BrowserKeyId::generate());
    let mut key = [0; 32];
    for (index, byte) in key.iter_mut().enumerate() {
        let source = if index < 16 {
            account.id
        } else {
            InstanceId::generate()
        };
        *byte = source.as_uuid().as_bytes()[index % 16];
    }
    let launch = Launch {
        encryption_key: Some(cm_platform::BrowserEncryptionKey::from_bytes(key)),
        local: None,
        identity,
        instance: account.clone(),
        profile,
        url: "about:blank".parse()?,
        network: Arc::clone(&proxy.network),
        location: None,
        ui_language: Some(Language::ZhTw),
    };
    let mut browser = Fixture::launch(&config, launch).await?;
    let scene = Scene {
        config: &config,
        lan: service,
        lan_nonce: &lan_nonce,
        public: &public,
        public_nonce: &public_nonce,
        proxy: &proxy,
    };
    let outcome = exercise(&scene, &browser, account.id).await;
    let closed = browser.close().await;
    config.write_json("lan-receipt.json", &json!({"v":1,"finished_utc":Timestamp::now(),
        "passed":outcome.is_ok() && closed.is_ok() && !browser.alive(),
        "outcome":outcome.as_ref().ok(),"failure":outcome.as_ref().err().map(ToString::to_string),
        "close_error":closed.as_ref().err().map(ToString::to_string),
        "browser_alive_after_close":browser.alive(),
        "core_manifest_sha256":config.core_manifest_sha256,"runtime_manifest_sha256":config.runtime_manifest_sha256}))?;
    proxy.network.shutdown().await;
    outcome?;
    closed?;
    ensure(!browser.alive(), "the fixture browser outlived its close")
}
