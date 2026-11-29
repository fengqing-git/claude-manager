//! Work orders end to end through the protocol, with the simulated runtime: Main hands a
//! project of 30 tasks to Alpha (2 at once), Beta (1) and Codex (1), all played by the test
//! (`work_orders_support::worker`). After every step exactly the tasks the rules call for
//! start (`work_orders_support::model`): priority, then queue order; eligibility; dependencies
//! that start only once accepted; the limits; tasks sent back that continue with their own
//! worker. The project ends with every task accepted and a complete, append-only history.
//!
//! Run: `TMPDIR=/private/tmp/cmx/ cargo test -p cm-daemon --features fake --test
//! work_orders_queue` (a short TMPDIR: the daemon's socket lives there). The 30-task project
//! takes about four minutes: Main may start ten runs a minute.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;
mod work_orders_support;

use std::collections::HashMap;
use std::time::Duration;

use cm_proto::{TeamJobState, TeamPriority, TeamWaitReason};
use serde_json::{Value, json};
use work_orders_support::driver::Driver;
use work_orders_support::{Factory, Setup, label, task};

/// The project: title, priority, who may do it, and the tasks (1-based) it waits for.
fn project(factory: &Factory) -> Vec<Value> {
    let alpha = factory.only(&[factory.alpha]);
    let beta = factory.only(&[factory.beta]);
    let codex = json!({"kinds": ["codex"]});
    let account = json!({"kinds": ["account"]});
    let alpha_or_codex = json!({"accounts": [factory.alpha], "kinds": ["codex"]});
    let any = Value::Null;
    let plan: [(&str, &str, &Value, &[usize]); 30] = [
        ("schema", "high", &any, &[]),
        ("api", "normal", &any, &[1]),
        ("ui-shell", "normal", &account, &[]),
        ("lint", "low", &codex, &[]),
        ("docs-intro", "low", &any, &[]),
        ("auth", "high", &alpha, &[]),
        ("auth-tests", "normal", &alpha, &[6]),
        ("cache", "normal", &beta, &[]),
        ("metrics", "low", &beta, &[]),
        ("migration", "high", &any, &[1]),
        ("search", "normal", &alpha_or_codex, &[]),
        ("search-ui", "normal", &any, &[11, 3]),
        ("i18n", "low", &account, &[]),
        ("perf", "normal", &codex, &[]),
        ("cleanup", "low", &any, &[]),
        ("billing", "high", &beta, &[]),
        ("billing-tests", "normal", &codex, &[16]),
        ("export", "normal", &any, &[]),
        ("import", "normal", &any, &[18]),
        ("settings", "low", &alpha, &[]),
        ("logging", "normal", &any, &[]),
        ("alerts", "high", &codex, &[]),
        ("audit", "normal", &account, &[10]),
        ("theme", "low", &any, &[]),
        ("onboarding", "normal", &beta, &[]),
        ("release-notes", "low", &any, &[2, 12]),
        ("a11y", "normal", &alpha, &[]),
        ("backup", "normal", &any, &[]),
        ("sso", "high", &alpha_or_codex, &[]),
        ("final-check", "low", &any, &[26, 23, 19]),
    ];
    plan.iter()
        .map(|(title, priority, eligibility, depends)| {
            let depends: Vec<String> = depends.iter().map(|n| format!("#{n}")).collect();
            task(title, priority, (*eligibility).clone(), &depends)
        })
        .collect()
}

