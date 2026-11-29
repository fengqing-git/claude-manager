//! Ignored real-core fixtures for a lost or flooded private DevTools connection: a page that
//! keeps a large console log (the first call of a new MCP connection enables Runtime on it and
//! the core replays every stored message at once), and a connection the daemon loses while the
//! official server keeps running. Never run without explicit browser-test authorization;
//! BROWSER_DEVTOOLS_ACCEPTANCE_CONFIG names a dedicated config per run. Only a fresh profile
//! and `data:` pages are opened, and the proxy refuses every connection, so no site is
//! contacted.

use std::fs::File;
use std::io;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cm_model::{Environment, InstanceId, InstanceName, Locale, Resources, Timezone};
use cm_store::{NewInstanceRecord, Store};
use jiff::Timestamp;
use serde_json::{Value, json};

use super::mcp::{initialize, text, tool, wait_for_pages};
use super::protocol::{RejectingProxy, ensure};
use super::{Config, Fixture, Result};
use crate::browser::runtime::Launch;
use crate::mcp::FixtureMcp;

const TITLE: &str = "cm-console-burst";
/// What V8 keeps per page: one more message would only push the oldest out. The config's
/// `console_lines` picks another count.
const LINES: usize = 1000;

/// What fills the page's stored log.
#[derive(Clone, Copy)]
enum Log {
    /// `console.log` lines, which V8 keeps and enabling Runtime replays.
    Console,
    /// Failed image loads, which Blink keeps and enabling Log replays.
    FailedLoads,
}

fn page(log: Log, lines: usize) -> String {
    let body = match log {
        Log::Console => {
            format!("for(let i=0;i<{lines};i++)console.log('message '+i+' '+'x'.repeat(200))")
        }
        Log::FailedLoads => format!(
            "for(let i=0;i<{lines};i++){{const image=new Image();image.src='https://cm-fixture.invalid/'+i+'.png'}}"
        ),
    };
    let script = format!("<title>{TITLE}</title><script>{body}</script>");
    let mut url = String::from("data:text/html,");
    for byte in script.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            url.push(char::from(byte));
        } else {
            url.push_str(&format!("%{byte:02X}"));
        }
    }
    url
}

/// The official server's text page list: `(id, label, selected)` per row.
fn rows(response: &Value) -> Vec<(u64, String, bool)> {
    text(response)
        .lines()
        .filter_map(|line| {
            let (id, label) = line.split_once(": ")?;
            let id = id.parse().ok()?;
            let (label, selected) = label
                .strip_suffix(" [selected]")
                .map_or((label, false), |label| (label, true));
            Some((id, label.to_owned(), selected))
        })
        .collect()
}

fn is_error(response: &Value) -> bool {
    response.get("error").is_some() || response["result"]["isError"] == true
}

/// Opens a page that logs `lines` console messages, then leaves it as the only page, so the
/// next connection selects it and enables Runtime on it first. Page IDs change when the
/// server reconnects, so the pages to close come from a list taken afterwards.
async fn only_a_logging_page(
    client: &mut FixtureMcp,
    config: &Config,
    log: Log,
    lines: usize,
) -> Result<Option<String>> {
    initialize(client, config, "a").await?;
    wait_for_pages(client, config, "a").await?;
    // The page logs while it loads, with Runtime already enabled by this connection.
    let opened = client
        .request(json!({"jsonrpc":"2.0","method":"tools/call","params":{
            "name":"new_page","arguments":{"url":page(log, lines)}}}))
        .await?;
    config.write_json("a-new-logging-page.json", &opened)?;
    let error =
        is_error(&opened).then(|| text(&opened).lines().last().unwrap_or_default().to_owned());
    let listed = tool(client, config, "a-list-pages", "list_pages", json!({})).await?;
    let pages = rows(&listed);
    ensure(
        pages.iter().any(|(_, label, _)| label.contains(TITLE)),
        "the logging page is not listed",
    )?;
    for (id, label, _) in pages {
        if !label.contains(TITLE) {
            tool(
                client,
                config,
                &format!("a-close-{id}"),
                "close_page",
                json!({"pageId":id}),
            )
            .await?;
        }
    }
    Ok(error)
}

