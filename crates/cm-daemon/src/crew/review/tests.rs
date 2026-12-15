// The fixture runs git and Mac paths.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use cm_proto::{CrewTaskState, CrewVerdict, SendBackCrewReview};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use crate::crew::tests::{Fixture, fixture};

fn done(conclusion: &str) -> Value {
    json!({"standing": "done", "conclusion": conclusion})
}

fn fix_then_merge() -> Value {
    json!({
        "standing": "done",
        "conclusion": "One thing to fix.",
        "verdict": "fix_then_merge",
        "comments": [{"file": "src/a.rs", "line": 3, "text": "Off by one.", "test": "a_test"}],
    })
}

async fn settled(fixture: &Fixture, review: &str, verdict: CrewVerdict) {
    fixture
        .until_that(review, |view| {
            view.state == CrewTaskState::Done
                && view
                    .review
                    .as_ref()
                    .is_some_and(|found| found.verdict == Some(verdict))
        })
        .await;
}

#[tokio::test(start_paused = true)]
async fn comments_go_to_the_author_and_the_fix_comes_back_to_the_reviewer() {
    let fixture = fixture().await;
    let (author, mut work) = fixture.playing("Front").await;
    fixture
        .member(&author, "report", done("Built it."))
        .await
        .unwrap();
    work.turn_ended("done").await;
    fixture.until(&author, CrewTaskState::Done).await;

    let review = fixture
        .start_with("Codex", json!({"review_of": author}))
        .await;
    let mut look = fixture.engines.next().await;
    assert_eq!(look.spec.task, review);
    look.started("s-2").await;
    let spec = fixture.crew.task_detail(&review).await.unwrap().spec;
    assert!(spec.contains(&format!("cm/{author}")), "{spec}");
    assert!(spec.contains("fix_then_merge"), "{spec}");
    fixture
        .member(&review, "report", fix_then_merge())
        .await
        .unwrap();
    look.turn_ended("reviewed").await;
    settled(&fixture, &review, CrewVerdict::FixThenMerge).await;

    fixture
        .lead(
            "send",
            json!({"from_review": review, "text": "Please fix it."}),
        )
        .await
        .unwrap();
    let (id, text, _) = work.message().await;
    assert!(
        text.starts_with("[Claude Manager] Review comments"),
        "{text}"
    );
    assert!(text.contains("1. src/a.rs:3: Off by one."), "{text}");
    assert!(text.contains("Failing test: a_test"), "{text}");
    assert!(
        text.ends_with("Note from the pilot:\nPlease fix it."),
        "{text}"
    );
    work.delivered(&id).await;
    let waiting = fixture.view(&review).await.review.unwrap();
    assert!(waiting.is_sent_back);

    fixture
        .member(&author, "report", done("Fixed it."))
        .await
        .unwrap();
    work.turn_ended("fixed").await;
    let (id, again, _) = look.message().await;
    assert!(again.contains("round 2 of 3"), "{again}");
    assert!(again.contains("Fixed it."), "{again}");
    look.delivered(&id).await;
    fixture.until_that(&review, |view| view.unread == 0).await;
    let view = fixture.until(&review, CrewTaskState::Working).await;
    let found = view.review.unwrap();
    assert_eq!(
        (found.round, found.verdict, found.is_sent_back),
        (2, None, false)
    );

    fixture
        .member(
            &review,
            "report",
            json!({"standing": "done", "conclusion": "Good.", "verdict": "ready"}),
        )
        .await
        .unwrap();
    look.turn_ended("looked").await;
    settled(&fixture, &review, CrewVerdict::Ready).await;
}

#[tokio::test(start_paused = true)]
async fn only_done_work_is_reviewed_and_only_reviews_send_comments() {
    let fixture = fixture().await;
    let (author, _run) = fixture.playing("Front").await;
    let refused = fixture
        .lead(
            "start",
            json!({"tasks": [{"title": "Look", "spec": "All.", "member": "Codex", "review_of": author}]}),
        )
        .await
        .unwrap();
    let error = refused["tasks"][0]["error"].as_str().unwrap();
    assert!(error.contains("not done"), "{error}");
    let params = SendBackCrewReview {
        task: author,
        comments: Vec::new(),
        note: Some("x".into()),
    };
    let error = fixture
        .crew
        .send_back(params, &crate::crew::actions::By::You)
        .await
        .unwrap_err();
    assert_eq!(error.param("reason"), Some("not_a_review"));
}
