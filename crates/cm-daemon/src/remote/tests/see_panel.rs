//! The panel beside a conversation as a phone of the second contract version reads it
//! (`remote.md`, 第二期契約, P1), over a real session against the scripted chat service: whole,
//! with what `fullItems` lets through and no place of the computer's; and as it changes, at most
//! one event a second, each within an event's bound, `reload` when it would not fit.

use std::time::Duration;

use cm_chat_proto::desktop::{ChatDesktop, DesktopPlanItem, DesktopPlanStatus, DesktopRefresh};
use cm_remote::api::limits::{PANEL_EVENT_BYTES, PANEL_EVENT_INTERVAL};
use cm_remote::{Message, Received};
use serde_json::{Value, json};
use tokio::time::Instant;

use super::api::{Api, chat_json, connected};
use super::see::seeing_whole;
use crate::remote::testing::desktop::desktop;

fn panel_words(panel: &Value) -> Vec<String> {
    let text = panel.to_string();
    let mut words: Vec<String> = text
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .filter(|word| word.ends_with("SECRET") || word.ends_with("FULL"))
        .map(str::to_owned)
        .collect();
    words.sort();
    words.dedup();
    words
}

#[tokio::test(start_paused = true)]
async fn the_panel_whole_gives_what_full_items_lets_through_and_no_place_of_the_computers() {
    let mut plain = connected().await;
    plain.chats.show_desktop(Some(desktop()));
    let panel = plain
        .call("chat.panel", json!({"chat": chat_json()}))
        .await
        .unwrap();
    assert_eq!(panel_words(&panel), Vec::<String>::new());
    assert_eq!(panel["cards"], json!([]));
    assert_eq!(panel["plan"][0]["content"], "Read the form");

    let mut api = seeing_whole().await;
    api.chats.show_desktop(Some(desktop()));
    let first = api
        .call("chat.panel", json!({"chat": chat_json()}))
        .await
        .unwrap();
    assert_eq!(
        panel_words(&first),
        ["NEW-FULL", "OLD-FULL", "RESULT-FULL", "SUMMARY-FULL"]
    );
    let again = api
        .call("chat.panel", json!({"chat": chat_json()}))
        .await
        .unwrap();
    assert!(again["revision"].as_u64() > first["revision"].as_u64());

    api.call(
        "chat.panelRefresh",
        json!({"chat": chat_json(), "part": "usage"}),
    )
    .await
    .unwrap();
    assert_eq!(api.chats.refreshed(), [DesktopRefresh::Usage]);
}

fn with_plan(steps: usize, content: &str) -> ChatDesktop {
    let mut shown = desktop();
    shown.plan = (0..steps)
        .map(|step| DesktopPlanItem {
            content: format!("{content} {step}"),
            status: DesktopPlanStatus::Pending,
        })
        .collect();
    shown
}

/// The events of `subscription` that come within `wait`, each as it came and none larger than
/// an event may be; the phone answers pings meanwhile.
async fn events_within(api: &mut Api, subscription: u64, wait: Duration) -> Vec<(Instant, Value)> {
    let until = Instant::now() + wait;
    let mut events = Vec::new();
    loop {
        api.answer_pings().await;
        let left = until.saturating_duration_since(Instant::now());
        let Ok((_, payload)) = tokio::time::timeout(left, api.conn.next_data()).await else {
            return events;
        };
        if let Some(Received::Message(Message::Event(event))) = api.phone.receive(&payload)
            && event.subscription.0 == subscription
        {
            assert!(
                event.body.len() <= PANEL_EVENT_BYTES,
                "{}",
                event.body.len()
            );
            events.push((Instant::now(), serde_json::from_slice(&event.body).unwrap()));
        }
    }
}

#[tokio::test(start_paused = true)]
async fn the_panel_as_it_changes_at_most_once_a_second_each_within_an_event() {
    let mut api = seeing_whole().await;
    api.chats.show_desktop(Some(desktop()));
    let watching = api
        .call("chat.watchPanel", json!({"chat": chat_json()}))
        .await
        .unwrap();
    let subscription = watching["subscription"].as_u64().unwrap();
    let panel = api
        .call("chat.panel", json!({"chat": chat_json()}))
        .await
        .unwrap();
    let mut revision = panel["revision"].as_u64().unwrap();

    // Changes in quick succession go out merged, a second apart at least.
    let mut told = Vec::new();
    for change in 0..12 {
        api.chats
            .show_desktop(Some(with_plan(1, &format!("step {change}"))));
        let heard = events_within(&mut api, subscription, Duration::from_millis(150)).await;
        told.extend(heard);
    }
    told.extend(events_within(&mut api, subscription, Duration::from_secs(3)).await);
    assert!((2..=6).contains(&told.len()), "{}", told.len());
    for pair in told.windows(2) {
        assert!(pair[1].0 - pair[0].0 >= PANEL_EVENT_INTERVAL);
    }
    for (_, event) in &told {
        let now = event["revision"].as_u64().unwrap();
        assert!(now > revision);
        revision = now;
    }
    let last = &told.last().unwrap().1;
    assert_eq!(last["parts"][0]["part"], "plan");
    assert_eq!(last["parts"][0]["plan"][0]["content"], "step 11 0");

    // More than one event holds: the phone reads the whole again.
    api.chats
        .show_desktop(Some(with_plan(400, &"x".repeat(200))));
    let told = events_within(&mut api, subscription, Duration::from_secs(2)).await;
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].1["parts"], json!([{"part": "reload"}]));

    // The conversation stops running: the panel goes empty.
    api.chats.show_desktop(None);
    let told = events_within(&mut api, subscription, Duration::from_secs(2)).await;
    assert_eq!(told.len(), 1);
    let parts: Vec<&str> = told[0].1["parts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|part| part["part"].as_str().unwrap())
        .collect();
    assert!(
        parts.contains(&"plan") && parts.contains(&"tasks"),
        "{parts:?}"
    );

    api.call("chat.unwatchPanel", json!({})).await.unwrap();
    api.chats.show_desktop(Some(with_plan(2, "after")));
    let told = events_within(&mut api, subscription, Duration::from_secs(3)).await;
    assert!(told.is_empty(), "nothing once it stopped watching");
}

#[tokio::test(start_paused = true)]
async fn nothing_is_told_before_the_phone_read_the_panel_it_watches() {
    let mut api = seeing_whole().await;
    api.chats.show_desktop(Some(desktop()));
    let watching = api
        .call("chat.watchPanel", json!({"chat": chat_json()}))
        .await
        .unwrap();
    let subscription = watching["subscription"].as_u64().unwrap();
    api.chats.show_desktop(Some(with_plan(1, "unread")));
    let told = events_within(&mut api, subscription, Duration::from_secs(3)).await;
    assert!(told.is_empty());
    api.call("chat.panel", json!({"chat": chat_json()}))
        .await
        .unwrap();
    api.chats.show_desktop(Some(with_plan(1, "read")));
    let told = events_within(&mut api, subscription, Duration::from_secs(3)).await;
    assert_eq!(told.len(), 1);

    // Reading another conversation's panel leaves what the watch tells against as it was.
    let other = json!({
        "instance": chat_json()["instance"],
        "session": "44444444-2222-4333-8444-555555555555",
    });
    api.call("chat.panel", json!({"chat": other}))
        .await
        .unwrap();
    api.chats.show_desktop(Some(with_plan(1, "still")));
    let told = events_within(&mut api, subscription, Duration::from_secs(3)).await;
    assert_eq!(told.len(), 1);
    assert_eq!(told[0].1["chat"], chat_json());
}
