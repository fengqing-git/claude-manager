//! An agent out of its quota rests until the reset its message gives: `helpers` says until
//! when and why, and it gets no task meanwhile, unless one is handed to it by name. A person
//! ends the rest early: a check that passes, or `team.endRest`.
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::time::Duration;

use cm_proto::{
    EndTeamRest, HostAgentKind, TeamEligibility, TeamJobState, TeamNewTask, TeamSpeaker,
};
use jiff::{SignedDuration, Timestamp};
use serde_json::json;

use super::tests::{AGY_DONE, delegate, fake, register};
use crate::team::note::Note;
use crate::team::tests::{Fixture, fixture};

/// What Antigravity CLI ends with when its quota is used up.
const AGY_QUOTA: &str = r###"printf '%s\n' '{"event":"init","conversation_id":"01a1d6aa-a4c0-72a2-b06f-ce07465de3e5","init":{"cwd":"/w"}}' '{"event":"result","result":{"status":"ERROR","response":"","error":"Individual quota reached. Please upgrade your subscription to increase your limits. Resets in 127h14m10s."}}'; exit 1"###;

#[tokio::test]
async fn an_agent_out_of_quota_rests_until_its_reset_and_helpers_says_so() {
    let fixture = fixture().await;
    let control = fixture.root.join("agy");
    let program = fake(&control, "agy", AGY_QUOTA);
    let agent_id = register(
        &fixture,
        "Antigravity",
        HostAgentKind::Antigravity,
        &program,
        Vec::new(),
    )
    .await;
    let before = Timestamp::now();
    let job = delegate(&fixture, "antigravity", "Fix the login test").await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Queued)
        .await;
    let note = fixture
        .team
        .board()
        .get(&job)
        .and_then(|entry| entry.note.clone());
    let Some(Note::LimitWait { until, .. }) = note else {
        panic!("it waits for the reset: {note:?}");
    };
    let reset = before + SignedDuration::new(127 * 3600 + 14 * 60 + 10, 0);
    assert!(
        until >= reset && until < reset + SignedDuration::from_mins(2),
        "{until} for {reset}"
    );
    let (answer, is_error) = fixture.call("helpers", json!({})).await;
    assert!(!is_error, "{answer}");
    let agent = answer["helpers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|helper| helper["type"] == "agent")
        .unwrap()
        .clone();
    assert_eq!(agent["restReason"], "quota", "{agent}");
    assert_eq!(agent["restingUntil"], json!(until), "{agent}");
    // Another task for it waits too, without a run that would fail at once.
    let folder = fixture.repo.join("src");
    let queued = fixture
        .team
        .create_tasks(
            fixture.main,
            folder.to_str().unwrap(),
            vec![TeamNewTask {
                title: "Fix the signup test".into(),
                task: "Fix the signup test".into(),
                criteria: None,
                priority: None,
                risk: None,
                eligibility: Some(TeamEligibility {
                    agents: vec![agent_id],
                    ..TeamEligibility::default()
                }),
                depends_on: Vec::new(),
                base: None,
                model: None,
                effort: None,
                timeout_minutes: None,
                work: None,
                role: None,
            }],
            TeamSpeaker::Leader,
        )
        .await
        .unwrap()
        .remove(0)
        .id;
    fixture.team.schedule().await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(
        fixture.team.job(&queued).unwrap().state,
        TeamJobState::Queued
    );
    assert_eq!(runs(&control), 1, "one run only");
    // One handed to it by name tries it: still out, it waits for the reset as well.
    let named = delegate(&fixture, "antigravity", "Fix the logout test").await;
    fixture
        .until(&named, |job| job.state == TeamJobState::Queued)
        .await;
    assert_eq!(runs(&control), 2);
    let rests = fixture.team.worker_rests().await;
    assert_eq!(rests.len(), 1);
    assert!(rests[0].until.is_some_and(|until| until >= reset));
}

/// Antigravity out of its quota until the file `back` is in `control`, then working again.
fn agy_until_back(control: &Path) -> PathBuf {
    let body = format!("if [ -f \"$CONTROL/back\" ]; then {AGY_DONE}; else {AGY_QUOTA}; fi");
    fake(control, "agy", &body)
}

fn runs(control: &Path) -> u32 {
    std::fs::read_to_string(control.join("count"))
        .unwrap_or_default()
        .trim()
        .parse()
        .unwrap_or(0)
}

