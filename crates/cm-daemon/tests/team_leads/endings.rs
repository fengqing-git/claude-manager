//! How a lead's run ends: an account or the daemon stopping leaves the goal on its lead, the
//! person's waiting messages go along with a switch, what the daemon put in counts only once
//! Claude Code took it, and what waited for a turn's end happens even when the next turn
//! follows at once.

use std::time::Duration;

use cm_daemon::testing::{give_lead_news, lead_news_left};
use cm_model::InstanceId;
use cm_proto::chat::{ChatCommand, ChatRef};
use cm_proto::{
    TeamGoalState, TeamJobState, TeamNotification, TeamNotificationKind, UpdateTeamGoal, method,
};
use serde_json::json;

use crate::support::{LIMIT, Leads, Setup, answered, entered, event, filled, hello, is_running};

/// Claude Code takes `text` in and starts turn `turn` on it.
fn took(turn: &str, text: &str) -> Vec<serde_json::Value> {
    vec![
        event(json!({ "kind": "user", "text": text, "origin": "composer", "images": 0 })),
        event(json!({ "kind": "turn_start", "turn": turn })),
    ]
}

fn on(instance: InstanceId, session: &str) -> ChatRef {
    ChatRef {
        instance: Leads::chat_instance(instance),
        session: session.to_owned(),
    }
}

/// A goal whose first message went in on Work, with a turn under way.
async fn mid_turn(
    leads: &mut Leads,
) -> (cm_proto::TeamGoal, cm_daemon::testing::ScriptedConversation) {
    let goal = leads.start_goal("Fix the login page").await;
    let work = leads.conversation(goal.chat.as_ref().unwrap()).await;
    work.lines(hello());
    leads.goal_event(&goal.id, is_running).await;
    entered(&work, "Fix the login page").await;
    work.lines(took("t1", "Fix the login page"));
    tokio::time::sleep(Duration::from_millis(300)).await;
    (goal, work)
}

