//! Members of a team's roles as tasks see them, with a daemon's team module: failures that
//! no longer count, a member that is deleted, a role that is deleted, the team's name, how
//! often 監工 may hand tasks out, and how often the members' view is read.

use std::sync::Arc;

use cm_proto::{TeamJobState, TeamMember, TeamMemberRef, TeamNewTask, TeamSpeaker};
use serde_json::json;
use tokio::sync::watch;

use super::super::create::Dispatch;
use super::super::lead::LeadCaller;
use super::super::pack::tests::{TEAM, place, role_team};
use crate::team::board::Wish;
use crate::team::board::tests::entry;
use crate::team::delegate::Caller;
use crate::team::scheduler::plan::WorkerKey;
use crate::team::tests::{Fixture, fixture};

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

/// The tests' team, over the fixture's repository: Main leads, Lucky and Other code.
async fn with_team(fixture: &Fixture) {
    let mut team = role_team();
    team.folders = vec![fixture.repo.display().to_string()];
    team.factory_running = false;
    team.roles[0].members = vec![member(TeamMemberRef::Account(fixture.main), "Main")];
    team.roles[1].members = vec![
        member(TeamMemberRef::Account(fixture.helper), "Lucky"),
        member(TeamMemberRef::Account(fixture.other), "Other"),
    ];
    fixture.team.put_role_team(team).await;
}

/// A coding task Lucky worked on, `state`, that Other already failed on.
async fn failed_on(fixture: &Fixture, id: &str, state: TeamJobState) {
    let mut task = entry(id, fixture.main, fixture.helper, state);
    task.job.place = Some(place(Some("coding")));
    task.failed_members = [WorkerKey::Account(fixture.other)].into();
    fixture.team.board().insert(task);
    fixture.team.save(id).await;
}

fn failed_members(fixture: &Fixture, id: &str) -> Vec<WorkerKey> {
    fixture
        .team
        .board()
        .get(id)
        .unwrap()
        .failed_members
        .iter()
        .cloned()
        .collect()
}

#[tokio::test]
async fn a_persons_retry_lets_every_member_that_failed_take_the_task_again() {
    let fixture = fixture().await;
    with_team(&fixture).await;
    failed_on(&fixture, "t0001", TeamJobState::Failed).await;
    fixture.team.retry("t0001").await.unwrap();
    assert!(failed_members(&fixture, "t0001").is_empty());

    // Claude Manager's own try keeps them out.
    failed_on(&fixture, "t0002", TeamJobState::Failed).await;
    fixture.team.retry_by("t0002", None).await.unwrap();
    assert_eq!(
        failed_members(&fixture, "t0002"),
        [WorkerKey::Account(fixture.other)]
    );
}

#[tokio::test]
async fn a_member_signed_in_again_or_let_off_its_rest_may_take_what_it_failed_on() {
    let fixture = fixture().await;
    with_team(&fixture).await;
    failed_on(&fixture, "t0001", TeamJobState::Queued).await;
    fixture.team.sign_in_changed(fixture.other, false).await;
    assert!(failed_members(&fixture, "t0001").is_empty());
    let stored = fixture
        .store
        .call(|store| store.list_team_jobs())
        .await
        .unwrap()
        .into_iter()
        .find(|job| job.id == "t0001")
        .unwrap();
    assert_eq!(stored.failed_members, None, "kept so");

    failed_on(&fixture, "t0002", TeamJobState::Queued).await;
    fixture
        .team
        .end_rest(&WorkerKey::Account(fixture.other))
        .await;
    assert!(failed_members(&fixture, "t0002").is_empty());
}

#[tokio::test]
async fn a_deleted_accounts_running_task_shows_it_pauses_to_go_to_the_next_member() {
    let fixture = fixture().await;
    with_team(&fixture).await;
    let mut running = entry("t0001", fixture.main, fixture.helper, TeamJobState::Working);
    running.job.place = Some(place(Some("coding")));
    let (wish, mut wished) = watch::channel(Wish::Run);
    running.wish = Some(wish);
    fixture.team.board().insert(running);
    fixture.team.forget_account(fixture.helper).await;
    let job = fixture.team.job("t0001").unwrap();
    assert_eq!(job.state, TeamJobState::Pausing);
    assert_eq!(*wished.borrow_and_update(), Wish::Pause);
    assert_eq!(
        fixture.team.board().get("t0001").unwrap().handing_over,
        Some(cm_proto::TeamHandoverCause::MemberRemoved)
    );
}

fn new_task(title: &str, role: &str) -> TeamNewTask {
    serde_json::from_value(json!({"title": title, "task": format!("Do {title}"), "role": role}))
        .unwrap()
}

fn dispatch() -> Dispatch {
    Dispatch {
        team: TEAM.into(),
        goal: None,
        conversation: None,
        lead: None,
        by: TeamSpeaker::User,
        spawned: None,
    }
}

