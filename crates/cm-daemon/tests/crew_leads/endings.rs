//! How a run ends: an account stopping leaves the goal on its lead, and what Claude Code never
//! began on for the next take-up, but nothing it answered right before; archiving waits for the
//! turn, an interrupt stops the turn and not the run, and `/clear` moves the goal on.

use cm_proto::CrewGoalState;
use serde_json::json;

use crate::support::{
    Crew, GOAL, Setup, answered, entered, event, filled, filled_with, hello, settle, took,
    turn_end, until_closed, user,
};

#[tokio::test(flavor = "multi_thread")]
async fn words_claude_code_never_began_on_go_in_again_at_the_next_take_up() {
    let crew = Crew::start(Setup::default()).await;
    let (goal, work) = crew.answered(GOAL).await;
    crew.leads.say(GOAL, "k1", "How far is it?").await.unwrap();
    entered(&work, "How far is it?").await;
    // The run looks its messages over meanwhile; Claude Code begins no turn on them.
    settle().await;
    work.account_stopping();
    crew.until_idle(GOAL).await;
    crew.leads.open(GOAL).await.unwrap();
    let chat = goal.chat.unwrap();
    let again = crew.conversation(&chat).await;
    again.lines(hello());
    entered(&again, "How far is it?").await;
    // Taken now: they never go in a third time.
    again.lines(took("t2", "How far is it?"));
    settle().await;
    again.account_stopping();
    crew.until_idle(GOAL).await;
    crew.leads.open(GOAL).await.unwrap();
    let third = crew.conversation(&chat).await;
    third.lines(hello());
    crew.until_running(GOAL).await;
    settle().await;
    assert!(filled(&third).is_empty(), "{:?}", filled(&third));
    crew.stop().await;
}

