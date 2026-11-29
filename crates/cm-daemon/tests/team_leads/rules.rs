//! The owner's rules for leads (2026-11-27): the server's kill switch for the chat engine
//! pauses goals after their turn and lets them go on after; a lead gets the goal's folder
//! shared as it takes the goal; a conversation a goal started over from stays hidden.

use std::time::Duration;

use cm_daemon::testing::{give_lead_news, hear_disabled_features, lead_news_left, ready_and_hello};
use cm_model::InstanceId;
use cm_proto::{
    InstanceTarget, TeamGoalState, TeamGoalTarget, TeamGoalWaitCause, TeamJobState,
    TeamNotification, TeamNotificationKind, method,
};
use serde_json::json;

use crate::common::canonical;
use crate::support::{
    LIMIT, Leads, Setup, answered, entered, event, failed, filled, hello, is_running,
};

fn news(session: &str) -> TeamNotification {
    TeamNotification {
        id: 7,
        job: "t7k2a".into(),
        leader: InstanceId::generate(),
        conversation: Some(session.to_owned()),
        kind: TeamNotificationKind::Failed,
        helper: "Tim".into(),
        title: "Fix the redirect".into(),
        text: "It would not build.".into(),
        created_at: jiff::Timestamp::now(),
        state: Some(TeamJobState::Failed),
        branch: None,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_servers_kill_switch_pauses_goals_after_their_turn() {
    let mut leads = Leads::start(Setup::default()).await;
    let goal = leads.start_goal("Fix the login page").await;
    let chat = goal.chat.clone().unwrap();
    let work = leads.conversation(&chat).await;
    work.lines(hello());
    leads.goal_event(&goal.id, is_running).await;
    entered(&work, "Fix the login page").await;
    work.line(event(
        json!({ "kind": "user", "text": "Fix the login page", "origin": "composer", "images": 0 }),
    ));
    work.line(event(json!({ "kind": "turn_start", "turn": "t1" })));
    let data = leads.daemon.paths.data_dir().to_owned();
    let off = json!({"chatEngine": {"reason": "maintenance"}});
    assert_eq!(hear_disabled_features(&data, Some(off)), Some(true));
    give_lead_news(&data, news(&chat.session)).unwrap();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!work.is_closed(), "the turn under way finishes");
    work.line(event(
        json!({ "kind": "turn_end", "turn": "t1", "reason": "answer", "detail": "" }),
    ));
    let paused = leads
        .goal_event(&goal.id, |goal| goal.state == TeamGoalState::WaitingLead)
        .await;
    let waiting = paused.waiting.unwrap();
    assert_eq!(waiting.cause, Some(TeamGoalWaitCause::EnginePaused));
    assert!(waiting.reason.contains("maintenance"), "{}", waiting.reason);
    assert!(paused.chat.is_none());
    assert!(work.is_closed(), "it ended after its turn");
    assert!(
        filled(&work)
            .iter()
            .all(|text| !text.contains("[Collaboration update]")),
        "no new turn starts"
    );
    assert_eq!(lead_news_left(&data).unwrap().len(), 1, "the news waits");
    let opened = leads
        .cli
        .call::<method::TeamsOpenGoal>(TeamGoalTarget {
            goal: goal.id.clone(),
        })
        .await
        .unwrap();
    assert_eq!(
        opened.waiting.and_then(|waiting| waiting.cause),
        Some(TeamGoalWaitCause::EnginePaused),
        "opening it starts nothing either"
    );
    assert_eq!(hear_disabled_features(&data, None), Some(true));
    let back = leads.goal_event(&goal.id, |goal| goal.chat.is_some()).await;
    assert_eq!(
        back.chat.as_ref(),
        Some(&chat),
        "its lead takes it up again"
    );
    let again = leads.conversation(&chat).await;
    assert_eq!(again.started_with()["isResumed"], true);
    again.lines(ready_and_hello());
    let update = entered(&again, "[Collaboration update]").await;
    assert!(update.contains("Tim failed:"), "{update}");
    leads.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lead_gets_the_goals_folder_as_it_takes_the_goal() {
    let mut leads = Leads::start(Setup {
        is_personal_shared: false,
        ..Setup::default()
    })
    .await;
    let goal = leads.start_goal("Fix the login page").await;
    let chat = goal.chat.clone().unwrap();
    assert_eq!(chat.instance, Leads::chat_instance(leads.work));
    let work = leads.conversation(&chat).await;
    work.lines(hello());
    leads.goal_event(&goal.id, is_running).await;
    entered(&work, "Fix the login page").await;
    work.lines(failed("t1", "Fix the login page", LIMIT));
    let personal_chat = Leads::chat_instance(leads.personal);
    let moved = leads
        .goal_event(&goal.id, |goal| {
            goal.chat
                .as_ref()
                .is_some_and(|chat| chat.instance == personal_chat)
        })
        .await;
    assert_eq!(
        moved.lead.unwrap().name,
        "Personal",
        "not passed over for the folder"
    );
    let folders = leads.cli.call::<method::FolderList>(()).await.unwrap();
    let project = canonical(leads.project.path()).to_str().unwrap().to_owned();
    let folder = folders
        .iter()
        .find(|folder| folder.path == project)
        .unwrap();
    assert!(
        folder.instances.contains(&leads.personal),
        "shared with the new lead"
    );
    assert!(
        !folder.read_only.contains(&leads.personal),
        "able to change it"
    );
    assert_eq!(
        folder.shared_for_tasks.len(),
        1,
        "{:?}",
        folder.shared_for_tasks
    );
    leads.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_conversation_a_goal_started_over_from_stays_hidden() {
    let mut leads = Leads::start(Setup {
        is_personal_synced: false,
        ..Setup::default()
    })
    .await;
    let goal = leads.start_goal("Fix the login page").await;
    let chat = goal.chat.clone().unwrap();
    let work = leads.conversation(&chat).await;
    work.lines(hello());
    leads.goal_event(&goal.id, is_running).await;
    entered(&work, "Fix the login page").await;
    work.lines(answered("t1", "Fix the login page", "On it."));
    work.lines(failed("t2", "Go on", LIMIT));
    let personal_chat = Leads::chat_instance(leads.personal);
    let moved = leads
        .goal_event(&goal.id, |goal| {
            goal.chat
                .as_ref()
                .is_some_and(|chat| chat.instance == personal_chat)
        })
        .await;
    assert!(moved.lead_changes.last().unwrap().context_lost);
    let cwd = canonical(leads.project.path()).to_str().unwrap().to_owned();
    crate::hidden::transcript(&leads, &chat.session, &cwd, "Fix the login page");
    let index = leads
        .cli
        .call::<method::ConversationsIndex>(InstanceTarget {
            instance: leads.work.to_string(),
        })
        .await
        .unwrap();
    assert!(
        index
            .conversations
            .iter()
            .all(|listed| listed.session != chat.session),
        "the conversation before stays the goal's"
    );
    // A task it handed out before still reaches the goal.
    let data = leads.daemon.paths.data_dir().to_owned();
    let personal = leads.conversation(moved.chat.as_ref().unwrap()).await;
    personal.lines(hello());
    entered(&personal, "[Lead handed over from Work").await;
    personal.lines(answered("t3", "brief", "Read the tasks."));
    give_lead_news(&data, news(&chat.session)).unwrap();
    let update = entered(&personal, "[Collaboration update]").await;
    assert!(update.contains("Tim failed:"), "{update}");
    leads.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_running_lead_counts_toward_its_accounts_task_limit() {
    let mut leads = Leads::start(Setup::default()).await;
    let data = leads.daemon.paths.data_dir().to_owned();
    assert_eq!(cm_daemon::testing::sub_sessions(&data, leads.work), Some(0));
    let goal = leads.start_goal("Fix the login page").await;
    let work = leads.conversation(goal.chat.as_ref().unwrap()).await;
    work.lines(hello());
    leads.goal_event(&goal.id, is_running).await;
    assert_eq!(
        cm_daemon::testing::sub_sessions(&data, leads.work),
        Some(1),
        "one of Work's own sessions, as Claude's sub-sessions are"
    );
    assert_eq!(
        cm_daemon::testing::sub_sessions(&data, leads.personal),
        Some(0)
    );
    entered(&work, "Fix the login page").await;
    work.lines(answered("t1", "Fix the login page", "Done."));
    leads
        .cli
        .call::<method::TeamsUpdateGoal>(cm_proto::UpdateTeamGoal {
            goal: goal.id.clone(),
            title: None,
            is_archived: Some(true),
        })
        .await
        .unwrap();
    leads
        .until(&goal.id, "idle", |goal| goal.state == TeamGoalState::Idle)
        .await;
    assert_eq!(
        cm_daemon::testing::sub_sessions(&data, leads.work),
        Some(0),
        "given back once its conversation ended"
    );
    leads.stop().await;
}
