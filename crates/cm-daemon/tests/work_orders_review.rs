//! Reviewing work orders end to end, with the simulated runtime and workers the test plays:
//! sending back to the same worker and conversation round after round, handing a task to
//! another worker, the project's check command (驗收指令) and a worker's questions.
//!
//! Run: `TMPDIR=/private/tmp/cmx/ cargo test -p cm-daemon --features fake --test
//! work_orders_review` (a short TMPDIR: the daemon's socket lives there).
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;
mod work_orders_support;

use cm_proto::TeamJobState;
use serde_json::{Value, json};
use work_orders_support::tools::ask;
use work_orders_support::{Factory, Setup, git, session, task};

/// Twice sent back and then accepted, on an account and on Codex: each round goes to the same
/// worker, in the same worktree and conversation, with the feedback quoted and the commits so
/// far; the history holds every run and review in order.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_task_sent_back_continues_with_its_worker_round_after_round() {
    let mut factory = Factory::start(Setup::default()).await;
    let created = factory
        .create(json!([
            task("on-alpha", "normal", factory.only(&[factory.alpha]), &[]),
            task("on-codex", "normal", json!({"kinds": ["codex"]}), &[]),
        ]))
        .await;
    for job in &created {
        let id = job.id.clone();
        let conversation = session();
        let mut run = factory.workers.take_job(&id).await;
        let worktree = run.cwd.clone();
        run.start(&conversation);
        let mut commits = vec![factory.commit_in(&worktree, "one.txt", "First try")];
        run.report(&conversation, "## Done\nFirst try.");
        factory.until_state(&id, TeamJobState::Review).await;
        for round in 1..=2u32 {
            let feedback = format!("Round {round}: the test still fails.\nSee `cargo test`.");
            let back = factory.send_back(&id, &feedback).await;
            assert_eq!(back.round, round);
            let mut again = factory.workers.take_job(&id).await;
            assert_eq!(
                again.resumed(),
                Some(conversation.as_str()),
                "{}",
                job.title
            );
            assert_eq!(again.cwd, worktree, "the same worktree");
            let words = again
                .heard(&format!(
                    "[Changes requested by the main account - review {round}]"
                ))
                .await;
            assert!(words.contains("> See `cargo test`."), "{words}");
            let listed: Vec<&str> = words
                .lines()
                .skip_while(|line| !line.starts_with("Your commits so far"))
                .skip(1)
                .take_while(|line| line.starts_with("- "))
                .collect();
            let newest_first: Vec<String> = commits.iter().rev().cloned().collect();
            assert_eq!(listed.len(), commits.len(), "{words}");
            for (line, sha) in listed.iter().zip(&newest_first) {
                assert!(line.starts_with(&format!("- {sha} ")), "{words}");
            }
            again.start(&conversation);
            commits.push(factory.commit_in(
                &worktree,
                &format!("fix{round}.txt"),
                &format!("Fix round {round}"),
            ));
            again.report(&conversation, &format!("## Done\nFixed round {round}."));
            factory.until_state(&id, TeamJobState::Review).await;
        }
        let accepted = factory.accept(&id, "Merged.").await;
        assert_eq!(accepted.state, TeamJobState::Done);
        assert_eq!(accepted.round, 2);

        let history = factory.history(&id).await;
        let entries = history["entries"].as_array().unwrap();
        let shape: Vec<String> = entries
            .iter()
            .map(|entry| {
                format!(
                    "{} {}",
                    entry["kind"].as_str().unwrap(),
                    entry["cause"]
                        .as_str()
                        .or(entry["verdict"].as_str())
                        .unwrap_or("")
                )
            })
            .collect();
        assert_eq!(
            shape,
            [
                "created ",
                "attempt task",
                "review sent_back",
                "attempt fix",
                "review sent_back",
                "attempt fix",
                "review accepted"
            ],
            "{history:#}"
        );
        for (index, round) in [(2, 1), (4, 2), (6, 3)] {
            assert_eq!(entries[index]["round"], round, "{history:#}");
            // The commit that was reviewed is the branch's newest then.
            assert_eq!(
                entries[index]["commit"],
                commits[round - 1].as_str(),
                "{history:#}"
            );
        }
        for (index, answers) in [(3, 1), (5, 2)] {
            assert_eq!(entries[index]["answers"], answers);
            assert_eq!(entries[index]["session"], conversation.as_str());
            assert_eq!(entries[index]["worker"], entries[1]["worker"]);
            assert_eq!(entries[index]["head"], commits[answers].as_str());
        }
        assert_eq!(entries[1]["head"], commits[0].as_str());
        assert_eq!(entries[6]["text"], "Merged.");
    }
    factory.restart().await;
    // What was kept survives a restart unchanged.
    for job in &created {
        let history = factory.history(&job.id).await;
        assert_eq!(history["entries"].as_array().unwrap().len(), 7);
    }
    factory.stop().await;
}

