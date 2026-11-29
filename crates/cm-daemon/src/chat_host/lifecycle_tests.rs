use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use cm_model::{InstanceId, Preferences};
use cm_proto::{
    ChatHostDetachReason, ChatHostEndedBy, ChatHostRole, ChatRecord, ExitStatus, NoticeCode,
};
use serde_json::json;
use tokio::sync::watch;

use super::*;
use crate::chat_host::host::Surroundings;
use crate::chat_host::line_log::Lines;
use crate::chat_host::screen::TerminalSize;
use crate::chat_host::store::Saved;
use crate::chat_host::supervisor::{BRIDGE_GRACE, supervise};
use crate::chat_host::turns::Effect;
use crate::events::EventBus;

struct Fixture {
    host: Arc<Host>,
    _preferences: watch::Sender<Preferences>,
    dir: tempfile::TempDir,
}

fn fixture(idle_minutes: u32) -> Fixture {
    let dir = tempfile::TempDir::new().unwrap();
    let (preferences, receiver) = watch::channel(Preferences {
        idle_stop_minutes: idle_minutes,
        ..Preferences::default()
    });
    let saved = Saved::new(
        crate::chat_host::limits::new_id(),
        InstanceId::generate(),
        "/Users/someone/app".into(),
        "0.1.41".into(),
        ChatRecord(json!({"v": 1})),
    );
    let host = Host::new(
        saved,
        None,
        Vec::new(),
        Surroundings {
            folder: dir.path().join("chats"),
            run_folder: dir.path().join("run"),
            events: EventBus::new(),
            preferences: receiver,
            signals: crate::chat_host::signals::Signals::new(),
        },
    );
    Fixture {
        host: Arc::new(host),
        _preferences: preferences,
        dir,
    }
}

fn reserve(host: &Host, role: ChatHostRole, viewer_id: u64) -> Reserved {
    let log = match role {
        ChatHostRole::Terminal => NewLog::Terminal(Box::new(TerminalLog::new(
            TerminalSize::new(80, 24).unwrap(),
        ))),
        ChatHostRole::Bridge => NewLog::Bridge,
    };
    let reserved = host
        .reserve(Reservation {
            role,
            log,
            clipboard: false,
            accepts_images: false,
            viewer_id: Some(viewer_id),
        })
        .unwrap();
    assert!(host.running(role, reserved.generation));
    reserved
}

fn lines(from: u64, count: u64, bytes: Vec<u8>) -> Lines {
    Lines { from, count, bytes }
}

