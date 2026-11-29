//! What 監工 hears of tasks that wait for the person (`docs/team-dispatch.md`〈建議卡〉): the
//! eligibility of a task parked in an empty named role, a card the person declined, work it
//! does itself after other tasks, and tasks moving from one card to another.

use cm_proto::{
    TeamFallbackStep, TeamJobState, TeamPlacement, TeamSuggestionAction, TeamWorkerKind, WorkKind,
};
use jiff::Timestamp;
use serde_json::json;

use super::dispatch::{job_of, lucky, new_task, placement, queued, rows, stored_card};
use super::{ok, with_team};
use crate::team::dispatch::{Routed, SuggestionAsk};
use crate::team::roles::create::Handed;
use crate::team::roles::pack::tests::TEAM;
use crate::team::tests::fixture;

/// Naming an empty role with eligibility for members of other roles: the task waits in that
/// role for the person, its eligibility kept to who is in it (nobody), its kinds kept.
#[tokio::test]
async fn a_task_parked_in_an_empty_named_role_keeps_only_eligibility_that_fits_there() {
    let fixture = fixture().await;
    with_team(&fixture).await;
    let answer = ok(
        &fixture,
        "create_tasks",
        json!({"tasks": [{"title": "Guide", "role": "docs", "task": "Write it", "kind": "docs",
            "eligibility": {"accounts": ["Other"], "kinds": ["codex"]}}]}),
    )
    .await;
    let row = &answer["jobs"][0];
    assert_eq!(row["outcome"], "needs_owner", "{answer}");
    let text = answer.to_string();
    for uuid in [fixture.other, fixture.helper, fixture.main] {
        assert!(!text.contains(&uuid.to_string()), "{text}");
    }
    let job = fixture.team.job(row["job"].as_str().unwrap()).unwrap();
    assert_eq!(job.place.unwrap().role.as_deref(), Some("docs"));
    assert!(job.eligibility.accounts.is_empty(), "Other is not in docs");
    assert_eq!(job.eligibility.kinds, [TeamWorkerKind::Codex]);
}

#[tokio::test]
async fn a_card_the_user_declined_is_not_put_to_them_again() {
    let fixture = fixture().await;
    with_team(&fixture).await;
    let ask = SuggestionAsk {
        kind: Some(WorkKind::Docs),
        action: TeamSuggestionAction::AddMember {
            role: "docs".into(),
            worker: lucky(&fixture),
        },
    };
    let declined = crate::teams::dispatch::suggest(
        &fixture.store,
        &fixture.events,
        TEAM,
        Some(super::GOAL.into()),
        ask.kind,
        Vec::new(),
        ask.action.clone(),
    )
    .await
    .unwrap();
    let id = declined.id.clone();
    fixture
        .store
        .call(move |store| store.decide_team_suggestion(&id, "dismissed", Timestamp::now()))
        .await
        .unwrap();
    let handed = queued(
        &fixture,
        vec![new_task("Guide", None, &[])],
        vec![Routed::NeedsOwner {
            placement: placement(TeamFallbackStep::NeedsOwner, Some("docs")),
            ask,
        }],
    )
    .await
    .unwrap();
    let rows = rows(&fixture, &handed).await;
    assert_eq!(rows[0]["outcome"], "needs_owner");
    assert!(rows[0].get("suggestion").is_none(), "{}", rows[0]);
    let said = rows[0]["ask"].as_str().unwrap();
    assert!(said.contains("the user declined"), "{said}");
    assert!(said.contains("Do not ask the user again"), "{said}");
    let (jobs, state) = stored_card(&fixture, &declined.id).await;
    assert_eq!(jobs, [job_of(&handed[0]).id]);
    assert_eq!(state, "dismissed", "it stays declined");
    let feed = fixture.team.recent_activity(TEAM, 100).await;
    assert!(
        !feed
            .iter()
            .any(|line| matches!(line.what, cm_proto::TeamActivityWhat::Suggested { .. })),
        "nobody is asked: {feed:?}"
    );
}

#[tokio::test]
async fn work_the_lead_does_after_tasks_of_the_same_call_says_which() {
    let fixture = fixture().await;
    with_team(&fixture).await;
    let handed = queued(
        &fixture,
        vec![
            new_task("Build", Some("coding"), &[]),
            new_task("Note it", None, &["#1"]),
        ],
        vec![
            Routed::Placed(placement(TeamFallbackStep::Named, Some("coding"))),
            Routed::Lead(placement(TeamFallbackStep::Lead, None)),
        ],
    )
    .await
    .unwrap();
    let Handed::Lead { after, .. } = &handed[1] else {
        panic!("{handed:?}");
    };
    assert_eq!(after, &["#1"]);
    let rows = rows(&fixture, &handed).await;
    assert_eq!(rows[1]["outcome"], "do_it_yourself");
    assert_eq!(rows[1]["after"], json!(["#1"]));
    assert!(
        rows[1]["reason"]
            .as_str()
            .unwrap()
            .contains("do it yourself once #1 are accepted"),
        "{}",
        rows[1]
    );
}

#[tokio::test]
async fn settling_moves_a_task_from_one_card_to_another() {
    let fixture = fixture().await;
    with_team(&fixture).await;
    let add_member = SuggestionAsk {
        kind: Some(WorkKind::Docs),
        action: TeamSuggestionAction::AddMember {
            role: "docs".into(),
            worker: lucky(&fixture),
        },
    };
    let handed = queued(
        &fixture,
        vec![new_task("Guide", None, &[])],
        vec![Routed::NeedsOwner {
            placement: placement(TeamFallbackStep::NeedsOwner, Some("docs")),
            ask: add_member,
        }],
    )
    .await
    .unwrap();
    let job = job_of(&handed[0]);
    let first = job
        .place
        .as_ref()
        .unwrap()
        .placement
        .as_ref()
        .unwrap()
        .suggestion
        .clone()
        .unwrap();
    // Routed again, it now waits on another card.
    let second = crate::teams::dispatch::suggest(
        &fixture.store,
        &fixture.events,
        TEAM,
        Some(super::GOAL.into()),
        Some(WorkKind::Docs),
        vec![job.id.clone()],
        TeamSuggestionAction::AllowBorrowing,
    )
    .await
    .unwrap();
    assert_ne!(second.id, first);
    let card = second.id.clone();
    fixture
        .team
        .change(&job.id, true, |entry| {
            entry.job.place.as_mut().unwrap().placement = Some(TeamPlacement {
                suggestion: Some(card),
                ..placement(TeamFallbackStep::NeedsOwner, Some("docs"))
            });
        })
        .await;
    assert!(fixture.team.keep_dispatch(&job.id).await);
    crate::teams::dispatch::settle(
        &fixture.store,
        &fixture.events,
        TEAM,
        std::slice::from_ref(&job.id),
    )
    .await
    .unwrap();
    assert_eq!(
        stored_card(&fixture, &first).await,
        (Vec::new(), "obsolete".to_owned())
    );
    assert_eq!(
        stored_card(&fixture, &second.id).await,
        (vec![job.id.clone()], "open".to_owned())
    );
    // Once it is cancelled, no card keeps it.
    fixture
        .team
        .change(&job.id, true, |entry| {
            entry.job.state = TeamJobState::Cancelled
        })
        .await;
    crate::teams::dispatch::settle(
        &fixture.store,
        &fixture.events,
        TEAM,
        std::slice::from_ref(&job.id),
    )
    .await
    .unwrap();
    assert_eq!(stored_card(&fixture, &second.id).await.1, "obsolete");
}
