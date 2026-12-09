//! All 協作 work paused: no news goes in and no lead takes a goal up, while a turn under way is
//! left; once it goes on, what waited goes in.

use cm_proto::{CrewGoalState, CrewGoalWaitReason};

use crate::support::{
    Crew, GOAL, LIMIT, Setup, entered, failed_end, filled, hello, settle, turn_end,
};

const DONE: &str = "[Crew] Fix the redirect: done";

fn pause(crew: &Crew, is_paused: bool) {
    crew.core.set_paused(is_paused);
    crew.leads.recheck();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_running_turn_is_left_and_news_waits_until_the_work_goes_on() {
    let crew = Crew::start(Setup::default()).await;
    let (_, work) = crew.mid_turn(GOAL).await;
    pause(&crew, true);
    crew.core.add_news(GOAL, 41, DONE);
    crew.leads.news(GOAL);
    settle().await;
    assert!(!work.is_closed(), "the turn goes on");
    work.line(turn_end("t1"));
    settle().await;
    assert!(!filled(&work).iter().any(|text| text.contains(DONE)));
    pause(&crew, false);
    entered(&work, DONE).await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn no_lead_takes_a_goal_up_until_the_work_goes_on() {
    let crew = Crew::start(Setup::default()).await;
    pause(&crew, true);
    let goal = crew.start_goal(GOAL, "Fix the login page").await;
    assert_eq!(goal.state, CrewGoalState::Waiting);
    assert_eq!(goal.waiting.unwrap().reason, CrewGoalWaitReason::Paused);
    crew.leads.open(GOAL).await.unwrap();
    settle().await;
    assert_eq!(crew.runners.count(), 0);
    pause(&crew, false);
    let goal = crew.until_on(GOAL, crew.work).await;
    let work = crew.conversation(goal.chat.as_ref().unwrap()).await;
    work.lines(hello());
    entered(&work, "Fix the login page").await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_goal_that_changes_leads_meanwhile_is_taken_up_after_the_pause() {
    let crew = Crew::start(Setup::default()).await;
    let (goal, work) = crew.mid_turn(GOAL).await;
    crew.record(goal.session.as_deref().unwrap());
    pause(&crew, true);
    work.line(failed_end("t1", LIMIT));
    let waiting = crew.until_waiting(GOAL).await;
    assert_eq!(waiting.waiting.unwrap().reason, CrewGoalWaitReason::Paused);
    pause(&crew, false);
    let moved = crew.until_on(GOAL, crew.personal).await;
    let personal = crew.conversation(moved.chat.as_ref().unwrap()).await;
    personal.lines(hello());
    entered(&personal, "[Pilot handed over from 駕駛員 to 駕駛員 2").await;
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_idle_goal_with_news_wakes_once_the_work_goes_on() {
    let crew = Crew::start(Setup::default()).await;
    let (_, work) = crew.answered(GOAL).await;
    pause(&crew, true);
    crew.core.add_news(GOAL, 41, DONE);
    crew.leads.news(GOAL);
    crew.until_idle(GOAL).await;
    assert!(work.is_closed(), "its program ends with the news waiting");
    settle().await;
    assert!(crew.goal(GOAL).chat.is_none(), "not woken while paused");
    pause(&crew, false);
    let woken = crew.until_on(GOAL, crew.work).await;
    let again = crew.conversation(woken.chat.as_ref().unwrap()).await;
    again.lines(hello());
    entered(&again, DONE).await;
    crew.stop().await;
}
