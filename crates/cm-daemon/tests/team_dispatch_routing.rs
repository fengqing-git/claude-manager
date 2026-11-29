//! Routing and placing tasks of a team through the protocol, with the simulated runtime and
//! workers the test plays (part A of `docs/team-dispatch.md`): Main leads, and the test gives
//! 程式設計 and other roles Alpha, Beta and Codex as each case needs.
//!
//! Run: `TMPDIR=/private/tmp/cmx/ cargo test -p cm-daemon --features fake --test
//! team_dispatch_routing` (a short TMPDIR: the daemon's socket lives there).
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;
mod work_orders_support;

use std::time::Duration;

use cm_proto::{ErrorCode, PlaceTeamTask, TeamJob, TeamJobState, method};
use common::TestDaemon;
use serde_json::{Value, json};
use work_orders_support::{Factory, Setup};

#[tokio::test]
async fn placing_a_task_checks_its_pin() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let pin = client
        .call::<method::TeamsPlaceTask>(PlaceTeamTask {
            job: "t0001".into(),
            role: None,
            worker: None,
            pin: true,
        })
        .await
        .unwrap_err();
    assert_eq!(pin.params["reason"], "pin_without_worker");
    let missing = client
        .call::<method::TeamsPlaceTask>(PlaceTeamTask {
            job: "t0001".into(),
            role: Some("coding".into()),
            worker: None,
            pin: false,
        })
        .await
        .unwrap_err();
    assert_eq!(missing.code, ErrorCode::NotFound);
}

/// A team over the factory's repository, its factory off: Main leads, and `roles` gives the
/// other roles their members.
async fn team(factory: &Factory, roles: &[(&str, Vec<Value>)]) -> String {
    let team = factory
        .ok(
            "teams.create",
            json!({"name": "Editor", "folders": [factory.repo.to_str().unwrap()]}),
        )
        .await;
    let id = team["id"].as_str().unwrap().to_owned();
    factory
        .ok("teams.update", json!({"team": id, "factoryRunning": false}))
        .await;
    set_members(factory, &id, "lead", vec![json!({"account": factory.main})]).await;
    for (role, members) in roles {
        set_members(factory, &id, role, members.clone()).await;
    }
    id
}

async fn set_members(factory: &Factory, team: &str, role: &str, workers: Vec<Value>) {
    let members: Vec<Value> = workers
        .into_iter()
        .map(|worker| json!({"worker": worker, "concurrency": 1}))
        .collect();
    factory
        .ok(
            "teams.setMembers",
            json!({"team": team, "role": role, "members": members}),
        )
        .await;
}

async fn create(factory: &Factory, team: &str, role: &str, title: &str) -> TeamJob {
    let created = factory
        .ok(
            "teams.createTasks",
            json!({"team": team, "folder": factory.repo.to_str().unwrap(), "tasks": [
                {"title": title, "task": format!("Do {title}"), "role": role},
            ]}),
        )
        .await;
    let mut jobs: Vec<TeamJob> = serde_json::from_value(created).unwrap();
    jobs.remove(0)
}

async fn place(factory: &Factory, params: Value) -> Result<TeamJob, cm_proto::ApiError> {
    factory
        .client
        .call::<method::TeamsPlaceTask>(serde_json::from_value(params).unwrap())
        .await
}

async fn reason(factory: &Factory, params: Value) -> String {
    let error = place(factory, params.clone())
        .await
        .expect_err(&format!("{params} is refused"));
    error.params["reason"]
        .to_string()
        .trim_matches('"')
        .to_owned()
}

