//! Routing waiting tasks again, placing them and describing their work, on a team module with
//! tasks put straight on its board (`docs/team-dispatch.md`〈等擁有者的任務與重新遞補〉,
//! `teams.placeTask`, `team.update`'s `work`). The team's factory is off: nothing starts.
#![cfg(unix)]

use cm_proto::{
    PlaceTeamTask, TeamActivityWhat, TeamFallbackStep, TeamHandoverCause, TeamJobPlace,
    TeamJobState, TeamMember, TeamMemberRef, TeamPlacement, TeamQuotaBasis, TeamRole,
    TeamRolePreset, TeamSuggestionAction, TeamWork, UpdateTeamTask, WorkKind,
};
use jiff::Timestamp;
use serde_json::json;

use crate::team::board::Entry;
use crate::team::board::tests::entry;
use crate::team::jobs::Refusal;
use crate::team::tests::{Fixture, fixture};

const TEAM: &str = "gdsp02";

fn role(preset: TeamRolePreset, members: &[(&TeamMemberRef, &str)]) -> TeamRole {
    TeamRole {
        id: preset.id().into(),
        preset: Some(preset),
        name: None,
        duty: None,
        avatar: preset.default_avatar(),
        model: None,
        effort: None,
        rules: cm_proto::TeamRoleRules::default(),
        kinds: preset.default_kinds().to_vec(),
        has_own_kinds: false,
        members: members
            .iter()
            .map(|(worker, name)| TeamMember {
                worker: (*worker).clone(),
                name: (*name).into(),
                concurrency: 1,
                running: 0,
                model: None,
                effort: None,
            })
            .collect(),
    }
}

fn team(roles: Vec<TeamRole>) -> cm_proto::Team {
    cm_proto::Team {
        id: TEAM.into(),
        name: Some("Editor".into()),
        from_account: None,
        folders: Vec::new(),
        rules: cm_proto::TeamRules::default(),
        factory_running: false,
        roles,
        dispatch: cm_proto::TeamDispatchPolicy::default(),
        created_at: Timestamp::UNIX_EPOCH,
        updated_at: Timestamp::UNIX_EPOCH,
    }
}

fn accounts(fixture: &Fixture) -> (TeamMemberRef, TeamMemberRef, TeamMemberRef) {
    (
        TeamMemberRef::Account(fixture.main),
        TeamMemberRef::Account(fixture.helper),
        TeamMemberRef::Account(fixture.other),
    )
}

fn placement(step: TeamFallbackStep, role: &str, kind: Option<WorkKind>) -> TeamPlacement {
    TeamPlacement {
        step,
        role: Some(role.into()),
        from_role: None,
        kind,
        worker: None,
        factors: Vec::new(),
        is_pinned: false,
        suggestion: None,
        at: Timestamp::UNIX_EPOCH,
    }
}

fn work(kind: WorkKind) -> TeamWork {
    TeamWork {
        kind: Some(kind),
        ..TeamWork::default()
    }
}

fn team_place(
    role: &str,
    work: Option<TeamWork>,
    placement: Option<TeamPlacement>,
) -> TeamJobPlace {
    TeamJobPlace {
        team: TEAM.into(),
        role: Some(role.into()),
        goal: None,
        progress: None,
        handovers: 0,
        is_legacy: false,
        work,
        placement,
        flow: cm_proto::TeamJobFlow::default(),
    }
}

/// A task of `role` that never started.
async fn queued(
    fixture: &Fixture,
    id: &str,
    role: &str,
    work: Option<TeamWork>,
    placement: Option<TeamPlacement>,
) {
    let mut task = Entry::new_waiting(id.into(), fixture.main, Timestamp::now());
    task.job.folder = fixture.repo.display().to_string();
    task.job.title = id.into();
    // Stored tasks are numbered from 1, each its own.
    task.job.number = fixture
        .team
        .board()
        .entries()
        .map(|entry| entry.job.number)
        .max()
        .unwrap_or(0)
        + 1;
    task.job.place = Some(team_place(role, work, placement));
    fixture.team.board().insert(task);
    fixture.team.save(id).await;
    assert!(fixture.team.keep_dispatch(id).await);
    let wanted = id.to_owned();
    let stored = fixture
        .store
        .call(move |store| {
            Ok(store
                .list_team_jobs()?
                .into_iter()
                .any(|job| job.id == wanted))
        })
        .await
        .unwrap();
    assert!(stored, "{id} is stored");
}

