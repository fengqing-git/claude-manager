//! Tasks of a role-based team end to end, with the simulated runtime and workers the test plays
//! (`docs/role-teams.md`, part B): a team whose 程式設計 role has Alpha then Beta; a task for the
//! role goes to Alpha, and when Alpha reaches its weekly limit, or the person pauses Alpha, the
//! task goes on with Beta in the same worktree and conversation.
//!
//! Run: `TMPDIR=/private/tmp/cmx/ cargo test -p cm-daemon --features fake --test role_teams`
//! (a short TMPDIR: the daemon's socket lives there).
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;
mod work_orders_support;

use cm_proto::{TeamJob, TeamJobState};
use jiff::Timestamp;
use serde_json::{Value, json};
use work_orders_support::{Factory, Setup, session};

/// A team over the factory's repository: Main leads, Alpha then Beta code.
async fn team(factory: &Factory) -> String {
    let team = factory
        .ok(
            "teams.create",
            json!({"name": "Shop", "folders": [factory.repo.to_str().unwrap()]}),
        )
        .await;
    let id = team["id"].as_str().unwrap().to_owned();
    factory
        .ok(
            "teams.setMembers",
            json!({"team": id, "role": "lead", "members": [
                {"worker": {"account": factory.main}, "concurrency": 1},
            ]}),
        )
        .await;
    factory
        .ok(
            "teams.setMembers",
            json!({"team": id, "role": "coding", "members": [
                {"worker": {"account": factory.alpha}, "concurrency": 1},
                {"worker": {"account": factory.beta}, "concurrency": 1},
            ]}),
        )
        .await;
    id
}

async fn create(factory: &Factory, team: &str, title: &str) -> TeamJob {
    let created = factory
        .ok(
            "teams.createTasks",
            json!({"team": team, "folder": factory.repo.to_str().unwrap(), "tasks": [
                {"title": title, "task": format!("Do {title}"), "role": "coding",
                 "criteria": "The tests pass"},
            ]}),
        )
        .await;
    let mut jobs: Vec<TeamJob> = serde_json::from_value(created).unwrap();
    jobs.remove(0)
}

/// What the run's Claude Code says when it reaches a usage limit of `window`.
fn limit_lines(conversation: &str, window: &str, text: &str) -> Vec<Value> {
    vec![
        json!({
            "type": "rate_limit_event",
            "rate_limit_info": {
                "status": "rejected",
                "resetsAt": Timestamp::now().as_second() + 3 * 24 * 3600,
                "rateLimitType": window,
                "utilization": 1.0,
                "isUsingOverage": false,
            },
            "uuid": "e0000000-0000-4000-8000-000000000001",
            "session_id": conversation,
        }),
        json!({"type": "result", "subtype": "success", "is_error": true,
            "result": text, "session_id": conversation}),
    ]
}

async fn activity(factory: &Factory, team: &str) -> Vec<Value> {
    factory.ok("teams.activity", json!({"team": team})).await["entries"]
        .as_array()
        .unwrap()
        .clone()
}