#[tokio::test(flavor = "multi_thread")]
async fn an_account_stopping_during_a_turn_leaves_the_goal_on_its_lead() {
    let mut leads = Leads::start(Setup::default()).await;
    let (goal, work) = mid_turn(&mut leads).await;
    let session = goal.session.clone().unwrap();
    work.account_stopping();
    let idle = leads
        .goal_event(&goal.id, |goal| goal.state == TeamGoalState::Idle)
        .await;
    assert_eq!(idle.lead.unwrap().name, "Work", "it stays with its lead");
    assert!(idle.lead_changes.is_empty(), "{:?}", idle.lead_changes);
    assert!(idle.chat.is_none());
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(
        leads.runners.find(&on(leads.personal, &session)).is_none(),
        "nothing started on Personal"
    );
    // Opened again, it goes on with the same lead.
    let opened = leads.open_goal(&goal.id).await;
    let chat = opened.chat.unwrap();
    assert_eq!(chat.instance, Leads::chat_instance(leads.work));
    let again = leads.conversation(&chat).await;
    assert_eq!(again.started_with()["isResumed"], true);
    leads.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_daemon_stopping_leaves_the_goal_on_its_lead_and_hidden() {
    let mut leads = Leads::start(Setup::default()).await;
    let (goal, _work) = mid_turn(&mut leads).await;
    let session = goal.session.clone().unwrap();
    leads.record(&session);
    let work = leads.work;
    let restarted = leads.restarted().await;
    let shown = restarted.goal(&goal.id).await;
    assert_eq!(shown.state, TeamGoalState::Idle);
    assert_eq!(shown.lead.unwrap().name, "Work");
    assert!(shown.lead_changes.is_empty(), "{:?}", shown.lead_changes);
    // Its conversation is the team's from the daemon's first answer on.
    let index = restarted
        .cli
        .call::<method::ConversationsIndex>(cm_proto::InstanceTarget {
            instance: work.to_string(),
        })
        .await
        .unwrap();
    assert!(
        index
            .conversations
            .iter()
            .all(|listed| listed.session != session),
        "{:?}",
        index.conversations
    );
    drop(restarted.cli);
    restarted.daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn the_persons_waiting_messages_go_along_with_a_switch() {
    let mut leads = Leads::start(Setup::default()).await;
    let (goal, work) = mid_turn(&mut leads).await;
    let chat = goal.chat.clone().unwrap();
    leads.record(&chat.session);
    let command: ChatCommand = serde_json::from_value(json!({
        "chat": chat, "key": "q1",
        "action": {"kind": "send", "text": "Also check Safari", "when": "queue"},
    }))
    .unwrap();
    leads
        .cli
        .call::<method::ChatCommandSend>(command)
        .await
        .unwrap();
    work.lines([event(
        json!({ "kind": "turn_end", "turn": "t1", "reason": "error", "detail": LIMIT }),
    )]);
    let personal_chat = Leads::chat_instance(leads.personal);
    let moved = leads
        .goal_event(&goal.id, |goal| {
            goal.chat
                .as_ref()
                .is_some_and(|chat| chat.instance == personal_chat)
        })
        .await;
    let personal = leads.conversation(moved.chat.as_ref().unwrap()).await;
    personal.lines(hello());
    let line = entered(&personal, "[Lead handed over from Work").await;
    personal.lines(took("t2", &line));
    personal.lines([event(
        json!({ "kind": "turn_end", "turn": "t2", "reason": "answer", "detail": "" }),
    )]);
    entered(&personal, "Also check Safari").await;
    assert!(
        !filled(&work).iter().any(|text| text == "Also check Safari"),
        "it never went in on Work"
    );
    leads.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_handover_line_waits_until_claude_code_took_it() {
    let mut leads = Leads::start(Setup::default()).await;
    let (goal, work) = mid_turn(&mut leads).await;
    leads.record(goal.session.as_deref().unwrap());
    work.lines([event(
        json!({ "kind": "turn_end", "turn": "t1", "reason": "error", "detail": LIMIT }),
    )]);
    let personal_chat = Leads::chat_instance(leads.personal);
    let moved = leads
        .goal_event(&goal.id, |goal| {
            goal.chat
                .as_ref()
                .is_some_and(|chat| chat.instance == personal_chat)
        })
        .await;
    let personal = leads.conversation(moved.chat.as_ref().unwrap()).await;
    personal.lines(hello());
    // The line goes into the box, but Personal stops before Claude Code took it.
    tokio::time::timeout(crate::common::WAIT, async {
        while !filled(&personal)
            .iter()
            .any(|text| text.starts_with("[Lead handed over"))
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    personal.account_stopping();
    let idle = leads
        .goal_event(&goal.id, |goal| goal.state == TeamGoalState::Idle)
        .await;
    assert_eq!(idle.lead.unwrap().name, "Personal");
    let opened = leads.open_goal(&goal.id).await;
    let again = leads.conversation(opened.chat.as_ref().unwrap()).await;
    again.lines(hello());
    let line = entered(&again, "[Lead handed over from Work to Personal").await;
    assert!(
        line.trim_end().ends_with("Continue where you left off."),
        "{line}"
    );
    leads.stop().await;
}

fn news(session: &str) -> TeamNotification {
    TeamNotification {
        id: 51,
        job: "t7k2a".into(),
        leader: InstanceId::generate(),
        conversation: Some(session.to_owned()),
        kind: TeamNotificationKind::Finished,
        helper: "Tim".into(),
        title: "Fix the redirect".into(),
        text: "## Done".into(),
        created_at: jiff::Timestamp::now(),
        state: Some(TeamJobState::Review),
        branch: None,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn news_counts_as_taken_only_once_claude_code_took_it() {
    let mut leads = Leads::start(Setup::default()).await;
    let goal = leads.start_goal("Fix the login page").await;
    let chat = goal.chat.clone().unwrap();
    let work = leads.conversation(&chat).await;
    work.lines(hello());
    leads.goal_event(&goal.id, is_running).await;
    entered(&work, "Fix the login page").await;
    work.lines(answered("t1", "Fix the login page", "On it."));
    let data = leads.daemon.paths.data_dir().to_owned();
    give_lead_news(&data, news(&chat.session)).unwrap();
    tokio::time::timeout(crate::common::WAIT, async {
        while !filled(&work)
            .iter()
            .any(|text| text.contains("[Collaboration update]"))
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap();
    work.account_stopping();
    leads
        .goal_event(&goal.id, |goal| goal.state == TeamGoalState::Idle)
        .await;
    assert_eq!(
        lead_news_left(&data).unwrap().len(),
        1,
        "the news never went in, so it waits"
    );
    leads.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn archiving_during_a_turn_ends_it_though_the_next_turn_follows_at_once() {
    let mut leads = Leads::start(Setup::default()).await;
    let (goal, work) = mid_turn(&mut leads).await;
    leads
        .cli
        .call::<method::TeamsUpdateGoal>(UpdateTeamGoal {
            goal: goal.id.clone(),
            title: None,
            is_archived: Some(true),
        })
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!work.is_closed(), "the turn goes on");
    // The turn ends and the next one starts in the same breath: no idle is ever seen.
    let mut lines = vec![event(
        json!({ "kind": "turn_end", "turn": "t1", "reason": "answer", "detail": "" }),
    )];
    lines.extend(took("t2", "And the tests?"));
    work.lines(lines);
    tokio::time::timeout(crate::common::WAIT, async {
        while !work.is_closed() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("its Claude Code ends after the turn");
    leads
        .until(&goal.id, "idle", |goal| goal.state == TeamGoalState::Idle)
        .await;
    leads.stop().await;
}