fn placement_of(fixture: &Fixture, id: &str) -> TeamPlacement {
    fixture
        .team
        .job(id)
        .and_then(|job| job.place)
        .and_then(|place| place.placement)
        .unwrap_or_else(|| panic!("{id} has a placement"))
}

fn role_of(fixture: &Fixture, id: &str) -> String {
    fixture.team.job(id).unwrap().place.unwrap().role.unwrap()
}

async fn feed(fixture: &Fixture) -> Vec<TeamActivityWhat> {
    fixture
        .team
        .recent_activity(TEAM, 100)
        .await
        .into_iter()
        .map(|line| line.what)
        .collect()
}

#[tokio::test]
async fn a_task_waiting_for_the_person_is_placed_once_the_team_can_take_it() {
    let fixture = fixture().await;
    let (main, lucky, _) = accounts(&fixture);
    let lead = role(TeamRolePreset::Lead, &[(&main, "Main")]);
    fixture
        .team
        .put_role_team(team(vec![lead.clone(), role(TeamRolePreset::Coding, &[])]))
        .await;
    queued(
        &fixture,
        "t0001",
        "coding",
        Some(work(WorkKind::Algorithm)),
        Some(placement(
            TeamFallbackStep::NeedsOwner,
            "coding",
            Some(WorkKind::Algorithm),
        )),
    )
    .await;
    fixture.team.reroute_team(TEAM).await;
    let waiting = placement_of(&fixture, "t0001");
    assert_eq!(waiting.step, TeamFallbackStep::NeedsOwner);
    let card = waiting.suggestion.clone().expect("a card for the person");
    let cards = crate::teams::dispatch::suggest(
        &fixture.store,
        &fixture.events,
        TEAM,
        None,
        Some(WorkKind::Algorithm),
        Vec::new(),
        TeamSuggestionAction::AddMember {
            role: "coding".into(),
            worker: cm_proto::TeamMemberName {
                worker: main.clone(),
                name: "Main".into(),
            },
        },
    )
    .await
    .unwrap();
    assert_eq!(
        cards.id, card,
        "the card offers Main, the first account, for coding"
    );
    assert_eq!(cards.jobs, ["t0001"]);
    let suggested = |what: &TeamActivityWhat| matches!(what, TeamActivityWhat::Suggested { .. });
    assert_eq!(
        feed(&fixture)
            .await
            .iter()
            .filter(|what| suggested(what))
            .count(),
        1
    );
    // Routed again with nothing changed: the same card, nothing new in the feed.
    fixture.team.reroute_team(TEAM).await;
    assert_eq!(
        placement_of(&fixture, "t0001").suggestion,
        Some(card.clone())
    );
    assert_eq!(
        feed(&fixture)
            .await
            .iter()
            .filter(|what| suggested(what))
            .count(),
        1
    );
    // The person dismissed the card: a task joining it asks nobody, so the feed is quiet.
    let dismissed = card.clone();
    fixture
        .store
        .call(move |store| store.decide_team_suggestion(&dismissed, "dismissed", Timestamp::now()))
        .await
        .unwrap();
    queued(
        &fixture,
        "t0001b",
        "coding",
        Some(work(WorkKind::Algorithm)),
        Some(placement(
            TeamFallbackStep::NeedsOwner,
            "coding",
            Some(WorkKind::Algorithm),
        )),
    )
    .await;
    fixture.team.reroute_team(TEAM).await;
    assert_eq!(
        placement_of(&fixture, "t0001b").suggestion,
        Some(card.clone()),
        "on the dismissed card"
    );
    assert_eq!(
        feed(&fixture)
            .await
            .iter()
            .filter(|what| suggested(what))
            .count(),
        1
    );

    // Lucky joins 程式設計: the task is placed there.
    fixture
        .team
        .put_role_team(team(vec![
            lead,
            role(TeamRolePreset::Coding, &[(&lucky, "Lucky")]),
        ]))
        .await;
    fixture.team.reroute_team(TEAM).await;
    let placed = placement_of(&fixture, "t0001");
    assert_eq!(placed.step, TeamFallbackStep::Role);
    assert_eq!(placed.role.as_deref(), Some("coding"));
    assert_eq!(placed.suggestion, None);
    assert!(
        feed(&fixture).await.contains(&TeamActivityWhat::Rerouted {
            from: None,
            step: TeamFallbackStep::Role,
        }),
        "placed in the role it waited in: no role it left for having nobody"
    );
    // Kept: a restart reads it back.
    fixture.team.recall_dispatch().await;
    assert_eq!(placement_of(&fixture, "t0001").step, TeamFallbackStep::Role);
}

