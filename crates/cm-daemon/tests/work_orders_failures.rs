//! When work orders go wrong, end to end with the simulated runtime and workers the test
//! plays: a run that fails for good, a worker that reports a usage limit, a run that fails
//! for a passing reason, and the daemon stopping or crashing mid-run.
//!
//! Run: `TMPDIR=/private/tmp/cmx/ cargo test -p cm-daemon --features fake --test
//! work_orders_failures` (a short TMPDIR: the daemon's socket lives there).
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;
mod work_orders_support;

use std::time::Duration;

use cm_proto::{TeamJobState, TeamWaitReason};
use serde_json::{Value, json};
use work_orders_support::tools::ask;
use work_orders_support::{Factory, Setup, session, task};

/// A run that fails right away fails its task (needs you: Main hears of it) and rests its
/// worker, so the queue does not fail task after task on it; other workers go on.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_that_fails_at_once_fails_its_task_and_rests_its_worker() {
    let mut factory = Factory::start(Setup::default()).await;
    let first = factory
        .create(json!([task(
            "breaks",
            "normal",
            factory.only(&[factory.alpha]),
            &[]
        )]))
        .await
        .remove(0);
    let mut run = factory.workers.take_job(&first.id).await;
    run.say_stderr("Error: something in the helper broke");
    run.exit(1);
    let failed = factory.until_state(&first.id, TeamJobState::Failed).await;
    let note = failed.note.clone().unwrap_or_default();
    assert!(!note.is_empty(), "it says why: {failed:#?}");
    let notes = factory.ok("team.notifications", Value::Null).await;
    assert!(
        notes
            .as_array()
            .unwrap()
            .iter()
            .any(|note| note["job"] == first.id.as_str() && note["kind"] == "failed"),
        "Main hears of it: {notes:#}"
    );
    let history = factory.history(&first.id).await;
    let last = history["entries"]
        .as_array()
        .unwrap()
        .last()
        .unwrap()
        .clone();
    assert_eq!(last["outcome"], "failed", "{history:#}");
    assert!(
        last["note"].as_str().is_some_and(|note| !note.is_empty()),
        "{history:#}"
    );

    let created = factory
        .create(json!([
            task("alpha-only", "normal", factory.only(&[factory.alpha]), &[]),
            task("anyone", "normal", Value::Null, &[]),
        ]))
        .await;
    let resting = factory
        .until(&created[0].id, "Alpha resting", |job| {
            job.waiting.as_ref().map(|waiting| waiting.reason)
                == Some(TeamWaitReason::WorkerResting)
        })
        .await;
    let waiting = resting.waiting.unwrap();
    assert_eq!(
        serde_json::to_value(waiting.rest).unwrap(),
        "start_failures",
        "{waiting:?}"
    );
    let until = waiting.until.expect("until when");
    let ahead = until.duration_since(jiff::Timestamp::now());
    assert!(
        ahead.as_secs_f64() > 30.0 && ahead.as_secs_f64() <= 61.0,
        "about a minute: {ahead:?}"
    );
    let mut other = factory.workers.take_job(&created[1].id).await;
    let job = factory.job(&created[1].id).await;
    assert_ne!(job.helper, Some(factory.alpha), "Alpha rests");
    other.start(&session());
    other.report("", "## Done\nDone.");
    factory
        .until_state(&created[1].id, TeamJobState::Review)
        .await;
    factory.stop().await;
}