/// The acceptance case: the first member reaches its weekly limit, and the next member of
/// the role goes on in the same conversation and worktree; the handover shows in the task,
/// its history, the feed and its handoff pack.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_weekly_limit_hands_the_task_to_the_next_member_in_the_same_conversation() {
    let mut factory = Factory::start(Setup::default()).await;
    let team = team(&factory).await;
    let created = create(&factory, &team, "Fix login").await;
    let place = created.place.clone().expect("a task of the team");
    assert_eq!(place.team, team);
    assert_eq!(place.role.as_deref(), Some("coding"));

    let mut first = factory.workers.take_job(&created.id).await;
    let job = factory.job(&created.id).await;
    assert_eq!(
        job.helper,
        Some(factory.alpha),
        "Alpha is first in the role"
    );
    let instructions = first.option("--append-system-prompt").unwrap_or_default();
    assert!(
        instructions.contains("as its Coding member"),
        "the role: {instructions}"
    );
    assert!(
        instructions.contains("Write code the way the project does"),
        "the preset duty: {instructions}"
    );
    let conversation = session();
    first.start(&conversation);
    first.say_together(&limit_lines(
        &conversation,
        "seven_day",
        "You've hit your weekly limit · resets Dec 3, 9am (Asia/Taipei)",
    ));
    first.exit(1);

    let mut next = factory.workers.take_job(&created.id).await;
    assert_eq!(
        next.resumed(),
        Some(conversation.as_str()),
        "Beta goes on in Alpha's conversation"
    );
    let job = factory
        .until(&created.id, "Beta on it", |job| {
            job.helper == Some(factory.beta) && job.state == TeamJobState::Working
        })
        .await;
    assert_eq!(next.cwd, first.cwd, "in Alpha's worktree");
    assert_eq!(job.place.as_ref().unwrap().handovers, 1);
    let words = next.heard("[Handed over from Alpha to Beta]").await;
    assert!(words.contains("weekly usage limit"), "{words}");

    let history = factory.history(&created.id).await;
    let moved = history["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["kind"] == "reassigned")
        .unwrap_or_else(|| panic!("the handover is kept: {history:#}"))
        .clone();
    assert_eq!(moved["cause"], "weekly_limit", "{moved:#}");
    assert_eq!(moved["from"]["name"], "Alpha");

    let feed = activity(&factory, &team).await;
    let handed = feed
        .iter()
        .find(|entry| entry["what"]["kind"] == "handedOver")
        .unwrap_or_else(|| panic!("the feed says so: {feed:#?}"));
    assert_eq!(handed["what"]["from"]["name"], "Alpha");
    assert_eq!(handed["what"]["cause"], "weekly_limit");
    assert_eq!(handed["what"]["contextKept"], true);
    assert_eq!(handed["worker"]["name"], "Beta");
    assert!(
        feed.iter().any(|entry| entry["what"]["kind"] == "started"),
        "{feed:#?}"
    );

    let view = factory.ok("team.handoff", json!({"job": created.id})).await;
    assert_eq!(view["handoff"]["goal"], "Fix login");
    assert_eq!(view["handoff"]["criteria"], "The tests pass");
    assert_eq!(view["handoff"]["sessionKind"], "account");
    let workers = factory.ok("teams.workers", Value::Null).await;
    let alpha = workers
        .as_array()
        .unwrap()
        .iter()
        .find(|worker| worker["name"] == "Alpha")
        .unwrap()
        .clone();
    assert_eq!(alpha["state"], "weekly_limit", "{alpha:#}");
    assert_eq!(alpha["assignments"][0]["role"], "coding");

    next.start(&conversation);
    next.report(&conversation, "## Done\nFixed the login.");
    factory.until_state(&created.id, TeamJobState::Review).await;
    let feed = activity(&factory, &team).await;
    assert!(
        feed.iter().any(|entry| entry["what"]["kind"] == "reported"),
        "{feed:#?}"
    );
    factory.stop().await;
}

/// Pausing a member (暫停這位成員) hands its running task to the next member once its step
/// ends, and it takes no new task until it is let go.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_paused_member_hands_its_running_task_on_and_takes_nothing_new() {
    let mut factory = Factory::start(Setup::default()).await;
    let team = team(&factory).await;
    let created = create(&factory, &team, "Write docs").await;
    let mut first = factory.workers.take_job(&created.id).await;
    let conversation = session();
    first.start(&conversation);
    factory
        .until(&created.id, "working on Alpha", |job| {
            job.state == TeamJobState::Working && job.helper == Some(factory.alpha)
        })
        .await;
    let held = factory
        .ok(
            "teams.holdWorker",
            json!({"worker": {"account": factory.alpha}, "isHeld": true}),
        )
        .await;
    assert_eq!(held["state"], "held", "{held:#}");
    // The run stops as its step ends, as a pause does.
    first.until_ended().await;
    let mut next = factory.workers.take_job(&created.id).await;
    assert_eq!(next.resumed(), Some(conversation.as_str()));
    let job = factory
        .until(&created.id, "Beta on it", |job| {
            job.helper == Some(factory.beta)
        })
        .await;
    assert_eq!(job.place.as_ref().unwrap().handovers, 1);
    let words = next.heard("[Handed over from Alpha to Beta]").await;
    assert!(words.contains("the user paused it"), "{words}");

    // Beta is busy and Alpha paused: a new task waits.
    let waiting = create(&factory, &team, "Second").await;
    let job = factory
        .until(&waiting.id, "waiting", |job| job.waiting.is_some())
        .await;
    assert_eq!(job.state, TeamJobState::Queued);
    assert!(
        !factory
            .workers
            .starts_within(&waiting.id, std::time::Duration::from_secs(1))
            .await
    );
    // Let Alpha work again: it takes the waiting task.
    factory
        .ok(
            "teams.holdWorker",
            json!({"worker": {"account": factory.alpha}, "isHeld": false}),
        )
        .await;
    factory.workers.take_job(&waiting.id).await;
    let job = factory.job(&waiting.id).await;
    assert_eq!(job.helper, Some(factory.alpha));
    next.start(&conversation);
    next.report(&conversation, "## Done\nWrote them.");
    factory.until_state(&created.id, TeamJobState::Review).await;
    factory.stop().await;
}

