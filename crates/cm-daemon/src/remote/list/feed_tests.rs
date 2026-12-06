use std::sync::Arc;

use cm_remote::api::ListChange;

use super::*;
use crate::remote::testing::chats::account;
use crate::remote::testing::lists::{FakeLists, conversation, parts, projects_of};

fn key(background: bool) -> FeedKey {
    FeedKey {
        account: account(),
        background,
        language: Language::English,
    }
}

fn session(number: u32) -> String {
    format!("00000000-0000-4000-8000-{number:012x}")
}

fn fill(lists: &FakeLists) {
    let mut list = parts(account());
    list.index.conversations = vec![
        conversation(&session(2), "/a", 20),
        conversation(&session(1), "/b", 10),
    ];
    list.index.projects = projects_of(&list.index.conversations);
    lists.set(account(), list);
}

#[tokio::test]
async fn what_did_not_change_keeps_its_revision_and_nothing_is_told() {
    let lists = Arc::new(FakeLists::default());
    fill(&lists);
    let feeds = lists.feeds();
    let mut told = feeds.subscribe();
    let _watching = feeds.watch(key(false));
    let first = feeds.fresh(key(false)).await.unwrap();
    assert!(first.rows.iter().all(|row| row.rev == first.revision));
    let again = feeds.fresh(key(false)).await.unwrap();
    assert_eq!(again.revision, first.revision);
    assert!(
        told.try_recv().is_err(),
        "the first read and an unchanged one say nothing"
    );

    lists.change(account(), |parts| {
        parts.index.conversations[1].title = Some("Renamed".to_owned());
        parts.index.conversations.remove(0);
    });
    let next = feeds.fresh(key(false)).await.unwrap();
    assert!(next.revision > first.revision);
    let batch = told.try_recv().unwrap();
    assert_eq!(batch.key, key(false));
    assert_eq!(batch.changes.revision, next.revision);
    let kinds: Vec<&ListChange> = batch.changes.changes.iter().collect();
    assert!(
        kinds
            .iter()
            .any(|change| matches!(change, ListChange::Row { row } if row.title == "Renamed" && row.rev == next.revision))
    );
    assert!(kinds.contains(&&ListChange::RowRemoved {
        session: session(2)
    }));
    assert!(
        kinds
            .iter()
            .any(|change| matches!(change, ListChange::ProjectRemoved { .. }))
    );
    assert!(
        kinds
            .iter()
            .any(|change| matches!(change, ListChange::Order { .. }))
    );
}

#[tokio::test]
async fn a_list_nobody_watches_is_read_only_when_asked_and_tells_nobody() {
    let lists = Arc::new(FakeLists::default());
    fill(&lists);
    let feeds = lists.feeds();
    let mut told = feeds.subscribe();
    feeds.latest(key(true)).await.unwrap();
    feeds.latest(key(true)).await.unwrap();
    assert_eq!(lists.reads(), 1, "the last one is kept");
    lists.change(account(), |parts| parts.index.conversations.clear());
    feeds.fresh(key(true)).await.unwrap();
    assert!(told.try_recv().is_err());
    feeds.turn(Instant::now()).await;
    assert_eq!(lists.reads(), 2, "nothing is read again for nobody");
}

#[tokio::test(start_paused = true)]
async fn a_watched_list_is_read_again_once_a_second_at_most() {
    let lists = Arc::new(FakeLists::default());
    fill(&lists);
    let feeds = lists.feeds();
    feeds.start(CancellationToken::new());
    let _watching = feeds.watch(key(false));
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let reads = lists.reads();
    assert_eq!(reads, 1);
    for title in ["a", "b", "c", "d"] {
        lists.change(account(), |parts| {
            parts.index.conversations[0].title = Some(title.to_owned());
        });
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    tokio::time::sleep(Duration::from_millis(1500)).await;
    let since = lists.reads() - reads;
    assert!((1..=2).contains(&since), "{since} reads");
}

#[test]
fn revisions_only_go_up() {
    let feeds = Arc::new(FakeLists::default()).feeds();
    let first = feeds.next_revision();
    let second = feeds.next_revision();
    assert!(second > first);
    assert!(first >= now_micros().saturating_sub(60_000_000));
}