/// A worker that reached its usage limit takes no new work until the limit resets: its task
/// waits for it (not failed), the others go to other workers, and once the limit resets it
/// works again.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_worker_at_its_usage_limit_is_skipped_until_the_limit_resets() {
    let mut factory = Factory::start(Setup::default()).await;
    let created = factory
        .create(json!([task(
            "limited",
            "normal",
            factory.only(&[factory.alpha]),
            &[]
        ),]))
        .await;
    let limited = created[0].id.clone();
    let mut run = factory.workers.take_job(&limited).await;
    let conversation = session();
    run.start(&conversation);
    let reset = jiff::Timestamp::now().as_second() + 20;
    run.say(
        json!({"type": "result", "subtype": "success", "is_error": false,
        "result": format!("Claude AI usage limit reached|{reset}"), "session_id": conversation}),
    );
    run.exit(0);
    let job = factory
        .until(&limited, "waiting for Alpha's limit", |job| {
            job.state == TeamJobState::Queued
                && job.waiting.as_ref().map(|waiting| waiting.reason)
                    == Some(TeamWaitReason::WorkerResting)
        })
        .await;
    let waiting = job.waiting.unwrap();
    assert_eq!(serde_json::to_value(waiting.rest).unwrap(), "quota");
    assert_eq!(waiting.until.map(|until| until.as_second()), Some(reset));
    let others = factory
        .create(json!([task("anyone", "normal", Value::Null, &[])]))
        .await;
    let mut other = factory.workers.take_job(&others[0].id).await;
    assert_ne!(factory.job(&others[0].id).await.helper, Some(factory.alpha));
    other.start(&session());
    other.report("", "## Done\nDone.");
    // After the reset, Alpha goes on with the same conversation.
    let mut again = factory.workers.take_job(&limited).await;
    assert_eq!(again.resumed(), Some(conversation.as_str()));
    again.start(&conversation);
    again.report(&conversation, "## Done\nDone after the reset.");
    factory.until_state(&limited, TeamJobState::Review).await;
    factory.stop().await;
}

/// A run that fails for a passing reason (the API overloaded) right after it starts is tried
/// again by itself, with the same worker, until it works; the task never fails and the
/// history keeps each try.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_start_that_fails_for_a_passing_reason_is_retried_until_it_works() {
    // Rests of a second rather than a minute: the tries come one after another.
    let mut factory = Factory::start(Setup {
        rest_unit: Duration::from_secs(1),
        ..Setup::default()
    })
    .await;
    let job = factory
        .create(json!([task(
            "flaky",
            "normal",
            factory.only(&[factory.alpha]),
            &[]
        )]))
        .await
        .remove(0);
    for _ in 0..2 {
        let mut run = factory.workers.take_job(&job.id).await;
        run.say(json!({"type": "result", "subtype": "success", "is_error": true,
            "result": "API Error: 529 {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"Overloaded\"}}"}));
        run.exit(1);
        run.until_ended().await;
        let now = factory.job(&job.id).await;
        assert_ne!(now.state, TeamJobState::Failed, "{now:#?}");
    }
    let mut run = factory.workers.take_job(&job.id).await;
    let conversation = session();
    run.start(&conversation);
    run.report(&conversation, "## Done\nWorked this time.");
    factory.until_state(&job.id, TeamJobState::Review).await;
    let history = factory.history(&job.id).await;
    let attempts = history["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["kind"] == "attempt")
        .count();
    assert_eq!(attempts, 3, "{history:#}");
    factory.stop().await;
}

/// A worker that keeps failing to start fails its task after the retries (needs you), and
/// Main hears of it once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_start_that_keeps_failing_gives_up_and_tells_main_once() {
    // Rests of a second rather than a minute: the tries come one after another.
    let mut factory = Factory::start(Setup {
        rest_unit: Duration::from_secs(1),
        ..Setup::default()
    })
    .await;
    let job = factory
        .create(json!([task(
            "never",
            "normal",
            factory.only(&[factory.alpha]),
            &[]
        )]))
        .await
        .remove(0);
    loop {
        let state = factory.job(&job.id).await.state;
        if state == TeamJobState::Failed {
            break;
        }
        let mut run = factory.workers.take_job(&job.id).await;
        run.say(
            json!({"type": "result", "subtype": "success", "is_error": true,
            "result": "API Error: 529 Overloaded"}),
        );
        run.exit(1);
        run.until_ended().await;
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    let notes = factory.ok("team.notifications", Value::Null).await;
    let failed = notes
        .as_array()
        .unwrap()
        .iter()
        .filter(|note| note["job"] == job.id.as_str() && note["kind"] == "failed")
        .count();
    assert_eq!(failed, 1, "{notes:#}");
    factory.stop().await;
}

