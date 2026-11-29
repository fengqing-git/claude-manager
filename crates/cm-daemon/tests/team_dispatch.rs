//! The phase 1 dispatch methods through the protocol (`docs/team-dispatch.md`): a team's
//! dispatch policy, the kinds its roles cover, worker profiles with the person's own setting,
//! and the suggestion methods (cards themselves come from routing: `team_dispatch_lead.rs`).
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::os::unix::fs::PermissionsExt;

use cm_client::Client;
use cm_proto::{
    ActOnTeamSuggestion, CostPreference, CostTier, CrossReview, ErrorCode, Event, HostAgentKind,
    NewHostAgent, NewTeam, ProfileClass, SetTeamDispatchPolicy, SetTeamRoleKinds,
    SetTeamWorkerProfile, Team, TeamDispatchPolicy, TeamMemberRef, TeamRolePreset, TeamTarget,
    WorkKind, WorkPlatform, WorkerEngine, method,
};
use common::{TestDaemon, create_instance, next_event};

async fn new_team(client: &Client) -> Team {
    client
        .call::<method::TeamsCreate>(NewTeam {
            name: "Editor".into(),
            folders: Vec::new(),
            with_presets: true,
        })
        .await
        .unwrap()
}

fn kinds_of(team: &Team, role: &str) -> (Vec<WorkKind>, bool) {
    let role = team.roles.iter().find(|found| found.id == role).unwrap();
    (role.kinds.clone(), role.has_own_kinds)
}

fn policy(team: &str) -> SetTeamDispatchPolicy {
    SetTeamDispatchPolicy {
        team: team.into(),
        cost: None,
        allow_borrowing: None,
        cross_review: None,
        lead_does_small: None,
        lead_max_minutes: None,
        max_running: None,
        daily_run_hours: None,
        goal_max_tasks: None,
    }
}

#[tokio::test]
async fn a_new_team_has_the_owners_defaults_and_preset_kinds() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let team = new_team(&client).await;
    assert_eq!(team.dispatch, TeamDispatchPolicy::default());
    for role in &team.roles {
        let preset = role.preset.unwrap();
        assert_eq!(role.kinds, preset.default_kinds(), "{}", role.id);
        assert!(!role.has_own_kinds);
    }
    assert!(kinds_of(&team, "lead").0.is_empty());
}

#[tokio::test]
async fn the_policy_changes_only_what_is_given() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let team = new_team(&client).await;
    let changed = client
        .call::<method::TeamsSetDispatchPolicy>(SetTeamDispatchPolicy {
            cost: Some(CostPreference::Saving),
            max_running: Some(6),
            ..policy(&team.id)
        })
        .await
        .unwrap();
    assert_eq!(changed.dispatch.cost, CostPreference::Saving);
    assert_eq!(changed.dispatch.max_running, Some(6));
    assert!(changed.dispatch.allow_borrowing);
    assert_eq!(changed.dispatch.cross_review, CrossReview::RiskyOrLarge);
    let again = client
        .call::<method::TeamsSetDispatchPolicy>(SetTeamDispatchPolicy {
            allow_borrowing: Some(false),
            max_running: Some(0),
            lead_max_minutes: Some(25),
            ..policy(&team.id)
        })
        .await
        .unwrap();
    assert_eq!(again.dispatch.cost, CostPreference::Saving, "kept");
    assert_eq!(again.dispatch.max_running, None, "0 removes the cap");
    assert!(!again.dispatch.allow_borrowing);
    assert_eq!(again.dispatch.lead_max_minutes, 25);
    let listed = client.call::<method::TeamsList>(()).await.unwrap();
    assert_eq!(listed[0].dispatch, again.dispatch);
    for refused in [
        SetTeamDispatchPolicy {
            lead_max_minutes: Some(0),
            ..policy(&team.id)
        },
        SetTeamDispatchPolicy {
            lead_max_minutes: Some(61),
            ..policy(&team.id)
        },
        SetTeamDispatchPolicy {
            max_running: Some(5000),
            ..policy(&team.id)
        },
    ] {
        let error = client
            .call::<method::TeamsSetDispatchPolicy>(refused)
            .await
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest);
        assert_eq!(error.params["reason"], "out_of_range");
    }
    let missing = client
        .call::<method::TeamsSetDispatchPolicy>(policy("gzzzzz"))
        .await
        .unwrap_err();
    assert_eq!(missing.code, ErrorCode::NotFound);
}

