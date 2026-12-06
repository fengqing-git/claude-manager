use std::sync::Arc;
use std::time::Duration;

use cm_chat_proto::{ChatListEntry, ChatListPage, ChatRef, ConversationState};
use cm_proto::{ConversationLabel, IndexedConversation};
use serde::Deserialize;
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use super::*;
use crate::remote::list::Lists;
use crate::remote::testing::chats::{account, entry};
use crate::remote::testing::lists::{FakeLists, conversation, parts, projects_of};

const WAIT: Duration = Duration::from_secs(5);

fn session(number: u32) -> String {
    format!("00000000-0000-4000-8000-{number:012x}")
}

/// What the runner calls a conversation of `session`: its folder's name, before anything was said
/// in it.
fn running(session: &str) -> ChatListEntry {
    let mut entry = entry(ConversationState::Idle, false);
    entry.chat = ChatRef {
        instance: account(),
        session: session.to_owned(),
    };
    entry.title = "app".to_owned();
    entry
}

fn fill(lists: &FakeLists, conversations: Vec<IndexedConversation>) {
    let mut list = parts(account());
    list.index.projects = projects_of(&conversations);
    list.index.conversations = conversations;
    lists.set(account(), list);
}

fn page(live: Vec<ChatListEntry>) -> ChatListPage {
    ChatListPage {
        live,
        recent: Vec::new(),
        cursor: None,
    }
}

#[tokio::test]
async fn a_page_goes_by_the_lists_titles_and_the_runners_where_the_list_has_none() {
    let lists = Arc::new(FakeLists::default());
    fill(&lists, vec![conversation(&session(1), "/work/app", 10)]);
    let titles = ChatTitles::new(Arc::clone(&lists) as Arc<dyn Lists>);
    let mut listed = page(vec![running(&session(1)), running(&session(2))]);
    titles.name_page(&mut listed, Language::English).await;
    assert_eq!(
        listed.live[0].title,
        format!("about {}", session(1)),
        "its first message, as its row says, not its folder"
    );
    assert_eq!(
        listed.live[1].title, "app",
        "one the list does not hold yet goes by the runner's, as its row would"
    );
}

#[tokio::test]
async fn the_persons_own_name_comes_first_and_a_change_of_it_is_told() {
    let lists = Arc::new(FakeLists::default());
    fill(&lists, vec![conversation(&session(1), "/work/app", 10)]);
    let titles = ChatTitles::new(Arc::clone(&lists) as Arc<dyn Lists>);
    let shutdown = CancellationToken::new();
    titles.start(shutdown.clone());
    let mut renamed = titles.renamed();
    let mut listed = page(vec![running(&session(1)), running(&session(2))]);
    titles.name_page(&mut listed, Language::English).await;
    // The first read names everything it holds.
    let first = tokio::time::timeout(WAIT, renamed.recv())
        .await
        .unwrap()
        .unwrap();
    assert!(first.sessions.contains(&session(1)));

    lists
        .rename(account(), &session(1), Some("Mine".to_owned()))
        .await
        .unwrap();
    let told = tokio::time::timeout(WAIT, renamed.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(told.account, account());
    assert_eq!(*told.sessions, HashSet::from([session(1)]));
    assert_eq!(
        titles.title(&running(&session(1)), Language::English),
        "Mine"
    );

    // The person's own name also stands for one the list does not hold yet.
    lists
        .rename(account(), &session(2), Some("Mine too".to_owned()))
        .await
        .unwrap();
    let told = tokio::time::timeout(WAIT, renamed.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(*told.sessions, HashSet::from([session(2)]));
    assert_eq!(
        titles.title(&running(&session(2)), Language::English),
        "Mine too"
    );
    shutdown.cancel();
}

#[tokio::test]
async fn one_asked_before_the_list_was_read_goes_by_the_runners_until_it_was() {
    let lists = Arc::new(FakeLists::default());
    fill(&lists, vec![conversation(&session(1), "/work/app", 10)]);
    let titles = ChatTitles::new(Arc::clone(&lists) as Arc<dyn Lists>);
    let mut renamed = titles.renamed();
    assert_eq!(
        titles.title(&running(&session(1)), Language::English),
        "app"
    );
    tokio::time::timeout(WAIT, renamed.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        titles.title(&running(&session(1)), Language::English),
        format!("about {}", session(1))
    );
}

#[tokio::test]
async fn where_it_works_names_it_in_the_phones_language_while_nothing_else_does() {
    let lists = Arc::new(FakeLists::default());
    let mut here = conversation(&session(1), "/Users/someone/Work", 10);
    here.prompt = None;
    let mut worktree = conversation(&session(2), "/work/app", 20);
    worktree.prompt = None;
    worktree.worktree = Some("fix-login".to_owned());
    let mut list = parts(account());
    list.index.conversations = vec![here, worktree];
    list.workspaces = vec!["/Users/someone/Work".to_owned()];
    list.labels = vec![ConversationLabel {
        session: session(3),
        title: Some(String::new()),
        pinned: true,
    }];
    lists.set(account(), list);
    let titles = ChatTitles::new(Arc::clone(&lists) as Arc<dyn Lists>);
    let mut listed = page(vec![
        running(&session(1)),
        running(&session(2)),
        running(&session(3)),
    ]);
    titles.name_page(&mut listed, Language::Traditional).await;
    let named: Vec<&str> = listed
        .live
        .iter()
        .map(|entry| entry.title.as_str())
        .collect();
    assert_eq!(named, ["這臺電腦", "fix-login", "app"]);
    assert_eq!(
        titles.title(&running(&session(1)), Language::English),
        "This computer"
    );
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Case {
    name: String,
    conversations: Vec<IndexedConversation>,
    labels: Vec<ConversationLabel>,
    workspaces: Vec<String>,
    expected: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Words {
    pasted: String,
    this_computer: String,
}

#[derive(Deserialize)]
struct Cases {
    words: Words,
    cases: Vec<Case>,
}

/// `chat.list` names every conversation of the sidebar's cases as the computer's sidebar titles
/// it (`sidebarParity.test.ts` wrote the answers).
#[test]
fn every_case_is_named_as_the_computers_sidebar_titles_it() {
    let cases: Cases =
        serde_json::from_str(include_str!("sidebar_cases.json")).expect("the cases read");
    let words = TitleWords {
        pasted: &cases.words.pasted,
        this_computer: &cases.words.this_computer,
    };
    let mut checked = 0;
    for case in &cases.cases {
        let named = Named::of(&TitleParts {
            conversations: case.conversations.clone(),
            labels: case.labels.clone(),
            workspaces: case.workspaces.clone(),
        });
        let expected = case.expected["titles"].as_object().expect("titles");
        for (session, title) in expected {
            assert_eq!(
                named.title(session, words).as_deref(),
                title["title"].as_str(),
                "{}: {session}",
                case.name
            );
            checked += 1;
        }
    }
    assert!(checked >= 20, "the cases name conversations: {checked}");
}