#[tokio::test]
async fn a_task_whose_role_emptied_moves_on_with_its_work_unless_the_person_placed_it() {
    let fixture = fixture().await;
    let (main, lucky, other) = accounts(&fixture);
    let mut architecture = role(TeamRolePreset::Architecture, &[(&other, "Other")]);
    architecture.kinds = vec![WorkKind::Algorithm];
    architecture.has_own_kinds = true;
    fixture
        .team
        .put_role_team(team(vec![
            role(TeamRolePreset::Lead, &[(&main, "Main")]),
            role(TeamRolePreset::Coding, &[]),
            architecture,
        ]))
        .await;
    // Lucky worked on it in 程式設計 and left the role.
    let mut task = entry("t0002", fixture.main, fixture.helper, TeamJobState::Queued);
    task.job.place = Some(team_place(
        "coding",
        Some(work(WorkKind::Algorithm)),
        Some(placement(
            TeamFallbackStep::Role,
            "coding",
            Some(WorkKind::Algorithm),
        )),
    ));
    task.job.helper_name = "Lucky".into();
    let branch = task.job.branch.clone();
    fixture.team.board().insert(task);
    fixture.team.save("t0002").await;
    let mut owner = placement(TeamFallbackStep::Owner, "coding", Some(WorkKind::Algorithm));
    queued(
        &fixture,
        "t0owner",
        "coding",
        Some(work(WorkKind::Algorithm)),
        Some(owner.clone()),
    )
    .await;
    owner.step = TeamFallbackStep::Role;
    owner.is_pinned = true;
    owner.worker = Some(cm_proto::TeamMemberName {
        worker: lucky,
        name: "Lucky".into(),
    });
    queued(
        &fixture,
        "t0pin",
        "coding",
        Some(work(WorkKind::Algorithm)),
        Some(owner),
    )
    .await;
    queued(
        &fixture,
        "t0paused",
        "coding",
        Some(work(WorkKind::Algorithm)),
        None,
    )
    .await;
    fixture
        .team
        .change("t0paused", true, |entry| {
            entry.job.state = TeamJobState::Paused
        })
        .await;

    fixture
        .team
        .reroute_unplaced(vec![
            "t0002".into(),
            "t0owner".into(),
            "t0pin".into(),
            "t0paused".into(),
        ])
        .await;
    let moved = placement_of(&fixture, "t0002");
    assert_eq!(moved.step, TeamFallbackStep::Role);
    assert_eq!(moved.role.as_deref(), Some("architecture"));
    assert_eq!(moved.from_role.as_deref(), Some("coding"));
    {
        let board = fixture.team.board();
        let entry = board.get("t0002").unwrap();
        assert_eq!(entry.role(), Some((TEAM, "architecture")));
        assert_eq!(entry.job.branch, branch, "its branch goes with it");
        assert_eq!(entry.job.helper, None);
        assert_eq!(
            entry.avoid,
            Some(crate::team::scheduler::plan::WorkerKey::Account(
                fixture.helper
            ))
        );
        assert_eq!(entry.avoid_cause, Some(TeamHandoverCause::Rerouted));
    }
    assert!(feed(&fixture).await.contains(&TeamActivityWhat::Rerouted {
        from: Some("coding".into()),
        step: TeamFallbackStep::Role,
    }));
    for stays in ["t0owner", "t0pin", "t0paused"] {
        assert_eq!(role_of(&fixture, stays), "coding", "{stays}");
    }
}

