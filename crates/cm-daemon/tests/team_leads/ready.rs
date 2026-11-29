//! A goal runs only once its lead's Claude Code got going, and one whose Claude Code could not
//! get going waits, saying why, until someone opens it again.

use std::time::Duration;

use cm_daemon::testing::ready_and_hello;
use cm_proto::{TeamGoalState, TeamGoalWaitCause};

use crate::support::{Leads, Setup, entered, hello, is_running};

#[tokio::test(flavor = "multi_thread")]
async fn a_lead_whose_claude_code_cannot_get_going_waits_until_opened_again() {
    let mut leads = Leads::start(Setup::default()).await;
    let goal = leads.start_goal("Fix the login page").await;
    let work = leads.conversation(goal.chat.as_ref().unwrap()).await;
    // The bridge is ready and `claude` started, but its plugin never says `hello`.
    let [ready, _] = ready_and_hello();
    work.line(ready);
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(
        leads.goal(&goal.id).await.state,
        TeamGoalState::Starting,
        "not running before its Claude Code got going"
    );
    work.claude_stuck();
    let waiting = leads
        .goal_event(&goal.id, |goal| goal.state == TeamGoalState::WaitingLead)
        .await;
    let why = waiting.waiting.clone().unwrap();
    assert_eq!(why.cause, Some(TeamGoalWaitCause::ClaudeNotReady));
    assert_eq!(why.worker.unwrap().name, "Work");
    assert!(
        why.reason.contains("open the goal to try again"),
        "{}",
        why.reason
    );
    assert!(waiting.chat.is_none());
    assert_eq!(waiting.lead.unwrap().name, "Work", "it stays with its lead");
    assert!(work.is_closed());
    // Rechecks and news do not start it again to stall once more.
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(leads.goal(&goal.id).await.state, TeamGoalState::WaitingLead);
    // Opening it does, and the first message that waited goes in.
    let opened = leads.open_goal(&goal.id).await;
    let chat = opened.chat.clone().unwrap();
    assert_eq!(chat.instance, Leads::chat_instance(leads.work));
    let again = leads.conversation(&chat).await;
    assert!(!again.is_closed());
    again.lines(hello());
    leads.goal_event(&goal.id, is_running).await;
    entered(&again, "Fix the login page").await;
    leads.stop().await;
}
