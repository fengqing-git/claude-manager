//! Part B of `docs/team-dispatch.md` through the protocol, with the simulated runtime: tasks
//! that say what their work is (checked, kept across a restart), the profiles told again as
//! accounts and agents change, and — once part A routes by kind — tasks without a role and the
//! suggestion cards the person applies.
//!
//! Run: `TMPDIR=/private/tmp/cmx/ cargo test -p cm-daemon --features fake --test
//! team_dispatch_lead` (a short TMPDIR: the daemon's socket lives there).
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;
mod work_orders_support;

use std::time::Duration;

use cm_daemon::testing::{lead_tool, script_chats, time_leads};
use cm_proto::method::{self, Method, Unary};
use cm_proto::{
    Event, TeamFallbackStep, TeamJob, TeamMemberRef, TeamRisk, TeamSuggestionState, WorkKind,
    WorkPlatform,
};
use serde_json::{Value, json};
use work_orders_support::{Factory, Setup};

use common::next_event;

/// Calls `M`, which the factory's untyped calls do not know, with JSON parameters.
async fn typed<M: Unary>(
    factory: &Factory,
    params: Value,
) -> Result<<M as Method>::Output, cm_proto::ApiError>
where
    <M as Method>::Params: serde::de::DeserializeOwned,
{
    factory
        .client
        .call::<M>(serde_json::from_value(params).unwrap())
        .await
}

/// A team over the factory's repository whose factory is off, so tasks stay where they are put:
/// Main leads, Alpha codes, nobody writes docs.
async fn team(factory: &Factory) -> String {
    let team = factory
        .ok(
            "teams.create",
            json!({"name": "Editor", "folders": [factory.repo.to_str().unwrap()], "withPresets": true}),
        )
        .await;
    let id = team["id"].as_str().unwrap().to_owned();
    for (role, account) in [("lead", factory.main), ("coding", factory.alpha)] {
        factory
            .ok(
                "teams.setMembers",
                json!({"team": id, "role": role, "members": [
                    {"worker": {"account": account}, "concurrency": 1},
                ]}),
            )
            .await;
    }
    factory
        .ok("teams.update", json!({"team": id, "factoryRunning": false}))
        .await;
    id
}

