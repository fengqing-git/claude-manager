//! How held chats end: with their account, across a daemon restart, and by the idle rule.

use std::time::Duration;

use bytes::Bytes;
use cm_daemon::Timing;
use cm_proto::method;
use cm_proto::{
    ChatHostEndedBy, ChatHostRole, ChatHostRoleState, ChatHostState, ErrorCode, InstanceState,
    StopInstance,
};
use serde_json::json;

use crate::common::{TestDaemon, fast_timing};
use crate::support::{Held, contains, output_until, watch};

fn ended_by(host: &cm_proto::ChatHost) -> Option<ChatHostEndedBy> {
    match host.state {
        ChatHostState::Ended { ended_by } => Some(ended_by),
        ChatHostState::Live => None,
    }
}

#[tokio::test]
async fn sessions_count_until_their_programs_end_and_end_with_their_account() {
    let held = Held::start().await;
    let host = held.create().await;
    let mut terminal = held.program(&["sh", "-c", "echo up; read x; echo bye"], Some((80, 24)));
    terminal.sub_session = true;
    let mut first = held
        .start_role(&host.id, ChatHostRole::Terminal, terminal)
        .await;
    output_until(&mut first, |bytes| contains(bytes, "up")).await;
    drop(first);
    let bridge = held.program(&["sh", "-c", "exec sleep 60"], None);
    drop(
        held.start_role(&host.id, ChatHostRole::Bridge, bridge)
            .await,
    );
    held.until(&host.id, |host| !host.terminal.as_ref().unwrap().has_viewer)
        .await;
    let data = held.daemon.paths.data_dir().to_owned();
    assert_eq!(
        held.status().await.sessions,
        2,
        "the programs run on without a window"
    );
    assert_eq!(
        cm_daemon::testing::sub_sessions(&data, held.instance),
        Some(1)
    );

    let mut again = held
        .attach(&host.id, ChatHostRole::Terminal, None)
        .await
        .unwrap();
    watch(&mut again, |_| true).await;
    again
        .control()
        .send_input(Bytes::from_static(b"\n"))
        .await
        .unwrap();
    held.until(&host.id, |host| {
        matches!(
            host.terminal.as_ref().unwrap().state,
            ChatHostRoleState::Exited { status: Some(_) }
        )
    })
    .await;
    crate::common::eventually(|| async { held.status().await.sessions == 1 }).await;
    assert_eq!(
        cm_daemon::testing::sub_sessions(&data, held.instance),
        Some(0)
    );

    held.client
        .call::<method::InstanceStop>(StopInstance {
            instance: "Work".into(),
            force: false,
        })
        .await
        .unwrap();
    let ended = held.until(&host.id, |host| ended_by(host).is_some()).await;
    assert_eq!(ended_by(&ended), Some(ChatHostEndedBy::InstanceStopping));
    assert_eq!(
        ended.bridge.unwrap().state,
        ChatHostRoleState::Exited { status: None },
        "it went with its account"
    );
    crate::common::eventually(|| async { held.status().await.sessions == 0 }).await;
    let refused = held
        .attach(&host.id, ChatHostRole::Bridge, None)
        .await
        .err()
        .unwrap();
    assert_eq!(refused.code, ErrorCode::NotFound);
    assert_eq!(
        held.status().await.state,
        InstanceState::Stopped,
        "never started again"
    );
    held.stop().await;
}

#[tokio::test]
async fn after_a_restart_records_come_back_ended_and_run_chats_is_cleared() {
    let held = Held::start().await;
    let host = held
        .create_with(json!({"v": 1, "tab": "t9", "draft": "half a thought"}))
        .await
        .unwrap();
    drop(
        held.start_role(
            &host.id,
            ChatHostRole::Bridge,
            held.program(&["sh", "-c", "echo ready; exec sleep 60"], None),
        )
        .await,
    );
    let Held {
        daemon,
        client,
        project,
        ..
    } = held;
    drop(client);
    let dir = daemon.stop().await;
    let leftover = dir.path().join("data/run/chats/leftover");
    std::fs::create_dir_all(&leftover).unwrap();
    std::fs::write(leftover.join("bridge.jsonl"), b"{}\n").unwrap();

    let daemon = TestDaemon::start_in(dir, fast_timing()).await;
    let client = daemon.client().await;
    let hosts = client
        .call::<method::ChatHostList>(cm_proto::ChatHostQuery::default())
        .await
        .unwrap();
    assert_eq!(hosts.len(), 1);
    let back = &hosts[0];
    assert_eq!(back.id, host.id);
    assert_eq!(back.record, host.record);
    assert_eq!(back.revision, host.revision);
    assert_eq!(ended_by(back), Some(ChatHostEndedBy::DaemonRestarted));
    assert_eq!((back.terminal.clone(), back.bridge.clone()), (None, None));
    let run_chats = daemon.paths.run_dir().join("chats");
    let left: Vec<_> = std::fs::read_dir(&run_chats)
        .map(|entries| entries.collect())
        .unwrap_or_default();
    assert!(left.is_empty(), "{left:?}");
    drop(project);
    daemon.stop().await;
}

