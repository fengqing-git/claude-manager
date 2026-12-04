//! The team browser: staff turn it on for a person in the console, and every account's browser
//! becomes Google Chrome in its own Linux (`docs/browser.md`), with the simulated runtime and the
//! stand-in for the account server. It follows the switch while the daemon runs, goes with the
//! person who is signed in, and outlives a restart without the server.
#![cfg(all(feature = "fake", target_os = "macos"))]
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use cm_client::Client;
use cm_daemon::auth::fake::FakeAccountServer;
use cm_model::InstanceId;
use cm_platform::MemoryStore;
use cm_proto::{
    AuthState, BrowserState, DesktopApp, DesktopWanted, Event, GuestBrowserState, InstanceTarget,
    OpenBrowser, SetupState, StartInstance, method,
};
use common::membership::{self, EMAIL};
use common::{TestDaemon, eventually, next_event, ready_instance};
use tempfile::TempDir;

/// How often the daemon reads the profile alone here.
const PROFILE: Duration = Duration::from_millis(200);

struct Setup {
    server: FakeAccountServer,
    daemon: TestDaemon,
    client: Client,
}

async fn setup() -> Setup {
    let server = FakeAccountServer::start().await;
    server.create_user(EMAIL);
    let secrets = Arc::new(MemoryStore::new());
    let daemon =
        membership::following_team_browser(TempDir::new().unwrap(), secrets, &server, PROFILE)
            .await;
    let client = daemon.client().await;
    Setup {
        server,
        daemon,
        client,
    }
}

async fn is_guest(client: &Client) -> bool {
    client
        .call::<method::SystemSnapshot>(())
        .await
        .unwrap()
        .guest_browser
}

fn turned(is_active: bool) -> impl Fn(&Event) -> bool {
    move |event| matches!(event, Event::GuestBrowser(GuestBrowserState { is_active: now }) if *now == is_active)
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

async fn open(client: &Client, id: InstanceId) -> BrowserState {
    client
        .call::<method::BrowserOpen>(OpenBrowser {
            instance: id,
            url: Some("https://example.com/".into()),
        })
        .await
        .unwrap()
        .state
}

#[tokio::test]
async fn the_switch_turns_every_accounts_browser_while_they_run() {
    let Setup {
        server,
        daemon,
        client,
    } = setup().await;
    assert!(!is_guest(&client).await, "nobody is signed in");
    let status = membership::sign_in(&client, &server, EMAIL).await;
    assert_eq!(status.state, AuthState::SignedIn);
    let id = ready_instance(&client, "Work").await.instance.id;
    set_up(&client, id).await;
    assert!(!is_guest(&client).await, "off unless staff turn it on");
    // This computer's browser, which has no core in tests.
    assert_eq!(open(&client, id).await, BrowserState::Blocked);
    assert_eq!(
        cm_daemon::testing::has_chrome(daemon.paths.data_dir(), id),
        Some(false),
        "a Linux without the team browser gets no Chrome"
    );

    let mut events = client.subscribe(None).await.unwrap();
    server.set_team_browser(EMAIL, true);
    next_event(&mut events, turned(true)).await;
    assert!(is_guest(&client).await);
    // Chrome comes to the running Linux by itself.
    eventually(|| async {
        cm_daemon::testing::has_chrome(daemon.paths.data_dir(), id) == Some(true)
    })
    .await;
    // A page now waits for the account's Chrome.
    assert_eq!(open(&client, id).await, BrowserState::Stopped);
    next_event(&mut events, |event| {
        matches!(event, Event::DesktopWanted(DesktopWanted { instance, app: DesktopApp::Chrome, from_guest: false }) if *instance == id)
    })
    .await;

    server.set_team_browser(EMAIL, false);
    next_event(&mut events, turned(false)).await;
    assert!(!is_guest(&client).await);
    assert_eq!(open(&client, id).await, BrowserState::Blocked);
    assert_eq!(
        cm_daemon::testing::has_chrome(daemon.paths.data_dir(), id),
        Some(true),
        "Chrome stays in Linux"
    );

    // It goes with the person: signing out turns it off.
    server.set_team_browser(EMAIL, true);
    next_event(&mut events, turned(true)).await;
    client.call::<method::AuthLogout>(()).await.unwrap();
    next_event(&mut events, turned(false)).await;
    assert!(!is_guest(&client).await);
}

#[tokio::test]
async fn the_last_word_of_the_server_outlives_a_restart_without_it() {
    let Setup {
        server,
        daemon,
        client,
    } = setup().await;
    membership::sign_in(&client, &server, EMAIL).await;
    let mut events = client.subscribe(None).await.unwrap();
    server.set_team_browser(EMAIL, true);
    next_event(&mut events, turned(true)).await;
    drop(events);
    drop(client);
    let secrets = Arc::clone(&daemon.secrets);
    let dir = daemon.stop().await;

    server.set_unreachable(true);
    let daemon = membership::following_team_browser(dir, secrets, &server, PROFILE).await;
    let client = daemon.client().await;
    assert!(is_guest(&client).await, "as last heard, from the start");
    server.set_unreachable(false);
    server.set_team_browser(EMAIL, false);
    eventually(|| async { !is_guest(&client).await }).await;
}

#[tokio::test]
async fn another_person_signing_in_has_their_own_switch() {
    let Setup {
        server,
        daemon: _daemon,
        client,
    } = setup().await;
    server.create_user("other@example.com");
    server.set_team_browser(EMAIL, true);
    membership::sign_in(&client, &server, EMAIL).await;
    eventually(|| async { is_guest(&client).await }).await;
    client.call::<method::AuthLogout>(()).await.unwrap();
    eventually(|| async { !is_guest(&client).await }).await;
    membership::sign_in(&client, &server, "other@example.com").await;
    tokio::time::sleep(PROFILE * 3).await;
    assert!(!is_guest(&client).await, "the other person has none");
}
