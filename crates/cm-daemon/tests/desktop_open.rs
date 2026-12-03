//! `desktop.open` with the simulated runtime: the account starts, Claude Desktop "installs" the
//! first time, and the session is a stand-in that takes the keyring password from its first
//! line, answers with that line's sha256, then echoes every byte. Real Linux runs are manual
//! (docs/claude-desktop.md).
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use bytes::Bytes;
use cm_client::{DesktopEvent, DesktopTunnel, open_desktop_app};
use cm_platform::SecretStore;
use cm_proto::{
    DeleteInstance, DesktopApp, ErrorCode, ExitStatus, RESET_CONFIRMATION, ResetParams, method,
};
use common::{TestDaemon, WAIT, eventually, ready_instance};
use sha2::{Digest, Sha256};

/// What a tunnel said up to `Ready`.
#[derive(Debug, Default)]
struct Opening {
    phases: usize,
    installing: Vec<(u64, Option<u64>)>,
}

async fn until_ready(tunnel: &mut DesktopTunnel) -> Opening {
    let mut opening = Opening::default();
    tokio::time::timeout(WAIT, async {
        loop {
            match tunnel.next_event().await.unwrap() {
                DesktopEvent::Progress(_) => opening.phases += 1,
                DesktopEvent::Installing(progress) => {
                    opening.installing.push((progress.received, progress.total));
                }
                DesktopEvent::Ready => return,
                DesktopEvent::Bytes(bytes) => assert!(bytes.is_empty(), "bytes before ready"),
                other => panic!("Claude Desktop did not open: {other:?}"),
            }
        }
    })
    .await
    .unwrap();
    opening
}

/// Reads output until it holds `wanted`.
async fn read_until(tunnel: &mut DesktopTunnel, wanted: &[u8]) -> Vec<u8> {
    let mut seen = Vec::new();
    tokio::time::timeout(WAIT, async {
        while !seen.windows(wanted.len()).any(|window| window == wanted) {
            match tunnel.next_event().await.unwrap() {
                DesktopEvent::Bytes(bytes) => seen.extend_from_slice(&bytes),
                other => panic!("unexpected {other:?} after {seen:?}"),
            }
        }
    })
    .await
    .unwrap();
    seen
}

/// Reads exactly `count` bytes of output.
async fn read_count(tunnel: &mut DesktopTunnel, count: usize) -> Vec<u8> {
    let mut seen = Vec::with_capacity(count);
    tokio::time::timeout(WAIT, async {
        while seen.len() < count {
            match tunnel.next_event().await.unwrap() {
                DesktopEvent::Bytes(bytes) => {
                    assert!(bytes.len() <= 32 * 1024, "frames of at most 32 KiB");
                    seen.extend_from_slice(&bytes);
                }
                other => panic!("unexpected {other:?} after {} bytes", seen.len()),
            }
        }
    })
    .await
    .unwrap();
    seen
}

fn greeting(password: &[u8]) -> Vec<u8> {
    let digest: String = Sha256::digest(password)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("keyring {digest}\n").into_bytes()
}

async fn closed(tunnel: &mut DesktopTunnel) {
    tokio::time::timeout(WAIT, async {
        while let Some(event) = tunnel.next_event().await {
            if matches!(event, DesktopEvent::Exit(_) | DesktopEvent::Failed(_)) {
                return;
            }
        }
    })
    .await
    .unwrap();
}