fn placement(job: &TeamJob) -> cm_proto::TeamPlacement {
    job.place
        .as_ref()
        .and_then(|place| place.placement.clone())
        .unwrap_or_else(|| panic!("{} has a placement: {job:#?}", job.id))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_person_places_pins_and_unpins_a_task_and_hears_why_not() {
    let factory = Factory::start(Setup::default()).await;
    let team = team(
        &factory,
        &[(
            "coding",
            vec![
                json!({"account": factory.alpha}),
                json!({"account": factory.beta}),
            ],
        )],
    )
    .await;
    let job = create(&factory, &team, "coding", "Fix login").await;
    let id = job.id.as_str();
    assert_eq!(
        reason(&factory, json!({"job": id, "role": "lead"})).await,
        "lead_role"
    );
    assert_eq!(
        reason(&factory, json!({"job": id, "role": "nope"})).await,
        "unknown_role"
    );
    assert_eq!(
        reason(
            &factory,
            json!({"job": id, "worker": {"agent": factory.codex}, "pin": true})
        )
        .await,
        "not_in_role"
    );
    factory
        .ok(
            "teams.holdWorker",
            json!({"worker": {"account": factory.alpha}, "isHeld": true}),
        )
        .await;
    assert_eq!(
        reason(
            &factory,
            json!({"job": id, "worker": {"account": factory.alpha}})
        )
        .await,
        "member_held"
    );
    let pinned = place(
        &factory,
        json!({"job": id, "worker": {"account": factory.alpha}, "pin": true}),
    )
    .await
    .unwrap();
    let pin = placement(&pinned);
    assert_eq!(pin.step, cm_proto::TeamFallbackStep::Owner);
    assert!(pin.is_pinned);
    assert_eq!(pin.worker.unwrap().name, "Alpha");
    // The factory runs: Beta is free, but the task waits for Alpha.
    factory
        .ok(
            "teams.update",
            json!({"team": team, "factoryRunning": true}),
        )
        .await;
    let waiting = factory
        .until(id, "waiting for Alpha", |job| {
            job.waiting
                .as_ref()
                .and_then(|waiting| waiting.worker.as_ref())
                .is_some_and(|worker| worker.name == "Alpha")
        })
        .await;
    assert_eq!(waiting.state, TeamJobState::Queued);
    assert!(
        !factory
            .workers
            .starts_within(id, Duration::from_millis(300))
            .await
    );
    // Unpinned, it is routed again and goes to whoever is free.
    let unpinned = place(&factory, json!({"job": id, "pin": false}))
        .await
        .unwrap();
    assert!(!placement(&unpinned).is_pinned);
    let started = factory
        .until(id, "Beta on it", |job| job.helper == Some(factory.beta))
        .await;
    let reason_given = placement(&started);
    assert_eq!(reason_given.worker.unwrap().name, "Beta");
    assert_eq!(
        reason(&factory, json!({"job": id, "role": "coding"})).await,
        "task_running"
    );
    factory.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn codex_takes_algorithm_work_and_its_usage_limit_lowers_its_estimate() {
    let mut factory = Factory::start(Setup::default()).await;
    let team = team(
        &factory,
        &[(
            "coding",
            vec![
                json!({"account": factory.alpha}),
                json!({"agent": factory.codex}),
            ],
        )],
    )
    .await;
    let job = create(&factory, &team, "coding", "Faster diff").await;
    // Described as algorithm work while it waits: it stays in the role it named.
    let updated: TeamJob = serde_json::from_value(
        factory
            .ok(
                "team.update",
                json!({"job": job.id, "work": {"kind": "algorithm", "size": "medium"}}),
            )
            .await,
    )
    .unwrap();
    assert_eq!(placement(&updated).step, cm_proto::TeamFallbackStep::Named);
    assert_eq!(
        updated.place.as_ref().unwrap().work.as_ref().unwrap().kind,
        Some(cm_proto::WorkKind::Algorithm)
    );
    factory
        .ok(
            "teams.update",
            json!({"team": team, "factoryRunning": true}),
        )
        .await;
    let mut run = factory.workers.take_job(&job.id).await;
    assert!(run.is_codex(), "Codex, not Alpha, takes algorithm work");
    let running = factory.job(&job.id).await;
    let why = placement(&running);
    assert_eq!(why.worker.as_ref().unwrap().name, "Codex");
    assert!(
        why.factors
            .contains(&cm_proto::TeamPlacementFactor::Strength {
                kind: cm_proto::WorkKind::Algorithm
            }),
        "{why:?}"
    );
    run.say_stderr(
        "You've hit your usage limit. Upgrade to Pro, visit the usage page to purchase more \
         credits or try again later.",
    );
    run.exit(1);
    let workers = loop {
        let workers = factory.ok("teams.workers", Value::Null).await;
        let codex = workers
            .as_array()
            .unwrap()
            .iter()
            .find(|worker| worker["name"] == "Codex")
            .cloned()
            .unwrap();
        if codex["quota"]["limitsThisWeek"] == 1 {
            break codex;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    assert_eq!(workers["quota"]["basis"], "recent_limits", "{workers:#}");
    assert_eq!(workers["quota"]["leftPercent"], 60, "{workers:#}");
    factory.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_task_waits_to_be_routed_again_when_its_role_empties_and_a_card_waits_for_the_person() {
    let factory = Factory::start(Setup::default()).await;
    let team = team(
        &factory,
        &[
            ("coding", vec![json!({"account": factory.alpha})]),
            ("testing", vec![json!({"account": factory.beta})]),
        ],
    )
    .await;
    let job = create(&factory, &team, "coding", "Docs pass").await;
    // Asked for Codex, which 程式設計 does not have: it waits for the person's card.
    let updated: TeamJob = serde_json::from_value(
        factory
            .ok(
                "team.update",
                json!({"job": job.id, "work": {"kind": "algorithm", "engine": "codex"}}),
            )
            .await,
    )
    .unwrap();
    let waiting = placement(&updated);
    assert_eq!(waiting.step, cm_proto::TeamFallbackStep::NeedsOwner);
    let card = waiting.suggestion.clone().expect("a card");
    let suggestions = factory
        .client
        .call::<method::TeamsSuggestions>(cm_proto::TeamTarget { team: team.clone() })
        .await
        .unwrap();
    let shown = suggestions
        .into_iter()
        .find(|suggestion| suggestion.id == card)
        .unwrap();
    assert_eq!(shown.jobs, std::slice::from_ref(&job.id));
    let cm_proto::TeamSuggestionAction::AddMember { role, worker } = shown.action else {
        panic!("{shown:#?}");
    };
    assert_eq!((role.as_str(), worker.name.as_str()), ("coding", "Codex"));
    factory
        .ok(
            "teams.update",
            json!({"team": team, "factoryRunning": true}),
        )
        .await;
    let waits = factory
        .until(&job.id, "waiting for the person", |job| {
            job.waiting.is_some()
        })
        .await;
    assert_eq!(
        waits.waiting.unwrap().reason,
        cm_proto::TeamWaitReason::NeedsOwner
    );
    // The person adds Codex as the card says: the task is routed again and Codex takes it.
    set_members(
        &factory,
        &team,
        "coding",
        vec![
            json!({"account": factory.alpha}),
            json!({"agent": factory.codex}),
        ],
    )
    .await;
    let placed = factory
        .until(&job.id, "placed", |job| {
            job.place
                .as_ref()
                .and_then(|place| place.placement.as_ref())
                .is_some_and(|placement| placement.step != cm_proto::TeamFallbackStep::NeedsOwner)
        })
        .await;
    assert_eq!(placement(&placed).step, cm_proto::TeamFallbackStep::Role);

    // Another task in a role that empties waits to be routed again.
    factory
        .ok(
            "teams.update",
            json!({"team": team, "factoryRunning": false}),
        )
        .await;
    let other = create(&factory, &team, "testing", "Polish").await;
    set_members(&factory, &team, "testing", Vec::new()).await;
    factory
        .ok(
            "teams.update",
            json!({"team": team, "factoryRunning": true}),
        )
        .await;
    let emptied = factory
        .until(&other.id, "waiting for the role", |job| {
            job.waiting
                .as_ref()
                .is_some_and(|waiting| waiting.reason == cm_proto::TeamWaitReason::RoleEmpty)
        })
        .await;
    let until = emptied.waiting.unwrap().until.expect("when it moves");
    let ahead = until.duration_since(jiff::Timestamp::now());
    assert!(
        ahead > jiff::SignedDuration::from_mins(9) && ahead <= jiff::SignedDuration::from_mins(10),
        "{ahead:?}"
    );
    factory.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_task_waiting_for_the_person_is_routed_again_when_a_profile_changes() {
    let factory = Factory::start(Setup::default()).await;
    let team = team(
        &factory,
        &[
            ("testing", vec![json!({"account": factory.alpha})]),
            ("product", vec![json!({"account": factory.beta})]),
        ],
    )
    .await;
    let kinds = |role: &str, kinds: Vec<cm_proto::WorkKind>| cm_proto::SetTeamRoleKinds {
        team: team.clone(),
        role: role.into(),
        kinds: Some(kinds),
    };
    // Nobody covers UI design or frontend; Beta in 產品規劃 is strong only at docs.
    for (role, covered) in [
        ("ui_design", Vec::new()),
        ("coding", vec![cm_proto::WorkKind::Algorithm]),
    ] {
        factory
            .client
            .call::<method::TeamsSetRoleKinds>(kinds(role, covered))
            .await
            .unwrap();
    }
    let profile = |strengths| cm_proto::SetTeamWorkerProfile {
        worker: cm_proto::TeamMemberRef::Account(factory.beta),
        strengths: Some(strengths),
        cost: None,
    };
    factory
        .client
        .call::<method::TeamsSetProfile>(profile(vec![cm_proto::WorkKind::Docs]))
        .await
        .unwrap();
    let job = create(&factory, &team, "testing", "Settings page").await;
    set_members(&factory, &team, "testing", Vec::new()).await;
    let updated: TeamJob = serde_json::from_value(
        factory
            .ok(
                "team.update",
                json!({"job": job.id, "work": {"kind": "ui_design"}}),
            )
            .await,
    )
    .unwrap();
    assert_eq!(
        placement(&updated).step,
        cm_proto::TeamFallbackStep::NeedsOwner
    );
    // The person says Beta is good at UI design: Beta is lent for it.
    factory
        .client
        .call::<method::TeamsSetProfile>(profile(vec![
            cm_proto::WorkKind::Docs,
            cm_proto::WorkKind::UiDesign,
        ]))
        .await
        .unwrap();
    let lent = factory
        .until(&job.id, "lent to 產品規劃", |job| {
            job.place
                .as_ref()
                .and_then(|place| place.placement.as_ref())
                .is_some_and(|placement| placement.step == cm_proto::TeamFallbackStep::Borrowed)
        })
        .await;
    let lent = lent.place.unwrap();
    assert_eq!(lent.role.as_deref(), Some("product"));
    assert_eq!(lent.placement.unwrap().worker.unwrap().name, "Beta");
    factory.stop().await;
}
