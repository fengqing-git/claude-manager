//! The same as Antigravity calls them: a call names its conversation and not itself, and of an
//! answer the words alone come back.

use cm_chat::conversation::OwnCard;
use cm_chat::translate::sub_session_ask_of;
use cm_chat_proto::{Card, CardState};
use cm_model::Provider::{Antigravity, Claude, Codex};
use pretty_assertions::assert_eq;

use super::*;

/// What Antigravity says beside the arguments of a call by `caller`, which works for `root`.
fn beside(caller: &str, root: &str) -> Value {
    json!({
        "antigravity.google/conversation_id": caller,
        "antigravity.google/root_conversation_id": root,
        "progressToken": "7",
    })
}

fn own() -> Value {
    beside(SESSION, SESSION)
}

impl Lab {
    /// The conversation draws the card `item` from its call of a start with `given`.
    async fn draws(&self, item: &str, given: &Value) {
        let card = Card {
            ask: sub_session_ask_of(cm_chat_proto::Provider::Antigravity, Some(given)),
            state: CardState::Pending,
            words: Vec::new(),
        };
        let deadline = tokio::time::Instant::now() + PATIENCE;
        while !self.service.sub_sessions.follows(&self.live) {
            assert!(tokio::time::Instant::now() < deadline, "the rules in time");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let id = item.to_owned();
        let drawn = self.live.runner.own_card(OwnCard { id, card }).await;
        drawn.expect("it runs");
    }

    async fn skips_card(&self, item: &str) {
        let deadline = tokio::time::Instant::now() + PATIENCE;
        while !self.is_pressed(item, false).await {
            assert!(tokio::time::Instant::now() < deadline, "a card in time");
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }
}

/// What the last line says came of a start, and that nothing says so beside it.
fn last_line(answer: &Value) -> Option<(bool, Option<SubSessionRefusal>)> {
    assert_eq!(answer.get("_meta"), None, "nobody passes that on");
    let label = words(answer).lines().last()?;
    let label = label.strip_prefix("claude-manager/outcome ")?;
    let outcome = SubSessionOutcome::of_label(label).expect("a label of the rules'");
    Some((outcome.is_started, outcome.refusal))
}

#[tokio::test]
async fn a_start_waits_on_the_card_that_asks_for_the_same() {
    let lab = Lab::of(Antigravity, &[Antigravity]).await;
    let (one, two) = (task(json!({})), task(json!({ "title": "Fix the logout" })));
    let goes_on = async {
        lab.draws("call-1", &one).await;
        lab.draws("call-2", &two).await;
        lab.skips_card("call-2").await;
    };
    let asked = lab.calls(START_SESSION, two.clone(), own());
    let (told, ()) = tokio::join!(asked, goes_on);
    assert_eq!(told["isError"], false);
    let begins = "The person chose Skip: the sub-session \"Fix the logout\" was not started.";
    assert!(words(&told).starts_with(begins), "{told}");
    assert_eq!(last_line(&told), Some((false, None)));
}

/// A yes on the one would open what the other asked for.
#[tokio::test]
async fn of_two_that_ask_for_the_same_neither_starts() {
    let lab = Lab::of(Antigravity, &[Antigravity]).await;
    let given = task(json!({}));
    lab.draws("call-1", &given).await;
    lab.draws("call-2", &given).await;
    // Both are known to the rules once this one is: they hear of everything in its order.
    let last = task(json!({ "title": "Another" }));
    lab.draws("call-3", &last).await;
    assert!(lab.live.calls.starts.take(&last).await.is_some());
    let told = lab.calls(START_SESSION, given, own()).await;
    assert_eq!(
        (words(&told), &told["isError"]),
        (UNKNOWN_CARD, &json!(true))
    );
    assert!(!lab.is_pressed("call-1", true).await, "nothing waits on it");
}

#[tokio::test]
async fn a_start_that_cannot_go_says_why_to_the_model_and_on_its_card() {
    let lab = Lab::of(Antigravity, &[Antigravity]).await;
    // This one no card is looked for.
    let given = task(json!({ "agent": "codex" }));
    let told = lab.calls(START_SESSION, given, own()).await;
    let begins = "agent must be one this account has: antigravity.";
    assert!(words(&told).starts_with(begins), "{told}");
    let invalid = Some(SubSessionRefusal::Invalid);
    assert_eq!(last_line(&told), Some((false, invalid)));

    let given = task(json!({ "folder": "/work/other" }));
    lab.draws("call-1", &given).await;
    let told = lab.calls(START_SESSION, given, own()).await;
    assert_eq!(told["isError"], true);
    let folder = Some(SubSessionRefusal::Folder);
    assert_eq!(last_line(&told), Some((false, folder)));
}

#[tokio::test]
async fn a_subagent_may_only_list_them() {
    let lab = Lab::of(Antigravity, &[Antigravity]).await;
    let message = json!({ "session": OTHER, "message": "Go on." });
    let subagents = || beside(OTHER, SESSION);
    for (tool, given) in [(START_SESSION, task(json!({}))), (SEND_TO_SESSION, message)] {
        let told = lab.calls(tool, given, subagents()).await;
        assert_eq!((words(&told), &told["isError"]), (ONLY_MAIN, &json!(true)));
        assert_eq!(told.get("_meta"), None);
    }
    let told = lab.calls(LIST_SESSIONS, json!({}), subagents()).await;
    assert_eq!((words(&told), &told["isError"]), (NONE_OPEN, &json!(false)));
}

#[tokio::test]
async fn a_call_of_another_conversation_is_refused_at_once() {
    let lab = Lab::of(Antigravity, &[Antigravity]).await;
    for meta in [
        Value::Null,
        json!({ "progressToken": "7" }),
        beside(OTHER, OTHER),
        beside(SESSION, OTHER),
        // As Codex says it.
        meta("c-one", SESSION),
    ] {
        for tool in [START_SESSION, LIST_SESSIONS] {
            let told = lab.calls(tool, task(json!({})), meta.clone()).await;
            let expected = (UNKNOWN_CONVERSATION, &json!(true));
            assert_eq!((words(&told), &told["isError"]), expected, "{meta}");
        }
    }
}

/// Two calls for the same are two calls, each with an answer.
#[tokio::test]
async fn it_reaches_its_own_sub_sessions_alone() {
    let lab = Lab::of(Antigravity, &[Antigravity]).await;
    for _ in 0..2 {
        let told = lab.calls(LIST_SESSIONS, json!({}), own()).await;
        assert_eq!((words(&told), &told["isError"]), (NONE_OPEN, &json!(false)));
        let given = json!({ "session": OTHER, "message": "Go on." });
        let told = lab.calls(SEND_TO_SESSION, given, own()).await;
        let begins = "No open sub-session of this conversation has that id.";
        assert!(words(&told).starts_with(begins), "{told}");
    }
}

/// Others read what they always did.
#[tokio::test]
async fn the_agents_are_named_where_it_is_one_of_them() {
    for (agents, is_named) in [
        (vec![Codex], false),
        (vec![Claude, Codex], false),
        (vec![Codex, Antigravity], true),
        (vec![Claude, Codex, Antigravity], true),
    ] {
        let lab = Lab::of(Codex, &agents).await;
        let choice = lab.tools().agents().await;
        let told = settings_with(choice.as_ref()).instructions;
        assert_eq!(told.contains("Antigravity"), is_named, "{agents:?}");
        assert!(told.len() <= 240, "{told}");
        if !is_named {
            assert_eq!(told, SETTINGS.instructions);
        }
    }
}
