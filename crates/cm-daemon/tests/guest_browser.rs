//! Google Chrome in the accounts' Linux, their browser on a Mac, with the simulated runtime:
//! everything that would open a page in an account's browser reaches that account's Chrome
//! stream, and this computer's browser is never used.
#![cfg(all(feature = "fake", target_os = "macos"))]
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use bytes::Bytes;
use cm_client::{Client, DesktopEvent, DesktopTunnel, open_desktop_app};
use cm_model::InstanceId;
use cm_platform::SecretStore;
use cm_proto::{
    BrowserState, DesktopApp, DesktopWanted, ErrorCode, Event, InstanceTarget, LoginOutcome,
    OpenBrowser, SetMcpEnabled, SetupState, StartInstance, StopInstance, method,
};
use common::{TestDaemon, WAIT, eventually, next_event, ready_instance};
use sha2::{Digest, Sha256};

const DEVTOOLS: &str = "builtin:chrome-devtools";
const SIGN_IN: &str = "https://claude.ai/oauth/authorize?code=true&state=STATE\
    &redirect_uri=http%3A%2F%2Flocalhost%3A54545%2Fcallback";

async fn account(client: &Client, name: &str) -> InstanceId {
    ready_instance(client, name).await.instance.id
}

/// Starts the account and waits until its Linux is set up.
async fn set_up(client: &Client, id: InstanceId) {
    client
        .call::<method::InstanceStart>(StartInstance {
            instance: id.to_string(),
            wait: true,
        })
        .await
        .unwrap();
    eventually(|| async {
        let view = client
            .call::<method::InstanceGet>(InstanceTarget {
                instance: id.to_string(),
            })
            .await
            .unwrap();
        view.status.setup == Some(SetupState::Done)
    })
    .await;
}

async fn wanted(client: &Client) -> Vec<DesktopWanted> {
    client
        .call::<method::SystemSnapshot>(())
        .await
        .unwrap()
        .desktop_wanted
}

fn chrome(instance: InstanceId) -> DesktopWanted {
    DesktopWanted {
        instance,
        app: DesktopApp::Chrome,
        from_guest: false,
    }
}

/// What only a program in the account's Linux asked for.
fn chrome_for_linux(instance: InstanceId) -> DesktopWanted {
    DesktopWanted {
        from_guest: true,
        ..chrome(instance)
    }
}

async fn open(client: &Client, id: InstanceId, url: Option<&str>) -> BrowserState {
    client
        .call::<method::BrowserOpen>(OpenBrowser {
            instance: id,
            url: url.map(str::to_owned),
        })
        .await
        .unwrap()
        .state
}

