//! How a conversation the daemon runs ends: with its account, by the idle rule, which counts
//! its viewers as watching, and with its host.

use std::time::Duration;

use cm_client::ChatWatchItem;
use cm_daemon::Timing;
use cm_proto::chat::{ChatListQuery, ConversationState};
use cm_proto::{ChatHostEndedBy, ChatHostState, ErrorCode, ViewerPlace, method};
use serde_json::json;
use tempfile::TempDir;

use crate::common::fast_timing;
use crate::support::{Chats, KEPT, TICK, eventually, has_event, launch, next, shared, until};

async fn live_states(chats: &Chats) -> Vec<ConversationState> {
    chats
        .app
        .call::<method::ChatList>(ChatListQuery::default())
        .await
        .unwrap()
        .live
        .into_iter()
        .map(|entry| entry.state)
        .collect()
}

#[tokio::test]
async fn a_conversation_ends_with_its_account_and_is_let_go_once_nobody_watches() {
    let chats = Chats::start().await;
    let started = chats.start_chat().await;
    let mut watch = chats.watch(&started.chat, "main", ViewerPlace::Tab).await;
    next(&mut watch).await;
    started.script.account_stopping();
    let items = until(&mut watch, |item| {
        has_event(item, |event| event["kind"] == "ended")
    })
    .await;
    assert!(!items.is_empty());
    let refused = chats
        .command(
            &started.chat,
            "s1",
            json!({"kind": "send", "text": "more"}),
            None,
        )
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::InvalidRequest);
    let states = live_states(&chats).await;
    assert_eq!(states.len(), 1, "still listed while it is watched");

    // Watched well past the time it is kept: still there.
    tokio::time::sleep(KEPT + TICK * 3).await;
    assert!(!started.script.is_closed());
    drop(watch);
    eventually(|| async { started.script.is_closed() }).await;
    eventually(|| async { live_states(&chats).await.is_empty() }).await;
    chats.stop().await;
}

#[tokio::test]
async fn a_conversation_with_a_viewer_is_not_idle() {
    let _gate = shared().await;
    let timing = Timing {
        idle_unit: Duration::from_millis(1500),
        ..fast_timing()
    };
    let daemon = launch(TempDir::new().unwrap(), timing).await;
    let chats = Chats::on(daemon).await;
    chats
        .cli
        .call::<method::PrefsUpdate>(cm_proto::PreferencesPatch {
            idle_stop_minutes: Some(1),
            ..cm_proto::PreferencesPatch::default()
        })
        .await
        .unwrap();
    let started = chats.start_chat().await;
    let mut watch = chats.watch(&started.chat, "main", ViewerPlace::Tab).await;
    assert!(matches!(next(&mut watch).await, ChatWatchItem::Opened(_)));
    tokio::time::sleep(Duration::from_millis(3500)).await;
    assert_eq!(chats.ended_by(&started.host).await, None, "watched: kept");

    drop(watch);
    eventually(|| async { chats.ended_by(&started.host).await.is_some() }).await;
    assert_eq!(
        chats.ended_by(&started.host).await,
        Some(ChatHostEndedBy::Idle)
    );
    chats.stop().await;
}

#[tokio::test]
async fn ending_the_host_ends_the_conversation_and_its_viewers() {
    let chats = Chats::start().await;
    let started = chats.start_chat().await;
    let mut watch = chats.watch(&started.chat, "main", ViewerPlace::Tab).await;
    next(&mut watch).await;
    chats
        .app
        .call::<method::ChatHostEnd>(cm_proto::ChatHostTarget {
            host: started.host.clone(),
        })
        .await
        .unwrap();
    eventually(|| async { started.script.is_closed() }).await;
    let ended = tokio::time::timeout(crate::support::WAIT, async {
        loop {
            match watch.next_item().await {
                Some(ChatWatchItem::Failed(_)) | None => return,
                Some(_) => {}
            }
        }
    })
    .await;
    assert!(ended.is_ok(), "the watch ends with the conversation");
    eventually(|| async { live_states(&chats).await.is_empty() }).await;
    chats.stop().await;
}

impl Chats {
    async fn ended_by(&self, host: &str) -> Option<ChatHostEndedBy> {
        let hosts = self
            .app
            .call::<method::ChatHostList>(cm_proto::ChatHostQuery::default())
            .await
            .unwrap();
        let found = hosts.into_iter().find(|found| found.id == host)?;
        match found.state {
            ChatHostState::Ended { ended_by } => Some(ended_by),
            _ => None,
        }
    }
}