#[tokio::test]
async fn a_new_kind_routes_a_task_that_never_started_again() {
    let fixture = fixture().await;
    let (main, lucky, other) = accounts(&fixture);
    fixture
        .team
        .put_role_team(team(vec![
            role(TeamRolePreset::Lead, &[(&main, "Main")]),
            role(TeamRolePreset::Coding, &[(&lucky, "Lucky")]),
            role(TeamRolePreset::UiDesign, &[(&other, "Other")]),
        ]))
        .await;
    let by_kind = Some(placement(
        TeamFallbackStep::Role,
        "coding",
        Some(WorkKind::Algorithm),
    ));
    queued(
        &fixture,
        "t0003",
        "coding",
        Some(work(WorkKind::Algorithm)),
        by_kind,
    )
    .await;
    let owner = Some(placement(
        TeamFallbackStep::Owner,
        "coding",
        Some(WorkKind::Algorithm),
    ));
    queued(
        &fixture,
        "t0004",
        "coding",
        Some(work(WorkKind::Algorithm)),
        owner,
    )
    .await;
    queued(&fixture, "t0005", "coding", None, None).await;
    let update = |id: &str, work: serde_json::Value| -> UpdateTeamTask {
        serde_json::from_value(json!({"job": id, "work": work})).unwrap()
    };
    let design = json!({"kind": "ui_design", "areas": ["./src/ui/"]});
    let job = fixture
        .team
        .update_task(update("t0003", design.clone()))
        .await
        .unwrap();
    let place = job.place.unwrap();
    assert_eq!(place.role.as_deref(), Some("ui_design"));
    assert!(
        feed(&fixture).await.contains(&TeamActivityWhat::Rerouted {
            from: None,
            step: TeamFallbackStep::Role,
        }),
        "a new kind, not a role that had nobody"
    );
    assert_eq!(place.work.as_ref().unwrap().areas, ["src/ui"]);
    assert_eq!(place.placement.unwrap().step, TeamFallbackStep::Role);
    let kept = fixture
        .store
        .call(|store| store.team_job_dispatch("t0003"))
        .await
        .unwrap()
        .unwrap();
    assert!(kept.work.unwrap().contains("ui_design"));
    // Placed by the person: its description changes, not its role.
    fixture
        .team
        .update_task(update("t0004", design.clone()))
        .await
        .unwrap();
    assert_eq!(role_of(&fixture, "t0004"), "coding");
    // Named before dispatch: it stays in a role that can still take it.
    fixture
        .team
        .update_task(update("t0005", json!({"kind": "docs"})))
        .await
        .unwrap();
    assert_eq!(role_of(&fixture, "t0005"), "coding");
    assert_eq!(
        placement_of(&fixture, "t0005").step,
        TeamFallbackStep::Named
    );
    // Started once: the description changes, the task stays.
    fixture
        .team
        .change("t0005", true, |entry| {
            entry.job.run_started_at = Some(Timestamp::now());
        })
        .await;
    fixture
        .team
        .update_task(update("t0005", design))
        .await
        .unwrap();
    assert_eq!(role_of(&fixture, "t0005"), "coding");
    let refused = fixture
        .team
        .update_task(update("t0003", json!({"areas": ["../up"]})))
        .await
        .unwrap_err();
    assert!(matches!(refused, Refusal::NotNow(_)), "{refused:?}");
}

fn place(
    job: &str,
    role: Option<&str>,
    worker: Option<&TeamMemberRef>,
    pin: bool,
) -> PlaceTeamTask {
    PlaceTeamTask {
        job: job.into(),
        role: role.map(str::to_owned),
        worker: worker.cloned(),
        pin,
    }
}

fn reason(refusal: Refusal) -> &'static str {
    match refusal {
        Refusal::Coded { reason, .. } => reason,
        other => panic!("not coded: {other:?}"),
    }
}

