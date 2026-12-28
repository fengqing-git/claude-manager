//! 駕駛員's and an account member's conversations start and stop under the same account and
//! session: `chat` stays, `isChatLive` says which it is now, and each change is told. What a
//! phone opened while nothing ran is a record, and stays one.

use std::time::Duration;

use cm_proto::{InstancePatch, UpdateInstance, method};
use serde_json::{Value, json};

use crate::crew_chat::{answered, entered, filled, hello, said, took, turn_end};
use crate::setup::Crewed;
use crate::support::{Whole, report};

/// Long enough for what is said to reach a phone.
const A_WHILE: Duration = Duration::from_secs(2);

async fn change_of(crewed: &mut Crewed, stream: u64, id: &str, is_live: bool) -> Value {
    let changed = crewed
        .change(stream, |change| {
            ["goal", "task"]
                .iter()
                .any(|kind| change[kind]["id"] == id && change[kind]["isChatLive"] == is_live)
        })
        .await;
    let kind = changed["kind"].as_str().unwrap().to_owned();
    changed[kind.as_str()].clone()
}

/// Claude Code's record of the conversation, as it keeps one of what it ran in the project, in
/// which it was told `words` at `when`.
pub(crate) fn keep_record_of(whole: &Whole, chat: &Value, words: &str, when: &str) {
    let cwd = whole.repo.to_str().unwrap();
    let session = chat["session"].as_str().unwrap();
    let library = whole.daemon.home().join(".claude").join("projects");
    let folder = library.join(cm_conversations::project_key(cwd));
    std::fs::create_dir_all(&folder).unwrap();
    let record = json!({
        "type": "user", "cwd": cwd, "sessionId": session, "timestamp": when,
        "message": {"role": "user", "content": words},
    });
    let path = folder.join(format!("{session}.jsonl"));
    std::fs::write(path, format!("{record}\n")).unwrap();
}

fn keep_record(whole: &Whole, chat: &Value, words: &str) {
    keep_record_of(whole, chat, words, "2026-11-27T08:00:00.000Z");
}

pub(crate) fn chat_ref(chat: &Value) -> cm_proto::chat::ChatRef {
    serde_json::from_value(chat.clone()).unwrap()
}

pub(crate) async fn opened(crewed: &mut Crewed, chat: &Value) -> (u64, Value) {
    let opened = crewed.call("chat.open", json!({"chat": chat})).await;
    (
        opened["subscription"].as_u64().unwrap(),
        opened["opened"].clone(),
    )
}

