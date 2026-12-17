//! Who closes a verification: one that goes with its author is closed in the name of whoever
//! closed the author, and only the person or 駕駛員 goes on without a verifier's verdict.

use std::future::Future;
use std::sync::Arc;

use cm_proto::{
    CloseCrewTask, CrewBatch, CrewBatchAction, CrewClosed, CrewClosedHow, CrewEventKind,
    CrewSpeaker, CrewTaskState, CrewTaskTarget, CrewVerifySkip, CrewVerifyState, PluginActor,
    TeamActor,
};
use pretty_assertions::assert_eq;

use super::{all_news, authored, busy, finish, merged, until_state, verification, verified};
use crate::crew::asker::{Asker, asking};
use crate::crew::engine::End;
use crate::crew::person;
use crate::crew::tests::{Fixture, fixture};

async fn as_plugin<F: Future>(work: F) -> F::Output {
    let tidy = Arc::new(PluginActor {
        id: "p-tidy".into(),
        slug: "tidy".into(),
        name: "Tidy".into(),
    });
    asking(Asker::Plugin(tidy), work).await
}

async fn as_person<F: Future>(work: F) -> F::Output {
    asking(Asker::Person, work).await
}

fn close(task: &str, how: CrewClosedHow) -> CloseCrewTask {
    CloseCrewTask {
        task: task.to_owned(),
        how,
        keep_worktree: false,
    }
}

/// A task of Front, done, whose verification waits for a seat of Codex's; its review.
async fn waiting_review(fixture: &Fixture) -> (String, String) {
    let (author, run) = authored(fixture).await;
    finish(fixture, &author, run, "Built it.").await;
    let verify = until_state(fixture, &author, CrewVerifyState::Waiting).await;
    (author, verify.review.unwrap())
}

/// How the review went with its author, and who its history says closed it: the history may
/// say so a moment after its state.
async fn went_with(fixture: &Fixture, review: &str) -> (CrewClosed, Option<CrewSpeaker>) {
    let closed = fixture.until(review, CrewTaskState::Closed).await;
    for _ in 0..200 {
        let history = fixture.crew.task_detail(review).await.unwrap().history;
        let event = history
            .iter()
            .rev()
            .find(|event| event.what == CrewEventKind::Closed);
        if let Some(event) = event {
            return (closed.closed.unwrap(), event.by);
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    panic!("{review}'s history never said it was closed");
}

#[tokio::test(start_paused = true)]
async fn an_author_a_plugin_closes_takes_its_verification_in_that_plugins_name() {
    let fixture = fixture().await;
    let _seats = busy(&fixture).await;
    let (author, review) = waiting_review(&fixture).await;
    as_plugin(person::close_task(
        &fixture.crew,
        close(&author, CrewClosedHow::Accepted),
    ))
    .await
    .unwrap();
    let (closed, by) = went_with(&fixture, &review).await;
    assert_eq!(closed.how, CrewClosedHow::Discarded);
    assert_eq!(closed.by, TeamActor::Plugin);
    assert_eq!(
        closed.plugin.map(|plugin| plugin.name).as_deref(),
        Some("Tidy")
    );
    assert_eq!(by, Some(CrewSpeaker::Plugin));
}

#[tokio::test(start_paused = true)]
async fn an_author_the_person_closes_takes_its_verification_in_their_name() {
    let fixture = fixture().await;
    let _seats = busy(&fixture).await;
    let (author, review) = waiting_review(&fixture).await;
    as_person(person::close_task(
        &fixture.crew,
        close(&author, CrewClosedHow::Kept),
    ))
    .await
    .unwrap();
    let (closed, by) = went_with(&fixture, &review).await;
    assert_eq!(closed.how, CrewClosedHow::Discarded);
    assert_eq!(closed.by, TeamActor::User);
    assert_eq!(closed.plugin, None);
    assert_eq!(by, Some(CrewSpeaker::You));
}

#[tokio::test(start_paused = true)]
async fn a_plugin_never_closes_a_verification_its_author_waits_for() {
    let fixture = fixture().await;
    let _seats = busy(&fixture).await;
    let (author, review) = waiting_review(&fixture).await;
    for how in [CrewClosedHow::Accepted, CrewClosedHow::Kept] {
        let refused = as_plugin(person::close_task(&fixture.crew, close(&review, how)))
            .await
            .unwrap_err();
        assert_eq!(refused.param("reason"), Some("only_the_person"));
    }
    let batch = CrewBatch {
        tasks: vec![review.clone()],
        action: CrewBatchAction::Close,
        text: None,
        how: Some(CrewClosedHow::Accepted),
        member: None,
    };
    let outcomes = as_plugin(person::batch(&fixture.crew, batch))
        .await
        .unwrap();
    assert_eq!(outcomes[0].reason.as_deref(), Some("only_the_person"));
    assert_eq!(fixture.view(&review).await.state, CrewTaskState::Waiting);
    assert_eq!(
        verification(&fixture, &author).await.state,
        CrewVerifyState::Waiting
    );
    assert_eq!(
        merged(&fixture, &author).await["reason"],
        crate::crew::review::VERIFYING
    );

    as_person(person::close_task(
        &fixture.crew,
        close(&review, CrewClosedHow::Accepted),
    ))
    .await
    .unwrap();
    let skip = until_state(&fixture, &author, CrewVerifyState::Skipped).await;
    assert_eq!(skip.skip, Some(CrewVerifySkip::Declined));
}

#[tokio::test(start_paused = true)]
async fn a_verification_a_plugin_stops_is_left_to_the_pilot_and_stays_open() {
    let fixture = fixture().await;
    let (author, review, look) = verified(&fixture).await;
    until_state(&fixture, &author, CrewVerifyState::Verifying).await;
    let target = CrewTaskTarget {
        task: review.clone(),
    };
    as_plugin(person::stop_task(&fixture.crew, target))
        .await
        .unwrap();
    look.end(End::Stopped);
    fixture.until(&review, CrewTaskState::Stopped).await;
    until_state(&fixture, &author, CrewVerifyState::WithLead).await;
    assert!(all_news(&fixture).await.contains("needs your judgment"));
    let refused = as_plugin(person::close_task(
        &fixture.crew,
        close(&review, CrewClosedHow::Accepted),
    ))
    .await
    .unwrap_err();
    assert_eq!(refused.param("reason"), Some("only_the_person"));
    assert_eq!(fixture.view(&review).await.state, CrewTaskState::Stopped);
    assert_eq!(
        verification(&fixture, &author).await.state,
        CrewVerifyState::WithLead
    );
}