#[tokio::test]
async fn placing_a_task_moves_or_pins_it_and_says_why_it_cannot() {
    let fixture = fixture().await;
    let (main, lucky, other) = accounts(&fixture);
    fixture
        .team
        .put_role_team(team(vec![
            role(TeamRolePreset::Lead, &[(&main, "Main")]),
            role(
                TeamRolePreset::Coding,
                &[(&lucky, "Lucky"), (&other, "Other")],
            ),
            role(TeamRolePreset::Docs, &[]),
        ]))
        .await;
    let by_kind = Some(placement(
        TeamFallbackStep::Role,
        "coding",
        Some(WorkKind::Docs),
    ));
    queued(
        &fixture,
        "t0006",
        "coding",
        Some(work(WorkKind::Docs)),
        by_kind,
    )
    .await;
    let team = &fixture.team;
    assert_eq!(
        team.place_task(place("t9999", Some("coding"), None, false))
            .await
            .unwrap_err(),
        Refusal::Unknown
    );
    for (role, why) in [
        ("lead", "lead_role"),
        ("Lead", "lead_role"),
        ("nope", "unknown_role"),
    ] {
        let refusal = team
            .place_task(place("t0006", Some(role), None, false))
            .await
            .unwrap_err();
        assert_eq!(reason(refusal), why, "{role}");
    }
    let refusal = team
        .place_task(place("t0006", None, Some(&main), true))
        .await
        .unwrap_err();
    assert_eq!(reason(refusal), "not_in_role");
    // Handed to Lucky now: Lucky must be able to take it now.
    team.keep_hold(&lucky, true).await.unwrap();
    let refusal = team
        .place_task(place("t0006", None, Some(&lucky), false))
        .await
        .unwrap_err();
    assert_eq!(reason(refusal), "member_held");
    // Pinned, it waits for Lucky whatever Lucky does now.
    let job = team
        .place_task(place("t0006", None, Some(&lucky), true))
        .await
        .unwrap();
    let pinned = job.place.unwrap().placement.unwrap();
    assert_eq!(pinned.step, TeamFallbackStep::Owner);
    assert!(pinned.is_pinned);
    assert_eq!(pinned.worker.unwrap().name, "Lucky");
    team.keep_hold(&lucky, false).await.unwrap();
    // Unpinned: Claude Manager routes it again, by its kind.
    let job = team
        .place_task(place("t0006", None, None, false))
        .await
        .unwrap();
    let routed = job.place.unwrap().placement.unwrap();
    assert!(!routed.is_pinned);
    assert_eq!(
        routed.step,
        TeamFallbackStep::RelatedRole,
        "chores in 程式設計"
    );
    // Moved to 文件撰寫 by the person, members or not.
    let job = team
        .place_task(place("t0006", Some("docs"), None, false))
        .await
        .unwrap();
    let moved = job.place.unwrap();
    assert_eq!(moved.role.as_deref(), Some("docs"));
    let moved = moved.placement.unwrap();
    assert_eq!(moved.step, TeamFallbackStep::Owner);
    assert_eq!(
        moved.from_role, None,
        "the person's choice, not a role that had nobody"
    );
    // Only while it waits, paused or failed.
    for (state, why) in [
        (TeamJobState::Working, "task_running"),
        (TeamJobState::Review, "task_not_movable"),
    ] {
        team.change("t0006", false, |entry| entry.job.state = state)
            .await;
        let refusal = team
            .place_task(place("t0006", Some("coding"), None, false))
            .await
            .unwrap_err();
        assert_eq!(reason(refusal), why);
    }
    // Waiting for a role the team does not have yet: a member needs the role named.
    queued(
        &fixture,
        "t0007",
        "ui_design",
        Some(work(WorkKind::UiDesign)),
        Some(placement(
            TeamFallbackStep::NeedsOwner,
            "ui_design",
            Some(WorkKind::UiDesign),
        )),
    )
    .await;
    let refusal = team
        .place_task(place("t0007", None, Some(&lucky), false))
        .await
        .unwrap_err();
    assert_eq!(reason(refusal), "not_in_role");
    let job = team
        .place_task(place("t0007", Some("coding"), Some(&lucky), false))
        .await
        .unwrap();
    assert_eq!(
        job.place.unwrap().placement.unwrap().step,
        TeamFallbackStep::Owner
    );
    // An old task of no team.
    let mut old = entry("t0008", fixture.main, fixture.helper, TeamJobState::Queued);
    old.job.place = None;
    fixture.team.board().insert(old);
    let refusal = team
        .place_task(place("t0008", Some("coding"), None, false))
        .await
        .unwrap_err();
    assert_eq!(reason(refusal), "not_a_team_task");
}

#[tokio::test]
async fn an_agents_limits_lower_its_estimate_and_the_members_view_shows_it() {
    let fixture = fixture().await;
    let (main, _, _) = accounts(&fixture);
    let record = cm_store::HostAgentRecord {
        id: "a0cdx".into(),
        name: "Codex".into(),
        kind: "codex".into(),
        cli: None,
        program: "/nowhere/codex".into(),
        args: Vec::new(),
        model: None,
        effort: None,
        concurrency: 1,
        version: None,
        created_at: Timestamp::UNIX_EPOCH,
    };
    fixture
        .store
        .call(move |store| store.add_host_agent(&record))
        .await
        .unwrap();
    let codex = TeamMemberRef::Agent("a0cdx".into());
    fixture
        .team
        .put_role_team(team(vec![
            role(TeamRolePreset::Lead, &[(&main, "Main")]),
            role(TeamRolePreset::Coding, &[(&codex, "Codex")]),
        ]))
        .await;
    let now = Timestamp::now();
    for hours in [30, 1] {
        fixture
            .team
            .record_agent_limit(
                "a0cdx",
                now - jiff::SignedDuration::from_hours(hours),
                Some(now + jiff::SignedDuration::from_hours(1)),
                None,
            )
            .await;
    }
    let views = fixture.team.worker_views().await;
    let quota = |worker: &TeamMemberRef| {
        views
            .iter()
            .find(|view| view.worker == *worker)
            .and_then(|view| view.quota.clone())
            .unwrap()
    };
    let agent = quota(&codex);
    assert_eq!(agent.basis, TeamQuotaBasis::RecentLimits);
    assert_eq!(agent.limits_this_week, 2);
    assert_eq!(
        agent.left_percent, 60,
        "650, capped at 600 until an hour after the reset"
    );
    let account = quota(&main);
    assert_eq!(account.basis, TeamQuotaBasis::Unknown);
    assert_eq!(account.left_percent, 80);
    assert_eq!(
        fixture.team.agent_headroom(now).await["a0cdx"].permille,
        600
    );
}

