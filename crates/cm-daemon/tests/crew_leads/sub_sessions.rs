//! A goal's 駕駛員 has members, never sub-sessions of its own: asked to switch the model of some,
//! it is told so at once rather than left waiting.

use serde_json::json;

use crate::common::eventually;
use crate::support::{Crew, GOAL, Setup};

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
