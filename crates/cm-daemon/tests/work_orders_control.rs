//! Cancelling and deleting work orders in every state they can be in, with the simulated
//! runtime and workers the test plays: what each call does to the task, to its run and to its
//! history, and what a refusal says.
//!
//! Run: `TMPDIR=/private/tmp/cmx/ cargo test -p cm-daemon --features fake --test
//! work_orders_control` (a short TMPDIR: the daemon's socket lives there).
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;
mod work_orders_support;

use std::time::Duration;

use cm_proto::{ErrorCode, TeamJobState, TeamWaitReason};
use serde_json::{Value, json};
use work_orders_support::tools::ask;
use work_orders_support::worker::Run;
use work_orders_support::{Factory, Setup, session, task};

/// Creates a task for Alpha and returns its id, with its run said to have started once it
/// runs.
async fn on_alpha(factory: &mut Factory, title: &str) -> (String, Option<Run>) {
    let job = factory
        .create(json!([task(
            title,
            "normal",
            factory.only(&[factory.alpha]),
            &[]
        )]))
        .await
        .remove(0);
    let settings = factory.ok("team.get", json!({"instance": "Main"})).await;
    if settings["factoryRunning"] == false {
        return (job.id, None);
    }
    let mut run = factory.workers.take_job(&job.id).await;
    run.start(&session());
    factory
        .until(&job.id, "a conversation", |job| job.session.is_some())
        .await;
    (job.id, Some(run))
}

async fn delete(factory: &Factory, id: &str, cancel: bool) -> Value {
    factory
        .ok("team.delete", json!({"jobs": [id], "cancel": cancel}))
        .await
}

fn refusal(deleted: &Value) -> Option<&str> {
    deleted["refused"][0]["reason"].as_str()
}

async fn is_gone(factory: &Factory, id: &str) -> bool {
    let history = factory.call("team.history", json!({"job": id})).await;
    matches!(history, Err(error) if error.code == ErrorCode::NotFound)
        && factory.jobs().await.iter().all(|job| job.id != id)
}

