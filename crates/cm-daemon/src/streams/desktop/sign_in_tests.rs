use std::sync::{Arc, Mutex};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::*;
use crate::browser::devtools::Hub;

/// The account browser's side of the private DevTools channel, played by the test.
struct Browser {
    hub: Arc<Hub>,
    commands: mpsc::Receiver<Vec<Vec<u8>>>,
    generation: String,
}

impl Browser {
    /// A browser with one connection open, and that connection.
    async fn connected() -> (Self, Connection) {
        let (hub, mut commands) = Hub::new(CancellationToken::new());
        let opening = tokio::spawn({
            let hub = Arc::clone(&hub);
            async move { hub.connect().await }
        });
        let frames = commands.recv().await.unwrap();
        let attach: Value = serde_json::from_slice(&frames[0]).unwrap();
        assert_eq!(attach["op"], "devtools_attach");
        let generation = attach["generation"].as_str().unwrap().to_owned();
        hub.handle(&json!({"v":1,"event":"devtools_attached","generation":generation}))
            .unwrap();
        let connection = opening.await.unwrap().unwrap();
        (
            Self {
                hub,
                commands,
                generation,
            },
            connection,
        )
    }

    /// The next CDP command the watch sent.
    async fn command(&mut self) -> Value {
        loop {
            let frames = self.commands.recv().await.unwrap();
            let frame: Value = serde_json::from_slice(&frames[0]).unwrap();
            if frame["op"] == "devtools" {
                let data = STANDARD.decode(frame["data"].as_str().unwrap()).unwrap();
                return serde_json::from_slice(&data).unwrap();
            }
        }
    }

    fn deliver(&self, message: &Value) {
        let data = STANDARD.encode(message.to_string());
        self.hub
            .handle(&json!({"v":1,"event":"devtools","generation":self.generation,"index":0,"last":true,"data":data}))
            .unwrap();
    }

    fn attach(&self, target: &str, session: &str, url: &str) {
        self.deliver(&json!({"method":"Target.attachedToTarget","params":{
            "sessionId":session,"waitingForDebugger":false,
            "targetInfo":{"targetId":target,"type":"page","url":url,"attached":true}}}));
    }

    fn navigate(&self, session: &str, frame: &str, url: &str) {
        self.deliver(&json!({"method":"Page.frameRequestedNavigation","sessionId":session,
            "params":{"frameId":frame,"url":url,"reason":"scriptInitiated","disposition":"currentTab"}}));
    }
}

/// Follows `connection` in the background, collecting what it hands over; the stream takes
/// every link but those containing `refused`.
fn following(connection: Connection) -> Arc<Mutex<Vec<String>>> {
    let handed = Arc::new(Mutex::new(Vec::new()));
    let collected = Arc::clone(&handed);
    tokio::spawn(async move {
        let hand = move |link: String| {
            let is_taken = !link.contains("refused");
            collected.lock().unwrap().push(link);
            is_taken
        };
        follow(connection, InstanceId::generate(), &hand).await;
    });
    handed
}