/// Tasks sent back once before they are accepted.
const SENT_BACK: [&str; 3] = ["auth-tests", "perf", "onboarding"];

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_thirty_task_project_runs_by_the_rules_and_keeps_a_complete_history() {
    let factory = Factory::start(Setup {
        factory_running: false,
        ..Setup::default()
    })
    .await;
    let tasks = project(&factory);
    let created = factory.create(Value::Array(tasks)).await;
    let numbers: Vec<u32> = created.iter().map(|job| job.number).collect();
    assert_eq!(numbers, (1..=30).collect::<Vec<u32>>());
    assert!(created.iter().all(|job| job.state == TeamJobState::Queued));
    let id_of: HashMap<String, String> = created
        .iter()
        .map(|job| (job.title.clone(), job.id.clone()))
        .collect();
    assert_eq!(
        created[29].depends_on,
        [&id_of["release-notes"], &id_of["audit"], &id_of["import"]]
            .map(String::clone)
            .to_vec()
    );
    // Nothing starts while the factory is paused, and each task says so.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(factory.workers.unclaimed().is_empty());
    for job in factory.jobs().await {
        let reason = job.waiting.as_ref().map(|waiting| waiting.reason);
        let expected = if job.depends_on.is_empty() {
            TeamWaitReason::FactoryPaused
        } else {
            TeamWaitReason::Dependencies
        };
        assert_eq!(reason, Some(expected), "{}", job.title);
    }

    let mut driver = Driver::new(factory, 2, 1, 1);
    driver.queued(&created);
    driver.factory.set_factory(true).await;
    let first = driver.settle().await;
    let titles = titles(&driver, &first).await;
    assert_eq!(
        titles,
        ["schema", "auth", "billing", "alerts"],
        "the high ones first"
    );

    // Reordering while it runs: theme goes before docs-intro, cleanup becomes high.
    driver
        .factory
        .ok(
            "team.move",
            json!({"job": id_of["theme"], "before": label(&created[4])}),
        )
        .await;
    let raised = driver
        .factory
        .ok(
            "team.update",
            json!({"job": id_of["cleanup"], "priority": "high"}),
        )
        .await;
    assert_eq!(raised["priority"], "high");
    driver.settle().await;

    let mut middle: HashMap<String, Value> = HashMap::new();
    let mut accepted = 0;
    let mut sent_back: Vec<String> = Vec::new();
    while !driver.is_all_done() {
        let Some(id) = driver.oldest_running() else {
            panic!(
                "nothing runs and nothing can start: {:#?}",
                driver.model.stands
            );
        };
        let title = driver.factory.job(&id).await.title;
        let commit = SENT_BACK.contains(&title.as_str()) || accepted % 4 == 0;
        driver.complete(&id, commit).await;
        driver.settle().await;
        if SENT_BACK.contains(&title.as_str()) && !sent_back.contains(&id) {
            sent_back.push(id.clone());
            let feedback = format!("`cargo test {title}` fails:\nexpected 200, got 500");
            driver.send_back(&id, &feedback).await;
        } else {
            driver.accept(&id).await;
            accepted += 1;
        }
        driver.settle().await;
        if accepted == 15 && middle.is_empty() {
            for id in id_of.values() {
                middle.insert(id.clone(), driver.factory.history(id).await);
            }
        }
    }
    assert!(
        driver.saw_rate_limit,
        "Main started more than ten runs a minute"
    );
    assert_rate(&driver);

    // Every task: created, a run, a review; the ones sent back once more of each.
    for (title, id) in &id_of {
        let history = driver.factory.history(id).await;
        let entries = history["entries"].as_array().unwrap();
        let earlier = middle[id]["entries"].as_array().unwrap();
        assert_eq!(
            &entries[..earlier.len()],
            earlier.as_slice(),
            "{title}: the history only grows"
        );
        check_history(&driver, title, id, &history);
    }
    driver.factory.stop().await;
}

async fn titles(driver: &Driver, ids: &[String]) -> Vec<String> {
    let jobs = driver.factory.jobs().await;
    ids.iter()
        .map(|id| jobs.iter().find(|job| job.id == *id).unwrap().title.clone())
        .collect()
}

/// No sixty seconds saw more than ten starts (a little slack for runs slow to show up).
fn assert_rate(driver: &Driver) {
    let times: Vec<_> = driver.started.iter().map(|(at, _)| *at).collect();
    for (index, at) in times.iter().enumerate() {
        let within = times[index..]
            .iter()
            .take_while(|later| later.duration_since(*at) < Duration::from_secs(55))
            .count();
        assert!(within <= 10, "{within} runs started within a minute");
    }
}