/// A task for 監工, for no role (and no kind) or a role the team lacks is refused, and so is one
/// for a team that is gone; one for a role without members never starts there, but goes to the
/// role doing related work (`docs/team-dispatch.md`〈遞補〉).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tasks_need_a_role_with_members() {
    let factory = Factory::start(Setup::default()).await;
    let team = team(&factory).await;
    let folder = factory.repo.to_str().unwrap().to_owned();
    for (role, words) in [
        (Value::Null, "name the role"),
        (json!("lead"), "takes no tasks"),
        (json!("Nonsense"), "has no role"),
    ] {
        let error = factory
            .call(
                "teams.createTasks",
                json!({"team": team, "folder": folder, "tasks": [
                    {"title": "x", "task": "Do x", "role": role},
                ]}),
            )
            .await
            .unwrap_err();
        assert!(error.message.contains(words), "{role}: {error:?}");
    }
    let elsewhere = factory
        .ok(
            "teams.createTasks",
            json!({"team": team, "folder": folder, "tasks": [
                {"title": "x", "task": "Do x", "role": "docs"},
            ]}),
        )
        .await;
    assert_eq!(elsewhere[0]["place"]["role"], "coding");
    assert_eq!(elsewhere[0]["place"]["placement"]["step"], "related_role");
    assert_eq!(elsewhere[0]["place"]["placement"]["fromRole"], "docs");
    // By the role's name, in any case.
    let created = factory
        .ok(
            "teams.createTasks",
            json!({"team": team, "folder": folder, "tasks": [
                {"title": "x", "task": "Do x", "role": "CODING"},
            ]}),
        )
        .await;
    assert_eq!(created[0]["place"]["role"], "coding");
    let error = factory
        .call(
            "teams.createTasks",
            json!({"team": "gzzzzz", "folder": folder, "tasks": [
                {"title": "x", "task": "Do x", "role": "coding"},
            ]}),
        )
        .await
        .unwrap_err();
    assert_eq!(error.code, cm_proto::ErrorCode::NotFound);
    factory.stop().await;
}

/// Runs that fail for a passing reason are tried again on the same member; after the team's
/// `failures_before_switch` (3) in a row the next member takes the task, and once every member
/// of the role failed on it the task fails.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn failing_runs_move_the_task_on_and_it_fails_once_every_member_failed() {
    let mut factory = Factory::start(Setup {
        rest_unit: std::time::Duration::from_secs(1),
        ..Setup::default()
    })
    .await;
    let team = team(&factory).await;
    let created = create(&factory, &team, "Flaky").await;
    let overloaded = json!({"type": "result", "subtype": "success", "is_error": true,
        "result": "API Error: 529 {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"Overloaded\"}}"});
    for (member, name) in [(factory.alpha, "Alpha"), (factory.beta, "Beta")] {
        for attempt in 1..=3 {
            let mut run = factory.workers.take_job(&created.id).await;
            let job = factory.job(&created.id).await;
            assert_eq!(job.helper, Some(member), "{name}, try {attempt}");
            run.say(overloaded.clone());
            run.exit(1);
            run.until_ended().await;
        }
    }
    let failed = factory.until_state(&created.id, TeamJobState::Failed).await;
    assert_eq!(failed.helper, Some(factory.beta));
    let history = factory.history(&created.id).await;
    let moved: Vec<&Value> = history["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|entry| entry["kind"] == "reassigned")
        .collect();
    assert_eq!(moved.len(), 1, "{history:#}");
    assert_eq!(moved[0]["cause"], "failures");
    assert_eq!(moved[0]["from"]["name"], "Alpha");
    factory.stop().await;
}