#[tokio::test]
async fn hands_claude_links_only_from_the_top_frame_of_claude_pages() {
    let (mut browser, connection) = Browser::connected().await;
    let handed = following(connection);
    assert_eq!(
        browser.command().await["method"],
        "Target.setDiscoverTargets"
    );
    let auto = browser.command().await;
    assert_eq!(auto["method"], "Target.setAutoAttach");
    assert_eq!(auto["params"]["flatten"], true);

    browser.attach("T1", "S1", "https://claude.ai/login?returnTo=desktop");
    let enable = browser.command().await;
    assert_eq!(
        (&enable["method"], &enable["sessionId"]),
        (&json!("Page.enable"), &json!("S1"))
    );
    browser.attach("T2", "S2", "https://claude.ai.example.com/");
    assert_eq!(browser.command().await["sessionId"], "S2");

    browser.navigate("S1", "T1", "claude://login/callback?code=one");
    // A frame inside the page, another site, plain web links and unknown sessions hand nothing.
    browser.navigate("S1", "FRAME", "claude://login/callback?code=frame");
    browser.navigate("S2", "T2", "claude://login/callback?code=other-site");
    browser.navigate("S1", "T1", "https://claude.ai/new");
    browser.navigate("S9", "T9", "claude://login/callback?code=unknown");
    browser.deliver(&json!({"method":"Page.windowOpen","sessionId":"S1",
        "params":{"url":"claude://login/callback?code=two","userGesture":true}}));
    // The tab whose link was taken closes, once; the browser keeps its other tab.
    let close = browser.command().await;
    assert_eq!(close["method"], "Target.closeTarget");
    assert_eq!(close["params"], json!({"targetId":"T1"}));
    assert!(close.get("sessionId").is_none());
    // Its session's Page.enable says everything before was taken in.
    browser.attach("T3", "S3", "about:blank");
    assert_eq!(browser.command().await["sessionId"], "S3");
    assert_eq!(
        *handed.lock().unwrap(),
        [
            "claude://login/callback?code=one",
            "claude://login/callback?code=two"
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_page_the_browser_detached_after_a_link_is_attached_again() {
    let (mut browser, connection) = Browser::connected().await;
    let handed = following(connection);
    browser.command().await;
    browser.command().await;
    browser.attach("T1", "S1", "https://claude.ai/login");
    assert_eq!(browser.command().await["method"], "Page.enable");
    browser.navigate("S1", "T1", "claude://login/callback?code=one");
    // The core ends a session whose page asked for a claude:// link; the page stays.
    browser.deliver(
        &json!({"method":"Target.detachedFromTarget","params":{"sessionId":"S1","targetId":"T1"}}),
    );
    let again = browser.command().await;
    assert_eq!(again["method"], "Target.attachToTarget");
    assert_eq!(again["params"], json!({"targetId":"T1","flatten":true}));
    // The browser's only tab is not closed, which would end the browser: it is emptied.
    browser.attach("T1", "S4", "https://claude.ai/login");
    assert_eq!(browser.command().await["sessionId"], "S4");
    let emptied = browser.command().await;
    assert_eq!(
        (
            &emptied["method"],
            &emptied["sessionId"],
            &emptied["params"]
        ),
        (
            &json!("Page.navigate"),
            &json!("S4"),
            &json!({"url":"about:blank"})
        )
    );
    browser.navigate("S4", "T1", "claude://login/callback?code=two");
    browser.deliver(&json!({"method":"Target.targetDestroyed","params":{"targetId":"T1"}}));
    browser.attach("T2", "S5", "about:blank");
    assert_eq!(browser.command().await["sessionId"], "S5");
    assert_eq!(handed.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn a_tab_whose_link_was_not_taken_stays() {
    let (mut browser, connection) = Browser::connected().await;
    let handed = following(connection);
    browser.command().await;
    browser.command().await;
    browser.attach("T1", "S1", "https://claude.ai/login");
    browser.command().await;
    browser.attach("T2", "S2", "https://example.com/");
    browser.command().await;
    browser.navigate("S1", "T1", "claude://login/callback?code=refused");
    browser.attach("T3", "S3", "about:blank");
    // No close before the marker's Page.enable.
    assert_eq!(browser.command().await["sessionId"], "S3");
    assert_eq!(handed.lock().unwrap().len(), 1);
}

#[test]
fn only_https_pages_on_anthropics_sites_are_trusted() {
    for page in [
        "https://claude.ai/login",
        "https://claude.com/",
        "https://www.claude.ai/x",
    ] {
        assert!(is_trusted_page(page), "{page}");
    }
    for page in [
        "http://claude.ai/login",
        "https://claude.ai:8443/",
        "https://claude.ai.example.com/",
        "https://evilclaude.ai/",
        "https://login.claude.ai/",
        "data:text/html,claude.ai",
        "about:blank",
        "not a url",
    ] {
        assert!(!is_trusted_page(page), "{page}");
    }
}

#[test]
fn the_log_shows_only_a_links_host() {
    assert_eq!(link_host("claude://login/callback?code=secret"), "login");
    assert_eq!(link_host("claude://claude.ai?code=secret"), "claude.ai");
    assert_eq!(link_host("claude://x#y"), "x");
    assert_eq!(link_host("claude://"), "");
}

#[test]
fn the_stream_lets_a_few_links_through_a_minute_and_no_repeats() {
    let mut gate = LinkGate::default();
    let start = Instant::now();
    assert!(gate.admits("claude://login/a", start));
    assert!(
        !gate.admits("claude://login/a", start + Duration::from_secs(1)),
        "a repeat"
    );
    assert!(
        !gate.admits("https://claude.ai/", start),
        "not a claude:// link"
    );
    assert!(gate.admits("claude://login/a", start + SAME_LINK));
    for index in 0..3 {
        assert!(gate.admits(&format!("claude://login/{index}"), start + SAME_LINK));
    }
    assert!(
        !gate.admits("claude://login/full", start + SAME_LINK),
        "five a minute"
    );
    assert!(gate.admits("claude://login/later", start + Duration::from_secs(61)));
}