/// A card's state as the store keeps it.
async fn card_state(fixture: &Fixture, card: &str) -> String {
    let card = card.to_owned();
    fixture
        .store
        .call(move |store| store.team_suggestion(&card))
        .await
        .unwrap()
        .unwrap()
        .state
}

/// Main leads; 程式設計 has Lucky, the other roles are empty, and the factory is off.
async fn lucky_codes(fixture: &Fixture) {
    let (main, lucky, _) = accounts(fixture);
    fixture
        .team
        .put_role_team(team(vec![
            role(TeamRolePreset::Lead, &[(&main, "Main")]),
            role(TeamRolePreset::Coding, &[(&lucky, "Lucky")]),
            role(TeamRolePreset::Testing, &[]),
        ]))
        .await;
}

/// A task waiting in 測試 for the person, on its card.
async fn waits_for_owner(fixture: &Fixture, id: &str) -> String {
    queued(
        fixture,
        id,
        "testing",
        Some(work(WorkKind::Testing)),
        Some(placement(
            TeamFallbackStep::NeedsOwner,
            "testing",
            Some(WorkKind::Testing),
        )),
    )
    .await;
    fixture.team.reroute_team(TEAM).await;
    placement_of(fixture, id).suggestion.expect("on a card")
}

#[tokio::test]
async fn a_task_moved_by_name_is_placed_there_and_leaves_its_card() {
    let fixture = fixture().await;
    lucky_codes(&fixture).await;
    let card = waits_for_owner(&fixture, "t0010").await;
    let update: UpdateTeamTask =
        serde_json::from_value(json!({"job": "t0010", "role": "coding"})).unwrap();
    fixture.team.update_task(update).await.unwrap();
    let placed = placement_of(&fixture, "t0010");
    assert_eq!(placed.step, TeamFallbackStep::Named);
    assert_eq!(placed.role.as_deref(), Some("coding"));
    assert_eq!(placed.kind, Some(WorkKind::Testing));
    assert_eq!(placed.suggestion, None);
    assert_eq!(card_state(&fixture, &card).await, "obsolete");
    assert_ne!(
        fixture
            .team
            .job("t0010")
            .unwrap()
            .waiting
            .map(|waiting| waiting.reason),
        Some(cm_proto::TeamWaitReason::NeedsOwner)
    );
    // A new description in the same call: it stays where it was named, by its new kind.
    let card = waits_for_owner(&fixture, "t0011").await;
    let update: UpdateTeamTask =
        serde_json::from_value(json!({"job": "t0011", "role": "coding", "work": {"kind": "docs"}}))
            .unwrap();
    fixture.team.update_task(update).await.unwrap();
    let placed = placement_of(&fixture, "t0011");
    assert_eq!(
        (placed.step, placed.role.as_deref(), placed.kind),
        (
            TeamFallbackStep::Named,
            Some("coding"),
            Some(WorkKind::Docs)
        )
    );
    assert_eq!(card_state(&fixture, &card).await, "obsolete");
    // The person hands it to Lucky: placed by them, for Lucky.
    waits_for_owner(&fixture, "t0012").await;
    let update: UpdateTeamTask =
        serde_json::from_value(json!({"job": "t0012", "role": "coding"})).unwrap();
    fixture.team.update_task(update).await.unwrap();
    fixture
        .team
        .reassign_to(
            "t0012",
            None,
            Some(TeamMemberRef::Account(fixture.helper)),
            cm_proto::TeamSpeaker::User,
        )
        .await
        .unwrap();
    let placed = placement_of(&fixture, "t0012");
    assert_eq!(placed.step, TeamFallbackStep::Owner);
    assert_eq!(placed.worker.unwrap().name, "Lucky");
    assert!(!placed.is_pinned);
}

