//! An account's Claude Desktop, which the test plays: its stream to the app, the links it is
//! handed, and the Claude Code it starts on a conversation.

use std::time::Duration;

use cm_client::{Client, ConnectOptions, DesktopEvent, DesktopTunnel, open_desktop_app};
use cm_conversations::Registered;
use cm_daemon::testing::is_claude_desktop_running;
use cm_model::InstanceId;
use cm_proto::{ApiError, ClientKind, ContinueInDesktop, DesktopAnswer, DesktopApp, method};
use serde_json::json;

use crate::common::{TestDaemon, eventually};

const WAIT: Duration = Duration::from_secs(20);

/// Opens it in `account`, whose Linux runs.
pub async fn open(daemon: &TestDaemon, account: &str, instance: InstanceId) -> DesktopTunnel {
    let options = ConnectOptions::existing(ClientKind::Gui, daemon.paths.socket());
    let mut app = open_desktop_app(&options, account, DesktopApp::Claude)
        .await
        .unwrap();
    let ready = async {
        loop {
            match app.next_event().await.unwrap() {
                DesktopEvent::Ready => return,
                DesktopEvent::Exit(_) | DesktopEvent::Failed(_) => panic!("it did not open"),
                _ => {}
            }
        }
    };
    tokio::time::timeout(WAIT, ready).await.unwrap();
    let data = daemon.paths.data_dir();
    eventually(|| async { is_claude_desktop_running(data, instance).unwrap() }).await;
    app
}

/// What the person asks for with 「在桌面版繼續」.
pub async fn hand(
    app: &Client,
    account: &str,
    session: &str,
    stop: bool,
) -> Result<DesktopAnswer, ApiError> {
    let params = ContinueInDesktop {
        instance: account.into(),
        session: session.into(),
        stop,
    };
    let handed = app
        .call::<method::ConversationsContinueInDesktop>(params)
        .await?;
    Ok(handed.answer)
}

/// The next link it is handed, as the person's own.
pub async fn next_link(app: &mut DesktopTunnel) -> String {
    let link = async {
        loop {
            match app.next_event().await.unwrap() {
                DesktopEvent::OpenUri(link) => return link,
                DesktopEvent::Bytes(_) => {}
                other => panic!("no link of the person's: {other:?}"),
            }
        }
    };
    tokio::time::timeout(WAIT, link).await.unwrap()
}

/// As Claude Code writes it, and the account's helper marks Claude Desktop's own.
pub fn registered(pid: u32, session: &str, status: &str, is_desktops: bool) -> Registered {
    let line = json!({
        "pid": pid, "sessionId": session, "status": status, "cmDesktop": is_desktops,
    });
    cm_conversations::registered(line.to_string().as_bytes()).unwrap()
}