/// Whether the conversation's stream said `words` so far.
fn was_told(crewed: &Crewed, stream: u64, words: &str) -> bool {
    let events = crewed.phone.events.iter();
    events
        .filter(|(of, _)| *of == stream)
        .any(|(_, body)| body.to_string().contains(words))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lead_that_goes_on_in_the_same_conversation_is_told_as_live_again() {
    let mut crewed = Crewed::with_full_access().await;
    let patch = InstancePatch {
        sync_host_sessions: Some(true),
        ..InstancePatch::default()
    };
    let id = crewed.whole.boss;
    let kept_here = UpdateInstance { id, patch };
    let cli = &crewed.whole.cli;
    cli.call::<method::InstanceUpdate>(kept_here).await.unwrap();
    let project = crewed.whole.project().await;
    let lead = crewed.whole.goal(&project.id, "Fix the login page").await;
    let goal = lead.goal.id.clone();
    let watched = crewed.call("crew.watch", json!({})).await;
    let stream = watched["subscription"].as_u64().unwrap();
    let live = crewed.call("crew.goal", json!({"goal": goal})).await;
    assert_eq!(live["isChatLive"], true, "{live}");
    let chat = live["chat"].clone();

    lead.chat.lines([said("lead", "Done."), turn_end("lead")]);
    lead.chat.account_stopping();
    let ended = change_of(&mut crewed, stream, &goal, false).await;
    assert_eq!(ended["chat"], chat, "its last conversation's record");

    // Read while nothing runs; what runs later is not told on it.
    keep_record(&crewed.whole, &chat, "Fix the login page");
    let (record, snapshot) = opened(&mut crewed, &chat).await;
    assert_eq!(snapshot["status"]["isLive"], false, "{snapshot}");
    assert!(
        !snapshot["cwd"].as_str().unwrap().contains('/'),
        "{snapshot}"
    );
    // It goes on through the crew alone, however often that is looked at again.
    assert_eq!(snapshot["status"]["cannotResume"], "unknown", "{snapshot}");
    crewed.phone.idle(A_WHILE).await;
    assert!(!was_told(&crewed, record, "statusChanged"));
    let words = json!({"goal": goal, "key": "k1", "text": "What is left?"});
    crewed.call("crew.sendGoal", words).await;
    let again = change_of(&mut crewed, stream, &goal, true).await;
    assert_eq!(again["chat"], chat, "the same account and session");
    let resumed = crewed.whole.conversation(&chat_ref(&chat)).await;
    assert_eq!(resumed.started_with()["isResumed"], true);
    resumed.lines(hello());
    let heard = entered(&resumed, "What is left?").await;
    resumed.lines(took("t2", &heard));
    resumed.line(said("t2", "Nothing at all."));
    crewed.phone.idle(A_WHILE).await;
    assert!(!was_told(&crewed, record, "Nothing at all."));

    // Opened again it is followed as it runs.
    let (follows, snapshot) = opened(&mut crewed, &chat).await;
    assert_eq!(snapshot["status"]["isLive"], true, "{snapshot}");
    assert!(snapshot.to_string().contains("Nothing at all."));
    resumed.lines([said("t2", " Really."), turn_end("t2")]);
    crewed
        .phone
        .until(follows, |event| event["kind"] == "statusChanged")
        .await;
    crewed.assert_kept_to_itself(&[]);
    crewed.whole.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_member_that_goes_on_in_the_same_conversation_is_told_as_live_again() {
    let mut crewed = Crewed::with_full_access().await;
    let project = crewed.whole.project().await;
    crewed.whole.add_members(&project.id).await;
    let mut lead = crewed.whole.goal(&project.id, "Fix the login page").await;
    let task = lead
        .start(json!([{"title": "The server", "spec": "Write it.", "member": "後端"}]))
        .await
        .remove(0);
    let lucky = crewed.whole.member(&task, "Write it.").await;
    let watched = crewed.call("crew.watch", json!({})).await;
    let stream = watched["subscription"].as_u64().unwrap();
    let live = crewed.call("crew.taskDetail", json!({"task": task})).await["task"].clone();
    assert_eq!(live["isChatLive"], true, "{live}");
    let chat = live["chat"].clone();
    lucky.lines(took("m1", &filled(&lucky).remove(0)));
    let mut tools = crewed.whole.member_tools(crewed.whole.lucky, &lucky).await;
    report(&mut tools, "It answers").await;
    lucky.lines([said("m1", "Done."), turn_end("m1")]);
    lucky.account_stopping();
    let ended = change_of(&mut crewed, stream, &task, false).await;
    assert_eq!(ended["chat"], chat, "its record");

    let send = json!({"key": "s1", "task": task, "text": "Add a test.", "interrupt": false});
    crewed.call("crew.send", send).await;
    let again = change_of(&mut crewed, stream, &task, true).await;
    assert_eq!(again["chat"], chat, "the same account and session");
    resumes(&crewed.whole, &chat, "Add a test.").await;
    crewed.whole.stop().await;
}

async fn resumes(whole: &Whole, chat: &Value, words: &str) {
    let resumed = whole.conversation(&chat_ref(chat)).await;
    assert_eq!(resumed.started_with()["isResumed"], true);
    resumed.lines(hello());
    let heard = entered(&resumed, words).await;
    resumed.lines(answered("m2", &heard, "Added."));
}
