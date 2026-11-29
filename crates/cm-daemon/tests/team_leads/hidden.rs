//! A team's conversations stay out of every account's lists: `conversations.index`,
//! `conversations.origins`, `chat.list` and `chatHost.list`; watching the goal works.

use cm_proto::chat::ChatListQuery;
use cm_proto::{
    ChatHostQuery, ConversationOriginsQuery, DesktopViewer, InstanceTarget, ViewerPlace, WatchChat,
    method,
};

use crate::common::canonical;
use crate::support::{Leads, Setup, answered, entered, hello, is_running};

const ELSEWHERE: &str = "3eaf9c51-b04d-4f6e-8182-4d5e6f708192";

/// A transcript of one message in `cwd`, as Claude Code writes it, in the shared library.
pub fn transcript(leads: &Leads, session: &str, cwd: &str, text: &str) {
    let folder = leads
        .daemon
        .home()
        .join(".claude")
        .join("projects")
        .join(cm_conversations::project_key(cwd));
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

#[tokio::test(flavor = "multi_thread")]
async fn team_conversations_are_in_no_accounts_lists() {
    let mut leads = Leads::start(Setup::default()).await;
    let goal = leads.start_goal("Fix the login page").await;
    let chat = goal.chat.clone().unwrap();
    let work = leads.conversation(&chat).await;
    work.lines(hello());
    leads.goal_event(&goal.id, is_running).await;
    entered(&work, "Fix the login page").await;
    work.lines(answered("t1", "Fix the login page", "On it."));
    let cwd = canonical(leads.project.path()).to_str().unwrap().to_owned();
    transcript(&leads, &chat.session, &cwd, "Fix the login page");
    transcript(&leads, ELSEWHERE, &cwd, "Something of my own");
    for account in [leads.work, leads.personal] {
        let index = leads
            .cli
            .call::<method::ConversationsIndex>(InstanceTarget {
                instance: account.to_string(),
            })
            .await
            .unwrap();
        let sessions: Vec<&str> = index
            .conversations
            .iter()
            .map(|listed| listed.session.as_str())
            .collect();
        assert!(
            sessions.contains(&ELSEWHERE),
            "the account's own one is listed: {sessions:?}"
        );
        assert!(
            !sessions.contains(&chat.session.as_str()),
            "the goal's is not"
        );
        let page = leads
            .cli
            .call::<method::ChatList>(ChatListQuery {
                instance: Some(Leads::chat_instance(account)),
                cursor: None,
                limit: None,
            })
            .await
            .unwrap();
        assert!(
            page.live
                .iter()
                .all(|entry| entry.chat.session != chat.session)
        );
        assert!(
            page.recent
                .iter()
                .all(|entry| entry.chat.session != chat.session)
        );
        let hosts = leads
            .cli
            .call::<method::ChatHostList>(ChatHostQuery {
                instance: Some(account.to_string()),
            })
            .await
            .unwrap();
        assert!(
            hosts.is_empty(),
            "the goal's host is the daemon's own: {hosts:?}"
        );
    }
    let everyone = leads
        .cli
        .call::<method::ChatList>(ChatListQuery {
            instance: None,
            cursor: None,
            limit: None,
        })
        .await
        .unwrap();
    assert!(everyone.live.is_empty(), "{:?}", everyone.live);
    let origins = leads
        .cli
        .call::<method::ConversationsOrigins>(ConversationOriginsQuery {
            sessions: vec![chat.session.clone()],
        })
        .await
        .unwrap();
    assert!(origins.is_empty());
    // The 協作 page watches it as any conversation.
    let options =
        cm_client::ConnectOptions::existing(cm_proto::ClientKind::Gui, leads.daemon.paths.socket());
    let watch = cm_client::watch_chat(
        &options,
        WatchChat {
            chat: chat.clone(),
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
    leads.stop().await;
}
