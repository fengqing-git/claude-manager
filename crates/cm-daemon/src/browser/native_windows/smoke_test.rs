//! Opens the real Chromium core on the desktop and closes it. Run it in the interactive session,
//! beside the core staged by `scripts/browser/windows-build/core_package.py`:
//!
//! ```text
//! cm_daemon-<hash>.exe --ignored --nocapture --test-threads=1 native_windows::smoke_test
//! ```
//!
//! It writes `smoke-status.txt` beside the executable once the pages had time to load, and keeps
//! the browser open until a `smoke-close` file appears there, so a driver can look at the window.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use cm_model::{Environment, InstanceId, InstanceName, Locale, Resources, Timezone};
use cm_netstack::{NetConfig, NetStack, ProxyConfig};
use cm_store::{NewInstanceRecord, Store};
use jiff::Timestamp;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use super::{bundle::Bundle, session};
use crate::browser::runtime::{Launch, Session};

const CLOSE_WAIT: Duration = Duration::from_secs(180);

/// The hosts the browser asked the test proxy for, in order.
static ASKED: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Every name resolves here, and the proxy itself answers for it: the test needs no network.
pub(super) const PAGE_ADDRESS: std::net::Ipv4Addr = std::net::Ipv4Addr::new(93, 184, 216, 34);

/// A local SOCKS5 proxy without authentication. It answers DNS and serves a page naming its host,
/// and reports what the browser asked for.
async fn proxy() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let (client, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                if let Err(error) = serve(client).await {
                    println!("INFO proxy connection ended: {error}");
                }
            });
        }
    });
    port
}

async fn serve(mut client: TcpStream) -> std::io::Result<()> {
    let (address, port) = socks_destination(&mut client).await?;
    match port {
        53 => answer_dns(client).await,
        80 if address == PAGE_ADDRESS => serve_page(client).await,
        // Closing refuses HTTPS, so the browser falls back to the page over HTTP.
        _ => Ok(()),
    }
}

/// Answers a SOCKS5 greeting and connect request, and says where the client wants to go.
pub(super) async fn socks_destination(
    client: &mut TcpStream,
) -> std::io::Result<(std::net::Ipv4Addr, u16)> {
    let mut head = [0u8; 2];
    client.read_exact(&mut head).await?;
    let mut methods = vec![0u8; usize::from(head[1])];
    client.read_exact(&mut methods).await?;
    client.write_all(&[5, 0]).await?;
    let mut request = [0u8; 4];
    client.read_exact(&mut request).await?;
    if request[3] != 1 {
        return Err(std::io::Error::other("only IPv4 destinations are expected"));
    }
    let mut address = [0u8; 4];
    client.read_exact(&mut address).await?;
    let port = client.read_u16().await?;
    client.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
    Ok((address.into(), port))
}

pub(super) async fn answer_dns(mut client: TcpStream) -> std::io::Result<()> {
    loop {
        let size = match client.read_u16().await {
            Ok(size) => usize::from(size),
            Err(error) if error.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(error) => return Err(error),
        };
        let mut query = vec![0u8; size];
        client.read_exact(&mut query).await?;
        println!("INFO dns query for {}", question_name(&query));
        let reply = dns_reply(&query);
        client.write_u16(reply.len() as u16).await?;
        client.write_all(&reply).await?;
    }
}

/// `query` answered with [`PAGE_ADDRESS`]: its header and question, then one A record.
fn dns_reply(query: &[u8]) -> Vec<u8> {
    let mut reply = query.to_vec();
    reply[2] = 0x81;
    reply[3] = 0x80;
    reply[6..8].copy_from_slice(&1u16.to_be_bytes());
    reply[8..12].fill(0);
    reply.truncate(question_end(query));
    reply.extend_from_slice(&[0xc0, 0x0c, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4]);
    reply.extend_from_slice(&PAGE_ADDRESS.octets());
    reply
}

fn question_name(query: &[u8]) -> String {
    let mut labels = Vec::new();
    let mut position = 12;
    while query[position] != 0 {
        let end = position + 1 + usize::from(query[position]);
        labels.push(String::from_utf8_lossy(&query[position + 1..end]).into_owned());
        position = end;
    }
    labels.join(".")
}

fn question_end(query: &[u8]) -> usize {
    let mut position = 12;
    while query[position] != 0 {
        position += usize::from(query[position]) + 1;
    }
    position + 5
}

async fn serve_page(mut client: TcpStream) -> std::io::Result<()> {
    let mut request = Vec::new();
    let mut block = [0u8; 4096];
    while !request.windows(4).any(|part| part == b"\r\n\r\n") {
        let size = client.read(&mut block).await?;
        if size == 0 {
            return Ok(());
        }
        request.extend_from_slice(&block[..size]);
    }
    let request = String::from_utf8_lossy(&request);
    let host = request
        .lines()
        .find_map(|line| line.strip_prefix("Host: "))
        .unwrap_or("unknown");
    println!("INFO the browser asked the proxy for http://{host}/");
    ASKED.lock().unwrap().push(host.to_owned());
    let body = format!("<!doctype html><title>CM Smoke {host}</title><h1>{host}</h1>");
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    client.write_all(response.as_bytes()).await
}

