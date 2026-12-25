//! While a lead's program that broke off is begun again, its goal says so, as of one that starts.
//! Whatever becomes of that, it says so no longer once it is over, and nothing of one that is back
//! in a moment.

use std::time::Duration;

use cm_daemon::testing::{FakeGoal, ScriptedConversation};
use cm_model::Provider;
use cm_proto::{CrewGoalDelayReason, CrewGoalState};
use serde_json::json;
use tokio::time::Instant;

use crate::again::ASKED;
use crate::support::{
    Crew, GOAL, Setup, WORK_CARD, entered, event, hello, said, settle, took, until_closed,
};

const SOON: Duration = Duration::from_millis(100);
/// Longer than a test takes.
const MUCH_LATER: Duration = Duration::from_secs(60);

fn reason(goal: &FakeGoal) -> Option<CrewGoalDelayReason> {
    goal.delay.as_ref().map(|delay| delay.reason)
}

async fn until_said(crew: &Crew) -> FakeGoal {
    crew.until(GOAL, "said to be away", |goal| {
        reason(goal) == Some(CrewGoalDelayReason::Claude)
    })
    .await
}

/// The program of `work` breaks off, and is away for long enough to be told of.
async fn away(crew: &Crew, work: &ScriptedConversation) -> FakeGoal {
    crew.leads.time_away(SOON);
    work.broke_off();
    until_said(crew).await
}

async fn until_said_no_longer(crew: &Crew) -> FakeGoal {
    crew.until(GOAL, "said so no longer", |goal| goal.delay.is_none())
        .await
}

