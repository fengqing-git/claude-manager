//! A member goes on with a decision on the command it asked for, and with what its board has new,
//! in one message: a phone reads the first sentence of the decision and what comes after it, as
//! it runs and from its record, and neither the command nor the note.

use cm_proto::{InstancePatch, UpdateInstance, method};
use serde_json::{Value, json};

use crate::crew_chat::{entered, filled, hello, said, took, turn_end};
use crate::crew2::with_crew2;
use crate::live::{chat_ref, keep_record_of, opened};
use crate::setup::Crewed;
use crate::support::answer;

const COMMAND: &str = "git commit -m 'one\n\ntwo'";
const NOTE: &str = "先別推上去。\n\n推之前問 @me。";
const SENTENCE: &str = "[Claude Manager approval] The person approved the command you asked about.";
/// How the board's part of a message begins.
const BOARD: &str = "The board as it is now";

/// The message that tells of the decision, among items as a phone got them.
fn told(items: &Value) -> Option<&str> {
    let texts = items.as_array()?.iter().map(|item| &item["body"]["text"]);
    texts
        .filter_map(Value::as_str)
        .find(|text| text.starts_with(SENTENCE))
}

#[tokio::test(flavor = "multi_thread")]
async fn a_phone_reads_what_comes_after_a_decision_but_not_the_command_or_the_note() {
    let mut crewed = Crewed::with_full_access().await;
    with_crew2(&mut crewed).await;
    let patch = InstancePatch {
        sync_host_sessions: Some(true),
        ..InstancePatch::default()
    };
    let id = crewed.whole.lucky;
    let kept_here = UpdateInstance { id, patch };
    let cli = &crewed.whole.cli;
    cli.call::<method::InstanceUpdate>(kept_here).await.unwrap();
    let project = crewed.whole.project().await;
    crewed.whole.add_members(&project.id).await;
    let mut lead = crewed.whole.goal(&project.id, "Fix the login page").await;
    let server = json!([{"title": "The server", "spec": "Write it.", "member": "後端"}]);
    let task = lead.start(server).await.remove(0);
    let lucky = crewed.whole.member(&task, "Write it.").await;
    lucky.lines(took("m1", &filled(&lucky).remove(0)));

    // It asks for a command and stops; then a teammate starts, whose paths are news to it.
    let mut tools = crewed.whole.member_tools(crewed.whole.lucky, &lucky).await;
    let ask = json!({"question": "May I commit?", "command": COMMAND, "to": "you"});
    answer(tools.call("ask", ask).await.unwrap()).unwrap();
    lucky.lines([said("m1", "Asked."), turn_end("m1")]);
    lucky.account_stopping();
    let page = json!([{"title": "The page", "spec": "Write the page.", "member": "前端",
        "scope": ["src/page"]}]);
    lead.start(page).await;
    let detail = crewed
        .until("crew.taskDetail", json!({"task": task}), |detail| {
            let task = &detail["task"];
            task["question"]["command"].is_object() && task["isChatLive"] != true
        })
        .await;
    let chat = detail["task"]["chat"].clone();
    let question = &detail["task"]["question"]["id"];
    let approve = json!({"task": task, "question": question, "approve": true, "note": NOTE});
    crewed.call("crew.approve", approve).await;

    let resumed = crewed.whole.conversation(&chat_ref(&chat)).await;
    resumed.lines(hello());
    let heard = entered(&resumed, SENTENCE).await;
    let heard = heard.trim_end();
    assert!(heard.contains(COMMAND), "{heard}");
    assert!(heard.contains("推之前問"), "{heard}");
    let (_, board) = heard.split_once(BOARD).unwrap_or_else(|| panic!("{heard}"));
    let shows = format!("{SENTENCE}\n\n{BOARD}{board}");
    let (stream, _) = opened(&mut crewed, &chat).await;
    resumed.lines(took("m2", heard));
    let seen = crewed
        .phone
        .until(stream, |event| {
            told(&json!([event["item"]])).is_some_and(|text| text == shows)
        })
        .await;
    let seen = Value::from(seen).to_string();
    assert!(!seen.contains("two'"), "{seen}");
    assert!(!seen.contains("推之前問"), "{seen}");
    let (_, snapshot) = opened(&mut crewed, &chat).await;
    assert_eq!(told(&snapshot["items"]), Some(shows.as_str()), "{snapshot}");

    // What it was told, as its record has it once it runs no more.
    resumed.lines([said("m2", "Committed."), turn_end("m2")]);
    resumed.account_stopping();
    let now = jiff::Timestamp::now().to_string();
    keep_record_of(&crewed.whole, &chat, heard, &now);
    let record = crewed
        .until("chat.open", json!({"chat": chat}), |opened| {
            opened["opened"]["status"]["isLive"] != true
        })
        .await;
    let items = &record["opened"]["items"];
    assert_eq!(told(items), Some(shows.as_str()), "{record}");
    crewed.assert_kept_to_itself(&[]);
    crewed.whole.stop().await;
}