/// Opens it again once the daemon has let go of the previous one.
async fn reopen(daemon: &TestDaemon) -> DesktopTunnel {
    let deadline = tokio::time::Instant::now() + WAIT;
    loop {
        match open_desktop_app(&daemon.options(), "Work", DesktopApp::Claude).await {
            Ok(tunnel) => return tunnel,
            Err(error) if error.code == ErrorCode::Busy => {
                assert!(tokio::time::Instant::now() < deadline, "still open");
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            Err(error) => panic!("{error}"),
        }
    }
}

#[tokio::test]
async fn opens_claude_desktop_after_starting_the_account_and_installing_it() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let account = ready_instance(&client, "Work").await;

    let mut tunnel = open_desktop_app(&daemon.options(), "Work", DesktopApp::Claude)
        .await
        .unwrap();
    let opening = until_ready(&mut tunnel).await;
    assert!(opening.phases > 0, "the account started first: {opening:?}");
    let last = *opening.installing.last().unwrap();
    assert_eq!(last, (184_000_000, Some(184_000_000)), "{opening:?}");

    // One password per account, kept in this computer's keychain and given as the first line.
    let password = daemon
        .secrets
        .desktop_keyring(&account.instance.id.to_string())
        .unwrap()
        .unwrap();
    assert_eq!(password.len(), 64);
    assert!(password.iter().all(u8::is_ascii_hexdigit));
    read_until(&mut tunnel, &greeting(&password)).await;

    // The bytes go through unchanged both ways, also many at once.
    let message: Vec<u8> = (0..200_000_u32).map(|index| (index % 251) as u8).collect();
    tunnel
        .control()
        .send_input(Bytes::from(message.clone()))
        .await
        .unwrap();
    let echoed = read_count(&mut tunnel, message.len()).await;
    assert!(echoed == message, "every byte in order");

    // A second window asking meanwhile is told it is open.
    let busy = open_desktop_app(&daemon.options(), "Work", DesktopApp::Claude)
        .await
        .err()
        .unwrap();
    assert_eq!(busy.code, ErrorCode::Busy);

    // End of input ends the session; Linux's own end is the last word.
    tunnel.control().eof().await.unwrap();
    let ended = tokio::time::timeout(WAIT, async {
        loop {
            match tunnel.next_event().await.unwrap() {
                DesktopEvent::Exit(status) => return status,
                DesktopEvent::Bytes(_) => {}
                other => panic!("{other:?}"),
            }
        }
    })
    .await
    .unwrap();
    assert_eq!(ended, ExitStatus::Code(0));

    // Installed now, with the same password.
    let mut again = reopen(&daemon).await;
    let opening = until_ready(&mut again).await;
    assert!(opening.installing.is_empty(), "{opening:?}");
    read_until(&mut again, &greeting(&password)).await;
    again.control().close().await.unwrap();
}

#[tokio::test]
async fn closing_the_window_frees_the_account_and_deleting_it_forgets_the_password() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let account = ready_instance(&client, "Work").await;
    let mut tunnel = open_desktop_app(&daemon.options(), "Work", DesktopApp::Claude)
        .await
        .unwrap();
    until_ready(&mut tunnel).await;
    tunnel.control().close().await.unwrap();
    drop(tunnel);
    let mut again = reopen(&daemon).await;
    until_ready(&mut again).await;
    again.control().close().await.unwrap();
    closed(&mut again).await;

    let stored = |daemon: &TestDaemon| {
        daemon
            .secrets
            .desktop_keyring(&account.instance.id.to_string())
            .unwrap()
            .is_some()
    };
    assert!(stored(&daemon));
    reopen(&daemon).await.control().close().await.unwrap();
    client
        .call::<method::InstanceDelete>(DeleteInstance {
            id: account.instance.id,
            confirm: "claude1".into(),
            delete_proxy: false,
        })
        .await
        .unwrap();
    let secrets = std::sync::Arc::clone(&daemon.secrets);
    eventually(|| {
        let gone = secrets
            .desktop_keyring(&account.instance.id.to_string())
            .unwrap()
            .is_none();
        async move { gone }
    })
    .await;
}

#[tokio::test]
async fn removing_all_data_forgets_every_keyring_password() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let account = ready_instance(&client, "Work").await;
    let mut tunnel = open_desktop_app(&daemon.options(), "Work", DesktopApp::Claude)
        .await
        .unwrap();
    until_ready(&mut tunnel).await;
    tunnel.control().close().await.unwrap();
    closed(&mut tunnel).await;
    let key = account.instance.id.to_string();
    assert!(daemon.secrets.desktop_keyring(&key).unwrap().is_some());
    client
        .call::<method::SystemReset>(ResetParams {
            confirm: RESET_CONFIRMATION.into(),
        })
        .await
        .unwrap();
    assert!(daemon.secrets.desktop_keyring(&key).unwrap().is_none());
}

/// A display program that hangs takes no input; closing the window still ends its session at
/// once, and the account's one Claude Desktop is free again.
#[tokio::test]
async fn closing_ends_the_session_even_when_linux_takes_no_input() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    ready_instance(&client, "Work").await;
    let mut tunnel = open_desktop_app(&daemon.options(), "Work", DesktopApp::Claude)
        .await
        .unwrap();
    until_ready(&mut tunnel).await;
    let control = tunnel.control();
    tokio::time::timeout(WAIT, async {
        control
            .send_input(Bytes::from_static(b"stand-in: stop reading\n"))
            .await
            .unwrap();
        // Far more than the queues toward Linux hold.
        for _ in 0..500 {
            control
                .send_input(Bytes::from_static(&[0; 1024]))
                .await
                .unwrap();
        }
    })
    .await
    .expect("the daemon keeps reading what the client sends");
    let started = tokio::time::Instant::now();
    control.close().await.unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        while let Some(event) = tunnel.next_event().await {
            if matches!(event, DesktopEvent::Exit(_) | DesktopEvent::Failed(_)) {
                return;
            }
        }
    })
    .await
    .expect("closing ends the stream at once");
    assert!(started.elapsed() < std::time::Duration::from_secs(3));
    let mut again = reopen(&daemon).await;
    until_ready(&mut again).await;
    again.control().close().await.unwrap();
}