#[tokio::test]
async fn after_a_restart_a_chat_still_says_why_it_had_ended() {
    let held = Held::start().await;
    let script = |script: &str| held.program(&["sh", "-c", script], None);
    let mut hosts = Vec::new();
    for script in [script("exit 0"), script("exec sleep 60")] {
        let host = held.create().await;
        let started = held
            .start_role(&host.id, ChatHostRole::Bridge, script)
            .await;
        drop(started);
        hosts.push(host.id);
    }
    held.until(&hosts[0], |host| ended_by(host).is_some()).await;
    let data = held.daemon.paths.data_dir().join("chats").join(&hosts[0]);
    crate::common::eventually(|| async {
        let record = std::fs::read_to_string(data.join("record.json")).unwrap_or_default();
        record.contains("endedAt")
    })
    .await;
    let Held {
        daemon,
        client,
        project,
        ..
    } = held;
    drop(client);
    let daemon = TestDaemon::start_in(daemon.stop().await, fast_timing()).await;
    let client = daemon.client().await;
    let back = client
        .call::<method::ChatHostList>(cm_proto::ChatHostQuery::default())
        .await
        .unwrap();
    let why = |id: &str| back.iter().find(|host| host.id == id).and_then(ended_by);
    assert_eq!(why(&hosts[0]), Some(ChatHostEndedBy::Exited));
    assert_eq!(
        why(&hosts[1]),
        Some(ChatHostEndedBy::DaemonRestarted),
        "it ran until then"
    );
    drop(project);
    daemon.stop().await;
}

#[tokio::test]
async fn idle_conversations_end_once_their_turn_ended_and_nobody_watches() {
    let timing = Timing {
        idle_unit: Duration::from_millis(300),
        ..fast_timing()
    };
    let held = Held::start_with(timing, Some(1)).await;
    let host = held.create().await;
    let turn_start = r#"{"type":"event","event":{"kind":"turn_start","turn":"t1"}}"#;
    let turn_end = r#"{"type":"event","event":{"kind":"turn_end","turn":"t1","reason":"end_turn","detail":""}}"#;
    let script = format!(
        "printf '%s\\n' '{turn_start}'; read x; printf '%s\\n' '{turn_end}'; exec sleep 60"
    );
    let program = ["sh", "-c", script.as_str()];
    let mut first = held
        .start_role(&host.id, ChatHostRole::Bridge, held.program(&program, None))
        .await;
    output_until(&mut first, |bytes| contains(bytes, "turn_start")).await;
    first.control().detach().await.unwrap();
    drop(first);

    // At work: kept, and so is its account, well past the idle time.
    tokio::time::sleep(Duration::from_millis(1200)).await;
    let working = held.host(&host.id).await.unwrap();
    assert_eq!(ended_by(&working), None);
    assert_eq!(held.status().await.state, InstanceState::Running);

    // The turn ends with a window watching: still kept.
    let mut watching = held
        .attach(&host.id, ChatHostRole::Bridge, None)
        .await
        .unwrap();
    watch(&mut watching, |_| true).await;
    watching
        .control()
        .send_input(Bytes::from_static(b"\n"))
        .await
        .unwrap();
    crate::support::output_until(&mut watching, |bytes| contains(bytes, "turn_end")).await;
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert_eq!(ended_by(&held.host(&host.id).await.unwrap()), None);

    // Nobody watches any more: its programs end, then the account idles out as usual.
    drop(watching);
    let ended = held.until(&host.id, |host| ended_by(host).is_some()).await;
    assert_eq!(ended_by(&ended), Some(ChatHostEndedBy::Idle));
    let deadline = tokio::time::Instant::now() + crate::support::WAIT;
    while held.status().await.state != InstanceState::Stopped {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the account idles out"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(
        held.host(&host.id).await.is_some(),
        "the host stays, to be resumed"
    );
    held.stop().await;
}
