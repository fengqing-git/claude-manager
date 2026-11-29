//! Cross review end to end (`docs/team-dispatch.md`〈交叉審查〉, part B2), with the simulated
//! runtime and workers the test plays: Alpha (Claude) codes a medium-risk task, Codex (another
//! engine) in 程式碼審查 reviews it, by the `review_verdict` tool or the last line of its
//! report, and 監工 hears of the task once the review passed; a review asking for changes sends
//! it back to Alpha by itself.
//!
//! Run: `TMPDIR=/private/tmp/cmx/ cargo test -p cm-daemon --features fake --test team_review`
//! (a short TMPDIR: the daemon's socket lives there).
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;
mod work_orders_support;

use cm_proto::{TeamJob, TeamJobState, TeamReviewVerdict};
use serde_json::{Value, json};
use work_orders_support::tools::TaskTools;
use work_orders_support::{Factory, Setup, session};

/// Main leads, Alpha codes, Codex reviews.
async fn team(factory: &Factory) -> String {
    let team = factory
        .ok(
            "teams.create",
            json!({"name": "Editor", "folders": [factory.repo.to_str().unwrap()], "withPresets": true}),
        )
        .await;
    let id = team["id"].as_str().unwrap().to_owned();
    for (role, worker) in [
        ("lead", json!({"account": factory.main})),
        ("coding", json!({"account": factory.alpha})),
        ("code_review", json!({"agent": factory.codex})),
    ] {
        factory
            .ok(
                "teams.setMembers",
                json!({"team": id, "role": role, "members": [{"worker": worker, "concurrency": 1}]}),
            )
            .await;
    }
    id
}

async fn create(factory: &Factory, team: &str, title: &str) -> TeamJob {
    let created = factory
        .ok(
            "teams.createTasks",
            json!({"team": team, "folder": factory.repo.to_str().unwrap(), "tasks": [
                {"title": title, "task": format!("Do {title}"), "role": "coding",
                 "risk": "medium", "criteria": "The parser reads every sample"},
            ]}),
        )
        .await;
    let mut jobs: Vec<TeamJob> = serde_json::from_value(created).unwrap();
    jobs.remove(0)
}

/// Alpha does the task: commits a file and reports.
async fn alpha_reports(factory: &mut Factory, id: &str, file: &str) {
    let mut run = factory.workers.take_job(id).await;
    let conversation = session();
    run.start(&conversation);
    factory.commit_in(&run.cwd, file, "Write the parser");
    run.report(&conversation, "## What I did\nWrote the parser.");
}

/// The review task of `id`'s open round, once it is out.
async fn review_task(factory: &Factory, id: &str) -> TeamJob {
    let reviewed = factory
        .until(id, "a review task", |job| {
            job.place
                .as_ref()
                .and_then(|place| place.flow.review.as_ref())
                .is_some_and(|link| link.job.is_some())
        })
        .await;
    let review = reviewed.place.unwrap().flow.review.unwrap().job.unwrap();
    factory.job(&review).await
}

