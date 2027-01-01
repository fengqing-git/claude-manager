//! What the service reads of a conversation for its bounds: about how much memory it holds,
//! what letting the whole texts go frees, and where Claude Code's record takes over from memory.

use cm_chat::conversation::HistoryBoundary;
use cm_daemon::testing::ProbeLaunch;
use cm_proto::chat::{ChatEventBody, ItemBody};
use serde_json::json;

use crate::support::{NEXT, Run, SESSION, commands_until, event, file_until, hello, open};

const REFERENCE: &str = "00000000-0000-4000-8000-000000000001";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_bounds_and_the_record_are_read_from_the_runner() {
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
    assert_eq!(
        probe.history_boundary().await,
        Some(HistoryBoundary::Latest),
        "a resumed session's past is the record's"
    );
    // Its terminal shows the mode whenever it is drawn, and the log keeps that too.
    viewer
        .until(&mut probe, |viewer| {
            viewer.snapshot.controls.mode.is_some()
                || viewer.has(|body| {
                    matches!(body, ChatEventBody::ControlsChanged { controls }
                        if controls.mode.is_some())
                })
        })
        .await;
    let before = probe.approx_bytes().await.unwrap();
    assert!(before > 0);

    let piece = "x".repeat(40 * 1024);
    run.say(
        &host.id,
        &[
            event(json!({"kind": "turn_start", "turn": "t1", "session": SESSION})),
            event(json!({"kind": "user", "text": "go on", "origin": "composer", "images": 0})),
            event(json!({"kind": "user_ref", "ref": REFERENCE, "text": "go on"})),
            event(json!({"kind": "text", "turn": "t1", "block": "b1", "text": piece})),
            event(json!({"kind": "text", "turn": "t1", "block": "b1", "text": piece})),
            event(json!({"kind": "turn_end", "turn": "t1", "reason": "end_turn", "detail": ""})),
        ],
    );
    viewer
        .until(&mut probe, |viewer| {
            viewer.has(|body| {
                matches!(body, ChatEventBody::ItemAdded { item }
                    if matches!(item.body, ItemBody::TurnEnd { .. }))
            })
        })
        .await;
    let Some(HistoryBoundary::Before { reference, .. }) = probe.history_boundary().await else {
        panic!("the record goes on before the person's message it names");
    };
    assert_eq!(reference, REFERENCE);
    let held = probe.approx_bytes().await.unwrap();
    assert!(held > before + 80 * 1024, "{held} after {before}");
    let freed = probe.drop_full_texts().await.unwrap();
    assert!(freed >= 80 * 1024, "{freed}");
    assert_eq!(probe.approx_bytes().await, Some(held - freed));

    // A new conversation that kept everything has no record to page.
    let other = run.host().await;
    let new = run.chat(&other.id, ProbeLaunch::New(NEXT.into())).await;
    assert_eq!(new.history_boundary().await, Some(HistoryBoundary::None));
    probe.close().await;
    probe.finished().await;
    assert_eq!(probe.approx_bytes().await, None, "gone with its runner");
    run.stop().await;
}
