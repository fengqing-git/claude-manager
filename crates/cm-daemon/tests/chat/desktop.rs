//! What the app's windows alone are pushed: the desktop's state when it changed. Claude's
//! requests of the app are the daemon's sub-session rules' to answer (`chat::sub_sessions`): no
//! window is handed one, however it watches.

use std::time::Duration;

use cm_client::{ChatWatch, ChatWatchItem};
use cm_proto::ViewerPlace;
use serde_json::json;

use crate::support::{Chats, event, next};

/// Every item that comes within `wait`.
async fn within(watch: &mut ChatWatch, wait: Duration) -> Vec<ChatWatchItem> {
    let mut items = Vec::new();
    while let Ok(Some(item)) = tokio::time::timeout(wait, watch.next_item()).await {
        items.push(item);
    }
    items
}

fn desktops(items: &[ChatWatchItem]) -> Vec<serde_json::Value> {
    items
        .iter()
        .filter_map(|item| match item {
            ChatWatchItem::Desktop(desktop) => Some(serde_json::to_value(desktop).unwrap()),
            _ => None,
        })
        .collect()
}

fn requests(items: &[ChatWatchItem]) -> Vec<(String, bool)> {
    items
        .iter()
        .filter_map(|item| match item {
            ChatWatchItem::AppRequest(request) => Some((request.id.clone(), request.is_withdrawn)),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn the_desktop_state_goes_when_it_changed_and_no_request_of_the_app_goes_to_a_window() {
    let chats = Chats::start().await;
    let started = chats.start_chat().await;
    let script = &started.script;
    let mut tab = chats.watch(&started.chat, "main", ViewerPlace::Tab).await;
    next(&mut tab).await;
    let first = within(&mut tab, Duration::from_millis(400)).await;
    assert_eq!(desktops(&first).len(), 1, "once on opening");

    script.desktop_changed();
    script.app_request("r1", json!("sessions"), false);
    let quiet = within(&mut tab, Duration::from_millis(400)).await;
    assert!(desktops(&quiet).is_empty(), "nothing changed: {quiet:?}");
    assert!(requests(&quiet).is_empty(), "{quiet:?}");

    script.line(event(json!({ "kind": "cwd", "cwd": "/home/zoe/app" })));
    script.desktop_changed();
    let changed = within(&mut tab, Duration::from_millis(400)).await;
    let shown = desktops(&changed);
    assert_eq!(shown.len(), 1);
    assert_eq!(shown[0]["sessionCwd"], "/home/zoe/app");

    // A window that starts watching is handed none either.
    script.app_request("r2", json!("startSession"), false);
    let mut preview = chats
        .watch(&started.chat, "main", ViewerPlace::Preview)
        .await;
    next(&mut preview).await;
    let pending = within(&mut preview, Duration::from_millis(400)).await;
    assert!(requests(&pending).is_empty(), "{pending:?}");
    script.app_request("r2", json!("startSession"), true);
    let withdrawn = within(&mut preview, Duration::from_millis(400)).await;
    assert!(requests(&withdrawn).is_empty(), "{withdrawn:?}");
    chats.stop().await;
}