async fn finished(factory: &Factory, id: &str) -> Vec<String> {
    let notes = factory.ok("team.notifications", Value::Null).await;
    notes
        .as_array()
        .unwrap()
        .iter()
        .filter(|note| note["job"] == id && note["kind"] == "finished")
        .map(|note| note["text"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_engine_reviews_first_and_the_lead_hears_of_a_pass() {
    let mut factory = Factory::start(Setup::default()).await;
    let team = team(&factory).await;
    let created = create(&factory, &team, "Parser").await;
    alpha_reports(&mut factory, &created.id, "parser.txt").await;

    let review = review_task(&factory, &created.id).await;
    assert_eq!(review.title, "Review \"Parser\"");
    let place = review.place.clone().unwrap();
    assert_eq!(place.role.as_deref(), Some("code_review"));
    assert_eq!(place.flow.reviews.as_ref().unwrap().job, created.id);
    assert!(place.placement.unwrap().is_pinned);
    let original = factory.job(&created.id).await;
    assert_eq!(original.state, TeamJobState::Review);
    let link = original.place.unwrap().flow.review.unwrap();
    assert_eq!(link.reviewer.name, "Codex");
    assert!(!link.same_engine);
    assert!(
        finished(&factory, &created.id).await.is_empty(),
        "監工 waits for the review"
    );

    let mut run = factory.workers.take_job(&review.id).await;
    assert!(run.is_codex(), "Codex reviews");
    let words = run.heard("Review the work of the task").await;
    assert!(words.contains("The parser reads every sample"), "{words}");
    assert!(words.contains("<review-data-"), "{words}");
    assert!(words.contains("VERDICT: PASS"), "{words}");
    let (job, token) = TaskTools::from_codex_args(&run.args);
    assert_eq!(job, review.id);
    let mut tools = TaskTools::connect(factory.daemon(), &job, &token).await;
    let given = tools
        .call(
            "review_verdict",
            json!({"verdict": "pass", "summary": "Reads every sample",
                "findings": [{"text": "A test for an empty file would help", "file": "parser.txt"}]}),
        )
        .await;
    assert_eq!(given["isError"], false, "{given}");
    let conversation = session();
    run.start(&conversation);
    run.report(&conversation, "Reviewed it; see my verdict.");

    let reviewed = factory
        .until(&created.id, "the verdict", |job| {
            job.place
                .as_ref()
                .and_then(|place| place.flow.review.as_ref())
                .is_some_and(|link| link.verdict.is_some())
        })
        .await;
    let link = reviewed.place.unwrap().flow.review.unwrap();
    assert_eq!(link.verdict, Some(TeamReviewVerdict::Pass));
    assert_eq!(link.job, None);
    assert_eq!(factory.job(&review.id).await.state, TeamJobState::Done);
    let told = finished(&factory, &created.id).await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].starts_with("Cross review by Codex (codex): passed."),
        "{}",
        told[0]
    );
    assert!(told[0].contains("A test for an empty file would help (parser.txt)"));
    let history = factory.history(&created.id).await;
    let entries = history["entries"].as_array().unwrap();
    let round = entries
        .iter()
        .find(|entry| entry["kind"] == "cross_review")
        .expect("a cross_review entry");
    assert_eq!(round["outcome"], "pass");
    assert_eq!(round["round"], 1);
    assert_eq!(round["summary"], "Reads every sample");
    assert_eq!(round["reviewer"]["name"], "Codex");
    factory.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn changes_go_back_to_the_author_and_the_same_reviewer_reviews_again() {
    let mut factory = Factory::start(Setup::default()).await;
    let team = team(&factory).await;
    let created = create(&factory, &team, "Parser").await;
    alpha_reports(&mut factory, &created.id, "parser.txt").await;
    let review = review_task(&factory, &created.id).await;
    let mut run = factory.workers.take_job(&review.id).await;
    let conversation = session();
    run.start(&conversation);
    run.report(
        &conversation,
        "Two problems.\n- It panics on an empty file\n- No test\nVERDICT: CHANGES",
    );

    // Back to Alpha by itself, in its own conversation.
    let mut again = factory.workers.take_job(&created.id).await;
    let words = again
        .heard("[Changes requested by a cross review - round 1]")
        .await;
    assert!(words.contains("It panics on an empty file"), "{words}");
    let sent = factory.job(&created.id).await;
    let escalation = sent
        .place
        .as_ref()
        .unwrap()
        .flow
        .escalation
        .clone()
        .unwrap();
    assert_eq!((escalation.level, escalation.rejections), (1, 1));
    assert!(finished(&factory, &created.id).await.is_empty());

    // Alpha fixes it; the same reviewer looks again.
    let conversation = session();
    again.start(&conversation);
    factory.commit_in(&again.cwd, "parser-test.txt", "Test the empty file");
    again.report(&conversation, "## What I did\nHandled empty files.");
    let second = factory
        .until(&created.id, "round 2", |job| {
            job.place
                .as_ref()
                .and_then(|place| place.flow.review.as_ref())
                .is_some_and(|link| link.round == 2 && link.job.is_some())
        })
        .await;
    let link = second.place.unwrap().flow.review.unwrap();
    assert_eq!(link.reviewer.name, "Codex", "the same reviewer");
    let next = factory.job(&link.job.unwrap()).await;
    let mut run = factory.workers.take_job(&next.id).await;
    let words = run.heard("What the last round found").await;
    assert!(words.contains("It panics on an empty file"), "{words}");
    let conversation = session();
    run.start(&conversation);
    run.report(&conversation, "Fixed.\nVERDICT: PASS");
    factory
        .until(&created.id, "passed", |job| {
            job.place
                .as_ref()
                .and_then(|place| place.flow.review.as_ref())
                .is_some_and(|link| link.verdict == Some(TeamReviewVerdict::Pass))
        })
        .await;
    let told = finished(&factory, &created.id).await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].starts_with("Cross review by Codex (codex): passed."));
    factory.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_task_the_team_does_not_review_goes_to_the_lead_at_once() {
    let mut factory = Factory::start(Setup::default()).await;
    let team = team(&factory).await;
    factory
        .client
        .call::<cm_proto::method::TeamsSetDispatchPolicy>(
            serde_json::from_value(json!({"team": team, "crossReview": "off"})).unwrap(),
        )
        .await
        .unwrap();
    let created = create(&factory, &team, "Parser").await;
    alpha_reports(&mut factory, &created.id, "parser.txt").await;
    factory.until_state(&created.id, TeamJobState::Review).await;
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(30);
    while finished(&factory, &created.id).await.is_empty() {
        assert!(tokio::time::Instant::now() < deadline, "監工 hears of it");
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let job = factory.job(&created.id).await;
    assert!(job.place.unwrap().flow.review.is_none(), "no review");
    factory.stop().await;
}