/// A worker whose disk is full fails its task with a note saying whose disk it is (the
/// account's Linux, or this computer for an agent on it), and is not tried again by itself:
/// a new try would fail the same way until someone frees space.
#[tokio::test]
async fn an_organization_that_allows_only_an_older_claude_code_says_what_to_install() {
    let mut factory = Factory::start(Setup {
        rest_unit: Duration::from_secs(1),
        ..Setup::default()
    })
    .await;
    let created = factory
        .create(json!([task(
            "on-alpha",
            "normal",
            factory.only(&[factory.alpha]),
            &[]
        )]))
        .await;
    let job = &created[0].id;
    let mut run = factory.workers.take_job(job).await;
    run.say_stderr(
        "Claude Code 2.1.332 is newer than the maximum version (2.1.300) allowed by your \
         organization",
    );
    run.exit(1);
    let failed = factory.until_state(job, TeamJobState::Failed).await;
    assert_eq!(
        serde_json::to_value(failed.note_kind).unwrap(),
        "claude_did_not_start",
        "{failed:#?}"
    );
    let note = failed.note.unwrap_or_default();
    assert!(note.contains("Alpha"), "{note}");
    assert!(note.contains("`claude install 2.1.300`"), "{note}");
    assert!(
        !factory
            .workers
            .starts_within(job, Duration::from_secs(3))
            .await,
        "not tried again by itself"
    );
    factory.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_full_disk_fails_saying_whose_disk_and_is_not_tried_again() {
    let mut factory = Factory::start(Setup {
        rest_unit: Duration::from_secs(1),
        ..Setup::default()
    })
    .await;
    let created = factory
        .create(json!([
            task("on-alpha", "normal", factory.only(&[factory.alpha]), &[]),
            task("on-codex", "normal", json!({"kinds": ["codex"]}), &[]),
        ]))
        .await;
    let mut run = factory.workers.take_job(&created[0].id).await;
    run.say(
        json!({"type": "result", "subtype": "success", "is_error": true,
        "result": "Error: ENOSPC: no space left on device, write"}),
    );
    run.exit(1);
    let mut codex = factory.workers.take_job(&created[1].id).await;
    codex.say_stderr("fatal: No space left on device");
    codex.exit(1);
    // The note is in the app's language; whose disk it is shows either way: the helper's
    // sandbox (its Linux, named 沙箱 on screen since the rename), or this computer's.
    for (job, kind, is_sandbox) in [
        (&created[0].id, "disk_full", true),
        (&created[1].id, "agent_disk_full", false),
    ] {
        let failed = factory.until_state(job, TeamJobState::Failed).await;
        assert_eq!(
            serde_json::to_value(failed.note_kind).unwrap(),
            kind,
            "{failed:#?}"
        );
        let note = failed.note.unwrap_or_default();
        let says_sandbox = ["sandbox", "沙箱", "サンドボックス"]
            .iter()
            .any(|word| note.contains(word));
        assert_eq!(note.contains("Alpha"), is_sandbox, "{note}");
        assert_eq!(says_sandbox, is_sandbox, "{note}");
        assert!(!note.contains("Linux"), "the person reads sandbox: {note}");
        assert!(
            !factory
                .workers
                .starts_within(job, Duration::from_secs(3))
                .await,
            "{kind}: not tried again by itself"
        );
    }
    factory.stop().await;
}

/// Codex refuses the model its own settings choose (its plan lapsed, say): the task fails
/// once, saying so, and is not tried again by itself; trying it again asks by name for a
/// model Codex's sign-in still offers.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_codex_default_gives_way_to_a_model_its_sign_in_offers() {
    let mut factory = Factory::start(Setup {
        rest_unit: Duration::from_secs(1),
        ..Setup::default()
    })
    .await;
    factory.workers.offer_models(&json!([
        {"id": "gpt-6.1-sol", "displayName": "GPT-6.1 Sol", "isDefault": true,
         "supportedReasoningEfforts": [{"reasoningEffort": "max"}],
         "defaultReasoningEffort": "max"},
        {"id": "gpt-5.4", "displayName": "GPT-5.4", "isDefault": false,
         "supportedReasoningEfforts": [{"reasoningEffort": "low"}, {"reasoningEffort": "medium"}],
         "defaultReasoningEffort": "medium"}
    ]));
    let job = factory
        .create(json!([task(
            "on-codex",
            "normal",
            json!({"kinds": ["codex"]}),
            &[]
        )]))
        .await
        .remove(0);
    let mut run = factory.workers.take_job(&job.id).await;
    assert_eq!(run.option("-m"), None, "Codex's own default");
    let refused = json!({"type": "error", "status": 400, "error": {
        "type": "invalid_request_error",
        "message": "The 'gpt-6.1-sol' model is not supported when using Codex with a ChatGPT account.",
        "code": "model_not_found"
    }})
    .to_string();
    run.say(json!({"type": "turn.failed", "error": {"message": refused}}));
    run.exit(1);
    let failed = factory.until_state(&job.id, TeamJobState::Failed).await;
    assert_eq!(
        serde_json::to_value(failed.note_kind).unwrap(),
        "agent_model_refused",
        "{failed:#?}"
    );
    assert_eq!(failed.model.as_deref(), Some("gpt-5.4"), "{failed:#?}");
    assert!(
        failed
            .note
            .as_deref()
            .is_some_and(|note| note.contains("gpt-5.4")),
        "{failed:#?}"
    );
    assert!(
        !factory
            .workers
            .starts_within(&job.id, Duration::from_secs(3))
            .await,
        "not tried again by itself"
    );

    factory.ok("team.retry", json!({"job": job.id})).await;
    let mut again = factory.workers.take_job(&job.id).await;
    assert_eq!(again.option("-m"), Some("gpt-5.4"));
    assert_eq!(
        again.option("-c"),
        Some("model_reasoning_effort=\"medium\""),
        "the model's own effort, not the refused one's"
    );
    let conversation = session();
    again.start(&conversation);
    again.report(&conversation, "## Done\nDone with gpt-5.4.");
    factory.until_state(&job.id, TeamJobState::Review).await;
    factory.stop().await;
}

