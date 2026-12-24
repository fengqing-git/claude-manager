//! The goals' conversations stay out of every account's lists; watching one works.

use cm_proto::chat::ChatListQuery;
use cm_proto::{
    ChatHostQuery, ConversationOriginsQuery, DesktopViewer, InstanceTarget, ViewerPlace, WatchChat,
    method,
};

use crate::support::{Crew, GOAL, Setup};

const ELSEWHERE: &str = "3eaf9c51-b04d-4f6e-8182-4d5e6f708192";

/// A transcript of one message in the project, as Claude Code writes it, in the shared library.
pub fn transcript(crew: &Crew, session: &str, text: &str) {
    let cwd = crew.folder();
    let folder = crew
        .daemon
        .home()
        .join(".claude")
        .join("projects")
        .join(cm_conversations::project_key(&cwd));
    std::fs::create_dir_all(&folder).unwrap();
    let record = serde_json::json!({
        "type": "user",
        "cwd": cwd,
        "sessionId": session,
        "timestamp": "2026-11-27T08:00:00.000Z",
        "message": {"role": "user", "content": text}
    });
    std::fs::write(
        folder.join(format!("{session}.jsonl")),
        format!("{record}\n"),
    )
    .unwrap();
}

/// The sessions `account`'s history lists.
pub async fn listed(crew: &Crew, account: cm_model::InstanceId) -> Vec<String> {
    crew.cli
        .call::<method::ConversationsIndex>(InstanceTarget {
            instance: account.to_string(),
        })
        .await
        .unwrap()
        .conversations
        .into_iter()
        .map(|listed| listed.session)
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn goals_conversations_are_in_no_accounts_lists() {
    let crew = Crew::start(Setup::default()).await;
    let (goal, _work) = crew.answered(GOAL).await;
    let chat = goal.chat.clone().unwrap();
    transcript(&crew, &chat.session, "Fix the login page");
    transcript(&crew, ELSEWHERE, "Something of my own");
    for account in [crew.work, crew.personal] {
        let sessions = listed(&crew, account).await;
        assert!(
            sessions.iter().any(|session| session == ELSEWHERE),
            "the account's own one is listed: {sessions:?}"
        );
        assert!(!sessions.contains(&chat.session), "the goal's is not");
        let page = crew
            .cli
            .call::<method::ChatList>(ChatListQuery {
                instance: Some(Crew::instance(account)),
                cursor: None,
                limit: None,
            })
            .await
            .unwrap();
        assert!(
            page.live
                .iter()
                .chain(&page.recent)
                .all(|entry| entry.chat.session != chat.session)
        );
        let hosts = crew
            .cli
            .call::<method::ChatHostList>(ChatHostQuery {
                instance: Some(account.to_string()),
                ..ChatHostQuery::default()
            })
            .await
            .unwrap();
        assert!(
            hosts.is_empty(),
            "the goal's host is the daemon's own: {hosts:?}"
        );
    }
    let origins = crew
        .cli
        .call::<method::ConversationsOrigins>(ConversationOriginsQuery {
            sessions: vec![chat.session.clone()],
        })
        .await
        .unwrap();
    assert!(origins.is_empty());
    let options =
        cm_client::ConnectOptions::existing(cm_proto::ClientKind::Gui, crew.daemon.paths.socket());
    let watch = cm_client::watch_chat(
        &options,
        WatchChat {
            chat,
            epoch: None,
            after: None,
            viewer: DesktopViewer {
                window: "w1".into(),
                place: ViewerPlace::Tab,
            },
        },
    )
    .await;
    assert!(watch.is_ok());
    crew.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_goal_that_goes_ends_its_conversation_and_shows_it_again() {
    let crew = Crew::start(Setup::default()).await;
    let (goal, work) = crew.answered(GOAL).await;
    let session = goal.session.unwrap();
    transcript(&crew, &session, "Fix the login page");
    assert!(!listed(&crew, crew.work).await.contains(&session));
    crew.leads.end(GOAL).await;
    crew.core.remove_goal(GOAL);
    assert!(work.is_closed());
    assert!(!crew.core.is_granted(&work.lead_server().unwrap()));
    assert!(
        listed(&crew, crew.work).await.contains(&session),
        "its account's again"
    );
    crew.stop().await;
}
