//! Background acceptance end to end, with the simulated runtime and workers the test plays:
//! when tasks finish while the conversation that handed them out is not open, the daemon
//! resumes that conversation in Main (`claude -p --resume`, played by the test) with the news
//! of every task that finished close together, one review per conversation at a time; it
//! leaves a conversation an app window shows to the app, and holds while Main is stopped or
//! the factory is paused.
//!
//! Run: `TMPDIR=/private/tmp/cmx/ cargo test -p cm-daemon --features fake --test
//! work_orders_acceptance` (a short TMPDIR: the daemon's socket lives there). News waits 20
//! seconds for more before a review, so each case takes half a minute or more.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;
mod work_orders_support;

use std::time::Duration;

use cm_proto::TeamJobState;
use serde_json::{Value, json};
use tokio::time::Instant;
use work_orders_support::worker::Run;
use work_orders_support::{Factory, Setup, label, session, task};

/// How long news may wait before its review: 20 seconds to settle, and a pass every 15.
const REVIEW_WAIT: Duration = Duration::from_secs(60);

/// Main runs and wakes for every routine review at once (no digest), and `count` tasks for
/// Alpha, Beta and Codex in turn are handed out in a new conversation of Main's, whose id is
/// returned.
async fn handed_out(factory: &Factory, count: usize) -> (String, Vec<cm_proto::TeamJob>) {
    factory
        .ok(
            "team.setReviewPolicy",
            json!({"instance": "Main", "digestMinutes": 0}),
        )
        .await;
    handed_out_as_set(factory, count, &[]).await
}

/// The same with the review policy as it is; `risky` tasks (by index) are marked high-risk.
async fn handed_out_as_set(
    factory: &Factory,
    count: usize,
    risky: &[usize],
) -> (String, Vec<cm_proto::TeamJob>) {
    factory
        .ok("instance.start", json!({"instance": "Main", "wait": true}))
        .await;
    let workers = [
        factory.only(&[factory.alpha]),
        factory.only(&[factory.beta]),
        json!({"kinds": ["codex"]}),
    ];
    let tasks: Vec<Value> = (0..count)
        .map(|n| {
            let mut task = task(&format!("job-{n}"), "normal", workers[n % 3].clone(), &[]);
            if risky.contains(&n) {
                task["risk"] = json!("high");
            }
            task
        })
        .collect();
    let created = factory.create(Value::Array(tasks)).await;
    let conversation = session();
    for job in &created {
        factory
            .ok(
                "team.adopt",
                json!({"job": job.id, "instance": "Main", "conversation": conversation}),
            )
            .await;
    }
    (conversation, created)
}

/// The worker on `job` reports.
async fn finish(factory: &mut Factory, job: &str) {
    let mut run = factory.workers.take_job(job).await;
    let conversation = session();
    run.start(&conversation);
    run.report(&conversation, &format!("## Done\n{job} is done."));
    factory.until_state(job, TeamJobState::Review).await;
}

fn is_review_of(run: &Run, conversation: &str) -> bool {
    run.option("--resume") == Some(conversation)
        && !run.args.iter().any(|arg| arg == "--input-format")
}

async fn acceptance(factory: &Factory, conversation: &str) -> Option<Value> {
    factory
        .ok("team.acceptances", Value::Null)
        .await
        .as_array()
        .unwrap()
        .iter()
        .find(|acceptance| acceptance["conversation"] == conversation)
        .cloned()
}