/// The daemon stops while tasks run on an account and on Codex: they pause and are kept; once
/// it is back they go on by themselves in their own conversations, and the history has the
/// interrupted run and the one that went on.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tasks_running_when_the_daemon_stops_go_on_in_their_conversations_after() {
    let mut factory = Factory::start(Setup::default()).await;
    let created = factory
        .create(json!([
            task("on-alpha", "normal", factory.only(&[factory.alpha]), &[]),
            task("on-codex", "normal", json!({"kinds": ["codex"]}), &[]),
        ]))
        .await;
    let mut conversations = Vec::new();
    let mut runs = Vec::new();
    for job in &created {
        let conversation = session();
        let mut run = factory.workers.take_job(&job.id).await;
        run.start(&conversation);
        factory
            .until(&job.id, "a conversation", |job| job.session.is_some())
            .await;
        conversations.push(conversation);
        runs.push(run);
    }
    factory.restart().await;
    for run in &runs {
        assert!(!run.is_alive(), "nothing runs past the daemon");
        assert!(
            run.signals().contains(&"INT".to_owned()),
            "{:?}",
            run.signals()
        );
    }
    for (job, conversation) in created.iter().zip(&conversations) {
        let mut again = factory.workers.take_job(&job.id).await;
        assert_eq!(
            again.resumed(),
            Some(conversation.as_str()),
            "{}",
            job.title
        );
        again.start(conversation);
        again.report(conversation, "## Done\nFinished after the restart.");
        factory.until_state(&job.id, TeamJobState::Review).await;
        let history = factory.history(&job.id).await;
        let runs: Vec<(&str, &str)> = history["entries"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|entry| entry["kind"] == "attempt")
            .map(|entry| {
                (
                    entry["cause"].as_str().unwrap(),
                    entry["outcome"].as_str().unwrap(),
                )
            })
            .collect();
        assert_eq!(
            runs,
            [("task", "paused"), ("continue", "review")],
            "{history:#}"
        );
    }
    factory.stop().await;
}

