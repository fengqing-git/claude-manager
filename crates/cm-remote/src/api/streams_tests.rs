use cm_chat_proto::ChatEventBatch;
use pretty_assertions::assert_eq;
use serde_json::json;

use super::*;
use crate::api::event::PartingReason;

fn chat() -> ChatRef {
    serde_json::from_value(json!({
        "instance": "0194e3a0-0000-7000-8000-000000000001",
        "session": "33333333-2222-4333-8444-555555555555",
    }))
    .unwrap()
}

fn opened() -> ChatOpened {
    ChatOpened::Events {
        events: Vec::new(),
        next: 1,
        has_later: false,
    }
}

fn batch(text_len: usize) -> ChatEventBatch {
    serde_json::from_value(json!({
        "chat": chat(),
        "epoch": "e1",
        "next": 8,
        "events": [{
            "seq": 7,
            "at": "2026-11-21T08:00:00Z",
            "body": { "kind": "textAppended", "id": "a", "text": "x".repeat(text_len) },
        }],
    }))
    .unwrap()
}

fn numbered(message: Option<Message>) -> (SubscriptionId, u64, ChatEventBatch) {
    let Some(Message::Event(event)) = message else {
        panic!("expected an event");
    };
    let batch = serde_json::from_slice(&event.body).unwrap();
    (event.subscription, event.sequence, batch)
}

#[test]
fn each_stream_numbers_its_events_from_one() {
    let mut streams = Streams::new();
    let watching = streams.watch_computer();
    assert_eq!((watching.subscription, watching.sequence), (1, 1));
    let watch = streams.open_chat(chat(), opened()).unwrap();
    assert_eq!((watch.subscription, watch.sequence), (2, 1));
    for sequence in 1..=3 {
        let (id, numbered_as, _) = numbered(streams.chat_events(&batch(10), 0).unwrap());
        assert_eq!((id, numbered_as), (SubscriptionId(2), sequence));
    }
    let event = streams
        .computer_event(&ComputerEvent::RecentChanged)
        .unwrap();
    assert!(matches!(
        event,
        Some(Message::Event(Event { sequence: 1, .. }))
    ));
    let parting = streams
        .session_event(&SessionEvent::Parting {
            reason: PartingReason::Asleep,
        })
        .unwrap();
    assert!(matches!(
        parting,
        Message::Event(Event {
            subscription: SESSION_STREAM,
            sequence: 1,
            ..
        })
    ));
}

#[test]
fn asking_again_keeps_the_subscription_and_its_numbering() {
    let mut streams = Streams::new();
    streams.open_chat(chat(), opened()).unwrap();
    streams.chat_events(&batch(1), 0).unwrap();
    let again = streams.open_chat(chat(), opened()).unwrap();
    assert_eq!((again.subscription, again.sequence), (1, 2));
    streams.watch_computer();
    streams
        .computer_event(&ComputerEvent::RecentChanged)
        .unwrap();
    assert_eq!(streams.watch_computer().sequence, 2);
}

#[test]
fn a_batch_too_large_or_too_late_goes_out_empty_with_its_next() {
    let mut streams = Streams::new();
    streams.open_chat(chat(), opened()).unwrap();
    let (_, _, whole) = numbered(streams.chat_events(&batch(100), 0).unwrap());
    assert_eq!(whole.events.len(), 1);
    let (_, _, too_large) = numbered(streams.chat_events(&batch(MAX_BATCH_BYTES), 0).unwrap());
    assert!(too_large.events.is_empty());
    assert_eq!((too_large.next, too_large.epoch.as_str()), (8, "e1"));
    let (_, _, too_late) = numbered(streams.chat_events(&batch(100), MAX_LAG_BYTES + 1).unwrap());
    assert!(too_late.events.is_empty());
}

#[test]
fn nothing_goes_out_for_a_stream_nobody_follows() {
    let mut streams = Streams::new();
    assert!(streams.chat_events(&batch(1), 0).unwrap().is_none());
    assert!(
        streams
            .computer_event(&ComputerEvent::RecentChanged)
            .unwrap()
            .is_none()
    );
    streams.open_chat(chat(), opened()).unwrap();
    streams.watch_computer();
    assert_eq!(streams.close_all(), [chat()]);
    assert!(!streams.is_watching_computer());
    assert!(streams.chat_events(&batch(1), 0).unwrap().is_none());
    assert_eq!(streams.close_chat(&chat()), None);
}