fn errors(profile: &Path) -> String {
    std::fs::read_to_string(profile.join("cm-diagnostic-stderr.log")).unwrap_or_default()
}

/// The account, profile and core for one run.
fn launch(folder: &Path, url: &str, port: u16) -> (Launch, Arc<Bundle>, PathBuf) {
    let started = Instant::now();
    // `smoke-core.txt` names an installed core, whose path the network rules cover.
    let core = std::fs::read_to_string(folder.join("smoke-core.txt"))
        .map_or_else(|_| folder.join("browser"), |text| text.trim().into());
    let bundle = Arc::new(Bundle::load(&core, None).expect("a valid staged core"));
    println!(
        "PASS core files match the manifest ({:.1} s)",
        started.elapsed().as_secs_f64()
    );
    let mut store = Store::open_in_memory().unwrap();
    let instance = store
        .create_instance(NewInstanceRecord {
            id: InstanceId::generate(),
            name: InstanceName::parse("CM Windows Smoke").unwrap(),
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
    let parent = folder.join("profiles").join(instance.id.to_string());
    cm_platform::create_private_dir(&parent).unwrap();
    let profile = parent.join("browser");
    let network = Arc::new(NetStack::new(NetConfig::new(ProxyConfig {
        host: "127.0.0.1".into(),
        port,
        auth: None,
    })));
    let launch = Launch {
        encryption_key: None,
        local: None,
        identity: store.browser_identity(instance.id).unwrap(),
        instance,
        profile: profile.clone(),
        url: url.parse().unwrap(),
        network,
        location: None,
        ui_language: None,
    };
    (launch, bundle, profile)
}

/// Keeps the browser open until a driver has looked at it, then closes it and checks the exit.
async fn close_when_told(folder: &Path, mut browser: Box<dyn Session>, profile: &Path) {
    std::fs::write(folder.join("smoke-status.txt"), "ready").unwrap();
    let waited = Instant::now();
    while !folder.join("smoke-close").exists() && waited.elapsed() < CLOSE_WAIT {
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let started = Instant::now();
    browser.close().await.expect("a normal close");
    println!(
        "PASS normal close ({:.1} s)",
        started.elapsed().as_secs_f64()
    );
    assert!(!browser.alive());
    let preferences: serde_json::Value = serde_json::from_slice(
        &std::fs::read(profile.join("Default").join("Preferences"))
            .expect("the profile's settings"),
    )
    .unwrap();
    assert_eq!(preferences["profile"]["exit_type"], "Normal");
    println!("PASS the profile recorded a Normal exit");
    println!("INFO browser error output:\n{}", errors(profile));
}

/// The test's folder; files made from here on belong to the person, as the daemon arranges for
/// the built-in Administrator and other elevated runs.
fn folder() -> PathBuf {
    cm_platform::own_new_files().expect("new files owned by the token user");
    std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens the real Chromium core on the desktop; see the module docs"]
async fn opens_and_closes_the_real_core() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter("cm_daemon=debug,cm_netstack=debug")
        .try_init();
    let folder = folder();
    let (launch, bundle, profile) = launch(&folder, "http://cm-smoke-one.example/", proxy().await);
    let started = Instant::now();
    let mut browser = match session::launch_bundle(launch, bundle).await {
        Ok(browser) => browser,
        Err(failure) => panic!("{failure:?}; browser errors:\n{}", errors(&profile)),
    };
    println!(
        "PASS ready handshake ({:.1} s)",
        started.elapsed().as_secs_f64()
    );
    assert!(browser.alive());

    tokio::time::sleep(Duration::from_secs(8)).await;
    browser
        .open("http://cm-smoke-two.example/".parse().unwrap())
        .await
        .unwrap();
    println!("PASS a second page opens in the same browser");
    tokio::time::sleep(Duration::from_secs(8)).await;
    assert!(browser.alive(), "the browser is still running");
    close_when_told(&folder, browser, &profile).await;

    let asked = ASKED.lock().unwrap().clone();
    println!("INFO asked for: {asked:?}");
    for page in ["cm-smoke-one.example", "cm-smoke-two.example"] {
        assert!(
            asked.iter().any(|host| host == page),
            "{page} was requested"
        );
    }
    println!("PASS both pages came through the private pipe and the proxy");
    assert!(
        !asked.iter().any(|host| host == "wpad"),
        "no proxy discovery"
    );
    println!("PASS no automatic proxy discovery");
}

/// With its proxy gone the browser has no way out; the capture around this run must show that it
/// tried no other route.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens the real Chromium core on the desktop; see the module docs"]
async fn stays_offline_without_its_proxy() {
    let folder = folder();
    let unused = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = unused.local_addr().unwrap().port();
    drop(unused);
    let (launch, bundle, profile) = launch(&folder, "http://cm-smoke-offline.example/", port);
    let browser = match session::launch_bundle(launch, bundle).await {
        Ok(browser) => browser,
        Err(failure) => panic!("{failure:?}; browser errors:\n{}", errors(&profile)),
    };
    println!("PASS the browser opens without a working proxy");
    tokio::time::sleep(Duration::from_secs(15)).await;
    assert!(browser.alive());
    close_when_told(&folder, browser, &profile).await;
}
