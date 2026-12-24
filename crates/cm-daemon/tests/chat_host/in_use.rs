//! `conversations.inUse`: where a conversation is open, as a window asks before it takes one up.

use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

use cm_conversations::Registered;
use cm_daemon::testing::{open_in_linux, slow_to_say_in_linux};
use cm_daemon::{Endpoints, Options, RuntimeChoice};
use cm_proto::{
    ApiError, ChatHostRole, ChatHostTarget, ConversationTarget, ErrorCode, OpenConversation, method,
};
use serde_json::json;
use tempfile::TempDir;
use tokio::time::Instant;

use crate::common::{TestDaemon, fast_timing, ready_instance, test_shortcuts};
use crate::support::{Held, contains, output_until};

const SESSION: &str = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
/// The window waits 4 s for an answer; the rest is for a busy computer.
const WINDOW_WAITS: Duration = Duration::from_millis(4500);

/// As Claude Code says that it has [`SESSION`] open.
fn registration(pid: u32) -> serde_json::Value {
    json!({"pid": pid, "sessionId": SESSION, "status": "idle"})
}

fn registered(pid: u32) -> Registered {
    cm_conversations::registered(registration(pid).to_string().as_bytes()).unwrap()
}

/// On a daemon that looks for this computer's own Claude Code in the test's home.
async fn held() -> Held {
    let dir = TempDir::new().unwrap();
    let shortcuts = test_shortcuts(dir.path(), "/bin/zsh");
    let home = shortcuts.home.clone();
    let daemon = TestDaemon::launch_with(dir, move |paths, secrets, open_app| Options {
        paths: paths.clone(),
        runtime: RuntimeChoice::Fake,
        secrets,
        home,
        timing: fast_timing(),
        shortcuts,
        endpoints: Endpoints::unchecked(),
        open_app,
    })
    .await;
    Held::on(daemon, None).await
}

async fn ask(held: &Held) -> Result<Vec<OpenConversation>, ApiError> {
    let target = ConversationTarget {
        session: SESSION.into(),
    };
    held.client.call::<method::ConversationsInUse>(target).await
}

async fn places(held: &Held) -> Vec<OpenConversation> {
    ask(held).await.unwrap()
}

#[tokio::test]
async fn a_slow_account_does_not_keep_what_is_known_from_the_window() {
    let held = held().await;
    let data = held.daemon.paths.data_dir();
    let slow = ready_instance(&held.client, "Home").await.instance.id;
    slow_to_say_in_linux(data, slow, Duration::from_secs(60)).unwrap();
    open_in_linux(data, held.instance, vec![registered(7)]).unwrap();
    let sessions = held.daemon.home().join(".claude").join("sessions");
    std::fs::create_dir_all(&sessions).unwrap();
    let here = registration(std::process::id()).to_string();
    std::fs::write(sessions.join("1.json"), here).unwrap();

    let asked = Instant::now();
    let open = places(&held).await;
    assert!(asked.elapsed() < WINDOW_WAITS, "{:?}", asked.elapsed());
    let open: Vec<_> = open.iter().map(|place| place.instance).collect();
    assert_eq!(open, [None, Some(held.instance)], "this computer's too");
    held.stop().await;
}

#[tokio::test]
async fn a_place_that_cannot_say_is_not_taken_for_one_without_the_conversation() {
    let held = held().await;
    let data = held.daemon.paths.data_dir();
    let slow = ready_instance(&held.client, "Home").await.instance.id;
    assert!(places(&held).await.is_empty(), "open nowhere, all said");

    slow_to_say_in_linux(data, slow, Duration::from_secs(60)).unwrap();
    let asked = Instant::now();
    let unsure = ask(&held).await.unwrap_err();
    assert!(asked.elapsed() < WINDOW_WAITS, "{:?}", asked.elapsed());
    assert_eq!(unsure.code, ErrorCode::GuestUnreachable);
    assert_eq!(unsure.param("place"), Some("account"));

    slow_to_say_in_linux(data, slow, Duration::ZERO).unwrap();
    let sessions = held.daemon.home().join(".claude").join("sessions");
    std::fs::create_dir_all(&sessions).unwrap();
    let readable = |mode| {
        std::fs::set_permissions(&sessions, std::fs::Permissions::from_mode(mode)).unwrap();
    };
    readable(0o000);
    let unsure = ask(&held).await;
    readable(0o700);
    assert_eq!(unsure.unwrap_err().param("place"), Some("thisComputer"));
    assert!(places(&held).await.is_empty(), "it says so again");
    held.stop().await;
}

#[tokio::test]
async fn a_conversation_whose_tab_closed_a_moment_ago_is_not_in_use() {
    let held = held().await;
    let data = held.daemon.paths.data_dir();
    // Takes a while to go once its terminal does, as Claude Code does.
    held.play_claude("trap 'sleep 0.8; exit 0' HUP\necho up\nwhile :; do sleep 0.05; done");
    let host = held.create().await;
    let mut claude = held
        .start_role(&host.id, ChatHostRole::Terminal, held.resuming(SESSION))
        .await;
    output_until(&mut claude, |bytes| contains(bytes, "up")).await;
    open_in_linux(data, held.instance, vec![registered(7)]).unwrap();
    assert_eq!(places(&held).await.len(), 1, "it runs there");

    held.client
        .call::<method::ChatHostEnd>(ChatHostTarget {
            host: host.id.clone(),
        })
        .await
        .unwrap();
    let (open, ()) = tokio::join!(places(&held), async {
        // It says so as it goes.
        tokio::time::sleep(Duration::from_millis(400)).await;
        open_in_linux(data, held.instance, Vec::new()).unwrap();
    });
    assert!(open.is_empty(), "{open:?}");
    held.stop().await;
}