/// The selected page as the official server lists it after a fresh connection.
async fn selected(client: &mut FixtureMcp, config: &Config, step: &str) -> Result<u64> {
    let listed = tool(client, config, step, "list_pages", json!({})).await?;
    let pages = rows(&listed);
    ensure(
        pages.len() == 1 && pages[0].1.contains(TITLE) && pages[0].2,
        "the logging page must be the only, selected page",
    )?;
    Ok(pages[0].0)
}

async fn title(client: &mut FixtureMcp, config: &Config, step: &str, page: u64) -> Result<()> {
    let evaluated = tool(
        client,
        config,
        step,
        "evaluate_script",
        json!({"pageId":page,"function":"() => document.title"}),
    )
    .await?;
    ensure(text(&evaluated).contains(TITLE), "the page did not answer")
}

async fn console(config: &Config, browser: &Fixture, instance: InstanceId) -> Result<Value> {
    replay(config, browser, instance, Log::Console).await
}

async fn failed_loads(config: &Config, browser: &Fixture, instance: InstanceId) -> Result<Value> {
    replay(config, browser, instance, Log::FailedLoads).await
}

async fn replay(
    config: &Config,
    browser: &Fixture,
    instance: InstanceId,
    log: Log,
) -> Result<Value> {
    let hub = browser.hub()?;
    let states = config.output.join("instances");
    let lines = config.console_lines.unwrap_or(LINES);
    let mut first = FixtureMcp::spawn(&config.runtime, &states, instance, Arc::clone(&hub)).await?;
    // The call that opens the page must survive what the page logs while it loads.
    let live_error = only_a_logging_page(&mut first, config, log, lines).await?;
    tokio::time::timeout(Duration::from_secs(20), first.eof()).await??;

    let mut second = FixtureMcp::spawn(&config.runtime, &states, instance, hub).await?;
    initialize(&mut second, config, "b").await?;
    let page = selected(&mut second, config, "b-list-pages").await?;
    let logged = tool(
        &mut second,
        config,
        "b-console",
        "list_console_messages",
        json!({"pageId":page,"pageSize":3}),
    )
    .await?;
    title(&mut second, config, "b-evaluate", page).await?;
    tokio::time::timeout(Duration::from_secs(20), second.eof()).await??;
    ensure(browser.alive(), "the MCP connections closed the browser")?;
    if let Some(error) = live_error {
        let message = format!("opening a page that logs {lines} lines failed: {error}");
        return Err(io::Error::other(message).into());
    }
    Ok(json!({
        "lines": lines,
        "live_burst_survived": true,
        "replayed_burst_survived": true,
        "console_listing": text(&logged).lines().take(4).collect::<Vec<_>>(),
    }))
}

async fn loss(config: &Config, browser: &Fixture, instance: InstanceId) -> Result<Value> {
    let hub = browser.hub()?;
    let states = config.output.join("instances");
    let mut client =
        FixtureMcp::spawn(&config.runtime, &states, instance, Arc::clone(&hub)).await?;
    ensure(
        only_a_logging_page(&mut client, config, Log::Console, 1)
            .await?
            .is_none(),
        "a quiet page failed to open",
    )?;
    let page = selected(&mut client, config, "a-selected").await?;
    title(&mut client, config, "a-before-loss", page).await?;
    // Every daemon-side connection ends at once, as when the browser's channel closes.
    hub.close();
    let after = client
        .request(json!({"jsonrpc":"2.0","method":"tools/call","params":{"name":"list_pages","arguments":{}}}))
        .await?;
    config.write_json("a-after-loss.json", &after)?;
    let page = selected(&mut client, config, "a-reconnected").await?;
    title(&mut client, config, "a-after-reconnect", page).await?;
    tokio::time::timeout(Duration::from_secs(20), client.eof()).await??;
    ensure(browser.alive(), "the MCP connection closed the browser")?;
    Ok(json!({"call_after_loss_was_error": is_error(&after), "reconnected_after_loss": true}))
}

