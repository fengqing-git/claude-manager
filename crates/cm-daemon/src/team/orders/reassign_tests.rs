//! Handing a waiting task to a named member (`reassign {to}`): 監工 may not name one that could
//! never take it (the engine or platform it needs, as `delegate`), the person may, and then the
//! task is theirs to place (`docs/team-dispatch.md`〈平台〉).
// The team fixture's paths are a Mac's.
#![cfg(unix)]

use cm_model::BuildPlace;
use cm_proto::{
    TeamFallbackStep, TeamMember, TeamMemberRef, TeamRolePreset, TeamSpeaker, TeamWork,
    WorkerEngine,
};
use serde_json::{Value, json};

use crate::team::jobs::Refusal;
use crate::team::roles::lead::LeadCaller;
use crate::team::roles::lead_tools::{Lead, call};
use crate::team::roles::pack::tests::{TEAM, role_team};
use crate::team::tests::{Fixture, fixture};

const GOAL: &str = "oabc34";
const SESSION: &str = "4b0c7d2e-2222-4a5b-9c3d-000000000034";

fn member(worker: TeamMemberRef, name: &str) -> TeamMember {
    TeamMember {
        worker,
        name: name.into(),
        concurrency: 1,
        running: 0,
        model: None,
        effort: None,
    }
}

/// Main leads; Lucky (builds on this computer) and Other (only in its Linux) code. The
/// factory is paused, so tasks wait where they are put.
async fn coding_team(fixture: &Fixture) {
    let other = fixture.other;
    fixture
        .store
        .call(move |store| {
            let mut found = store.instance(other)?.expect("Other exists");
            found.build_place = BuildPlace::Linux;
            store.update_instance(&found)
        })
        .await
        .expect("Other's builds stay in its Linux");
    let mut team = role_team();
    team.folders = vec![fixture.repo.display().to_string()];
    team.factory_running = false;
    assert_eq!(team.roles[1].preset, Some(TeamRolePreset::Coding));
    team.roles[0].members = vec![member(TeamMemberRef::Account(fixture.main), "Main")];
    team.roles[1].members = vec![
        member(TeamMemberRef::Account(fixture.helper), "Lucky"),
        member(TeamMemberRef::Account(fixture.other), "Other"),
    ];
    fixture.team.put_role_team(team).await;
}

async fn lead_call(fixture: &Fixture, tool: &str, arguments: Value) -> (Value, bool) {
    let lead = Lead {
        account: fixture.main,
        caller: LeadCaller {
            team: TEAM.into(),
            goal: GOAL.into(),
            session: SESSION.into(),
        },
    };
    let answer = call(&fixture.team, &lead, tool, arguments).await;
    let text = answer["content"][0]["text"]
        .as_str()
        .expect("a text answer");
    (
        serde_json::from_str(text).expect("JSON"),
        answer["isError"].as_bool().expect("isError"),
    )
}

/// A task for the Mac in 程式設計, handed out by 監工.
async fn mac_task(fixture: &Fixture, title: &str) -> String {
    let (answer, is_error) = lead_call(
        fixture,
        "create_tasks",
        json!({"tasks": [{"title": title, "task": format!("Do {title}"), "role": "coding",
            "kind": "frontend", "platform": "mac"}]}),
    )
    .await;
    assert!(!is_error, "{answer}");
    answer["jobs"][0]["job"]
        .as_str()
        .expect("a task")
        .to_owned()
}

fn step_of(fixture: &Fixture, id: &str) -> (TeamFallbackStep, Option<String>) {
    let job = fixture.team.job(id).expect("the task");
    let placement = job
        .place
        .and_then(|place| place.placement)
        .expect("a placement");
    (placement.step, placement.worker.map(|worker| worker.name))
}

#[tokio::test]
async fn the_lead_cannot_hand_a_task_to_a_member_who_cannot_build_for_it() {
    let fixture = fixture().await;
    coding_team(&fixture).await;
    let id = mac_task(&fixture, "Menu bar").await;
    let (answer, is_error) =
        lead_call(&fixture, "reassign", json!({"job": id, "to": "Other"})).await;
    assert!(is_error, "{answer}");
    let error = answer["error"].as_str().unwrap_or_default();
    assert!(
        error.contains("Other cannot build or test on mac"),
        "{error}"
    );
    // Lucky builds on this computer: handed to it, named.
    let (answer, is_error) =
        lead_call(&fixture, "reassign", json!({"job": id, "to": "Lucky"})).await;
    assert!(!is_error, "{answer}");
    assert_eq!(
        step_of(&fixture, &id),
        (TeamFallbackStep::Named, Some("Lucky".to_owned()))
    );
}

#[tokio::test]
async fn the_person_may_hand_it_to_anyone_running_its_engine_and_then_places_it() {
    let fixture = fixture().await;
    coding_team(&fixture).await;
    let id = mac_task(&fixture, "Menu bar").await;
    let job = fixture
        .team
        .reassign_to(
            &id,
            None,
            Some(TeamMemberRef::Account(fixture.other)),
            TeamSpeaker::User,
        )
        .await
        .expect("the person decides the platform");
    assert_eq!(job.eligibility.accounts, [fixture.other]);
    assert_eq!(
        step_of(&fixture, &id),
        (TeamFallbackStep::Owner, Some("Other".to_owned()))
    );
    // Placed by the person: 監工 can no longer move it.
    let (answer, is_error) =
        lead_call(&fixture, "reassign", json!({"job": id, "to": "Lucky"})).await;
    assert!(is_error, "{answer}");
    assert!(
        answer["error"]
            .as_str()
            .unwrap_or_default()
            .contains("placed_by_owner"),
        "{answer}"
    );
    // The engine still holds for the person.
    let codex = mac_task(&fixture, "Codec").await;
    fixture
        .team
        .change(&codex, false, |entry| {
            if let Some(place) = entry.job.place.as_mut() {
                place.work = Some(TeamWork {
                    engine: Some(WorkerEngine::Codex),
                    ..place.work.clone().unwrap_or_default()
                });
            }
        })
        .await;
    let refused = fixture
        .team
        .reassign_to(
            &codex,
            None,
            Some(TeamMemberRef::Account(fixture.other)),
            TeamSpeaker::User,
        )
        .await;
    match refused {
        Err(Refusal::Coded { reason, .. }) => assert_eq!(reason, "engine_mismatch"),
        other => panic!("not refused for its engine: {other:?}"),
    }
}

#[tokio::test]
async fn the_lead_does_small_work_itself_only_for_linux() {
    let fixture = fixture().await;
    coding_team(&fixture).await;
    // Nobody covers research or a kind near it, and nobody could be lent for it: a small,
    // low-risk, short task is 監工's own, in its Linux.
    let small = |platform: &str| {
        json!({"tasks": [{"title": "Survey", "task": "Look it up", "kind": "research",
            "size": "small", "risk": "low", "estimate_minutes": 5, "platform": platform}]})
    };
    for (platform, is_own) in [("any", true), ("linux", true), ("mac", false)] {
        let (answer, is_error) = lead_call(&fixture, "create_tasks", small(platform)).await;
        assert!(!is_error, "{platform}: {answer}");
        let outcome = answer["jobs"][0]["outcome"].as_str().unwrap_or_default();
        assert_eq!(outcome == "do_it_yourself", is_own, "{platform}: {answer}");
    }
}
