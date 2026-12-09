//! Rests of a model family, rests the readings end early, and a 駕駛員 waking a member
//! (`docs/crew.md`〈失敗〉).

use cm_proto::{
    AddCrewMember, CrewTaskState, CrewWaitReason, CrewWorkerState, HostAgentKind, NewCrewMember,
    TeamMemberRef, TeamQuotaReading, TeamQuotaSource, TeamQuotaWindow,
};
use jiff::{SignedDuration, Timestamp};
use serde_json::json;

use super::{Fixture, card, fixture};
use crate::crew::engine::End;
use crate::crew::workers::{AgentReading, Kind, SignIn};

fn later(minutes: i64) -> Timestamp {
    Timestamp::now() + SignedDuration::from_mins(minutes)
}

fn agent() -> TeamMemberRef {
    TeamMemberRef::Agent("a0001".into())
}

/// The fixture's agent as an Antigravity whose own model is Claude's.
fn as_antigravity(fixture: &Fixture) {
    fixture.crew.state().agents.insert(
        "a0001".into(),
        AgentReading {
            kind: Some(HostAgentKind::Antigravity),
            model: Some("claude-sonnet-4-5".into()),
            ..AgentReading::default()
        },
    );
}

async fn waits(fixture: &Fixture, task: &str) -> CrewWaitReason {
    fixture
        .until_that(task, |view| view.wait.is_some())
        .await
        .wait
        .unwrap()
        .reason
}

/// JY35BEGW, 64ZF59A9-1, BNRPP3KH.
#[tokio::test(start_paused = true)]
async fn a_model_familys_limit_rests_only_the_tasks_on_its_models() {
    let fixture = fixture().await;
    as_antigravity(&fixture);
    fixture
        .crew
        .add_member(AddCrewMember {
            project: fixture.project.clone(),
            member: NewCrewMember {
                model: Some("gemini-3-pro-high".into()),
                ..card("Neon", agent(), 2)
            },
        })
        .await
        .unwrap();
    let (task, run) = fixture.playing("Codex").await;
    run.end(End::Limit {
        until: Some(later(60)),
        detail: "usage limit reached".into(),
    });
    fixture.until(&task, CrewTaskState::Waiting).await;
    assert_eq!(waits(&fixture, &task).await, CrewWaitReason::Resting);
    let news = fixture.read_news().await;
    assert!(
        news.contains(
            "Codex on its Claude/GPT models (Codex; its cards on other models keep working: Neon)"
        ),
        "{news}"
    );
    assert!(
        news.contains("move a task that cannot wait to Neon"),
        "{news}"
    );

    // Another Claude task waits; one on Gemini starts.
    let claude = fixture.start("Codex").await;
    assert_eq!(waits(&fixture, &claude).await, CrewWaitReason::Resting);
    let gemini = fixture.start("Neon").await;
    let started = fixture.engines.next().await;
    assert_eq!(started.spec.task, gemini);
    let shown = fixture.crew.workers().await.unwrap();
    let shown = shown.iter().find(|shown| shown.worker == agent()).unwrap();
    assert_ne!(
        shown.state,
        CrewWorkerState::Resting,
        "the agent as a whole works"
    );
    let [rest] = shown.family_rests.as_slice() else {
        panic!("{:?}", shown.family_rests);
    };
    assert_eq!(rest.family, "Claude/GPT");
    assert_eq!(rest.cards.len(), 1, "the Codex card's");
    assert_eq!(rest.others, ["Gemini"]);
    let members = fixture.lead("members", json!({})).await.unwrap();
    let card = |name: &str| {
        members["members"]
            .as_array()
            .unwrap()
            .iter()
            .find(|member| member["name"] == name)
            .cloned()
            .unwrap()
    };
    assert_eq!(card("Codex")["state"], "resting");
    assert_eq!(card("Codex")["model_family_rests"], true);
    assert_ne!(card("Neon")["state"], "resting");

    // A Gemini task that works ends nothing of the Claude models' rest.
    started.started("s-2").await;
    started.turn_ended("done").await;
    fixture.crew.pass().await;
    assert_eq!(waits(&fixture, &claude).await, CrewWaitReason::Resting);
}

/// TVY9XSW8: an account with usage again, read after the rest began.
#[tokio::test(start_paused = true)]
async fn a_rest_the_readings_since_say_is_over_has_a_task_try() {
    let fixture = fixture().await;
    let (task, run) = fixture.playing("Codex").await;
    run.end(End::Limit {
        until: Some(later(5 * 24 * 60)),
        detail: "limit reached".into(),
    });
    fixture.until(&task, CrewTaskState::Waiting).await;
    let sign_in = SignIn::from(agent());
    let began = Timestamp::now() - SignedDuration::from_hours(2);
    if let Some(found) = fixture.crew.state().workers.get_mut(&sign_in)
        && let Kind::Resting { since, .. } = &mut found.kind
    {
        *since = began;
    }
    let reading = |observed_at, used, is_limited| TeamQuotaReading {
        window: TeamQuotaWindow::FiveHour,
        minutes: Some(300),
        name: None,
        source: Some(TeamQuotaSource::AgentCommand),
        used_percent: Some(used),
        resets_at: Some(later(60)),
        is_limited,
        is_stale: false,
        observed_at,
        runs_out_at: None,
    };
    // A reading from before the rest began says nothing of it.
    fixture
        .crew
        .team
        .observe_readings(
            &agent(),
            vec![reading(began - SignedDuration::from_mins(1), 10, false)],
        )
        .await;
    fixture.crew.check_workers_now().await;
    fixture.crew.pass().await;
    assert!(fixture.engines.is_idle().await);

    fixture
        .crew
        .team
        .observe_readings(&agent(), vec![reading(Timestamp::now(), 10, false)])
        .await;
    fixture.crew.check_workers_now().await;
    fixture.crew.pass().await;
    let resumed = fixture.engines.next().await;
    assert_eq!(resumed.spec.task, task);
}

/// TVY9XSW8: the 駕駛員 has a resting member try now.
#[tokio::test(start_paused = true)]
async fn the_lead_wakes_a_member_at_a_limit_and_only_that() {
    let fixture = fixture().await;
    fixture
        .crew
        .worker_limited(&agent().into(), Some(later(13 * 60)), "")
        .await;
    let task = fixture.start("Codex").await;
    assert_eq!(waits(&fixture, &task).await, CrewWaitReason::Resting);

    let refused = fixture.lead("members", json!({"wake": "Front"})).await;
    assert!(refused.unwrap_err().contains("no usage limit"));
    let unknown = fixture.lead("members", json!({"wake": "Nobody"})).await;
    assert!(unknown.is_err());

    let members = fixture
        .lead("members", json!({"wake": "Codex"}))
        .await
        .unwrap();
    assert!(members["members"].is_array());
    let run = fixture.engines.next().await;
    assert_eq!(run.spec.task, task);
}
