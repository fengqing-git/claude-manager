//! What a lead's account was last read to lack is read once more before its goal is refused or
//! moved for it: only where its Linux runs, and seldom while a goal waits, unless the person opens
//! the goal.

use std::time::Duration;

use cm_daemon::testing::{next_sign_ins, sign_ins};
use cm_instance::{CliLogin, PlaceSignIn, SignIns};
use cm_proto::{
    ClaudeEngineStanding, CrewGoalState, CrewGoalWaitReason, InstanceState, SetupState,
};

use crate::common::{codex as accounts, eventually};
use crate::missing::{state_of, stop};
use crate::support::{Crew, GOAL, Setup, entered, hello};

/// Time enough for many looks at the goal.
const LATER: Duration = Duration::from_millis(800);

/// Claude Code's own sign-in, which works or has ended.
fn own(has_ended: bool) -> SignIns {
    SignIns {
        cli: PlaceSignIn {
            login: CliLogin::Stored,
            email: Some("cli@example.com".into()),
            has_ended,
            ..PlaceSignIn::default()
        },
        ..SignIns::default()
    }
}

async fn is_known_as(crew: &Crew, standing: ClaudeEngineStanding) -> bool {
    let engines = accounts::status(&crew.cli, crew.work).await.engines;
    engines.is_some_and(|engines| engines.cli.state == standing)
}

/// Work is the only lead, its Linux runs, and its sign-in was read to work.
async fn alone() -> Crew {
    let crew = Crew::start(Setup {
        has_personal: false,
        ..Setup::default()
    })
    .await;
    crew.boot(crew.work).await;
    // What a boot reads by itself is read by now.
    let setup = || async { accounts::status(&crew.cli, crew.work).await.setup };
    eventually(|| async { setup().await == Some(SetupState::Done) }).await;
    reads(&crew, false).await;
    crew
}

/// The sign-in was read to work, or to have ended.
async fn reads(crew: &Crew, has_ended: bool) {
    sign_ins(crew.daemon.paths.data_dir(), crew.work, own(has_ended)).unwrap();
    let standing = if has_ended {
        ClaudeEngineStanding::Ended
    } else {
        ClaudeEngineStanding::Ready
    };
    eventually(|| is_known_as(crew, standing)).await;
}

/// Somebody signed in since, which nobody has read yet.
fn signs_in(crew: &Crew) {
    next_sign_ins(crew.daemon.paths.data_dir(), crew.work, own(false)).unwrap();
}

async fn is_refused(crew: &Crew) {
    let goal = crew.until_waiting(GOAL).await;
    assert_eq!(goal.waiting.unwrap().reason, CrewGoalWaitReason::SignedOut);
}

async fn begins_on_work(crew: &Crew) {
    let goal = crew.until_on(GOAL, crew.work).await;
    let work = crew.conversation(goal.chat.as_ref().unwrap()).await;
    work.lines(hello());
    entered(&work, "Fix the login page").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lead_somebody_signed_in_to_since_takes_the_goal() {
    let crew = alone().await;
    reads(&crew, true).await;
    signs_in(&crew);
    let goal = crew.start_goal(GOAL, "Fix the login page").await;
    assert!(goal.chat.is_some(), "never refused: {goal:?}");
    begins_on_work(&crew).await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_goal_that_waits_has_it_read_seldom_and_at_once_when_opened() {
    let crew = alone().await;
    reads(&crew, true).await;
    crew.start_goal(GOAL, "Fix the login page").await;
    is_refused(&crew).await;
    signs_in(&crew);
    for _ in 0..3 {
        crew.leads.recheck();
        crew.leads.open_for_plugin(GOAL).await.unwrap();
        tokio::time::sleep(LATER / 2).await;
        is_refused(&crew).await;
        assert!(
            is_known_as(&crew, ClaudeEngineStanding::Ended).await,
            "it was read a moment ago"
        );
    }
    crew.leads.open(GOAL).await.unwrap();
    begins_on_work(&crew).await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_account_is_not_started_to_be_read() {
    let crew = alone().await;
    reads(&crew, true).await;
    signs_in(&crew);
    stop(&crew, crew.work).await;
    crew.start_goal(GOAL, "Fix the login page").await;
    is_refused(&crew).await;
    crew.leads.open(GOAL).await.unwrap();
    tokio::time::sleep(LATER).await;
    is_refused(&crew).await;
    assert_eq!(state_of(&crew, crew.work).await, InstanceState::Stopped);
    // Once it runs for any other reason, it is.
    crew.boot(crew.work).await;
    begins_on_work(&crew).await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_running_goal_leaves_no_lead_whose_sign_in_works_when_read_again() {
    let crew = alone().await;
    let (goal, work) = crew.mid_turn(GOAL).await;
    signs_in(&crew);
    sign_ins(crew.daemon.paths.data_dir(), crew.work, own(true)).unwrap();
    // Hearing of it has it looked at, and read again.
    tokio::time::sleep(LATER).await;
    eventually(|| is_known_as(&crew, ClaudeEngineStanding::Ready)).await;
    let now = crew.goal(GOAL);
    assert_eq!(now.state, CrewGoalState::Running, "{now:?}");
    assert_eq!(now.chat, goal.chat);
    assert!(!work.is_closed());
    assert!(crew.core.observed().is_empty(), "nor is it told of");
    crew.stop().await;
}