async fn create(factory: &Factory, team: &str, tasks: Value) -> Result<Vec<TeamJob>, String> {
    factory
        .call(
            "teams.createTasks",
            json!({"team": team, "folder": factory.repo.to_str().unwrap(), "tasks": tasks}),
        )
        .await
        .map(|created| serde_json::from_value(created).unwrap())
        .map_err(|error| error.message)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_task_says_what_its_work_is_and_keeps_it_across_a_restart() {
    let mut factory = Factory::start(Setup::default()).await;
    let team = team(&factory).await;
    let created = create(
        &factory,
        &team,
        json!([{"title": "Codec", "task": "Write the codec", "role": "coding", "risk": "low",
            "work": {"kind": "algorithm", "size": "large", "platform": "linux",
                "areas": ["./src/codec/", "src/codec"], "estimateMinutes": 90}}]),
    )
    .await
    .unwrap();
    let id = created[0].id.clone();
    let check = |job: &TeamJob| {
        assert_eq!(job.risk, TeamRisk::Low);
        let place = job.place.as_ref().unwrap();
        let work = place.work.as_ref().unwrap();
        assert_eq!(work.kind, Some(WorkKind::Algorithm));
        assert_eq!(work.areas, ["src/codec"]);
        assert_eq!(work.estimate_minutes, Some(90));
        let placement = place.placement.as_ref().unwrap();
        assert_eq!(placement.step, TeamFallbackStep::Named);
        assert_eq!(placement.role.as_deref(), Some("coding"));
    };
    check(&created[0]);
    factory.restart().await;
    check(&factory.job(&id).await);
    factory.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_bad_description_refuses_every_task_of_the_call() {
    let factory = Factory::start(Setup::default()).await;
    let team = team(&factory).await;
    let good = json!({"title": "Fine", "task": "Do it", "role": "coding"});
    for (work, words) in [
        (
            json!({"areas": ["../outside"]}),
            "not a folder inside the repository",
        ),
        (
            json!({"areas": ["/etc/passwd"]}),
            "not a folder inside the repository",
        ),
        (json!({"checks": ["rm -rf /"]}), "not a check id"),
        (
            json!({"checks": ["default"]}),
            "set no check for this project",
        ),
        (
            json!({"estimateMinutes": 20000}),
            "the estimate is 1 to 10080 minutes",
        ),
    ] {
        let bad = json!({"title": "Bad", "task": "Do it", "role": "coding", "work": work});
        let error = create(&factory, &team, json!([good.clone(), bad]))
            .await
            .unwrap_err();
        assert!(error.starts_with("task #2: "), "{error}");
        assert!(error.contains(words), "{work}: {error}");
    }
    assert!(factory.jobs().await.is_empty(), "nothing of a refused call");
    let error = create(&factory, &team, json!([{"title": "x", "task": "Do x"}]))
        .await
        .unwrap_err();
    assert_eq!(
        error,
        "task #1: give the task a kind, or name the role it goes to (role)"
    );
    // Once the user sets the project's check, tasks may ask for it.
    typed::<method::TeamsSetProject>(
        &factory,
        json!({"team": team, "folder": factory.repo.to_str().unwrap(), "checkCommand": "true"}),
    )
    .await
    .unwrap();
    let created = create(
        &factory,
        &team,
        json!([{"title": "Checked", "task": "Do it", "role": "coding",
            "work": {"checks": ["default"]}}]),
    )
    .await
    .unwrap();
    let work = created[0].place.as_ref().unwrap().work.clone().unwrap();
    assert_eq!(work.checks, ["default"]);
    factory.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn profiles_are_told_again_when_an_account_or_agent_changes() {
    let factory = Factory::start(Setup::default()).await;
    let listener = factory.daemon().client().await;
    let mut events = listener.subscribe(None).await.unwrap();
    let profiles = |event: &Event| match event {
        Event::TeamsProfiles(profiles) => Some(profiles.clone()),
        _ => None,
    };
    factory
        .ok(
            "instance.update",
            json!({"id": factory.beta, "patch": {"name": "Gamma"}}),
        )
        .await;
    let told = next_event(&mut events, |event| {
        profiles(event).is_some_and(|told| told.iter().any(|profile| profile.name == "Gamma"))
    })
    .await;
    assert!(profiles(&told).is_some());
    factory
        .ok(
            "instance.update",
            json!({"id": factory.alpha, "patch": {"buildPlace": "linux"}}),
        )
        .await;
    let alpha = TeamMemberRef::Account(factory.alpha);
    next_event(&mut events, |event| {
        profiles(event).is_some_and(|told| {
            told.iter().any(|profile| {
                profile.worker == alpha && profile.platforms == [WorkPlatform::Linux]
            })
        })
    })
    .await;
    // A new account.
    let delta = common::ready_instance(&factory.client, "Delta")
        .await
        .instance
        .id;
    let delta = TeamMemberRef::Account(delta);
    next_event(&mut events, |event| {
        profiles(event).is_some_and(|told| told.iter().any(|profile| profile.worker == delta))
    })
    .await;
    // Codex on another model: its profile reads the same, and is told again all the same.
    factory.workers.offer_models(&json!([
        {"id": "gpt-5.4", "displayName": "GPT-5.4", "isDefault": true,
         "supportedReasoningEfforts": [{"reasoningEffort": "medium"}],
         "defaultReasoningEffort": "medium"}
    ]));
    let program = factory.root.path().join("bin").join("codex");
    typed::<method::TeamUpdateAgent>(
        &factory,
        json!({"agent": factory.codex, "name": "Codex", "program": program.to_str().unwrap(),
            "model": "gpt-5.4", "concurrency": 1}),
    )
    .await
    .unwrap();
    let codex = TeamMemberRef::Agent(factory.codex.clone());
    next_event(&mut events, |event| {
        profiles(event).is_some_and(|told| told.iter().any(|profile| profile.worker == codex))
    })
    .await;
    typed::<method::TeamRemoveAgent>(&factory, json!({"agent": factory.codex}))
        .await
        .unwrap();
    next_event(&mut events, |event| {
        profiles(event).is_some_and(|told| !told.iter().any(|profile| profile.worker == codex))
    })
    .await;
    // The person's own setting is told too.
    typed::<method::TeamsSetProfile>(
        &factory,
        json!({"worker": {"account": factory.alpha}, "strengths": ["docs"]}),
    )
    .await
    .unwrap();
    next_event(&mut events, |event| {
        profiles(event).is_some_and(|told| {
            told.iter()
                .any(|profile| profile.worker == alpha && profile.strengths == [WorkKind::Docs])
        })
    })
    .await;
    factory.stop().await;
}

/// The scripted Claude Code of a lead says it is ready, and reads its models.
fn hello() -> Vec<Value> {
    let mut lines: Vec<Value> = cm_daemon::testing::ready_and_hello().into();
    lines.push(json!({"type": "event", "event":
        {"kind": "command_output", "name": "model", "args": "", "text": "Kept model"}}));
    lines
}

async fn until<T>(what: &str, mut found: impl AsyncFnMut() -> Option<T>) -> T {
    tokio::time::timeout(Duration::from_secs(60), async {
        loop {
            if let Some(found) = found().await {
                return found;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{what} in time"))
}

/// What the person sets for a worker with `teams.setProfile` is what 監工's `roles` shows.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_persons_profile_shows_in_what_the_lead_reads() {
    let factory = Factory::start(Setup::default()).await;
    let data = factory.daemon().paths.data_dir().to_owned();
    let runners = script_chats(
        &data,
        Duration::from_millis(400),
        Duration::from_millis(100),
    )
    .unwrap();
    time_leads(&data, Duration::from_secs(300), Duration::from_millis(100)).unwrap();
    let team = team(&factory).await;
    let goal =
        typed::<method::TeamsStartGoal>(&factory, json!({"team": team, "text": "Write the codec"}))
            .await
            .unwrap();
    let chat = goal.chat.clone().unwrap();
    let lead = until("the lead's conversation starts", async || {
        runners.find(&chat)
    })
    .await;
    lead.lines(hello());
    until("the goal runs", async || {
        typed::<method::TeamsGoals>(&factory, json!({"team": team}))
            .await
            .unwrap()
            .into_iter()
            .find(|found| found.id == goal.id && found.state == cm_proto::TeamGoalState::Running)
    })
    .await;
    let server = lead.lead_server().unwrap();
    let roles = async || -> Value {
        let answer = lead_tool(
            &data,
            factory.main,
            &server,
            Some(&chat.session),
            "roles",
            json!({}),
        )
        .await
        .unwrap()
        .unwrap();
        serde_json::from_str(answer["content"][0]["text"].as_str().unwrap()).unwrap()
    };
    let alpha = |shown: &Value| {
        shown["roles"]
            .as_array()
            .unwrap()
            .iter()
            .find(|role| role["id"] == "coding")
            .unwrap()["members"][0]["profile"]
            .clone()
    };
    let before = roles().await;
    assert_eq!(alpha(&before)["class"], "claude_opus", "{before}");
    assert_eq!(alpha(&before)["cost"], "high");
    typed::<method::TeamsSetProfile>(
        &factory,
        json!({"worker": {"account": factory.alpha}, "strengths": ["docs", "testing"],
            "cost": "low"}),
    )
    .await
    .unwrap();
    let after = roles().await;
    assert_eq!(alpha(&after)["strengths"], json!(["docs", "testing"]));
    assert_eq!(alpha(&after)["cost"], "low");
    factory.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_kind_alone_finds_the_role_that_covers_it() {
    let factory = Factory::start(Setup::default()).await;
    let team = team(&factory).await;
    let created = create(
        &factory,
        &team,
        json!([{"title": "Sort", "task": "Sort it", "work": {"kind": "algorithm"}}]),
    )
    .await
    .unwrap();
    let place = created[0].place.as_ref().unwrap();
    assert_eq!(place.role.as_deref(), Some("coding"));
    assert_eq!(
        place.placement.as_ref().unwrap().step,
        TeamFallbackStep::Role
    );
    factory.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn applying_a_card_adds_the_member_and_its_tasks_go_on() {
    let factory = Factory::start(Setup::default()).await;
    let team = team(&factory).await;
    // Nobody writes docs, Coding does algorithms only (nothing related to docs), and no role
    // lends anyone: the person is asked.
    typed::<method::TeamsSetDispatchPolicy>(
        &factory,
        json!({"team": team, "allowBorrowing": false}),
    )
    .await
    .unwrap();
    typed::<method::TeamsSetRoleKinds>(
        &factory,
        json!({"team": team, "role": "coding", "kinds": ["algorithm"]}),
    )
    .await
    .unwrap();
    let first = create(
        &factory,
        &team,
        json!([{"title": "Guide", "task": "Write it", "work": {"kind": "docs"}}]),
    )
    .await
    .unwrap();
    let second = create(
        &factory,
        &team,
        json!([{"title": "Notes", "task": "Write them", "work": {"kind": "docs"}}]),
    )
    .await
    .unwrap();
    let placement = |job: &TeamJob| job.place.as_ref().unwrap().placement.clone().unwrap();
    assert_eq!(placement(&first[0]).step, TeamFallbackStep::NeedsOwner);
    let card = placement(&first[0]).suggestion.unwrap();
    assert_eq!(
        placement(&second[0]).suggestion.as_deref(),
        Some(card.as_str()),
        "one card for the same action"
    );
    let listed = typed::<method::TeamsSuggestions>(&factory, json!({"team": team}))
        .await
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].jobs, [first[0].id.clone(), second[0].id.clone()]);
    let listener = factory.daemon().client().await;
    let mut events = listener.subscribe(None).await.unwrap();
    let applied =
        typed::<method::TeamsActOnSuggestion>(&factory, json!({"suggestion": card, "apply": true}))
            .await
            .unwrap();
    assert_eq!(applied.state, TeamSuggestionState::Applied);
    next_event(&mut events, |event| {
        matches!(event, Event::TeamsChanged(changed)
            if changed.roles.iter().any(|role| role.id == "docs" && !role.members.is_empty()))
    })
    .await;
    let rerouted = factory
        .until(&first[0].id, "routed again", |job| {
            job.place
                .as_ref()
                .and_then(|place| place.placement.as_ref())
                .is_some_and(|placement| placement.step != TeamFallbackStep::NeedsOwner)
        })
        .await;
    assert_eq!(rerouted.place.unwrap().role.as_deref(), Some("docs"));
    let again =
        typed::<method::TeamsActOnSuggestion>(&factory, json!({"suggestion": card, "apply": true}))
            .await
            .unwrap_err();
    assert_eq!(again.code, cm_proto::ErrorCode::Conflict);
    assert_eq!(again.params["reason"], "decided");
    factory.stop().await;
}

/// The person sets a project's list of checks (`teams.setProject {checks}`); 監工's tasks name
/// them by id, and the old check command is the list's `default`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_person_sets_a_projects_list_of_checks() {
    let factory = Factory::start(Setup::default()).await;
    let team = team(&factory).await;
    let folder = factory.repo.to_str().unwrap().to_owned();
    let set = async |extra: Value| {
        let mut params = json!({"team": team, "folder": folder});
        params
            .as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        typed::<method::TeamsSetProject>(&factory, params).await
    };
    let project = set(json!({"checks": [
        {"id": "default", "command": " just test "},
        {"id": "e2e", "name": "End to end", "command": "just e2e", "timeoutMinutes": 30,
            "platform": "mac", "when": ["merge", "final"]},
    ]}))
    .await
    .unwrap();
    assert_eq!(project.checks.len(), 2);
    assert_eq!(project.checks[0].command, "just test", "trimmed");
    assert_eq!(
        project.check_command.as_deref(),
        Some("just test"),
        "the default"
    );
    assert_eq!(project.checks[1].platform, Some(WorkPlatform::Mac));
    let good = json!({"id": "ok", "command": "true"});
    let long = "x".repeat(4097);
    for (bad, reason) in [
        (json!({"id": "Bad Id", "command": "true"}), "bad_id"),
        (json!({"id": "ok", "command": "true"}), "repeated"),
        (json!({"id": "two", "command": long}), "too_long"),
        (json!({"id": "two", "command": "  "}), "too_long"),
        (json!({"id": "two", "command": "a\u{0}b"}), "too_long"),
        (
            json!({"id": "two", "name": "a\nb", "command": "true"}),
            "bad_name",
        ),
        (
            json!({"id": "two", "name": "n".repeat(81), "command": "true"}),
            "bad_name",
        ),
        (
            json!({"id": "two", "command": "true", "timeoutMinutes": 0}),
            "out_of_range",
        ),
        (
            json!({"id": "two", "command": "true", "timeoutMinutes": 121}),
            "out_of_range",
        ),
        (
            json!({"id": "two", "command": "true", "when": []}),
            "no_when",
        ),
        (
            json!({"id": "two", "command": "true", "when": ["task", "task"]}),
            "repeated",
        ),
    ] {
        let error = set(json!({"checks": [good.clone(), bad.clone()]}))
            .await
            .unwrap_err();
        assert_eq!(error.code, cm_proto::ErrorCode::InvalidRequest, "{bad}");
        assert_eq!(error.params["field"], "checks", "{bad}");
        assert_eq!(error.params["reason"], reason, "{bad}");
        assert_eq!(error.params["index"], "1", "{bad}");
    }
    let many: Vec<Value> = (0..17)
        .map(|at| json!({"id": format!("c{at}"), "command": "true"}))
        .collect();
    let error = set(json!({"checks": many})).await.unwrap_err();
    assert_eq!(error.params["reason"], "too_long");
    assert!(!error.params.contains_key("index"));
    let error = set(json!({"checks": [], "checkCommand": "true"}))
        .await
        .unwrap_err();
    assert_eq!(error.params["reason"], "both");
    // Tasks name checks of the list only.
    let created = create(
        &factory,
        &team,
        json!([{"title": "E2E", "task": "Do it", "role": "coding", "work": {"checks": ["e2e"]}}]),
    )
    .await
    .unwrap();
    assert_eq!(
        created[0]
            .place
            .as_ref()
            .unwrap()
            .work
            .as_ref()
            .unwrap()
            .checks,
        ["e2e"]
    );
    let error = create(
        &factory,
        &team,
        json!([{"title": "Unit", "task": "Do it", "role": "coding", "work": {"checks": ["unit"]}}]),
    )
    .await
    .unwrap_err();
    assert!(error.contains("not in this project's list"), "{error}");
    // An empty check command removes the default and keeps the rest.
    let project = set(json!({"checkCommand": ""})).await.unwrap();
    assert_eq!(project.check_command, None);
    let ids: Vec<&str> = project
        .checks
        .iter()
        .map(|check| check.id.as_str())
        .collect();
    assert_eq!(ids, ["e2e"]);
    factory.stop().await;
}
