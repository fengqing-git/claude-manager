//! Who asks what a conversation waits on the person for, the whole way to a phone. After ten
//! exchanges with a sub-session of another agent a card of the daemon's own asks whether the two go
//! on, a question like any agent's: that it is Claude Manager's is said in the account's list, in
//! the computer's and in the notification.

use std::time::Duration;

use cm_remote::{PushMessage, PushMessageKind};
use serde_json::{Value, json};

use crate::accounts::{account, record, synced};
use crate::common::canonical;
use crate::list::{entry_told, live_entry, row, told};
use crate::setup::Computer;
use crate::support::{SESSION, event};

const CHILD: &str = "6a4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";

/// Leaves what the daemon keeps of the conversation once it asked: it asks again as that opens.
fn asked_before(computer: &Computer) {
    let folder = computer.data().join("sub_sessions").join("exchanges");
    std::fs::create_dir_all(&folder).unwrap();
    let asking = json!({"kind": "asking", "card": "own-exchanges-1", "title": "Fix the login",
        "agent": "codex"});
    let kept = json!({"pairs": {CHILD: {"count": 10, "standing": asking}}});
    std::fs::write(folder.join(format!("{SESSION}.json")), kept.to_string()).unwrap();
}

/// Whether an entry or a row says that `asker` asks one question.
fn asks_one(asker: &'static str) -> impl Fn(&Value) -> bool {
    move |said| said["askedBy"] == asker && said["need"] == json!({"kind": "questions", "count": 1})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_card_of_the_daemons_own_is_claude_managers_wherever_a_phone_hears_of_it() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let hello = json!({"chat": {"protocol": 1}, "features": ["codex"]});
    phone.call("computer.get", hello).await.unwrap();
    let prefs = json!({"language": "en", "isDetailed": true, "kinds": ["needsYou"]});
    phone.call("push.setPrefs", prefs).await.unwrap();
    let run = &computer.served.run;
    let work = account(&run.client, "Work").await;
    synced(&run.client, work).await;
    let library = run.daemon.home().join(".claude").join("projects");
    let folder = canonical(run.project.path()).to_str().unwrap().to_owned();
    record(&library, &folder, SESSION, "cli");
    let of_work = json!({"account": work.to_string()});
    let watching = phone.call("computer.watch", json!({})).await.unwrap();
    let entries = watching["subscription"].as_u64().unwrap();
    let watching = phone.call("list.watch", of_work.clone()).await.unwrap();
    let rows = watching["subscription"].as_u64().unwrap();
    phone.call("list.get", of_work.clone()).await.unwrap();

    asked_before(&computer);
    let resume = json!({"resume": {"session": SESSION, "isFork": false}});
    let (host, _) = computer.served.start_chat(resume).await;
    computer.served.hello(&host, 1, SESSION).await;
    let is_ours = asks_one("claudeManager");
    entry_told(&mut phone, entries, SESSION, &is_ours).await;
    told(&mut phone, rows, SESSION, &is_ours).await;
    let listed = live_entry(&mut phone, SESSION).await;
    assert!(is_ours(&listed), "{listed}");
    let list = phone.call("list.get", of_work).await.unwrap();
    let listed = row(list["rows"].as_array().unwrap(), SESSION);
    assert!(is_ours(listed), "{listed}");
    let is_question = |message: &PushMessage| message.kind == PushMessageKind::Question;
    let notified = computer.notified(&mut phone, is_question).await;
    let first = notified.words.first().and_then(|line| line.code.as_deref());
    assert_eq!(first, Some("sub_session_exchanges"), "{notified:?}");

    // The agent asks as much of its own.
    let question = json!({"question": "Which port?", "header": "Port", "multiSelect": false,
        "options": [{"label": "80", "description": ""}, {"label": "8080", "description": ""}]});
    computer.served.run.say(
        &host,
        &[
            event(json!({"kind": "turn_start", "turn": "t1", "session": SESSION})),
            json!({"type": "permission", "id": "q1", "kind": "question",
                "tool": "AskUserQuestion", "input": {"questions": [question]},
                "canRemember": false}),
        ],
    );
    entry_told(&mut phone, entries, SESSION, asks_one("claude")).await;
    told(&mut phone, rows, SESSION, asks_one("claude")).await;
    phone.idle(Duration::from_millis(100)).await;
    computer.served.stop().await;
}