#[tokio::test]
async fn a_cancelled_or_deleted_task_leaves_its_card() {
    let fixture = fixture().await;
    lucky_codes(&fixture).await;
    let card = waits_for_owner(&fixture, "t0013").await;
    fixture
        .team
        .cancel("t0013", cm_proto::TeamSpeaker::User)
        .await
        .unwrap();
    assert_eq!(card_state(&fixture, &card).await, "obsolete");
    let card = waits_for_owner(&fixture, "t0014").await;
    assert_ne!(card_state(&fixture, &card).await, "obsolete");
    let deleted = fixture
        .team
        .delete(cm_proto::DeleteTeamJobs {
            jobs: vec!["t0014".into()],
            cancel: false,
            clean: false,
            force: false,
        })
        .await
        .unwrap();
    assert_eq!(deleted.deleted, ["t0014"]);
    assert_eq!(card_state(&fixture, &card).await, "obsolete");
}

#[tokio::test]
async fn a_paused_task_waiting_for_the_person_is_placed_when_the_team_changes() {
    let fixture = fixture().await;
    lucky_codes(&fixture).await;
    waits_for_owner(&fixture, "t0015").await;
    fixture
        .team
        .change("t0015", true, |entry| {
            entry.job.state = TeamJobState::Paused
        })
        .await;
    let (main, lucky, other) = accounts(&fixture);
    fixture
        .team
        .put_role_team(team(vec![
            role(TeamRolePreset::Lead, &[(&main, "Main")]),
            role(TeamRolePreset::Coding, &[(&lucky, "Lucky")]),
            role(TeamRolePreset::Testing, &[(&other, "Other")]),
        ]))
        .await;
    fixture.team.reroute_team(TEAM).await;
    let placed = placement_of(&fixture, "t0015");
    assert_eq!(placed.step, TeamFallbackStep::Role);
    assert_eq!(placed.role.as_deref(), Some("testing"));
    assert_eq!(
        fixture.team.job("t0015").unwrap().state,
        TeamJobState::Paused,
        "still the person's to resume"
    );
}

#[tokio::test]
async fn a_task_waiting_to_borrow_a_busy_member_gets_its_chance_when_a_run_ends() {
    let fixture = fixture().await;
    let (main, lucky, _) = accounts(&fixture);
    // Nobody covers UI design or frontend; Lucky in 產品規劃 can do it.
    let mut coding = role(TeamRolePreset::Coding, &[]);
    coding.kinds = vec![WorkKind::Algorithm];
    coding.has_own_kinds = true;
    fixture
        .team
        .put_role_team(team(vec![
            role(TeamRolePreset::Lead, &[(&main, "Main")]),
            coding,
            role(TeamRolePreset::UiDesign, &[]),
            role(TeamRolePreset::Product, &[(&lucky, "Lucky")]),
        ]))
        .await;
    let mut busy = entry("t0016", fixture.main, fixture.helper, TeamJobState::Working);
    busy.job.number = 16;
    busy.job.place = Some(team_place("product", None, None));
    fixture.team.board().insert(busy);
    queued(
        &fixture,
        "t0017",
        "ui_design",
        Some(work(WorkKind::UiDesign)),
        Some(placement(
            TeamFallbackStep::NeedsOwner,
            "ui_design",
            Some(WorkKind::UiDesign),
        )),
    )
    .await;
    fixture.team.reroute_team(TEAM).await;
    assert_eq!(
        placement_of(&fixture, "t0017").step,
        TeamFallbackStep::NeedsOwner
    );
    // Lucky's run ends: the next pass gives the waiting task another chance.
    fixture
        .team
        .change("t0016", false, |entry| {
            entry.job.state = TeamJobState::Review
        })
        .await;
    fixture.team.board().reroute_due(TEAM);
    fixture.team.reroute_due().await;
    let lent = placement_of(&fixture, "t0017");
    assert_eq!(lent.step, TeamFallbackStep::Borrowed);
    assert_eq!(lent.role.as_deref(), Some("product"));
    // Not again so soon: the team stays due for a later pass.
    fixture.team.board().reroute_due(TEAM);
    let due = fixture.team.board().take_reroutes_due(
        tokio::time::Instant::now(),
        std::time::Duration::from_secs(5),
    );
    assert!(due.is_empty());
}

