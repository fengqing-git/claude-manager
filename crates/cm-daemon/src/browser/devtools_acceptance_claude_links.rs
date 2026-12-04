//! Ignored real-core fixture for the sign-in return of Claude Desktop (docs/claude-desktop.md):
//! which private-CDP events show a page navigating to a `claude://` link, and that the core
//! still launches nothing. Never run without explicit browser-test authorization.
//! BROWSER_DEVTOOLS_ACCEPTANCE_CONFIG names a dedicated config as for the other fixtures. Only a
//! fresh profile and pages written by the fixture are opened; every proxy connection is refused.

use std::collections::BTreeMap;
use std::io;
use std::sync::Arc;
use std::time::Duration;

use cm_model::{Environment, InstanceId, InstanceName, Locale, Resources, Timezone};
use cm_store::{NewInstanceRecord, Store};
use jiff::Timestamp;
use serde_json::{Value, json};

use super::protocol::{RejectingProxy, ensure};
use super::{Config, Fixture, Result, with_account_key};
use crate::browser::devtools::Connection;
use crate::browser::runtime::Launch;

const QUIET: Duration = Duration::from_secs(3);

/// Raw CDP on one private connection: commands by id, everything else kept as events.
struct Cdp {
    connection: Connection,
    next: u64,
    events: Vec<Value>,
}

impl Cdp {
    async fn call(&mut self, session: Option<&str>, method: &str, params: Value) -> Result<Value> {
        self.next += 1;
        let id = self.next;
        let mut message = json!({"id": id, "method": method, "params": params});
        if let Some(session) = session {
            message["sessionId"] = json!(session);
        }
        self.connection.send(&message).await?;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
        loop {
            let packet = tokio::time::timeout_at(deadline, self.connection.output.recv())
                .await?
                .ok_or_else(|| io::Error::other("the private DevTools connection ended"))?;
            if packet.message["id"] == id {
                if let Some(error) = packet.message.get("error") {
                    return Err(io::Error::other(format!("{method}: {error}")).into());
                }
                return Ok(packet.message["result"].clone());
            }
            self.events.push(packet.message);
        }
    }

    /// Keeps every event that arrives within `quiet`.
    async fn collect(&mut self, quiet: Duration) {
        let deadline = tokio::time::Instant::now() + quiet;
        while let Ok(Some(packet)) =
            tokio::time::timeout_at(deadline, self.connection.output.recv()).await
        {
            self.events.push(packet.message);
        }
    }

    async fn evaluate(&mut self, session: &str, expression: &str, gesture: bool) -> Result<Value> {
        self.call(
            Some(session),
            "Runtime.evaluate",
            json!({"expression": expression, "userGesture": gesture, "returnByValue": true}),
        )
        .await
    }
}

/// Processes named Claude, the Mac app the `claude:` scheme belongs to on this Mac.
#[cfg(target_os = "macos")]
fn claude_processes() -> Result<Vec<String>> {
    let output = cm_platform::std_child_output(
        std::process::Command::new("/usr/bin/pgrep").args(["-x", "Claude"]),
    )?;
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::to_owned)
        .collect())
}

/// What a launched `claude:` link would start on Windows: Claude, or the system's app chooser.
#[cfg(windows)]
fn claude_processes() -> Result<Vec<String>> {
    let output = cm_platform::std_child_output(
        std::process::Command::new(cm_platform::command_prompt()?.with_file_name("tasklist.exe"))
            .args(["/FO", "CSV", "/NH"]),
    )?;
    Ok(String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let mut fields = line.split(',');
            let name = fields.next()?.trim_matches('"').to_ascii_lowercase();
            let pid = fields.next()?.trim_matches('"');
            ["claude.exe", "openwith.exe"]
                .contains(&name.as_str())
                .then(|| format!("{name} {pid}"))
        })
        .collect())
}

/// The session auto-attach gave `target` most recently, if it is still attached.
fn session_of(events: &[Value], target: &Value) -> Option<String> {
    let mut session = None;
    for event in events {
        match event["method"].as_str() {
            Some("Target.attachedToTarget")
                if event["params"]["targetInfo"]["targetId"] == *target =>
            {
                session = event["params"]["sessionId"].as_str().map(str::to_owned);
            }
            Some("Target.detachedFromTarget")
                if event["params"]["sessionId"].as_str() == session.as_deref() =>
            {
                session = None;
            }
            _ => {}
        }
    }
    session
}

