//! The link the official sign-in page returns to Claude Desktop with, every log line captured:
//! the code for one use behind its `?` or `#` reaches Claude Desktop and is left nowhere else, not
//! in the log, a file, what clients are told, or an error. A file of its own, because the log
//! subscriber is process-wide.
#![cfg(all(feature = "fake", target_os = "macos"))]
#![allow(clippy::unwrap_used)]

mod common;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use cm_client::{Client, ConnectOptions, DesktopEvent, EventStream, open_desktop_app};
use cm_daemon::testing::{browse_from_linux, sign_ins};
use cm_instance::SignIns;
use cm_proto::{
    AuthorizeEngine, ClaudeEngine, ClientKind, DeclineEngineOffer, DesktopApp, Event,
    StartInstance, method,
};
use common::{TestDaemon, ready_instance};

const CODE: &str = "ONE-TIME-SECRET";
const PATIENCE: Duration = Duration::from_secs(30);
/// More than what the test writes itself, less than a disk.
const LARGE: u64 = 64 * 1024 * 1024;

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Notes what clients are told until it `is_last`.
async fn listen(
    events: &mut EventStream,
    told: &mut Vec<String>,
    is_last: impl Fn(&Event) -> bool,
) {
    let listening = async {
        loop {
            let event = events.next_event().await.unwrap();
            told.push(serde_json::to_string(&event).unwrap());
            if is_last(&event) {
                return;
            }
        }
    };
    tokio::time::timeout(PATIENCE, listening).await.unwrap();
}

/// The files under `dir`, and those of them the code is in.
fn search(dir: &Path, all: &mut Vec<PathBuf>, with_code: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let found = std::fs::symlink_metadata(&path).unwrap();
        if found.is_dir() {
            search(&path, all, with_code);
        } else if found.is_file() && found.len() < LARGE {
            let bytes = std::fs::read(&path).unwrap();
            if bytes
                .windows(CODE.len())
                .any(|part| part == CODE.as_bytes())
            {
                with_code.push(path.clone());
            }
            all.push(path);
        }
    }
}

#[tokio::test]
async fn the_code_a_sign_in_returns_with_is_left_nowhere() {
    let captured = Captured::default();
    let writer = captured.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_env_filter("cm_daemon=trace,cm_client=trace,cm_store=trace,cm_instance=trace")
        .with_writer(move || writer.clone())
        .with_ansi(false)
        .finish();
    tracing::subscriber::set_global_default(subscriber).unwrap();

    let daemon = TestDaemon::start().await;
    let window = ConnectOptions::existing(ClientKind::Gui, daemon.paths.socket());
    let client = Client::connect(&window).await.unwrap();
    let mut events = client.subscribe(None).await.unwrap();
    let mut told = Vec::new();
    let id = ready_instance(&client, "Work").await.instance.id;
    client
        .call::<method::InstanceStart>(StartInstance {
            instance: id.to_string(),
            wait: true,
        })
        .await
        .unwrap();
    sign_ins(daemon.paths.data_dir(), id, SignIns::default()).unwrap();
    let returns = |place: &str| {
        let link = format!("{place}{CODE}");
        browse_from_linux(daemon.paths.data_dir(), id, &link).unwrap();
    };

    // Nobody is there to take it.
    returns("claude://login/google-auth?code=");
    let options = daemon.options();
    let mut desktop = open_desktop_app(&options, &id.to_string(), DesktopApp::Claude)
        .await
        .unwrap();
    let taken = async {
        loop {
            match desktop.next_event().await.unwrap() {
                DesktopEvent::Ready => {
                    for place in [
                        "claude://login/google-auth?state=one&code=",
                        "claude://claude.ai/magic-link#",
                        "claude://claude.ai/sso-callback?code=",
                        // Not from the sign-in page, and no link at all.
                        "claude://login/callback?code=",
                        "claude:// login?code=",
                    ] {
                        returns(place);
                    }
                    // More than Linux may ask for at once.
                    for number in 0..5 {
                        returns(&format!("claude://claude.ai/new?{number}="));
                    }
                }
                DesktopEvent::GuestUri(link) => return link,
                ended @ (DesktopEvent::Exit(_) | DesktopEvent::Failed(_)) => {
                    panic!("Claude Desktop did not stay open: {ended:?}")
                }
                _ => {}
            }
        }
    };
    let link = tokio::time::timeout(PATIENCE, taken).await.unwrap();
    assert!(link.ends_with(CODE), "Claude Desktop signs in with it");

    listen(
        &mut events,
        &mut told,
        |event| matches!(event, Event::EngineOffer(changed) if changed.offer.is_some()),
    )
    .await;
    let snapshot = client.call::<method::SystemSnapshot>(()).await.unwrap();
    assert_eq!(snapshot.engine_offers.len(), 1);
    told.push(serde_json::to_string(&snapshot).unwrap());
    // Fails: there is no Claude Code in this Linux.
    client
        .call::<method::EngineAuthorize>(AuthorizeEngine {
            instance: id.to_string(),
            engine: ClaudeEngine::Cli,
            is_sso: false,
        })
        .await
        .unwrap();
    listen(
        &mut events,
        &mut told,
        |event| matches!(event, Event::EngineAuthorization(under_way) if under_way.state.is_over()),
    )
    .await;
    client
        .call::<method::EngineDeclineOffer>(DeclineEngineOffer {
            instance: id.to_string(),
            email: None,
        })
        .await
        .unwrap();
    drop(desktop);
    let dir = daemon.stop().await;

    let logs = String::from_utf8_lossy(&captured.0.lock().unwrap()).into_owned();
    for line in [
        "no Claude Desktop took a link from Linux",
        "the sign-in page returned to Claude Desktop",
        "ignored a link from Linux that is neither a web page nor Claude's",
        "ignored a link from Linux: too many at once",
        "what is asked about Claude Desktop's sign-in changed",
    ] {
        assert!(logs.contains(line), "no {line:?} in\n{logs}");
    }
    assert!(!logs.contains(CODE), "the log shows the code:\n{logs}");
    for line in told {
        assert!(!line.contains(CODE), "clients are told the code: {line}");
    }
    let (mut all, mut with_code) = (Vec::new(), Vec::new());
    search(dir.path(), &mut all, &mut with_code);
    assert!(
        all.iter()
            .any(|path| path.extension().is_some_and(|kind| kind == "db")),
        "no database in {all:?}"
    );
    assert!(with_code.is_empty(), "the code is in {with_code:?}");
}