/// From an account to an agent the conversation cannot come along: the agent starts over in
/// the same worktree with the brief and the task's handoff pack.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_agent_taking_over_from_an_account_starts_over_with_the_pack() {
    let mut factory = Factory::start(Setup::default()).await;
    let team = team(&factory).await;
    factory
        .ok(
            "teams.setMembers",
            json!({"team": team, "role": "coding", "members": [
                {"worker": {"account": factory.alpha}, "concurrency": 1},
                {"worker": {"agent": factory.codex}, "concurrency": 1},
            ]}),
        )
        .await;
    let created = create(&factory, &team, "Port the parser").await;
    let mut first = factory.workers.take_job(&created.id).await;
    let conversation = session();
    first.start(&conversation);
    first.say_together(&limit_lines(
        &conversation,
        "seven_day",
        "You've hit your weekly limit · resets Dec 3, 9am (Asia/Taipei)",
    ));
    first.exit(1);
    let next = factory.workers.take_job(&created.id).await;
    assert!(next.is_codex(), "Codex takes it over");
    assert_eq!(next.resumed(), None, "it starts over");
    assert_eq!(next.cwd, first.cwd, "in Alpha's worktree");
    let words = next.heard("## Handoff pack").await;
    assert!(words.contains("[Handed over]"), "{words}");
    assert!(words.contains("Port the parser"), "{words}");
    let job = factory
        .until(&created.id, "Codex on it", |job| {
            job.agent.as_deref() == Some(factory.codex.as_str())
        })
        .await;
    assert_eq!(job.place.unwrap().handovers, 1);
    factory.stop().await;
}

/// A role's only member, paused while its task runs: the task waits for it, saying so, and
/// once let go it goes on with the same member in the same conversation; it never waits
/// forever for someone else.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_task_of_a_roles_only_member_waits_for_it_and_goes_on_once_let_go() {
    let mut factory = Factory::start(Setup::default()).await;
    let team = team(&factory).await;
    factory
        .ok(
            "teams.setMembers",
            json!({"team": team, "role": "coding", "members": [
                {"worker": {"account": factory.alpha}, "concurrency": 1},
            ]}),
        )
        .await;
    let created = create(&factory, &team, "Solo").await;
    let mut first = factory.workers.take_job(&created.id).await;
    let conversation = session();
    first.start(&conversation);
    factory
        .until(&created.id, "working on Alpha", |job| {
            job.state == TeamJobState::Working
        })
        .await;
    factory
        .ok(
            "teams.holdWorker",
            json!({"worker": {"account": factory.alpha}, "isHeld": true}),
        )
        .await;
    first.until_ended().await;
    let job = factory
        .until(&created.id, "waiting for Alpha", |job| {
            job.state == TeamJobState::Queued && job.waiting.is_some()
        })
        .await;
    let waiting = job.waiting.unwrap();
    assert_eq!(waiting.reason, cm_proto::TeamWaitReason::WorkerResting);
    assert_eq!(waiting.rest, Some(cm_proto::TeamRestReason::Held));
    assert_eq!(waiting.worker.unwrap().name, "Alpha");
    factory
        .ok(
            "teams.holdWorker",
            json!({"worker": {"account": factory.alpha}, "isHeld": false}),
        )
        .await;
    let mut next = factory.workers.take_job(&created.id).await;
    assert_eq!(next.resumed(), Some(conversation.as_str()));
    let job = factory.job(&created.id).await;
    assert_eq!(job.helper, Some(factory.alpha));
    next.start(&conversation);
    next.report(&conversation, "## Done\nDone alone.");
    factory.until_state(&created.id, TeamJobState::Review).await;
    factory.stop().await;
}

/// `account` in a role, with what `chosen` gives it (`model`, `effort`).
fn member(account: cm_model::InstanceId, chosen: Value) -> Value {
    let mut member = json!({"worker": {"account": account}, "concurrency": 1});
    for (key, value) in chosen.as_object().into_iter().flatten() {
        member[key] = value.clone();
    }
    member
}

fn coding(team: &Value) -> Value {
    team["roles"]
        .as_array()
        .unwrap()
        .iter()
        .find(|role| role["id"] == "coding")
        .unwrap()
        .clone()
}