async fn desktop(daemon: &TestDaemon, id: InstanceId, app: DesktopApp) -> DesktopTunnel {
    // The daemon may still be letting go of the stream before.
    let deadline = tokio::time::Instant::now() + WAIT;
    let mut tunnel = loop {
        match open_desktop_app(&daemon.options(), &id.to_string(), app).await {
            Ok(tunnel) => break tunnel,
            Err(error) if error.code == ErrorCode::Busy => {
                assert!(tokio::time::Instant::now() < deadline, "still open");
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            Err(error) => panic!("{error}"),
        }
    };
    tokio::time::timeout(WAIT, async {
        loop {
            match tunnel.next_event().await.unwrap() {
                DesktopEvent::Ready => return,
                DesktopEvent::Progress(_) | DesktopEvent::Installing(_) => {}
                other => panic!("{app} did not open: {other:?}"),
            }
        }
    })
    .await
    .unwrap();
    tunnel
}

/// The links the stream was given before it echoed `marker` back.
async fn links_until(tunnel: &mut DesktopTunnel, marker: &'static str) -> Vec<String> {
    tunnel
        .control()
        .send_input(Bytes::from_static(marker.as_bytes()))
        .await
        .unwrap();
    let mut links = Vec::new();
    let mut seen = Vec::new();
    tokio::time::timeout(WAIT, async {
        while !String::from_utf8_lossy(&seen).contains(marker) {
            match tunnel.next_event().await.unwrap() {
                DesktopEvent::OpenUri(link) | DesktopEvent::GuestUri(link) => links.push(link),
                DesktopEvent::Bytes(bytes) => seen.extend_from_slice(&bytes),
                other => panic!("unexpected {other:?}"),
            }
        }
    })
    .await
    .unwrap();
    links
}

/// Reads the stream until its bytes hold `wanted`, keeping the links that came meanwhile.
async fn links_before(tunnel: &mut DesktopTunnel, wanted: &[u8]) -> Vec<String> {
    let mut links = Vec::new();
    let mut seen = Vec::new();
    tokio::time::timeout(WAIT, async {
        while !seen.windows(wanted.len()).any(|window| window == wanted) {
            match tunnel.next_event().await.unwrap() {
                DesktopEvent::OpenUri(link) | DesktopEvent::GuestUri(link) => links.push(link),
                DesktopEvent::Bytes(bytes) => seen.extend_from_slice(&bytes),
                other => panic!("unexpected {other:?}"),
            }
        }
    })
    .await
    .unwrap();
    links
}

/// What the simulated session answers to the keyring password it was given first.
fn greeting(password: &[u8]) -> Vec<u8> {
    let digest: String = Sha256::digest(password)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("keyring {digest}\n").into_bytes()
}

async fn next_link(tunnel: &mut DesktopTunnel) -> String {
    tokio::time::timeout(WAIT, async {
        loop {
            match tunnel.next_event().await.unwrap() {
                DesktopEvent::OpenUri(link) | DesktopEvent::GuestUri(link) => return link,
                DesktopEvent::Bytes(_) => {}
                other => panic!("unexpected {other:?}"),
            }
        }
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn an_accounts_pages_open_in_google_chrome_inside_its_linux() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = account(&client, "Work").await;
    let mut events = client.subscribe(None).await.unwrap();
    let data = daemon.paths.data_dir();

    // No stream yet: the page waits and the app is asked, also for whoever starts later.
    let page = "https://example.com/one";
    assert_eq!(open(&client, id, Some(page)).await, BrowserState::Stopped);
    let event = next_event(&mut events, |event| {
        matches!(event, Event::DesktopWanted(_))
    })
    .await;
    assert_eq!(event, Event::DesktopWanted(chrome(id)));
    assert_eq!(wanted(&client).await, [chrome(id)]);
    eventually(|| async { !daemon.apps.requested().is_empty() }).await;

    // Google Chrome starts the account, gets the password of the account's keyring first, as
    // Claude Desktop does, and then what waited.
    let mut browser = desktop(&daemon, id, DesktopApp::Chrome).await;
    let password = daemon
        .secrets
        .desktop_keyring(&id.to_string())
        .unwrap()
        .expect("made for its first opening");
    let mut links = links_before(&mut browser, &greeting(&password)).await;
    if links.is_empty() {
        links.push(next_link(&mut browser).await);
    }
    assert_eq!(links, [page]);
    assert!(wanted(&client).await.is_empty());
    assert_eq!(
        cm_daemon::testing::chrome_launch(data, id).unwrap(),
        [
            "/usr/local/libexec/cm/cm-chrome-session",
            "--buttons",
            "hidden"
        ]
    );
    let busy = open_desktop_app(&daemon.options(), "Work", DesktopApp::Chrome)
        .await
        .err()
        .unwrap();
    assert_eq!(busy.code, ErrorCode::Busy);
    assert_eq!(busy.param("app"), Some("chrome"));

    // Claude Desktop runs beside it, under its own claim, with the same keyring.
    let mut claude = desktop(&daemon, id, DesktopApp::Claude).await;
    assert!(
        links_before(&mut claude, &greeting(&password))
            .await
            .is_empty()
    );

    // A running Google Chrome takes pages at once, the same one again too.
    let again = "http://localhost:3000/";
    open(&client, id, Some(again)).await;
    open(&client, id, Some(again)).await;
    assert_eq!(
        links_until(&mut browser, "marker-one").await,
        [again, again]
    );
    assert!(wanted(&client).await.is_empty());

    // Programs in Linux: web pages to Google Chrome, claude:// back to Claude Desktop, and
    // nothing else anywhere.
    for link in [
        "file:///etc/passwd",
        "mailto:someone@example.com",
        "javascript:alert(1)",
        "https://user:secret@example.com/",
        "claude://login/callback?code=one",
        "https://example.com/from-linux",
    ] {
        cm_daemon::testing::browse_from_linux(data, id, link).unwrap();
    }
    assert_eq!(
        links_until(&mut browser, "marker-two").await,
        ["https://example.com/from-linux"]
    );
    assert_eq!(
        links_until(&mut claude, "marker-three").await,
        ["claude://login/callback?code=one"]
    );

    // A loop there cannot flood the browser.
    for number in 0..20 {
        let link = format!("https://example.com/{number}");
        cm_daemon::testing::browse_from_linux(data, id, &link).unwrap();
    }
    assert_eq!(links_until(&mut browser, "marker-four").await.len(), 4);

    // This computer's browser has nothing to do with the account.
    let status = client
        .call::<method::BrowserStatusGet>(InstanceTarget {
            instance: "Work".into(),
        })
        .await
        .unwrap();
    assert_eq!(status.state, BrowserState::Stopped);
    let extension = client
        .call::<method::BrowserClaudeExtension>(InstanceTarget {
            instance: "Work".into(),
        })
        .await
        .unwrap();
    assert!(!extension.is_installed);
    let refused = cm_daemon::testing::browser_for_tools(data, id)
        .await
        .unwrap()
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::InvalidRequest);
    let refused = client
        .call::<method::McpSetEnabled>(SetMcpEnabled {
            server: DEVTOOLS.into(),
            instance: "Work".into(),
            enabled: true,
        })
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::NotFound);
    let servers = client.call::<method::McpList>(()).await.unwrap().servers;
    assert!(servers.iter().all(|server| server.id != DEVTOOLS));

    browser.control().close().await.unwrap();
    claude.control().close().await.unwrap();
}

#[tokio::test]
async fn a_page_waiting_for_google_chrome_goes_when_the_account_stops() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = account(&client, "Work").await;
    set_up(&client, id).await;
    open(&client, id, None).await;
    assert_eq!(wanted(&client).await, [chrome(id)]);
    client
        .call::<method::InstanceStop>(StopInstance {
            instance: "Work".into(),
            force: false,
        })
        .await
        .unwrap();
    assert!(wanted(&client).await.is_empty());
}