async fn settle() {
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_bridge_left_alone_closes_a_while_after_claude_ended() {
    let fixture = fixture(30);
    let host = &fixture.host;
    let terminal = reserve(host, ChatHostRole::Terminal, 1);
    let bridge = reserve(host, ChatHostRole::Bridge, 2);
    host.viewer_left(ChatHostRole::Terminal, 1);
    host.viewer_left(ChatHostRole::Bridge, 2);
    tokio::spawn(supervise(
        Arc::clone(host),
        Duration::from_secs(60),
        fixture.dir.path().join("chats"),
    ));
    host.session_ended(
        ChatHostRole::Terminal,
        terminal.generation,
        Outcome::Exited(ExitStatus::Code(0)),
        None,
    );
    tokio::time::sleep(BRIDGE_GRACE - Duration::from_secs(1)).await;
    settle().await;
    assert!(!bridge.stop.is_cancelled());
    tokio::time::sleep(Duration::from_secs(2)).await;
    settle().await;
    assert!(bridge.stop.is_cancelled(), "nobody came back to it");
    host.session_ended(
        ChatHostRole::Bridge,
        bridge.generation,
        Outcome::Exited(ExitStatus::Code(0)),
        None,
    );
    assert_eq!(host.lock().ended, Some(ChatHostEndedBy::Exited));
}

#[tokio::test(start_paused = true)]
async fn a_window_coming_back_keeps_the_bridge() {
    let fixture = fixture(30);
    let host = &fixture.host;
    let terminal = reserve(host, ChatHostRole::Terminal, 1);
    let bridge = reserve(host, ChatHostRole::Bridge, 2);
    host.viewer_left(ChatHostRole::Bridge, 2);
    tokio::spawn(supervise(
        Arc::clone(host),
        Duration::from_secs(60),
        fixture.dir.path().join("chats"),
    ));
    host.viewer_left(ChatHostRole::Terminal, 1);
    host.session_ended(
        ChatHostRole::Terminal,
        terminal.generation,
        Outcome::Exited(ExitStatus::Code(0)),
        None,
    );
    tokio::time::sleep(Duration::from_secs(5)).await;
    let watching = host.watch(ChatHostRole::Bridge, None, 3).unwrap();
    tokio::time::sleep(BRIDGE_GRACE * 2).await;
    settle().await;
    assert!(!bridge.stop.is_cancelled(), "the app decides now");
    drop(watching);
}

#[tokio::test(start_paused = true)]
async fn the_idle_rule_ends_programs_only_unwatched_and_after_the_turn() {
    let fixture = fixture(1);
    let host = &fixture.host;
    let bridge = reserve(host, ChatHostRole::Bridge, 1);
    tokio::spawn(supervise(
        Arc::clone(host),
        Duration::from_secs(1),
        fixture.dir.path().join("chats"),
    ));
    host.bridge_lines(
        bridge.generation,
        lines(1, 1, b"x\n".to_vec()),
        (1, 2),
        vec![Effect::TurnStarted],
    );
    host.viewer_left(ChatHostRole::Bridge, 1);
    tokio::time::sleep(Duration::from_secs(10)).await;
    settle().await;
    assert!(!bridge.stop.is_cancelled(), "at work");

    let watching = host.watch(ChatHostRole::Bridge, None, 2).unwrap();
    host.bridge_lines(
        bridge.generation,
        lines(2, 1, b"y\n".to_vec()),
        (1, 3),
        vec![Effect::TurnEnded],
    );
    tokio::time::sleep(Duration::from_secs(10)).await;
    settle().await;
    assert!(!bridge.stop.is_cancelled(), "watched");

    host.viewer_left(ChatHostRole::Bridge, watching.viewer_id);
    tokio::time::sleep(Duration::from_millis(900)).await;
    settle().await;
    assert!(!bridge.stop.is_cancelled());
    tokio::time::sleep(Duration::from_millis(200)).await;
    settle().await;
    assert!(bridge.stop.is_cancelled(), "idle for its minute");
    host.session_ended(
        ChatHostRole::Bridge,
        bridge.generation,
        Outcome::Exited(ExitStatus::Signal(cm_proto::Signal::Term)),
        None,
    );
    let state = host.lock();
    assert_eq!(state.ended, Some(ChatHostEndedBy::Idle));
    assert!(matches!(
        state.bridge.as_ref().unwrap().log,
        RoleLog::Dropped {
            first: 1,
            next: 3,
            ..
        }
    ));
}

#[tokio::test(start_paused = true)]
async fn without_an_idle_time_nothing_ends_by_itself() {
    let fixture = fixture(0);
    let host = &fixture.host;
    let bridge = reserve(host, ChatHostRole::Bridge, 1);
    host.viewer_left(ChatHostRole::Bridge, 1);
    tokio::spawn(supervise(
        Arc::clone(host),
        Duration::from_secs(1),
        fixture.dir.path().join("chats"),
    ));
    tokio::time::sleep(Duration::from_secs(3600)).await;
    settle().await;
    assert!(!bridge.stop.is_cancelled());
}

#[tokio::test]
async fn viewers_are_taken_over_and_let_go_when_they_lag() {
    let fixture = fixture(30);
    let host = &fixture.host;
    let mut starter = reserve(host, ChatHostRole::Bridge, 1).watching.unwrap();
    let mut second = host.watch(ChatHostRole::Bridge, None, 2).unwrap();
    assert!(matches!(
        starter.items.try_recv(),
        Ok(Item::Event(cm_proto::StreamEvent::Ready {}))
    ));
    assert!(matches!(
        starter.items.try_recv(),
        Ok(Item::Detached(ChatHostDetachReason::TakenOver))
    ));
    let generation = host.lock().bridge.as_ref().unwrap().generation;
    let big = vec![b'x'; 5 * 1024 * 1024];
    host.bridge_lines(generation, lines(1, 1, big), (1, 2), Vec::new());
    assert!(matches!(second.items.try_recv(), Ok(Item::Data(_))));
    assert!(matches!(
        second.items.try_recv(),
        Ok(Item::Detached(ChatHostDetachReason::Lagged))
    ));
    assert!(!host.lock().has_viewer());
}

#[tokio::test]
async fn an_account_stopping_ends_the_host_and_lets_go_of_what_it_kept() {
    let fixture = fixture(30);
    let host = &fixture.host;
    let terminal = reserve(host, ChatHostRole::Terminal, 1);
    let bridge = reserve(host, ChatHostRole::Bridge, 2);
    assert!(
        host.terminal_output(terminal.generation, &Bytes::from_static(b"hello"))
            .is_none()
    );
    for (role, generation) in [
        (ChatHostRole::Terminal, terminal.generation),
        (ChatHostRole::Bridge, bridge.generation),
    ] {
        assert!(host.lock().ended.is_none());
        host.session_ended(
            role,
            generation,
            Outcome::Exited(ExitStatus::Code(0)),
            Some(NoticeCode::InstanceStopping),
        );
    }
    let view = host.view();
    assert_eq!(
        view.state,
        cm_proto::ChatHostState::Ended {
            ended_by: ChatHostEndedBy::InstanceStopping
        }
    );
    let status = view.terminal.unwrap();
    assert_eq!((status.first, status.next), (0, 5));
    assert_eq!(
        status.state,
        cm_proto::ChatHostRoleState::Exited { status: None }
    );
    assert!(
        host.watch(ChatHostRole::Terminal, None, 3).is_err(),
        "ended hosts are refused"
    );
}

#[tokio::test]
async fn a_new_session_for_a_role_replaces_the_one_before() {
    let fixture = fixture(30);
    let host = &fixture.host;
    let first = reserve(host, ChatHostRole::Terminal, 1);
    let second = reserve(host, ChatHostRole::Terminal, 2);
    assert!(first.stop.is_cancelled());
    host.session_ended(
        ChatHostRole::Terminal,
        first.generation,
        Outcome::Exited(ExitStatus::Code(0)),
        None,
    );
    let state = host.lock();
    assert!(
        state.ended.is_none(),
        "the old session ending changes nothing"
    );
    assert_eq!(
        state.terminal.as_ref().unwrap().generation,
        second.generation
    );
}