#[tokio::test]
async fn a_task_routed_away_from_an_empty_role_stays_when_its_member_comes_back() {
    let fixture = fixture().await;
    let (main, lucky, other) = accounts(&fixture);
    let mut architecture = role(TeamRolePreset::Architecture, &[(&other, "Other")]);
    architecture.kinds = vec![WorkKind::Algorithm];
    architecture.has_own_kinds = true;
    let mut empty = team(vec![
        role(TeamRolePreset::Lead, &[(&main, "Main")]),
        role(TeamRolePreset::Coding, &[]),
        architecture,
    ]);
    empty.factory_running = true;
    fixture.team.put_role_team(empty.clone()).await;
    queued(
        &fixture,
        "t0018",
        "coding",
        Some(work(WorkKind::Algorithm)),
        Some(placement(
            TeamFallbackStep::Role,
            "coding",
            Some(WorkKind::Algorithm),
        )),
    )
    .await;
    // Its role is empty: it says so in the feed, and when it moves.
    fixture.team.schedule().await;
    let waiting = fixture.team.job("t0018").unwrap().waiting.unwrap();
    assert_eq!(waiting.reason, cm_proto::TeamWaitReason::RoleEmpty);
    assert!(
        feed(&fixture).await.iter().any(
            |what| matches!(what, TeamActivityWhat::Queued { until } if *until == waiting.until)
        )
    );
    let mut stopped = empty;
    stopped.factory_running = false;
    fixture.team.put_role_team(stopped.clone()).await;
    fixture.team.reroute_unplaced(vec!["t0018".into()]).await;
    assert_eq!(role_of(&fixture, "t0018"), "architecture");
    // Lucky comes back to 程式設計: the task stays where it went.
    stopped.roles[1].members = role(TeamRolePreset::Coding, &[(&lucky, "Lucky")]).members;
    fixture.team.put_role_team(stopped).await;
    fixture.team.reroute_team(TEAM).await;
    fixture.team.schedule().await;
    assert_eq!(role_of(&fixture, "t0018"), "architecture");
    assert_eq!(
        placement_of(&fixture, "t0018").from_role.as_deref(),
        Some("coding")
    );
}

#[tokio::test]
async fn the_apps_new_description_names_only_checks_the_project_allows() {
    let fixture = fixture().await;
    lucky_codes(&fixture).await;
    queued(
        &fixture,
        "t0019",
        "coding",
        Some(work(WorkKind::Docs)),
        None,
    )
    .await;
    let update: UpdateTeamTask = serde_json::from_value(
        json!({"job": "t0019", "work": {"kind": "docs", "checks": ["default"]}}),
    )
    .unwrap();
    let refused = fixture.team.update_task(update).await.unwrap_err();
    let Refusal::NotNow(text) = refused else {
        panic!("{refused:?}");
    };
    assert!(text.contains("set no check"), "{text}");
}

#[tokio::test]
async fn the_person_cannot_hand_a_task_to_a_member_of_another_engine_than_it_asks_for() {
    let fixture = fixture().await;
    lucky_codes(&fixture).await;
    let mut asked = work(WorkKind::Algorithm);
    asked.engine = Some(cm_proto::WorkerEngine::Codex);
    queued(&fixture, "t0020", "coding", Some(asked), None).await;
    let lucky = TeamMemberRef::Account(fixture.helper);
    for pin in [false, true] {
        let refusal = fixture
            .team
            .place_task(place("t0020", None, Some(&lucky), pin))
            .await
            .unwrap_err();
        let Refusal::Coded { reason, text } = &refusal else {
            panic!("{refusal:?}");
        };
        assert_eq!(*reason, "engine_mismatch");
        assert!(text.contains("Lucky does not run codex"), "{text}");
    }
    // Asked for Claude, an account is fine.
    fixture
        .team
        .change("t0020", true, |entry| {
            let work = entry.job.place.as_mut().unwrap().work.as_mut().unwrap();
            work.engine = Some(cm_proto::WorkerEngine::Claude);
        })
        .await;
    let job = fixture
        .team
        .place_task(place("t0020", None, Some(&lucky), true))
        .await
        .unwrap();
    assert!(job.place.unwrap().placement.unwrap().is_pinned);
}