async fn until_acceptance(
    factory: &Factory,
    conversation: &str,
    what: &str,
    reached: impl Fn(&Value) -> bool,
) -> Value {
    let deadline = Instant::now() + REVIEW_WAIT;
    loop {
        if let Some(found) = acceptance(factory, conversation)
            .await
            .filter(|found| reached(found))
        {
            return found;
        }
        assert!(
            Instant::now() < deadline,
            "the review never got {what}: {:#?}",
            acceptance(factory, conversation).await
        );
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Plays Main's Claude Code in a review: it takes the conversation, accepts every task the
/// news names (as its team tools would) and ends its turn.
async fn review(factory: &Factory, run: &mut Run, conversation: &str, jobs: &[&str]) {
    run.start(conversation);
    for job in jobs {
        factory.accept(job, "Reviewed in the background.").await;
    }
    run.say(
        json!({"type": "result", "subtype": "success", "is_error": false,
        "result": "Accepted them.", "session_id": conversation,
        "usage": {"input_tokens": 100, "output_tokens": 20}}),
    );
    run.exit(0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tasks_that_finish_together_are_reviewed_together_in_their_conversation() {
    let mut factory = Factory::start(Setup::default()).await;
    let (conversation, created) = handed_out(&factory, 3).await;
    for job in &created {
        finish(&mut factory, &job.id).await;
    }
    let mut run = factory
        .workers
        .take("the background review", |run| {
            is_review_of(run, &conversation)
        })
        .await;
    assert_eq!(run.cwd, factory.repo, "in the conversation's folder");
    for flag in ["-p", "--output-format", "--permission-mode"] {
        assert!(run.args.iter().any(|arg| arg == flag), "{:?}", run.args);
    }
    let message = run.heard("[Collaboration update]").await;
    for job in &created {
        assert!(
            message.contains(&label(job)) || message.contains(&job.id),
            "{message}"
        );
    }
    let running = until_acceptance(&factory, &conversation, "running", |found| {
        found["state"] == "running"
    })
    .await;
    let mut jobs: Vec<String> = serde_json::from_value(running["jobs"].clone()).unwrap();
    jobs.sort();
    let mut expected: Vec<String> = created.iter().map(|job| job.id.clone()).collect();
    expected.sort();
    assert_eq!(jobs, expected, "one review for all three");
    let ids: Vec<&str> = created.iter().map(|job| job.id.as_str()).collect();
    review(&factory, &mut run, &conversation, &ids).await;
    let done = until_acceptance(&factory, &conversation, "done", |found| {
        found["state"] == "done"
    })
    .await;
    assert!(done["endedAt"].is_string(), "{done:#}");
    for job in &created {
        assert_eq!(factory.job(&job.id).await.state, TeamJobState::Done);
    }
    // Nothing more waits, so nothing more runs.
    tokio::time::sleep(Duration::from_secs(25)).await;
    assert!(
        factory
            .workers
            .unclaimed()
            .iter()
            .all(|run| !is_review_of(run, &conversation)),
        "a second review with no news"
    );
    factory.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_conversation_a_window_shows_is_left_to_the_app() {
    let mut factory = Factory::start(Setup::default()).await;
    let (conversation, created) = handed_out(&factory, 1).await;
    factory
        .ok(
            "team.watching",
            json!({"viewer": "window-1", "conversations": [conversation]}),
        )
        .await;
    finish(&mut factory, &created[0].id).await;
    tokio::time::sleep(Duration::from_secs(30)).await;
    assert!(
        factory
            .workers
            .unclaimed()
            .iter()
            .all(|run| !is_review_of(run, &conversation)),
        "a review of a conversation the app shows"
    );
    // The window closes it: the news is reviewed in the background.
    factory
        .ok(
            "team.watching",
            json!({"viewer": "window-1", "conversations": []}),
        )
        .await;
    let mut run = factory
        .workers
        .take("the background review", |run| {
            is_review_of(run, &conversation)
        })
        .await;
    review(&factory, &mut run, &conversation, &[&created[0].id]).await;
    until_acceptance(&factory, &conversation, "done", |found| {
        found["state"] == "done"
    })
    .await;
    factory.stop().await;
}

/// While Main is stopped the news waits, and says why (a review never starts Main); once Main
/// runs again the review goes ahead. The same with the factory paused.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn news_waits_while_main_is_stopped_or_the_factory_is_paused() {
    let mut factory = Factory::start(Setup::default()).await;
    let (conversation, created) = handed_out(&factory, 2).await;
    factory
        .ok("instance.stop", json!({"instance": "Main", "force": false}))
        .await;
    finish(&mut factory, &created[0].id).await;
    let held = until_acceptance(&factory, &conversation, "held", |found| {
        found["state"] == "held"
    })
    .await;
    assert!(
        held["jobs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|job| job == created[0].id.as_str()),
        "{held:#}"
    );
    assert!(
        held["note"].as_str().is_some_and(|note| !note.is_empty()),
        "{held:#}"
    );
    assert_eq!(held["reason"], "main_account_stopped", "{held:#}");
    assert!(
        factory
            .workers
            .unclaimed()
            .iter()
            .all(|run| !is_review_of(run, &conversation)),
        "a review started Main"
    );
    factory
        .ok("instance.start", json!({"instance": "Main", "wait": true}))
        .await;
    let mut run = factory
        .workers
        .take("the background review", |run| {
            is_review_of(run, &conversation)
        })
        .await;
    review(&factory, &mut run, &conversation, &[&created[0].id]).await;
    until_acceptance(&factory, &conversation, "done", |found| {
        found["state"] == "done"
    })
    .await;

    factory.set_factory(false).await;
    finish(&mut factory, &created[1].id).await;
    let held = until_acceptance(&factory, &conversation, "held again", |found| {
        found["state"] == "held"
    })
    .await;
    assert!(
        held["note"].as_str().is_some_and(|note| !note.is_empty()),
        "{held:#}"
    );
    assert_eq!(held["reason"], "factory_paused", "{held:#}");
    factory.set_factory(true).await;
    let mut run = factory
        .workers
        .take("the background review", |run| {
            is_review_of(run, &conversation)
        })
        .await;
    review(&factory, &mut run, &conversation, &[&created[1].id]).await;
    until_acceptance(&factory, &conversation, "done", |found| {
        found["state"] == "done"
    })
    .await;
    factory.stop().await;
}

/// One review per conversation at a time: news that arrives while one runs waits for it to
/// end and then goes in a review of its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_review_per_conversation_at_a_time() {
    let mut factory = Factory::start(Setup::default()).await;
    let (conversation, created) = handed_out(&factory, 2).await;
    finish(&mut factory, &created[0].id).await;
    let mut first = factory
        .workers
        .take("the first review", |run| is_review_of(run, &conversation))
        .await;
    first.start(&conversation);
    finish(&mut factory, &created[1].id).await;
    tokio::time::sleep(Duration::from_secs(30)).await;
    assert!(
        factory
            .workers
            .unclaimed()
            .iter()
            .all(|run| !is_review_of(run, &conversation)),
        "two reviews of one conversation at once"
    );
    factory.accept(&created[0].id, "Fine.").await;
    first.say(
        json!({"type": "result", "subtype": "success", "is_error": false,
        "result": "Accepted.", "session_id": conversation}),
    );
    first.exit(0);
    let mut second = factory
        .workers
        .take("the second review", |run| is_review_of(run, &conversation))
        .await;
    let message = second.heard("[Collaboration update]").await;
    assert!(
        message.contains(&created[1].id) || message.contains(&label(&created[1])),
        "{message}"
    );
    review(&factory, &mut second, &conversation, &[&created[1].id]).await;
    until_acceptance(&factory, &conversation, "done", |found| {
        found["state"] == "done"
    })
    .await;
    factory.stop().await;
}

/// The loop guard: at most 20 background turns per conversation an hour, then the news waits
/// for the person (held, `loop_guard`). Each turn waits 20 seconds for news to settle, so this
/// takes about eight minutes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "slow: about eight minutes; run with --ignored"]
async fn the_loop_guard_holds_a_conversation_after_twenty_background_turns() {
    let mut factory = Factory::start(Setup {
        alpha: Some(3),
        ..Setup::default()
    })
    .await;
    let (conversation, created) = handed_out(&factory, 1).await;
    let job = created[0].id.clone();
    let worker_session = session();
    let mut run = factory.workers.take_job(&job).await;
    run.start(&worker_session);
    run.report(&worker_session, "## Done\nTry 0.");
    for turn in 0..20 {
        factory.until_state(&job, TeamJobState::Review).await;
        let mut review_run = factory
            .workers
            .take("a background review", |run| {
                is_review_of(run, &conversation)
            })
            .await;
        review_run.start(&conversation);
        // The main account sends it back each time: a loop that never ends by itself.
        factory
            .send_back(&job, &format!("Turn {turn}: not yet."))
            .await;
        review_run.say(
            json!({"type": "result", "subtype": "success", "is_error": false,
            "result": "Sent back.", "session_id": conversation}),
        );
        review_run.exit(0);
        let mut again = factory.workers.take_job(&job).await;
        again.start(&worker_session);
        again.report(&worker_session, &format!("## Done\nTry {}.", turn + 1));
    }
    let held = until_acceptance(&factory, &conversation, "held by the loop guard", |found| {
        found["state"] == "held"
    })
    .await;
    assert_eq!(held["reason"], "loop_guard", "{held:#}");
    tokio::time::sleep(Duration::from_secs(25)).await;
    assert!(
        factory
            .workers
            .unclaimed()
            .iter()
            .all(|run| !is_review_of(run, &conversation)),
        "a 21st background turn"
    );
    factory.stop().await;
}

/// Routine reviews wait for a digest (30 minutes by default) unless enough tasks wait; a task
/// marked high-risk wakes Main at once, and so does one whose check kept failing the same way
/// (needs you), which goes back to its worker only as many times as the policy allows.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn high_risk_and_needs_you_wake_main_at_once_while_routine_reviews_wait() {
    let mut factory = Factory::start(Setup::default()).await;
    factory
        .ok(
            "team.setProject",
            json!({"instance": "Main", "folder": factory.repo.to_str().unwrap(),
                "checkCommand": "echo 'the build is red'; exit 4"}),
        )
        .await;
    let policy = factory
        .ok("team.reviewPolicy", json!({"instance": "Main"}))
        .await;
    assert_eq!(policy["digestMinutes"], 30, "{policy:#}");
    assert_eq!(policy["checkRounds"], 3, "{policy:#}");
    let (routine, created) = handed_out_as_set(&factory, 1, &[]).await;
    let (risky, risky_jobs) = handed_out_as_set(&factory, 1, &[0]).await;
    assert_eq!(serde_json::to_value(risky_jobs[0].risk).unwrap(), "high");

    // A failing check: back to the worker twice by itself, then Main is asked (needs you).
    let worker = session();
    for round in 1..=3 {
        let mut run = factory.workers.take_job(&created[0].id).await;
        if round > 1 {
            assert_eq!(run.resumed(), Some(worker.as_str()));
            run.heard(&format!(
                "[The automatic check failed - round {}]",
                round - 1
            ))
            .await;
        }
        run.start(&worker);
        run.report(&worker, &format!("## Done\nTry {round}."));
        run.until_ended().await;
    }
    factory
        .until_state(&created[0].id, TeamJobState::Review)
        .await;
    let history = factory.history(&created[0].id).await;
    let last = history["entries"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .find(|entry| entry["kind"] == "check")
        .unwrap()
        .clone();
    assert_eq!(last["action"], "needs_you", "{history:#}");
    assert_eq!(last["streak"], 3, "{history:#}");
    let mut review_run = factory
        .workers
        .take("the review needs-you calls for", |run| {
            is_review_of(run, &routine)
        })
        .await;
    let message = review_run.heard("[Collaboration update]").await;
    assert!(message.contains("needs you"), "{message}");
    review(&factory, &mut review_run, &routine, &[&created[0].id]).await;

    // High risk, no check failure needed: the project's check is off for it.
    factory
        .ok(
            "team.setProject",
            json!({"instance": "Main", "folder": factory.repo.to_str().unwrap(), "checkCommand": ""}),
        )
        .await;
    finish(&mut factory, &risky_jobs[0].id).await;
    let mut risky_run = factory
        .workers
        .take("the review high risk calls for", |run| {
            is_review_of(run, &risky)
        })
        .await;
    review(&factory, &mut risky_run, &risky, &[&risky_jobs[0].id]).await;

    // A routine one waits for the digest.
    let (calm, calm_jobs) = handed_out_as_set(&factory, 1, &[]).await;
    finish(&mut factory, &calm_jobs[0].id).await;
    tokio::time::sleep(Duration::from_secs(45)).await;
    assert!(
        factory
            .workers
            .unclaimed()
            .iter()
            .all(|run| !is_review_of(run, &calm)),
        "a routine review did not wait for its digest"
    );
    factory.stop().await;
}