/// Waits for the next sign-in link, skipping output; `marker` in the output means none came.
async fn next_link(tunnel: &mut DesktopTunnel, marker: &[u8]) -> Option<String> {
    let mut seen = Vec::new();
    tokio::time::timeout(WAIT, async {
        loop {
            match tunnel.next_event().await.unwrap() {
                DesktopEvent::OpenUri(link) => return Some(link),
                DesktopEvent::Bytes(bytes) => {
                    seen.extend_from_slice(&bytes);
                    if !marker.is_empty()
                        && seen.windows(marker.len()).any(|window| window == marker)
                    {
                        return None;
                    }
                }
                other => panic!("unexpected {other:?}"),
            }
        }
    })
    .await
    .unwrap()
}

/// The account browser's sign-in links go to that account's Claude Desktop alone, only
/// `claude://` ones, a few a minute.
#[tokio::test]
async fn sign_in_links_reach_only_their_accounts_claude_desktop() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let work = ready_instance(&client, "Work").await.instance.id;
    ready_instance(&client, "Other").await;
    let data = daemon.paths.data_dir();
    let hand = |link: &str| cm_daemon::testing::hand_desktop_link(data, work, link).unwrap();
    assert!(
        !hand("claude://login/callback?code=early"),
        "no stream to take it"
    );

    let mut desktop = open_desktop_app(&daemon.options(), "Work", DesktopApp::Claude)
        .await
        .unwrap();
    until_ready(&mut desktop).await;
    let mut other = open_desktop_app(&daemon.options(), "Other", DesktopApp::Claude)
        .await
        .unwrap();
    until_ready(&mut other).await;

    assert!(hand("claude://login/callback?code=one"));
    assert_eq!(
        next_link(&mut desktop, b"").await.as_deref(),
        Some("claude://login/callback?code=one")
    );
    // Not a claude:// link, and a repeat: neither reaches the app.
    assert!(!hand("https://claude.ai/login"));
    assert!(!hand("claude://login/callback?code=one"));
    assert!(hand("claude://login/callback?code=two"));
    assert_eq!(
        next_link(&mut desktop, b"").await.as_deref(),
        Some("claude://login/callback?code=two")
    );
    // Five a minute: three more of these eight.
    let taken = (0..8)
        .filter(|index| hand(&format!("claude://login/callback?code=burst{index}")))
        .count();
    assert_eq!(taken, 3);
    desktop
        .control()
        .send_input(Bytes::from_static(b"cm-marker"))
        .await
        .unwrap();
    let mut burst = Vec::new();
    while let Some(link) = next_link(&mut desktop, b"cm-marker").await {
        burst.push(link);
    }
    assert_eq!(burst.len(), 3, "{burst:?}");

    // The other account's Claude Desktop heard of none of it.
    other
        .control()
        .send_input(Bytes::from_static(b"cm-marker"))
        .await
        .unwrap();
    assert_eq!(next_link(&mut other, b"cm-marker").await, None);
    desktop.control().close().await.unwrap();
    other.control().close().await.unwrap();
}

#[tokio::test]
async fn google_chrome_is_refused_where_the_host_browser_is_kept() {
    let daemon = TestDaemon::start_with_host_browser().await;
    let client = daemon.client().await;
    ready_instance(&client, "Work").await;
    let error = open_desktop_app(&daemon.options(), "Work", DesktopApp::Chrome)
        .await
        .err()
        .unwrap();
    assert_eq!(error.code, ErrorCode::InvalidRequest);
}

#[tokio::test]
async fn an_unknown_account_is_refused_before_anything_starts() {
    let daemon = TestDaemon::start().await;
    let error = open_desktop_app(&daemon.options(), "Nobody", DesktopApp::Claude)
        .await
        .err()
        .unwrap();
    assert_eq!(error.code, ErrorCode::NotFound);
}