/// The daemon crashes while tasks run: when it is back, nothing of the old runs is left
/// working on the tasks, they go on in their own conversations, and the history shows the
/// run the crash ended.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tasks_running_when_the_daemon_crashes_go_on_and_keep_the_lost_run_in_history() {
    let mut factory = Factory::start(Setup::default()).await;
    let created = factory
        .create(json!([
            task("on-alpha", "normal", factory.only(&[factory.alpha]), &[]),
            task("on-codex", "normal", json!({"kinds": ["codex"]}), &[]),
        ]))
        .await;
    let mut conversations = Vec::new();
    let mut runs = Vec::new();
    for job in &created {
        let conversation = session();
        let mut run = factory.workers.take_job(&job.id).await;
        run.start(&conversation);
        factory
            .until(&job.id, "a conversation", |job| job.session.is_some())
            .await;
        conversations.push(conversation);
        runs.push(run);
    }
    factory.crash_and_restart().await;
    for (job, conversation) in created.iter().zip(&conversations) {
        let mut again = factory.workers.take_job(&job.id).await;
        assert_eq!(
            again.resumed(),
            Some(conversation.as_str()),
            "{}",
            job.title
        );
        for old in &runs {
            assert!(!old.is_alive(), "an old run still works on it");
        }
        again.start(conversation);
        again.report(conversation, "## Done\nFinished after the crash.");
        factory.until_state(&job.id, TeamJobState::Review).await;
        let history = factory.history(&job.id).await;
        let attempts = history["entries"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|entry| entry["kind"] == "attempt")
            .count();
        assert_eq!(
            attempts, 2,
            "the crashed run and the one after: {history:#}"
        );
        let lost = history["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["kind"] == "attempt")
            .unwrap();
        assert_eq!(lost["noteKind"], "interrupted", "{history:#}");
    }
    factory.stop().await;
}

/// What waits survives a restart as it was: the factory switch, a task in review, one sent
/// back, and an open question, which can still be answered after.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_waits_survives_a_restart_as_it_was() {
    let mut factory = Factory::start(Setup::default()).await;
    let created = factory
        .create(json!([
            task("in-review", "normal", factory.only(&[factory.alpha]), &[]),
            task("sent-back", "normal", factory.only(&[factory.alpha]), &[]),
            task("asking", "normal", factory.only(&[factory.beta]), &[]),
        ]))
        .await;
    let ids: Vec<String> = created.iter().map(|job| job.id.clone()).collect();
    let mut conversations = Vec::new();
    for id in &ids[..2] {
        let conversation = session();
        let mut run = factory.workers.take_job(id).await;
        run.start(&conversation);
        run.report(&conversation, "## Done\nDone.");
        factory.until_state(id, TeamJobState::Review).await;
        conversations.push(conversation);
    }
    let asking_session = session();
    let mut run = factory.workers.take_job(&ids[2]).await;
    run.start(&asking_session);
    let question = ask(&factory, &mut run, &ids[2], "owner").await;
    factory.set_factory(false).await;
    factory.send_back(&ids[1], "One more thing.").await;

    factory.restart().await;
    let settings = factory.ok("team.get", json!({"instance": "Main"})).await;
    assert_eq!(settings["factoryRunning"], false, "the switch stays off");
    assert_eq!(factory.job(&ids[0]).await.state, TeamJobState::Review);
    let back = factory.job(&ids[1]).await;
    assert_eq!(back.state, TeamJobState::ChangesRequested);
    assert_eq!(back.round, 1);
    let asking = factory.job(&ids[2]).await;
    assert_eq!(asking.state, TeamJobState::WaitingAnswer);
    assert_eq!(
        asking.question.as_ref().map(|open| open.id.as_str()),
        Some(question.as_str())
    );

    factory.set_factory(true).await;
    let mut again = factory.workers.take_job(&ids[1]).await;
    assert_eq!(again.resumed(), Some(conversations[1].as_str()));
    again.heard("One more thing.").await;
    again.start(&conversations[1]);
    again.report(&conversations[1], "## Done\nFixed.");
    factory
        .ok(
            "team.answer",
            json!({"job": ids[2], "question": question, "answer": "Use 8080."}),
        )
        .await;
    let mut answered = factory.workers.take_job(&ids[2]).await;
    assert_eq!(answered.resumed(), Some(asking_session.as_str()));
    answered.heard("Use 8080.").await;
    answered.start(&asking_session);
    answered.report(&asking_session, "## Done\nUsed 8080.");
    for id in &ids[1..] {
        factory.until_state(id, TeamJobState::Review).await;
    }
    factory.stop().await;
}