fn check_history(driver: &Driver, title: &str, id: &str, history: &Value) {
    let entries = history["entries"].as_array().unwrap();
    assert!(
        history["task"]
            .as_str()
            .unwrap()
            .contains(&format!("[{title}]")),
        "{history}"
    );
    assert_eq!(history["criteria"], format!("{title} works"));
    let kinds: Vec<(&str, &str)> = entries
        .iter()
        .map(|entry| {
            let detail = entry["cause"]
                .as_str()
                .or_else(|| entry["verdict"].as_str())
                .unwrap_or("");
            (entry["kind"].as_str().unwrap(), detail)
        })
        .collect();
    let rounds = driver.feedback.get(id).map_or(0, Vec::len);
    let mut expected = vec![("created", ""), ("attempt", "task")];
    for _ in 0..rounds {
        expected.extend([("review", "sent_back"), ("attempt", "fix")]);
    }
    expected.push(("review", "accepted"));
    assert_eq!(kinds, expected, "{title}: {history:#}");
    assert_eq!(entries[0]["by"], "user", "{title}");
    let session = &driver.sessions[id];
    let mut last_at = jiff::Timestamp::UNIX_EPOCH;
    let mut branch = None;
    let time = |value: &Value| value.as_str().unwrap().parse::<jiff::Timestamp>().unwrap();
    for (index, entry) in entries.iter().enumerate() {
        let at = time(if entry["kind"] == "attempt" {
            &entry["endedAt"]
        } else {
            &entry["at"]
        });
        assert!(at >= last_at, "{title}: entry {index} is out of order");
        last_at = at;
        if entry["kind"] == "attempt" {
            assert_eq!(entry["session"], session.as_str(), "{title}");
            assert_eq!(entry["outcome"], "review", "{title}");
            assert!(
                entry["report"].as_str().unwrap().contains("is done."),
                "{title}"
            );
            assert!(
                time(&entry["startedAt"]) <= time(&entry["endedAt"]),
                "{title}"
            );
            assert!(!entry["base"].as_str().unwrap().is_empty(), "{title}");
            let this = entry["branch"].as_str().unwrap().to_owned();
            assert_eq!(
                *branch.get_or_insert(this.clone()),
                this,
                "{title}: one branch"
            );
            assert!(!entry["worker"]["name"].as_str().unwrap().is_empty());
        }
        if entry["kind"] == "review" {
            assert_eq!(entry["by"], "user");
        }
    }
    for (round, feedback) in driver.feedback.get(id).into_iter().flatten().enumerate() {
        let review = &entries[2 + round * 2];
        assert_eq!(review["round"], round + 1, "{title}");
        assert_eq!(review["text"], feedback.as_str(), "{title}");
        let fix = &entries[3 + round * 2];
        assert_eq!(fix["answers"], round + 1, "{title}");
        assert_eq!(
            fix["worker"], entries[1]["worker"],
            "{title}: the same worker"
        );
    }
    let accepted = entries.last().unwrap();
    assert_eq!(accepted["round"], rounds + 1, "{title}");
    assert_eq!(accepted["text"], "Merged; the tests pass.");
}

/// Alpha, Beta and Codex each work on one task, the low-priority one on Beta in the middle
/// of a step; then comes an urgent task anyone may do. Returns the driver, the low task, which
/// is pausing for the urgent one, and the urgent task.
async fn urgent_while_full() -> (Driver, String, cm_proto::TeamJob) {
    let factory = Factory::start(Setup {
        alpha: Some(1),
        beta: Some(1),
        codex: 1,
        factory_running: true,
        ..Setup::default()
    })
    .await;
    let alpha = factory.only(&[factory.alpha]);
    let created = factory
        .create(json!([
            task("normal-on-alpha", "normal", alpha.clone(), &[]),
            task("low-on-beta", "low", factory.only(&[factory.beta]), &[]),
            task("high-on-codex", "high", json!({"kinds": ["codex"]}), &[]),
        ]))
        .await;
    let mut driver = Driver::new(factory, 1, 1, 1);
    driver.queued(&created);
    driver.settle().await;
    let [normal, low, high] = [0, 1, 2].map(|index| created[index].id.clone());
    // The low one is mid-step: the pause waits for the step to end.
    driver.runs.get_mut(&low).unwrap().step("s1", "cargo build");
    driver
        .factory
        .until(&low, "a step", |job| job.step.is_some())
        .await;

    let urgent = driver
        .factory
        .create(json!([task("hotfix", "urgent", Value::Null, &[])]))
        .await
        .remove(0);
    let pausing = driver
        .factory
        .until_state(&low, TeamJobState::Pausing)
        .await;
    assert_eq!(pausing.priority, TeamPriority::Low);
    for other in [&normal, &high] {
        assert_eq!(
            driver.factory.job(other).await.state,
            TeamJobState::Working,
            "only the lowest priority yields"
        );
    }
    (driver, low, urgent)
}

