//! A goal's handover page: where the goal stands, from the crew's own state.

use std::sync::Arc;

use cm_proto::{AnswerCrewAsk, CrewTask, CrewTaskState};
use pretty_assertions::assert_eq;
use serde_json::json;

use super::fixture;
use crate::crew::engine::{End, Input};
use crate::crew::git::{Cleaned, Merged};

fn ids(tasks: &[CrewTask]) -> Vec<String> {
    tasks.iter().map(|task| task.id.clone()).collect()
}

#[tokio::test(start_paused = true)]
async fn the_page_says_what_the_goal_stands_on_and_what_was_settled_today() {
    let fixture = fixture().await;
    let (merged, run) = fixture.playing("Front").await;
    fixture
        .member(
            &merged,
            "report",
            json!({"outcome": "succeeded", "summary": "x"}),
        )
        .await
        .unwrap();
    run.turn_ended("bye").await;
    fixture.until(&merged, CrewTaskState::Done).await;
    *fixture.places.merges.lock().unwrap() = vec![Ok(Merged::Done {
        commit: "c".repeat(40),
        cleaned: Cleaned::GONE,
    })];
    let crew = Arc::clone(&fixture.crew);
    let (goal, id) = (fixture.goal.clone(), merged.clone());
    let merging = tokio::spawn(async move {
        crew.call_lead_tool(&goal, "merge", json!({"tasks": [id]}))
            .await
    });
    let mut run = run;
    assert!(matches!(run.heard().await, Input::Stop));
    run.end(End::Stopped);
    let answer = merging.await.unwrap().unwrap();
    assert_eq!(answer["results"][0]["result"], "merged");

    let (done, done_run) = fixture.playing("Front").await;
    let report = json!({"outcome": "succeeded", "summary": "y"});
    fixture.member(&done, "report", report).await.unwrap();
    done_run.turn_ended("bye").await;
    fixture.until(&done, CrewTaskState::Done).await;
    let (working, _run) = fixture.playing("Codex").await;
    let question = json!({"question": "Which way?", "options": ["Left", "Right"]});
    fixture.lead("ask_user", question).await.unwrap();
    let timer = json!({"after_minutes": 30, "label": "look at the deploy"});
    fixture.lead("watch", timer).await.unwrap();

    let page = fixture.crew.handover(&fixture.goal).await.unwrap();
    assert_eq!(ids(&page.tasks), [working.clone(), done.clone()]);
    let merges: Vec<&str> = page
        .merged
        .iter()
        .map(|merge| merge.task.as_str())
        .collect();
    assert_eq!(merges, [merged.as_str()]);
    assert_eq!((page.asks.len(), page.watches.len()), (1, 1));
    assert!(page.answered.is_empty() && page.notes.is_empty() && page.planned.is_none());
    let text = fixture.crew.handover_text(&fixture.goal).await;
    // What waits for the lead comes before what goes on by itself.
    let order = [
        format!("Tasks done, not closed:\n- {done} "),
        "Waiting for the person:\n- you asked with ask_user".to_owned(),
        "Which way?".to_owned(),
        format!("Tasks at work:\n- {working} "),
        "You watch (timers too):".to_owned(),
        "look at the deploy".to_owned(),
        format!("Merged today:\n- {merged} "),
    ];
    let mut from = 0;
    for words in &order {
        let found = text[from..].find(words.as_str());
        assert!(found.is_some(), "{words:?} after {from}: {text}");
        from += found.unwrap_or_default();
    }

    let answered = AnswerCrewAsk {
        goal: fixture.goal.clone(),
        ask: page.asks[0].id.clone(),
        answer: "Left".into(),
    };
    fixture.crew.answer_ask(answered).await.unwrap();
    let page = fixture.crew.handover(&fixture.goal).await.unwrap();
    assert!(page.asks.is_empty());
    let settled: Vec<(&str, Option<&str>)> = page
        .answered
        .iter()
        .map(|answer| (answer.text.as_str(), answer.answer.as_deref()))
        .collect();
    assert_eq!(settled, [("Which way?", Some("Left"))]);
    let text = fixture.crew.handover_text(&fixture.goal).await;
    assert!(
        text.contains("The person answered today:\n- your question “Which way?”: answered “Left”"),
        "{text}"
    );
    assert!(fixture.crew.handover("oxyz99").await.is_err());
    assert_eq!(fixture.crew.handover_text("oxyz99").await, "");
}