/// Nor does it say so again.
async fn stays_unsaid(crew: &Crew) {
    let end = Instant::now() + SOON * 6;
    while Instant::now() < end {
        assert_eq!(crew.goal(GOAL).delay, None);
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_program_that_is_away_is_told_of_until_it_is_back() {
    for provider in [Provider::Claude, Provider::Codex] {
        let crew = Crew::start(Setup {
            provider,
            tick: MUCH_LATER,
            ..Setup::default()
        })
        .await;
        crew.boot(crew.work).await;
        let (before, work) = crew.mid_turn(GOAL).await;
        let now = away(&crew, &work).await;
        assert_eq!(now.state, CrewGoalState::Running);
        assert_eq!(now.chat, before.chat, "its conversation stays");
        let lead = now.delay.unwrap().worker.unwrap();
        assert_eq!(lead.worker.provider(), Some(provider));
        // However often it breaks off meanwhile.
        work.broke_off();
        settle().await;
        assert_eq!(reason(&crew.goal(GOAL)), Some(CrewGoalDelayReason::Claude));
        work.lines(hello());
        let back = until_said_no_longer(&crew).await;
        assert_eq!(back.state, CrewGoalState::Running);
        stays_unsaid(&crew).await;
        crew.stop().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn one_that_is_back_in_a_moment_is_not_told_of() {
    let crew = Crew::start(Setup::default()).await;
    let (_, work) = crew.mid_turn(GOAL).await;
    crew.leads.time_away(MUCH_LATER);
    work.broke_off();
    settle().await;
    assert_eq!(crew.goal(GOAL).delay, None, "not at once");
    work.lines(hello());
    settle().await;
    crew.leads.time_away(SOON);
    stays_unsaid(&crew).await;
    crew.stop().await;
}

/// Nobody waits for it then, until they speak.
#[tokio::test(flavor = "multi_thread")]
async fn the_persons_stop_ends_that_until_they_speak() {
    let crew = Crew::start(Setup::default()).await;
    let (_, work) = crew.mid_turn(GOAL).await;
    away(&crew, &work).await;
    crew.leads.interrupt(GOAL).await;
    until_said_no_longer(&crew).await;
    stays_unsaid(&crew).await;
    crew.leads.say(GOAL, "k1", ASKED).await.unwrap();
    until_said(&crew).await;
    work.lines(hello());
    entered(&work, ASKED).await;
    until_said_no_longer(&crew).await;
    crew.stop().await;
}

/// Whether its account stops, or it broke off too often.
#[tokio::test(flavor = "multi_thread")]
async fn one_whose_conversation_ends_meanwhile_is_not_left_saying_so() {
    for is_account in [true, false] {
        let crew = Crew::start(Setup::default()).await;
        let (_, work) = crew.mid_turn(GOAL).await;
        away(&crew, &work).await;
        if is_account {
            work.account_stopping();
        } else {
            work.ended();
        }
        assert_eq!(crew.until_idle(GOAL).await.delay, None);
        stays_unsaid(&crew).await;
        crew.stop().await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn one_that_does_not_get_going_again_says_what_it_waits_for() {
    let crew = Crew::start(Setup::default()).await;
    let (_, work) = crew.mid_turn(GOAL).await;
    crew.core.set_busy(crew.work, &[MUCH_LATER]);
    away(&crew, &work).await;
    work.claude_stuck();
    let waiting = crew.until_waiting(GOAL).await;
    assert!(waiting.waiting.is_some());
    assert_eq!(waiting.delay, None);
    stays_unsaid(&crew).await;
    crew.stop().await;
}

/// Why it changes leads is what it says then.
#[tokio::test(flavor = "multi_thread")]
async fn a_goal_that_changes_leads_meanwhile_says_that() {
    let crew = Crew::start(Setup::default()).await;
    let (_, work) = crew.answered(GOAL).await;
    settle().await;
    away(&crew, &work).await;
    crew.core.edit_card(WORK_CARD, |card| card.is_held = true);
    crew.leads.recheck();
    let moved = crew.until_on(GOAL, crew.personal).await;
    assert_eq!(reason(&moved), Some(CrewGoalDelayReason::Handover));
    let next = crew.conversation(moved.chat.as_ref().unwrap()).await;
    next.lines(hello());
    crew.until_running(GOAL).await;
    until_said_no_longer(&crew).await;
    stays_unsaid(&crew).await;
    crew.stop().await;
}

/// Its turn may go on once the program is back: only then does it end.
#[tokio::test(flavor = "multi_thread")]
async fn a_goal_closed_meanwhile_says_nothing_of_it() {
    let crew = Crew::start(Setup::default()).await;
    let (_, work) = crew.mid_turn(GOAL).await;
    away(&crew, &work).await;
    crew.core.edit_goal(GOAL, |goal| goal.is_archived = true);
    crew.leads.archive(GOAL);
    until_said_no_longer(&crew).await;
    stays_unsaid(&crew).await;
    assert!(!work.is_closed());
    work.lines(hello());
    until_closed(&work).await;
    assert_eq!(crew.until_idle(GOAL).await.delay, None);
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_daemon_that_starts_again_says_nothing_of_it() {
    let crew = Crew::start(Setup::default()).await;
    let (_, work) = crew.mid_turn(GOAL).await;
    away(&crew, &work).await;
    let crew = crew.restarted().await;
    crew.leads.time_away(SOON);
    stays_unsaid(&crew).await;
    crew.stop().await;
}

/// It said that it compacts, which ended with its program: what is open is told again all the
/// same.
#[tokio::test(flavor = "multi_thread")]
async fn a_compaction_that_ended_with_the_program_is_said_no_longer() {
    let crew = Crew::start(Setup::default()).await;
    crew.core
        .set_open_items("- Fix the redirect (t4k2az): waits for its merge");
    let (_, work) = crew.answered(GOAL).await;
    settle().await;
    work.line(event(json!({ "kind": "compact", "isOn": true })));
    crew.until(GOAL, "said to compact", |goal| {
        reason(goal) == Some(CrewGoalDelayReason::Compacting)
    })
    .await;
    away(&crew, &work).await;
    work.lines(hello());
    until_said_no_longer(&crew).await;
    crew.leads.say(GOAL, "k1", ASKED).await.unwrap();
    let asked = entered(&work, ASKED).await;
    let mut lines = took("t2", asked.trim());
    lines.push(said("t2", "Looking."));
    work.lines(lines);
    entered(&work, "What is open in this goal now").await;
    crew.stop().await;
}