/// A task that cannot go on with its worker goes to another one, which takes over in the same
/// worktree, branch and conversation, told who worked on it (`docs/delegation.md`〈交接〉: 手動換人
/// keeps all three); the history says who it left.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reassigned_task_goes_on_with_another_worker_in_its_conversation() {
    let factory = Factory::start(Setup::default()).await;
    let mut factory = factory;
    let job = factory
        .create(json!([task(
            "move-me",
            "normal",
            factory.only(&[factory.alpha]),
            &[]
        )]))
        .await
        .remove(0);
    let conversation = session();
    let mut run = factory.workers.take_job(&job.id).await;
    run.start(&conversation);
    let sha = factory.commit_in(&run.cwd, "half.txt", "Half done");
    run.report(&conversation, "## Done\nHalf of it.");
    let before = factory.until_state(&job.id, TeamJobState::Review).await;
    factory.set_factory(false).await;
    factory.send_back(&job.id, "Finish the other half.").await;
    let reassigned = factory
        .ok(
            "team.reassign",
            json!({"job": job.id, "eligibility": {"accounts": [factory.beta]}}),
        )
        .await;
    assert_eq!(reassigned["state"], "changes_requested", "{reassigned:#}");
    assert!(reassigned.get("helper").is_none(), "{reassigned:#}");
    factory.set_factory(true).await;
    let mut next = factory.workers.take_job(&job.id).await;
    assert_eq!(
        next.resumed(),
        Some(conversation.as_str()),
        "the conversation comes along"
    );
    assert_eq!(next.cwd, run.cwd, "the same worktree");
    let words = next.heard("[Handed over from Alpha to Beta]").await;
    assert!(words.contains("Finish the other half."), "{words}");
    let log = git(&next.cwd, &["log", "--format=%h", "-n", "5"]);
    assert!(
        log.lines().any(|line| line == sha),
        "its commits are there: {log}"
    );
    let moved = factory.job(&job.id).await;
    assert_eq!(moved.helper, Some(factory.beta));
    assert_eq!(moved.branch, before.branch, "the same branch");
    next.start(&conversation);
    next.report(&conversation, "## Done\nAll of it.");
    factory.until_state(&job.id, TeamJobState::Review).await;
    let history = factory.history(&job.id).await;
    let kinds: Vec<&str> = history["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["kind"].as_str().unwrap())
        .collect();
    assert_eq!(
        kinds,
        ["created", "attempt", "review", "reassigned", "attempt"],
        "{history:#}"
    );
    let handed = &history["entries"][3];
    assert_eq!(handed["from"]["name"], "Alpha");
    assert_eq!(handed["contextLost"], false);
    factory.stop().await;
}

/// Sets the repository's check command (驗收指令): it passes once `ok.txt` is committed.
async fn check_for_ok_txt(factory: &Factory) {
    let project = factory
        .ok(
            "team.setProject",
            json!({"instance": "Main", "folder": factory.repo.to_str().unwrap(),
                "checkCommand": CHECK}),
        )
        .await;
    assert_eq!(project["checkCommand"], CHECK);
}

const CHECK: &str = "test -f ok.txt || { echo 'ok.txt is missing'; exit 3; }";

