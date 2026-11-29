//! The return of a Google or company sign-in to Claude Desktop (docs/claude-desktop.md). Claude
//! Desktop in Linux opens its sign-in page in the account's browser; when it is done there,
//! claude.ai sends the page to a `claude://` link, which that browser never launches. While the
//! account's desktop stream is open, its browser's pages are watched over the private DevTools
//! channel for such links, and each is handed to the stream.
//!
//! Only `claude://` links, only asked for by the top frame of an https page on claude.ai or
//! claude.com; the stream lets through a few a minute. Nothing but a link's host is logged.
//! Measured on the 0.1.43 core: `location.href` and link clicks show as
//! `Page.frameRequestedNavigation`, `window.open` as `Page.windowOpen`, and the browser detaches
//! the page's session right after, so pages are attached again.
//!
//! A tab whose link Claude Desktop took is done; Chromium would only go on asking whether to
//! open Claude there. It is closed, or, when it is the browser's only tab, which closing would
//! end the browser with, emptied to `about:blank` once it is attached again. No other tab is
//! touched and nothing else is asked of the browser.

use std::collections::{HashMap, VecDeque};
use std::time::Duration;

use cm_model::InstanceId;
use serde_json::{Value, json};
use tokio::time::{Instant, MissedTickBehavior};

use crate::browser::Browsers;
use crate::browser::devtools::Connection;

/// How often the account's browser is looked for while it has none.
const POLL: Duration = Duration::from_secs(2);
/// A page whose session the browser ended is attached again after this, at most once as often.
const REATTACH: Duration = Duration::from_secs(2);
/// Pages followed per browser.
const MAX_PAGES: usize = 256;
/// Links passed on per stream: at most this many a minute, the same one once in a while.
const LINKS_PER_MINUTE: usize = 5;
const SAME_LINK: Duration = Duration::from_secs(10);

/// Whether a page may hand a link to Claude Desktop: https on Anthropic's own sites.
pub(super) fn is_trusted_page(page: &str) -> bool {
    let Ok(url) = url::Url::parse(page) else {
        return false;
    };
    url.scheme() == "https"
        && url.port().is_none()
        && matches!(
            url.host_str(),
            Some("claude.ai" | "www.claude.ai" | "claude.com" | "www.claude.com")
        )
}

/// What a `claude://` link names after its scheme, up to the path: all the log shows.
pub(super) fn link_host(link: &str) -> &str {
    let rest = link.get(9..).unwrap_or_default();
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len()).min(64);
    rest.get(..end).unwrap_or_default()
}

/// Takes a link found; true when the stream took it.
pub(super) type Hand<'a> = dyn Fn(String) -> bool + Sync + 'a;

/// Watches the account's browser, whenever it runs, until the future is dropped. `hand` takes
/// each link found.
pub(super) async fn watch(browsers: &Browsers, instance: InstanceId, hand: &Hand<'_>) {
    loop {
        if let Ok(connection) = browsers.devtools(instance).await {
            tracing::debug!(%instance, "watching the account browser for Claude Desktop's sign-in");
            follow(connection, instance, hand).await;
        }
        tokio::time::sleep(POLL).await;
    }
}

/// One page of the browser, as far as the watch knows it.
#[derive(Default)]
struct Page {
    url: String,
    session: Option<String>,
    attached_at: Option<Instant>,
    /// Its link was handed over and it is the only tab: emptied when attached again.
    is_emptied_on_attach: bool,
    /// Its link was handed over and it is being closed.
    is_closing: bool,
}

#[derive(Default)]
struct Pages {
    by_target: HashMap<String, Page>,
    /// Session id → target id.
    sessions: HashMap<String, String>,
    next_id: u64,
}

/// Follows one DevTools connection until the browser ends it.
pub(super) async fn follow(mut connection: Connection, instance: InstanceId, hand: &Hand<'_>) {
    let mut pages = Pages::default();
    let setup = [
        ("Target.setDiscoverTargets", json!({"discover": true})),
        (
            "Target.setAutoAttach",
            json!({"autoAttach": true, "waitForDebuggerOnStart": false, "flatten": true}),
        ),
    ];
    for (method, params) in setup {
        if send(&connection, &mut pages, None, method, params)
            .await
            .is_err()
        {
            return;
        }
    }
    let mut ticks = tokio::time::interval(REATTACH);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            packet = connection.output.recv() => {
                let Some(packet) = packet else { break };
                let commands = pages.handle(&packet.message, instance, hand);
                for (session, method, params) in commands {
                    if send(&connection, &mut pages, session.as_deref(), method, params).await.is_err() {
                        return;
                    }
                }
            }
            _ = ticks.tick() => {
                for target in pages.due_for_attach(Instant::now()) {
                    let params = json!({"targetId": target, "flatten": true});
                    if send(&connection, &mut pages, None, "Target.attachToTarget", params).await.is_err() {
                        return;
                    }
                }
            }
        }
    }
    tracing::debug!(%instance, reason = ?connection.ending(), "stopped watching the account browser");
}

async fn send(
    connection: &Connection,
    pages: &mut Pages,
    session: Option<&str>,
    method: &str,
    params: Value,
) -> std::io::Result<()> {
    pages.next_id += 1;
    let mut message = json!({"id": pages.next_id, "method": method, "params": params});
    if let Some(session) = session {
        message["sessionId"] = json!(session);
    }
    connection.send(&message).await
}