#[tokio::test]
async fn a_role_takes_kinds_of_its_own_and_goes_back_to_its_presets() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let events_client = daemon.client().await;
    let mut events = events_client.subscribe(None).await.unwrap();
    let team = new_team(&client).await;
    let set = |kinds: Option<Vec<WorkKind>>, role: &str| SetTeamRoleKinds {
        team: team.id.clone(),
        role: role.into(),
        kinds,
    };
    let changed = client
        .call::<method::TeamsSetRoleKinds>(set(
            Some(vec![WorkKind::Docs, WorkKind::Algorithm]),
            "coding",
        ))
        .await
        .unwrap();
    assert_eq!(
        kinds_of(&changed, "coding"),
        (vec![WorkKind::Docs, WorkKind::Algorithm], true)
    );
    let Event::TeamsChanged(told) = next_event(&mut events, |event| {
        matches!(event, Event::TeamsChanged(team) if team.roles.iter().any(|role| role.has_own_kinds))
    })
    .await
    else {
        unreachable!();
    };
    assert_eq!(*told, changed);
    let none = client
        .call::<method::TeamsSetRoleKinds>(set(Some(Vec::new()), "docs"))
        .await
        .unwrap();
    assert_eq!(kinds_of(&none, "docs"), (Vec::new(), true));
    let back = client
        .call::<method::TeamsSetRoleKinds>(set(None, "coding"))
        .await
        .unwrap();
    assert_eq!(
        kinds_of(&back, "coding"),
        (TeamRolePreset::Coding.default_kinds().to_vec(), false)
    );
    let lead = client
        .call::<method::TeamsSetRoleKinds>(set(Some(vec![WorkKind::Docs]), "lead"))
        .await
        .unwrap_err();
    assert_eq!(lead.params["reason"], "lead_role");
    let twice = client
        .call::<method::TeamsSetRoleKinds>(set(Some(vec![WorkKind::Docs, WorkKind::Docs]), "docs"))
        .await
        .unwrap_err();
    assert_eq!(twice.params["reason"], "repeated");
    let unknown = client
        .call::<method::TeamsSetRoleKinds>(set(None, "r9x8w7"))
        .await
        .unwrap_err();
    assert_eq!(unknown.code, ErrorCode::NotFound);
}

#[tokio::test]
async fn profiles_list_every_worker_and_keep_the_persons_setting() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let events_client = daemon.client().await;
    let mut events = events_client.subscribe(None).await.unwrap();
    let work = create_instance(&client, "Work", None).await.instance.id;
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("runner");
    std::fs::write(&program, "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    let agent = client
        .call::<method::TeamAddAgent>(NewHostAgent {
            name: "Runner".into(),
            kind: HostAgentKind::Custom,
            cli: None,
            program: program.display().to_string(),
            args: Vec::new(),
            model: None,
            effort: None,
            concurrency: 1,
        })
        .await
        .unwrap();

    let profiles = client.call::<method::TeamsProfiles>(()).await.unwrap();
    assert_eq!(profiles.len(), 2);
    let account = &profiles[0];
    assert_eq!(account.worker, TeamMemberRef::Account(work));
    assert_eq!(
        (account.engine, account.class),
        (WorkerEngine::Claude, ProfileClass::ClaudeOpus)
    );
    assert_eq!(account.runs_on, WorkPlatform::Linux);
    assert_eq!(
        account.platforms.len(),
        2,
        "its builds run on this computer by default"
    );
    assert_eq!(account.custom, None);
    let runner = &profiles[1];
    assert_eq!(runner.worker, TeamMemberRef::Agent(agent.id.clone()));
    assert_eq!(runner.class, ProfileClass::General);
    assert!(runner.strengths.is_empty());

    let set = client
        .call::<method::TeamsSetProfile>(SetTeamWorkerProfile {
            worker: TeamMemberRef::Agent(agent.id.clone()),
            strengths: Some(vec![WorkKind::Bulk, WorkKind::Chores]),
            cost: Some(CostTier::Low),
        })
        .await
        .unwrap();
    assert_eq!(set.strengths, [WorkKind::Bulk, WorkKind::Chores]);
    assert_eq!(set.cost, CostTier::Low);
    assert!(set.custom.is_some());
    // Adding the account and the agent told the profiles too; this is the person's setting.
    let Event::TeamsProfiles(told) = next_event(&mut events, |event| {
        matches!(event, Event::TeamsProfiles(told)
            if told.iter().any(|profile| profile.custom.is_some()))
    })
    .await
    else {
        unreachable!();
    };
    assert_eq!(told[1], set);
    let reset = client
        .call::<method::TeamsSetProfile>(SetTeamWorkerProfile {
            worker: TeamMemberRef::Agent(agent.id.clone()),
            strengths: None,
            cost: None,
        })
        .await
        .unwrap();
    assert_eq!(reset.custom, None);
    assert_eq!(reset.cost, CostTier::Medium);
    let unknown = client
        .call::<method::TeamsSetProfile>(SetTeamWorkerProfile {
            worker: TeamMemberRef::Agent("nope".into()),
            strengths: None,
            cost: Some(CostTier::Low),
        })
        .await
        .unwrap_err();
    assert_eq!(unknown.code, ErrorCode::NotFound);
}

#[tokio::test]
async fn suggestions_are_listed_and_dismissing_needs_one() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let team = new_team(&client).await;
    let listed = client
        .call::<method::TeamsSuggestions>(TeamTarget {
            team: team.id.clone(),
        })
        .await
        .unwrap();
    assert!(listed.is_empty());
    let apply = client
        .call::<method::TeamsActOnSuggestion>(ActOnTeamSuggestion {
            suggestion: "saaaaa".into(),
            apply: true,
        })
        .await
        .unwrap_err();
    assert_eq!(apply.code, ErrorCode::NotFound);
    let dismiss = client
        .call::<method::TeamsActOnSuggestion>(ActOnTeamSuggestion {
            suggestion: "saaaaa".into(),
            apply: false,
        })
        .await
        .unwrap_err();
    assert_eq!(dismiss.code, ErrorCode::NotFound);
    let bad = client
        .call::<method::TeamsActOnSuggestion>(ActOnTeamSuggestion {
            suggestion: "../x".into(),
            apply: false,
        })
        .await
        .unwrap_err();
    assert_eq!(bad.code, ErrorCode::InvalidRequest);
}