#[tokio::test]
async fn words_answered_just_before_the_program_ends_never_go_in_again() {
    let crew = Crew::start(Setup::default()).await;
    let (_, work) = crew.mid_turn(GOAL).await;
    crew.leads.say(GOAL, "k1", "How far is it?").await.unwrap();
    entered(&work, "How far is it?").await;
    // On one thread the run looks again only once the program has ended. It then takes the end or
    // an event from before, at random: with this many ahead of the words, all but always the end.
    let mut lines: Vec<_> = (1..=8)
        .map(|step| {
            event(json!({
                "kind": "text", "turn": "t1", "block": format!("{step}.0"), "text": "Reading.",
            }))
        })
        .collect();
    lines.push(turn_end("t1"));
    lines.extend(answered("t2", "How far is it?", "Half way."));
    work.lines(lines);
    work.ended();
    crew.until_idle(GOAL).await;

    crew.leads.say(GOAL, "k2", "And the tests?").await.unwrap();
    let taken_up = crew.until_on(GOAL, crew.work).await;
    let again = crew.conversation(&taken_up.chat.unwrap()).await;
    again.lines(hello());
    // Words still kept would go in before these, or along with them.
    let first = filled_with(&again, "").await;
    assert_eq!(first["text"].as_str().unwrap().trim(), "And the tests?");
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_account_stopping_during_a_turn_leaves_the_goal_on_its_lead() {
    let crew = Crew::start(Setup::default()).await;
    let (goal, work) = crew.mid_turn(GOAL).await;
    work.account_stopping();
    let idle = crew.until_idle(GOAL).await;
    assert_eq!(idle.lead, Some(crew.work), "it stays with its lead");
    assert!(idle.lead_changes.is_empty() && idle.chat.is_none());
    settle().await;
    let mut elsewhere = goal.chat.clone().unwrap();
    elsewhere.instance = Crew::instance(crew.personal);
    assert!(
        crew.runners.find(&elsewhere).is_none(),
        "nothing started on Personal"
    );
    crew.leads.open(GOAL).await.unwrap();
    let chat = crew.goal(GOAL).chat.unwrap();
    assert_eq!(chat, goal.chat.unwrap());
    let again = crew.conversation(&chat).await;
    assert_eq!(again.started_with()["isResumed"], true);
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn archiving_ends_the_conversation_and_opening_takes_it_up_again() {
    let crew = Crew::start(Setup::default()).await;
    let (goal, work) = crew.answered(GOAL).await;
    crew.core.edit_goal(GOAL, |goal| goal.is_archived = true);
    crew.leads.archive(GOAL);
    crew.until_idle(GOAL).await;
    assert!(work.is_closed(), "archiving ended its Claude Code");
    crew.leads.open(GOAL).await.unwrap();
    assert!(
        crew.goal(GOAL).chat.is_none(),
        "an archived goal is only read"
    );
    crew.core.edit_goal(GOAL, |goal| goal.is_archived = false);
    crew.leads.open(GOAL).await.unwrap();
    assert_eq!(crew.goal(GOAL).chat, goal.chat);
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn archiving_during_a_turn_ends_it_though_the_next_turn_follows_at_once() {
    let crew = Crew::start(Setup::default()).await;
    let (_, work) = crew.mid_turn(GOAL).await;
    crew.core.edit_goal(GOAL, |goal| goal.is_archived = true);
    crew.leads.archive(GOAL);
    settle().await;
    assert!(!work.is_closed(), "the turn goes on");
    // The turn ends and the next one starts in the same breath: no idle is ever seen.
    let mut lines = vec![turn_end("t1")];
    lines.extend(took("t2", "And the tests?"));
    work.lines(lines);
    until_closed(&work).await;
    crew.until_idle(GOAL).await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_interrupt_stops_the_turn_and_the_run_goes_on() {
    let crew = Crew::start(Setup::default()).await;
    let (_, work) = crew.mid_turn(GOAL).await;
    crew.leads.interrupt(GOAL).await;
    assert_eq!(work.sent("abort").len(), 1);
    assert!(!work.is_closed());
    assert_eq!(crew.goal(GOAL).state, CrewGoalState::Running);
    work.line(turn_end("t1"));
    settle().await;
    crew.leads.interrupt(GOAL).await;
    assert_eq!(work.sent("abort").len(), 1, "no turn, nothing to stop");
    // A goal nothing runs has none either.
    crew.leads.interrupt("ogone1").await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_daemon_stopping_ends_every_run_and_moves_none() {
    let crew = Crew::start(Setup::default()).await;
    let (_, work) = crew.mid_turn(GOAL).await;
    crew.leads.stop().await;
    assert!(work.is_closed());
    let goal = crew.goal(GOAL);
    assert_eq!(goal.state, CrewGoalState::Idle);
    assert_eq!(goal.lead, Some(crew.work));
    assert!(goal.lead_changes.is_empty());
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_cleared_conversation_is_the_goals_from_then_on() {
    const NEXT: &str = "5a6b7c8d-9e0f-4a1b-8c2d-3e4f5a6b7c8d";
    let crew = Crew::start(Setup::default()).await;
    let (goal, work) = crew.answered(GOAL).await;
    work.lines(cleared(NEXT));
    let moved = crew
        .until(GOAL, "on the new conversation", |goal| {
            goal.session.as_deref() == Some(NEXT)
        })
        .await;
    assert_eq!(moved.chat.as_ref().unwrap().session, NEXT);
    let sessions = [goal.session.unwrap(), NEXT.to_owned()];
    for session in &sessions {
        crew.record(session);
    }
    let listed = crate::hidden::listed(&crew, crew.work).await;
    assert!(
        sessions.iter().all(|session| !listed.contains(session)),
        "both are the goal's: {listed:?}"
    );
    crew.stop().await;
}

/// `/clear`: the same `claude` goes on as `session`.
fn cleared(session: &str) -> Vec<serde_json::Value> {
    vec![
        event(json!({ "kind": "command_output", "name": "clear", "args": "", "text": "" })),
        user("Start over"),
        event(json!({ "kind": "turn_start", "turn": "t2", "session": session })),
    ]
}