#[tokio::test]
async fn a_sign_in_from_a_terminal_keeps_claude_codes_redirect_and_opens_in_linux() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = account(&client, "Work").await;
    let data = daemon.paths.data_dir();
    let mut events = client.subscribe(None).await.unwrap();

    assert_eq!(
        cm_daemon::testing::open_from_terminal(data, id, SIGN_IN),
        Some(true)
    );
    let Event::LoginRequested(request) = next_event(&mut events, |event| {
        matches!(event, Event::LoginRequested(_))
    })
    .await
    else {
        unreachable!()
    };
    assert_eq!(request.url, SIGN_IN, "its listener is inside Linux");
    // Shown there, so there is nothing left to hand on.
    let Event::LoginFinished(finished) = next_event(&mut events, |event| {
        matches!(event, Event::LoginFinished(_))
    })
    .await
    else {
        unreachable!()
    };
    assert_eq!(finished.request_id, request.request_id);
    assert_eq!(finished.outcome, LoginOutcome::Dismissed);

    // Any other page a program asks for is no sign-in.
    let page = "http://example.com/docs";
    assert_eq!(
        cm_daemon::testing::open_from_terminal(data, id, page),
        Some(false)
    );
    // Only Linux asked: the app offers Chrome rather than opening it by itself.
    eventually(|| async { wanted(&client).await == [chrome_for_linux(id)] }).await;
    assert!(
        client
            .call::<method::SystemSnapshot>(())
            .await
            .unwrap()
            .logins
            .is_empty()
    );
    tokio::time::sleep(Duration::from_millis(100)).await;
    let mut browser = desktop(&daemon, id, DesktopApp::Chrome).await;
    assert_eq!(links_until(&mut browser, "marker").await, [SIGN_IN, page]);
    // Any program in Linux may ask for a sign-in: its page never takes the focus, so Linux
    // cannot pull the keyboard to itself.
    assert_eq!(
        cm_daemon::testing::open_from_terminal(data, id, SIGN_IN),
        Some(true)
    );
    assert!(matches!(
        next_page(&mut browser).await,
        DesktopEvent::GuestUri(_)
    ));
    browser.control().close().await.unwrap();
}

/// A page the person asked for may take the focus; one a program in Linux asked for may not.
#[tokio::test]
async fn pages_say_who_asked_for_them_and_linux_cannot_flood_sign_ins() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = account(&client, "Work").await;
    let data = daemon.paths.data_dir();
    let mut browser = desktop(&daemon, id, DesktopApp::Chrome).await;

    open(&client, id, Some("https://example.com/person")).await;
    assert!(matches!(
        next_page(&mut browser).await,
        DesktopEvent::OpenUri(_)
    ));
    cm_daemon::testing::browse_from_linux(data, id, "https://example.com/linux").unwrap();
    assert!(matches!(
        next_page(&mut browser).await,
        DesktopEvent::GuestUri(_)
    ));

    // Only an authorization page is a sign-in; the rest of those sites are ordinary pages.
    assert_eq!(
        cm_daemon::testing::open_from_terminal(data, id, "https://claude.ai/new"),
        Some(false)
    );
    assert!(matches!(
        next_page(&mut browser).await,
        DesktopEvent::GuestUri(_)
    ));
    let accepted = (0..20)
        .filter(|number| {
            let url = format!("{SIGN_IN}&n={number}");
            cm_daemon::testing::open_from_terminal(data, id, &url) == Some(true)
        })
        .count();
    assert_eq!(accepted, 5);
    browser.control().close().await.unwrap();
}