async fn report(factory: &Factory, id: &str, mut run: Run) {
    run.report("", "## Done\nDone.");
    factory.until_state(id, TeamJobState::Review).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancel_and_delete_do_what_each_state_allows() {
    let mut factory = Factory::start(Setup {
        alpha: Some(3),
        ..Setup::default()
    })
    .await;

    // Waiting, never started.
    factory.set_factory(false).await;
    let (queued, _) = on_alpha(&mut factory, "queued").await;
    let cancelled = factory.ok("team.cancel", json!({"job": queued})).await;
    assert_eq!(cancelled["state"], "cancelled");
    let again = factory.call("team.cancel", json!({"job": queued})).await;
    assert_eq!(
        again.unwrap_err().code,
        ErrorCode::InvalidRequest,
        "finished already"
    );
    assert_eq!(
        delete(&factory, &queued, false).await["deleted"],
        json!([queued])
    );
    assert!(is_gone(&factory, &queued).await);
    let (waiting, _) = on_alpha(&mut factory, "deleted-while-waiting").await;
    assert_eq!(
        delete(&factory, &waiting, false).await["deleted"],
        json!([waiting])
    );
    assert!(is_gone(&factory, &waiting).await);
    factory.set_factory(true).await;

    // Working: deleting it needs `cancel`; cancelling ends the run.
    let (working, run) = on_alpha(&mut factory, "working").await;
    let run = run.unwrap();
    let refused = delete(&factory, &working, false).await;
    assert_eq!(refusal(&refused), Some("running"), "{refused:#}");
    assert!(run.is_alive());
    factory.ok("team.cancel", json!({"job": working})).await;
    assert_eq!(run.until_ended().await, 143);
    assert_eq!(run.signals(), ["TERM"]);
    factory.until_state(&working, TeamJobState::Cancelled).await;
    let history = factory.history(&working).await;
    let last = history["entries"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(
        (last["kind"].as_str(), last["outcome"].as_str()),
        (Some("attempt"), Some("cancelled"))
    );
    assert_eq!(
        delete(&factory, &working, false).await["deleted"],
        json!([working])
    );

    let (working, run) = on_alpha(&mut factory, "deleted-while-working").await;
    let run = run.unwrap();
    let deleted = delete(&factory, &working, true).await;
    assert_eq!(deleted["deleted"], json!([working]), "{deleted:#}");
    assert_eq!(run.until_ended().await, 143, "it was cancelled first");
    assert!(is_gone(&factory, &working).await);

    // Pausing at the end of a step: still running.
    let (pausing, run) = on_alpha(&mut factory, "pausing").await;
    let mut run = run.unwrap();
    run.step("s1", "sleep 100");
    factory
        .until(&pausing, "a step", |job| job.step.is_some())
        .await;
    let paused = factory.ok("team.pause", json!({"job": pausing})).await;
    assert_eq!(paused["state"], "pausing");
    let refused = delete(&factory, &pausing, false).await;
    assert_eq!(refusal(&refused), Some("running"), "{refused:#}");
    factory.ok("team.cancel", json!({"job": pausing})).await;
    assert_eq!(run.until_ended().await, 143);
    factory.until_state(&pausing, TeamJobState::Cancelled).await;

    // Paused: nothing runs; cancelling and deleting need nothing more.
    let (paused, run) = on_alpha(&mut factory, "paused").await;
    let run = run.unwrap();
    factory.ok("team.pause", json!({"job": paused})).await;
    assert_eq!(run.until_ended().await, 130);
    factory.until_state(&paused, TeamJobState::Paused).await;
    let cancelled = factory.ok("team.cancel", json!({"job": paused})).await;
    assert_eq!(cancelled["state"], "cancelled");
    let (paused, run) = on_alpha(&mut factory, "deleted-while-paused").await;
    factory.ok("team.pause", json!({"job": paused})).await;
    run.unwrap().until_ended().await;
    factory.until_state(&paused, TeamJobState::Paused).await;
    assert_eq!(
        delete(&factory, &paused, false).await["deleted"],
        json!([paused])
    );

    // Waiting for review.
    let (review, run) = on_alpha(&mut factory, "review").await;
    report(&factory, &review, run.unwrap()).await;
    let cancelled = factory.ok("team.cancel", json!({"job": review})).await;
    assert_eq!(cancelled["state"], "cancelled");
    let (review, run) = on_alpha(&mut factory, "deleted-in-review").await;
    report(&factory, &review, run.unwrap()).await;
    assert_eq!(
        delete(&factory, &review, false).await["deleted"],
        json!([review])
    );

    // Sent back and waiting for its worker.
    let (back, run) = on_alpha(&mut factory, "changes-requested").await;
    report(&factory, &back, run.unwrap()).await;
    factory.set_factory(false).await;
    factory.send_back(&back, "Again.").await;
    let job = factory.job(&back).await;
    assert_eq!(job.state, TeamJobState::ChangesRequested);
    assert_eq!(
        job.waiting.as_ref().map(|waiting| waiting.reason),
        Some(TeamWaitReason::FactoryPaused)
    );
    let cancelled = factory.ok("team.cancel", json!({"job": back})).await;
    assert_eq!(cancelled["state"], "cancelled");
    factory.set_factory(true).await;
    assert!(
        !factory
            .workers
            .starts_within(&back, Duration::from_secs(1))
            .await,
        "a cancelled task never starts again"
    );

    // Waiting for an answer to its worker's question: nothing runs.
    let (asking, run) = on_alpha(&mut factory, "waiting-answer").await;
    let mut run = run.unwrap();
    ask(&factory, &mut run, &asking, "owner").await;
    let cancelled = factory.ok("team.cancel", json!({"job": asking})).await;
    assert_eq!(cancelled["state"], "cancelled");
    assert!(
        cancelled.get("question").is_none(),
        "the question goes with it: {cancelled:#}"
    );
    let late = factory
        .call(
            "team.answer",
            json!({"job": asking, "question": "any", "answer": "Too late."}),
        )
        .await;
    assert!(late.is_err(), "a cancelled task takes no answer");
    let (asking, run) = on_alpha(&mut factory, "deleted-waiting-answer").await;
    let mut run = run.unwrap();
    ask(&factory, &mut run, &asking, "owner").await;
    assert_eq!(
        delete(&factory, &asking, false).await["deleted"],
        json!([asking])
    );
    assert!(is_gone(&factory, &asking).await);

    // Accepted: finished, so it cannot be cancelled, but it can be deleted.
    let (done, run) = on_alpha(&mut factory, "done").await;
    report(&factory, &done, run.unwrap()).await;
    factory.accept(&done, "Fine.").await;
    let refused = factory.call("team.cancel", json!({"job": done})).await;
    assert_eq!(refused.unwrap_err().code, ErrorCode::InvalidRequest);
    assert_eq!(
        delete(&factory, &done, false).await["deleted"],
        json!([done])
    );

    // Failed: the same. Last, since a quick failure rests Alpha.
    let (failed, run) = on_alpha(&mut factory, "failed").await;
    let mut run = run.unwrap();
    run.say_stderr("error: something broke");
    run.exit(1);
    factory.until_state(&failed, TeamJobState::Failed).await;
    let refused = factory.call("team.cancel", json!({"job": failed})).await;
    assert_eq!(refused.unwrap_err().code, ErrorCode::InvalidRequest);
    let accepted = factory.accept(&failed, "Done by hand.").await;
    assert_eq!(
        accepted.state,
        TeamJobState::Done,
        "a failed task may be accepted"
    );
    assert_eq!(
        delete(&factory, &failed, false).await["deleted"],
        json!([failed])
    );

    // Unknown tasks are refused one by one.
    let unknown = delete(&factory, "t0000", false).await;
    assert_eq!(refusal(&unknown), Some("not_found"));
    factory.stop().await;
}

/// Cancelling a task that never started leaves a trace in its history: who cancelled it and
/// when. Today the history of such a task ends at `created`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cancelling_a_waiting_task_is_kept_in_its_history() {
    let mut factory = Factory::start(Setup {
        factory_running: false,
        ..Setup::default()
    })
    .await;
    let (queued, _) = on_alpha(&mut factory, "queued").await;
    factory.ok("team.cancel", json!({"job": queued})).await;
    let history = factory.history(&queued).await;
    let entries = history["entries"].as_array().unwrap();
    assert!(entries.len() > 1, "only {history:#}");
    let last = entries.last().unwrap().to_string();
    assert!(last.contains("cancel"), "{history:#}");
    factory.stop().await;
}

/// A task waits for the tasks it depends on to be accepted. A dependency that was cancelled
/// (never accepted) must not count as accepted once it is gone: neither when the person
/// deletes it, nor when the daemon clears old finished tasks (it keeps 50 per main account).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dependency_that_was_never_accepted_does_not_count_as_accepted_once_gone() {
    let mut factory = Factory::start(Setup {
        factory_running: false,
        ..Setup::default()
    })
    .await;
    let created = factory
        .create(json!([
            task("pruned-dependency", "normal", Value::Null, &[]),
            task("waits-for-pruned", "low", Value::Null, &["#1".to_owned()]),
            task("deleted-dependency", "normal", Value::Null, &[]),
            task("waits-for-deleted", "low", Value::Null, &["#3".to_owned()]),
        ]))
        .await;
    let ids: Vec<String> = created.iter().map(|job| job.id.clone()).collect();
    factory.ok("team.cancel", json!({"job": ids[0]})).await;
    factory.ok("team.cancel", json!({"job": ids[2]})).await;
    assert_eq!(
        delete(&factory, &ids[2], false).await["deleted"],
        json!([ids[2]])
    );
    // Fifty-one newer finished tasks push the cancelled dependency out.
    let fillers: Vec<Value> = (0..51)
        .map(|n| task(&format!("filler-{n}"), "normal", Value::Null, &[]))
        .collect();
    for filler in factory.create(Value::Array(fillers)).await {
        factory.ok("team.cancel", json!({"job": filler.id})).await;
    }
    let (last, run) = {
        factory.set_factory(true).await;
        let job = factory
            .create(json!([task(
                "last",
                "high",
                factory.only(&[factory.alpha]),
                &[]
            )]))
            .await
            .remove(0);
        let run = factory.workers.take_job(&job.id).await;
        (job.id, run)
    };
    let mut run = run;
    run.start(&session());
    report(&factory, &last, run).await;
    factory.accept(&last, "Fine.").await;
    for (waiting, on) in [(&ids[1], "the pruned one"), (&ids[3], "the deleted one")] {
        assert!(
            !factory
                .workers
                .starts_within(waiting, Duration::from_secs(2))
                .await,
            "it started although {on} was never accepted: {:#?}",
            factory.job(waiting).await
        );
    }
    factory.stop().await;
}