/// The urgent task starts on Beta, the only worker freed, and reports.
async fn hotfix_on_beta(driver: &mut Driver, urgent: &str) {
    let mut hotfix = driver.factory.workers.take_job(urgent).await;
    let job = driver.factory.job(urgent).await;
    assert_eq!(job.helper, Some(driver.factory.beta));
    hotfix.start(&work_orders_support::session());
    hotfix.report("", "## Done\nhotfix is done.");
    driver
        .factory
        .until_state(urgent, TeamJobState::Review)
        .await;
}

/// An urgent task when every worker it may use is full: the lowest-priority run pauses at the
/// end of its step, goes back to the head of its queue, and later continues its own
/// conversation on the same worker.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_urgent_task_takes_the_place_of_the_lowest_priority_run() {
    let (mut driver, low, urgent) = urgent_while_full().await;
    assert!(
        driver.runs[&low].signals().is_empty(),
        "it finishes its step first"
    );
    driver.runs.get_mut(&low).unwrap().step_done("s1");
    let run = driver.runs.remove(&low).unwrap();
    assert_eq!(run.until_ended().await, 130, "interrupted like Esc");
    assert_eq!(run.signals(), ["INT"]);
    // Queued at once; the reason comes with the scheduler's next pass.
    let yielded = driver
        .factory
        .until(&low, "queued, saying why", |job| {
            job.state == TeamJobState::Queued && job.waiting.is_some()
        })
        .await;
    let head = driver
        .factory
        .jobs()
        .await
        .into_iter()
        .filter(|job| job.priority == TeamPriority::Low && job.id != low)
        .map(|job| job.rank)
        .min();
    assert!(
        head.is_none_or(|head| yielded.rank < head),
        "first of its priority"
    );
    assert!(
        yielded.waiting.is_some(),
        "it says why it waits: {yielded:#?}"
    );

    // The urgent task starts on Beta, the only worker freed.
    hotfix_on_beta(&mut driver, &urgent.id).await;

    // Then the paused one continues where it was, in its own conversation.
    let mut again = driver.factory.workers.take_job(&low).await;
    assert_eq!(again.resumed(), Some(driver.sessions[&low].as_str()));
    let job = driver.factory.job(&low).await;
    assert_eq!(job.helper, Some(driver.factory.beta));
    again.start(&driver.sessions[&low]);
    again.report(&driver.sessions[&low], "## Done\nlow is done.");
    driver.factory.until_state(&low, TeamJobState::Review).await;
    let history = driver.factory.history(&low).await;
    let causes: Vec<&str> = history["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|entry| entry["cause"].as_str())
        .collect();
    assert_eq!(causes, ["task", "continue"]);
    let outcomes: Vec<&str> = history["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|entry| entry["outcome"].as_str())
        .collect();
    assert_eq!(outcomes, ["queued", "review"], "{history:#}");
    driver.factory.stop().await;
}

/// The run asked to pause for an urgent task finishes its step and reports in the same
/// moment: its work is done, so it waits for review rather than for its worker again, and
/// the urgent task still gets the worker.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_that_reports_as_it_yields_waits_for_review_and_does_not_run_again() {
    let (mut driver, low, urgent) = urgent_while_full().await;
    let session = driver.sessions[&low].clone();
    let mut run = driver.runs.remove(&low).unwrap();
    let mut together = vec![run.step_done_line("s1")];
    together.extend(run.report_lines(&session, "## Done\nlow finished as it was paused."));
    run.say_together(&together);
    let status = run.until_ended().await;
    assert!(
        matches!(status, 0 | 130),
        "it ends like Claude Code: {status}"
    );
    let reviewed = driver.factory.until_state(&low, TeamJobState::Review).await;
    assert!(
        reviewed
            .summary
            .as_deref()
            .is_some_and(|summary| summary.contains("low finished as it was paused.")),
        "{reviewed:#?}"
    );
    hotfix_on_beta(&mut driver, &urgent.id).await;
    assert!(
        !driver
            .factory
            .workers
            .starts_within(&low, Duration::from_secs(2))
            .await,
        "a reported task does not run again by itself"
    );
    let history = driver.factory.history(&low).await;
    let outcomes: Vec<&str> = history["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|entry| entry["outcome"].as_str())
        .collect();
    assert_eq!(outcomes, ["review"], "{history:#}");
    driver.factory.stop().await;
}

/// The run asked to pause for an urgent task ends by itself, without a report, in the same
/// moment the pause interrupts it (exit 0 or the interrupt's 130, whichever comes first): it
/// is paused all the same, waits at the head of its queue, and continues its conversation.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_run_that_ends_by_itself_as_it_yields_is_paused_and_goes_on_later() {
    let (mut driver, low, urgent) = urgent_while_full().await;
    let session = driver.sessions[&low].clone();
    let mut run = driver.runs.remove(&low).unwrap();
    run.step_done("s1");
    run.exit(0);
    let status = run.until_ended().await;
    assert!(matches!(status, 0 | 130), "{status}");
    let yielded = driver
        .factory
        .until(&low, "queued, saying why", |job| {
            job.state == TeamJobState::Queued && job.waiting.is_some()
        })
        .await;
    assert!(yielded.note.is_some(), "it says it yielded: {yielded:#?}");
    hotfix_on_beta(&mut driver, &urgent.id).await;
    let mut again = driver.factory.workers.take_job(&low).await;
    assert_eq!(again.resumed(), Some(session.as_str()));
    again.start(&session);
    again.report(&session, "## Done\nlow is done.");
    driver.factory.until_state(&low, TeamJobState::Review).await;
    let history = driver.factory.history(&low).await;
    let outcomes: Vec<&str> = history["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|entry| entry["outcome"].as_str())
        .collect();
    assert_eq!(outcomes, ["queued", "review"], "{history:#}");
    driver.factory.stop().await;
}

/// The switch: paused, nothing new starts and running tasks go on; on again, the queue moves.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pausing_the_factory_holds_new_starts_and_lets_running_tasks_finish() {
    let factory = Factory::start(Setup {
        alpha: Some(1),
        beta: Some(1),
        codex: 1,
        factory_running: true,
        ..Setup::default()
    })
    .await;
    let created = factory
        .create(json!([
            task("one", "normal", factory.only(&[factory.alpha]), &[]),
            task("two", "normal", factory.only(&[factory.alpha]), &[]),
        ]))
        .await;
    let mut driver = Driver::new(factory, 1, 1, 1);
    driver.queued(&created);
    let started = driver.settle().await;
    assert_eq!(started, [created[0].id.clone()]);
    let paused = driver.factory.set_factory(false).await;
    assert_eq!(paused["factoryRunning"], false);
    let waiting = driver
        .factory
        .until(&created[1].id, "the paused factory as its reason", |job| {
            job.waiting.as_ref().map(|waiting| waiting.reason)
                == Some(TeamWaitReason::FactoryPaused)
        })
        .await;
    assert_eq!(waiting.state, TeamJobState::Queued);
    driver.complete(&created[0].id, true).await;
    assert!(
        !driver
            .factory
            .workers
            .starts_within(&created[1].id, Duration::from_secs(2))
            .await,
        "nothing starts while paused"
    );
    driver.factory.set_factory(true).await;
    let started = driver.settle().await;
    assert_eq!(started, [created[1].id.clone()]);
    driver.factory.stop().await;
}

/// Dependencies hold until the task they wait for is accepted, not merely finished; then the
/// task starts at once.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dependency_holds_until_it_is_accepted() {
    let factory = Factory::start(Setup::default()).await;
    let created = factory
        .create(json!([
            task("base", "normal", Value::Null, &[]),
            task("on-top", "high", Value::Null, &["#1".to_owned()]),
        ]))
        .await;
    let [base, top] = [created[0].id.clone(), created[1].id.clone()];
    let mut driver = Driver::new(factory, 2, 1, 1);
    driver.queued(&created);
    assert_eq!(driver.settle().await, std::slice::from_ref(&base));
    let waiting = driver.factory.job(&top).await;
    let waits = waiting.waiting.unwrap();
    assert_eq!(waits.reason, TeamWaitReason::Dependencies);
    assert_eq!(waits.jobs, std::slice::from_ref(&base));
    driver.complete(&base, true).await;
    assert!(driver.settle().await.is_empty(), "review is not acceptance");
    driver.accept(&base).await;
    assert_eq!(driver.settle().await, std::slice::from_ref(&top));
    driver.factory.stop().await;
}