/// Without Google Chrome in Linux the sign-in link is the one with a code, and it stays.
#[tokio::test]
async fn a_sign_in_without_google_chrome_keeps_a_link_with_a_code() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = account(&client, "Work").await;
    let data = daemon.paths.data_dir();
    let mut events = client.subscribe(None).await.unwrap();

    assert_eq!(
        cm_daemon::testing::open_from_terminal_without_chrome(data, id, SIGN_IN),
        Some(true)
    );
    // The page is still shown in Linux, where opening Chrome installs it.
    eventually(|| async { wanted(&client).await == [chrome_for_linux(id)] }).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let logins = client
        .call::<method::SystemSnapshot>(())
        .await
        .unwrap()
        .logins;
    assert_eq!(logins.len(), 1);
    assert!(
        logins[0].url.contains("platform.claude.com"),
        "{}",
        logins[0].url
    );
    next_event(&mut events, |event| {
        matches!(event, Event::LoginRequested(_))
    })
    .await;
}

async fn next_page(tunnel: &mut DesktopTunnel) -> DesktopEvent {
    tokio::time::timeout(WAIT, async {
        loop {
            match tunnel.next_event().await.unwrap() {
                DesktopEvent::Bytes(_) => {}
                other => return other,
            }
        }
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn where_the_host_browser_is_kept_links_are_handled_as_before() {
    let daemon = TestDaemon::start_with_host_browser().await;
    let client = daemon.client().await;
    let id = account(&client, "Home").await;
    let data = daemon.paths.data_dir();
    let mut claude = desktop(&daemon, id, DesktopApp::Claude).await;
    for link in ["https://example.com/", "claude://login/callback?code=guest"] {
        cm_daemon::testing::browse_from_linux(data, id, link).unwrap();
    }
    assert_eq!(
        cm_daemon::testing::open_from_terminal(data, id, "https://example.com/"),
        Some(false)
    );
    assert!(links_until(&mut claude, "marker").await.is_empty());
    assert!(wanted(&client).await.is_empty());

    let mut events = client.subscribe(None).await.unwrap();
    assert_eq!(
        cm_daemon::testing::open_from_terminal(data, id, SIGN_IN),
        Some(true)
    );
    let Event::LoginRequested(request) = next_event(&mut events, |event| {
        matches!(event, Event::LoginRequested(_))
    })
    .await
    else {
        unreachable!()
    };
    assert!(
        request.url.contains("platform.claude.com"),
        "{}",
        request.url
    );
    assert!(wanted(&client).await.is_empty());
    claude.control().close().await.unwrap();
}

#[tokio::test]
async fn a_linux_set_up_before_gets_google_chrome_at_its_next_start() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = account(&client, "Work").await;
    let data = daemon.paths.data_dir();
    cm_daemon::testing::break_chrome(data, id, true).unwrap();
    set_up(&client, id).await;
    assert_eq!(cm_daemon::testing::has_chrome(data, id), Some(false));
    client
        .call::<method::InstanceStop>(StopInstance {
            instance: "Work".into(),
            force: false,
        })
        .await
        .unwrap();
    cm_daemon::testing::break_chrome(data, id, false).unwrap();
    set_up(&client, id).await;
    assert_eq!(cm_daemon::testing::has_chrome(data, id), Some(true));
}

#[tokio::test]
async fn opening_google_chrome_installs_one_an_account_misses() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let id = account(&client, "Work").await;
    let data = daemon.paths.data_dir();
    cm_daemon::testing::break_chrome(data, id, true).unwrap();
    // A failed installation holds nothing else back.
    set_up(&client, id).await;
    assert_eq!(cm_daemon::testing::has_chrome(data, id), Some(false));

    // Opening it says why it is not there, and the page asked for meanwhile is kept.
    open(&client, id, Some("https://example.com/kept")).await;
    let mut tunnel = open_desktop_app(&daemon.options(), "Work", DesktopApp::Chrome)
        .await
        .unwrap();
    let error = tokio::time::timeout(WAIT, async {
        loop {
            match tunnel.next_event().await.unwrap() {
                DesktopEvent::Failed(error) => return error,
                DesktopEvent::Progress(_) | DesktopEvent::Installing(_) => {}
                other => panic!("{other:?}"),
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(error.code, ErrorCode::DesktopInstallFailed);
    assert_eq!(error.param("app"), Some("chrome"));
    assert!(
        wanted(&client).await.is_empty(),
        "not asked for again by itself"
    );

    cm_daemon::testing::break_chrome(data, id, false).unwrap();
    drop(tunnel);
    let mut browser = desktop(&daemon, id, DesktopApp::Chrome).await;
    assert_eq!(next_link(&mut browser).await, "https://example.com/kept");
    assert_eq!(cm_daemon::testing::has_chrome(data, id), Some(true));
    browser.control().close().await.unwrap();
}
