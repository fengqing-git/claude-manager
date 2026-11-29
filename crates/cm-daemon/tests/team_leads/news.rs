//! News of a goal's tasks goes into its conversation once a turn is over, and wakes a goal
//! that went idle.

use std::time::Duration;

use cm_daemon::testing::{give_lead_news, lead_news_left, ready_and_hello};
use cm_model::InstanceId;
use cm_proto::{TeamGoalState, TeamJobState, TeamNotification, TeamNotificationKind};
use serde_json::json;

use crate::support::{IDLE, Leads, Setup, answered, entered, event, filled, hello, is_running};

fn news(id: u64, session: &str, kind: TeamNotificationKind) -> TeamNotification {
    TeamNotification {
        id,
        job: "t7k2a".into(),
        leader: InstanceId::generate(),
        conversation: Some(session.to_owned()),
        kind,
        helper: "Tim".into(),
        title: "Fix the redirect".into(),
        text: "## Done\n\nThe redirect is fixed.".into(),
        created_at: jiff::Timestamp::now(),
        state: Some(TeamJobState::Review),
        branch: Some("cm/tim/t7k2a".into()),
    }
}

fn updates(conversation: &cm_daemon::testing::ScriptedConversation) -> usize {
    filled(conversation)
        .iter()
        .filter(|typed| typed.contains("[Collaboration update]"))
        .count()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_tasks_news_goes_in_once_the_turn_is_over() {
    let mut leads = Leads::start(Setup::default()).await;
    let goal = leads.start_goal("Fix the login page").await;
    let chat = goal.chat.clone().unwrap();
    let work = leads.conversation(&chat).await;
    work.lines(hello());
    leads.goal_event(&goal.id, is_running).await;
    entered(&work, "Fix the login page").await;
    work.lines(answered("t1", "Fix the login page", "Handed it to coding."));
    // A turn is under way when the news comes: it waits.
    work.line(event(
        json!({ "kind": "user", "text": "And the tests?", "origin": "composer", "images": 0 }),
    ));
    work.line(event(json!({ "kind": "turn_start", "turn": "t2" })));
    let data = leads.daemon.paths.data_dir().to_owned();
    give_lead_news(
        &data,
        news(41, &chat.session, TeamNotificationKind::Finished),
    )
    .unwrap();
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert_eq!(updates(&work), 0, "not during a turn");
    assert_eq!(lead_news_left(&data).unwrap().len(), 1);
    work.line(event(
        json!({ "kind": "turn_end", "turn": "t2", "reason": "answer", "detail": "" }),
    ));
    let update = entered(&work, "[Collaboration update]").await;
    assert!(update.contains("Task t7k2a"), "{update}");
    assert!(
        update.contains("Tim finished. Its report begins:"),
        "{update}"
    );
    assert!(update.contains("Branch: cm/tim/t7k2a"), "{update}");
    assert!(update.contains("<task-updates>"), "{update}");
    work.lines([
        event(json!({ "kind": "user", "text": update, "origin": "composer", "images": 0 })),
        event(json!({ "kind": "turn_start", "turn": "t3" })),
    ]);
    crate::common::eventually(|| async { lead_news_left(&data).unwrap().is_empty() }).await;
    work.line(event(
        json!({ "kind": "turn_end", "turn": "t3", "reason": "answer", "detail": "" }),
    ));
    // News for another conversation stays.
    give_lead_news(
        &data,
        news(
            42,
            "0b5c7d2e-2222-4a5b-9c3d-000000000009",
            TeamNotificationKind::Failed,
        ),
    )
    .unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(updates(&work), 1);
    assert_eq!(lead_news_left(&data).unwrap().len(), 1);
    leads.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_idle_goal_wakes_for_a_failure_on_its_lead() {
    let mut leads = Leads::start(Setup::default()).await;
    let goal = leads.start_goal("Fix the login page").await;
    let chat = goal.chat.clone().unwrap();
    let work = leads.conversation(&chat).await;
    work.lines(hello());
    leads.goal_event(&goal.id, is_running).await;
    entered(&work, "Fix the login page").await;
    work.lines(answered("t1", "Fix the login page", "Handed it to coding."));
    let idle = leads
        .goal_event(&goal.id, |goal| goal.state == TeamGoalState::Idle)
        .await;
    assert!(idle.chat.is_none());
    assert!(work.is_closed(), "idle for {IDLE:?}: its Claude Code ended");
    let data = leads.daemon.paths.data_dir().to_owned();
    give_lead_news(&data, news(43, &chat.session, TeamNotificationKind::Failed)).unwrap();
    let woken = leads.goal_event(&goal.id, |goal| goal.chat.is_some()).await;
    assert_eq!(
        woken.chat.as_ref(),
        Some(&chat),
        "on the same lead, the same session"
    );
    let again = leads.conversation(&chat).await;
    assert_eq!(again.started_with()["isResumed"], true);
    again.lines(ready_and_hello());
    let update = entered(&again, "[Collaboration update]").await;
    assert!(update.contains("Tim failed:"), "{update}");
    leads.stop().await;
}
