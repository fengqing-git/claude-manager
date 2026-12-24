//! A conversation goes on in the account's Claude Desktop (`conversations.continueInDesktop`,
//! docs/claude-desktop.md 在桌面版繼續) while the daemon's own runner has it: its programs are
//! gone before Claude Desktop hears of it, and none of them comes back.

use std::time::Duration;

use cm_daemon::testing::{RebuildTiming, open_in_linux};
use cm_proto::chat::ChatCommandResult;
use cm_proto::{
    ChatHostEndedBy, ChatHostState, ChatRecoveryCause, ChatRecoveryState, DesktopAnswer, ErrorCode,
};
use serde_json::json;

use crate::claude_desktop::{self, hand, next_link, registered};
use crate::recovery_support::{QUICK, host_of, running, send, until_recovery};
use crate::served::Served;
use crate::stop_served::{is_left, pid_in};
use crate::support::{SESSION, file_until};

/// Less than a conversation gets to end, and than a rebuild waits here.
const AT_ONCE: Duration = Duration::from_secs(12);

/// Hands `SESSION` over to Claude Desktop, which starts a Claude Code on it, and says how its
/// host ended. `check` runs as Claude Desktop gets the link.
async fn hand_over(served: &Served, host: &str, check: impl Fn()) -> ChatHostState {
    let instance = host_of(served, host).await.instance;
    let mut desktop = claude_desktop::open(&served.run.daemon, "Work", instance).await;
    let taking = async {
        next_link(&mut desktop).await;
        check();
        let theirs = registered(11, SESSION, "idle", true);
        open_in_linux(served.run.daemon.paths.data_dir(), instance, vec![theirs]).unwrap();
    };
    let handing = async { tokio::join!(hand(&served.app, "Work", SESSION, false), taking) };
    let (answer, ()) = tokio::time::timeout(AT_ONCE, handing)
        .await
        .expect("it is not waited for");
    assert_eq!(answer.unwrap(), DesktopAnswer::Opened);
    host_of(served, host).await.state
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn its_programs_are_gone_before_claude_desktop_gets_it_and_stay_gone() {
    let served = Served::start().await;
    served.rebuild_within(QUICK);
    let running = running(&served, 1).await;
    let programs = [
        pid_in(&served.run.ctl_file("claude-1.pid")),
        pid_in(&served.run.bridge(&running.host).join("pid")),
    ];
    let state = hand_over(&served, &running.host, || {
        for program in programs {
            assert!(!is_left(program), "two never write one record");
        }
    })
    .await;
    assert_eq!(
        state,
        ChatHostState::Ended {
            ended_by: ChatHostEndedBy::ClaudeDesktop
        }
    );
    tokio::time::sleep(QUICK.first_delay * 4).await;
    assert!(!served.run.ctl_file("claude-2.args").exists(), "no rebuild");
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_that_waits_to_be_rebuilt_is_not_waited_for() {
    let served = Served::start().await;
    served.rebuild_within(RebuildTiming {
        first_delay: Duration::from_secs(60),
        ..QUICK
    });
    let running = running(&served, 1).await;
    std::fs::write(served.run.ctl_file("claude-1.kill"), "").unwrap();
    until_recovery(
        &served,
        &running.host,
        ChatRecoveryState::Rebuilding,
        ChatRecoveryCause::ClaudeEnded,
    )
    .await;
    let state = hand_over(&served, &running.host, || {}).await;
    assert_eq!(
        state,
        ChatHostState::Ended {
            ended_by: ChatHostEndedBy::ClaudeDesktop
        }
    );
    assert_eq!(host_of(&served, &running.host).await.recovery, None);
    assert!(!served.run.ctl_file("claude-2.args").exists());
    served.stop().await;
}

/// What the person said as it started goes in once its `claude` got going: they are asked before
/// it stays behind.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_that_starts_with_a_message_waiting_is_asked_about_first() {
    let served = Served::start().await;
    let resume = json!({"resume": {"session": SESSION, "isFork": false}});
    let (host, started) = served.start_chat(resume).await;
    // Its `claude` is there and says no `hello`.
    file_until(&served.run.ctl_file("claude-1.args"), |bytes| {
        !bytes.is_empty()
    })
    .await;
    let sent = send(&served, &started.chat, "k1", "fix the login", &[]).await;
    assert!(matches!(sent, ChatCommandResult::Queued { .. }), "{sent:?}");

    let instance = host_of(&served, &host).await.instance;
    let desktop = claude_desktop::open(&served.run.daemon, "Work", instance).await;
    let handing = hand(&served.app, "Work", SESSION, false);
    let refused = tokio::time::timeout(AT_ONCE, handing)
        .await
        .expect("it is not handed over")
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::ConversationInUse);
    assert_eq!(refused.param("place"), Some("linux"));
    assert_eq!(host_of(&served, &host).await.state, ChatHostState::Live);
    drop(desktop);
    served.stop().await;
}
