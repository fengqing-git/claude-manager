//! `/clear` hands the same `claude` on to a new conversation, a session Claude Code only started
//! beside it does not, and an account that stops ends the conversation with it.

use cm_daemon::testing::{ProbeEvent, ProbeLaunch};
use cm_proto::chat::{ChatEndReason, ChatEventBody, ItemBody};
use cm_proto::method;
use cm_proto::{ChatHostEndedBy, ChatHostState, StopInstance};
use serde_json::{Value, json};

use crate::support::{
    NEXT, Run, SESSION, commands_until, contains, event, file_until, hello, open,
};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clear_goes_on_as_the_next_conversation_on_the_same_claude() {
    let run = Run::start().await;
    let host = run.host().await;
    let mut probe = run
        .chat(&host.id, ProbeLaunch::Resume(SESSION.into()))
        .await;
    let mut viewer = open(&mut probe).await;
    let bridge = run.bridge(&host.id);
    file_until(&run.ctl_file("claude-1.args"), |bytes| !bytes.is_empty()).await;
    run.say(&host.id, &[hello(SESSION)]);
    commands_until(&bridge, |command| command["type"] == "read_modes").await;

    run.say(
        &host.id,
        &[
            event(json!({"kind": "command_output", "name": "clear", "args": "", "text": ""})),
            event(json!({"kind": "turn_start", "turn": "t2", "session": NEXT})),
        ],
    );
    viewer
        .until(&mut probe, |viewer| {
            viewer.has(|body| matches!(body, ChatEventBody::Cleared { .. }))
        })
        .await;
    let cleared = viewer.events.last().unwrap();
    assert!(
        matches!(&cleared.body, ChatEventBody::Cleared { next } if next.session == NEXT),
        "the old log ends with where it went on"
    );
    viewer
        .until(&mut probe, |viewer| {
            viewer
                .others
                .iter()
                .any(|event| matches!(event, ProbeEvent::Succeeded { .. }))
        })
        .await;
    let status = probe.status();
    assert_eq!(status.chat.session, NEXT);
    assert_eq!(
        status
            .chain
            .iter()
            .map(|chat| chat.session.as_str())
            .collect::<Vec<_>>(),
        [SESSION]
    );
    let listed = run.hosts().await;
    assert_eq!(listed[0].chat.as_ref().unwrap().session, NEXT);

    // The same viewer goes on with the next conversation's own log.
    let mut next = open(&mut probe).await;
    assert_eq!(next.chat.session, NEXT);
    run.say(
        &host.id,
        &[event(
            json!({"kind": "turn_end", "turn": "t2", "reason": "end_turn", "detail": ""}),
        )],
    );
    next.until(&mut probe, |viewer| !viewer.events.is_empty())
        .await;
    let kept = file_until(&probe.folder().join("conversation.json"), |bytes| {
        contains(bytes, NEXT.as_bytes())
    })
    .await;
    let kept: Value = serde_json::from_slice(&kept).unwrap();
    assert_eq!(kept["chats"], json!([SESSION, NEXT]), "the whole chain");
    run.stop().await;
}

/// Claude Code's list of sessions moves the session to the background under a new id and starts
/// an empty one beside it, and both say `hello`: neither has a record yet.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_session_beside_it_is_the_conversations_only_once_a_turn_begins_there() {
    const BESIDE: &str = "2f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
    let run = Run::start().await;
    let host = run.host().await;
    let mut probe = run
        .chat(&host.id, ProbeLaunch::Resume(SESSION.into()))
        .await;
    let mut viewer = open(&mut probe).await;
    let bridge = run.bridge(&host.id);
    file_until(&run.ctl_file("claude-1.args"), |bytes| !bytes.is_empty()).await;
    run.say(&host.id, &[hello(SESSION)]);
    commands_until(&bridge, |command| command["type"] == "read_modes").await;

    let said = json!({"kind": "user", "text": "still here", "origin": "composer", "images": 0});
    run.say(&host.id, &[hello(NEXT), hello(BESIDE), event(said)]);
    let is_said = |body: &ChatEventBody| {
        matches!(body, ChatEventBody::ItemAdded { item }
            if matches!(&item.body, ItemBody::User { text, .. } if text == "still here"))
    };
    viewer.until(&mut probe, |viewer| viewer.has(is_said)).await;
    assert!(!viewer.has(|body| matches!(body, ChatEventBody::Cleared { .. })));
    let status = probe.status();
    assert_eq!(status.chat.session, SESSION);
    assert!(status.chain.is_empty(), "{:?}", status.chain);

    run.say(
        &host.id,
        &[event(
            json!({"kind": "turn_start", "turn": "t1", "session": NEXT}),
        )],
    );
    viewer
        .until(&mut probe, |viewer| {
            viewer
                .has(|body| matches!(body, ChatEventBody::Cleared { next } if next.session == NEXT))
        })
        .await;
    run.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_account_that_stops_ends_the_conversation_with_it() {
    let run = Run::start().await;
    let host = run.host().await;
    let mut probe = run
        .chat(&host.id, ProbeLaunch::Resume(SESSION.into()))
        .await;
    let mut viewer = open(&mut probe).await;
    file_until(&run.ctl_file("claude-1.args"), |bytes| !bytes.is_empty()).await;
    run.say(&host.id, &[hello(SESSION)]);
    commands_until(&run.bridge(&host.id), |command| {
        command["type"] == "read_modes"
    })
    .await;

    run.client
        .call::<method::InstanceStop>(StopInstance {
            instance: "Work".into(),
            force: false,
        })
        .await
        .unwrap();
    viewer
        .until(&mut probe, |viewer| {
            viewer.has(|body| matches!(body, ChatEventBody::Ended { .. }))
        })
        .await;
    assert_eq!(probe.status().ended, Some(ChatEndReason::Exited));
    let deadline = tokio::time::Instant::now() + crate::support::WAIT;
    loop {
        let listed = run.hosts().await;
        if listed[0].state
            == (ChatHostState::Ended {
                ended_by: ChatHostEndedBy::InstanceStopping,
            })
        {
            break;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "{:?}",
            listed[0].state
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }

    // `chatHost.end` takes the conversation's file with the host.
    let folder = probe.folder().to_owned();
    assert!(folder.join("conversation.json").exists());
    run.client
        .call::<method::ChatHostEnd>(cm_proto::ChatHostTarget {
            host: host.id.clone(),
        })
        .await
        .unwrap();
    tokio::time::timeout(crate::support::WAIT, probe.finished())
        .await
        .expect("the runner ends with its host");
    assert!(!folder.join("conversation.json").exists());
    assert!(!folder.exists());
    run.stop().await;
}