#[tokio::test]
async fn a_role_with_unfinished_tasks_stays_and_one_being_deleted_takes_none() {
    let fixture = fixture().await;
    with_team(&fixture).await;
    let folder = fixture.repo.display().to_string();
    let created = fixture
        .team
        .create_role_tasks(dispatch(), &folder, vec![new_task("Build", "coding")])
        .await
        .unwrap();
    assert_eq!(fixture.team.close_role(TEAM, "coding").err(), Some(1));
    fixture
        .team
        .change(&created[0].id, true, |entry| {
            entry.job.state = TeamJobState::Cancelled;
        })
        .await;
    let closing = fixture.team.close_role(TEAM, "coding").unwrap();
    let refused = fixture
        .team
        .create_role_tasks(dispatch(), &folder, vec![new_task("Late", "coding")])
        .await
        .unwrap_err();
    assert!(refused.contains("being removed"), "{refused}");
    // A deletion that failed lets the role take tasks again.
    drop(closing);
    fixture
        .team
        .create_role_tasks(dispatch(), &folder, vec![new_task("Again", "coding")])
        .await
        .unwrap();
}

#[tokio::test]
async fn members_read_an_unnamed_team_by_its_accounts_name() {
    let fixture = fixture().await;
    let mut team = role_team();
    team.name = None;
    team.from_account = Some(fixture.main);
    assert_eq!(fixture.team.team_name(&team).await, "Main’s team");
    team.name = Some("Shop".into());
    assert_eq!(fixture.team.team_name(&team).await, "Shop");
}

#[tokio::test]
async fn a_lead_hands_out_as_often_as_its_team_may_whatever_its_other_teams_did() {
    let fixture = fixture().await;
    with_team(&fixture).await;
    let mut other = role_team();
    other.id = "gdef34".into();
    other.roles[0].members = vec![member(TeamMemberRef::Account(fixture.main), "Main")];
    fixture.team.put_role_team(other).await;
    let lead = |team: &str| {
        Caller::of_lead(
            fixture.main,
            LeadCaller {
                team: team.into(),
                goal: "o00001".into(),
                session: "s".into(),
            },
        )
    };
    let (first, second) = (lead(TEAM), lead("gdef34"));
    // Both teams' members' concurrency adds up to less than 10: 10 calls a minute each.
    for call in 0..10 {
        crate::team::tools::orders::admit(&fixture.team, &first)
            .await
            .unwrap_or_else(|error| panic!("{call}: {error}"));
    }
    let refused = crate::team::tools::orders::admit(&fixture.team, &first)
        .await
        .unwrap_err();
    assert!(refused.contains("this team handed over"), "{refused}");
    crate::team::tools::orders::admit(&fixture.team, &second)
        .await
        .unwrap();
}

#[tokio::test(start_paused = true)]
async fn the_members_view_is_read_at_most_once_a_second() {
    let fixture = fixture().await;
    with_team(&fixture).await;
    let team = Arc::clone(&fixture.team);
    let reads = || team.roles.workers_told.lock().unwrap().reads;
    team.tell_workers().await;
    assert_eq!(reads(), 1);
    for _ in 0..5 {
        team.tell_workers().await;
    }
    assert_eq!(
        reads(),
        1,
        "the passes right after leave it to one later reading"
    );
    tokio::time::sleep(std::time::Duration::from_millis(1_100)).await;
    for _ in 0..10 {
        tokio::task::yield_now().await;
    }
    assert_eq!(reads(), 2);
}

/// Two resumes racing for a member's last place: the check of the place and the start are
/// one step, so one goes on and the other waits for the member.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_resumes_never_both_take_a_members_last_place() {
    let fixture = fixture().await;
    with_team(&fixture).await;
    for id in ["t0001", "t0002"] {
        let mut paused = entry(id, fixture.main, fixture.helper, TeamJobState::Paused);
        paused.job.place = Some(place(Some("coding")));
        paused.job.helper_name = "Lucky".into();
        fixture.team.board().insert(paused);
        fixture.team.save(id).await;
    }
    let (first, second) = (Arc::clone(&fixture.team), Arc::clone(&fixture.team));
    let (one, two) = tokio::join!(
        tokio::spawn(async move { first.resume("t0001", None).await.map(|job| job.state) }),
        tokio::spawn(async move { second.resume("t0002", None).await.map(|job| job.state) }),
    );
    let mut states = [one.unwrap().ok().unwrap(), two.unwrap().ok().unwrap()];
    states.sort_by_key(|state| crate::team::board::state_name(*state));
    assert_eq!(
        states,
        [TeamJobState::Queued, TeamJobState::Working],
        "Lucky takes one coding task at once"
    );
}