async fn launch(config: &Config, proxy: &RejectingProxy) -> Result<(Fixture, InstanceId)> {
    let mut store = Store::open_in_memory()?;
    let account = store.create_instance(NewInstanceRecord {
        id: InstanceId::generate(),
        name: InstanceName::parse("CM Console Fixture")?,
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
    getrandom::fill(&mut key)?;
    let launch = Launch {
        encryption_key: Some(cm_platform::BrowserEncryptionKey::from_bytes(key)),
        local: None,
        identity,
        instance: account.clone(),
        profile,
        url: "about:blank".parse()?,
        network: Arc::clone(&proxy.network),
        location: None,
        ui_language: None,
    };
    Ok((Fixture::launch(config, launch).await?, account.id))
}

/// Runs `exercise` against a fresh core and writes `<name>-receipt.json`, with the daemon's
/// log (`RUST_LOG`, default info) next to it.
async fn run<F>(name: &str, exercise: F) -> Result<()>
where
    F: AsyncFnOnce(&Config, &Fixture, InstanceId) -> Result<Value>,
{
    let config = Config::load()?;
    let log = File::create(config.output.join("daemon.log"))?;
    let _ = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info")),
        )
        .with_writer(Mutex::new(log))
        .try_init();
    config.write_json(&format!("{name}-started.json"), &json!({"v":1,"started_utc":Timestamp::now(),
        "scope":"fresh core profile, data: pages only, every proxy connection refused",
        "core_manifest_sha256":config.core_manifest_sha256,"runtime_manifest_sha256":config.runtime_manifest_sha256}))?;
    let proxy = RejectingProxy::start().await?;
    let (mut browser, account) = launch(&config, &proxy).await?;
    let outcome = exercise(&config, &browser, account).await;
    let closed = browser.close().await;
    config.write_json(&format!("{name}-receipt.json"), &json!({"v":1,"finished_utc":Timestamp::now(),
        "passed":outcome.is_ok() && closed.is_ok() && !browser.alive(),
        "outcome":outcome.as_ref().ok(),"failure":outcome.as_ref().err().map(ToString::to_string),
        "close_error":closed.as_ref().err().map(ToString::to_string),
        "browser_alive_after_close":browser.alive(),
        "core_manifest_sha256":config.core_manifest_sha256,"runtime_manifest_sha256":config.runtime_manifest_sha256}))?;
    outcome?;
    closed?;
    ensure(!browser.alive(), "the fixture browser outlived its close")
}

/// The page logs `console_lines` (default 1,000) while the call that opens it runs, and that
/// call must succeed: the core lets 16,384 messages wait across its connections
/// (`kDevToolsOutputPackets`, released once its UI thread sees each write finish) within a
/// 32 MiB budget. The 0.1.33 core held 128 and detached that call with `limit`, so it fails
/// here. The daemon clears the page's console history before enabling Runtime or Log, so the
/// next connection replays nothing.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a fresh real core profile; requires explicit authorization and BROWSER_DEVTOOLS_ACCEPTANCE_CONFIG"]
async fn a_stored_console_log_keeps_the_official_mcp_connected() -> Result<()> {
    run("console", console).await
}

/// The same with failed loads, which Blink logs and enabling Log replays.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a fresh real core profile; requires explicit authorization and BROWSER_DEVTOOLS_ACCEPTANCE_CONFIG"]
async fn a_stored_network_error_log_keeps_the_official_mcp_connected() -> Result<()> {
    run("failed-loads", failed_loads).await
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a fresh real core profile; requires explicit authorization and BROWSER_DEVTOOLS_ACCEPTANCE_CONFIG"]
async fn a_lost_browser_connection_fails_only_the_call_in_flight() -> Result<()> {
    run("loss", loss).await
}