/// `(outcome, action)` of each check in the history.
fn checks(history: &Value) -> Vec<(String, String)> {
    history["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["kind"] == "check")
        .map(|entry| {
            (
                entry["outcome"].as_str().unwrap().to_owned(),
                entry["action"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

async fn finished_notes(factory: &Factory, job: &str) -> usize {
    factory
        .ok("team.notifications", Value::Null)
        .await
        .as_array()
        .unwrap()
        .iter()
        .filter(|note| note["job"] == job && note["kind"] == "finished")
        .count()
}

/// The check passes: the task waits for review, and Main hears it passed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_task_whose_check_passes_waits_for_review() {
    let mut factory = Factory::start(Setup::default()).await;
    check_for_ok_txt(&factory).await;
    for eligibility in [factory.only(&[factory.alpha]), json!({"kinds": ["codex"]})] {
        let job = factory
            .create(json!([task("passes", "normal", eligibility, &[])]))
            .await
            .remove(0);
        let conversation = session();
        let mut run = factory.workers.take_job(&job.id).await;
        run.start(&conversation);
        factory.commit_in(&run.cwd, "ok.txt", "Add ok.txt");
        run.report(&conversation, "## Done\nWith the file.");
        factory.until_state(&job.id, TeamJobState::Review).await;
        let history = factory.history(&job.id).await;
        assert_eq!(
            checks(&history),
            [("passed".to_owned(), "review".to_owned())],
            "{history:#}"
        );
        let check = history["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["kind"] == "check")
            .unwrap()
            .clone();
        assert_eq!(check["command"], CHECK);
        assert_eq!(check["exitCode"], 0);
        let notes = factory.ok("team.notifications", Value::Null).await;
        let told = notes
            .as_array()
            .unwrap()
            .iter()
            .find(|note| note["job"] == job.id.as_str() && note["kind"] == "finished")
            .unwrap_or_else(|| panic!("Main hears it finished: {notes:#}"))
            .clone();
        assert!(
            told["text"].as_str().unwrap().contains("passed"),
            "{told:#}"
        );
    }
    factory.stop().await;
}

/// The check fails: the task goes back to the same worker and conversation by itself with
/// the command and its output, and Main hears nothing until it passes.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_failing_check_goes_back_to_the_same_worker_until_it_passes() {
    let mut factory = Factory::start(Setup::default()).await;
    check_for_ok_txt(&factory).await;
    for eligibility in [factory.only(&[factory.alpha]), json!({"kinds": ["codex"]})] {
        let job = factory
            .create(json!([task("fails-once", "normal", eligibility, &[])]))
            .await
            .remove(0);
        let conversation = session();
        let mut run = factory.workers.take_job(&job.id).await;
        let worktree = run.cwd.clone();
        run.start(&conversation);
        run.report(&conversation, "## Done\nWithout the file.");
        let mut again = factory.workers.take_job(&job.id).await;
        assert_eq!(
            again.resumed(),
            Some(conversation.as_str()),
            "the same conversation"
        );
        assert_eq!(again.cwd, worktree, "the same worktree");
        let words = again.heard("[The automatic check failed - round 1]").await;
        assert!(words.contains(CHECK), "the command: {words}");
        assert!(words.contains("ok.txt is missing"), "its output: {words}");
        assert_eq!(
            finished_notes(&factory, &job.id).await,
            0,
            "Main is not woken"
        );
        again.start(&conversation);
        factory.commit_in(&again.cwd, "ok.txt", "Add ok.txt");
        again.report(&conversation, "## Done\nWith the file.");
        factory.until_state(&job.id, TeamJobState::Review).await;
        assert_eq!(finished_notes(&factory, &job.id).await, 1);
        let history = factory.history(&job.id).await;
        assert_eq!(
            checks(&history),
            [
                ("failed".to_owned(), "sent_back".to_owned()),
                ("passed".to_owned(), "review".to_owned())
            ],
            "{history:#}"
        );
        let shape: Vec<String> = history["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| {
                format!(
                    "{} {}",
                    entry["kind"].as_str().unwrap(),
                    entry["cause"]
                        .as_str()
                        .or(entry["by"].as_str())
                        .unwrap_or("")
                )
            })
            .collect();
        assert_eq!(
            shape,
            [
                "created user",
                "attempt task",
                "check ",
                "review check",
                "attempt fix",
                "check "
            ],
            "{history:#}"
        );
    }
    factory.stop().await;
}

/// A worker asks the person a question through its `task` tools: its run stops after the
/// step and frees its slot, the task waits for the answer without waking Main, and the
/// answer goes back to the same worker and conversation. The history keeps both.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_worker_question_waits_for_the_person_and_the_same_conversation_goes_on() {
    let mut factory = Factory::start(Setup {
        alpha: Some(1),
        ..Setup::default()
    })
    .await;
    let created = factory
        .create(json!([
            task("ask-alpha", "normal", factory.only(&[factory.alpha]), &[]),
            task("ask-codex", "normal", json!({"kinds": ["codex"]}), &[]),
        ]))
        .await;
    for job in &created {
        let conversation = session();
        let mut run = factory.workers.take_job(&job.id).await;
        run.start(&conversation);
        let question = ask(&factory, &mut run, &job.id, "owner").await;
        let waiting = factory.job(&job.id).await;
        assert!(waiting.question.is_some(), "{waiting:#?}");

        if job.title == "ask-alpha" {
            // Its slot is free: Alpha takes the next task meanwhile.
            let next = factory
                .create(json!([task(
                    "meanwhile",
                    "normal",
                    factory.only(&[factory.alpha]),
                    &[]
                )]))
                .await
                .remove(0);
            let mut other = factory.workers.take_job(&next.id).await;
            other.start(&session());
            other.report("", "## Done\nMeanwhile.");
            factory.until_state(&next.id, TeamJobState::Review).await;
        }
        let notes = factory.ok("team.notifications", Value::Null).await;
        assert!(
            notes
                .as_array()
                .unwrap()
                .iter()
                .all(|note| note["job"] != job.id.as_str()),
            "Main is not woken for the person's question: {notes:#}"
        );
        let (refused, is_error) = factory
            .main_tool(None, "answer", json!({"job": job.id, "answer": "9090"}))
            .await;
        assert!(
            is_error,
            "Main may not answer the person's question: {refused}"
        );
        let stale = factory
            .call(
                "team.answer",
                json!({"job": job.id, "question": "q-not-this-one", "answer": "8080"}),
            )
            .await;
        assert!(stale.is_err(), "an answer to another question");
        factory
            .ok(
                "team.answer",
                json!({"job": job.id, "question": question, "answer": "Use 8080."}),
            )
            .await;
        let mut again = factory.workers.take_job(&job.id).await;
        assert_eq!(
            again.resumed(),
            Some(conversation.as_str()),
            "{}",
            job.title
        );
        let words = again
            .heard("[Answer to your question, from the user]")
            .await;
        assert!(words.contains("Use 8080."), "{words}");
        again.start(&conversation);
        again.report(&conversation, "## Done\nUsed 8080.");
        factory.until_state(&job.id, TeamJobState::Review).await;
        let history = factory.history(&job.id).await;
        let kinds: Vec<String> = history["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| {
                format!(
                    "{} {}",
                    entry["kind"].as_str().unwrap(),
                    entry["cause"]
                        .as_str()
                        .or(entry["outcome"].as_str())
                        .unwrap_or("")
                )
            })
            .collect();
        assert_eq!(
            kinds,
            [
                "created ",
                "question ",
                "attempt task",
                "answer ",
                "attempt continue"
            ],
            "{history:#}"
        );
        let entries = history["entries"].as_array().unwrap();
        assert_eq!(entries[2]["outcome"], "waiting_answer", "{history:#}");
        assert_eq!(entries[3]["by"], "user");
        assert_eq!(entries[3]["text"], "Use 8080.");
        assert_eq!(entries[3]["question"], question.as_str());
    }
    factory.stop().await;
}

/// A question for Main reaches the conversation that handed the task out, as a helper's
/// message; Main answers with its `answer` tool and the worker goes on with it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_question_for_main_reaches_its_conversation_and_main_answers_it() {
    let mut factory = Factory::start(Setup::default()).await;
    let job = factory
        .create(json!([task(
            "ask-main",
            "normal",
            factory.only(&[factory.alpha]),
            &[]
        )]))
        .await
        .remove(0);
    let parent = session();
    factory
        .ok(
            "team.adopt",
            json!({"job": job.id, "instance": "Main", "conversation": parent}),
        )
        .await;
    let conversation = session();
    let mut run = factory.workers.take_job(&job.id).await;
    run.start(&conversation);
    ask(&factory, &mut run, &job.id, "main").await;
    let notes = factory.ok("team.notifications", Value::Null).await;
    let message = notes
        .as_array()
        .unwrap()
        .iter()
        .find(|note| note["job"] == job.id.as_str() && note["kind"] == "message")
        .unwrap_or_else(|| panic!("Main hears the question: {notes:#}"))
        .clone();
    assert_eq!(message["conversation"], parent.as_str());
    assert!(
        message["text"].as_str().unwrap().contains("Which port"),
        "{message:#}"
    );
    let (answered, is_error) = factory
        .main_tool(
            Some(&parent),
            "answer",
            json!({"job": format!("T-{:04}", job.number), "answer": "9090, as the docs say."}),
        )
        .await;
    assert!(!is_error, "{answered}");
    let mut again = factory.workers.take_job(&job.id).await;
    assert_eq!(again.resumed(), Some(conversation.as_str()));
    let words = again
        .heard("[Answer to your question, from the main account]")
        .await;
    assert!(words.contains("9090, as the docs say."), "{words}");
    again.start(&conversation);
    again.report(&conversation, "## Done\nUsed 9090.");
    factory.until_state(&job.id, TeamJobState::Review).await;
    let history = factory.history(&job.id).await;
    let answer = history["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["kind"] == "answer")
        .unwrap()
        .clone();
    assert_eq!(answer["by"], "leader", "{history:#}");
    factory.stop().await;
}