/// A new tab showing a committed `data:` page, and its session.
async fn open_page(cdp: &mut Cdp) -> Result<(Value, String)> {
    let created = cdp
        .call(None, "Target.createTarget", json!({"url": "about:blank"}))
        .await?;
    let target = created["targetId"].clone();
    cdp.collect(Duration::from_secs(1)).await;
    let session = match session_of(&cdp.events, &target) {
        Some(session) => session,
        None => cdp
            .call(
                None,
                "Target.attachToTarget",
                json!({"targetId": target, "flatten": true}),
            )
            .await?["sessionId"]
            .as_str()
            .ok_or_else(|| io::Error::other("no session id"))?
            .to_owned(),
    };
    for method in ["Page.enable", "Network.enable", "Runtime.enable"] {
        cdp.call(Some(&session), method, json!({})).await?;
    }
    let page = "data:text/html,<!doctype html><title>cm-claude-links</title><body>fixture</body>";
    cdp.call(Some(&session), "Page.navigate", json!({"url": page}))
        .await?;
    cdp.collect(Duration::from_secs(2)).await;
    Ok((target, session))
}

/// Each way a page can ask for a `claude://` link, and what CDP said about it.
async fn exercise(cdp: &mut Cdp) -> Result<Value> {
    cdp.call(None, "Target.setDiscoverTargets", json!({"discover": true}))
        .await?;
    cdp.call(
        None,
        "Target.setAutoAttach",
        json!({"autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true}),
    )
    .await?;
    let cases = [
        ("href", "location.href = 'claude://cm-fixture/href'", false),
        (
            "href-gesture",
            "location.href = 'claude://cm-fixture/href-gesture'",
            true,
        ),
        (
            "click",
            "(() => { const a = document.createElement('a'); a.href = 'claude://cm-fixture/click'; document.body.append(a); a.click(); })()",
            true,
        ),
        (
            "open",
            "window.open('claude://cm-fixture/open') === null",
            true,
        ),
    ];
    let before = claude_processes()?;
    let mut results = BTreeMap::new();
    for (name, expression, gesture) in cases {
        // Each case in its own tab with a committed page, as claude.ai's would be.
        let (target, session) = open_page(cdp).await?;
        let committed = cdp.evaluate(&session, "location.href", false).await?;
        let start = cdp.events.len();
        let evaluated = cdp.evaluate(&session, expression, gesture).await;
        cdp.collect(QUIET).await;
        let still_open = session_of(&cdp.events, &target).is_some();
        let location = if still_open {
            cdp.evaluate(&session, "location.href", false).await.ok()
        } else {
            None
        };
        // A detached tab that is still there can be attached again.
        let targets = cdp.call(None, "Target.getTargets", json!({})).await?;
        let exists = targets["targetInfos"]
            .as_array()
            .is_some_and(|infos| infos.iter().any(|info| info["targetId"] == target));
        let reattached = if still_open || !exists {
            None
        } else {
            let attached = cdp
                .call(
                    None,
                    "Target.attachToTarget",
                    json!({"targetId": target, "flatten": true}),
                )
                .await;
            match attached {
                Ok(attached) => {
                    let again = attached["sessionId"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned();
                    let href = cdp.evaluate(&again, "location.href", false).await;
                    Some(json!({"session": again,
                        "location": href.as_ref().ok().map(|href| href["result"]["value"].clone()),
                        "error": href.as_ref().err().map(ToString::to_string)}))
                }
                Err(error) => Some(json!({"error": error.to_string()})),
            }
        };
        cdp.collect(Duration::from_millis(300)).await;
        let seen: Vec<Value> = cdp.events[start..]
            .iter()
            .filter(|event| event.to_string().contains("claude://cm-fixture/"))
            .cloned()
            .collect();
        let methods: Vec<Value> = cdp.events[start..]
            .iter()
            .filter_map(|event| event.get("method").cloned())
            .collect();
        results.insert(
            name,
            json!({"target": target, "committed": committed["result"]["value"],
                "evaluated": evaluated.as_ref().ok(),
                "evaluate_error": evaluated.as_ref().err().map(ToString::to_string),
                "tab_still_open": still_open, "target_exists": exists, "reattached": reattached,
                "location_after": location.map(|location| location["result"]["value"].clone()),
                "claude_events": seen, "all_methods": methods}),
        );
    }
    let after = claude_processes()?;
    let close = close_handed_tab(cdp, &results["href"]["target"]).await?;
    let empty = empty_only_tab(cdp, &results["click"]["target"]).await?;
    Ok(json!({"cases": results, "close": close, "empty": empty,
        "claude_processes_before": before, "claude_processes_after": after}))
}

async fn page_targets(cdp: &mut Cdp) -> Result<Vec<Value>> {
    let targets = cdp.call(None, "Target.getTargets", json!({})).await?;
    Ok(targets["targetInfos"]
        .as_array()
        .map(|infos| {
            infos
                .iter()
                .filter(|info| info["type"] == "page")
                .map(|info| info["targetId"].clone())
                .collect()
        })
        .unwrap_or_default())
}

/// What the daemon does with a tab whose link was handed over while other tabs are open.
async fn close_handed_tab(cdp: &mut Cdp, target: &Value) -> Result<Value> {
    let start = cdp.events.len();
    let closed = cdp
        .call(None, "Target.closeTarget", json!({"targetId": target}))
        .await;
    cdp.collect(Duration::from_secs(2)).await;
    let destroyed = cdp.events[start..].iter().any(|event| {
        event["method"] == "Target.targetDestroyed" && event["params"]["targetId"] == *target
    });
    let left = page_targets(cdp).await?;
    Ok(
        json!({"result": closed.as_ref().ok(), "error": closed.as_ref().err().map(ToString::to_string),
        "destroyed_event": destroyed, "still_listed": left.contains(target), "pages_left": left.len()}),
    )
}

async fn attach(cdp: &mut Cdp, target: &Value) -> Result<String> {
    let attached = cdp
        .call(
            None,
            "Target.attachToTarget",
            json!({"targetId": target, "flatten": true}),
        )
        .await?;
    Ok(attached["sessionId"]
        .as_str()
        .unwrap_or_default()
        .to_owned())
}

/// And with the browser's only tab: attached again and sent to about:blank.
async fn empty_only_tab(cdp: &mut Cdp, target: &Value) -> Result<Value> {
    for other in page_targets(cdp).await? {
        if other != *target {
            cdp.call(None, "Target.closeTarget", json!({"targetId": other}))
                .await?;
        }
    }
    cdp.collect(Duration::from_secs(1)).await;
    let session = attach(cdp, target).await?;
    cdp.call(Some(&session), "Page.enable", json!({})).await?;
    cdp.evaluate(
        &session,
        "location.href = 'claude://cm-fixture/empty'",
        true,
    )
    .await?;
    cdp.collect(QUIET).await;
    let session = match session_of(&cdp.events, target) {
        Some(session) => session,
        None => attach(cdp, target).await?,
    };
    let navigated = cdp
        .call(
            Some(&session),
            "Page.navigate",
            json!({"url": "about:blank"}),
        )
        .await;
    cdp.collect(Duration::from_secs(2)).await;
    let location = cdp.evaluate(&session, "location.href", false).await;
    Ok(
        json!({"navigated": navigated.as_ref().ok(), "navigate_error": navigated.as_ref().err().map(ToString::to_string),
        "location": location.as_ref().ok().map(|location| location["result"]["value"].clone()),
        "location_error": location.as_ref().err().map(ToString::to_string),
        "pages": page_targets(cdp).await?.len()}),
    )
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "opens a fresh real core profile; requires explicit authorization and BROWSER_DEVTOOLS_ACCEPTANCE_CONFIG"]
async fn claude_links_show_on_private_cdp_and_launch_nothing() -> Result<()> {
    // The launch reports its failures only in debug logs.
    let _ = tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::new("debug"))
        .with_writer(std::io::stderr)
        .try_init();
    let config = Config::load()?;
    config.write_json(
        "claude-links-started.json",
        &json!({"v":1,"started_utc":Timestamp::now(),
            "scope":"fresh core profile, data: page, rejecting proxy",
            "core_manifest_sha256":config.core_manifest_sha256}),
    )?;
    let proxy = RejectingProxy::start().await?;
    let mut store = Store::open_in_memory()?;
    let account = store.create_instance(NewInstanceRecord {
        id: InstanceId::generate(),
        name: InstanceName::parse("CM Claude Links Fixture")?,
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
        profile,
        url: "about:blank".parse()?,
        network: Arc::clone(&proxy.network),
        location: None,
        ui_language: None,
    };
    let mut browser = Fixture::launch(&config, launch).await?;
    let outcome = async {
        let connection = browser.hub()?.connect().await?;
        let mut cdp = Cdp {
            connection,
            next: 0,
            events: Vec::new(),
        };
        let outcome = exercise(&mut cdp).await;
        let outcome = outcome.map(|mut outcome| {
            outcome["browser_alive_after"] = json!(browser.alive());
            outcome
        });
        let events: Vec<Value> = cdp
            .events
            .iter()
            .filter(|event| {
                event["method"].as_str().is_some_and(|method| {
                    method.starts_with("Target.") || method.starts_with("Page.frame")
                }) || event.to_string().contains("claude:")
            })
            .cloned()
            .collect();
        Ok::<_, Box<dyn std::error::Error + Send + Sync>>((outcome, events))
    }
    .await;
    let (outcome, events) = match outcome {
        Ok((outcome, events)) => (outcome, events),
        Err(error) => (Err(error), Vec::new()),
    };
    let closed = browser.close().await;
    config.write_json(
        "claude-links-receipt.json",
        &json!({"v":1,"finished_utc":Timestamp::now(),
            "outcome":outcome.as_ref().ok(),"failure":outcome.as_ref().err().map(ToString::to_string),
            "events":events,
            "close_error":closed.as_ref().err().map(ToString::to_string),
            "proxy_connections_refused":proxy.attempts()}),
    )?;
    outcome?;
    closed?;
    ensure(!browser.alive(), "the fixture browser outlived its close")
}
