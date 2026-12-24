//! A goal's 駕駛員 has members, never sub-sessions of its own: whichever of the sub-session tools
//! it uses, it is told so at once rather than left waiting.

use std::time::Duration;

use serde_json::{Value, json};

use crate::common::eventually;
use crate::support::{Crew, GOAL, Setup};

fn answer_to(sent: &[Value], id: &str) -> Option<Value> {
    sent.iter().find(|answer| answer["id"] == id).cloned()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_goals_conversation_has_no_sub_sessions_to_switch() {
    let crew = Crew::start(Setup::default()).await;
    let (_, work) = crew.mid_turn(GOAL).await;
    work.app_request("s-1", json!("sessionModel"), false);
    eventually(|| async { !work.sent("answer").is_empty() }).await;
    let answer = work.sent("answer").remove(0);
    assert_eq!(answer["id"], "s-1");
    assert_eq!(answer["decision"], "deny");
    let words = answer["message"].as_str().unwrap();
    let none = "Not switched: this conversation has no open sub-sessions.";
    assert!(words.starts_with(none), "{words}");
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_goals_conversation_hears_at_once_that_it_has_no_use_for_sub_sessions() {
    let crew = Crew::start(Setup::default()).await;
    let (_, work) = crew.mid_turn(GOAL).await;
    for (id, kind) in [
        ("a-1", "startSession"),
        ("a-2", "sessions"),
        ("a-3", "sessionMessage"),
    ] {
        work.app_request(id, json!(kind), false);
        eventually(|| async { answer_to(&work.sent("answer"), id).is_some() }).await;
        let answer = answer_to(&work.sent("answer"), id).unwrap();
        assert_eq!(answer["decision"], "deny", "{kind}");
        let words = answer["message"].as_str().unwrap();
        assert!(words.contains("belongs to a crew"), "{kind}: {words}");
    }
    // One Claude Code took back is nobody's to answer.
    work.app_request("a-4", json!("sessions"), true);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(answer_to(&work.sent("answer"), "a-4"), None);
    crew.stop().await;
}