type Command = (Option<String>, &'static str, Value);

impl Pages {
    /// Takes in one message from the browser; answers the commands it calls for.
    fn handle(&mut self, message: &Value, instance: InstanceId, hand: &Hand<'_>) -> Vec<Command> {
        let params = &message["params"];
        let info = &params["targetInfo"];
        match message["method"].as_str().unwrap_or_default() {
            "Target.targetCreated" | "Target.targetInfoChanged" => {
                self.update(info);
            }
            "Target.targetDestroyed" => {
                if let Some(target) = params["targetId"].as_str()
                    && let Some(page) = self.by_target.remove(target)
                    && let Some(session) = page.session
                {
                    self.sessions.remove(&session);
                }
            }
            "Target.attachedToTarget" => {
                let session = params["sessionId"].as_str().unwrap_or_default();
                if info["type"] != "page" || session.is_empty() || !self.update(info) {
                    return Vec::new();
                }
                let target = info["targetId"].as_str().unwrap_or_default().to_owned();
                if let Some(page) = self.by_target.get_mut(&target) {
                    page.session = Some(session.to_owned());
                }
                let is_emptied = self
                    .by_target
                    .get_mut(&target)
                    .is_some_and(|page| std::mem::take(&mut page.is_emptied_on_attach));
                self.sessions.insert(session.to_owned(), target);
                let mut commands = vec![(Some(session.to_owned()), "Page.enable", json!({}))];
                if is_emptied {
                    commands.push((
                        Some(session.to_owned()),
                        "Page.navigate",
                        json!({"url": "about:blank"}),
                    ));
                }
                return commands;
            }
            "Target.detachedFromTarget" => {
                if let Some(session) = params["sessionId"].as_str()
                    && let Some(target) = self.sessions.remove(session)
                    && let Some(page) = self.by_target.get_mut(&target)
                {
                    page.session = None;
                }
            }
            "Page.frameRequestedNavigation" | "Page.windowOpen" => {
                if let Some((target, link)) = self.link(message) {
                    let host = link_host(&link).to_owned();
                    if hand(link) {
                        tracing::info!(%instance, %host, "the account browser returned a sign-in to Claude Desktop");
                        return self.finish(&target);
                    }
                    tracing::debug!(%instance, %host, "Claude Desktop did not take a sign-in link");
                }
            }
            _ => {}
        }
        Vec::new()
    }

    /// Records a page's address; false for anything that is not a page, or one too many.
    fn update(&mut self, info: &Value) -> bool {
        let (Some(target), Some(url)) = (info["targetId"].as_str(), info["url"].as_str()) else {
            return false;
        };
        if info["type"] != "page" {
            return false;
        }
        if !self.by_target.contains_key(target) && self.by_target.len() >= MAX_PAGES {
            return false;
        }
        self.by_target.entry(target.to_owned()).or_default().url = url.to_owned();
        true
    }

    /// The tab and the `claude://` link its trusted page's top frame asks for, if this
    /// message is one.
    fn link(&self, message: &Value) -> Option<(String, String)> {
        let target = self.sessions.get(message["sessionId"].as_str()?)?;
        let page = self.by_target.get(target)?;
        let params = &message["params"];
        let is_top = message["method"] == "Page.windowOpen" || params["frameId"] == **target;
        let link = params["url"].as_str()?;
        (is_top && is_trusted_page(&page.url) && cm_desktop_wire::is_claude_link(link))
            .then(|| (target.clone(), link.to_owned()))
    }

    /// Ends the tab whose link was handed over: closed when the browser has another tab,
    /// otherwise emptied once it is attached again.
    fn finish(&mut self, target: &str) -> Vec<Command> {
        let is_only = self.by_target.len() <= 1;
        let Some(page) = self.by_target.get_mut(target) else {
            return Vec::new();
        };
        if page.is_closing {
            return Vec::new();
        }
        if is_only {
            page.is_emptied_on_attach = true;
            return Vec::new();
        }
        page.is_closing = true;
        vec![(None, "Target.closeTarget", json!({"targetId": target}))]
    }

    /// Web pages without a session, whose last attach is long enough ago.
    fn due_for_attach(&mut self, now: Instant) -> Vec<String> {
        let mut targets = Vec::new();
        for (target, page) in &mut self.by_target {
            let is_web = page.url.starts_with("https://") || page.url.starts_with("http://");
            let is_due = page
                .attached_at
                .is_none_or(|at| now.saturating_duration_since(at) >= REATTACH);
            if page.session.is_none() && is_web && is_due && !page.is_closing {
                page.attached_at = Some(now);
                targets.push(target.clone());
            }
        }
        targets
    }
}

/// What the stream lets through: claude:// links, a few a minute, the same one once in a while.
#[derive(Default)]
pub(super) struct LinkGate {
    recent: VecDeque<(Instant, String)>,
}

impl LinkGate {
    pub(super) fn admits(&mut self, link: &str, now: Instant) -> bool {
        while self
            .recent
            .front()
            .is_some_and(|(at, _)| now.saturating_duration_since(*at) >= Duration::from_secs(60))
        {
            self.recent.pop_front();
        }
        let is_repeat = self
            .recent
            .iter()
            .any(|(at, seen)| seen == link && now.saturating_duration_since(*at) < SAME_LINK);
        if !cm_desktop_wire::is_claude_link(link)
            || is_repeat
            || self.recent.len() >= LINKS_PER_MINUTE
        {
            return false;
        }
        self.recent.push_back((now, link.to_owned()));
        true
    }
}

#[cfg(test)]
#[path = "sign_in_tests.rs"]
mod tests;