/// Each member's runs start on its own model and effort in the role, even over the model the
/// task asked for, else the task's, else the role's: Alpha on Opus at the role's effort though
/// the task asks for Fable; Beta, set to Sonnet at max while Alpha works, takes the task over
/// on those. Names a member does not offer are refused and change nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_member_runs_on_its_own_model_and_a_handover_on_the_next_ones() {
    let mut factory = Factory::start(Setup::default()).await;
    let team = team(&factory).await;
    let listed = factory.ok("teams.list", Value::Null).await;
    let role = coding(
        listed
            .as_array()
            .unwrap()
            .iter()
            .find(|found| found["id"] == team.as_str())
            .unwrap(),
    );
    factory
        .ok(
            "teams.updateRole",
            json!({"team": team, "role": "coding", "avatar": role["avatar"],
                "model": "haiku", "effort": "low"}),
        )
        .await;
    let set = |alpha: Value, beta: Value| {
        json!({"team": team, "role": "coding", "members": [
            member(factory.alpha, alpha),
            member(factory.beta, beta),
        ]})
    };
    let kept = factory
        .ok("teams.setMembers", set(json!({"model": "opus"}), json!({})))
        .await;
    let members = coding(&kept)["members"].clone();
    assert_eq!(members[0]["model"], "opus");
    assert!(members[0].get("effort").is_none(), "{members:#}");
    assert!(members[1].get("model").is_none(), "Beta follows the role");
    for (chosen, field, reason) in [
        (json!({"model": "gpt-5"}), "model", "unknown_model"),
        (json!({"effort": "turbo"}), "effort", "unknown_effort"),
        (json!({"model": "two words"}), "model", "unknown_model"),
    ] {
        let refused = factory
            .call("teams.setMembers", set(chosen.clone(), json!({})))
            .await
            .unwrap_err();
        assert_eq!(
            refused.code,
            cm_proto::ErrorCode::InvalidRequest,
            "{chosen}"
        );
        assert_eq!(
            (refused.param("field"), refused.param("reason")),
            (Some(field), Some(reason)),
            "{chosen}: {}",
            refused.message
        );
    }
    let listed = factory.ok("teams.list", Value::Null).await;
    let after = coding(
        listed
            .as_array()
            .unwrap()
            .iter()
            .find(|found| found["id"] == team.as_str())
            .unwrap(),
    );
    assert_eq!(after["members"], members, "refusals change nothing");

    let created = factory
        .ok(
            "teams.createTasks",
            json!({"team": team, "folder": factory.repo.to_str().unwrap(), "tasks": [
                {"title": "Fix login", "task": "Do Fix login", "role": "coding", "model": "fable"},
            ]}),
        )
        .await;
    let created: TeamJob = serde_json::from_value(created[0].clone()).unwrap();
    let mut first = factory.workers.take_job(&created.id).await;
    assert_eq!(
        first.option("--model"),
        Some("opus"),
        "Alpha's own, not the task's"
    );
    assert_eq!(first.option("--effort"), Some("low"), "the role's");
    let conversation = session();
    first.start(&conversation);
    factory
        .until(&created.id, "working on Alpha", |job| {
            job.state == TeamJobState::Working && job.helper == Some(factory.alpha)
        })
        .await;
    // A change while Alpha works is for the next run: Beta's.
    factory
        .ok(
            "teams.setMembers",
            set(
                json!({"model": "opus"}),
                json!({"model": "sonnet", "effort": "max"}),
            ),
        )
        .await;
    first.say_together(&limit_lines(
        &conversation,
        "seven_day",
        "You've hit your weekly limit · resets Dec 3, 9am (Asia/Taipei)",
    ));
    first.exit(1);
    let next = factory.workers.take_job(&created.id).await;
    assert_eq!(next.resumed(), Some(conversation.as_str()));
    assert_eq!(
        (next.option("--model"), next.option("--effort")),
        (Some("sonnet"), Some("max")),
        "Beta runs on its own, not on Alpha's"
    );
    let job = factory
        .until(&created.id, "Beta on it", |job| {
            job.helper == Some(factory.beta)
        })
        .await;
    assert_eq!(job.model.as_deref(), Some("sonnet"));
    factory.stop().await;
}