/// Antigravity registered, one task of it waiting out the reset in five days, and its quota
/// back on the provider's side (the next run works); the agent's id and the task.
async fn resting_but_back(fixture: &Fixture, control: &Path) -> (String, String) {
    let program = agy_until_back(control);
    let agent = register(
        fixture,
        "Antigravity",
        HostAgentKind::Antigravity,
        &program,
        Vec::new(),
    )
    .await;
    let job = delegate(fixture, "antigravity", "Fix the login test").await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Queued)
        .await;
    assert_eq!(fixture.team.worker_rests().await.len(), 1, "it rests");
    std::fs::write(control.join("back"), "").unwrap();
    fixture.team.schedule().await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(
        fixture.team.job(&job).unwrap().state,
        TeamJobState::Queued,
        "nothing ends the rest by itself before its reset"
    );
    assert_eq!(runs(control), 1);
    (agent, job)
}

#[tokio::test]
async fn checking_an_agent_that_can_run_ends_its_rest_and_its_waiting_task_starts() {
    let fixture = fixture().await;
    fixture.team.start_scheduler();
    let control = fixture.root.join("agy");
    let (agent, job) = resting_but_back(&fixture, &control).await;
    let checked = fixture.team.check_agent(&agent).await.unwrap();
    assert_eq!(checked.problem, None);
    assert!(
        fixture.team.worker_rests().await.is_empty(),
        "the rest ended"
    );
    fixture
        .until(&job, |job| job.state == TeamJobState::Review)
        .await;
    assert_eq!(runs(&control), 2);
}

#[tokio::test]
async fn ending_an_agents_rest_starts_its_waiting_task_and_a_limit_it_is_still_at_rests_it_again() {
    let fixture = fixture().await;
    fixture.team.start_scheduler();
    let control = fixture.root.join("agy");
    let program = agy_until_back(&control);
    let agent = register(
        &fixture,
        "Antigravity",
        HostAgentKind::Antigravity,
        &program,
        Vec::new(),
    )
    .await;
    let job = delegate(&fixture, "antigravity", "Fix the login test").await;
    fixture
        .until(&job, |job| job.state == TeamJobState::Queued)
        .await;
    let end = || EndTeamRest {
        helper: None,
        agent: Some(agent.clone()),
    };
    // Still out of quota: one more run, and it rests again until the reset.
    let left = fixture.team.end_rest_asked(end()).await.unwrap();
    assert!(left.is_empty(), "{left:?}");
    for _ in 0..300 {
        if runs(&control) == 2 && !fixture.team.worker_rests().await.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    fixture
        .until(&job, |job| job.state == TeamJobState::Queued)
        .await;
    let rests = fixture.team.worker_rests().await;
    assert_eq!(rests.len(), 1, "it rests again");
    assert_eq!(rests[0].reason, cm_proto::TeamRestReason::Quota);
    assert_eq!(runs(&control), 2);
    // Back now: the next try works.
    std::fs::write(control.join("back"), "").unwrap();
    assert!(fixture.team.end_rest_asked(end()).await.unwrap().is_empty());
    fixture
        .until(&job, |job| job.state == TeamJobState::Review)
        .await;
    assert_eq!(runs(&control), 3);
    let unknown = fixture
        .team
        .end_rest_asked(EndTeamRest {
            helper: None,
            agent: Some("agone".into()),
        })
        .await;
    assert!(unknown.is_err(), "an agent that is not there");
    let both = fixture
        .team
        .end_rest_asked(EndTeamRest {
            helper: Some(fixture.helper),
            agent: Some(agent.clone()),
        })
        .await;
    assert!(both.is_err(), "one worker at a time");
}

#[tokio::test]
async fn a_task_handed_by_name_to_a_resting_agent_starts_at_once() {
    let fixture = fixture().await;
    fixture.team.start_scheduler();
    let control = fixture.root.join("agy");
    let (_, waiting) = resting_but_back(&fixture, &control).await;
    let named = delegate(&fixture, "antigravity", "Fix the signup test").await;
    assert_ne!(
        fixture.team.job(&named).unwrap().state,
        TeamJobState::Queued,
        "it started as delegate returned"
    );
    fixture
        .until(&named, |job| job.state == TeamJobState::Review)
        .await;
    // The run that worked ended the rest: the task that waited goes on too.
    fixture
        .until(&waiting, |job| job.state == TeamJobState::Review)
        .await;
    assert_eq!(runs(&control), 3);
}
